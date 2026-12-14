#![forbid(unsafe_code)]
#![cfg(feature = "snapshot")]

//! The same compiled necessary-condition proof must preserve exact Regex
//! results across every saved index layout, decoder domain and frozen scope.

use std::io::Cursor;
use fcb::{ArenaOwnerId, ByteLength};
use fcb::search::{IndexLimits, QueryGeneration, ResourceAllocationId, ResourceBudget};
use fcb::search::snapshot::{SnapshotBytes, SnapshotData, SnapshotEntry, SnapshotLimits};
use fcb::search::snapshot_scope::SnapshotScope;
use fcb::search::snapshot_index::{SnapshotIndex, SnapshotIndexError};
use fcb::search::snapshot_index::paged::{PagedPostings, PagedPostingError};
use fcb::search::paged_snapshot::{PagedSnapshot, PagedSearchError};
use fcb::search::paged_snapshot::regex::{search, search_indexed, SavedRegexFilter, SavedRegexReport};
use fcb::search::regex::{RegexOptions, RegexPattern, MAX_REGEX_SOURCE_BYTES};

fn owner() -> ArenaOwnerId { ArenaOwnerId::new(68101).unwrap() }
fn id(n: u64) -> ResourceAllocationId { ResourceAllocationId::new(n).unwrap() }
fn generation() -> QueryGeneration { QueryGeneration::new(owner(), 1).unwrap() }
fn budget() -> ResourceBudget { ResourceBudget::new(owner(), ByteLength::new(256 * 1024 * 1024)).unwrap() }
fn entry<'a>(path: &'a [u8], bytes: &'a [u8]) -> SnapshotEntry<'a> {
    SnapshotEntry { path, observed_bytes: bytes.len() as u64, data: SnapshotData::Captured(bytes) }
}
fn archive(entries: &[SnapshotEntry<'_>], complete: bool, b: &ResourceBudget, allocation: u64)
    -> PagedSnapshot<Cursor<Vec<u8>>> {
    let limits = SnapshotLimits { max_file_bytes: MAX_REGEX_SOURCE_BYTES + 1, ..Default::default() };
    let encoded = SnapshotBytes::encode(owner(), complete, "saved-regex-index-tests", entries,
        limits, b, id(90), || false).unwrap();
    PagedSnapshot::open(Cursor::new(encoded.bytes().to_vec()), owner(), limits, b,
        id(allocation), || false).unwrap()
}
fn wide(text: &str, little: bool) -> Vec<u8> {
    let mut bytes = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&if little { unit.to_le_bytes() } else { unit.to_be_bytes() });
    }
    bytes
}
fn same_results(actual: &SavedRegexReport, expected: &SavedRegexReport) {
    assert_eq!(actual.is_complete(), expected.is_complete());
    assert_eq!(actual.stats().matches_seen, expected.stats().matches_seen);
    assert_eq!(actual.stats().members, expected.stats().members);
    assert_eq!(actual.stats().captured, expected.stats().captured);
    assert_eq!(actual.stats().unsupported, expected.stats().unsupported);
    assert_eq!(actual.stats().decoded_limited, expected.stats().decoded_limited);
    assert_eq!(actual.skipped_matches(), expected.skipped_matches());
    assert_eq!(actual.has_more_matches(), expected.has_more_matches());
    assert_eq!(actual.next_match_offset(), expected.next_match_offset());
    assert_eq!(actual.hits().len(), expected.hits().len());
    for (left, right) in actual.hits().iter().zip(expected.hits()) {
        assert_eq!(left.target, right.target);
        assert_eq!(left.matched, right.matched);
        assert_eq!(left.scope_occurrence, right.scope_occurrence);
    }
}

