use super::*;

#[test]
fn confirmed_recovery_refuses_foreign_or_stale_captures_and_exhausted_note_sequences() {
    let (mut desk, _, saved, pane, file, revision) = cancel_recovery_setup();
    for (target_file, target_revision, sequence, error) in [
        (FileId::new(owner(77), file.get()).unwrap(), revision, 1, DeskError::OwnerMismatch),
        (file, SourceRevision::new(owner(77), revision.get()).unwrap(), 1, DeskError::OwnerMismatch),
        (FileId::new(desk.owner(), file.get() + 1).unwrap(), revision, 1, DeskError::StaleRevision),
        (file, SourceRevision::new(desk.owner(), revision.get() + 1).unwrap(), 1, DeskError::StaleRevision),
        (file, revision, 2, DeskError::StalePassage),
    ] {
        let attempt = desk.last_attempt() + 1;
        assert_eq!(desk.reattach_observed_passage_range(2, attempt, saved.passage, sequence, pane,
            target_file, target_revision, range(4, 10), 1000, [alloc(3000), alloc(3001)], || false), Err(error));
        assert_eq!(desk.revision(), 2);
        let original = desk.observed_passage(2, saved.passage).unwrap();
        assert_eq!(original.observation(), saved.observation); assert_eq!(original.selection(), range(0, 6));
        assert_eq!(original.update_sequence(), 1);
    }
    // Exercise the checked counter boundary without 2^64 accepted edits.
    desk.state.observed_passages[0].update_sequence = u64::MAX;
    let next_source = desk.next_source_identity().unwrap();
    assert_eq!(desk.reattach_observed_passage_range(2, desk.last_attempt() + 1, saved.passage,
        u64::MAX, pane, file, revision, range(4, 10), 1000, [alloc(3000), alloc(3001)], || false),
        Err(DeskError::IdentityExhausted));
    assert_eq!(desk.revision(), 2); assert_eq!(desk.next_source_identity().unwrap(), next_source);
    assert_eq!(desk.observed_passage(2, saved.passage).unwrap().update_sequence(), u64::MAX);
    assert_eq!(desk.observed_passage(2, saved.passage).unwrap().observation(), saved.observation);
}


#[test]
fn confirmed_observed_recovery_replaces_an_unshared_row_at_full_logical_capacity() {
    let limits = DeskLimits { sources: 2, source_bytes: 22, retained_bytes: 44, ..DeskLimits::default() };
    let (mut desk, budget) = setup(limits);
    let base = (1u64 << 40) + 29;
    let old = extent(base, 42, b"prefix__needle__suffix");
    let saved = import(&mut desk, &old, range(base + 8, base + 14));
    desk.edit_observed_passage(1, 2, saved.passage, 1, "Reason", "Keep\nthis\0note", || false).unwrap();
    let (pane, file, revision) = recovery_target(&mut desk, b"01234567needleabcdefgh");
    let at = desk.location(pane, 3).unwrap();
    let history = desk.history().to_vec();
    let old_view = desk.read_observed_passage(3, saved.passage, alloc(6000), || false).unwrap();
    let old_identity = old_view.extent().request().file();
    let first_identity = desk.next_source_identity().unwrap();
    let changed = desk.reattach_observed_passage_range(3, 4, saved.passage, 2, pane, file, revision,
        range(8, 14), first_identity, [alloc(3000), alloc(3001)], || false).unwrap();
    assert_eq!(changed.change.revision, 4); assert_eq!(changed.passage, saved.passage);
    assert_ne!(changed.observation, saved.observation);
    let passage = desk.observed_passage(4, saved.passage).unwrap();
    assert_eq!(passage.observation(), changed.observation); assert_eq!(passage.selection(), range(8, 14));
    assert_eq!(passage.label(), "Reason"); assert_eq!(passage.body(), "Keep\nthis\0note");
    assert_eq!(passage.kind(), DeskObservedPassageKind::DecodedText); assert_eq!(passage.update_sequence(), 3);
    let fresh = desk.observation(4, changed.observation).unwrap();
    assert_eq!(fresh.extent().range(), range(0, 22));
    assert_eq!(fresh.extent().bytes(), b"01234567needleabcdefgh");
    assert_eq!(fresh.extent().consistency(), ExtentConsistency::HostSupplied);
    assert_eq!(fresh.extent().observed_length(), ByteLength::new(22));
    assert_eq!(fresh.extent().final_length(), Some(ByteLength::new(22)));
    assert_eq!(fresh.origin_owner(), desk.owner()); assert_eq!(fresh.origin_file(), file.get());
    assert_eq!(fresh.origin_observation(), revision.get()); assert_eq!(fresh.path_bytes(), b"retained-target.rs");
    assert!(fresh.extent().request().file().get() >= first_identity);
    assert_ne!(fresh.extent().request().file(), old_identity);
    assert_eq!(desk.next_source_identity().unwrap(), changed.next_source_identity);
    assert!(matches!(desk.observation(4, saved.observation), Err(DeskError::MissingObservation)));
    assert_eq!(desk.retained_source_count(), 2); assert_eq!(desk.retained_source_bytes(), 44);
    assert_eq!(desk.location(pane, 4).unwrap(), at); assert_eq!(desk.history(), history.as_slice());
    assert_eq!(old_view.range(), range(base + 8, base + 14)); assert_eq!(old_view.text(), "needle");
    assert_eq!(old_view.extent().bytes(), b"prefix__needle__suffix");
    let held = budget.accounting().reserved();
    drop(old_view);
    assert!(budget.accounting().reserved().get() < held.get());
}

