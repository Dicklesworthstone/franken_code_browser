#![forbid(unsafe_code)]
#![cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]

//! Production composition regressions for trusted prior pages, content reuse,
//! exact target binding and effect-aware refresh. Authored code-first; execution
//! belongs to independent batch verification.
mod support;
#[path = "support/saved_desk.rs"] mod fixture;
use fixture::{Fixture, owner, entry};
use support::{Json, parse};
use std::{ffi::OsString, fs, os::unix::ffi::{OsStrExt, OsStringExt}, path::Path};
use fcb::search::snapshot::{SnapshotData, SnapshotEntry};
use fcb::search::snapshot_index::paged::{MAX_PAGED_POSTINGS_BYTES, POSTING_PAGE_BYTES};
use fcb_app::{EXIT_OK, EXIT_PARTIAL, EXIT_ERROR, EXIT_CANCELED};
use fcb_app::host::{HostResponse, saved_repository::{SavedRepositorySession, SavedRepositoryError,
    SavedIndexBuildLimits, SavedIndexRefreshBase, Sha256Digest, SnapshotLimits}};

fn json(response: &HostResponse) -> Json { parse(response.as_str().as_bytes()).unwrap() }
fn pin(value: &Json) -> Sha256Digest { Sha256Digest::from_hex(value.get("index_pin").text()).unwrap() }
fn base<'a>(archive: &'a Path, index: &'a Path, index_pin: Sha256Digest) -> SavedIndexRefreshBase<'a> {
    SavedIndexRefreshBase { archive, index, index_pin, max_page_bytes: MAX_PAGED_POSTINGS_BYTES as u64 }
}
fn reads(saved: &mut SavedRepositorySession) -> (u64, u64) {
    let info = json(&saved.info(|| false).unwrap());
    (info.get("member_bytes_read").number(), info.get("member_read_calls").number())
}

#[test]
fn moved_and_duplicated_content_reuses_changed_and_new_content_rebuilds_and_queries_match_fresh() {
    let prior = Fixture::new(&[entry(b"a-edit.rs", b"old needle"), entry(b"b-keep.rs", b"stable needle"),
        entry(b"c-moved.rs", b"moved needle"), entry(b"d-deleted.rs", b"deleted needle")], true);
    let (prior_index, prior_pin) = prior.index(); let prior_bytes = fs::read(&prior_index).unwrap();
    let target = Fixture::new(&[entry(b"a-edit.rs", b"new needle"), entry(b"b-keep.rs", b"stable needle"),
        entry(b"c-moved-copy.rs", b"moved needle"), entry(b"d-moved-again.rs", b"moved needle"),
        entry(b"e-new.rs", b"new unique")], true);
    let (accepted_index, accepted_pin) = target.index();
    let mut saved = target.open(62001);
    saved.attach_index(8, &accepted_index, accepted_pin, || false).unwrap();
    saved.search(7, "needle", 16, || false).unwrap();
    let (reader, _) = saved.open_hit_reader(owner(62002), 7, 1, || false).unwrap();
    let destination = target.root.join("refreshed.fcbd");
    let response = saved.refresh_index(11, base(&prior.path, &prior_index, prior_pin),
        &destination, Default::default(), || false).unwrap();
    assert_eq!(response.exit_code(), EXIT_OK);
    let receipt = json(&response);
    assert_eq!(receipt.get("command").text(), "index-build");
    assert_eq!(receipt.get("build_kind").text(), "incremental-refresh");
    assert_eq!(receipt.get("operation").number(), 11);
    assert_eq!(receipt.get("base_index_pin").text(), prior_pin.to_hex());
    assert_eq!(receipt.get("base_archive_validation_bytes").number(), prior.bytes.len() as u64);
    assert!(receipt.get("base_archive_body_verified_on_open").flag());
    assert!(receipt.get("base_index_all_pages_verified").flag());
    assert!(receipt.get("base_index_page_bytes_read").number() > 0);
    assert_eq!(receipt.get("base_index_page_bytes_read"), receipt.get("base_index_verified_page_bytes"));
    let verified = receipt.get("base_index_verified_page_bytes").number();
    assert_eq!(receipt.get("base_index_page_loads").number(), verified.div_ceil(POSTING_PAGE_BYTES as u64));
    assert_eq!(receipt.get("reused_files").number(), 3);
    assert_eq!(receipt.get("reused_source_bytes").number(), (b"stable needle".len() + 2 * b"moved needle".len()) as u64);
    assert_eq!(receipt.get("rebuilt_files").number(), 2);
    assert_eq!(receipt.get("attempted_files").number(), 2);
    assert_eq!(receipt.get("reuse_quota_refusals").number(), 0);
    assert_eq!(receipt.get("member_bytes_read").number(), (b"new needle".len() + b"new unique".len()) as u64);
    assert_eq!(receipt.get("member_bytes_read"), receipt.get("new_segment_source_bytes_loaded"));
    assert_eq!(receipt.get("index_build_source_bytes"), receipt.get("new_segment_source_bytes_loaded"));
    assert_eq!(receipt.get("index_indexed_files").number(), 5);
    assert!(receipt.get("coverage_complete").flag()); assert!(receipt.get("attach_eligible").flag());
    assert_eq!(saved.index_generation(), Some(8)); assert_eq!(saved.accepted_generation(), Some(7));
    assert_eq!(reader.capture().bytes(), b"new needle");
    assert_eq!(json(&saved.results(7, 0, 16, || false).unwrap()).get("retained_hits").number(), 4);
    let before = reads(&mut saved);
    assert_eq!(saved.index_build_receipt(11, || false).unwrap().as_str(), response.as_str());
    assert_eq!(reads(&mut saved), before);

    let fresh_path = target.root.join("fresh.fcbd");
    let fresh = json(&saved.build_index(12, &fresh_path, Default::default(), || false).unwrap());
    saved.attach_index(9, &fresh_path, pin(&fresh), || false).unwrap();
    let needles = ["needle", "old", "new", "stable", "moved", "deleted", "unique", "absent"];
    let oracle: Vec<Json> = needles.iter().enumerate().map(|(n, needle)| {
        json(&saved.search(8 + n as u64, needle, 16, || false).unwrap()).get("hits").clone()
    }).collect();
    saved.attach_index(10, &destination, pin(&receipt), || false).unwrap();
    for (n, needle) in needles.iter().enumerate() {
        let searched = saved.search(16 + n as u64, needle, 16, || false).unwrap();
        assert_eq!(searched.exit_code(), EXIT_OK);
        assert_eq!(json(&searched).get("hits"), &oracle[n], "query {needle}");
    }
    assert_eq!(fs::read(&prior_index).unwrap(), prior_bytes);
}