#[test]
fn all_saved_layouts_preserve_boolean_branches_encodings_scopes_and_occurrence_windows() {
    let b = budget();
    let little = wide("😀alpha three delta\nbravo four charlie\n", true);
    let big = wide("bravo five delta\n", false);
    let entries = [entry(b"src-other/a", b"alpha outside charlie"),
        entry(b"src/a", b"alpha one charlie\nbravo two delta\n"),
        entry(b"src/b", b"alpha only nope\n"), entry(b"src/c", &little), entry(b"src/d", &big),
        entry(b"src/e", b"\xef\xbb\xbfbravo six charlie\n"), entry(b"src/f", b"filler\0value"),
        entry(b"src/g", b"\xffmalformed"),
        SnapshotEntry { path: b"unavailable", observed_bytes: 10, data: SnapshotData::Unavailable("SOURCE_UNAVAILABLE") }];
    let mut source = archive(&entries, true, &b, 1);
    let forward = SnapshotIndex::build(&mut source, IndexLimits::default(), &b, [id(2), id(3), id(4), id(5)], || false).unwrap();
    let inverse = forward.invert(&b, id(6), || false).unwrap();
    let artifact = inverse.encode_paged(&b, id(7), || false).unwrap();
    let mut pages = PagedPostings::open_pinned(Cursor::new(artifact.bytes()), artifact.digest(),
        source.directory(), 1, &b, id(8), || false).unwrap();
    for syntax in [r"(?:alpha|bravo)[^\n]*(?:charlie|delta)", r"alpha(?: rare)?",
        r"(?:never|.)", r"^.$", r"(?m)^\bbravo\b[^\r\n]*$"] {
        let pattern = RegexPattern::compile(syntax).unwrap();
        for scope in [SnapshotScope::Archive, SnapshotScope::Directory(b"src"),
            SnapshotScope::Member(b"src/c"), SnapshotScope::Member(b"missing")] {
            for (skip_matches, max_matches) in [(0, 20), (1, 2), (0, 0)] {
                let options = RegexOptions { skip_matches, max_matches, ..Default::default() };
                let expected = search(&mut source, scope, generation(), &pattern, options, &b,
                    [id(20), id(23), id(21), id(22)], || false).unwrap();
                for layout in 0..3 {
                    let before = source.load_stats();
                    let filter = match layout {
                        0 => SavedRegexFilter::indexed(&forward, source.directory(), scope, &pattern, &b, id(10), || false),
                        1 => SavedRegexFilter::postings(&inverse, source.directory(), scope, &pattern, &b, id(10), || false),
                        _ => SavedRegexFilter::paged(&mut pages, source.directory(), scope, &pattern, &b, id(10), || false),
                    }.unwrap();
                    assert_eq!(source.load_stats(), before, "filter must never read source payloads");
                    let stats = filter.stats();
                    assert_eq!(stats.eligible_files, stats.candidate_files + stats.fallback_files + stats.excluded_files);
                    let actual = search_indexed(&mut source, generation(), &filter, options, &b,
                        [id(30), id(33), id(31), id(32)], || false).unwrap();
                    same_results(&actual, &expected);
                    assert_eq!(actual.stats().files_searched + stats.excluded_files, expected.stats().files_searched);
                    assert!(actual.stats().verified_bytes <= expected.stats().verified_bytes);
                    if pattern.literal_probe_count() == 0 {
                        assert_eq!(stats.literal_probes, 0); assert_eq!(stats.excluded_files, 0);
                        assert_eq!(stats.page_bytes_read, 0);
                    }
                }
            }
        }
    }
}

