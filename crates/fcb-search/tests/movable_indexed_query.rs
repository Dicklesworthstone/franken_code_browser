#![forbid(unsafe_code)]

//! Production verifier and real prepared segments, not a second search model.
use std::sync::Arc;
use fcb_core::{ArenaOwnerId, ByteLength, FileId, QueryGeneration, ResourceAllocationId, ResourceBudget, SourceRevision};
use fcb_source::{CaptureRequest, CompleteCapture};
use fcb_search::{EphemeralIndex, IndexError, IndexLimits, IndexedQueryState, ManifestLimits,
    MembershipState, ParsedQuery, QueryOptions, ReferenceScanOracle, SearchDocument, SearchManifest, SearchManifestId};
use fcb_search::index::export::{OwnedEphemeralIndex, SourceRetentionLimits};
use fcb_search::indexed_query::{OwnedIndexedQuery, MAX_OWNED_QUERY_BYTES};

fn owner() -> ArenaOwnerId { ArenaOwnerId::new(29001).unwrap() }
fn generation(n: u64) -> QueryGeneration { QueryGeneration::new(owner(), n).unwrap() }
fn allocation(n: u64) -> ResourceAllocationId { ResourceAllocationId::new(n).unwrap() }
fn file(n: u64) -> FileId { FileId::new(owner(), n).unwrap() }
fn budget() -> ResourceBudget { ResourceBudget::new(owner(), ByteLength::new(64 * 1024 * 1024)).unwrap() }
fn owned(parts: &[(&str, &[u8])], membership: MembershipState, missing: &[FileId],
    limits: IndexLimits, budget: &ResourceBudget, id: u64) -> OwnedEphemeralIndex {
    let captures: Vec<_> = parts.iter().enumerate().map(|(i, (_, bytes))|
        CompleteCapture::new(CaptureRequest::new(file(i as u64 + 1), SourceRevision::new(owner(), 7).unwrap()).unwrap(),
            ByteLength::new(bytes.len() as u64), Arc::from(*bytes)).unwrap()).collect();
    let docs: Vec<_> = parts.iter().zip(&captures).map(|((path, _), source)| SearchDocument::new(source.request().file(), path, source)).collect();
    let manifest = SearchManifest::new(SearchManifestId::new(owner(), 1).unwrap(), &docs, missing,
        membership, ManifestLimits::default()).unwrap();
    EphemeralIndex::build(manifest, limits, budget, allocation(id), || false).unwrap()
        .into_owned(SourceRetentionLimits::default(), budget, allocation(id + 1), || false).unwrap()
}
fn start(index: &OwnedEphemeralIndex, query: &str, max_matches: usize, budget: &ResourceBudget, id: u64) -> OwnedIndexedQuery {
    OwnedIndexedQuery::new(index, ParsedQuery::parse(query).unwrap(),
        QueryOptions::new(generation(id)).with_max_matches(max_matches), budget,
        [allocation(id), allocation(id + 1)], || false).unwrap()
}
fn finish(cursor: &mut OwnedIndexedQuery, index: &OwnedEphemeralIndex, batch: usize) {
    let generation = cursor.report().generation();
    for _ in 0..=index.captured_files() {
        if cursor.report().is_terminal() { return; }
        cursor.step(index, batch, generation, || false).unwrap();
    }
    panic!("cursor did not terminate");
}

