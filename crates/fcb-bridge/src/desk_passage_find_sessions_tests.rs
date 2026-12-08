//! Real observed-reader transfers and registry lifecycle. No search receipts
//! are fabricated; fixture files remain available for independent replay.
use super::*;
use std::fs;
use crate::observed_reader_sessions::Command as ObservedCommand;
use fcb_app::host::observed_reader::ObservedReaderEncoding;

fn field(text: &str, key: &str) -> u64 {
    text.split_once(&format!("\"{key}\":\"")).unwrap().1.split('"').next().unwrap().parse().unwrap()
}
fn populate(desks: &DeskSessions, bytes: &[u8], raw: bool) -> u64 {
    let desk = desks.create().unwrap(); desks.start(desk, || false).unwrap();
    let readers = ObservedReaderSessions::new(); let reader = readers.create().unwrap();
    let root = std::env::temp_dir().join(format!("fcb-desk-passage-find-{}-{reader}", std::process::id()));
    fs::create_dir(&root).unwrap(); let source = root.join("source.txt");
    fs::write(&source, bytes).unwrap();
    readers.open_file(reader, &source, || false).unwrap();
    readers.execute(reader, ObservedCommand::Window { offset: 0, bytes: 64,
        encoding: ObservedReaderEncoding::Utf8 }, || false).unwrap();
    let retained = if raw {
        desks.import_observation_bytes(desk, &readers, reader, 0, 1, 1, 0, bytes.len() as u64, || false)
    } else {
        desks.import_observation(desk, &readers, reader, 0, 1, 1, 0, bytes.len() as u64, || false)
    }.unwrap();
    assert_eq!(field(retained.as_str(), "model_revision"), 1);
    // Every later query and activation must use the independent desk backing.
    fs::write(&source, b"changed source without the selected evidence").unwrap();
    readers.close(reader).unwrap();
    desk
}
fn find(generation: u64, needle: &str, raw: bool) -> Command<'_> {
    if raw {
        Command::FindPassageBytes { expected: 1, generation, needle: needle.as_bytes(),
            max_matches: 1, max_scan_bytes: 4096, start_after: 0 }
    } else {
        Command::FindPassages { expected: 1, generation, needle, max_matches: 1,
            max_scan_bytes: 4096, start_after: 0, case_sensitive: false }
    }
}
fn read(desks: &DeskSessions, desk: u64, generation: u64) -> Result<HostResponse, AccessError> {
    desks.execute(desk, Command::ReadPassageHit { expected: 1, generation, index: 0 }, || false)
}
fn assert_original(reply: &HostResponse, owner: u64, hex: &str) {
    assert_eq!(field(reply.as_str(), "owner"), owner);
    assert_eq!(field(reply.as_str(), "additional_source_bytes_read"), 0);
    assert!(reply.as_str().contains(&format!("\"original_hex\":\"{hex}\"")));
    assert!(reply.as_str().contains("\"source_reopened\":false"));
    assert!(reply.as_str().contains("\"whole_file_immutable\":false"));
}

#[test]
fn passage_query_authority_is_local_to_each_handle_even_for_identical_generations() {
    for raw in [false, true] {
        let desks = DeskSessions::new();
        let first = populate(&desks, b"cat CAT cat", raw);
        let second = populate(&desks, b"dog DOG dog", raw);
        let accepted = desks.execute(first, find(37, "cat", raw), || false).unwrap();
        assert_eq!(field(accepted.as_str(), "matches_seen"), if raw { 2 } else { 3 });
        assert_eq!(read(&desks, second, 37).err(), Some(AccessError::Desk(DeskSessionError::MissingQuery)));
        desks.execute(second, find(37, "dog", raw), || false).unwrap();
        assert_original(&read(&desks, first, 37).unwrap(), first, "636174");
        assert_original(&read(&desks, second, 37).unwrap(), second, "646f67");
        let foreign_readers = ObservedReaderSessions::new(); let foreign = foreign_readers.create().unwrap();
        assert_eq!(read(&desks, foreign, 37).err(), Some(AccessError::Unknown));
        foreign_readers.close(foreign).unwrap();
        let cell = desks.get(first).unwrap(); let held = lock(&cell.state).unwrap();
        assert_eq!(read(&desks, first, 37).err(), Some(AccessError::Busy));
        assert_original(&read(&desks, second, 37).unwrap(), second, "646f67");
        drop(held); drop(cell);
        desks.execute(first, Command::ClearPassageQuery { expected: 1, generation: 37 }, || false).unwrap();
        assert_eq!(read(&desks, first, 37).err(), Some(AccessError::Desk(DeskSessionError::MissingQuery)));
        assert_original(&read(&desks, second, 37).unwrap(), second, "646f67");
        desks.close(first).unwrap(); desks.close(second).unwrap();
    }
}

