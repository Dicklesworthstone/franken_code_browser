//! Production registry transfers preserve both cancellation epochs and the
//! acceptance/delivery distinction. No native payloads are fabricated here.
use super::*;
use std::fs;
use crate::observed_reader_sessions::Command as ObservedCommand;
use fcb_app::host::observed_reader::ObservedReaderEncoding;

fn populated() -> (DeskSessions, u64, ObservedReaderSessions, u64) {
    let desks = DeskSessions::new(); let desk = desks.create().unwrap();
    desks.start(desk, || false).unwrap();
    let readers = ObservedReaderSessions::new(); let reader = readers.create().unwrap();
    let root = std::env::temp_dir().join(format!("fcb-desk-observed-registry-{}-{reader}", std::process::id()));
    fs::create_dir(&root).unwrap(); let path = root.join("source");
    fs::write(&path, b"exact retained evidence").unwrap();
    readers.open_file(reader, &path, || false).unwrap();
    readers.execute(reader, ObservedCommand::Window { offset: 0, bytes: 64,
        encoding: ObservedReaderEncoding::Utf8 }, || false).unwrap();
    (desks, desk, readers, reader)
}
fn field(text: &str, key: &str) -> u64 {
    text.split_once(&format!("\"{key}\":\"")).unwrap().1.split('"').next().unwrap().parse().unwrap()
}

#[test]
fn canceling_either_registry_rejects_transfer_before_publication_without_erasing_the_observation() {
    for cancel_reader in [true, false] {
        let (desks, desk, readers, reader) = populated();
        let mut polls = 0;
        let rejected = desks.import_observation(desk, &readers, reader, 0, 1, 1, 0, 5, || {
            polls += 1;
            if polls == 2 {
                if cancel_reader { readers.cancel(reader).unwrap(); } else { desks.cancel(desk).unwrap(); }
            }
            false
        });
        assert!(rejected.is_err_and(AccessError::canceled));
        let unchanged = desks.execute(desk, Command::State, || false).unwrap();
        assert_eq!(field(unchanged.as_str(), "model_revision"), 0);
        assert!(unchanged.as_str().contains("\"observed_passages\":[]"));
        let accepted = desks.import_observation(desk, &readers, reader, 0, 2, 1, 0, 5, || false).unwrap();
        let passage = field(accepted.as_str(), "passage");
        readers.close(reader).unwrap();
        let read = desks.execute(desk, Command::ObservedPassage { expected: 2, passage }, || false).unwrap();
        assert!(read.as_str().contains("\"text\":\"exact\""));
        assert!(read.as_str().contains("\"additional_source_bytes_read\":\"0\""));
    }
}

#[test]
fn lost_transfer_reply_is_reconciled_without_duplicating_the_accepted_note() {
    let (desks, desk, readers, reader) = populated();
    let lost = desks.with_session(desk, || false, |session, desk_stop| {
        readers.with_retained(reader, |source, source_stop| {
            session.import_observation(0, 1, source, 1, range(0, 5)?, &mut *source_stop)?;
            readers.cancel(reader)?;
            Ok(session.state(|| false)?)
        }, &mut *desk_stop)
    });
    assert!(lost.is_err_and(AccessError::canceled));
    let accepted = desks.execute(desk, Command::State, || false).unwrap();
    assert_eq!(field(accepted.as_str(), "model_revision"), 1);
    assert_eq!(field(accepted.as_str(), "last_attempt"), 1);
    assert_eq!(accepted.as_str().matches("\"passage\":").count(), 1);
    assert!(desks.import_observation(desk, &readers, reader, 1, 1, 1, 0, 5, || false).is_err());
    assert!(desks.import_observation(desk, &readers, desk, 1, 2, 1, 0, 5, || false).is_err());
    assert_eq!(desks.execute(desk, Command::State, || false).unwrap().as_str(), accepted.as_str());
}