#[test]
fn scoped_admission_precedes_candidates_quotas_and_freezes_selected_membership() {
    let budget = budget();
    let noise = b"needle ".repeat(2000);
    let index = owned(&[("a.txt", &noise), ("z.rs", b"needle")], MembershipState::Closed,
        &[file(3)], IndexLimits::default(), &budget, 1);
    let enabled = std::cell::Cell::new(true);
    let mut options = QueryOptions::new(generation(10)).with_max_matches(1);
    options.max_bytes_scanned = Some(6);
    let mut query = OwnedIndexedQuery::new_scoped(&index, ParsedQuery::parse("needle").unwrap(),
        options, |candidate| enabled.get() && candidate == file(2), &budget,
        [allocation(10), allocation(11)], || false).unwrap();
    enabled.set(false); // The caller's predicate is not consulted during steps.
    assert_eq!(query.report().known_files(), 1);
    assert!(query.report().unavailable_files().is_empty());
    assert_eq!(query.report().scan_attempts(), 0);
    query.step(&index, 1, generation(10), || false).unwrap();
    let report = query.report();
    assert!(report.is_complete()); assert_eq!(report.examined_files(), 1);
    assert_eq!(report.skipped_by_index(), 0); assert_eq!(report.scan_attempts(), 1);
    assert_eq!(report.capture_results().scanned_bytes, 6);
    assert_eq!(report.capture_results().matches.len(), 1);
    assert_eq!(report.capture_results().matches[0].file_id, file(2));
    // Negative control: the legacy whole-index query consumes its byte quota
    // on the excluded first source and cannot reach the selected second file.
    let mut all_options = QueryOptions::new(generation(20)).with_max_matches(1);
    all_options.max_bytes_scanned = Some(6);
    let mut all = OwnedIndexedQuery::new(&index, ParsedQuery::parse("needle").unwrap(), all_options,
        &budget, [allocation(20), allocation(21)], || false).unwrap();
    finish(&mut all, &index, 1);
    assert!(!all.report().capture_results().matches.iter().any(|hit| hit.file_id == file(2)));
}

#[test]
fn empty_scope_is_zero_work_and_keeps_index_instance_and_generation_checks() {
    let budget = budget();
    let index = owned(&[("a", b"needle")], MembershipState::Closed, &[file(2)],
        IndexLimits::default(), &budget, 1);
    let replacement = owned(&[("a", b"changed")], MembershipState::Closed, &[],
        IndexLimits::default(), &budget, 3);
    let mut query = OwnedIndexedQuery::new_scoped(&index, ParsedQuery::parse("needle").unwrap(),
        QueryOptions::new(generation(10)), |_| false, &budget,
        [allocation(10), allocation(11)], || false).unwrap();
    assert_eq!(query.report().known_files(), 0); assert!(!query.report().is_terminal());
    assert_eq!(query.step(&replacement, 1, generation(10), || false).err(), Some(IndexError::InvalidManifest));
    query.step(&index, 1, generation(10), || false).unwrap();
    assert!(query.report().is_complete()); assert_eq!(query.report().scan_attempts(), 0);
    assert_eq!(query.report().capture_results().scanned_bytes, 0);
    let mut stale = OwnedIndexedQuery::new_scoped(&index, ParsedQuery::parse("needle").unwrap(),
        QueryOptions::new(generation(20)), |_| false, &budget,
        [allocation(20), allocation(21)], || false).unwrap();
    assert_eq!(stale.step(&index, 1, generation(21), || false).err(), Some(IndexError::StaleQuery));
    assert_eq!(stale.report().state(), IndexedQueryState::Canceled);
}

#[test]
fn one_document_steps_preserve_early_hits_and_reuse_prepared_source() {
    let budget = budget();
    let mut index = owned(&[("a.rs", b"needle a"), ("b.rs", b"nothing"), ("c.rs", b"needle c")],
        MembershipState::Closed, &[], IndexLimits::default(), &budget, 1);
    let backing = index.capture(file(1)).unwrap().bytes().as_ptr();
    let stats = index.statistics();
    let mut cursor = start(&index, "needle", 10, &budget, 10);
    assert_eq!(cursor.report().examined_files(), 0);
    assert_eq!(cursor.report().capture_results().scanned_bytes, 0);
    cursor.step(&index, 1, generation(10), || false).unwrap();
    let early = cursor.report().capture_results().matches[0].clone();
    assert_eq!(cursor.report().state(), IndexedQueryState::Running);
    // Existing scoped consumers can still use the same index between steps.
    index.with_index(&budget, allocation(50), || false, |view| {
        assert!(view.may_match(0, &ParsedQuery::parse("needle").unwrap(), &QueryOptions::new(generation(20))).unwrap());
    }).unwrap();
    finish(&mut cursor, &index, 1);
    assert_eq!(cursor.report().capture_results().matches[0], early);
    assert_eq!(cursor.report().capture_results().matches.len(), 2);
    assert_eq!(cursor.report().skipped_by_index(), 1);
    assert!(cursor.report().is_complete());
    assert_eq!(index.statistics(), stats);
    assert_eq!(index.capture(file(1)).unwrap().bytes().as_ptr(), backing);
    let before = cursor.report().capture_results().clone();
    cursor.step(&index, 100, generation(10), || false).unwrap();
    assert_eq!(cursor.report().capture_results(), &before);
}