#[test]
fn confirmed_observed_recovery_preserves_shared_old_evidence_and_allocates_fresh_rows() {
    let (mut desk, _) = setup(DeskLimits { sources: 3, ..DeskLimits::default() });
    let base = 1u64 << 40;
    let old = extent(base, 42, b"prefix__needle__suffix");
    let first = import(&mut desk, &old, range(base + 8, base + 14));
    let second = import(&mut desk, &old, range(base + 8, base + 11));
    let (pane, file, revision) = recovery_target(&mut desk, b"01234567needleabcdefgh");
    let changed = desk.reattach_observed_passage_range(3, 4, first.passage, 1, pane, file, revision,
        range(8, 14), 1000, [alloc(3000), alloc(3001)], || false).unwrap();
    assert_eq!(desk.retained_source_count(), 3);
    let original = desk.observation(4, first.observation).unwrap();
    assert_eq!(original.extent().bytes(), old.bytes());
    assert_eq!(desk.observed_passage(4, second.passage).unwrap().observation(), first.observation);
    assert_eq!(desk.observed_passage(4, second.passage).unwrap().selection(), range(base + 8, base + 11));
    assert_eq!(desk.observed_passage(4, second.passage).unwrap().update_sequence(), 1);
    let moved_again = desk.reattach_observed_passage_range(4, 5, second.passage, 1, pane, file, revision,
        range(8, 11), 1001, [alloc(3100), alloc(3101)], || false).unwrap();
    assert_eq!(desk.retained_source_count(), 3);
    assert_ne!(moved_again.observation, changed.observation);
    assert!(matches!(desk.observation(5, first.observation), Err(DeskError::MissingObservation)));
    assert_eq!(desk.observed_passage(5, first.passage).unwrap().observation(), changed.observation);
    assert_eq!(desk.read_observed_passage(5, first.passage, alloc(4000), || false).unwrap().text(), "needle");
    assert_eq!(desk.read_observed_passage(5, second.passage, alloc(4001), || false).unwrap().text(), "nee");
    assert!(moved_again.next_source_identity > changed.next_source_identity);
}

#[test]
fn recovery_source_and_byte_limits_preserve_shared_notes_and_resource_denial_keeps_old_evidence() {
    for (limits, error) in [
        (DeskLimits { sources: 2, ..DeskLimits::default() }, DeskError::SourceLimit),
        (DeskLimits { retained_bytes: 12, ..DeskLimits::default() }, DeskError::RetainedByteLimit),
    ] {
        let (mut desk, budget) = setup(limits);
        let old = extent(0, 42, b"needle");
        let first = import(&mut desk, &old, range(0, 6));
        let second = import(&mut desk, &old, range(0, 3));
        let (pane, file, revision) = recovery_target(&mut desk, b"needle");
        let reserved = budget.accounting().reserved();
        assert_eq!(desk.reattach_observed_passage_range(3, 4, first.passage, 1, pane, file, revision,
            range(0, 6), 1000, [alloc(3000), alloc(3001)], || false), Err(error));
        assert_eq!(desk.revision(), 3); assert_eq!(desk.last_attempt(), 4);
        assert_eq!(desk.observed_passages().len(), 2); assert_eq!(desk.retained_source_count(), 2);
        assert_eq!(desk.observed_passage(3, first.passage).unwrap().observation(), first.observation);
        assert_eq!(desk.observed_passage(3, second.passage).unwrap().observation(), first.observation);
        assert_eq!(budget.accounting().reserved(), reserved);
    }

    let (mut desk, budget) = setup(DeskLimits { sources: 2, retained_bytes: 12, ..DeskLimits::default() });
    let old = extent(0, 42, b"needle");
    let saved = desk.import_observation_bytes(0, 1, &old, b"old", DetectedEncoding::Unsupported,
        range(0, 6), 500, alloc(1001), || false).unwrap();
    let (pane, file, revision) = recovery_target(&mut desk, b"needle");
    let reserved = budget.accounting().reserved();
    let remaining = budget.accounting().capacity().get() - reserved.get();
    let pressure = budget.try_reserve_managed(desk.owner(), alloc(4000), ByteLength::new(remaining)).unwrap();
    assert_eq!(desk.reattach_observed_passage_range(2, 3, saved.passage, 1, pane, file, revision,
        range(0, 6), 1000, [alloc(3000), alloc(3001)], || false), Err(DeskError::ResourceDenied));
    assert_eq!(desk.revision(), 2); assert_eq!(desk.retained_source_count(), 2);
    assert_eq!(desk.observed_passage(2, saved.passage).unwrap().observation(), saved.observation);
    assert_eq!(desk.observation(2, saved.observation).unwrap().extent().bytes(), b"needle");
    let burned = desk.next_source_identity().unwrap();
    assert!(burned > 1000);
    drop(pressure);
    let changed = desk.reattach_observed_passage_range(2, 4, saved.passage, 1, pane, file, revision,
        range(0, 6), burned, [alloc(3000), alloc(3001)], || false).unwrap();
    assert!(changed.next_source_identity > burned);
    assert_eq!(desk.observed_passage(4, saved.passage).unwrap().kind(), DeskObservedPassageKind::OriginalBytes);
}

fn cancel_recovery_setup() -> (ReadingDesk, ResourceBudget, DeskObservationChange, DeskPaneId, FileId, SourceRevision) {
    let (mut desk, budget) = setup(DeskLimits::default());
    let old = extent(0, 42, b"needle");
    let saved = import(&mut desk, &old, range(0, 6));
    let (pane, file, revision) = recovery_target(&mut desk, b"new needle here");
    (desk, budget, saved, pane, file, revision)
}