#[test]
fn wholly_reused_utf16_captures_need_zero_target_payload_reads_and_preserve_original_ranges() {
    let le = b"\xff\xfen\0e\0e\0d\0l\0e\0";
    let be = b"\xfe\xff\0n\0e\0e\0d\0l\0e";
    let prior = Fixture::new(&[entry(b"old-le", le), entry(b"old-be", be)], true);
    let (index, index_pin) = prior.index();
    let target = Fixture::new(&[entry(b"moved-le", le), entry(b"moved-be", be)], true);
    let mut saved = target.open(62010); let destination = target.root.join("utf16.fcbd");
    let response = saved.refresh_index(1, base(&prior.path, &index, index_pin), &destination,
        SavedIndexBuildLimits { max_source_bytes: 0, ..Default::default() }, || false).unwrap();
    assert_eq!(response.exit_code(), EXIT_OK); let receipt = json(&response);
    assert_eq!(receipt.get("reused_files").number(), 2);
    assert_eq!(receipt.get("reused_source_bytes").number(), (le.len() + be.len()) as u64);
    for key in ["rebuilt_files", "attempted_files", "member_bytes_read", "member_read_calls",
        "index_build_source_bytes", "new_segment_source_bytes_loaded"] {
        assert_eq!(receipt.get(key).number(), 0, "{key}");
    }
    saved.attach_index(1, &destination, pin(&receipt), || false).unwrap();
    let searched = json(&saved.search(1, "needle", 8, || false).unwrap());
    assert_eq!(searched.get("retained_hits").number(), 2);
    for hit in searched.get("hits").array() {
        assert_eq!(hit.get("original_range").get("start").number(), 2);
        assert_eq!(hit.get("original_range").get("end").number(), 14);
    }
}

