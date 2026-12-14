#![forbid(unsafe_code)]
#![cfg(feature = "snapshot")]

//! Saved Regex must search full admitted members with bounded payload memory,
//! publish only digest-qualified complete matches and preserve both coordinates.

use std::{cell::{Cell, RefCell}, io::{self, Cursor, Read, Seek, SeekFrom}, rc::Rc};
use fcb::{ArenaOwnerId, ByteLength};
use fcb::search::{QueryGeneration, ResourceAllocationId, ResourceBudget};
use fcb::search::snapshot::{SnapshotBytes, SnapshotData, SnapshotEntry, SnapshotLimits};
use fcb::search::snapshot_scope::SnapshotScope;
use fcb::search::paged_snapshot::{PagedCapture, PagedMemberData, PagedSearchError, PagedSnapshot, PagedSnapshotError};
use fcb::search::paged_snapshot::regex::search;
use fcb::search::regex::{RegexOptions, RegexPattern, MAX_REGEX_SOURCE_BYTES};

fn owner() -> ArenaOwnerId { ArenaOwnerId::new(68102).unwrap() }
fn id(n: u64) -> ResourceAllocationId { ResourceAllocationId::new(n).unwrap() }
fn ids() -> [ResourceAllocationId; 4] { [id(10), id(11), id(12), id(13)] }
fn options() -> RegexOptions { RegexOptions { max_bytes_scanned: 32 * 1024 * 1024, ..Default::default() } }
fn generation() -> QueryGeneration { QueryGeneration::new(owner(), 2).unwrap() }
fn budget() -> ResourceBudget { ResourceBudget::new(owner(), ByteLength::new(128 * 1024 * 1024)).unwrap() }
fn limits() -> SnapshotLimits { SnapshotLimits { max_file_bytes: 32 * 1024 * 1024, ..Default::default() } }
fn entry<'a>(path: &'a [u8], bytes: &'a [u8]) -> SnapshotEntry<'a> {
    SnapshotEntry { path, observed_bytes: bytes.len() as u64, data: SnapshotData::Captured(bytes) }
}
fn encoded(entries: &[SnapshotEntry<'_>], budget: &ResourceBudget) -> Vec<u8> {
    SnapshotBytes::encode(owner(), true, "saved-large-regex-tests", entries, limits(), budget,
        id(90), || false).unwrap().bytes().to_vec()
}
fn archive(entries: &[SnapshotEntry<'_>], budget: &ResourceBudget) -> PagedSnapshot<Cursor<Vec<u8>>> {
    PagedSnapshot::open(Cursor::new(encoded(entries, budget)), owner(), limits(), budget,
        id(1), || false).unwrap()
}
fn wide(text: &str, little: bool) -> Vec<u8> {
    let mut bytes = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&if little { unit.to_le_bytes() } else { unit.to_be_bytes() });
    }
    bytes
}

#[test]
fn empty_and_bom_only_members_finish_without_inventing_decoded_source() {
    let b = budget();
    let entries = [entry(b"a", b""), entry(b"b", b"\xef\xbb\xbf"),
        entry(b"c", b"\xff\xfe"), entry(b"d", b"\xfe\xff")];
    let mut source = archive(&entries, &b);
    let pattern = RegexPattern::compile("needle").unwrap();
    let report = search(&mut source, SnapshotScope::Archive, generation(), &pattern,
        options(), &b, ids(), || false).unwrap();
    assert!(report.is_complete()); assert_eq!(report.stats().matches_seen, 0);
    assert_eq!((report.stats().files_searched, report.stats().streamed_files), (4, 4));
    assert_eq!(report.stats().verified_bytes, 7);
    assert_eq!(report.stats().scanned_bytes, 7);
}