#[test]
fn confirmed_recovery_cancellation_at_every_checkpoint_is_atomic_and_attempts_cannot_replay() {
    let (mut probe, _, saved, pane, file, revision) = cancel_recovery_setup();
    let mut polls = 0;
    probe.reattach_observed_passage_range(2, 3, saved.passage, 1, pane, file, revision,
        range(4, 10), 1000, [alloc(3000), alloc(3001)], || { polls += 1; false }).unwrap();
    for stop in 1..=polls {
        let (mut desk, budget, saved, pane, file, revision) = cancel_recovery_setup();
        let at = desk.location(pane, 2).unwrap(); let history = desk.history().to_vec();
        let reserved = budget.accounting().reserved(); let mut seen = 0;
        assert_eq!(desk.reattach_observed_passage_range(2, 3, saved.passage, 1, pane, file, revision,
            range(4, 10), 1000, [alloc(3000), alloc(3001)], || { seen += 1; seen == stop }),
            Err(DeskError::Canceled));
        assert_eq!(desk.revision(), 2); assert_eq!(desk.last_attempt(), 3);
        assert_eq!(desk.retained_source_count(), 2); assert_eq!(desk.observed_passages().len(), 1);
        let passage = desk.observed_passage(2, saved.passage).unwrap();
        assert_eq!(passage.observation(), saved.observation); assert_eq!(passage.selection(), range(0, 6));
        assert_eq!(passage.update_sequence(), 1);
        assert_eq!(desk.location(pane, 2).unwrap(), at); assert_eq!(desk.history(), history.as_slice());
        assert_eq!(budget.accounting().reserved(), reserved);
        assert_eq!(desk.reattach_observed_passage_range(2, 3, saved.passage, 1, pane, file, revision,
            range(4, 10), 1001, [alloc(3000), alloc(3001)], || false), Err(DeskError::StaleAttempt));
        desk.reattach_observed_passage_range(2, 4, saved.passage, 1, pane, file, revision,
            range(4, 10), 1001, [alloc(3000), alloc(3001)], || false).unwrap();
        assert_eq!(desk.observed_passage(4, saved.passage).unwrap().update_sequence(), 2);
    }
}


fn recovery_target(desk: &mut ReadingDesk, bytes: &[u8]) -> (DeskPaneId, FileId, SourceRevision) {
    let identity = desk.next_source_identity().unwrap();
    let file = FileId::new(desk.owner(), identity).unwrap();
    let revision = SourceRevision::new(desk.owner(), identity).unwrap();
    let capture = SourceCapture::from_bytes(desk.owner(), file, revision, "retained-target.rs", bytes.to_vec()).unwrap();
    let pane = desk.open(desk.revision(), desk.last_attempt() + 1, capture, 0, None,
        alloc(2000), || false).unwrap().active.unwrap();
    (pane, file, revision)
}

#[test]
fn observed_recovery_validation_uses_full_width_old_offsets_without_mutating_the_desk() {
    let (mut desk, budget) = setup(DeskLimits::default());
    let base = (1u64 << 40) + 29;
    let old = extent(base, 42, b"prefix__needle__suffix");
    let saved = import(&mut desk, &old, range(base + 8, base + 14));
    let (pane, file, revision) = recovery_target(&mut desk, b"new needle location");
    desk.edit_observed_passage(2, 3, saved.passage, 1, "Reason", "Keep\nthis\0note", || false).unwrap();
    let location = desk.location(pane, 3).unwrap();
    let history = desk.history().to_vec();
    let next_source = desk.next_source_identity().unwrap();
    let bytes = desk.retained_source_bytes();
    let reserved = budget.accounting().reserved();
    let mut polls = 0;
    desk.validate_observed_passage_destination(3, saved.passage, 2, pane, file, revision,
        range(4, 10), [alloc(3000), alloc(3001)], || { polls += 1; false }).unwrap();
    for stop in 1..=polls {
        let mut seen = 0;
        assert_eq!(desk.validate_observed_passage_destination(3, saved.passage, 2, pane, file, revision,
            range(4, 10), [alloc(3000), alloc(3001)], || { seen += 1; seen == stop }), Err(DeskError::Canceled));
        assert_eq!(budget.accounting().reserved(), reserved);
    }
    for (expected, sequence, selected, error) in [
        (2, 2, range(4, 10), DeskError::StaleRevision),
        (3, 1, range(4, 10), DeskError::StalePassage),
        (3, 2, range(0, 6), DeskError::SelectionMismatch),
        (3, 2, range(4, 9), DeskError::SelectionMismatch),
    ] {
        assert_eq!(desk.validate_observed_passage_destination(expected, saved.passage, sequence, pane, file, revision,
            selected, [alloc(3000), alloc(3001)], || false), Err(error));
    }
    assert_eq!(desk.validate_observed_passage_destination(3, saved.passage, 2, pane,
        FileId::new(owner(77), file.get()).unwrap(), revision, range(4, 10),
        [alloc(3000), alloc(3001)], || false), Err(DeskError::OwnerMismatch));
    assert_eq!(desk.validate_observed_passage_destination(3, saved.passage, 2, pane,
        file, SourceRevision::new(desk.owner(), revision.get() + 1).unwrap(), range(4, 10),
        [alloc(3000), alloc(3001)], || false), Err(DeskError::StaleRevision));
    let passage = desk.observed_passage(3, saved.passage).unwrap();
    assert_eq!(passage.selection(), range(base + 8, base + 14));
    assert_eq!(passage.label(), "Reason"); assert_eq!(passage.body(), "Keep\nthis\0note");
    assert_eq!(passage.update_sequence(), 2); assert_eq!(passage.observation(), saved.observation);
    assert_eq!(desk.revision(), 3); assert_eq!(desk.last_attempt(), 3);
    assert_eq!(desk.location(pane, 3).unwrap(), location); assert_eq!(desk.history(), history.as_slice());
    assert_eq!(desk.next_source_identity().unwrap(), next_source);
    assert_eq!(desk.retained_source_bytes(), bytes); assert_eq!(budget.accounting().reserved(), reserved);
}