#[test]
fn reuse_and_rebuild_quotas_preserve_uncovered_members_and_direct_fallback() {
    let prior = Fixture::new(&[entry(b"a", b"needle")], true); let (index, index_pin) = prior.index();
    let target = Fixture::new(&[entry(b"a", b"needle"), entry(b"b", b"another needle"),
        SnapshotEntry { path: b"c", observed_bytes: 99, data: SnapshotData::Unavailable("DENIED") }], false);
    let mut saved = target.open(62020); let destination = target.root.join("partial.fcbd");
    let limits = SavedIndexBuildLimits { max_source_bytes: 0, ..Default::default() };
    let response = saved.refresh_index(1, base(&prior.path, &index, index_pin), &destination, limits, || false).unwrap();
    assert_eq!(response.exit_code(), EXIT_PARTIAL); let receipt = json(&response);
    assert_eq!(receipt.get("reused_files").number(), 1);
    assert_eq!(receipt.get("index_uncovered_files").number(), 1);
    assert_eq!(receipt.get("index_unavailable_files").number(), 1);
    assert_eq!(receipt.get("member_bytes_read").number(), 0);
    assert!(!receipt.get("coverage_complete").flag()); assert!(receipt.get("attach_eligible").flag());
    saved.attach_index(1, &destination, pin(&receipt), || false).unwrap();
    let searched = saved.search(1, "needle", 8, || false).unwrap();
    assert_eq!(searched.exit_code(), EXIT_PARTIAL);
    assert_eq!(json(&searched).get("retained_hits").number(), 2);
    let quota_path = target.root.join("quota.fcbd");
    let limited = json(&saved.refresh_index(2, base(&prior.path, &index, index_pin), &quota_path,
        SavedIndexBuildLimits { max_grams: 0, ..limits }, || false).unwrap());
    assert_eq!(limited.get("reuse_quota_refusals").number(), 1);
    assert_eq!(limited.get("reused_files").number(), 0);
    assert_eq!(limited.get("index_uncovered_files").number(), 2);
    assert_eq!(limited.get("member_bytes_read").number(), 0);
    saved.attach_index(2, &quota_path, pin(&limited), || false).unwrap();
    assert_eq!(json(&saved.search(2, "needle", 8, || false).unwrap()).get("retained_hits").number(), 2);
}

#[test]
fn wrong_pin_wrong_base_and_corrupted_later_page_publish_nothing_and_preserve_accepted_state() {
    let mut source = Vec::new(); let mut state = 0x7ed5_51abu32;
    for _ in 0..20_000 { state ^= state << 13; state ^= state >> 17; state ^= state << 5; source.push(state as u8); }
    let prior = Fixture::new(&[entry(b"old", &source)], true); let (index, index_pin) = prior.index();
    let target = Fixture::new(&[entry(b"target", b"needle")], true);
    let (accepted_index, accepted_pin) = target.index(); let accepted_bytes = fs::read(&accepted_index).unwrap();
    let mut saved = target.open(62030); saved.attach_index(6, &accepted_index, accepted_pin, || false).unwrap();
    saved.search(5, "needle", 8, || false).unwrap();
    let (reader, _) = saved.open_hit_reader(owner(62031), 5, 1, || false).unwrap();
    for (operation, selected) in [(1, base(&prior.path, &index, Sha256Digest::new([0; 32]))),
        (2, base(&target.path, &index, index_pin))] {
        let destination = target.root.join(format!("invalid-{operation}.fcbd"));
        let response = saved.refresh_index(operation, selected, &destination, Default::default(), || false).unwrap();
        assert_eq!(response.exit_code(), EXIT_ERROR); let receipt = json(&response);
        assert_eq!(receipt.get("effect").text(), "none");
        assert!(receipt.get("base_archive_body_verified_on_open").flag());
        assert_eq!(receipt.get("base_index_open_bytes_read"), &Json::Null);
        assert!(!receipt.get("base_index_all_pages_verified").flag());
        assert_eq!(receipt.get("reused_files"), &Json::Null); assert!(!destination.exists());
        assert_eq!(saved.index_build_receipt(operation, || false).unwrap().as_str(), response.as_str());
    }
    let damaged_archive = prior.root.join("damaged.fcbs"); let mut archive_bytes = prior.bytes.clone();
    *archive_bytes.last_mut().unwrap() ^= 1; fs::write(&damaged_archive, archive_bytes).unwrap();
    let refused_archive = target.root.join("bad-archive.fcbd");
    let archive_response = saved.refresh_index(3, base(&damaged_archive, &index, index_pin),
        &refused_archive, Default::default(), || false).unwrap();
    assert_eq!(archive_response.exit_code(), EXIT_ERROR); let failed_archive = json(&archive_response);
    assert_eq!(failed_archive.get("base_archive_digest"), &Json::Null);
    assert_eq!(failed_archive.get("base_archive_validation_bytes"), &Json::Null);
    assert!(!failed_archive.get("base_archive_body_verified_on_open").flag());
    assert_eq!(failed_archive.get("base_index_open_bytes_read"), &Json::Null); assert!(!refused_archive.exists());
    let mut damaged = fs::read(&index).unwrap(); assert!(damaged.len() > 2 * POSTING_PAGE_BYTES);
    *damaged.last_mut().unwrap() ^= 1; fs::write(&index, damaged).unwrap();
    let destination = target.root.join("bad-page.fcbd");
    let response = saved.refresh_index(4, base(&prior.path, &index, index_pin), &destination, Default::default(), || false).unwrap();
    assert_eq!(response.exit_code(), EXIT_ERROR); let receipt = json(&response);
    assert_eq!(receipt.get("error").get("code").text(), "PAGED_INDEX_CHANGED_PAGE");
    assert!(receipt.get("base_index_page_loads").number() > 0);
    assert!(receipt.get("base_index_page_bytes_read").number() > POSTING_PAGE_BYTES as u64);
    assert!(!receipt.get("base_index_all_pages_verified").flag());
    assert_eq!(receipt.get("base_index_verified_page_bytes"), &Json::Null);
    assert_eq!(receipt.get("index_members"), &Json::Null);
    assert_eq!(receipt.get("member_bytes_read").number(), 0); assert!(!destination.exists());
    assert_eq!(saved.index_generation(), Some(6)); assert_eq!(saved.accepted_generation(), Some(5));
    assert_eq!(json(&saved.results(5, 0, 8, || false).unwrap()).get("retained_hits").number(), 1);
    assert_eq!(reader.capture().bytes(), b"needle");
    assert_eq!(fs::read(&accepted_index).unwrap(), accepted_bytes);
    assert_eq!(saved.index_build_receipt(4, || false).unwrap().as_str(), response.as_str());
}

