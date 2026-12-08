#![forbid(unsafe_code)]
#![cfg(feature = "snapshot")]

use std::io::Cursor;
use fcb::{ArenaOwnerId, ByteLength, ByteOffset, ByteRange, FileId, SourceRevision};
use fcb::search::{QueryGeneration, ResourceAllocationId, ResourceBudget};
use fcb::search::paged_snapshot::{PagedCapture, PagedSnapshot};
use fcb::search::snapshot::{SnapshotBytes, SnapshotData, SnapshotEntry, SnapshotLimits};
use fcb::search::trail::{append_selection, append_selections, TrailBytes, TrailEntry, TrailError, TrailView};
use fcb::search::trail::context::{TrailContext, TrailContextError, TrailContextEvidence,
    TrailContextStatus, MAX_TRAIL_CONTEXT_CANDIDATES, MAX_TRAIL_CONTEXT_LABEL_BYTES,
    MAX_TRAIL_CONTEXT_RATIONALE_BYTES};

fn owner() -> ArenaOwnerId { ArenaOwnerId::new(893).unwrap() }
fn allocation(n: u64) -> ResourceAllocationId { ResourceAllocationId::new(n).unwrap() }
fn generation(n: u64) -> QueryGeneration { QueryGeneration::new(owner(), n).unwrap() }
fn range(start: u64, end: u64) -> ByteRange { ByteRange::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap() }
fn budget() -> ResourceBudget { ResourceBudget::new(owner(), ByteLength::new(128 * 1024 * 1024)).unwrap() }
fn ids(first: u64) -> [ResourceAllocationId; 5] { [allocation(first), allocation(first + 1), allocation(first + 2), allocation(first + 3), allocation(first + 4)] }
fn saved(source: &[u8], path: &[u8], budget: &ResourceBudget, first: u64)
    -> (PagedSnapshot<Cursor<Vec<u8>>>, PagedCapture) {
    let limits = SnapshotLimits { max_file_bytes: SnapshotLimits::default().max_file_bytes.max(source.len()),
        ..SnapshotLimits::default() };
    let encoded = SnapshotBytes::encode(owner(), true, "trail-context-v1", &[SnapshotEntry {
        path, observed_bytes: source.len() as u64, data: SnapshotData::Captured(source),
    }], limits, budget, allocation(first), || false).unwrap();
    let mut archive = PagedSnapshot::open(Cursor::new(encoded.bytes().to_vec()), owner(), limits,
        budget, allocation(first + 1), || false).unwrap();
    let capture = PagedCapture::load(&mut archive, 0, FileId::new(owner(), first).unwrap(),
        SourceRevision::new(owner(), first).unwrap(), budget,
        [allocation(first + 2), allocation(first + 3)], || false).unwrap();
    (archive, capture)
}
fn build(capture: &PagedCapture, path: &[u8], selected: ByteRange, limit: usize,
    budget: &ResourceBudget, first: u64) -> TrailContext {
    TrailContext::build(capture, path, selected, generation(first), limit, budget, ids(first), || false).unwrap()
}

#[test]
fn selected_range_precedes_containing_and_nearby_declarations_without_semantic_claims() {
    let budget = budget();
    let source = b"fn before() {}\nfn selected() { let value = 1; }\nfn after() {}\n";
    let (_archive, capture) = saved(source, b"src/context.rs", &budget, 1);
    let start = source.windows(5).position(|w| w == b"value").unwrap() as u64;
    let selected = range(start, start + 5);
    let report = build(&capture, b"src/context.rs", selected, 16, &budget, 10);
    assert_eq!(report.status(), TrailContextStatus::Complete);
    assert!(report.context_complete());
    assert_eq!(report.selection(), selected);
    assert_eq!(report.candidates()[0].id(), 1);
    assert!(report.candidates()[0].required());
    assert_eq!(report.candidates()[0].original_range(), selected);
    assert_eq!(report.candidates()[0].evidence().code(), "explicit-user-selection");
    assert_eq!(report.candidates()[1].label(), "selected");
    assert_eq!(report.candidates()[1].distance_bytes(), 0);
    assert!(report.candidates()[1].rationale().contains("not compiler-resolved"));
    for (index, candidate) in report.candidates().iter().enumerate() {
        assert_eq!(candidate.id(), index as u64 + 1);
        assert!(candidate.label().len() <= MAX_TRAIL_CONTEXT_LABEL_BYTES);
        assert!(candidate.rationale().len() <= MAX_TRAIL_CONTEXT_RATIONALE_BYTES);
        if index > 0 {
            assert!(!candidate.required());
            assert_eq!(candidate.evidence(), TrailContextEvidence::Declaration);
            assert!(!candidate.original_range().is_empty());
        }
    }
    assert_eq!(report.reference_bytes(), report.candidates().iter().map(|r| r.original_range().len().get()).sum::<u64>());
}

