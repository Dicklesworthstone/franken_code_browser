#![forbid(unsafe_code)]

//! Public-route regression cases for bounded inverted capture candidates.
//! The independent strict-RCH verifier must execute these before qualification.

use std::{panic::{AssertUnwindSafe, catch_unwind}, sync::Arc};
use fcb_core::{ArenaOwnerId, ByteLength, FileId, QueryGeneration, ResourceAllocationId,
    ResourceBudget, SourceRevision};
use fcb_search::{EphemeralIndex, IndexError, IndexLimits, IndexedQuery,
    IndexedQueryState, IndexedSearchReport, ManifestLimits, MembershipState,
    ParsedQuery, QueryOptions, ReferenceScanOracle, SearchDocument, SearchManifest,
    SearchManifestId, SearchMode, UnicodeNormalization};
use fcb_search::index::export::{OwnedEphemeralIndex, OwnedIndexBuilder, SourceRetentionLimits};
use fcb_search::indexed_query::OwnedIndexedQuery;
use fcb_source::{CaptureRequest, CompleteCapture};

fn owner() -> ArenaOwnerId { ArenaOwnerId::new(811).unwrap() }
fn allocation(id: u64) -> ResourceAllocationId { ResourceAllocationId::new(id).unwrap() }
fn generation() -> QueryGeneration { QueryGeneration::new(owner(), 1).unwrap() }
fn options() -> QueryOptions { QueryOptions::new(generation()).with_max_matches(50) }
fn budget() -> ResourceBudget { ResourceBudget::new(owner(), ByteLength::new(64 * 1024 * 1024)).unwrap() }
fn capture(file: u64, bytes: &[u8]) -> CompleteCapture {
    CompleteCapture::new(CaptureRequest::new(FileId::new(owner(), file).unwrap(),
        SourceRevision::new(owner(), 1).unwrap()).unwrap(),
        ByteLength::new(bytes.len() as u64), Arc::from(bytes)).unwrap()
}
fn documents(captures: &[CompleteCapture]) -> Vec<SearchDocument<'_>> {
    captures.iter().map(|capture|
        SearchDocument::new(capture.request().file(), "src/file.rs", capture)).collect()
}
fn index<'a>(documents: &'a [SearchDocument<'a>], limits: IndexLimits, budget: &ResourceBudget)
    -> EphemeralIndex<'a> {
    let manifest = SearchManifest::new(SearchManifestId::new(owner(), 1).unwrap(),
        documents, &[], MembershipState::Closed, ManifestLimits::default()).unwrap();
    EphemeralIndex::build(manifest, limits, budget, allocation(1), || false).unwrap()
}
fn finish(mut query: OwnedIndexedQuery, index: &OwnedEphemeralIndex) -> IndexedSearchReport<'static> {
    let mut steps = 0;
    while !query.report().is_terminal() {
        query.step(index, 1, generation(), || false).unwrap();
        steps += 1;
        assert!(steps < index.captured_files() * 8 + 32, "cursor must make bounded progress");
    }
    query.into_report()
}

#[test]
fn sparse_last_file_needs_only_gap_and_verifier_quanta_across_many_posting_runs() {
    let captures: Vec<_> = (1..=2048).map(|file| capture(file,
        if file == 2048 { b"unique_marker" } else { b"ordinary source contents" })).collect();
    let documents = documents(&captures);
    let budget = budget();
    let index = index(&documents, IndexLimits::default(), &budget);
    let query = ParsedQuery::parse("unique_marker").unwrap();
    let oracle = ReferenceScanOracle::scan_collection(&documents, &query, &options()).unwrap();
    let mut cursor = IndexedQuery::new(&index, &query, options(), &budget, allocation(2)).unwrap();
    let gap = cursor.step(1, generation(), || false).unwrap();
    assert_eq!(gap.examined_files(), captures.len() - 1);
    assert_eq!(gap.scan_attempts(), 0);
    assert_eq!(gap.state(), IndexedQueryState::Running);
    let report = cursor.step(1, generation(), || false).unwrap();
    assert!(report.is_complete(), "one gap proof plus one verifier quantum must finish");
    assert_eq!(report.examined_files(), captures.len());
    assert_eq!(report.skipped_by_index(), captures.len() - 1);
    assert_eq!(report.scan_attempts(), 1);
    ReferenceScanOracle::verify_oracle_match(report.capture_results(), &oracle).unwrap();
}