#[test]
fn unicode_nul_and_interior_bom_literals_keep_encoding_specific_candidates() {
    let b = budget();
    // Short decoded sources bypass the direct matcher's own literal prefilter,
    // so the comparison below obtains its expected matches from NFA execution.
    let body = "界🙂 a\0b p\u{feff}q alpha alpha";
    assert!(body.len() < 64);
    let utf8 = format!("\u{feff}{body}").into_bytes();
    let little = wide(body, true); let big = wide(body, false);
    let negative_little = wide("quiet text", true); let negative_big = wide("quiet text", false);
    let header_little = wide("plain", true); let header_big = wide("plain", false);
    let entries = [entry(b"a-utf8", &utf8), entry(b"b-le", &little), entry(b"c-be", &big),
        entry(b"d-plain", b"quiet text"), entry(b"e-le", &negative_little), entry(b"f-be", &negative_big),
        entry(b"g-header-utf8", b"\xef\xbb\xbfplain"), entry(b"h-header-le", &header_little),
        entry(b"i-header-be", &header_big)];
    let mut source = archive(&entries, true, &b, 1);
    let forward = SnapshotIndex::build(&mut source, IndexLimits::default(), &b,
        [id(2), id(3), id(4), id(5)], || false).unwrap();
    assert_eq!(forward.stats().indexed_files, entries.len());
    let inverse = forward.invert(&b, id(6), || false).unwrap();
    let artifact = inverse.encode_paged(&b, id(7), || false).unwrap();
    let mut pages = PagedPostings::open_pinned(Cursor::new(artifact.bytes()), artifact.digest(),
        source.directory(), 1, &b, id(8), || false).unwrap();
    for (syntax, matches) in [("界", 3), ("🙂", 3), (r"a\0b", 3), ("p\u{feff}q", 3),
        ("\u{feff}", 3), ("界|absent", 3), ("absent|界", 3), ("(?:界|🙂)alpha", 0),
        ("(?:a\\0b|p\u{feff}q)", 6), ("alpha", 6)] {
        let pattern = RegexPattern::compile(syntax).unwrap();
        let options = RegexOptions { max_matches: 32, ..Default::default() };
        let expected = search(&mut source, SnapshotScope::Archive, generation(), &pattern,
            options, &b, [id(20), id(23), id(21), id(22)], || false).unwrap();
        assert!(expected.is_complete());
        assert_eq!(expected.stats().matches_seen, matches, "{syntax:?}");
        assert!(expected.hits().iter().all(|hit| hit.target.ordinal() < 3),
            "initial BOMs do not become decoded-source matches");
        for layout in 0..3 {
            let before = source.load_stats();
            let filter = match layout {
                0 => SavedRegexFilter::indexed(&forward, source.directory(), SnapshotScope::Archive,
                    &pattern, &b, id(10), || false),
                1 => SavedRegexFilter::postings(&inverse, source.directory(), SnapshotScope::Archive,
                    &pattern, &b, id(10), || false),
                _ => SavedRegexFilter::paged(&mut pages, source.directory(), SnapshotScope::Archive,
                    &pattern, &b, id(10), || false),
            }.unwrap();
            assert_eq!(source.load_stats(), before);
            if syntax == "界" {
                assert_eq!(filter.stats().fallback_files, 6,
                    "one BMP scalar has no three-byte UTF-16 certificate");
                assert_eq!(filter.stats().excluded_files, 2);
            } else if syntax == "🙂" {
                assert_eq!(filter.stats().fallback_files, 0,
                    "a surrogate pair supplies a qualified UTF-16 byte probe");
                assert_eq!(filter.stats().excluded_files, 6);
            }
            let actual = search_indexed(&mut source, generation(), &filter, options, &b,
                [id(30), id(33), id(31), id(32)], || false).unwrap();
            same_results(&actual, &expected);
        }
    }
}