#[test]
fn observed_recovery_preserves_text_encoding_scalar_and_crlf_semantics_without_rounding() {
    for (encoding, original, selected, target, destination, compatible) in [
        (DetectedEncoding::Utf8 { has_bom: false }, b"\n".as_slice(), range(0, 1), b"\r\n".as_slice(), range(1, 2), false),
        (DetectedEncoding::Utf8 { has_bom: false }, b"\r".as_slice(), range(0, 1), b"\r\n".as_slice(), range(0, 1), false),
        (DetectedEncoding::Utf8 { has_bom: false }, b"\xa9".as_slice(), range(0, 1), b"\xc3\xa9".as_slice(), range(1, 2), false),
        (DetectedEncoding::Utf16Le, b"\xff\xfeA\0".as_slice(), range(2, 4), b"\xfe\xffA\0".as_slice(), range(2, 4), false),
        (DetectedEncoding::Utf16Le, b"\xff\xfeA\0".as_slice(), range(2, 4), b"\xff\xfe\0A\0\0".as_slice(), range(3, 5), false),
        (DetectedEncoding::Utf8 { has_bom: false }, b"x\xef\xbb\xbf".as_slice(), range(1, 4), b"\xef\xbb\xbf".as_slice(), range(0, 3), false),
        (DetectedEncoding::Utf8 { has_bom: false }, b"a".as_slice(), range(0, 1), b"\xef\xbb\xbfa".as_slice(), range(3, 4), true),
        (DetectedEncoding::Utf16Be, b"\xfe\xff\xd8\x3e\xdd\x80".as_slice(), range(2, 6),
            b"\xfe\xff\0A\xd8\x3e\xdd\x80\0B".as_slice(), range(4, 8), true),
    ] {
        for raw in [false, true] {
            let (mut desk, budget) = setup(DeskLimits::default());
            let old = extent(0, 42, original);
            let saved = if raw {
                desk.import_observation_bytes(0, 1, &old, b"old", encoding, selected, 500, alloc(1001), || false).unwrap()
            } else {
                desk.import_observation(0, 1, &old, b"old", encoding, selected, 500, alloc(1001), || false).unwrap()
            };
            let (pane, file, revision) = recovery_target(&mut desk, target);
            let reserved = budget.accounting().reserved();
            let result = desk.validate_observed_passage_destination(2, saved.passage, 1, pane, file, revision,
                destination, [alloc(3000), alloc(3001)], || false);
            if raw || compatible { assert_eq!(result, Ok(())); }
            else { assert!(matches!(result, Err(DeskError::SelectionMismatch | DeskError::InvalidLocation))); }
            assert_eq!(desk.observed_passage(2, saved.passage).unwrap().selection(), selected);
            assert_eq!(desk.revision(), 2); assert_eq!(desk.last_attempt(), 2);
            assert_eq!(budget.accounting().reserved(), reserved);
            let first_identity = desk.next_source_identity().unwrap();
            let moved = desk.reattach_observed_passage_range(2, 3, saved.passage, 1, pane, file, revision,
                destination, first_identity, [alloc(3000), alloc(3001)], || false);
            if raw || compatible {
                let moved = moved.unwrap();
                let passage = desk.observed_passage(3, saved.passage).unwrap();
                assert_eq!(passage.selection(), destination); assert_eq!(passage.observation(), moved.observation);
                assert_eq!(passage.update_sequence(), 2);
                assert_eq!(passage.kind(), if raw { DeskObservedPassageKind::OriginalBytes } else { DeskObservedPassageKind::DecodedText });
            } else {
                assert!(matches!(moved, Err(DeskError::SelectionMismatch | DeskError::InvalidLocation)));
                assert_eq!(desk.revision(), 2); assert_eq!(desk.last_attempt(), 3);
                assert_eq!(desk.observed_passage(2, saved.passage).unwrap().observation(), saved.observation);
            }
        }
    }
}

#[test]
fn original_byte_recovery_never_requires_a_decoder_or_decoder_scratch_admission() {
    let (mut desk, budget) = setup(DeskLimits::default());
    let old = extent(1u64 << 40, 42, b"\xff\0\xa9");
    let saved = desk.import_observation_bytes(0, 1, &old, b"arbitrary",
        DetectedEncoding::Unsupported, old.range(), 500, alloc(1001), || false).unwrap();
    let (pane, file, revision) = recovery_target(&mut desk, b"p\xff\0\xa9q");
    let reserved = budget.accounting().reserved();
    let remaining = budget.accounting().capacity().get() - reserved.get();
    let _pressure = budget.try_reserve_managed(desk.owner(), alloc(4000), ByteLength::new(remaining)).unwrap();
    desk.validate_observed_passage_destination(2, saved.passage, 1, pane, file, revision,
        range(1, 4), [alloc(3000), alloc(3001)], || false).unwrap();
    assert_eq!(desk.observed_passage(2, saved.passage).unwrap().kind(), DeskObservedPassageKind::OriginalBytes);
    assert_eq!(desk.revision(), 2); assert_eq!(desk.last_attempt(), 2);
}


fn owner(n: u64) -> ArenaOwnerId { ArenaOwnerId::new(n).unwrap() }
fn alloc(n: u64) -> ResourceAllocationId { ResourceAllocationId::new(n).unwrap() }
fn range(a: u64, b: u64) -> ByteRange { ByteRange::new(ByteOffset::new(a), ByteOffset::new(b)).unwrap() }
fn setup(limits: DeskLimits) -> (ReadingDesk, ResourceBudget) {
    let budget = ResourceBudget::new(owner(900), ByteLength::new(256 * 1024 * 1024)).unwrap();
    (ReadingDesk::new(owner(900), limits, &budget, alloc(1)).unwrap(), budget)
}
fn extent(base: u64, revision: u64, bytes: &[u8]) -> ObservedExtent {
    let budget = ResourceBudget::new(owner(77), ByteLength::new(4 * 1024 * 1024)).unwrap();
    let request = CaptureRequest::new(FileId::new(owner(77), 41).unwrap(), SourceRevision::new(owner(77), revision).unwrap())
        .unwrap().with_range(range(base, base + bytes.len() as u64)).unwrap();
    ObservedExtent::from_bytes(request, ByteLength::new(base + bytes.len() as u64), bytes, &budget, alloc(1)).unwrap()
}
fn import(desk: &mut ReadingDesk, extent: &ObservedExtent, selected: ByteRange) -> DeskObservationChange {
    let attempt = desk.last_attempt() + 1;
    desk.import_observation(desk.revision(), attempt, extent, b"src/\xff.rs", DetectedEncoding::Utf8 { has_bom: false },
        selected, 500, alloc(1000 + attempt), || false).unwrap()
}