#[test]
fn borrowed_and_movable_queries_agree_for_utf16_filters_and_lookahead() {
    let utf16: Vec<u8> = "\u{feff}banana needle".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let budget = budget();
    let mut index = owned(&[("src/a.rs", b"banana needle"), ("src/b.py", &utf16),
        ("test.rs", b"banana banned"), ("empty.rs", b"")], MembershipState::Closed, &[],
        IndexLimits::default(), &budget, 1);
    for (i, expression) in ["ana", "needle", "banana -banned", "banana path:src/", "banana lang:rust"].iter().enumerate() {
        let query = ParsedQuery::parse(expression).unwrap();
        let opts = QueryOptions::new(generation(100 + i as u64)).with_max_matches(2);
        let expected = index.with_index(&budget, allocation(80), || false, |view|
            ReferenceScanOracle::scan_collection(view.manifest().documents(), &query, &opts).unwrap()).unwrap();
        let mut cursor = OwnedIndexedQuery::new(&index, query, opts, &budget,
            [allocation(100 + i as u64 * 2), allocation(101 + i as u64 * 2)], || false).unwrap();
        finish(&mut cursor, &index, 1);
        assert_eq!(cursor.report().capture_results().matches, expected.matches, "{expression}");
        assert_eq!(cursor.report().capture_results().total_matches_counted, expected.total_matches_counted, "{expression}");
        assert_eq!(cursor.report().capture_results().coverage, expected.coverage, "{expression}");
    }
}

#[test]
fn equal_numeric_manifests_cannot_rebind_a_paused_cursor() {
    let budget = budget();
    let index = owned(&[("same.rs", b"old needle")], MembershipState::Closed, &[], IndexLimits::default(), &budget, 1);
    let replacement = owned(&[("same.rs", b"new needle")], MembershipState::Closed, &[], IndexLimits::default(), &budget, 3);
    assert_eq!(index.id(), replacement.id());
    let mut cursor = start(&index, "needle", 10, &budget, 10);
    assert_eq!(cursor.step(&replacement, 1, generation(10), || false).err(), Some(IndexError::InvalidManifest));
    assert_eq!(cursor.report().examined_files(), 0);
    finish(&mut cursor, &index, 1);
    assert!(cursor.report().is_complete());
}

#[test]
fn moving_index_and_cursors_between_explicit_workers_needs_no_self_reference() {
    let budget = budget();
    let index = owned(&[("a", b"one"), ("b", b"two")], MembershipState::Closed, &[], IndexLimits::default(), &budget, 1);
    let mut first = start(&index, "one", 10, &budget, 10);
    let mut second = start(&index, "two", 10, &budget, 20);
    first.step(&index, 1, generation(10), || false).unwrap();
    let (index, mut first, second) = std::thread::spawn(move || {
        second.step(&index, 1, generation(20), || false).unwrap();
        (index, first, second)
    }).join().unwrap();
    drop(second);
    finish(&mut first, &index, 1);
    assert_eq!(first.report().capture_results().matches[0].file_id, file(1));
}