#[test]
fn late_bom_matches_cross_stream_boundaries_and_page_across_members() {
    let b = budget();
    let start = MAX_REGEX_SOURCE_BYTES + 16 * 1024 - 2;
    let mut bytes = b"\xef\xbb\xbf".to_vec();
    bytes.extend_from_slice("😀".as_bytes());
    bytes.resize(start, b'x');
    bytes.extend_from_slice(b"needle42\nneedle7\n");
    bytes.resize(bytes.len() + 257, b'x');
    let entries = [entry(b"src-other/a", b"needle00"), entry(b"src/a", &bytes),
        entry(b"src/b", b"needle8 needle99")];
    let mut source = archive(&entries, &b);
    let pattern = RegexPattern::compile("needle[0-9]{1,2}").unwrap();
    let report = search(&mut source, SnapshotScope::Directory(b"src"), generation(), &pattern,
        options(), &b, ids(), || false).unwrap();
    assert!(report.is_complete());
    assert_eq!(report.max_match_scalars(), Some(8));
    assert_eq!((report.stats().files_searched, report.stats().streamed_files), (2, 2));
    assert_eq!(report.stats().matches_seen, 4);
    assert_eq!(report.stats().verified_bytes, bytes.len() as u64 + b"needle8 needle99".len() as u64);
    assert!(report.stats().peak_source_bytes <= 64 * 1024);
    let matched = report.hits()[0].matched;
    assert_eq!((matched.original_byte_range.start().get(), matched.original_byte_range.end().get()),
        (start as u64, start as u64 + 8));
    assert_eq!((matched.decoded_range.start().get(), matched.decoded_range.end().get()),
        (start as u64 - 3, start as u64 + 5));
    let target = report.hits()[0].target;
    let retained = PagedCapture::open_hit(&mut source, target, generation(), &b,
        [id(20), id(21)], || false).unwrap();
    assert_eq!(retained.hit_bytes(target).unwrap(), b"needle42");
    drop(retained); drop(report);

    let page = search(&mut source, SnapshotScope::Directory(b"src"), generation(), &pattern,
        RegexOptions { skip_matches: 1, max_matches: 2, ..options() }, &b,
        ids(), || false).unwrap();
    assert!(page.is_complete());
    assert_eq!(page.stats().matches_seen, 4);
    assert_eq!(page.hits().iter().map(|h| (h.target.ordinal(), h.scope_occurrence, h.matched.occurrence_id))
        .collect::<Vec<_>>(), [(1, 2, 2), (2, 3, 1)]);
    assert_eq!(page.next_match_offset(), Some(3));
    drop(page);
    let count = search(&mut source, SnapshotScope::Directory(b"src"), generation(), &pattern,
        RegexOptions { max_matches: 0, ..options() }, &b, ids(), || false).unwrap();
    assert!(count.is_complete()); assert_eq!(count.stats().matches_seen, 4);
    assert!(count.hits().is_empty());
}

#[test]
fn utf16_original_and_decoded_large_domains_keep_exact_coordinates() {
    for little in [true, false] {
        for expanding in [false, true] {
            let b = budget();
            let prefix = if expanding { "界".repeat(MAX_REGEX_SOURCE_BYTES / 3 + 8) }
                else { "x".repeat(MAX_REGEX_SOURCE_BYTES / 2 + 8) };
            let text = format!("{prefix}😀needle99");
            let bytes = wide(&text, little);
            if expanding { assert!(bytes.len() < MAX_REGEX_SOURCE_BYTES && text.len() > MAX_REGEX_SOURCE_BYTES); }
            else { assert!(bytes.len() > MAX_REGEX_SOURCE_BYTES); }
            let mut source = archive(&[entry(b"wide", &bytes)], &b);
            let pattern = RegexPattern::compile("😀needle[0-9]{2}").unwrap();
            let report = search(&mut source, SnapshotScope::Archive, generation(), &pattern,
                options(), &b, ids(), || false).unwrap();
            assert!(report.is_complete(), "little={little}, expanding={expanding}");
            assert_eq!(report.stats().matches_seen, 1);
            assert_eq!(report.stats().decoded_limited, 0);
            assert_eq!(report.stats().streamed_files, 1);
            assert!(report.stats().peak_source_bytes <= 64 * 1024);
            let matched = report.hits()[0].matched;
            let original_start = 2 + prefix.encode_utf16().count() as u64 * 2;
            assert_eq!((matched.original_byte_range.start().get(), matched.original_byte_range.end().get()),
                (original_start, bytes.len() as u64));
            assert_eq!((matched.decoded_range.start().get(), matched.decoded_range.end().get()),
                (prefix.len() as u64, text.len() as u64));
        }
    }
}

#[test]
fn unbounded_patterns_keep_complete_capture_limits_and_small_member_results() {
    let b = budget();
    let mut large = vec![b'x'; MAX_REGEX_SOURCE_BYTES + 1]; large.extend_from_slice(b"needle42");
    let expanded = wide(&format!("{}needle42", "界".repeat(MAX_REGEX_SOURCE_BYTES / 3 + 8)), true);
    assert!(expanded.len() < MAX_REGEX_SOURCE_BYTES);
    let mut source = archive(&[entry(b"a", &large), entry(b"b", &expanded), entry(b"c", b"needle42")], &b);
    let pattern = RegexPattern::compile("needle[0-9]+").unwrap();
    let report = search(&mut source, SnapshotScope::Archive, generation(), &pattern,
        options(), &b, ids(), || false).unwrap();
    assert!(!report.is_complete()); assert_eq!(report.max_match_scalars(), None);
    assert_eq!((report.stats().byte_limited, report.stats().decoded_limited), (1, 1));
    assert_eq!(report.stats().streamed_files, 0);
    assert_eq!(report.stats().matches_seen, 1); assert_eq!(report.hits()[0].target.ordinal(), 2);
}