#[test]
fn page_work_is_admitted_before_body_reads_and_zero_allows_an_empty_prior() {
    let f = Fixture::new(&[entry(b"a", b"needle")], true); let (index, index_pin) = f.index();
    let mut saved = f.open(62040); let destination = f.root.join("no-page-work.fcbd");
    let selected = SavedIndexRefreshBase { max_page_bytes: 0, ..base(&f.path, &index, index_pin) };
    let response = saved.refresh_index(1, selected, &destination, Default::default(), || false).unwrap();
    assert_eq!(response.exit_code(), EXIT_ERROR); let receipt = json(&response);
    assert!(receipt.get("base_index_open_bytes_read").number() > 0);
    assert_eq!(receipt.get("base_index_page_bytes_read").number(), 0);
    assert_eq!(receipt.get("base_index_page_loads").number(), 0);
    assert_eq!(receipt.get("member_bytes_read").number(), 0);
    assert_eq!(receipt.get("reused_files"), &Json::Null); assert!(!destination.exists());
    let empty = Fixture::new(&[], true); let (empty_index, empty_pin) = empty.index();
    let mut empty_saved = empty.open(62041); let empty_path = empty.root.join("empty.fcbd");
    let receipt = json(&empty_saved.refresh_index(1, SavedIndexRefreshBase { max_page_bytes: 0,
        ..base(&empty.path, &empty_index, empty_pin) }, &empty_path, Default::default(), || false).unwrap());
    assert!(receipt.get("base_index_all_pages_verified").flag());
    assert_eq!(receipt.get("base_index_verified_page_bytes").number(), 0);
    assert_eq!(receipt.get("index_members").number(), 0); assert!(receipt.get("coverage_complete").flag());
    assert_eq!(receipt.get("reused_files").number(), 0);
}

