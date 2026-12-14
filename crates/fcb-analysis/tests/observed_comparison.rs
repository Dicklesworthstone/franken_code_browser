#![forbid(unsafe_code)]

use std::sync::Arc;
use fcb_analysis::{CaptureComparison, ComparisonError, ComparisonLimits, ComparisonQuality,
    ComparisonRelation, CorrespondenceKind, ObservedComparison};
use fcb_analysis::comparison::{MAX_DIFF_EDITS, MAX_DIFF_RANGE_BYTES, MAX_DIFF_WORK};
use fcb_core::{ArenaOwnerId, ByteLength, ByteOffset, ByteRange, FileId, QueryGeneration,
    ResourceAllocationId, ResourceBudget, SourceRevision};
use fcb_source::{CaptureRequest, CompleteCapture};
use fcb_source::confined::range::{ExtentConsistency, ObservedExtent};

fn owner(value: u64) -> ArenaOwnerId { ArenaOwnerId::new(value).unwrap() }
fn budget(value: u64) -> ResourceBudget {
    ResourceBudget::new(owner(value), ByteLength::new(16 * 1024 * 1024)).unwrap()
}
fn allocation(value: u64) -> ResourceAllocationId { ResourceAllocationId::new(value).unwrap() }
fn generation() -> QueryGeneration { QueryGeneration::new(owner(903), 1).unwrap() }
fn range(start: u64, end: u64) -> ByteRange {
    ByteRange::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap()
}
fn limits() -> ComparisonLimits {
    ComparisonLimits { max_source_bytes: MAX_DIFF_RANGE_BYTES, ..Default::default() }
}
fn request(domain: ArenaOwnerId, revision: u64) -> CaptureRequest {
    CaptureRequest::new(FileId::new(domain, 1).unwrap(), SourceRevision::new(domain, revision).unwrap()).unwrap()
}
fn retained(budget: &ResourceBudget, revision: u64, start: u64, bytes: &[u8],
    key: u64) -> ObservedExtent {
    let end = start.checked_add(bytes.len() as u64).unwrap();
    let (request, length) = if bytes.is_empty() {
        assert_eq!(start, 0);
        (request(budget.domain(), revision), 0)
    } else {
        (request(budget.domain(), revision).with_range(range(start, end)).unwrap(),
            end.saturating_add(4096))
    };
    ObservedExtent::from_bytes(request, ByteLength::new(length), bytes, budget, allocation(key)).unwrap()
}
fn recorded(request: CaptureRequest, delivered: ByteRange, length: u64, final_length: Option<u64>,
    consistency: ExtentConsistency, bytes: &[u8]) -> ObservedExtent {
    let budget = ResourceBudget::new(request.file().owner(), ByteLength::new(4096)).unwrap();
    let lease = budget.try_reserve_managed(request.file().owner(), allocation(1), ByteLength::new(4096)).unwrap();
    ObservedExtent::restore_recorded(request, delivered, ByteLength::new(length),
        final_length.map(ByteLength::new), consistency, bytes, lease).unwrap()
}
fn complete(revision: u64, bytes: &[u8]) -> CompleteCapture {
    CompleteCapture::new(request(owner(903), revision), ByteLength::new(bytes.len() as u64),
        Arc::from(bytes)).unwrap()
}
fn verify(diff: &ObservedComparison<'_>) {
    let (mut a, mut b) = (diff.before_range().start(), diff.after_range().start());
    let mut reconstructed = Vec::new();
    for (i, span) in diff.spans().iter().enumerate() {
        assert_eq!(span.before().start(), a);
        assert_eq!(span.after().start(), b);
        assert!(!span.before().is_empty() || !span.after().is_empty());
        assert!(span.before().end() <= diff.before_range().end());
        assert!(span.after().end() <= diff.after_range().end());
        assert_eq!(diff.before_bytes(i).unwrap(), diff.before().range_bytes(span.before()).unwrap());
        assert_eq!(diff.after_bytes(i).unwrap(), diff.after().range_bytes(span.after()).unwrap());
        if span.kind() == CorrespondenceKind::Equal {
            assert_eq!(diff.before_bytes(i), diff.after_bytes(i));
            reconstructed.extend_from_slice(diff.before_bytes(i).unwrap());
        } else {
            reconstructed.extend_from_slice(diff.after_bytes(i).unwrap());
        }
        a = span.before().end(); b = span.after().end();
    }
    assert_eq!(a, diff.before_range().end());
    assert_eq!(b, diff.after_range().end());
    assert_eq!(reconstructed, diff.after().range_bytes(diff.after_range()).unwrap());
    assert_eq!(diff.before_bytes(diff.spans().len()), None);
    assert_eq!(diff.after_bytes(diff.spans().len()), None);
}