#[test]
fn certified_negatives_save_the_source_budget_and_can_finish_with_no_source_work() {
    let b = budget(); let large = vec![b'x'; 30_000];
    let mut source = archive(&[entry(b"src/a", &large), entry(b"src/b", b"needle1 needle22")], false, &b, 1);
    let index = SnapshotIndex::build(&mut source, IndexLimits::default(), &b, [id(2), id(3), id(4), id(5)], || false).unwrap();
    let pattern = RegexPattern::compile("needle[0-9]+").unwrap();
    let filter = SavedRegexFilter::indexed(&index, source.directory(), SnapshotScope::Directory(b"src"),
        &pattern, &b, id(10), || false).unwrap();
    assert_eq!(filter.stats().excluded_files, 1); assert_eq!(filter.stats().candidate_files, 1);
    let report = search_indexed(&mut source, generation(), &filter,
        RegexOptions { max_bytes_scanned: 16, ..Default::default() }, &b, [id(20), id(23), id(21), id(22)], || false).unwrap();
    assert_eq!(report.stats().matches_seen, 2); assert_eq!(report.stats().byte_limited, 0);
    assert_eq!(report.stats().verified_bytes, 16); assert!(!report.is_complete(), "incomplete folder membership remains partial");
    drop(report); drop(filter);
    let filter = SavedRegexFilter::indexed(&index, source.directory(), SnapshotScope::Member(b"src/a"),
        &pattern, &b, id(10), || false).unwrap();
    let before = source.load_stats();
    let report = search_indexed(&mut source, generation(), &filter, RegexOptions { max_matches: 0,
        max_bytes_scanned: 0, max_transitions: 0, ..Default::default() }, &b,
        [id(20), id(23), id(21), id(22)], || false).unwrap();
    assert!(report.is_complete(), "known singleton closes even in partial inventory");
    assert_eq!(report.stats().files_searched, 0); assert_eq!(report.stats().index.excluded_files, 1);
    assert_eq!(source.load_stats(), before);
}

#[test]
fn unknown_and_uncovered_encodings_keep_direct_verification_and_qualified_failures() {
    let b = budget(); let bytes = wide("alpha target", true);
    let mut source = archive(&[entry(b"a", &bytes), entry(b"b", b"target"), entry(b"c", b"\xffbroken")], true, &b, 1);
    let index = SnapshotIndex::build(&mut source, IndexLimits { max_source_bytes_total: 0, ..Default::default() },
        &b, [id(2), id(3), id(4), id(5)], || false).unwrap();
    let pattern = RegexPattern::compile("target").unwrap();
    let filter = SavedRegexFilter::indexed(&index, source.directory(), SnapshotScope::Archive,
        &pattern, &b, id(10), || false).unwrap();
    assert_eq!(filter.stats().eligible_files, 3); assert_eq!(filter.stats().fallback_files, 3);
    assert_eq!(filter.stats().excluded_files, 0); assert_eq!(filter.stats().literal_probes, 0);
    let report = search_indexed(&mut source, generation(), &filter, RegexOptions::default(), &b,
        [id(20), id(23), id(21), id(22)], || false).unwrap();
    assert_eq!(report.stats().matches_seen, 2); assert_eq!(report.stats().unsupported, 1);
    assert!(!report.is_complete()); assert_eq!(report.stats().verified_bytes, (bytes.len() + 13) as u64);
}

#[test]
fn unbounded_literals_cannot_hide_original_or_decoded_size_refusals() {
    let b = budget();
    let oversized = vec![b'x'; MAX_REGEX_SOURCE_BYTES + 1];
    let expanding = wide(&"界".repeat(MAX_REGEX_SOURCE_BYTES / 3 + 1), true);
    assert!(expanding.len() < MAX_REGEX_SOURCE_BYTES);
    let mut source = archive(&[entry(b"a", &oversized), entry(b"b", &expanding)], true, &b, 1);
    let forward = SnapshotIndex::build(&mut source, IndexLimits { max_source_bytes_per_file: MAX_REGEX_SOURCE_BYTES,
        max_scratch_bytes: 4 * 1024 * 1024, ..Default::default() }, &b, [id(2), id(3), id(4), id(5)], || false).unwrap();
    assert_eq!(forward.stats().indexed_files, 1,
        "the decoded-expansion member must be indexed; the oversized original remains uncovered");
    let inverse = forward.invert(&b, id(6), || false).unwrap();
    let artifact = inverse.encode_paged(&b, id(7), || false).unwrap();
    let mut pages = PagedPostings::open_pinned(Cursor::new(artifact.bytes()), artifact.digest(),
        source.directory(), 1, &b, id(8), || false).unwrap();
    let pattern = RegexPattern::compile("absent.*").unwrap();
    for layout in 0..3 {
        let filter = match layout {
            0 => SavedRegexFilter::indexed(&forward, source.directory(), SnapshotScope::Archive, &pattern, &b, id(10), || false),
            1 => SavedRegexFilter::postings(&inverse, source.directory(), SnapshotScope::Archive, &pattern, &b, id(10), || false),
            _ => SavedRegexFilter::paged(&mut pages, source.directory(), SnapshotScope::Archive, &pattern, &b, id(10), || false),
        }.unwrap();
        assert_eq!(filter.stats().eligible_files, 1); assert_eq!(filter.stats().fallback_files, 1);
        assert_eq!(filter.stats().excluded_files, 0);
        let report = search_indexed(&mut source, generation(), &filter, RegexOptions::default(), &b,
            [id(20), id(23), id(21), id(22)], || false).unwrap();
        assert_eq!(report.stats().byte_limited, 1); assert_eq!(report.stats().decoded_limited, 1);
        assert_eq!(report.stats().matches_seen, 0); assert!(!report.is_complete());
    }
}