#[test]
fn exact_range_dedup_preserves_explicit_selection_and_overlaps_remain_distinct() {
    let budget = budget();
    let source = b"mod outer { pub fn inner() {} }\nfn last() {}\n";
    let (_archive, capture) = saved(source, b"src/context.rs", &budget, 1);
    let first = build(&capture, b"src/context.rs", range(0, 0), 16, &budget, 10);
    let inner = first.candidates().iter().find(|c| c.label() == "inner").unwrap().original_range();
    let report = build(&capture, b"src/context.rs", inner, 16, &budget, 20);
    assert_eq!(report.stats().duplicate_ranges, 1);
    assert_eq!(report.candidates().iter().filter(|c| c.original_range() == inner).count(), 1);
    assert!(report.candidates()[0].required());
    let enclosing = report.candidates().iter().find(|c| c.label() == "outer").unwrap();
    assert!(enclosing.original_range().start() <= inner.start());
    assert!(enclosing.original_range().end() >= inner.end());
    assert!(report.reference_bytes() > source.len() as u64,
        "overlapping reviewed ranges count their original bytes independently");
}

#[test]
fn bounded_nearest_rows_and_equal_distance_ties_use_original_range_order() {
    let budget = budget();
    let source = b"fn left() {}    fn right() {}";
    let (_archive, capture) = saved(source, b"src/context.rs", &budget, 1);
    let inventory = build(&capture, b"src/context.rs", range(0, 0), 16, &budget, 10);
    let left = inventory.candidates().iter().find(|c| c.label() == "left").unwrap().original_range();
    let right = inventory.candidates().iter().find(|c| c.label() == "right").unwrap().original_range();
    let middle = left.end().get() + (right.start().get() - left.end().get()) / 2;
    let first = build(&capture, b"src/context.rs", range(middle, middle), 2, &budget, 20);
    let second = build(&capture, b"src/context.rs", range(middle, middle), 2, &budget, 30);
    assert_eq!(first.candidates().len(), 2);
    assert_eq!(first.stats().omitted_candidate_limit, 1);
    assert!(!first.context_complete());
    assert_eq!(first.candidates()[1].label(), "left");
    assert_eq!(first.candidates()[1].original_range(), second.candidates()[1].original_range());
    let one = build(&capture, b"src/context.rs", range(middle, middle), 1, &budget, 40);
    assert_eq!(one.candidates().len(), 1);
    assert_eq!(one.stats().omitted_candidate_limit, 2);
}

#[test]
fn utf16_context_ranges_and_raw_mid_scalar_selection_remain_original_bytes() {
    let budget = budget();
    let text = "fn first() {}\r\nfn selected() { let x = \"🦀\"; }\r\n";
    let mut source = vec![0xff, 0xfe];
    for unit in text.encode_utf16() { source.extend_from_slice(&unit.to_le_bytes()); }
    let (_archive, capture) = saved(&source, b"src/context.rs", &budget, 1);
    let start = 2 + text[..text.find("selected").unwrap()].encode_utf16().count() as u64 * 2;
    // The mandatory range deliberately begins in the middle of a code unit.
    let selected = range(start + 1, start + 5);
    let report = build(&capture, b"src/context.rs", selected, 16, &budget, 10);
    assert_eq!(report.candidates()[0].original_range(), selected);
    let declaration = report.candidates().iter().find(|c| c.label() == "selected").unwrap();
    let evidence = declaration.original_range();
    assert!(evidence.start().get() <= start);
    assert_eq!(evidence.start().get() % 2, 0);
    assert_eq!(evidence.end().get() % 2, 0);
    let bytes = &source[evidence.start().get() as usize..evidence.end().get() as usize];
    let units: Vec<u16> = bytes.chunks_exact(2).map(|p| u16::from_le_bytes([p[0], p[1]])).collect();
    assert!(String::from_utf16(&units).unwrap().contains("fn selected()"));
}

