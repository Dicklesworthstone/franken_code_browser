#![forbid(unsafe_code)]
#![cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]

//! Production proposal/review/immutable-batch/recovery contracts. Code-first:
//! execution belongs to the independent strict-RCH batch verifier.

mod support;
#[path = "support/saved_desk.rs"] mod fixture;
use fixture::{Fixture, entry, owner};
use support::{Json, parse};
use std::{fs::{self, OpenOptions}, io::{Seek, SeekFrom, Write}, path::Path};
use fcb::{ByteLength, ByteOffset, ByteRange};
use fcb::search::{ResourceAllocationId, ResourceBudget,
    snapshot::{SnapshotData, SnapshotEntry}, trail::{TrailBytes, TrailEntry, TrailView}};
use fcb::store::{Sha256, Sha256Digest};
use fcb_app::{EXIT_OK, EXIT_ERROR, EXIT_CANCELED, EXIT_PARTIAL};
use fcb_app::host::{HostResponse, saved_repository::{SavedRepositorySession,
    trail::{SavedTrailContextWriteRequest, SavedTrailError as Error, SavedTrailWriteParent}}};

const SOURCE: &[u8] = b"fn alpha() { let value = 1; }\nfn beta() { let value = 2; }\nfn gamma() {}\n";
fn range(start: u64, end: u64) -> ByteRange { ByteRange::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap() }
fn json(response: &HostResponse) -> Json { parse(response.as_str().as_bytes()).unwrap() }
fn prepare(saved: &mut SavedRepositorySession, generation: u64) -> HostResponse {
    saved.prepare_trail_context(generation, 0, range(17, 22), 16, 32 * 1024 * 1024, 256 * 1024, || false).unwrap()
}
fn request(destination: &Path, generation: u64, operation: u64, selected_mask: u64) -> SavedTrailContextWriteRequest<'_> {
    SavedTrailContextWriteRequest { operation, parent: None, generation, selected_mask,
        title: "Reviewed source trail", rationale: "Why I selected this passage", destination }
}
fn reads(saved: &mut SavedRepositorySession) -> (u64, u64) {
    let value = json(&saved.info(|| false).unwrap());
    (value.get("member_bytes_read").number(), value.get("member_read_calls").number())
}
fn row_range(row: &Json) -> ByteRange {
    let selected = row.get("original_range"); range(selected.get("start").number(), selected.get("end").number())
}