#[test]
fn two_passages_share_one_immutable_observation_and_keep_absolute_byte_offsets() {
    let (mut desk, budget) = setup(DeskLimits::default());
    let base = 1u64 << 40;
    let extent = extent(base, 42, b"prefix__needle__suffix");
    let first = import(&mut desk, &extent, range(base + 8, base + 14));
    let second = import(&mut desk, &extent, range(base + 8, base + 11));
    assert_eq!(first.observation, second.observation);
    assert_ne!(first.passage, second.passage);
    assert_eq!(desk.retained_source_count(), 1);
    assert_eq!(desk.retained_source_bytes(), extent.bytes().len() as u64);
    assert!(desk.panes().is_empty()); assert!(desk.history().is_empty()); assert!(desk.bookmarks().is_empty());
    let observation = desk.observation(2, first.observation).unwrap();
    assert_eq!(observation.path_bytes(), b"src/\xff.rs");
    assert_eq!(observation.origin_owner(), owner(77)); assert_eq!(observation.origin_file(), 41);
    assert_eq!(observation.origin_observation(), 42);
    assert_eq!(observation.extent().request().file().owner(), owner(900));
    assert_eq!(observation.extent().request().file().get(), 500);
    assert_eq!(first.next_source_identity, 501);
    let read = desk.read_observed_passage(2, first.passage, alloc(4000), || false).unwrap();
    assert_eq!(read.text(), "needle"); assert_eq!(read.range(), range(base + 8, base + 14));
    desk.forget_observed_passage(2, 3, first.passage, 1, || false).unwrap();
    assert_eq!(desk.retained_source_count(), 1);
    desk.forget_observed_passage(3, 4, second.passage, 1, || false).unwrap();
    assert_eq!(desk.retained_source_count(), 0);
    let held = budget.accounting().reserved().get();
    assert_eq!(read.extent().bytes(), extent.bytes());
    drop(read);
    assert!(budget.accounting().reserved().get() < held);
    assert_eq!(desk.next_source_identity().unwrap(), 501);
}

#[test]
fn passage_edits_forgets_and_attempt_replay_are_transactional() {
    let (mut desk, _) = setup(DeskLimits::default());
    let observed = extent(0, 42, b"a saved passage");
    let imported = import(&mut desk, &observed, range(2, 7));
    let id = imported.passage;
    desk.edit_observed_passage(1, 2, id, 1, "Review\0", "Personal\r\ntext 😀", || false).unwrap();
    assert_eq!(desk.observed_passage(2, id).unwrap().update_sequence(), 2);
    assert_eq!(desk.edit_observed_passage(2, 3, id, 1, "stale", "discard", || false), Err(DeskError::StalePassage));
    assert_eq!(desk.forget_observed_passage(2, 4, id, 1, || false), Err(DeskError::StalePassage));
    assert_eq!(desk.edit_observed_passage(2, 5, id, 2, "cancel", "discard", || true), Err(DeskError::Canceled));
    assert_eq!(desk.forget_observed_passage(2, 6, id, 2, || true), Err(DeskError::Canceled));
    assert_eq!(desk.forget_observed_passage(1, 7, id, 2, || false), Err(DeskError::StaleRevision));
    let passage = desk.observed_passage(2, id).unwrap();
    assert_eq!(passage.label(), "Review\0"); assert_eq!(passage.body(), "Personal\r\ntext 😀");
    assert_eq!(passage.selection(), range(2, 7));
    desk.forget_observed_passage(2, 7, id, 2, || false).unwrap();
    assert_eq!(desk.forget_observed_passage(7, 7, id, 2, || false), Err(DeskError::StaleAttempt));
    assert!(desk.observed_passages().is_empty()); assert_eq!(desk.retained_source_bytes(), 0);
}

#[test]
fn complete_sources_and_observations_share_source_bytes_and_bookmark_limits() {
    let (mut desk, _) = setup(DeskLimits { sources: 1, ..DeskLimits::default() });
    let observed = extent(0, 42, b"a saved passage");
    import(&mut desk, &observed, range(2, 7));
    let capture = SourceCapture::from_bytes(owner(900), FileId::new(owner(900), 501).unwrap(),
        SourceRevision::new(owner(900), 501).unwrap(), "complete.rs", b"whole".to_vec()).unwrap();
    assert_eq!(desk.open(1, 2, capture, 0, None, alloc(3000), || false), Err(DeskError::SourceLimit));
    let (mut desk, _) = setup(DeskLimits { bookmarks: 1, ..DeskLimits::default() });
    import(&mut desk, &observed, range(2, 7));
    assert_eq!(desk.import_observation(1, 2, &observed, b"src/\xff.rs", DetectedEncoding::Utf8 { has_bom: false },
        range(2, 4), 501, alloc(3001), || false), Err(DeskError::BookmarkLimit));
    let capture = SourceCapture::from_bytes(owner(900), FileId::new(owner(900), 501).unwrap(),
        SourceRevision::new(owner(900), 501).unwrap(), "complete.rs", b"whole".to_vec()).unwrap();
    let pane = desk.open(1, 3, capture, 0, None, alloc(3002), || false).unwrap().active.unwrap();
    assert_eq!(desk.apply(3, 4, DeskCommand::Bookmark { pane, label: "extra".into() }, || false), Err(DeskError::BookmarkLimit));
    let (mut desk, _) = setup(DeskLimits { retained_bytes: 10, ..DeskLimits::default() });
    assert_eq!(desk.import_observation(0, 1, &observed, b"p", DetectedEncoding::Utf8 { has_bom: false },
        range(2, 7), 1, alloc(3003), || false), Err(DeskError::RetainedByteLimit));
}