#[test]
fn whole_member_byte_admission_and_work_cutoffs_never_publish_prefix_matches() {
    let b = budget();
    let mut bytes = b"needle42 ".repeat(512); bytes.resize(MAX_REGEX_SOURCE_BYTES + 64, b'x');
    let mut source = archive(&[entry(b"a", &bytes), entry(b"b", b"needle7")], &b);
    let pattern = RegexPattern::compile("needle[0-9]{1,2}").unwrap();
    let report = search(&mut source, SnapshotScope::Archive, generation(), &pattern,
        RegexOptions { max_transitions: 1024, ..options() }, &b, ids(), || false).unwrap();
    assert!(!report.is_complete());
    assert!(report.hits().is_empty()); assert_eq!(report.stats().matches_seen, 0);
    assert_eq!(report.stats().files_searched, 0); assert_eq!(report.stats().work_limited, 2);
    assert_eq!(report.stats().verified_bytes, bytes.len() as u64);
    assert!(report.stats().scanned_bytes < report.stats().verified_bytes);
    assert!(report.stats().transitions <= 1024);
    assert!(report.stats().peak_source_bytes <= 64 * 1024);
    drop(report);
    let before = source.load_stats();
    let report = search(&mut source, SnapshotScope::Archive, generation(), &pattern,
        RegexOptions { max_bytes_scanned: 7, ..options() }, &b, ids(), || false).unwrap();
    assert_eq!(report.stats().byte_limited, 1);
    assert_eq!(report.stats().matches_seen, 1);
    assert_eq!(report.hits()[0].scope_occurrence, 1);
    assert_eq!(report.hits()[0].target.ordinal(), 1);
    assert_eq!(source.load_stats().bytes_read - before.bytes_read, 7);
}

#[derive(Clone)]
struct SharedInput {
    bytes: Rc<RefCell<Cursor<Vec<u8>>>>,
    calls: Rc<Cell<usize>>,
}
impl Read for SharedInput {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        self.calls.set(self.calls.get() + 1);
        self.bytes.borrow_mut().read(into)
    }
}
impl Seek for SharedInput {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> { self.bytes.borrow_mut().seek(position) }
}

#[test]
fn incomplete_regex_work_and_invalid_text_still_verify_the_entire_saved_member() {
    for invalid_text in [false, true] {
        let b = budget();
        let mut bytes = b"needle42 ".repeat(4096);
        if invalid_text { bytes[20_000] = 0xff; }
        bytes.resize(MAX_REGEX_SOURCE_BYTES + 128, b'x');
        let input = SharedInput { bytes: Rc::new(RefCell::new(Cursor::new(encoded(&[entry(b"a", &bytes)], &b)))),
            calls: Rc::new(Cell::new(0)) };
        let mut source = PagedSnapshot::open(input.clone(), owner(), limits(), &b, id(1), || false).unwrap();
        let PagedMemberData::Captured { archive_offset, byte_length, .. } = source.directory().member(0).unwrap().data
            else { panic!("captured fixture") };
        input.bytes.borrow_mut().get_mut()[archive_offset as usize + byte_length - 1] ^= 1;
        let pattern = RegexPattern::compile("needle[0-9]{1,2}").unwrap();
        let options = RegexOptions { max_transitions: if invalid_text { 64 * 1024 * 1024 } else { 1024 },
            ..options() };
        let baseline = b.accounting().reserved();
        let result = search(&mut source, SnapshotScope::Archive, generation(), &pattern,
            options, &b, ids(), || false);
        assert!(matches!(result, Err(PagedSearchError::Archive(PagedSnapshotError::Changed))));
        assert_eq!(b.accounting().reserved(), baseline);
    }
}

#[test]
fn cancellation_releases_stream_state_without_publishing_or_draining() {
    let b = budget();
    let bytes = vec![b'x'; MAX_REGEX_SOURCE_BYTES + 128];
    let input = SharedInput { bytes: Rc::new(RefCell::new(Cursor::new(encoded(&[entry(b"a", &bytes)], &b)))),
        calls: Rc::new(Cell::new(0)) };
    let mut source = PagedSnapshot::open(input.clone(), owner(), limits(), &b, id(1), || false).unwrap();
    let pattern = RegexPattern::compile("needle[0-9]{1,2}").unwrap();
    let baseline = b.accounting().reserved();
    let before = input.calls.get();
    let result = search(&mut source, SnapshotScope::Archive, generation(), &pattern,
        options(), &b, ids(), || input.calls.get() > before);
    assert!(matches!(result, Err(PagedSearchError::Canceled)));
    assert!(source.load_stats().bytes_read < bytes.len() as u64);
    assert_eq!(b.accounting().reserved(), baseline);
}