#[test]
fn sparse_owned_admission_uses_posting_runs_and_does_not_allocate_file_sized_results() {
    let captures: Vec<_> = (1..=2048).map(|file| capture(file, b"ordinary source contents")).collect();
    let documents = documents(&captures);
    let budget = budget();
    let owned = index(&documents, IndexLimits::default(), &budget)
        .into_owned(SourceRetentionLimits::default(), &budget, allocation(2), || false).unwrap();
    // A full unsupported-ID array for these valid UTF-8 captures would exceed
    // this independent result budget before a worker can search a single file.
    let query_budget = ResourceBudget::new(owner(), ByteLength::new(64 * 1024)).unwrap();
    let mut checks = 0usize;
    let cursor = OwnedIndexedQuery::new(&owned, ParsedQuery::parse("unique_marker").unwrap(),
        options(), &query_budget, [allocation(3), allocation(4)], || {
            checks += 1;
            false
        }).unwrap();
    assert!(checks < 128, "unscoped admission walked the capture universe: {checks}");
    let report = finish(cursor, &owned);
    assert!(report.is_complete());
    assert_eq!(report.scan_attempts(), 0);
    assert_eq!(report.skipped_by_index(), captures.len());
    assert!(report.capture_results().matches.is_empty());
}

#[test]
fn explicit_scopes_intersect_candidates_before_counting_and_window_retention() {
    let captures: Vec<_> = (1..=90).map(|file| capture(file,
        if file % 5 == 0 { b"needle needle needle" } else { b"ordinary contents" })).collect();
    let documents = documents(&captures);
    let selected: Vec<_> = documents.iter().filter(|doc| doc.file_id.get() % 3 == 0).cloned().collect();
    let budget = budget();
    let owned = index(&documents, IndexLimits::default(), &budget)
        .into_owned(SourceRetentionLimits::default(), &budget, allocation(2), || false).unwrap();
    let query = ParsedQuery::parse("needle").unwrap();
    let oracle = ReferenceScanOracle::scan_collection(&selected, &query,
        &options().with_max_matches(100)).unwrap();
    let cursor = OwnedIndexedQuery::new_scoped_window(&owned, query,
        options().with_max_matches(2), |file| file.get() % 3 == 0, 4, true,
        &budget, [allocation(3), allocation(4)], || false).unwrap();
    let report = finish(cursor, &owned);
    assert!(report.is_complete());
    assert_eq!(report.known_files(), selected.len());
    assert_eq!(report.examined_files(), selected.len());
    assert_eq!(report.capture_results().total_matches_counted, oracle.total_matches_counted);
    assert_eq!(report.capture_results().matches.len(), 2);
    for (actual, expected) in report.capture_results().matches.iter().zip(&oracle.matches[4..6]) {
        assert_eq!(actual.file_id, expected.file_id);
        assert_eq!(actual.original_byte_range, expected.original_byte_range);
        assert_eq!(actual.occurrence_id, expected.occurrence_id);
    }
    assert_eq!(report.scan_attempts(), 6);
    assert_eq!(report.skipped_by_index(), selected.len() - 6);
}

#[test]
fn empty_scopes_and_unavailable_members_keep_exact_completeness() {
    let captures = [capture(1, b"needle"), capture(2, b"absent"), capture(4, b"needle")];
    let documents = documents(&captures);
    let unavailable = [FileId::new(owner(), 3).unwrap(), FileId::new(owner(), 6).unwrap()];
    let budget = budget();
    let manifest = SearchManifest::new(SearchManifestId::new(owner(), 1).unwrap(),
        &documents, &unavailable, MembershipState::Closed, ManifestLimits::default()).unwrap();
    let owned = EphemeralIndex::build(manifest, IndexLimits::default(), &budget,
        allocation(1), || false).unwrap()
        .into_owned(SourceRetentionLimits::default(), &budget, allocation(2), || false).unwrap();
    let empty = OwnedIndexedQuery::new_scoped_counting(&owned, ParsedQuery::parse("needle").unwrap(),
        options(), |_| false, &budget, [allocation(3), allocation(4)], || false).unwrap();
    let empty = finish(empty, &owned);
    assert!(empty.is_complete());
    assert_eq!(empty.known_files(), 0);
    assert_eq!(empty.scan_attempts(), 0);
    drop(empty);
    let even = OwnedIndexedQuery::new_scoped_counting(&owned, ParsedQuery::parse("needle").unwrap(),
        options(), |file| file.get() % 2 == 0, &budget,
        [allocation(3), allocation(4)], || false).unwrap();
    let even = finish(even, &owned);
    assert!(!even.is_complete());
    assert_eq!(even.known_files(), 3);
    assert_eq!(even.examined_files(), 2);
    assert_eq!(even.capture_results().matches.len(), 1);
    assert_eq!(even.capture_results().matches[0].file_id.get(), 4);
}