#[test]
fn every_observed_refresh_cancel_preserves_accepted_index_query_reader_and_recoverable_receipt() {
    let prior = Fixture::new(&[entry(b"a", b"needle")], true); let (index, index_pin) = prior.index();
    let target = Fixture::new(&[entry(b"a", b"needle"), entry(b"b", b"new needle")], true);
    let (accepted_index, accepted_pin) = target.index(); let mut saved = target.open(62050);
    saved.attach_index(6, &accepted_index, accepted_pin, || false).unwrap();
    saved.search(5, "needle", 8, || false).unwrap();
    let (reader, _) = saved.open_hit_reader(owner(62051), 5, 1, || false).unwrap();
    let selected = base(&prior.path, &index, index_pin); let mut polls = 0;
    let baseline = saved.refresh_index(1, selected, &target.root.join("baseline.fcbd"), Default::default(),
        || { polls += 1; false }).unwrap();
    let canceled_path = target.root.join("pre-admission.fcbd");
    assert_eq!(saved.refresh_index(2, selected, &canceled_path, Default::default(), || true).err(), Some(SavedRepositoryError::Canceled));
    assert_eq!(saved.index_build_receipt(1, || false).unwrap().as_str(), baseline.as_str());
    assert_eq!(saved.last_index_build_attempt(), 2); assert!(!canceled_path.exists());
    let mut before_base = false; let mut during_pages = false; let mut during_refresh = false;
    let mut after_refresh = false; let mut after_create = false;
    for stop_at in 2..=polls {
        let operation = stop_at as u64 + 1; let mut calls = 0;
        let destination = target.root.join(format!("stop-{stop_at}.fcbd"));
        let response = saved.refresh_index(operation, selected, &destination, Default::default(),
            || { calls += 1; calls == stop_at }).unwrap();
        assert_eq!(response.exit_code(), EXIT_CANCELED, "checkpoint {stop_at}");
        let receipt = json(&response);
        before_base |= receipt.get("base_archive_digest") == &Json::Null;
        during_pages |= receipt.get("base_index_open_bytes_read") != &Json::Null
            && !receipt.get("base_index_all_pages_verified").flag();
        during_refresh |= receipt.get("base_index_all_pages_verified").flag() && receipt.get("reused_files") == &Json::Null;
        after_refresh |= receipt.get("reused_files") != &Json::Null && receipt.get("index_pin") == &Json::Null;
        after_create |= receipt.get("effect").text() != "none";
        assert_eq!(saved.index_generation(), Some(6)); assert_eq!(saved.accepted_generation(), Some(5));
        assert_eq!(json(&saved.results(5, 0, 8, || false).unwrap()).get("retained_hits").number(), 2);
        assert_eq!(reader.capture().bytes(), b"needle");
        assert_eq!(saved.index_build_receipt(operation, || false).unwrap().as_str(), response.as_str());
        if receipt.get("effect").text() == "none" { assert!(!destination.exists()); }
        else { assert_eq!(fs::metadata(&destination).unwrap().len(), receipt.get("bytes_written").number()); }
    }
    assert!(before_base && during_pages && during_refresh && after_refresh && after_create);
}

#[test]
fn destination_refusal_and_lost_canceled_write_reply_never_replace_or_replay_files() {
    let f = Fixture::new(&[entry(b"a", b"needle")], true); let (index, index_pin) = f.index();
    let mut saved = f.open(62060); saved.attach_index(6, &index, index_pin, || false).unwrap();
    saved.search(5, "needle", 8, || false).unwrap();
    let selected = base(&f.path, &index, index_pin);
    let existing = f.root.join("existing.fcbd"); fs::write(&existing, b"do not replace").unwrap();
    let refused = saved.refresh_index(1, selected, &existing, Default::default(), || false).unwrap();
    assert_eq!(refused.exit_code(), EXIT_ERROR);
    assert_eq!(json(&refused).get("error").get("code").text(), "SAVED_INDEX_DESTINATION_EXISTS");
    assert_eq!(fs::read(&existing).unwrap(), b"do not replace");
    let destination = f.root.join("created.fcbd");
    let response = saved.refresh_index(2, selected, &destination, Default::default(), || destination.exists()).unwrap();
    assert_eq!(response.exit_code(), EXIT_CANCELED); let receipt = json(&response);
    assert_eq!(receipt.get("effect").text(), "destination-created-incomplete");
    assert_eq!(receipt.get("bytes_written").number(), 0); assert!(!receipt.get("attach_eligible").flag());
    let before = reads(&mut saved);
    fs::rename(&destination, f.root.join("preserved-incomplete.fcbd")).unwrap();
    fs::write(&destination, b"replacement occupant").unwrap();
    drop(response);
    assert_eq!(json(&saved.index_build_receipt(2, || false).unwrap()), receipt);
    assert_eq!(reads(&mut saved), before); assert_eq!(fs::read(&destination).unwrap(), b"replacement occupant");
    assert_eq!(saved.refresh_index(2, selected, &destination, Default::default(), || false).err(), Some(SavedRepositoryError::StaleIndexBuild));
    assert_eq!(saved.build_index(2, &destination, Default::default(), || false).err(), Some(SavedRepositoryError::StaleIndexBuild));
    assert_eq!(saved.index_generation(), Some(6)); assert_eq!(saved.accepted_generation(), Some(5));
}

