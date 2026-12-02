#![forbid(unsafe_code)]
#![cfg(unix)]

//! Bounded selected-passages comparison through the production retained host.
//! These are regression sources; execution belongs to the independent RCH gate.
mod support;

use std::{fs, path::{Path, PathBuf}, sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH}};
use fcb::{ArenaOwnerId, ByteOffset, ByteRange, store::Sha256,
    analysis::comparison::{ComparisonError, MAX_DIFF_RANGE_BYTES}};
use fcb_app::{EXIT_OK, EXIT_PARTIAL, host::{MAX_HOST_TEXT_BYTES, HostResponse,
    reader::{ReaderSession, ReaderSessionError, ReaderComparisonLimits, MAX_READER_SOURCE_BYTES}}};
use support::{Json, parse};

fn owner(value: u64) -> ArenaOwnerId { ArenaOwnerId::new(value).unwrap() }
fn range(start: u64, end: u64) -> ByteRange {
    ByteRange::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap()
}
fn limits() -> ReaderComparisonLimits {
    ReaderComparisonLimits { max_source_bytes: MAX_DIFF_RANGE_BYTES, ..Default::default() }
}
fn json(response: &HostResponse) -> Json { parse(response.as_str().as_bytes()).unwrap() }
fn reader(id: u64, bytes: &[u8]) -> ReaderSession {
    ReaderSession::from_bytes(owner(id), Path::new("retained.bin"), bytes, || false).unwrap()
}
fn file(bytes: &[u8]) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("fcb-range-comparison-{}-{now}-{}",
        std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&root).unwrap();
    let path = root.join("source.rs"); fs::write(&path, bytes).unwrap(); path
}
fn partition(document: &Json, before: &[u8], after: &[u8], a: ByteRange, b: ByteRange) {
    assert_eq!(document.get("command").text(), "compare-ranges");
    assert_eq!(document.get("comparison_scope").text(), "explicit-original-ranges");
    assert_eq!(document.get("max_source_bytes").number(), MAX_DIFF_RANGE_BYTES as u64);
    for (key, selected) in [("before_input_range", a), ("after_input_range", b)] {
        assert_eq!(document.get(key).get("start").number(), selected.start().get());
        assert_eq!(document.get(key).get("end").number(), selected.end().get());
    }
    let mut previous = [a.start().get(), b.start().get()];
    let mut edits = 0;
    let mut reconstructed = Vec::new();
    for (index, span) in document.get("spans").array().iter().enumerate() {
        assert_eq!(span.get("span").number(), index as u64);
        let old = span.get("before_range"); let new = span.get("after_range");
        let starts = [old.get("start").number(), new.get("start").number()];
        let ends = [old.get("end").number(), new.get("end").number()];
        assert_eq!(starts, previous);
        assert!(starts[0] <= ends[0] && ends[0] <= a.end().get());
        assert!(starts[1] <= ends[1] && ends[1] <= b.end().get());
        assert_ne!(starts, ends);
        let old_bytes = &before[starts[0] as usize..ends[0] as usize];
        let new_bytes = &after[starts[1] as usize..ends[1] as usize];
        if span.get("kind").text() == "equal" { assert_eq!(old_bytes, new_bytes); }
        else if span.get("kind").text() == "changed" { edits += old_bytes.len() + new_bytes.len(); }
        else { assert_eq!(span.get("kind").text(), "unresolved"); }
        reconstructed.extend_from_slice(new_bytes);
        previous = ends;
    }
    assert_eq!(previous, [a.end().get(), b.end().get()]);
    assert_eq!(reconstructed, after[b.start().get() as usize..b.end().get() as usize]);
    if document.get("comparison_complete").flag() {
        assert_eq!(document.get("edit_distance").number(), edits as u64);
    }
}