#[test]
fn independently_owned_high_offsets_keep_original_sources_and_exact_selections() {
    let a = (1u64 << 32) + 17;
    let b = (1u64 << 40) + 99;
    let old = retained(&budget(901), 1, a, b"ctx head OLD tail ctx", 1);
    let new = retained(&budget(902), 1, b, b"ctx head INSERT tail ctx", 1);
    let old_request = old.request(); let new_request = new.request();
    let comparison_budget = budget(903);
    let diff = ObservedComparison::build_ranges(&old, &new, range(a + 4, a + 17),
        range(b + 4, b + 20), generation(), limits(), &comparison_budget, allocation(1),
        || false).unwrap();
    verify(&diff);
    assert!(std::ptr::eq(diff.before(), &old));
    assert!(std::ptr::eq(diff.after(), &new));
    assert_eq!(diff.before().request(), old_request);
    assert_eq!(diff.after().request(), new_request);
    assert_ne!(old_request.file().owner(), new_request.file().owner());
    assert_ne!(old_request.file().owner(), generation().owner());
    assert_eq!(diff.generation(), generation());
    assert!(!old.covers_whole_observation());
    assert!(!new.covers_whole_observation());
    assert_eq!(diff.quality(), ComparisonQuality::Exact);
    assert_eq!(diff.relation(), ComparisonRelation::Different);
    assert_eq!(diff.corresponding_after(range(a + 13, a + 17)), Some(range(b + 16, b + 20)));
    assert_eq!(diff.corresponding_after(range(a + 4, a + 17)), None);
    assert_eq!(diff.corresponding_after(range(a + 13, a + 13)), None);
    assert_eq!(diff.corresponding_after(range(a, a + 1)), None);
}

#[test]
fn observed_and_complete_sources_share_refinement_and_work_accounting() {
    let cases: &[(&[u8], &[u8])] = &[
        (b"prefix-ababab-old-ababab-suffix", b"prefix-bababa-new-bababa-suffix"),
        (b"\xff\0\r\n\0\xd8\0\xdc", b"\xff\0\r\0\n\0\xd8\0\xdc"),
        (b"identical", b"identical"),
        (b"abcd", b"aXYbcd"),
    ];
    let comparison_budget = budget(903);
    for &(a, b) in cases {
        let old = retained(&budget(901), 1, 1u64 << 35, a, 1);
        let new = retained(&budget(902), 1, 1u64 << 38, b, 1);
        let full_old = complete(1, a); let full_new = complete(2, b);
        for max_work in [0, 10, 512, 8192] {
            for max_edit_distance in [0, 4, 32] {
                let limits = ComparisonLimits { max_work, max_edit_distance, ..limits() };
                let observed = ObservedComparison::build_ranges(&old, &new, old.range(), new.range(),
                    generation(), limits, &comparison_budget, allocation(1), || false).unwrap();
                let full = CaptureComparison::build(&full_old, &full_new, generation(), limits,
                    &comparison_budget, allocation(2), || false).unwrap();
                verify(&observed);
                assert_eq!(observed.quality(), full.quality());
                assert_eq!(observed.relation(), full.relation());
                assert_eq!(observed.stats(), full.stats());
                assert!(observed.stats().work_units <= max_work);
                assert_eq!(observed.spans().len(), full.spans().len());
                for (a, b) in observed.spans().iter().zip(full.spans()) {
                    assert_eq!(a.kind(), b.kind());
                    assert_eq!(a.before().start().get() - old.range().start().get(), b.before().start().get());
                    assert_eq!(a.before().end().get() - old.range().start().get(), b.before().end().get());
                    assert_eq!(a.after().start().get() - new.range().start().get(), b.after().start().get());
                    assert_eq!(a.after().end().get() - new.range().start().get(), b.after().end().get());
                }
            }
        }
    }
}