#[test]
fn review_writes_only_checked_rows_in_frozen_order_with_exact_saved_anchors() {
    let f = Fixture::new(&[entry(b"src/raw-\xff.rs", SOURCE)], true);
    let mut saved = f.open(64801);
    let response = prepare(&mut saved, 7); let plan = json(&response);
    assert_eq!(plan.get("command").text(), "trail-context");
    assert_eq!(plan.get("context_generation").number(), 7);
    assert_eq!(plan.get("accepted_trail_context_generation").number(), 7);
    assert_eq!(plan.get("last_trail_context_attempt").number(), 7);
    assert_eq!(plan.get("source_digest").text(), Sha256::digest(SOURCE).to_hex());
    assert_eq!(plan.get("member_bytes_read").number(), SOURCE.len() as u64);
    assert_eq!(plan.get("retained_source_payload_bytes").number(), 0);
    assert!(plan.get("source_verified").flag()); assert!(!plan.get("semantic_complete").flag());
    assert_eq!(plan.get("scalar_count"), &Json::Null); assert_eq!(plan.get("token_count"), &Json::Null);
    let rows = plan.get("candidates").array(); assert!(rows.len() >= 3);
    assert!(rows[0].get("required").flag()); assert_eq!(row_range(&rows[0]), range(17, 22));
    assert_eq!(rows[0].get("evidence_level").text(), "explicit-user-selection");
    for row in &rows[1..] { assert_eq!(row.get("evidence_level").text(), "heuristic-outline-candidate"); }
    let mask = 1 | (1u64 << (rows.len() - 1));
    let destination = f.root.join("reviewed.fcbt");
    let req = SavedTrailContextWriteRequest { title: "Review\0λ", rationale: "User note\0\n<exact>",
        ..request(&destination, 7, 1, mask) };
    let result = saved.write_trail_context(req, || false).unwrap(); let receipt = json(&result);
    assert_eq!(result.exit_code(), EXIT_OK);
    assert_eq!(receipt.get("command").text(), "trail-context-write");
    assert_eq!(receipt.get("selected_mask").number(), mask);
    assert_eq!(receipt.get("added_items").number(), 2);
    assert_eq!(receipt.get("selected_candidates").array().len(), 2);
    assert_eq!(receipt.get("member_bytes_read").number(), SOURCE.len() as u64);
    assert!(receipt.get("complete_artifact").flag()); assert!(receipt.get("source_verified").flag());
    assert_eq!(receipt.get("saved_evidence_level").text(), "explicit-user-selection");
    let bytes = fs::read(&destination).unwrap(); let trail = TrailView::open(&bytes, || false).unwrap();
    assert_eq!(trail.len(), 2); assert_eq!(trail.title(), req.title);
    for (index, row) in [(0, &rows[0]), (1, rows.last().unwrap())] {
        let visit = trail.entry(index).unwrap();
        assert_eq!(visit.range, row_range(row)); assert_eq!(visit.path, b"src/raw-\xff.rs");
        assert_eq!(visit.archive, saved.archive_digest()); assert_eq!(visit.source, Sha256::digest(SOURCE));
    }
    assert_eq!(trail.entry(0).unwrap().rationale, req.rationale);
    assert_eq!(trail.entry(1).unwrap().rationale, rows.last().unwrap().get("rationale").text());
    let expected = range(17, 22).len().get() + row_range(rows.last().unwrap()).len().get();
    assert_eq!(trail.reference_bytes(), expected); assert_eq!(receipt.get("added_reference_bytes").number(), expected);
    assert_eq!(saved.trail_generation(), None); assert_eq!(saved.trail_context_generation(), Some(7));
    let before = reads(&mut saved);
    assert_eq!(saved.trail_write_receipt(1, || false).unwrap().as_str(), result.as_str());
    assert_eq!(reads(&mut saved), before);
}

#[test]
fn failed_or_canceled_proposals_preserve_accepted_context_and_advance_attempts() {
    let f = Fixture::new(&[entry(b"a.rs", SOURCE)], true); let mut saved = f.open(64810);
    prepare(&mut saved, 4); saved.search(5, "value", 8, || false).unwrap();
    let before = reads(&mut saved);
    assert!(saved.prepare_trail_context(6, 99, range(0, 1), 16, 1024, 1024, || false).is_err());
    assert!(saved.prepare_trail_context(7, 0, range(0, 1), 16, 1024, 1024, || true).err().unwrap().is_canceled());
    assert_eq!(saved.trail_context_generation(), Some(4)); assert_eq!(saved.last_trail_context_attempt(), 7);
    assert_eq!(saved.accepted_generation(), Some(5));
    let page = saved.trail_context_page(4, || false).unwrap(); let decoded = json(&page);
    assert_eq!(decoded.get("command").text(), "trail-context-page");
    assert_eq!(decoded.get("last_trail_context_attempt").number(), 7);
    assert_eq!(reads(&mut saved), before);
    assert_eq!(saved.prepare_trail_context(7, 0, range(0, 1), 16, 1024, 1024, || false).err(), Some(Error::StaleContext));
    assert_eq!(saved.trail_context_page(7, || false).err(), Some(Error::StaleContext));
    let info = json(&saved.info(|| false).unwrap());
    assert_eq!(info.get("accepted_trail_context_generation").number(), 4);
    assert_eq!(info.get("last_trail_context_attempt").number(), 7);
    prepare(&mut saved, 8);
    assert_eq!(saved.trail_context_page(4, || false).err(), Some(Error::StaleContext));
}