#[test]
fn finite_large_members_and_utf16_expansion_use_all_saved_index_layouts() {
    let b = budget();
    let mut large = vec![b'x'; MAX_REGEX_SOURCE_BYTES + 1 - 8]; large.extend_from_slice(b"needle42");
    let expanding = wide(&format!("{}needle99", "界".repeat(MAX_REGEX_SOURCE_BYTES / 3 + 1)), true);
    let mut source = archive(&[entry(b"a", &large), entry(b"b", &expanding)], true, &b, 1);
    let forward = SnapshotIndex::build(&mut source, IndexLimits {
        max_source_bytes_per_file: MAX_REGEX_SOURCE_BYTES, max_scratch_bytes: 4 * 1024 * 1024,
        ..Default::default() }, &b, [id(2), id(3), id(4), id(5)], || false).unwrap();
    assert_eq!(forward.stats().indexed_files, 1, "larger originals retain the uncovered scan route");
    let inverse = forward.invert(&b, id(6), || false).unwrap();
    let artifact = inverse.encode_paged(&b, id(7), || false).unwrap();
    let mut pages = PagedPostings::open_pinned(Cursor::new(artifact.bytes()), artifact.digest(),
        source.directory(), 1, &b, id(8), || false).unwrap();
    for syntax in ["needle[0-9]{1,2}", "absent"] {
        let pattern = RegexPattern::compile(syntax).unwrap();
        let options = RegexOptions { max_bytes_scanned: 4 * 1024 * 1024, ..Default::default() };
        let expected = search(&mut source, SnapshotScope::Archive, generation(), &pattern,
            options, &b, [id(20), id(23), id(21), id(22)], || false).unwrap();
        assert!(expected.is_complete());
        assert_eq!(expected.stats().streamed_files, 2);
        assert_eq!(expected.stats().matches_seen, if syntax == "absent" { 0 } else { 2 });
        for layout in 0..3 {
            let filter = match layout {
                0 => SavedRegexFilter::indexed(&forward, source.directory(), SnapshotScope::Archive,
                    &pattern, &b, id(10), || false),
                1 => SavedRegexFilter::postings(&inverse, source.directory(), SnapshotScope::Archive,
                    &pattern, &b, id(10), || false),
                _ => SavedRegexFilter::paged(&mut pages, source.directory(), SnapshotScope::Archive,
                    &pattern, &b, id(10), || false),
            }.unwrap();
            assert_eq!(filter.stats().eligible_files, 2);
            assert_eq!(filter.stats().fallback_files, 1);
            let actual = search_indexed(&mut source, generation(), &filter, options, &b,
                [id(30), id(33), id(31), id(32)], || false).unwrap();
            same_results(&actual, &expected);
            if syntax == "absent" {
                assert_eq!(actual.stats().index.excluded_files, 1);
                assert_eq!(actual.stats().verified_bytes, large.len() as u64);
                assert_eq!(actual.stats().streamed_files, 1);
            } else { assert_eq!(actual.stats().streamed_files, 2); }
            drop(actual); drop(filter);
            if syntax == "absent" {
                let filter = match layout {
                    0 => SavedRegexFilter::indexed(&forward, source.directory(), SnapshotScope::Member(b"b"),
                        &pattern, &b, id(10), || false),
                    1 => SavedRegexFilter::postings(&inverse, source.directory(), SnapshotScope::Member(b"b"),
                        &pattern, &b, id(10), || false),
                    _ => SavedRegexFilter::paged(&mut pages, source.directory(), SnapshotScope::Member(b"b"),
                        &pattern, &b, id(10), || false),
                }.unwrap();
                let before = source.load_stats();
                let negative = search_indexed(&mut source, generation(), &filter, RegexOptions {
                    max_bytes_scanned: 0, max_transitions: 0, ..options
                }, &b, [id(30), id(33), id(31), id(32)], || false).unwrap();
                assert!(negative.is_complete());
                assert_eq!(negative.stats().index.excluded_files, 1);
                assert_eq!(negative.stats().verified_bytes, 0);
                assert_eq!(negative.stats().streamed_files, 0);
                assert_eq!(source.load_stats(), before);
            }
        }
    }
}