#[test]
fn cancellation_and_stale_generation_do_not_restart_or_mutate_the_index() {
    let budget = budget();
    let index = owned(&[("a", b"needle"), ("b", b"needle")], MembershipState::Closed, &[], IndexLimits::default(), &budget, 1);
    let mut cursor = start(&index, "needle", 10, &budget, 10);
    cursor.step(&index, 1, generation(10), || false).unwrap();
    cursor.step(&index, 1, generation(10), || true).unwrap();
    assert_eq!(cursor.report().state(), IndexedQueryState::Canceled);
    cursor.step(&index, 1, generation(10), || false).unwrap();
    assert_eq!(cursor.report().examined_files(), 1);
    let mut next = start(&index, "needle", 10, &budget, 20);
    assert_eq!(next.step(&index, 1, generation(21), || false).err(), Some(IndexError::StaleQuery));
    assert_eq!(next.report().state(), IndexedQueryState::Canceled);
    let mut good = start(&index, "needle", 10, &budget, 30);
    finish(&mut good, &index, 1);
    assert!(good.report().is_complete());
}

#[test]
fn panic_during_verification_retires_only_the_affected_cursor() {
    let budget = budget();
    let index = owned(&[("a", b"needle")], MembershipState::Closed, &[], IndexLimits::default(), &budget, 1);
    let mut cursor = start(&index, "needle", 10, &budget, 10);
    let mut polls = 0;
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        cursor.step(&index, 1, generation(10), || { polls += 1; if polls == 3 { panic!("verifier callback"); } false }).unwrap();
    })).is_err());
    assert_eq!(cursor.report().state(), IndexedQueryState::Failed);
    cursor.step(&index, 1, generation(10), || false).unwrap();
    assert_eq!(cursor.report().examined_files(), 0);
    let mut good = start(&index, "needle", 10, &budget, 20);
    finish(&mut good, &index, 1);
    assert!(good.report().is_complete());
}

#[test]
fn unavailable_and_open_membership_survive_owned_reports_and_index_destruction() {
    let budget = budget();
    let index = owned(&[("a", b"needle")], MembershipState::Discovering, &[file(2)], IndexLimits::default(), &budget, 1);
    let mut cursor = start(&index, "needle", 10, &budget, 10);
    finish(&mut cursor, &index, 1);
    let report = cursor.into_report();
    drop(index);
    assert_eq!(report.unavailable_files(), &[file(2)]);
    assert_eq!(report.known_files(), 2);
    assert_eq!(report.examined_files(), 1);
    assert!(!report.is_complete());
    assert_eq!(report.capture_results().matches.len(), 1);
}

#[test]
fn byte_budget_and_uncovered_fallback_are_shared_across_steps() {
    let budget = budget();
    let index = owned(&[("a", b"a needle"), ("b", b"b needle")], MembershipState::Closed, &[],
        IndexLimits { max_total_grams: 0, ..Default::default() }, &budget, 1);
    let mut opts = QueryOptions::new(generation(10)); opts.max_bytes_scanned = Some(9);
    let mut cursor = OwnedIndexedQuery::new(&index, ParsedQuery::parse("needle").unwrap(), opts,
        &budget, [allocation(10), allocation(11)], || false).unwrap();
    finish(&mut cursor, &index, 1);
    assert_eq!(cursor.report().fallback_attempts(), 2);
    assert!(cursor.report().capture_results().scanned_bytes <= 9);
    assert!(!cursor.report().is_complete());
    assert_eq!(cursor.report().capture_results().matches.len(), 1);
}

#[test]
fn one_step_does_not_revisit_repository_metadata_and_zero_is_inert() {
    let budget = budget();
    let parts = vec![("file", b"abc".as_slice()); 1024];
    let index = owned(&parts, MembershipState::Closed, &[], IndexLimits::default(), &budget, 1);
    let mut cursor = start(&index, "missing", 1, &budget, 10);
    cursor.step(&index, 0, generation(10), || false).unwrap();
    assert_eq!(cursor.report().examined_files(), 0);
    let mut polls = 0;
    cursor.step(&index, 1, generation(10), || { polls += 1; false }).unwrap();
    assert_eq!(cursor.report().examined_files(), index.captured_files());
    assert_eq!(cursor.report().skipped_by_index(), index.captured_files());
    assert!(cursor.report().is_complete());
    assert!(polls <= 8, "negative proof must not rebuild 1024 descriptors: {polls}");
    assert_eq!(cursor.report().capture_results().scanned_bytes, 0);
}