#[test]
fn cancellation_conflicting_evidence_and_split_scalars_never_publish_a_passage() {
    let (mut desk, _) = setup(DeskLimits::default());
    let observed = extent(0, 42, b"a saved passage");
    for stop in 1..=3 {
        let mut checks = 0;
        let attempt = desk.last_attempt() + 1;
        assert_eq!(desk.import_observation(0, attempt, &observed, b"p", DetectedEncoding::Utf8 { has_bom: false },
            range(2, 7), 1, alloc(100 + attempt), || { checks += 1; checks == stop }), Err(DeskError::Canceled));
        assert_eq!(desk.revision(), 0); assert!(desk.observed_passages().is_empty());
        assert_eq!(desk.retained_source_count(), 0);
    }
    let accepted = import(&mut desk, &observed, range(2, 7));
    let conflicting = extent(0, 42, b"a NEWER passage");
    assert_eq!(desk.import_observation(desk.revision(), desk.last_attempt() + 1, &conflicting, b"src/\xff.rs",
        DetectedEncoding::Utf8 { has_bom: false }, range(2, 7), 501, alloc(9000), || false), Err(DeskError::IdentityConflict));
    let unicode = extent(0, 43, "xxéyyzz".as_bytes());
    assert!(desk.import_observation(desk.revision(), desk.last_attempt() + 1, &unicode, b"p",
        DetectedEncoding::Utf8 { has_bom: false }, range(3, 4), 501, alloc(9001), || false).is_err());
    assert_eq!(desk.observed_passages().len(), 1);
    assert_eq!(desk.read_observed_passage(desk.revision(), accepted.passage, alloc(9002), || false).unwrap().text(), "saved");
}


fn sliced_extent(source: &[u8], captured: ByteRange, requested: ByteRange,
    consistency: crate::search::ExtentConsistency) -> ObservedExtent {
    let budget = ResourceBudget::new(owner(77), ByteLength::new(4 * 1024 * 1024)).unwrap();
    let request = CaptureRequest::new(FileId::new(owner(77), 41).unwrap(),
        SourceRevision::new(owner(77), 42).unwrap()).unwrap().with_range(requested).unwrap();
    let bytes = &source[captured.start().get() as usize..captured.end().get() as usize];
    let lease = budget.try_reserve_managed(owner(77), alloc(1), ByteLength::new(bytes.len() as u64 + 4096)).unwrap();
    ObservedExtent::restore_recorded(request, captured, ByteLength::new(source.len() as u64),
        Some(ByteLength::new(source.len() as u64)), consistency, bytes, lease).unwrap()
}

#[test]
fn one_source_observation_keeps_distinct_compatible_extents_and_deduplicates_exact_repeats() {
    let (mut desk, budget) = setup(DeskLimits::default());
    let source: Vec<_> = (0..200).map(|i| b'a' + (i % 26) as u8).collect();
    let a = sliced_extent(&source, range(0, 80), range(0, 80), crate::search::ExtentConsistency::HostSupplied);
    let b = sliced_extent(&source, range(64, 144), range(64, 144), crate::search::ExtentConsistency::HostSupplied);
    let c = sliced_extent(&source, range(144, 200), range(144, 200), crate::search::ExtentConsistency::HostSupplied);
    let first = import(&mut desk, &a, range(10, 20));
    let second = import(&mut desk, &b, range(80, 90));
    let third = import(&mut desk, &c, range(160, 170));
    let repeated = import(&mut desk, &b, range(100, 110));
    assert_ne!(first.observation, second.observation);
    assert_ne!(second.observation, third.observation);
    assert_eq!(second.observation, repeated.observation);
    assert_ne!(second.passage, repeated.passage);
    assert_eq!(desk.retained_source_count(), 3);
    assert_eq!(desk.retained_source_bytes(), 216);
    for (id, selected) in [(first.passage, range(10, 20)), (second.passage, range(80, 90)),
        (third.passage, range(160, 170)), (repeated.passage, range(100, 110))] {
        let text = desk.read_observed_passage(desk.revision(), id, alloc(9000 + id), || false).unwrap();
        assert_eq!(text.extent().range_bytes(selected).unwrap(),
            &source[selected.start().get() as usize..selected.end().get() as usize]);
        let observation = desk.observation(desk.revision(),
            desk.observed_passage(desk.revision(), id).unwrap().observation()).unwrap();
        assert_eq!(observation.origin_observation(), 42);
        assert_eq!(observation.origin_file(), 41);
    }
    // Each local row owns its own bounded payload; removing one never drops a
    // sibling or an independently retained view.
    let held = desk.read_observed_passage(desk.revision(), second.passage, alloc(9900), || false).unwrap();
    let before = budget.accounting().reserved().get();
    for id in [second.passage, repeated.passage] {
        desk.forget_observed_passage(desk.revision(), desk.last_attempt() + 1, id, 1, || false).unwrap();
    }
    assert_eq!(desk.retained_source_count(), 2);
    assert_eq!(desk.retained_source_bytes(), 136);
    assert_eq!(held.extent().range(), range(64, 144));
    drop(held);
    assert!(budget.accounting().reserved().get() < before);
}