#[test]
fn observed_copy_discovery_preserves_note_and_capture_identity_across_cancellation() {
    let (desks, desk, readers, reader) = populated();
    let imported = desks.import_observation(desk, &readers, reader, 0, 1, 1, 0, 5, || false).unwrap();
    let passage = field(imported.as_str(), "passage");
    readers.close(reader).unwrap();
    let target_path = std::env::temp_dir().join(format!("fcb-desk-observed-copies-{}-{desk}", std::process::id()));
    fs::write(&target_path, b"moved exact evidence exact").unwrap();
    let opened = desks.execute(desk, Command::Open { expected: 1, attempt: 2, path: &target_path }, || false).unwrap();
    let pane = field(opened.as_str(), "pane");
    fs::write(&target_path, b"different live file").unwrap();
    let copies = |expected, sequence, max_work| Command::ObservedPassageCopies {
        expected, passage, sequence, pane, start: 0, max_work,
    };
    assert!(desks.execute(desk, copies(2, 1, 1024), || true).is_err_and(AccessError::canceled));
    assert!(desks.execute(desk, copies(1, 1, 1024), || false).is_err());
    assert!(desks.execute(desk, copies(2, 2, 1024), || false).is_err());
    let limited = desks.execute(desk, copies(2, 1, 0), || false).unwrap();
    assert!(limited.as_str().contains("\"work_limited\":true"));
    assert!(limited.as_str().contains("\"next_start_byte\":\"0\""));
    assert!(limited.as_str().contains("\"copies\":[]"));
    let reviewed = desks.execute(desk, copies(2, 1, 1024), || false).unwrap();
    assert!(reviewed.as_str().contains("\"range\":{\"start\":\"6\",\"end\":\"11\"}"));
    assert!(reviewed.as_str().contains("\"range\":{\"start\":\"21\",\"end\":\"26\"}"));
    assert_eq!(reviewed.as_str().matches("\"selection_compatible\":true").count(), 2);
    assert!(reviewed.as_str().contains("\"source_reopened\":false"));
    assert_eq!(desks.execute(desk, Command::State, || false).unwrap().as_str(), opened.as_str());
    let read = desks.execute(desk, Command::ObservedPassage { expected: 2, passage }, || false).unwrap();
    assert!(read.as_str().contains("\"text\":\"exact\""));
    assert!(read.as_str().contains("\"selection\":{\"start\":\"0\",\"end\":\"5\"}"));
    assert!(read.as_str().contains("\"update_sequence\":\"1\""));
}

#[test]
fn byte_passage_transfer_covers_both_cancel_epochs_and_keeps_accepted_kind_after_close() {
    for cancel_reader in [true, false] {
        let (desks, desk, readers, reader) = populated();
        let mut polls = 0;
        let rejected = desks.import_observation_bytes(desk, &readers, reader, 0, 1, 1, 0, 5, || {
            polls += 1;
            if polls == 2 {
                if cancel_reader { readers.cancel(reader).unwrap(); } else { desks.cancel(desk).unwrap(); }
            }
            false
        });
        assert!(rejected.is_err_and(AccessError::canceled));
        let unchanged = desks.execute(desk, Command::State, || false).unwrap();
        assert_eq!(field(unchanged.as_str(), "model_revision"), 0);
        assert!(unchanged.as_str().contains("\"observed_passages\":[]"));
        let accepted = desks.import_observation_bytes(desk, &readers, reader, 0, 2, 1, 0, 5, || false).unwrap();
        assert!(accepted.as_str().contains("\"passage_kind\":\"original-bytes\""));
        let passage = field(accepted.as_str(), "passage");
        readers.close(reader).unwrap();
        let read = desks.execute(desk, Command::ObservedPassage { expected: 2, passage }, || false).unwrap();
        assert!(read.as_str().contains("\"original_hex\":\"6578616374\""));
        assert!(read.as_str().contains("\"text\":null"));
        assert!(read.as_str().contains("\"contains_replacements\":null"));
        assert!(read.as_str().contains("\"text_unavailable_reason\":\"original-bytes\""));
        assert!(read.as_str().contains("\"additional_source_bytes_read\":\"0\""));
    }
}