#[test]
fn admission_failure_releases_candidate_state_and_keeps_index_usable() {
    let budget = budget();
    let index = owned(&[("a", b"needle")], MembershipState::Closed, &[], IndexLimits::default(), &budget, 1);
    let before = budget.accounting().reserved();
    let mut ast = ParsedQuery::parse("needle").unwrap();
    ast.raw_query.reserve_exact(MAX_OWNED_QUERY_BYTES + 1);
    assert_eq!(OwnedIndexedQuery::new(&index, ast, QueryOptions::new(generation(10)), &budget,
        [allocation(10), allocation(11)], || false).err(), Some(IndexError::LimitExceeded));
    let tiny = ResourceBudget::new(owner(), ByteLength::new(1)).unwrap();
    assert_eq!(OwnedIndexedQuery::new(&index, ParsedQuery::parse("needle").unwrap(), QueryOptions::new(generation(10)),
        &tiny, [allocation(10), allocation(11)], || false).err(), Some(IndexError::ResourceDenied));
    assert_eq!(budget.accounting().reserved(), before);
    let mut cursor = start(&index, "needle", 10, &budget, 20);
    finish(&mut cursor, &index, 1);
    drop(cursor);
    assert_eq!(budget.accounting().reserved(), before);
}

#[test]
fn empty_universe_terminates_without_verification() {
    let budget = budget();
    let index = owned(&[], MembershipState::Closed, &[], IndexLimits::default(), &budget, 1);
    let mut cursor = start(&index, "needle", 0, &budget, 10);
    cursor.step(&index, 1, generation(10), || false).unwrap();
    assert!(cursor.report().is_complete());
    assert_eq!(cursor.report().scan_attempts(), 0);
}


#[test]
fn counted_cursor_finishes_candidates_after_retained_rows_fill() {
    let budget = budget();
    let noise = b"needle ".repeat(2000);
    let index = owned(&[("a.rs", &noise), ("b.rs", b"needle"), ("c.rs", b"absent")],
        MembershipState::Closed, &[], IndexLimits::default(), &budget, 1);
    let options = QueryOptions::new(generation(50)).with_max_matches(1);
    let mut cursor = OwnedIndexedQuery::new_counting(&index, ParsedQuery::parse("needle").unwrap(),
        options, &budget, [allocation(50), allocation(51)], || false).unwrap();
    finish(&mut cursor, &index, 1);
    let report = cursor.report();
    assert!(report.is_complete());
    assert_eq!(report.examined_files(), 3);
    assert_eq!(report.capture_results().matches.len(), 1);
    assert_eq!(report.capture_results().matches[0].file_id, file(1));
    assert_eq!(report.capture_results().total_matches_counted, 2001);
    assert_eq!(report.capture_results().coverage, fcb_search::SearchCoverage::Exhaustive);
    assert!(report.scan_attempts() >= 2, "later matching candidates must still be verified");
}