#[test]
fn conflicting_overlapping_extents_and_metadata_leave_old_passages_unchanged() {
    let (mut desk, _) = setup(DeskLimits::default());
    let source = vec![b'a'; 16 * 1024];
    let first = sliced_extent(&source, range(0, 8192), range(0, 8192),
        crate::search::ExtentConsistency::HostSupplied);
    let kept = import(&mut desk, &first, range(16, 32));
    desk.edit_observed_passage(1, 2, kept.passage, 1, "Keep", "original note", || false).unwrap();
    let mut changed = source.clone(); changed[5000] = b'b';
    let conflicts = [
        (sliced_extent(&changed, range(4096, 12_288), range(4096, 12_288),
            crate::search::ExtentConsistency::HostSupplied), b"src/\xff.rs".as_slice(), DetectedEncoding::Utf8 { has_bom: false }),
        (sliced_extent(&source, range(4096, 12_288), range(4096, 12_288),
            crate::search::ExtentConsistency::HostSupplied), b"different".as_slice(), DetectedEncoding::Utf8 { has_bom: false }),
        (sliced_extent(&source, range(4096, 12_288), range(4096, 12_288),
            crate::search::ExtentConsistency::HostSupplied), b"src/\xff.rs".as_slice(), DetectedEncoding::Utf16Le),
        (sliced_extent(&source, range(4096, 12_288), range(4096, 12_288),
            crate::search::ExtentConsistency::UnchangedMetadata), b"src/\xff.rs".as_slice(), DetectedEncoding::Utf8 { has_bom: false }),
        (sliced_extent(&source[..15_000], range(4096, 12_288), range(4096, 12_288),
            crate::search::ExtentConsistency::HostSupplied), b"src/\xff.rs".as_slice(), DetectedEncoding::Utf8 { has_bom: false }),
    ];
    for (extent, path, encoding) in conflicts {
        let attempt = desk.last_attempt() + 1;
        assert_eq!(desk.import_observation(2, attempt, &extent, path, encoding, range(6000, 6010),
            501, alloc(10_000 + attempt), || false), Err(DeskError::IdentityConflict));
        assert_eq!(desk.revision(), 2);
        assert_eq!(desk.retained_source_count(), 1);
        let note = desk.observed_passage(2, kept.passage).unwrap();
        assert_eq!(note.body(), "original note"); assert_eq!(note.update_sequence(), 2);
    }
    let compatible = sliced_extent(&source, range(4096, 12_288), range(4096, 12_288),
        crate::search::ExtentConsistency::HostSupplied);
    let attempt = desk.last_attempt() + 1;
    let mut polls = 0;
    assert_eq!(desk.import_observation(2, attempt, &compatible, b"src/\xff.rs",
        DetectedEncoding::Utf8 { has_bom: false }, range(6000, 6010), 501, alloc(20_000), || {
            polls += 1; polls >= 4
        }), Err(DeskError::Canceled));
    assert_eq!(desk.revision(), 2); assert_eq!(desk.observed_passages().len(), 1);
    let accepted = import(&mut desk, &compatible, range(6000, 6010));
    assert_ne!(accepted.observation, kept.observation);
}

#[test]
fn identical_captured_prefixes_with_different_requests_remain_separate_evidence() {
    let (mut desk, _) = setup(DeskLimits::default());
    let source = vec![b'a'; 200];
    let a = sliced_extent(&source, range(0, 80), range(0, 100), crate::search::ExtentConsistency::ShortRead);
    let b = sliced_extent(&source, range(0, 80), range(0, 120), crate::search::ExtentConsistency::ShortRead);
    let first = import(&mut desk, &a, range(10, 20));
    let second = import(&mut desk, &b, range(10, 20));
    assert_ne!(first.observation, second.observation);
    assert_eq!(desk.retained_source_count(), 2);
    for (id, requested) in [(first.observation, range(0, 100)), (second.observation, range(0, 120))] {
        let extent = desk.observation(desk.revision(), id).unwrap().extent();
        assert_eq!(extent.request().range(), Some(requested));
        assert_eq!(extent.range(), range(0, 80)); assert!(!extent.request_filled());
    }
}

#[test]
fn original_byte_passages_keep_bom_fragments_and_split_utf8_utf16_units_without_decoding() {
    for (encoding, bytes, selected) in [
        (DetectedEncoding::Utf8 { has_bom: true }, b"\xef\xbb\xbf\xc3\xa9\0\xff".as_slice(), range(0, 1)),
        (DetectedEncoding::Utf8 { has_bom: false }, b"a\xc3\xa9z".as_slice(), range(2, 3)),
        (DetectedEncoding::Utf16Le, b"\xff\xfe\x3d\xd8\x00\xde\0\0".as_slice(), range(3, 6)),
        (DetectedEncoding::Utf16Be, b"\xfe\xff\xd8\x3d\xde\x00\0\0".as_slice(), range(3, 6)),
        (DetectedEncoding::Unsupported, b"\0\xff\x80A".as_slice(), range(0, 4)),
    ] {
        let (mut desk, _) = setup(DeskLimits::default());
        let observed = extent(0, 42, bytes);
        assert!(desk.import_observation(0, 1, &observed, b"binary", encoding,
            selected, 100, alloc(2), || false).is_err());
        let saved = desk.import_observation_bytes(0, 2, &observed, b"binary", encoding,
            selected, 100, alloc(3), || false).unwrap();
        let passage = desk.observed_passage(2, saved.passage).unwrap();
        assert_eq!(passage.kind(), DeskObservedPassageKind::OriginalBytes);
        assert_eq!(passage.selection(), selected);
        assert_eq!(desk.observation(2, saved.observation).unwrap().extent().range_bytes(selected).unwrap(),
            &bytes[selected.start().get() as usize..selected.end().get() as usize]);
        assert!(matches!(desk.read_observed_passage(2, saved.passage, alloc(4), || false),
            Err(DeskError::SelectionMismatch)));
        desk.edit_observed_passage(2, 3, saved.passage, 1, "Binary\0", "Exact bytes\r\n", || false).unwrap();
        let edited = desk.observed_passage(3, saved.passage).unwrap();
        assert_eq!(edited.kind(), DeskObservedPassageKind::OriginalBytes);
        assert_eq!(edited.body(), "Exact bytes\r\n");
    }
}