#[test]
fn observed_reattachment_reconciles_lost_reply_once_and_keeps_shared_old_evidence() {
    let (desks, desk, readers, reader) = populated();
    let first = desks.import_observation(desk, &readers, reader, 0, 1, 1, 0, 5, || false).unwrap();
    let passage = field(first.as_str(), "passage");
    desks.import_observation(desk, &readers, reader, 1, 2, 1, 0, 5, || false).unwrap();
    let sibling = desks.with_session(desk, || false, |session, _| {
        Ok(session.model().observed_passages().iter().find(|p| p.id() != passage).unwrap().id())
    }).unwrap();
    desks.execute(desk, Command::EditObservedPassage { expected: 2, attempt: 3,
        passage, sequence: 1, label: "Reason", body: "Keep\0this evidence" }, || false).unwrap();
    readers.close(reader).unwrap();
    let path = std::env::temp_dir().join(format!("fcb-desk-observed-confirm-{}-{desk}", std::process::id()));
    fs::write(&path, b"moved exact evidence exact").unwrap();
    let opened = desks.execute(desk, Command::Open { expected: 3, attempt: 4, path: &path }, || false).unwrap();
    let pane = field(opened.as_str(), "pane");
    let file = field(opened.as_str(), "file_id");
    let revision = field(opened.as_str(), "source_revision");
    let old_read = desks.execute(desk, Command::ObservedPassage { expected: 4, passage }, || false).unwrap();
    let old_observation = field(old_read.as_str(), "observation");
    fs::write(&path, b"unrelated live replacement").unwrap();
    let confirm = |expected, attempt, sequence, file, revision, start, end| Command::ReattachObservedPassageRange {
        expected, attempt, passage, sequence, pane, file, revision, start, end,
    };
    assert!(desks.execute(desk, confirm(4, 5, 1, file, revision, 6, 11), || false).is_err());
    assert!(desks.execute(desk, confirm(3, 6, 2, file, revision, 6, 11), || false).is_err());
    assert!(desks.execute(desk, confirm(4, 7, 2, file + 1, revision, 6, 11), || false).is_err());
    assert!(desks.execute(desk, confirm(4, 8, 2, file, revision + 1, 6, 11), || false).is_err());
    assert!(desks.execute(desk, confirm(4, 9, 2, file, revision, 7, 12), || false).is_err());
    assert!(desks.execute(desk, confirm(4, 10, 2, file, revision, 6, 11), || true).is_err_and(AccessError::canceled));
    let unchanged = desks.execute(desk, Command::ObservedPassage { expected: 4, passage }, || false).unwrap();
    assert!(unchanged.as_str().contains("\"selection\":{\"start\":\"0\",\"end\":\"5\"}"));
    assert!(unchanged.as_str().contains("\"update_sequence\":\"2\""));
    assert!(unchanged.as_str().contains("Keep\\u0000this evidence"));

    // Simulate delivery cancellation AFTER the actual core transaction commits.
    let lost = desks.with_session(desk, || false, |session, stop| {
        let owner = session.model().owner();
        let target = session.model().pane_id(pane).map_err(DeskSessionError::from)?;
        session.reattach_observed_passage_range(4, 20, passage, 2, target,
            FileId::new(owner, file).unwrap(), SourceRevision::new(owner, revision).unwrap(),
            range(6, 11)?, &mut *stop)?;
        desks.cancel(desk)?;
        Ok(session.state(|| false)?)
    });
    assert!(lost.is_err_and(AccessError::canceled));
    let accepted = desks.execute(desk, Command::State, || false).unwrap();
    assert_eq!(field(accepted.as_str(), "model_revision"), 20);
    assert_eq!(field(accepted.as_str(), "last_attempt"), 20);
    assert_eq!(accepted.as_str().matches("\"passage\":").count(), 2);
    let moved = desks.execute(desk, Command::ObservedPassage { expected: 20, passage }, || false).unwrap();
    assert_ne!(field(moved.as_str(), "observation"), old_observation);
    assert!(moved.as_str().contains("\"selection\":{\"start\":\"6\",\"end\":\"11\"}"));
    assert!(moved.as_str().contains("\"update_sequence\":\"3\""));
    assert!(moved.as_str().contains("\"text\":\"exact\""));
    assert!(moved.as_str().contains("Keep\\u0000this evidence"));
    assert!(moved.as_str().contains("\"source_reopened\":false"));
    let old = desks.execute(desk, Command::ObservedPassage { expected: 20, passage: sibling }, || false).unwrap();
    assert_eq!(field(old.as_str(), "observation"), old_observation);
    assert!(old.as_str().contains("\"selection\":{\"start\":\"0\",\"end\":\"5\"}"));
    assert!(old.as_str().contains("\"update_sequence\":\"1\""));
    // Replaying the accepted operation, or using the old note version, cannot
    // create a second accepted move even when the exact bytes are still there.
    assert!(desks.execute(desk, confirm(20, 20, 2, file, revision, 6, 11), || false).is_err());
    assert!(desks.execute(desk, confirm(20, 21, 2, file, revision, 6, 11), || false).is_err());
    let final_read = desks.execute(desk, Command::ObservedPassage { expected: 20, passage }, || false).unwrap();
    assert!(final_read.as_str().contains("\"update_sequence\":\"3\""));
    assert_eq!(field(final_read.as_str(), "observation"), field(moved.as_str(), "observation"));
}