#[test]
fn replacing_target_path_does_not_rebind_refresh_and_raw_destination_bytes_round_trip() {
    let prior = Fixture::new(&[entry(b"old", b"original needle")], true); let (index, index_pin) = prior.index();
    let target = Fixture::new(&[entry(b"current", b"original needle")], true);
    let replacement = Fixture::new(&[entry(b"current", b"replacement text")], true);
    let mut saved = target.open(62070); let digest = saved.archive_digest();
    fs::rename(&target.path, target.root.join("held.fcbs")).unwrap();
    fs::write(&target.path, &replacement.bytes).unwrap();
    let destination = target.root.join(OsString::from_vec(b"refresh-\xff.fcbd".to_vec()));
    let receipt = json(&saved.refresh_index(1, base(&prior.path, &index, index_pin), &destination, Default::default(), || false).unwrap());
    assert_eq!(receipt.get("archive_digest").text(), digest.to_hex());
    assert_eq!(receipt.get("member_bytes_read").number(), 0);
    assert_eq!(receipt.get("destination").get("encoding").text(), "unix-bytes");
    let hex: String = destination.as_os_str().as_bytes().iter().map(|byte| format!("{byte:02x}")).collect();
    assert_eq!(receipt.get("destination").get("hex").text(), hex);
    saved.attach_index(1, &destination, pin(&receipt), || false).unwrap();
    assert_eq!(json(&saved.search(1, "original", 8, || false).unwrap()).get("retained_hits").number(), 1);
    assert_eq!(json(&saved.search(2, "replacement", 8, || false).unwrap()).get("retained_hits").number(), 0);
    assert!(target.open(62071).attach_index(1, &destination, pin(&receipt), || false).is_err());
}

#[test]
fn base_validation_keeps_session_limits_and_invalid_requests_preserve_the_retained_receipt() {
    let prior = Fixture::new(&[entry(b"large", &[b'x'; 2048])], true); let (index, index_pin) = prior.index();
    let target = Fixture::new(&[entry(b"a", b"needle")], true);
    let limits = SnapshotLimits { max_file_bytes: 64, max_source_bytes: 64, max_document_bytes: 1024, ..Default::default() };
    let mut saved = SavedRepositorySession::open(owner(62080), &target.path, limits, || false).unwrap();
    let destination = target.root.join("too-large-base.fcbd"); let selected = base(&prior.path, &index, index_pin);
    let response = saved.refresh_index(1, selected, &destination, Default::default(), || false).unwrap();
    assert_eq!(response.exit_code(), EXIT_ERROR); let receipt = json(&response);
    assert_eq!(receipt.get("base_archive_digest"), &Json::Null);
    assert_eq!(receipt.get("base_archive_validation_bytes"), &Json::Null);
    assert!(!receipt.get("base_archive_body_verified_on_open").flag());
    assert_eq!(receipt.get("base_index_open_bytes_read"), &Json::Null);
    assert_eq!(receipt.get("member_bytes_read").number(), 0); assert!(!destination.exists());
    for (n, path) in [&target.path, &prior.path, &index].iter().enumerate() {
        assert_eq!(saved.refresh_index(2 + n as u64, selected, path, Default::default(), || false).err(), Some(SavedRepositoryError::InvalidLimits));
        assert_eq!(saved.index_build_receipt(1, || false).unwrap().as_str(), response.as_str());
    }
    let invalid = SavedIndexRefreshBase { max_page_bytes: MAX_PAGED_POSTINGS_BYTES as u64 + 1, ..selected };
    assert_eq!(saved.refresh_index(5, invalid, &destination, Default::default(), || false).err(), Some(SavedRepositoryError::InvalidLimits));
    assert_eq!(saved.last_index_build_attempt(), 5); assert_eq!(saved.last_index_build_operation(), Some(1));
    assert_eq!(saved.index_build_receipt(1, || false).unwrap().as_str(), response.as_str());
}