#[test]
fn mandatory_selection_unknown_mask_and_review_budget_are_checked_before_source_io() {
    let f = Fixture::new(&[entry(b"a.rs", SOURCE)], true); let mut saved = f.open(64820);
    saved.prepare_trail_context(1, 0, range(17, 22), 16, 1024, 5, || false).unwrap();
    let page = json(&saved.trail_context_page(1, || false).unwrap());
    assert!(page.get("reference_bytes").number() > 5);
    let first = f.root.join("first.fcbt"); let receipt = saved.write_trail_context(request(&first, 1, 1, 1), || false).unwrap();
    let before = reads(&mut saved); let refused = f.root.join("refused.fcbt");
    for (operation, mask) in [(2, 0), (3, 2), (4, 1 | (1 << 40)), (5, 3)] {
        assert!(saved.write_trail_context(request(&refused, 1, operation, mask), || false).is_err());
        assert!(!refused.exists()); assert_eq!(reads(&mut saved), before);
        assert_eq!(saved.trail_write_receipt(1, || false).unwrap().as_str(), receipt.as_str());
    }
    assert_eq!(saved.last_trail_write_effect(5), None);
    assert!(saved.last_trail_write_effect(1).is_some());
    assert_eq!(saved.last_trail_write_attempt(), 5);
    prepare(&mut saved, 2);
    assert_eq!(saved.write_trail_context(request(&refused, 1, 6, 1), || false).err(), Some(Error::StaleContext));
    assert!(!refused.exists());
}

#[test]
fn appended_batch_preserves_mixed_archive_visits_repetitions_and_parent_lease() {
    let f = Fixture::new(&[entry(b"a.rs", SOURCE)], true); let mut saved = f.open(64830);
    let original = TrailEntry { archive: saved.archive_digest(), source: Sha256::digest(SOURCE),
        source_length: SOURCE.len() as u64, path: b"a.rs", range: range(0, 2), rationale: "Keep this exact note" };
    let other = TrailEntry { archive: Sha256Digest::new([6; 32]), rationale: "Unavailable still matters", ..original };
    let budget = ResourceBudget::new(owner(64831), ByteLength::new(64 * 1024 * 1024)).unwrap();
    let encoded = TrailBytes::encode(owner(64831), "Existing title", None, &[original, other, original],
        &budget, ResourceAllocationId::new(1).unwrap(), || false).unwrap();
    let parent_path = f.root.join("parent.fcbt"); fs::write(&parent_path, encoded.bytes()).unwrap();
    saved.attach_trail(9, &parent_path, || false).unwrap();
    fs::rename(&parent_path, f.root.join("original-parent.fcbt")).unwrap(); fs::write(&parent_path, b"replaced path").unwrap();
    let plan = json(&prepare(&mut saved, 10)); let count = plan.get("candidate_count").number();
    let mask = (1 << count) - 1;
    let parent = SavedTrailWriteParent { generation: 9, digest: encoded.digest() };
    let destination = f.root.join("appended.fcbt");
    let req = SavedTrailContextWriteRequest { title: "Existing title", parent: Some(parent),
        ..request(&destination, 10, 1, mask) };
    let receipt = json(&saved.write_trail_context(req, || false).unwrap());
    assert_eq!(receipt.get("parent_items").number(), 3); assert_eq!(receipt.get("total_items").number(), count + 3);
    assert_eq!(receipt.get("member_bytes_read").number(), SOURCE.len() as u64);
    let bytes = fs::read(&destination).unwrap(); let trail = TrailView::open(&bytes, || false).unwrap();
    assert_eq!(trail.parent_digest(), Some(encoded.digest()));
    for (index, entry) in [original, other, original].iter().enumerate() { assert_eq!(&trail.entry(index).unwrap(), entry); }
    assert_eq!(saved.trail_generation(), Some(9)); assert_eq!(fs::read(&parent_path).unwrap(), b"replaced path");
    let bad = f.root.join("bad-parent.fcbt"); let before = reads(&mut saved);
    assert_eq!(saved.write_trail_context(SavedTrailContextWriteRequest { operation: 2, destination: &bad,
        parent: Some(SavedTrailWriteParent { generation: 8, ..parent }), ..req }, || false).err(), Some(Error::StaleGeneration));
    assert!(!bad.exists()); assert_eq!(reads(&mut saved), before);
}