fn utf16(text: &str) -> Vec<u8> {
    let mut bytes = vec![0xff, 0xfe];
    for unit in text.encode_utf16() { bytes.extend_from_slice(&unit.to_le_bytes()); }
    bytes
}

#[test]
fn raw_case_normalized_encoding_and_metadata_routes_match_the_direct_oracle() {
    let captures = [
        capture(1, b"ordinary contents"),
        capture(2, b"NEEDLE needle"),
        capture(3, "Kelvin \u{212a}elvin".as_bytes()),
        capture(4, "Straße café cafe\u{301}".as_bytes()),
        capture(5, b"prefix\xffneedle"),
        capture(6, &utf16("needle NEEDLE")),
        capture(7, b"abcXbcd needle tail"),
    ];
    let paths = ["src/a.rs", "src/b.rs", "excluded/c.py", "src/d.rs",
        "src/bad.rs", "src/wide.rs", "excluded/e.py"];
    let documents: Vec<_> = captures.iter().zip(paths).map(|(capture, path)|
        SearchDocument::new(capture.request().file(), path, capture)).collect();
    for limits in [IndexLimits::default(),
        IndexLimits { max_source_bytes_per_file: 4, ..IndexLimits::default() }] {
        let budget = budget();
        let index = index(&documents, limits, &budget);
        for mode in [SearchMode::RawBytes, SearchMode::default(),
            SearchMode::DecodedText { case_sensitive: false, normalization: UnicodeNormalization::Exact },
            SearchMode::DecodedText { case_sensitive: false, normalization: UnicodeNormalization::CaseFold },
            SearchMode::DecodedText { case_sensitive: false, normalization: UnicodeNormalization::Canonical }] {
            for raw in ["needle", "NEEDLE", "kelvin", "ss", "café", "a", "ab", "abcd",
                "needle abcXbcd", "needle -tail", "needle path:src/", "needle -path:excluded/", "needle lang:rust"] {
                let query = ParsedQuery::parse(raw).unwrap();
                for max_matches in [0, 1, 50] {
                    let options = options().with_mode(mode).with_max_matches(max_matches);
                    let oracle = ReferenceScanOracle::scan_collection(&documents, &query, &options).unwrap();
                    let report = index.search(&query, options, &budget, allocation(2), || false).unwrap();
                    ReferenceScanOracle::verify_oracle_match(report.capture_results(), &oracle)
                        .unwrap_or_else(|error| panic!("{raw:?}, {mode:?}, limit={max_matches}: {error}"));
                }
            }
        }
    }
}

#[test]
fn canceled_cursor_and_panicking_borrowed_view_restore_owned_candidate_storage() {
    let captures = [capture(1, b"ordinary contents"), capture(2, b"needle needle")];
    let documents = documents(&captures);
    let budget = budget();
    let mut owned = index(&documents, IndexLimits::default(), &budget)
        .into_owned(SourceRetentionLimits::default(), &budget, allocation(2), || false).unwrap();
    let mut cursor = OwnedIndexedQuery::new(&owned, ParsedQuery::parse("needle").unwrap(),
        options(), &budget, [allocation(3), allocation(4)], || false).unwrap();
    let mut checks = 0;
    cursor.step(&owned, 1, generation(), || {
        checks += 1;
        checks == 3 // after admission, while advancing candidate metadata
    }).unwrap();
    assert_eq!(cursor.report().state(), IndexedQueryState::Canceled);
    drop(cursor);
    let panic = catch_unwind(AssertUnwindSafe(|| {
        let _: Result<(), IndexError> = owned.with_index(&budget, allocation(5), || false, |view| {
            let report = view.search(&ParsedQuery::parse("needle").unwrap(), options(),
                &budget, allocation(6), || false).unwrap();
            assert_eq!(report.capture_results().matches.len(), 2);
            panic!("worker callback failed before publication");
        });
    }));
    assert!(panic.is_err());
    let cursor = OwnedIndexedQuery::new(&owned, ParsedQuery::parse("needle").unwrap(),
        options(), &budget, [allocation(3), allocation(4)], || false).unwrap();
    let report = finish(cursor, &owned);
    assert!(report.is_complete());
    assert_eq!(report.scan_attempts(), 1);
    assert_eq!(report.skipped_by_index(), 1);
    assert_eq!(report.capture_results().matches.len(), 2);
}

