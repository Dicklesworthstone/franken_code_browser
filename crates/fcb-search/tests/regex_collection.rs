#![forbid(unsafe_code)]

//! Shared collection semantics: exact per-source replay identities, one global
//! result window and work budget, and retained-capture activation through the
//! same public manifest used by the existing literal query APIs.

use std::sync::Arc;
use fcb_core::{ArenaOwnerId, ByteLength, ByteOffset, ByteRange, FileId, QueryGeneration,
    ResourceAllocationId, ResourceBudget, SourceRevision};
use fcb_search::{IndexError, ManifestLimits, MembershipState, QueryError, SearchDocument,
    SearchManifest, SearchManifestId};
use fcb_search::regex::{ManifestRegexQuery, RegexAccumulator, RegexCoverage, RegexError,
    RegexManifestReport, RegexOptions, RegexPattern, RegexQueryError, RegexQueryPlan,
    RegexQueryState, MAX_REGEX_MATCHES, MAX_REGEX_QUERY_STEP_FILES, MAX_REGEX_SOURCE_BYTES,
    scan_regex_capture};
use fcb_source::{CaptureRequest, CompleteCapture};

fn owner() -> ArenaOwnerId { ArenaOwnerId::new(27193).unwrap() }
fn allocation(id: u64) -> ResourceAllocationId { ResourceAllocationId::new(id).unwrap() }
fn generation(id: u64) -> QueryGeneration { QueryGeneration::new(owner(), id).unwrap() }
fn file(id: u64) -> FileId { FileId::new(owner(), id).unwrap() }
fn budget() -> ResourceBudget { ResourceBudget::new(owner(), ByteLength::new(64 * 1024 * 1024)).unwrap() }
fn capture(id: u64, bytes: &[u8]) -> CompleteCapture {
    CompleteCapture::new(CaptureRequest::new(file(id), SourceRevision::new(owner(), id + 100).unwrap()).unwrap(),
        ByteLength::new(bytes.len() as u64), Arc::from(bytes)).unwrap()
}
fn documents(captures: &[CompleteCapture]) -> Vec<SearchDocument<'_>> {
    captures.iter().map(|capture| SearchDocument::new(capture.request().file(), "source.rs", capture)).collect()
}
fn manifest<'a>(docs: &'a [SearchDocument<'a>], unavailable: &'a [FileId], membership: MembershipState,
    revision: u64) -> SearchManifest<'a> {
    SearchManifest::new(SearchManifestId::new(owner(), revision).unwrap(), docs, unavailable,
        membership, ManifestLimits::default()).unwrap()
}
fn finish<'a>(source: SearchManifest<'a>, text: &str, options: RegexOptions,
    budget: &ResourceBudget) -> RegexManifestReport<'a> {
    let plan = RegexQueryPlan::compile(owner(), text, budget, allocation(1)).unwrap();
    let mut query = ManifestRegexQuery::new(source, &plan, generation(1), options, budget, allocation(2)).unwrap();
    while !query.report().is_terminal() {
        query.step(1, generation(1), budget, allocation(3), || false).unwrap();
    }
    query.into_report()
}
fn utf16(text: &str, little: bool) -> Vec<u8> {
    let mut bytes = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&if little { unit.to_le_bytes() } else { unit.to_be_bytes() });
    }
    bytes
}