#[test]
fn pathname_replacement_keeps_original_capture_but_in_place_corruption_refuses_write() {
    let f = Fixture::new(&[entry(b"a.rs", SOURCE)], true); let mut saved = f.open(64840);
    prepare(&mut saved, 1);
    let retained_path = f.root.join("retained.fcbs"); fs::rename(&f.path, &retained_path).unwrap();
    fs::write(&f.path, b"unrelated replacement is not source authority").unwrap();
    let destination = f.root.join("original.fcbt");
    let response = saved.write_trail_context(request(&destination, 1, 1, 1), || false).unwrap();
    assert_eq!(response.exit_code(), EXIT_OK);
    saved.attach_trail(1, &destination, || false).unwrap();
    assert_eq!(saved.open_trail_reader(owner(64841), 1, 0, || false).unwrap().0.capture().bytes(), SOURCE);
    let offset = f.bytes.windows(SOURCE.len()).position(|window| window == SOURCE).unwrap();
    let mut tamper = OpenOptions::new().write(true).open(&retained_path).unwrap();
    tamper.seek(SeekFrom::Start(offset as u64)).unwrap(); tamper.write_all(b"!").unwrap(); tamper.sync_all().unwrap();
    let refused = f.root.join("tampered.fcbt");
    let response = saved.write_trail_context(request(&refused, 1, 2, 1), || false).unwrap();
    assert_eq!(response.exit_code(), EXIT_ERROR); let receipt = json(&response);
    assert_eq!(receipt.get("effect").text(), "none"); assert!(!receipt.get("source_verified").flag());
    assert!(!receipt.get("complete_artifact").flag()); assert_eq!(receipt.get("added_items").number(), 1);
    assert!(!refused.exists());
    assert_eq!(saved.trail_write_receipt(2, || false).unwrap().as_str(), response.as_str());
    assert_eq!(saved.trail_context_generation(), Some(1));
}

#[test]
fn optional_extraction_limit_keeps_the_selection_and_explicit_source_limit_refuses_before_io() {
    let source = vec![b' '; fcb::search::MAX_SYMBOL_SOURCE_BYTES + 1];
    let limits = fcb::search::snapshot::SnapshotLimits { max_file_bytes: source.len(), ..Default::default() };
    let f = Fixture::with_limits(&[entry(b"large.rs", &source)], true, limits);
    let mut saved = SavedRepositorySession::open(owner(64850), &f.path, limits, || false).unwrap();
    let response = saved.prepare_trail_context(1, 0, range(0, 8), 16, 32 * 1024 * 1024, 256, || false).unwrap();
    let plan = json(&response);
    assert_eq!(response.exit_code(), EXIT_PARTIAL); assert_eq!(plan.get("extraction_status").text(), "source-limit");
    assert_eq!(plan.get("candidate_count").number(), 1); assert!(!plan.get("context_complete").flag());
    assert_eq!(plan.get("member_bytes_read").number(), source.len() as u64);
    let destination = f.root.join("selected.fcbt");
    assert_eq!(saved.write_trail_context(request(&destination, 1, 1, 1), || false).unwrap().exit_code(), EXIT_OK);
    let before = reads(&mut saved);
    assert_eq!(saved.prepare_trail_context(2, 0, range(0, 8), 16, 1024, 256, || false).err(), Some(Error::ContextSourceLimit));
    assert_eq!(reads(&mut saved), before); assert_eq!(saved.trail_context_generation(), Some(1));
}