#[test]
fn lost_byte_passage_reply_reconciles_once_without_downgrading_to_text() {
    let (desks, desk, readers, reader) = populated();
    let lost = desks.with_session(desk, || false, |session, desk_stop| {
        readers.with_retained(reader, |source, source_stop| {
            session.import_observation_bytes(0, 1, source, 1, range(0, 5)?, &mut *source_stop)?;
            readers.cancel(reader)?;
            Ok(session.state(|| false)?)
        }, &mut *desk_stop)
    });
    assert!(lost.is_err_and(AccessError::canceled));
    let accepted = desks.execute(desk, Command::State, || false).unwrap();
    assert_eq!(field(accepted.as_str(), "model_revision"), 1);
    assert_eq!(accepted.as_str().matches("\"passage\":").count(), 1);
    assert!(accepted.as_str().contains("\"passage_kind\":\"original-bytes\""));
    assert!(desks.import_observation_bytes(desk, &readers, reader, 1, 1, 1, 0, 5, || false).is_err());
    assert!(desks.import_observation_bytes(desk, &readers, desk, 1, 2, 1, 0, 5, || false).is_err());
    assert_eq!(desks.execute(desk, Command::State, || false).unwrap().as_str(), accepted.as_str());
}


fn populated_stream() -> (DeskSessions, u64, catalog_stream_sessions::CatalogStreamSessions, u64, u64, std::path::PathBuf) {
    populated_stream_kind(false)
}
fn populated_stream_kind(raw: bool) -> (DeskSessions, u64, catalog_stream_sessions::CatalogStreamSessions, u64, u64, std::path::PathBuf) {
    let desks = DeskSessions::new(); let desk = desks.create().unwrap();
    desks.start(desk, || false).unwrap();
    let streams = catalog_stream_sessions::CatalogStreamSessions::new();
    let stream = streams.create().unwrap();
    let root = std::env::temp_dir().join(format!("fcb-desk-stream-registry-{}-{stream}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let path = root.join("source.rs");
    fs::write(&path, if raw { b"before \xff\0\x80 after".as_slice() } else { b"before needle after".as_slice() }).unwrap();
    let options = fcb_app::host::catalog_session::CatalogContentSearchOptions { count_all_matches: true, ..Default::default() };
    let mut report = if raw {
        streams.open_raw_with_policy(stream, &root, 7, b"\xff\0\x80", options,
            fcb_app::host::catalog_session::CatalogDiscoveryPolicy::RepositoryRules, || false)
    } else { streams.open(stream, &root, 7, "needle", options, || false) }.unwrap();
    for _ in 0..1000 {
        if report.as_str().contains("\"more\":false") {
            return (desks, desk, streams, stream, field(report.as_str(), "revision"), path);
        }
        report = streams.execute(stream, catalog_stream_sessions::Command::Advance {
            generation: 7, after_revision: field(report.as_str(), "revision"), max_steps: 256,
        }, || false).unwrap();
    }
    panic!("bounded stream fixture did not finish");
}

#[test]
fn raw_stream_import_preserves_cancel_epochs_and_reconciles_committed_lost_delivery() {
    for cancel_source in [true, false] {
        let (desks, desk, streams, stream, revision, _) = populated_stream_kind(true);
        let mut polls = 0;
        let rejected = desks.import_catalog_stream_byte_excerpt(desk, &streams, stream, 0, 1, 7, revision, 0, || {
            polls += 1;
            if polls == 2 {
                if cancel_source { streams.cancel(stream).unwrap(); } else { desks.cancel(desk).unwrap(); }
            }
            false
        });
        assert!(rejected.is_err_and(AccessError::canceled));
        assert_eq!(field(desks.execute(desk, Command::State, || false).unwrap().as_str(), "model_revision"), 0);
        let lost = desks.with_session(desk, || false, |session, desk_stop| {
            streams.with_retained(stream, |source, source_stop| {
                let excerpt = source.retained_byte_excerpt(7, revision, 0, &mut *source_stop)
                    .map_err(catalog_stream_sessions::AccessError::from)?;
                session.import_search_byte_excerpt(0, 2, &excerpt, &mut *source_stop)?;
                drop(excerpt);
                streams.cancel(stream)?;
                Ok(session.state(|| false)?)
            }, &mut *desk_stop)
        });
        assert!(lost.is_err_and(AccessError::canceled));
        let accepted = desks.execute(desk, Command::State, || false).unwrap();
        assert_eq!(field(accepted.as_str(), "model_revision"), 2);
        assert_eq!(accepted.as_str().matches("\"passage\":").count(), 1);
        assert!(accepted.as_str().contains("\"encoding\":\"unselected\""));
        assert!(desks.import_catalog_stream_byte_excerpt(desk, &streams, stream, 2, 2, 7, revision, 0, || false).is_err());
        streams.close(stream).unwrap();
        let read = desks.execute(desk, Command::ObservedPassage { expected: 2, passage: field(accepted.as_str(), "passage") }, || false).unwrap();
        assert!(read.as_str().contains("\"text\":null"));
        assert!(read.as_str().contains("\"original_hex\":\"6265666f726520ff0080206166746572\""));
    }
}

#[test]
fn stream_excerpt_transfer_rejects_stale_rows_and_cancel_from_either_registry() {
    for cancel_source in [true, false] {
        let (desks, desk, streams, stream, revision, path) = populated_stream();
        assert!(desks.import_catalog_stream_excerpt(desk, &streams, stream, 0, 1, 8, revision, 0, || false).is_err());
        assert!(desks.import_catalog_stream_excerpt(desk, &streams, stream, 0, 1, 7, revision - 1, 0, || false).is_err());
        assert!(desks.import_catalog_stream_excerpt(desk, &streams, desk, 0, 1, 7, revision, 0, || false).is_err());
        let mut polls = 0;
        let canceled = desks.import_catalog_stream_excerpt(desk, &streams, stream, 0, 1, 7, revision, 0, || {
            polls += 1;
            if polls == 2 {
                if cancel_source { streams.cancel(stream).unwrap(); } else { desks.cancel(desk).unwrap(); }
            }
            false
        });
        assert!(canceled.is_err_and(AccessError::canceled));
        let unchanged = desks.execute(desk, Command::State, || false).unwrap();
        assert_eq!(field(unchanged.as_str(), "model_revision"), 0);
        assert!(unchanged.as_str().contains("\"observed_passages\":[]"));
        fs::write(path, b"unrelated replacement").unwrap();
        let accepted = desks.import_catalog_stream_excerpt(desk, &streams, stream, 0, 2, 7, revision, 0, || false).unwrap();
        let passage = field(accepted.as_str(), "passage");
        streams.close(stream).unwrap();
        let read = desks.execute(desk, Command::ObservedPassage { expected: 2, passage }, || false).unwrap();
        assert!(read.as_str().contains("\"text\":\"before needle after\""));
        assert!(read.as_str().contains("\"additional_source_bytes_read\":\"0\""));
        assert!(read.as_str().contains("\"whole_file_immutable\":false"));
    }
}

#[test]
fn committed_stream_excerpt_with_lost_reply_reconciles_once_and_never_replays_the_note() {
    let (desks, desk, streams, stream, revision, _) = populated_stream();
    let lost = desks.with_session(desk, || false, |session, desk_stop| {
        streams.with_retained(stream, |source, source_stop| {
            let excerpt = source.retained_excerpt(7, revision, 0, &mut *source_stop)
                .map_err(catalog_stream_sessions::AccessError::from)?;
            session.import_search_excerpt(0, 1, &excerpt, &mut *source_stop)?;
            streams.cancel(stream)?;
            Ok(session.state(|| false)?)
        }, &mut *desk_stop)
    });
    assert!(lost.is_err_and(AccessError::canceled));
    let accepted = desks.execute(desk, Command::State, || false).unwrap();
    assert_eq!(field(accepted.as_str(), "model_revision"), 1);
    assert_eq!(field(accepted.as_str(), "last_attempt"), 1);
    assert_eq!(accepted.as_str().matches("\"passage\":").count(), 1);
    assert!(desks.import_catalog_stream_excerpt(desk, &streams, stream, 1, 1, 7, revision, 0, || false).is_err());
    assert_eq!(desks.execute(desk, Command::State, || false).unwrap().as_str(), accepted.as_str());
}

fn populated_retained() -> (DeskSessions, u64, ReaderSessions, u64) {
    let desks = DeskSessions::new(); let desk = desks.create().unwrap();
    desks.start(desk, || false).unwrap();
    let readers = ReaderSessions::new(); let reader = readers.create().unwrap();
    readers.initialize_prepared(reader, |owner, stop| {
        let mut source = fcb_app::host::reader::ReaderSession::from_bytes(owner,
            std::path::Path::new("unopened-retained-source"), b"exact retained evidence", &mut *stop)?;
        let reply = source.info(&mut *stop)?;
        Ok::<_, reader_sessions::AccessError>((source, reply))
    }, || false).unwrap();
    (desks, desk, readers, reader)
}

#[test]
fn retained_passage_transfer_observes_both_cancel_epochs_without_mutating_the_desk() {
    for cancel_reader in [true, false] {
        let (desks, desk, readers, reader) = populated_retained();
        let mut polls = 0;
        let rejected = desks.import_reader_passage(desk, &readers, reader, 0, 1, 0, 5, || {
            polls += 1;
            if polls == 2 {
                if cancel_reader { readers.cancel(reader).unwrap(); } else { desks.cancel(desk).unwrap(); }
            }
            false
        });
        assert!(rejected.is_err_and(AccessError::canceled));
        let unchanged = desks.execute(desk, Command::State, || false).unwrap();
        assert_eq!(field(unchanged.as_str(), "model_revision"), 0);
        assert!(unchanged.as_str().contains("\"observed_passages\":[]"));
        let accepted = desks.import_reader_passage(desk, &readers, reader, 0, 2, 0, 5, || false).unwrap();
        assert!(accepted.as_str().contains("\"consistency\":\"host-supplied-sequence\""));
        let passage = field(accepted.as_str(), "passage"); readers.close(reader).unwrap();
        let read = desks.execute(desk, Command::ObservedPassage { expected: 2, passage }, || false).unwrap();
        assert!(read.as_str().contains("\"text\":\"exact\""));
        assert!(read.as_str().contains("\"additional_source_bytes_read\":\"0\""));
    }
}

#[test]
fn retained_passage_commit_survives_lost_delivery_and_is_reconciled_without_replay() {
    let (desks, desk, readers, reader) = populated_retained();
    let lost = desks.with_session(desk, || false, |session, desk_stop| {
        readers.with_retained_mut(reader, |source, source_stop| {
            let excerpt = source.retained_passage(range(0, 5)?, &mut *source_stop)
                .map_err(reader_sessions::AccessError::from)?;
            session.import_reader_passage(0, 1, &excerpt, &mut *source_stop)?;
            readers.cancel(reader)?;
            Ok(session.state(|| false)?)
        }, &mut *desk_stop)
    });
    assert!(lost.is_err_and(AccessError::canceled));
    let accepted = desks.execute(desk, Command::State, || false).unwrap();
    assert_eq!(field(accepted.as_str(), "model_revision"), 1);
    assert_eq!(field(accepted.as_str(), "last_attempt"), 1);
    assert_eq!(accepted.as_str().matches("\"passage\":").count(), 1);
    assert!(desks.import_reader_passage(desk, &readers, reader, 1, 1, 0, 5, || false).is_err());
    assert!(desks.import_reader_passage(desk, &readers, desk, 1, 2, 0, 5, || false).is_err());
    assert_eq!(desks.execute(desk, Command::State, || false).unwrap().as_str(), accepted.as_str());
}

#[test]
fn retained_byte_passage_transfer_covers_both_cancel_epochs_and_preserves_kind() {
    for cancel_reader in [true, false] {
        let (desks, desk, readers, reader) = populated_retained();
        let mut polls = 0;
        let rejected = desks.import_reader_byte_passage(desk, &readers, reader, 0, 1, 0, 5, || {
            polls += 1;
            if polls == 2 {
                if cancel_reader { readers.cancel(reader).unwrap(); } else { desks.cancel(desk).unwrap(); }
            }
            false
        });
        assert!(rejected.is_err_and(AccessError::canceled));
        let unchanged = desks.execute(desk, Command::State, || false).unwrap();
        assert_eq!(field(unchanged.as_str(), "model_revision"), 0);
        assert!(unchanged.as_str().contains("\"observed_passages\":[]"));
        let accepted = desks.import_reader_byte_passage(desk, &readers, reader, 0, 2, 0, 5, || false).unwrap();
        assert!(accepted.as_str().contains("\"passage_kind\":\"original-bytes\""));
        assert!(accepted.as_str().contains("\"consistency\":\"host-supplied-sequence\""));
        let passage = field(accepted.as_str(), "passage");
        readers.close(reader).unwrap();
        let read = desks.execute(desk, Command::ObservedPassage { expected: 2, passage }, || false).unwrap();
        assert!(read.as_str().contains("\"original_hex\":\"6578616374\""));
        assert!(read.as_str().contains("\"text\":null"));
        assert!(read.as_str().contains("\"contains_replacements\":null"));
        assert!(read.as_str().contains("\"text_unavailable_reason\":\"original-bytes\""));
        assert!(read.as_str().contains("\"additional_source_bytes_read\":\"0\""));
    }
}

#[test]
fn retained_byte_passage_lost_reply_preserves_one_note_and_rejects_attempt_replay() {
    let (desks, desk, readers, reader) = populated_retained();
    let lost = desks.with_session(desk, || false, |session, desk_stop| {
        readers.with_retained_mut(reader, |source, source_stop| {
            let passage = source.retained_passage(range(0, 5)?, &mut *source_stop)
                .map_err(reader_sessions::AccessError::from)?;
            session.import_reader_byte_passage(0, 1, &passage, &mut *source_stop)?;
            readers.cancel(reader)?;
            Ok(session.state(|| false)?)
        }, &mut *desk_stop)
    });
    assert!(lost.is_err_and(AccessError::canceled));
    let accepted = desks.execute(desk, Command::State, || false).unwrap();
    assert_eq!(field(accepted.as_str(), "model_revision"), 1);
    assert_eq!(field(accepted.as_str(), "last_attempt"), 1);
    assert_eq!(accepted.as_str().matches("\"passage\":").count(), 1);
    assert!(accepted.as_str().contains("\"passage_kind\":\"original-bytes\""));
    assert!(desks.import_reader_byte_passage(desk, &readers, reader, 1, 1, 0, 5, || false).is_err());
    assert!(desks.import_reader_byte_passage(desk, &readers, desk, 1, 2, 0, 5, || false).is_err());
    assert_eq!(desks.execute(desk, Command::State, || false).unwrap().as_str(), accepted.as_str());
}