#[test]
fn scoped_counted_cursor_keeps_excluded_files_outside_count_and_budget() {
    let budget = budget();
    let noise = b"needle ".repeat(2000);
    let index = owned(&[("noise.txt", &noise), ("src/a.rs", b"needle needle"), ("src/b.rs", b"needle")],
        MembershipState::Closed, &[], IndexLimits::default(), &budget, 1);
    let mut options = QueryOptions::new(generation(60)).with_max_matches(1);
    let selected_bytes = (b"needle needle".len() + b"needle".len()) as u64;
    options.max_bytes_scanned = Some(selected_bytes);
    let mut cursor = OwnedIndexedQuery::new_scoped_counting(&index, ParsedQuery::parse("needle").unwrap(),
        options, |candidate| candidate != file(1), &budget,
        [allocation(60), allocation(61)], || false).unwrap();
    finish(&mut cursor, &index, 1);
    let report = cursor.report();
    assert!(report.is_complete());
    assert_eq!(report.known_files(), 2);
    assert_eq!(report.examined_files(), 2);
    assert_eq!(report.capture_results().matches.len(), 1);
    assert_eq!(report.capture_results().total_matches_counted, 3);
    assert_eq!(report.capture_results().scanned_bytes, selected_bytes);

    // One byte less cannot establish the last occurrence or complete coverage,
    // even though the retained row buffer already filled in the first file.
    let mut short_options = QueryOptions::new(generation(70)).with_max_matches(1);
    short_options.max_bytes_scanned = Some(selected_bytes - 1);
    let mut short = OwnedIndexedQuery::new_scoped_counting(&index, ParsedQuery::parse("needle").unwrap(),
        short_options, |candidate| candidate != file(1), &budget,
        [allocation(70), allocation(71)], || false).unwrap();
    finish(&mut short, &index, 1);
    assert!(!short.report().is_complete());
    assert_eq!(short.report().capture_results().total_matches_counted, 2);
    assert_eq!(short.report().capture_results().matches.len(), 1);
    assert_eq!(short.report().capture_results().coverage,
        fcb_search::SearchCoverage::BudgetExhausted { bytes_scanned: selected_bytes - 1 });
}

#[test]
fn occurrence_windows_skip_without_retaining_prefix_and_match_independent_oracle() {
    use fcb_search::{SearchMode, UnicodeNormalization};
    let budget = budget();
    let first = b"ana ".repeat(1200);
    let utf16: Vec<u8> = "\u{feff}BANANA required".encode_utf16().flat_map(u16::to_be_bytes).collect();
    let mut index = owned(&[("a.rs", &first), ("b.rs", &utf16), ("c.rs", b"banana required"),
        ("d.rs", b"banana required blocked")], MembershipState::Closed, &[], IndexLimits::default(), &budget, 1);
    let query = ParsedQuery::parse("ana required -blocked").unwrap();
    let options = QueryOptions::new(generation(10)).with_max_matches(100)
        .with_mode(SearchMode::DecodedText { case_sensitive: false, normalization: UnicodeNormalization::Exact });
    let expected = index.with_index(&budget, allocation(5), || false, |view|
        ReferenceScanOracle::scan_collection(view.manifest().documents(), &query, &options).unwrap()).unwrap();
    assert_eq!(expected.matches.len(), 4);
    let mut first_charge = None;
    for (ordinal, offset) in [0u64, 1, 2, 3, 4, 1000, u64::MAX].into_iter().enumerate() {
        for counted in [false, true] {
            let id = 20 + ordinal as u64 * 4 + u64::from(counted) * 2;
            let mut options = options.clone(); options.generation = generation(id); options.max_matches = 2;
            let mut cursor = OwnedIndexedQuery::new_window(&index, query.clone(), options, offset, counted,
                &budget, [allocation(id), allocation(id + 1)], || false).unwrap();
            let charge = cursor.report().reserved_output_bytes();
            assert_eq!(*first_charge.get_or_insert(charge), charge, "skip cannot enlarge output reservation");
            finish(&mut cursor, &index, 1);
            let wanted = expected.matches.iter().skip(usize::try_from(offset).unwrap_or(usize::MAX))
                .take(2).cloned().collect::<Vec<_>>();
            assert_eq!(cursor.report().capture_results().matches, wanted);
            let seen = if counted { 4 } else { offset.saturating_add(3).min(4) };
            assert_eq!(cursor.report().capture_results().total_matches_counted as u64, seen);
            assert_eq!(cursor.report().result_offset(), offset);
            assert_eq!(cursor.report().skipped_matches(), offset.min(seen));
            assert_eq!(cursor.report().has_more_matches(), offset < 2);
            assert_eq!(cursor.report().next_match_offset(), if offset < 2 { Some(offset + 2) } else { None });
            assert_eq!(cursor.report().is_complete(), counted || offset >= 2);
        }
    }
    // A full prefix materialization would retain 1200 rows and fail this exact
    // scope/predicate oracle. The excluded first file contributes no ordinals.
    assert_eq!(expected.matches[0].file_id, file(2));
}