#[test]
fn utf16_raw_selection_and_markdown_heading_evidence_remain_original_byte_ranges() {
    let mut utf16 = vec![0xff, 0xfe];
    utf16.extend("fn alpha() {}\r\nfn beta() {}\r\n".encode_utf16().flat_map(u16::to_le_bytes));
    let f = Fixture::new(&[entry(b"a.rs", &utf16)], true); let mut saved = f.open(64860);
    let plan = json(&saved.prepare_trail_context(1, 0, range(3, 5), 16, 4096, 4096, || false).unwrap());
    let rows = plan.get("candidates").array(); assert!(rows.len() >= 3);
    assert_eq!(row_range(&rows[0]), range(3, 5));
    for row in &rows[1..] { assert_eq!(row_range(row).start().get() % 2, 0); assert_eq!(row_range(row).end().get() % 2, 0); }
    let destination = f.root.join("utf16.fcbt");
    saved.write_trail_context(request(&destination, 1, 1, 1), || false).unwrap();
    let bytes = fs::read(&destination).unwrap(); assert_eq!(TrailView::open(&bytes, || false).unwrap().entry(0).unwrap().range, range(3, 5));
    let markdown = b"# Start\n\nParagraph.\n\n## Nearby\n\nMore text.\n";
    let f = Fixture::new(&[entry(b"README.md", markdown)], true); let mut saved = f.open(64861);
    let plan = json(&saved.prepare_trail_context(1, 0, range(10, 15), 16, 4096, 4096, || false).unwrap());
    let rows = plan.get("candidates").array(); assert!(rows.len() >= 3);
    for row in &rows[1..] {
        assert_eq!(row.get("evidence_level").text(), "fmd-heading");
        let selected = row_range(row); assert!(selected.end().get() <= markdown.len() as u64);
        assert!(!selected.is_empty()); assert!(row.get("rationale").text().contains("heading"));
    }
    assert!(plan.get("omitted_categories").array().iter().any(|category| category.text() == "markdown-section-bodies"));
}

#[test]
fn canceled_batch_writes_report_retained_effect_and_never_replay_the_destination() {
    for (complete, session) in [(false, 64870), (true, 64871)] {
        let f = Fixture::new(&[entry(b"a.rs", SOURCE)], true); let mut saved = f.open(session);
        prepare(&mut saved, 1); let destination = f.root.join("canceled.fcbt");
        let response = saved.write_trail_context(request(&destination, 1, 1, 3), || {
            fs::metadata(&destination).is_ok_and(|m| !complete || m.len() > 0)
        }).unwrap();
        assert_eq!(response.exit_code(), EXIT_CANCELED); let receipt = json(&response);
        assert_eq!(receipt.get("effect").text(), if complete { "complete-file-sync-unconfirmed" } else { "destination-created-incomplete" });
        assert_eq!(receipt.get("complete_artifact").flag(), complete);
        assert_eq!(receipt.get("added_items").number(), 2); assert!(saved.last_trail_write_effect(1).is_some());
        let before = fs::read(&destination).unwrap();
        assert_eq!(saved.trail_write_receipt(1, || false).unwrap().as_str(), response.as_str());
        assert_eq!(saved.write_trail_context(request(&destination, 1, 1, 3), || false).err(), Some(Error::StaleWrite));
        assert_eq!(fs::read(&destination).unwrap(), before);
    }
}

#[test]
fn unavailable_binary_points_and_destination_collision_keep_truthful_boundaries() {
    let f = Fixture::new(&[entry(b"a.bin", &[0xff, 0, 0xfe, 1]), SnapshotEntry {
        path: b"b.rs", observed_bytes: 50, data: SnapshotData::Unavailable("DENIED") }], false);
    let mut saved = f.open(64880); let before = reads(&mut saved);
    assert!(saved.prepare_trail_context(1, 1, range(0, 1), 16, 1024, 1024, || false).is_err());
    assert_eq!(reads(&mut saved), before); assert_eq!(saved.trail_context_generation(), None);
    let plan = json(&saved.prepare_trail_context(2, 0, range(2, 2), 32, 1024, 0, || false).unwrap());
    assert_eq!(plan.get("extraction_status").text(), "unsupported-language");
    assert_eq!(plan.get("reference_bytes").number(), 0); assert_eq!(plan.get("candidate_count").number(), 1);
    assert!(!plan.get("discovery_complete").flag());
    let destination = f.root.join("existing.fcbt"); fs::write(&destination, b"user data").unwrap();
    let response = saved.write_trail_context(request(&destination, 2, 1, 1), || false).unwrap();
    assert_eq!(response.exit_code(), EXIT_ERROR); let receipt = json(&response);
    assert_eq!(receipt.get("error").get("code").text(), "SAVED_TRAIL_DESTINATION_EXISTS");
    assert_eq!(receipt.get("effect").text(), "none"); assert_eq!(fs::read(&destination).unwrap(), b"user data");
    assert_eq!(saved.trail_write_receipt(1, || false).unwrap().as_str(), response.as_str());
}