#[test]
fn empty_selections_and_split_utf16_units_remain_original_bytes() {
    let old = retained(&budget(901), 1, 100, b"\xff\xfea\0\0\xd8\0\xdc\r\0\n\0", 1);
    let new = retained(&budget(902), 1, 200, b"\xff\xfea\x01\0\xd8\0\xdc\r\0\n\0", 1);
    let comparison_budget = budget(903);
    for (a, b) in [(range(103, 107), range(203, 207)),
        (range(103, 103), range(203, 207)), (range(103, 107), range(207, 207)),
        (range(112, 112), range(212, 212))] {
        let diff = ObservedComparison::build_ranges(&old, &new, a, b, generation(), limits(),
            &comparison_budget, allocation(1), || false).unwrap();
        verify(&diff);
        assert_eq!(diff.quality(), ComparisonQuality::Exact);
        if a.is_empty() && b.is_empty() {
            assert_eq!(diff.relation(), ComparisonRelation::Identical);
            assert!(diff.spans().is_empty());
        }
    }
    let empty = retained(&budget(904), 1, 0, b"", 1);
    let diff = ObservedComparison::build_ranges(&empty, &new, empty.range(), new.range(),
        generation(), limits(), &comparison_budget, allocation(1), || false).unwrap();
    verify(&diff);
    assert_eq!(diff.stats().edit_distance, Some(new.bytes().len()));
}

#[test]
fn original_ranges_can_end_at_the_largest_byte_offset() {
    let old = retained(&budget(901), 1, u64::MAX - 5, b"abcde", 1);
    let new = retained(&budget(902), 1, 19, b"abcde", 1);
    let comparison_budget = budget(903);
    let diff = ObservedComparison::build_ranges(&old, &new, old.range(), new.range(),
        generation(), limits(), &comparison_budget, allocation(1), || false).unwrap();
    verify(&diff);
    assert_eq!(diff.relation(), ComparisonRelation::Identical);
    assert_eq!(diff.corresponding_after(range(u64::MAX - 2, u64::MAX)), Some(range(22, 24)));
}

#[test]
fn short_reads_admit_only_the_delivered_prefix_without_upgrading_evidence() {
    let request = request(owner(901), 1).with_range(range(100, 110)).unwrap();
    let old = recorded(request, range(100, 105), 1u64 << 35, Some(105),
        ExtentConsistency::ShortRead, b"abcde");
    let new = retained(&budget(902), 1, 200, b"abXde", 1);
    let comparison_budget = budget(903);
    let diff = ObservedComparison::build_ranges(&old, &new, old.range(), new.range(),
        generation(), limits(), &comparison_budget, allocation(1), || false).unwrap();
    verify(&diff);
    assert_eq!(diff.before().request(), request);
    assert_eq!(diff.before().consistency(), ExtentConsistency::ShortRead);
    assert!(!diff.before().request_filled());
    assert_eq!(diff.before().observed_length(), ByteLength::new(1u64 << 35));
    assert_eq!(diff.before().final_length(), Some(ByteLength::new(105)));
    drop(diff);
    assert!(matches!(ObservedComparison::build_ranges(&old, &new, range(100, 110), new.range(),
        generation(), limits(), &comparison_budget, allocation(1), || false),
        Err(ComparisonError::InvalidRange)));
    assert!(matches!(ObservedComparison::build_ranges(&old, &new, range(106, 106), new.range(),
        generation(), limits(), &comparison_budget, allocation(1), || false),
        Err(ComparisonError::InvalidRange)));
    let diff = ObservedComparison::build_ranges(&old, &new, range(105, 105), range(200, 200),
        generation(), limits(), &comparison_budget, allocation(1), || false).unwrap();
    verify(&diff);
}