#[test]
fn incrementally_built_candidates_match_borrowed_queries_without_a_global_rebuild() {
    let captures: Vec<_> = (1..=400).map(|file| capture(file,
        if file % 79 == 0 { b"needle NEEdle needle" } else { b"ordinary source contents" })).collect();
    let documents = documents(&captures);
    let budget = budget();
    let mut builder = OwnedIndexBuilder::new(SearchManifestId::new(owner(), 2).unwrap(),
        SourceRetentionLimits { max_files: captures.len(), max_source_bytes: 32 * 1024,
            max_path_bytes: captures.len() * "src/file.rs".len() },
        IndexLimits::default(), &budget, allocation(1), allocation(2), || false).unwrap();
    for capture in &captures {
        builder.push_capture(capture, "src/file.rs", &budget, allocation(3), || false).unwrap();
    }
    let owned = builder.finish(MembershipState::Closed, || false).unwrap();
    let options = options().with_mode(SearchMode::DecodedText {
        case_sensitive: false, normalization: UnicodeNormalization::Exact });
    let query = ParsedQuery::parse("needle").unwrap();
    let oracle = ReferenceScanOracle::scan_collection(&documents, &query, &options).unwrap();
    let cursor = OwnedIndexedQuery::new(&owned, query, options, &budget,
        [allocation(3), allocation(4)], || false).unwrap();
    let report = finish(cursor, &owned);
    assert!(report.is_complete());
    assert_eq!(report.scan_attempts(), 5);
    ReferenceScanOracle::verify_oracle_match(report.capture_results(), &oracle).unwrap();
}

#[test]
fn sparse_mixed_utf16_workspace_skips_to_first_hit_in_one_document_quantum() {
    fn encode(text: &str, little: bool) -> Vec<u8> {
        std::iter::once(0xfeff).chain(text.encode_utf16())
            .flat_map(|u| if little { u.to_le_bytes() } else { u.to_be_bytes() }).collect()
    }
    let captures: Vec<_> = (1..=1024).map(|file| {
        let text = if file >= 1022 { "🦀ZEBRA" } else { "ordinary contents" };
        if file == 1024 { capture(file, text.as_bytes()) }
        else { capture(file, &encode(text, file % 2 == 0)) }
    }).collect();
    let documents = documents(&captures);
    let budget = budget();
    let index = index(&documents, IndexLimits::default(), &budget);
    for (needle, mode) in [
        ("🦀", SearchMode::default()),
        ("ZEBRA", SearchMode::default()),
        ("zebra", SearchMode::DecodedText { case_sensitive: false, normalization: UnicodeNormalization::Exact }),
    ] {
        let query = ParsedQuery::parse(needle).unwrap();
        let options = options().with_mode(mode);
        let oracle = ReferenceScanOracle::scan_collection(&documents, &query, &options).unwrap();
        let mut cursor = IndexedQuery::new(&index, &query, options, &budget, allocation(2)).unwrap();
        let gap = cursor.step(1, generation(), || false).unwrap();
        assert_eq!(gap.examined_files(), 1021, "{needle}: cursor should jump over unrelated UTF-16 files");
        assert_eq!(gap.scan_attempts(), 0);
        let report = cursor.run_to_completion(|| false).unwrap();
        assert!(report.is_complete());
        assert_eq!(report.scan_attempts(), 3);
        ReferenceScanOracle::verify_oracle_match(report.capture_results(), &oracle).unwrap();
    }
}

#[test]
fn wide_fallbacks_preserve_unicode_contributors_short_terms_and_decoder_failures() {
    let captures = [
        capture(1, &utf16("Kelvin Straße 猫")),
        capture(2, &utf16("KELVIN 猫")),
        capture(3, &[0xff, 0xfe, 0x00, 0xd8]), // unpaired high surrogate
        capture(4, b"unrelated source"),
    ];
    let documents = documents(&captures);
    let budget = budget();
    let index = index(&documents, IndexLimits::default(), &budget);
    let lower = SearchMode::DecodedText { case_sensitive: false, normalization: UnicodeNormalization::Exact };
    let fold = SearchMode::DecodedText { case_sensitive: false, normalization: UnicodeNormalization::CaseFold };
    for (needle, options) in [
        ("kelvin", options().with_mode(lower)),
        ("STRASSE", options().with_mode(fold)),
        ("猫", options()), // a UTF-8 trigram, but only two UTF-16 bytes
        ("absent", options().with_encoding(fcb_source::DetectedEncoding::Utf8 { has_bom: false })),
    ] {
        let query = ParsedQuery::parse(needle).unwrap();
        let oracle = ReferenceScanOracle::scan_collection(&documents, &query, &options).unwrap();
        let report = index.search_counting(&query, options, &budget, allocation(2), || false).unwrap();
        ReferenceScanOracle::verify_oracle_match(report.capture_results(), &oracle).unwrap();
        assert_eq!(report.capture_results().unsupported_files, oracle.unsupported_files);
        assert!(!report.is_complete(), "malformed input requires incomplete coverage");
    }
}