#[test]
fn changed_pages_cancellation_admission_and_archive_identity_never_publish_partial_proofs() {
    let b = budget(); let mut source = archive(&[entry(b"a", b"needle banana")], true, &b, 1);
    let forward = SnapshotIndex::build(&mut source, IndexLimits::default(), &b, [id(2), id(3), id(4), id(5)], || false).unwrap();
    let inverse = forward.invert(&b, id(6), || false).unwrap();
    let artifact = inverse.encode_paged(&b, id(7), || false).unwrap();
    let mut bytes = artifact.bytes().to_vec(); let body = 32 + artifact.manifest_bytes(); bytes[body] ^= 1;
    let mut pages = PagedPostings::open_pinned(Cursor::new(bytes), artifact.digest(),
        source.directory(), 1, &b, id(8), || false).unwrap();
    let pattern = RegexPattern::compile("needle").unwrap(); let before = source.load_stats();
    assert!(matches!(SavedRegexFilter::paged(&mut pages, source.directory(), SnapshotScope::Archive,
        &pattern, &b, id(10), || false), Err(PagedSearchError::PagedIndex(PagedPostingError::ChangedPage))));
    assert_eq!(source.load_stats(), before);
    let baseline = b.accounting().reserved().get();
    assert!(matches!(SavedRegexFilter::postings(&inverse, source.directory(), SnapshotScope::Archive,
        &pattern, &b, id(10), || b.accounting().reserved().get() > baseline), Err(PagedSearchError::Canceled)));
    assert_eq!(b.accounting().reserved().get(), baseline);
    let tiny = ResourceBudget::new(owner(), ByteLength::new(1)).unwrap();
    assert!(matches!(SavedRegexFilter::indexed(&forward, source.directory(), SnapshotScope::Archive,
        &pattern, &tiny, id(10), || false), Err(PagedSearchError::ResourceDenied)));
    assert_eq!(source.load_stats(), before);
    let filter = SavedRegexFilter::indexed(&forward, source.directory(), SnapshotScope::Archive,
        &pattern, &b, id(10), || false).unwrap();
    let mut other = archive(&[entry(b"a", b"different")], true, &b, 40);
    assert!(matches!(search_indexed(&mut other, generation(), &filter, RegexOptions::default(), &b,
        [id(20), id(23), id(21), id(22)], || false), Err(PagedSearchError::Index(SnapshotIndexError::SourceMismatch))));
    assert_eq!(other.load_stats().loaded_members, 0);
}