#[test]
fn late_windows_beyond_default_cap_keep_original_occurrence_ids_and_bounded_memory() {
    let budget = budget();
    let source = b"a".repeat(5000);
    let index = owned(&[("one.rs", &source)], MembershipState::Closed, &[],
        IndexLimits::default(), &budget, 1);
    let mut cursor = OwnedIndexedQuery::new_window(&index, ParsedQuery::parse("aa").unwrap(),
        QueryOptions::new(generation(10)).with_max_matches(3), 4095, false,
        &budget, [allocation(10), allocation(11)], || false).unwrap();
    finish(&mut cursor, &index, 1);
    let report = cursor.report();
    assert_eq!(report.capture_results().matches.len(), 3);
    assert_eq!(report.capture_results().total_matches_counted, 4099);
    assert_eq!(report.next_match_offset(), Some(4098));
    for (index, hit) in report.capture_results().matches.iter().enumerate() {
        assert_eq!(hit.original_byte_range.start().get(), 4095 + index as u64);
        assert_eq!(hit.occurrence_id, 4096 + index as u64);
    }
    assert!(report.reserved_output_bytes() < 64 * 1024);
}

#[test]
fn windows_keep_scope_coverage_work_limits_cancellation_and_instance_pins() {
    let budget = budget();
    let index = owned(&[("excluded.rs", b"needle needle"), ("selected.rs", b"needle needle needle")],
        MembershipState::Closed, &[file(3)], IndexLimits::default(), &budget, 1);
    let replacement = owned(&[("selected.rs", b"replacement")], MembershipState::Closed, &[],
        IndexLimits::default(), &budget, 3);
    let mut options = QueryOptions::new(generation(10)).with_max_matches(1);
    options.max_bytes_scanned = Some(8);
    let mut cursor = OwnedIndexedQuery::new_scoped_window(&index, ParsedQuery::parse("needle").unwrap(),
        options, |file_id| file_id != file(1), 2, true, &budget,
        [allocation(10), allocation(11)], || false).unwrap();
    assert_eq!(cursor.step(&replacement, 1, generation(10), || false).err(), Some(IndexError::InvalidManifest));
    finish(&mut cursor, &index, 1);
    assert!(!cursor.report().is_complete());
    assert_eq!(cursor.report().unavailable_files(), &[file(3)]);
    assert_eq!(cursor.report().skipped_matches(), 1);
    assert!(cursor.report().capture_results().matches.is_empty());
    assert!(cursor.report().capture_results().scanned_bytes <= 8);
    assert_eq!(cursor.report().next_match_offset(), None);
    let mut cursor = OwnedIndexedQuery::new_window(&index, ParsedQuery::parse("needle").unwrap(),
        QueryOptions::new(generation(20)).with_max_matches(1), 1, true, &budget,
        [allocation(20), allocation(21)], || false).unwrap();
    cursor.step(&index, 1, generation(20), || true).unwrap();
    assert_eq!(cursor.report().state(), IndexedQueryState::Canceled);
    assert!(!cursor.report().is_complete());
    assert_eq!(cursor.report().skipped_matches(), 0);
}

#[test]
fn full_window_on_file_boundary_reports_only_one_global_lookahead() {
    let budget = budget();
    let index = owned(&[("a.rs", b"aa"), ("b.rs", b"aaaa")], MembershipState::Closed,
        &[], IndexLimits::default(), &budget, 1);
    let mut cursor = OwnedIndexedQuery::new_window(&index, ParsedQuery::parse("a").unwrap(),
        QueryOptions::new(generation(10)).with_max_matches(1), 1, false,
        &budget, [allocation(10), allocation(11)], || false).unwrap();
    finish(&mut cursor, &index, 1);
    assert_eq!(cursor.report().capture_results().total_matches_counted, 3);
    assert_eq!(cursor.report().capture_results().matches.len(), 1);
    assert_eq!(cursor.report().next_match_offset(), Some(2));
    assert!(!cursor.report().is_complete());
}