#[test]
fn collection_window_crosses_members_without_changing_source_occurrence_ids() {
    let pattern = RegexPattern::compile(r"a\d+").unwrap();
    let mut scan = RegexAccumulator::new(RegexOptions { max_matches: 2, skip_matches: 2,
        ..RegexOptions::default() }).unwrap();
    let first = scan.scan_capture(b"a1 a22", &pattern, || false).unwrap();
    assert_eq!(first.result.matches_seen, 2);
    assert!(first.result.matches.is_empty());
    let bytes = utf16("a333 a4", false);
    let second = scan.scan_capture(&bytes, &pattern, || false).unwrap();
    assert_eq!(second.matches_before, 2);
    assert_eq!(second.result.matches_seen, 2);
    assert_eq!(second.result.matches.iter().map(|hit| hit.occurrence_id).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(second.global_occurrence_id(&second.result.matches[0]).unwrap(), 3);
    assert_eq!(second.global_occurrence_id(&second.result.matches[1]).unwrap(), 4);
    let (start, end) = second.result.matches[0].original_byte_range.as_usize_bounds().unwrap();
    assert_eq!(&bytes[start..end], &utf16("a333", false)[2..]);
    let third = scan.scan_capture(b"a5", &pattern, || false).unwrap();
    assert_eq!(third.result.matches_seen, 1);
    assert!(third.result.matches.is_empty());
    let stats = scan.stats();
    assert_eq!(stats.matches_seen, 5);
    assert_eq!(stats.stored_hits, 2);
    assert_eq!(stats.complete_members, 3);
    assert_eq!(stats.scanned_bytes, 6 + bytes.len() as u64 + 2);
    assert_eq!(stats.transitions, first.result.transitions + second.result.transitions + third.result.transitions);
    assert!(scan.rows_truncated());
    assert!(scan.has_more_matches());
    assert_eq!(scan.next_match_offset(), Some(4));
}

#[test]
fn byte_and_transition_budgets_are_shared_without_partial_member_counts() {
    let pattern = RegexPattern::compile("a").unwrap();
    let mut bytes = RegexAccumulator::new(RegexOptions { max_bytes_scanned: 2,
        ..RegexOptions::default() }).unwrap();
    assert!(bytes.scan_capture(b"a", &pattern, || false).unwrap().result.is_complete());
    assert!(bytes.scan_capture(b"a", &pattern, || false).unwrap().result.is_complete());
    assert_eq!(bytes.scratch_bytes(1).unwrap(), 0);
    assert_eq!(bytes.scan_capture(b"a", &pattern, || false).unwrap().result.coverage, RegexCoverage::ByteLimit);
    assert_eq!(bytes.stats().matches_seen, 2);
    assert_eq!(bytes.stats().scanned_bytes, 2);
    assert_eq!(bytes.stats().incomplete_members, 1);

    let mut work = RegexAccumulator::new(RegexOptions { max_transitions: 5,
        ..RegexOptions::default() }).unwrap();
    let first = work.scan_capture(b"a", &pattern, || false).unwrap();
    assert_eq!(first.result.transitions, 4);
    let second = work.scan_capture(b"a", &pattern, || false).unwrap();
    assert_eq!(second.result.coverage, RegexCoverage::WorkLimit);
    assert_eq!(second.result.transitions, 1);
    assert_eq!(second.result.matches_seen, 0);
    assert!(second.result.matches.is_empty());
    assert_eq!(work.stats().matches_seen, 1);
    assert_eq!(work.stats().stored_hits, 1);
    assert_eq!(work.stats().transitions, 5);
    assert_eq!(work.next_options().max_transitions, 0);
}

#[test]
fn per_member_work_limit_preserves_remaining_global_work_for_later_files() {
    let pattern = RegexPattern::compile("a").unwrap();
    let mut scan = RegexAccumulator::new(RegexOptions { max_transitions: 10,
        ..RegexOptions::default() }).unwrap();
    let first = scan.scan_capture_with_transition_limit(b"a a", &pattern, 5, || false).unwrap();
    assert_eq!(first.result.coverage, RegexCoverage::WorkLimit);
    assert_eq!(first.result.transitions, 5);
    assert_eq!(first.result.matches_seen, 0);
    let second = scan.scan_capture_with_transition_limit(b"a", &pattern, 5, || false).unwrap();
    assert!(second.result.is_complete());
    assert_eq!(second.result.transitions, 4);
    assert_eq!(second.result.matches[0].occurrence_id, 1);
    assert_eq!(scan.stats().matches_seen, 1);
    let third = scan.scan_capture_with_transition_limit(b"a", &pattern, 5, || false).unwrap();
    assert_eq!(third.result.coverage, RegexCoverage::WorkLimit);
    assert_eq!(third.result.transitions, 1);
    assert_eq!(scan.stats().transitions, 10);
    assert_eq!(scan.stats().complete_members, 1);
    assert_eq!(scan.stats().incomplete_members, 2);
}

#[test]
fn zero_rows_past_end_offsets_and_member_boundaries_keep_exact_counts() {
    let pattern = RegexPattern::compile("^a+$").unwrap();
    for (max_matches, skip_matches) in [(0, 0), (2, u64::MAX)] {
        let mut scan = RegexAccumulator::new(RegexOptions { max_matches, skip_matches,
            ..RegexOptions::default() }).unwrap();
        for bytes in [&b"aa"[..], &b"a\n"[..], &b"a"[..]] {
            assert!(scan.scan_capture(bytes, &pattern, || false).unwrap().result.is_complete());
        }
        assert_eq!(scan.stats().matches_seen, 2);
        assert_eq!(scan.stats().stored_hits, 0);
        assert_eq!(scan.next_match_offset(), None);
    }
    let pattern = RegexPattern::compile("ab").unwrap();
    let mut scan = RegexAccumulator::new(RegexOptions::default()).unwrap();
    scan.scan_capture(b"a", &pattern, || false).unwrap();
    scan.scan_capture(b"b", &pattern, || false).unwrap();
    assert_eq!(scan.stats().matches_seen, 0, "members are never concatenated");
    assert_eq!(RegexAccumulator::new(RegexOptions { max_matches: MAX_REGEX_MATCHES + 1,
        ..RegexOptions::default() }).unwrap_err(), RegexError::InvalidOptions);
}

#[test]
fn canceled_member_never_adds_rows_or_counts_and_cancellation_is_terminal() {
    let pattern = RegexPattern::compile("a+").unwrap();
    let mut scan = RegexAccumulator::new(RegexOptions::default()).unwrap();
    scan.scan_capture(b"a", &pattern, || false).unwrap();
    let mut calls = 0;
    let result = scan.scan_capture(b"aaaa", &pattern, || { calls += 1; calls > 3 }).unwrap();
    assert_eq!(result.result.coverage, RegexCoverage::Canceled);
    assert_eq!(scan.stats().matches_seen, 1);
    assert_eq!(scan.stats().stored_hits, 1);
    assert!(scan.was_canceled());
    let before = scan.stats();
    assert_eq!(scan.scan_capture(b"a", &pattern, || panic!("terminal query must not scan"))
        .unwrap().result.coverage, RegexCoverage::Canceled);
    assert_eq!(scan.stats(), before);
    assert_eq!(scan.skip_verified_matches(0), Err(RegexError::InvalidOptions));
}

#[test]
fn replay_skips_only_proven_whole_members_before_the_requested_window() {
    let pattern = RegexPattern::compile("a").unwrap();
    let mut scan = RegexAccumulator::new(RegexOptions { max_matches: 1, skip_matches: 3,
        ..RegexOptions::default() }).unwrap();
    assert_eq!(scan.skip_verified_matches(4), Err(RegexError::InvalidOptions));
    assert_eq!(scan.stats().members_examined, 0);
    scan.skip_verified_matches(2).unwrap();
    assert_eq!(scan.next_options().skip_matches, 1);
    let member = scan.scan_capture(b"a a", &pattern, || false).unwrap();
    assert_eq!(member.result.matches[0].occurrence_id, 2);
    assert_eq!(member.global_occurrence_id(&member.result.matches[0]).unwrap(), 4);
    assert_eq!(scan.stats().matches_seen, 4);
    assert_eq!(scan.stats().reused_members, 1);
    assert_eq!(scan.stats().scanned_bytes, 3);
    assert_eq!(scan.stats().transitions, member.result.transitions);
    assert_eq!(scan.skip_verified_matches(1), Err(RegexError::InvalidOptions));
}

#[test]
fn manifest_paging_and_exact_activation_use_original_mixed_encoding_captures() {
    let encoded = utf16("a333 a4", true);
    let captures = [capture(1, b"a1 a22"), capture(2, &encoded), capture(3, b"a5")];
    let docs = documents(&captures);
    let budget = budget();
    let report = finish(manifest(&docs, &[], MembershipState::Closed, 1), r"a\d+",
        RegexOptions { skip_matches: 2, max_matches: 2, ..RegexOptions::default() }, &budget);
    assert!(report.is_complete());
    assert_eq!(report.known_files(), 3);
    assert_eq!(report.matches_seen(), 5);
    assert_eq!(report.hits().len(), 2);
    assert_eq!(report.next_match_offset(), Some(4));
    for (position, hit) in report.hits().iter().enumerate() {
        assert_eq!(hit.file_id(), file(2));
        assert_eq!(hit.occurrence_id(), 3 + position as u64);
        assert_eq!(hit.source_occurrence_id(), 1 + position as u64);
        assert!(std::ptr::eq(report.capture_for_hit(hit).unwrap(), &captures[1]));
    }
    assert_eq!(report.hit_bytes(&report.hits()[0]).unwrap(), &utf16("a333", true)[2..]);
    assert_eq!(report.hit_bytes(&report.hits()[1]).unwrap(), &utf16("a4", true)[2..]);
    assert_eq!(budget.accounting().managed().get(), report.reserved_output_bytes(),
        "pattern and per-member scratch retire before the report");
    drop(report);
    assert_eq!(budget.accounting().managed().get(), 0);
}

#[test]
fn membership_unavailable_unsupported_and_source_caps_remain_independent() {
    let too_large = vec![b'x'; MAX_REGEX_SOURCE_BYTES + 1];
    let captures = [capture(1, b"a"), capture(2, &[0xff]), capture(3, &too_large), capture(4, b"a")];
    let docs = documents(&captures);
    let missing = [file(5)];
    let report = finish(manifest(&docs, &missing, MembershipState::Discovering, 1), "a",
        RegexOptions::default(), &budget());
    assert_eq!(report.state(), RegexQueryState::Finished);
    assert!(!report.is_complete());
    assert_eq!(report.matches_seen(), 2);
    assert_eq!(report.unavailable_files(), missing);
    assert_eq!(report.membership(), MembershipState::Discovering);
    assert_eq!(report.incomplete_files().iter().map(|file| file.coverage).collect::<Vec<_>>(),
        [RegexCoverage::UnsupportedText, RegexCoverage::ByteLimit]);
    assert_eq!(report.incomplete_files()[1].scanned_bytes, 0);
    assert!(!report.rows_truncated());
    assert_eq!(report.hits()[1].file_id(), file(4));
    assert_eq!(report.hits()[1].source_occurrence_id(), 1);
}

#[test]
fn wrong_owners_generations_and_explicit_capture_ranges_are_refused() {
    let captures = [capture(1, b"a")];
    let docs = documents(&captures);
    let source = manifest(&docs, &[], MembershipState::Closed, 1);
    let budget = budget();
    let plan = RegexQueryPlan::compile(owner(), "a", &budget, allocation(1)).unwrap();
    let other_owner = ArenaOwnerId::new(27194).unwrap();
    assert!(matches!(ManifestRegexQuery::new(source, &plan, QueryGeneration::new(other_owner, 1).unwrap(),
        RegexOptions::default(), &budget, allocation(2)), Err(RegexQueryError::OwnerMismatch)));
    let mut query = ManifestRegexQuery::new(source, &plan, generation(1), RegexOptions::default(),
        &budget, allocation(2)).unwrap();
    assert_eq!(query.step(1, generation(2), &budget, allocation(3), || false), Err(RegexQueryError::StaleQuery));
    assert_eq!(query.step(MAX_REGEX_QUERY_STEP_FILES + 1, generation(1), &budget, allocation(3), || false),
        Err(RegexQueryError::InvalidLimits));
    assert_eq!(query.step(0, generation(1), &budget, allocation(3), || false).unwrap(), RegexQueryState::Running);
    assert_eq!(query.report().stats().members_examined, 0);
    query.step(1, generation(1), &budget, allocation(3), || false).unwrap();
    assert!(query.report().is_complete());
    assert_eq!(query.report().validate_delivery(SearchManifestId::new(owner(), 2).unwrap(), generation(1)),
        Err(RegexQueryError::StaleQuery));

    let range = ByteRange::new(ByteOffset::new(0), ByteOffset::new(1)).unwrap();
    let request = CaptureRequest::new(file(2), SourceRevision::new(owner(), 102).unwrap()).unwrap().with_range(range).unwrap();
    let partial = CompleteCapture::new(request, ByteLength::new(1), Arc::from(&b"a"[..])).unwrap();
    let partial_docs = [SearchDocument::new(file(2), "partial", &partial)];
    assert!(matches!(SearchManifest::new(source.id(), &partial_docs, &[], MembershipState::Closed,
        ManifestLimits::default()), Err(IndexError::Query(QueryError::PartialCapture))));
}

#[test]
fn old_hits_resolve_only_through_their_retained_manifest_and_query() {
    let old = [capture(1, b"a1")];
    let newer = [capture(1, b"a9")];
    let old_docs = documents(&old);
    let new_docs = documents(&newer);
    let old_report = finish(manifest(&old_docs, &[], MembershipState::Closed, 1), r"a\d",
        RegexOptions::default(), &budget());
    let new_report = finish(manifest(&new_docs, &[], MembershipState::Closed, 2), r"a\d",
        RegexOptions::default(), &budget());
    let old_hit = old_report.hits()[0];
    assert_eq!(old_report.hit_bytes(&old_hit).unwrap(), b"a1");
    assert_eq!(new_report.hit_bytes(&old_hit), Err(RegexQueryError::StaleQuery));
    assert_eq!(new_report.hit_bytes(&new_report.hits()[0]).unwrap(), b"a9");
}

#[test]
fn cancellation_at_member_publication_keeps_previous_hits_and_charges_discarded_work() {
    let captures = [capture(1, b"a"), capture(2, b"a")];
    let docs = documents(&captures);
    let budget = budget();
    let plan = RegexQueryPlan::compile(owner(), "a", &budget, allocation(1)).unwrap();
    let mut query = ManifestRegexQuery::new(manifest(&docs, &[], MembershipState::Closed, 1),
        &plan, generation(1), RegexOptions::default(), &budget, allocation(2)).unwrap();
    query.step(1, generation(1), &budget, allocation(3), || false).unwrap();
    assert_eq!(query.report().state(), RegexQueryState::Running);
    assert_eq!(query.report().matches_seen(), 1);
    assert!(!query.report().is_complete());
    let mut engine_checks = 0;
    scan_regex_capture(b"a", plan.pattern(), RegexOptions::default(), || { engine_checks += 1; false }).unwrap();
    let mut calls = 0;
    // Two query-level polls precede the engine. Invalidate at the next poll,
    // after the engine has produced a complete but not yet published member.
    query.step(1, generation(1), &budget, allocation(3), || {
        calls += 1; calls > engine_checks + 2
    }).unwrap();
    let report = query.report();
    assert_eq!(report.state(), RegexQueryState::Canceled);
    assert_eq!(report.matches_seen(), 1);
    assert_eq!(report.hits().len(), 1);
    assert_eq!(report.stats().stored_hits, 1);
    assert_eq!(report.stats().scanned_bytes, 2);
    assert_eq!(report.stats().complete_members, 1);
    assert_eq!(report.stats().incomplete_members, 1);
    assert!(report.incomplete_files().is_empty());
    assert_eq!(report.hit_bytes(&report.hits()[0]).unwrap(), b"a");
}

#[test]
fn scratch_denial_is_terminal_and_preserves_only_completed_member_output() {
    let captures = [capture(1, b"a"), capture(2, b"a")];
    let docs = documents(&captures);
    let budget = budget();
    let plan = RegexQueryPlan::compile(owner(), "a", &budget, allocation(1)).unwrap();
    let mut query = ManifestRegexQuery::new(manifest(&docs, &[], MembershipState::Closed, 1),
        &plan, generation(1), RegexOptions::default(), &budget, allocation(2)).unwrap();
    query.step(1, generation(1), &budget, allocation(3), || false).unwrap();
    let block = budget.try_reserve_managed(owner(), allocation(9), budget.accounting().available()).unwrap();
    assert_eq!(query.step(1, generation(1), &budget, allocation(3), || false), Err(RegexQueryError::ResourceDenied));
    assert_eq!(query.report().state(), RegexQueryState::Failed);
    assert_eq!(query.report().failure(), Some(RegexQueryError::ResourceDenied));
    assert_eq!(query.report().stats().members_examined, 1);
    assert_eq!(query.report().matches_seen(), 1);
    assert_eq!(query.report().hits().len(), 1);
    assert!(!query.report().is_complete());
    drop(block);
    assert_eq!(query.step(1, generation(1), &budget, allocation(3), || panic!("failed query must not restart"))
        .unwrap(), RegexQueryState::Failed);
}

#[test]
fn empty_and_count_only_manifests_keep_coverage_separate_from_row_omission() {
    let empty: [SearchDocument<'_>; 0] = [];
    let report = finish(manifest(&empty, &[], MembershipState::Closed, 1), "a",
        RegexOptions { max_matches: 0, max_bytes_scanned: 0, max_transitions: 0,
            ..RegexOptions::default() }, &budget());
    assert!(report.is_complete());
    assert_eq!(report.matches_seen(), 0);
    let captures = [capture(1, b"a a"), capture(2, b"aa")];
    let docs = documents(&captures);
    let report = finish(manifest(&docs, &[], MembershipState::Closed, 1), "a",
        RegexOptions { max_matches: 0, ..RegexOptions::default() }, &budget());
    assert!(report.is_complete());
    assert_eq!(report.matches_seen(), 4);
    assert!(report.hits().is_empty());
    assert!(report.rows_truncated());
    assert!(report.has_more_matches());
    assert_eq!(report.next_match_offset(), None);
}