#[test]
fn raw_and_text_passages_share_observation_bytes_but_never_share_text_semantics() {
    let (mut desk, _) = setup(DeskLimits::default());
    let base = 1u64 << 40;
    let observed = extent(base, 42, b"prefix__needle__suffix");
    let selected = range(base + 8, base + 14);
    let text = import(&mut desk, &observed, selected);
    let raw = desk.import_observation_bytes(1, 2, &observed, b"src/\xff.rs",
        DetectedEncoding::Utf8 { has_bom: false }, selected, 501, alloc(3000), || false).unwrap();
    assert_eq!(raw.observation, text.observation);
    assert_eq!(desk.retained_source_count(), 1);
    assert_eq!(desk.retained_source_bytes(), observed.bytes().len() as u64);
    assert_eq!(desk.observed_passage(2, text.passage).unwrap().kind(), DeskObservedPassageKind::DecodedText);
    assert_eq!(desk.read_observed_passage(2, text.passage, alloc(3001), || false).unwrap().text(), "needle");
    assert!(matches!(desk.read_observed_passage(2, raw.passage, alloc(3002), || false),
        Err(DeskError::SelectionMismatch)));
    let changed = extent(base, 42, b"prefix__NEWEST__suffix");
    assert_eq!(desk.import_observation_bytes(2, 3, &changed, b"src/\xff.rs",
        DetectedEncoding::Utf8 { has_bom: false }, selected, 501, alloc(3003), || false),
        Err(DeskError::IdentityConflict));
    desk.forget_observed_passage(2, 4, text.passage, 1, || false).unwrap();
    assert_eq!(desk.observed_passage(4, raw.passage).unwrap().kind(), DeskObservedPassageKind::OriginalBytes);
    assert_eq!(desk.observation(4, raw.observation).unwrap().extent().range_bytes(selected).unwrap(), b"needle");
}

#[test]
fn original_byte_import_uses_retention_budget_without_a_decoder_reservation() {
    let (mut desk, budget) = setup(DeskLimits::default());
    let bytes = vec![b'a'; 4096];
    let observed = extent(0, 42, &bytes);
    let available = 8192;
    let blocked = 256 * 1024 * 1024 - budget.accounting().reserved().get() - available;
    let _blocker = budget.try_reserve_managed(owner(900), alloc(9000), ByteLength::new(blocked)).unwrap();
    assert_eq!(desk.import_observation(0, 1, &observed, b"p", DetectedEncoding::Utf8 { has_bom: false },
        range(0, 4096), 1, alloc(2), || false), Err(DeskError::ResourceDenied));
    assert_eq!(desk.revision(), 0);
    let saved = desk.import_observation_bytes(0, 2, &observed, b"p", DetectedEncoding::Utf8 { has_bom: false },
        range(0, 4096), 1, alloc(3), || false).unwrap();
    assert_eq!(desk.observation(2, saved.observation).unwrap().extent().bytes(), bytes);
    assert!(matches!(desk.read_observed_passage(2, saved.passage, alloc(4), || false),
        Err(DeskError::SelectionMismatch)));
}

#[test]
fn raw_selection_limits_unknown_holes_and_denied_allocations_leave_desk_unchanged() {
    let (mut desk, budget) = setup(DeskLimits::default());
    let bytes = vec![0xff; MAX_EXTENT_TEXT_BYTES + 1];
    let observed = extent(100, 42, &bytes);
    for selected in [range(100, 100), range(99, 101), range(100, 100 + bytes.len() as u64),
        range(100 + bytes.len() as u64, 101 + bytes.len() as u64)] {
        let attempt = desk.last_attempt() + 1;
        assert_eq!(desk.import_observation_bytes(0, attempt, &observed, b"p", DetectedEncoding::Utf8 { has_bom: false },
            selected, 1, alloc(1000 + attempt), || false), Err(DeskError::InvalidLocation));
        assert_eq!(desk.revision(), 0); assert!(desk.observed_passages().is_empty());
    }
    let before = budget.accounting().reserved().get();
    let attempt = desk.last_attempt() + 1;
    assert_eq!(desk.import_observation_bytes(0, attempt, &observed, b"p", DetectedEncoding::Utf8 { has_bom: false },
        range(100, 101), 1, alloc(1), || false), Err(DeskError::ResourceDenied));
    assert_eq!(budget.accounting().reserved().get(), before);
    assert_eq!(desk.revision(), 0); assert_eq!(desk.retained_source_count(), 0);
}

#[test]
fn every_raw_import_cancellation_boundary_preserves_existing_notes_and_releases_candidate_bytes() {
    let original = extent(0, 42, b"a saved passage");
    let raw = extent(0, 43, &[0xff; 8192]);
    let (mut probe, _) = setup(DeskLimits::default());
    import(&mut probe, &original, range(2, 7));
    let mut checks = 0;
    probe.import_observation_bytes(1, 2, &raw, b"raw", DetectedEncoding::Utf8 { has_bom: false },
        range(1, 8191), 501, alloc(3000), || { checks += 1; false }).unwrap();
    let (mut desk, budget) = setup(DeskLimits::default());
    let saved = import(&mut desk, &original, range(2, 7));
    desk.edit_observed_passage(1, 2, saved.passage, 1, "Keep", "Original note", || false).unwrap();
    let before = budget.accounting().reserved().get();
    for stop in 1..=checks {
        let attempt = desk.last_attempt() + 1;
        let mut polls = 0;
        assert_eq!(desk.import_observation_bytes(2, attempt, &raw, b"raw", DetectedEncoding::Utf8 { has_bom: false },
            range(1, 8191), 501, alloc(3000 + attempt), || { polls += 1; polls == stop }),
            Err(DeskError::Canceled));
        assert_eq!(desk.revision(), 2); assert_eq!(desk.observed_passages().len(), 1);
        assert_eq!(desk.observed_passage(2, saved.passage).unwrap().body(), "Original note");
        assert_eq!(budget.accounting().reserved().get(), before);
    }
}