#[test]
fn far_passages_compare_without_recapture_and_keep_full_source_receipts_and_query_authority() {
    let old_start = MAX_HOST_TEXT_BYTES + 97;
    let new_start = MAX_HOST_TEXT_BYTES + 131;
    let mut old = vec![b'a'; old_start]; old.extend_from_slice(b"head OLD tail"); old.extend_from_slice(b"old outside");
    let mut new = vec![b'b'; new_start]; new.extend_from_slice(b"head NEW tail"); new.extend_from_slice(b"new outside");
    let old_path = file(&old); let new_path = file(&new);
    let mut before = ReaderSession::open(owner(12001), &old_path, MAX_READER_SOURCE_BYTES, || false).unwrap();
    let after = ReaderSession::open(owner(12002), &new_path, MAX_READER_SOURCE_BYTES, || false).unwrap();
    let old_pointer = before.capture().bytes().as_ptr(); let new_pointer = after.capture().bytes().as_ptr();
    before.search(17, "OLD", 4, old.len() as u64, || false).unwrap();
    fs::write(&old_path, b"replaced before").unwrap(); fs::write(&new_path, b"replaced after").unwrap();
    let a = range(old_start as u64, old_start as u64 + 13);
    let b = range(new_start as u64, new_start as u64 + 13);
    assert_eq!(before.compare_retained(&after, owner(12003), 1,
        ReaderComparisonLimits { max_source_bytes: MAX_HOST_TEXT_BYTES, ..Default::default() }, || false).err(),
        Some(ReaderSessionError::Comparison(ComparisonError::Limits)));
    let response = before.compare_retained_ranges(&after, owner(12004), 1, a, b, limits(), || false).unwrap();
    assert_eq!(response.exit_code(), EXIT_OK);
    let report = json(&response); partition(&report, &old, &new, a, b);
    assert_eq!(report.get("relation").text(), "different");
    assert_eq!(report.get("edit_distance").number(), 6);
    for (key, source, id) in [("before_source", old.as_slice(), 12001), ("after_source", new.as_slice(), 12002)] {
        assert_eq!(report.get(key).get("owner").number(), id);
        assert_eq!(report.get(key).get("captured_bytes").number(), source.len() as u64);
        assert_eq!(report.get(key).get("capture_sha256").text(), Sha256::digest(source).to_hex());
    }
    assert!(!report.get("source_reopened").flag());
    assert_eq!(report.get("additional_source_bytes_read").number(), 0);
    assert_eq!(before.capture().bytes().as_ptr(), old_pointer);
    assert_eq!(after.capture().bytes().as_ptr(), new_pointer);
    assert_eq!(before.accepted_generation(), Some(17)); assert_eq!(after.accepted_generation(), None);
    assert!(before.copy_hit(17, 0, || false).unwrap().as_str().contains("4f4c44"));
    let partial = before.compare_retained_ranges(&after, owner(12005), 2, a, b,
        ReaderComparisonLimits { max_work: 0, ..limits() }, || false).unwrap();
    assert_eq!(partial.exit_code(), EXIT_PARTIAL);
    let partial = json(&partial); partition(&partial, &old, &new, a, b);
    assert!(!partial.get("comparison_complete").flag());
    assert_eq!(partial.get("comparison_quality").text(), "work-limit");

    // Matching passages do not imply equality of the two surrounding sources.
    let a = range(old_start as u64, old_start as u64 + 5);
    let b = range(new_start as u64, new_start as u64 + 5);
    let equal = json(&before.compare_retained_ranges(&after, owner(12006), 3, a, b, limits(), || false).unwrap());
    partition(&equal, &old, &new, a, b);
    assert_eq!(equal.get("relation").text(), "identical"); assert_ne!(old, new);
    assert_eq!(before.compare_retained_ranges(&after, owner(12007), 4,
        range(0, MAX_DIFF_RANGE_BYTES as u64 + 1), b, limits(), || false).err(),
        Some(ReaderSessionError::Comparison(ComparisonError::Limits)));
}

#[test]
fn empty_points_and_split_utf16_boundaries_stay_exact_original_ranges() {
    let old = [0xff, 0xfe, 0x61, 0, 0, 0xd8, 0, 0xdc, 0xff];
    let new = [0xff, 0xfe, 0x62, 0, 0x61, 0, 0, 0xd8, 0, 0xdc];
    for (index, (a, b)) in [(range(9, 9), range(10, 10)), (range(9, 9), range(5, 9)),
        (range(3, 7), range(10, 10)), (range(3, 7), range(5, 9))].into_iter().enumerate() {
        let first = 12020 + index as u64 * 3;
        let mut before = reader(first, &old); let after = reader(first + 1, &new);
        let response = before.compare_retained_ranges(&after, owner(first + 2), 1, a, b, limits(), || false).unwrap();
        assert_eq!(response.exit_code(), EXIT_OK);
        let report = json(&response); partition(&report, &old, &new, a, b);
        assert_eq!(report.get("relation").text(), if a.len() == b.len() { "identical" } else { "different" });
    }
}

#[test]
fn invalid_ranges_and_shared_generation_rules_preserve_the_retained_pair() {
    let mut before = reader(12050, b"old"); let after = reader(12051, b"new");
    for a in [range(0, 4), range(u64::MAX, u64::MAX)] {
        assert_eq!(before.compare_retained_ranges(&after, owner(12052), 1, a, range(0, 3), limits(), || false).err(),
            Some(ReaderSessionError::Comparison(ComparisonError::InvalidRange)));
    }
    assert_eq!(before.compare_retained_ranges(&after, owner(12053), 1, range(0, 3), range(0, 3),
        ReaderComparisonLimits { max_source_bytes: MAX_DIFF_RANGE_BYTES + 1, ..limits() }, || false).err(),
        Some(ReaderSessionError::Comparison(ComparisonError::Limits)));
    assert_eq!(before.compare_retained_ranges(&after, owner(12054), 1, range(0, 3), range(0, 3), limits(), || true).err(),
        Some(ReaderSessionError::Canceled));
    assert_eq!(before.compare_retained(&after, owner(12055), 1, ReaderComparisonLimits::default(), || false).err(),
        Some(ReaderSessionError::Comparison(ComparisonError::Stale)));
    let whole = before.compare_retained(&after, owner(12056), 2, ReaderComparisonLimits::default(), || false).unwrap();
    assert!(!whole.as_str().contains("comparison_scope"));
    assert_eq!(before.compare_retained_ranges(&after, owner(12057), 2, range(0, 3), range(0, 3), limits(), || false).err(),
        Some(ReaderSessionError::Comparison(ComparisonError::Stale)));
    assert!(before.compare_retained_ranges(&after, owner(12058), 3, range(0, 3), range(0, 3), limits(), || false).is_ok());
    assert_eq!(before.capture().bytes(), b"old"); assert_eq!(after.capture().bytes(), b"new");
}