#[test]
fn unsupported_language_encoding_and_oversize_context_preserve_user_selection() {
    let budget = budget();
    let (_a, capture) = saved(b"opaque source", b"notes.unknown", &budget, 1);
    let unsupported = build(&capture, b"notes.unknown", range(2, 8), 16, &budget, 10);
    assert_eq!(unsupported.status(), TrailContextStatus::UnsupportedLanguage);
    assert_eq!(unsupported.candidates().len(), 1);
    assert_eq!(unsupported.reference_bytes(), 6);
    let (_b, malformed) = saved(b"fn x() {}\xff", b"bad.rs", &budget, 20);
    let unsupported = build(&malformed, b"bad.rs", range(9, 10), 16, &budget, 30);
    assert_eq!(unsupported.status(), TrailContextStatus::UnsupportedEncoding);
    assert_eq!(unsupported.candidates()[0].original_range(), range(9, 10));
    let large = vec![b' '; fcb::search::MAX_SYMBOL_SOURCE_BYTES + 1];
    let (_c, oversized) = saved(&large, b"large.rs", &budget, 40);
    let limited = build(&oversized, b"large.rs", range(0, large.len() as u64), 16, &budget, 50);
    assert_eq!(limited.status(), TrailContextStatus::SourceLimit);
    assert_eq!(limited.reference_bytes(), large.len() as u64);
    assert_eq!(limited.candidates().len(), 1);
    assert!(!limited.context_complete());
}

#[test]
fn invalid_ranges_limits_and_owner_mismatch_do_not_admit_metadata() {
    let budget = budget(); let (_archive, capture) = saved(b"abc", b"a.rs", &budget, 1);
    let before = budget.accounting().reserved().get();
    assert!(matches!(TrailContext::build(&capture, b"a.rs", range(0, 4), generation(10), 16,
        &budget, ids(10), || false), Err(TrailContextError::InvalidRange)));
    for limit in [0, MAX_TRAIL_CONTEXT_CANDIDATES + 1] {
        assert!(matches!(TrailContext::build(&capture, b"a.rs", range(0, 0), generation(10), limit,
            &budget, ids(10), || false), Err(TrailContextError::InvalidLimits)));
    }
    let duplicate = [allocation(10); 5];
    assert!(matches!(TrailContext::build(&capture, b"a.rs", range(0, 0), generation(10), 16,
        &budget, duplicate, || false), Err(TrailContextError::InvalidLimits)));
    let foreign = QueryGeneration::new(ArenaOwnerId::new(894).unwrap(), 1).unwrap();
    assert!(matches!(TrailContext::build(&capture, b"a.rs", range(0, 0), foreign, 16,
        &budget, ids(10), || false), Err(TrailContextError::OwnerMismatch)));
    assert_eq!(budget.accounting().reserved().get(), before);
}

#[test]
fn optional_resource_denial_retains_selection_and_mandatory_denial_refuses() {
    let source_budget = budget();
    let (_archive, capture) = saved(b"fn x() {}", b"a.rs", &source_budget, 1);
    // The capture has its own admitted source budget. A narrow metadata budget
    // admits the required review row but cannot admit the outline workspace.
    let metadata = ResourceBudget::new(owner(), ByteLength::new(4096)).unwrap();
    let report = build(&capture, b"a.rs", range(0, 1), 1, &metadata, 10);
    assert_eq!(report.status(), TrailContextStatus::ResourceLimited);
    assert_eq!(report.candidates().len(), 1);
    drop(report); assert_eq!(metadata.accounting().reserved().get(), 0);
    let refused = ResourceBudget::new(owner(), ByteLength::new(1)).unwrap();
    assert!(matches!(TrailContext::build(&capture, b"a.rs", range(0, 1), generation(10), 1,
        &refused, ids(10), || false), Err(TrailContextError::ResourceDenied)));
    assert_eq!(refused.accounting().reserved().get(), 0);
}

#[test]
fn cancellation_before_and_during_extraction_releases_only_candidate_admissions() {
    let budget = budget(); let (_archive, capture) = saved(b"fn x() {}", b"a.rs", &budget, 1);
    let before = budget.accounting().reserved().get();
    assert!(matches!(TrailContext::build(&capture, b"a.rs", range(0, 1), generation(10), 16,
        &budget, ids(10), || true), Err(TrailContextError::Canceled)));
    assert!(matches!(TrailContext::build(&capture, b"a.rs", range(0, 1), generation(10), 16,
        &budget, ids(10), || budget.accounting().reserved().get() > before), Err(TrailContextError::Canceled)));
    assert_eq!(budget.accounting().reserved().get(), before);
}