#[test]
fn canceling_an_entered_replacement_preserves_accepted_passage_hits_and_the_other_desk() {
    for raw in [false, true] {
        let desks = DeskSessions::new();
        let first = populate(&desks, b"cat CAT cat", raw);
        let second = populate(&desks, b"dog DOG dog", raw);
        desks.execute(first, find(1, "cat", raw), || false).unwrap();
        desks.execute(second, find(1, "dog", raw), || false).unwrap();
        let mut entered = false;
        let refused = desks.execute(first, find(2, "replacement", raw), || {
            if !entered {
                entered = true;
                assert_eq!(read(&desks, first, 1).err(), Some(AccessError::Busy));
                assert_original(&read(&desks, second, 1).unwrap(), second, "646f67");
                desks.cancel(first).unwrap();
            }
            false
        });
        assert!(entered); assert_eq!(refused.err(), Some(AccessError::Canceled));
        let current = desks.execute(first, Command::State, || false).unwrap();
        assert_eq!(field(current.as_str(), "model_revision"), 1);
        assert_eq!(field(current.as_str(), "last_attempt"), 1);
        assert_eq!(field(current.as_str(), "accepted_passage_query_generation"), 1);
        assert_eq!(field(current.as_str(), "last_passage_query_attempt"), 2);
        assert_original(&read(&desks, first, 1).unwrap(), first, "636174");
        assert_eq!(desks.execute(first, find(2, "cat", raw), || false).err(),
            Some(AccessError::Desk(DeskSessionError::StaleQuery)));
        let next = desks.execute(first, Command::NextPassageMatches { expected: 1,
            accepted_generation: 1, generation: 3 }, || false).unwrap();
        assert_eq!(field(next.as_str(), "scope_generation"), 1);
        assert_eq!(field(next.as_str(), "scope_occurrence_id"), 2);
        assert_original(&read(&desks, first, 3).unwrap(), first, if raw { "636174" } else { "434154" });
        assert_original(&read(&desks, second, 1).unwrap(), second, "646f67");
        desks.close(first).unwrap(); desks.close(second).unwrap();
    }
}

#[test]
fn canceled_delivery_after_host_acceptance_recovers_the_query_without_replaying_it() {
    for raw in [false, true] {
        let desks = DeskSessions::new(); let desk = populate(&desks, b"cat CAT cat", raw);
        let lost = desks.with_session(desk, || false, |session, stop| {
            let accepted = if raw {
                session.search_kept_passages_bytes(1, 7, b"cat", 1, 4096, 0, &mut *stop)
            } else {
                session.search_kept_passages(1, 7, "cat", 1, 4096, 0, false, &mut *stop)
            }?;
            assert_eq!(session.accepted_passage_query(), Some(7));
            desks.cancel(desk)?;
            Ok(accepted)
        });
        assert_eq!(lost.err(), Some(AccessError::Canceled));
        let recovered = desks.execute(desk, Command::State, || false).unwrap();
        assert_eq!(field(recovered.as_str(), "accepted_passage_query_generation"), 7);
        assert_eq!(field(recovered.as_str(), "last_passage_query_attempt"), 7);
        assert_eq!(field(recovered.as_str(), "model_revision"), 1);
        assert_eq!(field(recovered.as_str(), "last_attempt"), 1);
        assert_eq!(recovered.as_str().matches("\"passage\":").count(), 1);
        assert!(recovered.as_str().contains("\"passage_query_retains_sources\":true"));
        assert_original(&read(&desks, desk, 7).unwrap(), desk, "636174");
        assert_eq!(desks.execute(desk, find(7, "cat", raw), || false).err(),
            Some(AccessError::Desk(DeskSessionError::StaleQuery)));
        let next = desks.execute(desk, Command::NextPassageMatches { expected: 1,
            accepted_generation: 7, generation: 8 }, || false).unwrap();
        assert_eq!(field(next.as_str(), "scope_generation"), 7);
        assert_eq!(field(next.as_str(), "page_start_after"), 1);
        assert_eq!(read(&desks, desk, 7).err(), Some(AccessError::Desk(DeskSessionError::StaleQuery)));
        assert_original(&read(&desks, desk, 8).unwrap(), desk, if raw { "636174" } else { "434154" });
        desks.close(desk).unwrap();
    }
}

#[test]
fn closing_an_entered_passage_query_holds_admission_until_the_worker_drains() {
    for raw in [false, true] {
        let desks = DeskSessions::new();
        let first = populate(&desks, b"cat CAT cat", raw);
        let second = populate(&desks, b"dog DOG dog", raw);
        desks.execute(first, find(1, "cat", raw), || false).unwrap();
        desks.execute(second, find(1, "dog", raw), || false).unwrap();
        let reserved = desks.budget.accounting().reserved().get();
        assert_eq!(desks.live.load(Ordering::Acquire), MAX_DESK_SESSIONS);
        let mut entered = false;
        let closed = desks.execute(first, find(2, "cat", raw), || {
            if !entered {
                entered = true; desks.close(first).unwrap();
                assert_eq!(desks.live.load(Ordering::Acquire), MAX_DESK_SESSIONS);
                assert_eq!(desks.budget.accounting().reserved().get(), reserved);
                assert_eq!(desks.create().err(), Some(AccessError::Capacity));
                assert_eq!(read(&desks, first, 1).err(), Some(AccessError::Unknown));
                assert_original(&read(&desks, second, 1).unwrap(), second, "646f67");
            }
            false
        });
        assert!(entered); assert_eq!(closed.err(), Some(AccessError::Closed));
        assert_eq!(desks.live.load(Ordering::Acquire), MAX_DESK_SESSIONS - 1);
        assert!(desks.budget.accounting().reserved().get() < reserved);
        let replacement = desks.create().unwrap(); assert_ne!(replacement, first);
        desks.start(replacement, || false).unwrap();
        assert_eq!(desks.execute(replacement, Command::ReadPassageHit { expected: 0,
            generation: 1, index: 0 }, || false).err(), Some(AccessError::Desk(DeskSessionError::MissingQuery)));
        desks.close(replacement).unwrap(); desks.close(second).unwrap();
        assert_eq!(desks.live.load(Ordering::Acquire), 0);
        assert_eq!(desks.budget.accounting().reserved().get(), 0);
    }
}