#[test]
fn delivery_checks_request_delivered_range_digest_metadata_and_query() {
    let old = retained(&budget(901), 1, 100, b"one", 1);
    let new = retained(&budget(902), 1, 200, b"two", 1);
    let comparison_budget = budget(903);
    let diff = ObservedComparison::build_ranges(&old, &new, old.range(), new.range(),
        generation(), limits(), &comparison_budget, allocation(1), || false).unwrap();
    assert_eq!(diff.validate_delivery(&old.clone(), &new.clone(), generation()), Ok(()));
    let changed_bytes = retained(&budget(901), 1, 100, b"ONE", 1);
    let changed_revision = retained(&budget(901), 2, 100, b"one", 1);
    let changed_owner = retained(&budget(905), 1, 100, b"one", 1);
    let shorter = recorded(old.request(), range(100, 102), old.observed_length().get(),
        old.final_length().map(|n| n.get()), ExtentConsistency::ShortRead, b"on");
    let metadata = recorded(old.request(), old.range(), old.observed_length().get(),
        old.final_length().map(|n| n.get()), ExtentConsistency::UnchangedMetadata, old.bytes());
    let changed_length = recorded(old.request(), old.range(), old.observed_length().get() + 1,
        Some(old.observed_length().get() + 1), ExtentConsistency::HostSupplied, old.bytes());
    let changed_final = recorded(old.request(), old.range(), old.observed_length().get(),
        Some(103), ExtentConsistency::ChangedDuringRead, old.bytes());
    for replacement in [&changed_bytes, &changed_revision, &changed_owner, &shorter,
        &metadata, &changed_length, &changed_final] {
        assert_eq!(diff.validate_delivery(replacement, &new, generation()), Err(ComparisonError::Stale));
    }
    assert_eq!(diff.validate_delivery(&new, &old, generation()), Err(ComparisonError::Stale));
    assert_eq!(diff.validate_delivery(&old, &changed_bytes, generation()), Err(ComparisonError::Stale));
    assert_eq!(diff.validate_delivery(&old, &new, QueryGeneration::new(owner(903), 2).unwrap()),
        Err(ComparisonError::Stale));
}

#[test]
fn invalid_ranges_limits_and_comparison_owner_do_not_reserve() {
    let old = retained(&budget(901), 1, 100, b"abc", 1);
    let new = retained(&budget(902), 1, 200, b"def", 1);
    let comparison_budget = budget(903);
    for a in [range(99, 100), range(100, 104), range(104, 104), range(u64::MAX, u64::MAX)] {
        assert!(matches!(ObservedComparison::build_ranges(&old, &new, a, new.range(),
            generation(), limits(), &comparison_budget, allocation(1), || false),
            Err(ComparisonError::InvalidRange)));
    }
    for invalid in [
        ComparisonLimits::default(),
        ComparisonLimits { max_source_bytes: 2, ..limits() },
        ComparisonLimits { max_edit_distance: MAX_DIFF_EDITS + 1, ..limits() },
        ComparisonLimits { max_work: MAX_DIFF_WORK + 1, ..limits() },
    ] {
        assert!(matches!(ObservedComparison::build_ranges(&old, &new, old.range(), new.range(),
            generation(), invalid, &comparison_budget, allocation(1), || false),
            Err(ComparisonError::Limits)));
    }
    assert!(matches!(ObservedComparison::build_ranges(&old, &new,
        range(100, 101 + MAX_DIFF_RANGE_BYTES as u64), new.range(),
        generation(), limits(), &comparison_budget, allocation(1), || false),
        Err(ComparisonError::Limits)));
    assert!(matches!(ObservedComparison::build_ranges(&old, &new, old.range(), new.range(),
        QueryGeneration::new(owner(906), 1).unwrap(), limits(), &comparison_budget,
        allocation(1), || false), Err(ComparisonError::OwnerMismatch)));
    assert_eq!(comparison_budget.accounting().reserved().get(), 0);
}