#[test]
fn long_optional_labels_are_reported_as_omitted_without_truncation() {
    let budget = budget();
    let name = "a".repeat(MAX_TRAIL_CONTEXT_LABEL_BYTES + 1);
    let source = format!("fn {name}() {{}}\nfn small() {{}}\n");
    let (_archive, capture) = saved(source.as_bytes(), b"a.rs", &budget, 1);
    let report = build(&capture, b"a.rs", range(0, 0), 16, &budget, 10);
    assert_eq!(report.stats().omitted_label_limit, 1);
    assert!(report.candidates().iter().any(|c| c.label() == "small"));
    assert!(!report.context_complete());
}

#[test]
fn extractor_limit_is_separate_from_the_retained_candidate_limit() {
    let budget = budget(); let mut source = String::new();
    for index in 0..=fcb::search::MAX_SYMBOL_ITEMS { source.push_str(&format!("fn item_{index}() {{}}\n")); }
    let (_archive, capture) = saved(source.as_bytes(), b"many.rs", &budget, 1);
    let report = build(&capture, b"many.rs", range(0, 0), MAX_TRAIL_CONTEXT_CANDIDATES, &budget, 10);
    assert_eq!(report.status(), TrailContextStatus::ExtractionLimited);
    assert_eq!(report.stats().extracted_candidates, fcb::search::MAX_SYMBOL_ITEMS);
    assert_eq!(report.candidates().len(), MAX_TRAIL_CONTEXT_CANDIDATES);
    assert_eq!(report.stats().omitted_candidate_limit,
        fcb::search::MAX_SYMBOL_ITEMS - (MAX_TRAIL_CONTEXT_CANDIDATES - 1));
    assert!(!report.context_complete(), "a bounded inventory cannot establish all source declarations");
}

#[test]
fn old_capture_context_survives_archive_drop_and_rejects_same_path_replacement() {
    let budget = budget();
    let (old_archive, old) = saved(b"fn old() {}", b"same.rs", &budget, 1);
    drop(old_archive);
    let report = build(&old, b"same.rs", range(3, 6), 16, &budget, 10);
    let (_new_archive, new) = saved(b"fn new() {}", b"same.rs", &budget, 20);
    assert_eq!(report.validate_source(&old, generation(10)), Ok(()));
    assert_eq!(report.validate_source(&new, generation(10)), Err(TrailContextError::StaleSource));
    assert_eq!(report.validate_source(&old, generation(11)), Err(TrailContextError::StaleSource));
    assert!(report.candidates().iter().any(|c| c.label() == "old"));
    assert!(!report.candidates().iter().any(|c| c.label() == "new"));
    assert_ne!(report.source_digest(), new.source_digest());
    assert_eq!(report.file(), old.file()); assert_eq!(report.revision(), old.revision());
}

#[test]
fn reviewed_batch_appends_once_preserving_prior_duplicates_notes_and_parent_digest() {
    let budget = budget(); let (archive, capture) = saved(b"fn a() {}\nfn b() {}", b"a.rs", &budget, 1);
    let entry = TrailEntry { archive: archive.directory().digest(), source: capture.source_digest(),
        source_length: capture.bytes().len() as u64, path: b"a.rs", range: range(0, 1), rationale: "old visit" };
    let previous = TrailBytes::encode(owner(), "Prior title", None, &[entry, entry], &budget, allocation(10), || false).unwrap();
    let original = previous.bytes().to_vec();
    let parent = TrailView::open(previous.bytes(), || false).unwrap();
    let report = build(&capture, b"a.rs", range(3, 4), 16, &budget, 20);
    let entries: Vec<_> = report.candidates().iter().map(|candidate| TrailEntry {
        range: candidate.original_range(), rationale: candidate.rationale(), ..entry
    }).collect();
    let appended = append_selections(owner(), Some(parent), "ignored", &entries, &budget,
        [allocation(30), allocation(31)], || false).unwrap();
    let view = TrailView::open(appended.bytes(), || false).unwrap();
    assert_eq!(view.title(), "Prior title"); assert_eq!(view.parent_digest(), Some(parent.digest()));
    assert_eq!(view.len(), parent.len() + entries.len());
    assert_eq!(view.entry(0).unwrap(), entry); assert_eq!(view.entry(1).unwrap(), entry);
    for (i, expected) in entries.iter().enumerate() { assert_eq!(view.entry(i + 2).unwrap(), *expected); }
    assert_eq!(previous.bytes(), original);
    assert_eq!(view.reference_bytes(), 2 + report.reference_bytes());
    let single = append_selection(owner(), Some(parent), "ignored", entries[0], &budget,
        [allocation(32), allocation(33)], || false).unwrap();
    let batch = append_selections(owner(), Some(parent), "ignored", &entries[..1], &budget,
        [allocation(34), allocation(35)], || false).unwrap();
    assert_eq!(single.bytes(), batch.bytes(), "legacy single append is the same canonical batch path");
}

#[test]
fn empty_overfull_canceled_and_invalid_batches_preserve_parent_artifact() {
    let budget = budget(); let (archive, capture) = saved(b"abc", b"a", &budget, 1);
    let entry = TrailEntry { archive: archive.directory().digest(), source: capture.source_digest(),
        source_length: 3, path: b"a", range: range(0, 1), rationale: "preserve" };
    let previous = TrailBytes::encode(owner(), "Prior", None, &[entry], &budget, allocation(10), || false).unwrap();
    let original = previous.bytes().to_vec(); let view = TrailView::open(previous.bytes(), || false).unwrap();
    let before = budget.accounting().reserved().get();
    assert!(matches!(append_selections(owner(), Some(view), "", &[], &budget,
        [allocation(20), allocation(21)], || false), Err(TrailError::Limit)));
    let too_many = vec![entry; fcb::search::trail::MAX_TRAIL_ITEMS];
    assert!(matches!(append_selections(owner(), Some(view), "", &too_many, &budget,
        [allocation(20), allocation(21)], || false), Err(TrailError::Limit)));
    assert!(matches!(append_selections(owner(), Some(view), "", &[entry], &budget,
        [allocation(20), allocation(21)], || true), Err(TrailError::Canceled)));
    let invalid = TrailEntry { range: range(0, 4), ..entry };
    assert!(matches!(append_selections(owner(), Some(view), "", &[entry, invalid], &budget,
        [allocation(20), allocation(21)], || false), Err(TrailError::Range)));
    assert_eq!(previous.bytes(), original);
    assert_eq!(budget.accounting().reserved().get(), before);
}

#[cfg(feature = "markdown")]
#[test]
fn qualified_markdown_rows_are_heading_spans_not_section_bodies() {
    let budget = budget();
    let source = b"# First\n\nbody of first\n\n## Second\n\nbody of second\n";
    let (_archive, capture) = saved(source, b"guide.md", &budget, 1);
    let start = source.windows(4).position(|w| w == b"body").unwrap() as u64;
    let report = build(&capture, b"guide.md", range(start, start + 4), 16, &budget, 10);
    assert_eq!(report.status(), TrailContextStatus::Complete);
    assert_eq!(report.stats().extracted_candidates, 2);
    for row in &report.candidates()[1..] {
        assert_eq!(row.evidence(), TrailContextEvidence::Heading);
        let r = row.original_range(); let bytes = &source[r.start().get() as usize..r.end().get() as usize];
        assert!(bytes.starts_with(b"#"));
        assert!(!bytes.windows(4).any(|w| w == b"body"));
        assert!(row.rationale().contains("heading source span"));
    }
}

#[cfg(feature = "markdown")]
#[test]
fn unqualified_markdown_provenance_preserves_selection_without_guessing_heading_ranges() {
    let budget = budget();
    let source = b"---\ntitle: Example\n---\n# Heading\n\nbody\n";
    let (_archive, capture) = saved(source, b"guide.md", &budget, 1);
    let report = build(&capture, b"guide.md", range(0, 3), 16, &budget, 10);
    assert_eq!(report.status(), TrailContextStatus::InvalidProvenance);
    assert_eq!(report.candidates().len(), 1);
    assert_eq!(report.candidates()[0].original_range(), range(0, 3));
    assert!(!report.context_complete());
}

#[cfg(not(feature = "markdown"))]
#[test]
fn optional_markdown_capability_is_reported_without_losing_explicit_selection() {
    let budget = budget(); let (_archive, capture) = saved(b"# Heading", b"guide.md", &budget, 1);
    let report = build(&capture, b"guide.md", range(0, 1), 16, &budget, 10);
    assert_eq!(report.status(), TrailContextStatus::CapabilityUnavailable);
    assert_eq!(report.candidates().len(), 1);
}