#[test]
fn cancellation_and_denied_admission_release_only_comparison_capacity() {
    let before_budget = budget(901); let after_budget = budget(902);
    let old = retained(&before_budget, 1, 100, b"old retained original bytes", 1);
    let new = retained(&after_budget, 1, 200, b"new retained original bytes", 1);
    let source_charge = (before_budget.accounting().reserved(), after_budget.accounting().reserved());
    let comparison_budget = budget(903);
    assert!(matches!(ObservedComparison::build_ranges(&old, &new, old.range(), new.range(),
        generation(), limits(), &comparison_budget, allocation(1), || true),
        Err(ComparisonError::Canceled)));
    assert!(matches!(ObservedComparison::build_ranges(&old, &new, old.range(), new.range(),
        generation(), limits(), &comparison_budget, allocation(1),
        || comparison_budget.accounting().reserved().get() > 0), Err(ComparisonError::Canceled)));
    assert_eq!(comparison_budget.accounting().reserved().get(), 0);
    let tiny = ResourceBudget::new(owner(903), ByteLength::new(1)).unwrap();
    assert!(matches!(ObservedComparison::build_ranges(&old, &new, old.range(), new.range(),
        generation(), limits(), &tiny, allocation(1), || false), Err(ComparisonError::ResourceDenied)));
    assert_eq!(tiny.accounting().reserved().get(), 0);
    let existing = comparison_budget.try_reserve_managed(owner(903), allocation(1), ByteLength::new(128)).unwrap();
    assert!(matches!(ObservedComparison::build_ranges(&old, &new, old.range(), new.range(),
        generation(), limits(), &comparison_budget, allocation(1), || false),
        Err(ComparisonError::ResourceDenied)));
    assert_eq!(comparison_budget.accounting().reserved().get(), 128);
    drop(existing);
    let diff = ObservedComparison::build_ranges(&old, &new, old.range(), new.range(),
        generation(), limits(), &comparison_budget, allocation(1), || false).unwrap();
    assert!(comparison_budget.accounting().reserved().get() > 0);
    verify(&diff);
    drop(diff);
    assert_eq!(comparison_budget.accounting().reserved().get(), 0);
    assert_eq!((before_budget.accounting().reserved(), after_budget.accounting().reserved()), source_charge);
}

#[test]
fn edit_limited_observations_recover_only_verified_interior_correspondence() {
    let shared = b"fn unchanged() {\n    return retained_source();\n}\n\0\xff".repeat(12);
    let mut a = vec![b'A'; 160]; a.extend_from_slice(&shared); a.extend_from_slice(&[b'C'; 160]);
    let mut b = vec![b'B'; 380]; b.extend_from_slice(&shared); b.extend_from_slice(&[b'D'; 260]);
    let old = retained(&budget(901), 1, 1u64 << 35, &a, 1);
    let new = retained(&budget(902), 1, 1u64 << 38, &b, 1);
    let comparison_budget = budget(903);
    let diff = ObservedComparison::build_ranges(&old, &new, old.range(), new.range(),
        generation(), ComparisonLimits { max_edit_distance: 0, ..limits() },
        &comparison_budget, allocation(1), || false).unwrap();
    verify(&diff);
    assert_eq!(diff.quality(), ComparisonQuality::EditLimit);
    assert_eq!(diff.stats().edit_distance, None);
    assert!(diff.spans().iter().any(|s| s.kind() == CorrespondenceKind::Unresolved));
    let equal = diff.spans().iter().find(|s| s.kind() == CorrespondenceKind::Equal).unwrap();
    assert!(equal.before().len().get() >= 32);
    assert_eq!(diff.corresponding_after(equal.before()), Some(equal.after()));
    assert_eq!(diff.corresponding_after(old.range()), None);
    drop(diff);
    for max_work in 0..64 {
        let diff = ObservedComparison::build_ranges(&old, &new, old.range(), new.range(),
            generation(), ComparisonLimits { max_edit_distance: 0, max_work, ..limits() },
            &comparison_budget, allocation(1), || false).unwrap();
        verify(&diff);
        assert!(diff.stats().work_units <= max_work);
        assert_ne!(diff.relation(), ComparisonRelation::Identical);
    }
}
