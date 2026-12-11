#![forbid(unsafe_code)]
#![cfg(unix)]

//! Saved observed evidence can locate exact copies in a retained complete pane
//! without live-file access or personal-state mutation. Execution belongs to
//! the independent strict-RCH batch verification lane.
mod support;

use std::{fs::{self, OpenOptions}, os::unix::fs::FileExt, path::PathBuf,
    sync::atomic::{AtomicU64, Ordering}};
use fcb::{ArenaOwnerId, ByteOffset, ByteRange, FileId, SourceCapture, SourceRevision};
use fcb_app::{EXIT_OK, EXIT_PARTIAL};
use fcb_app::host::{HostResponse,
    desk::{DeskCommand, DeskError, DeskLimits, DeskPaneId, DeskSession, DeskSessionError,
        comparison::DeskComparisonError},
    observed_reader::{ObservedReaderEncoding, ObservedReaderSession}};
use support::{Json, parse};

fn owner() -> ArenaOwnerId {
    static NEXT: AtomicU64 = AtomicU64::new(97100);
    ArenaOwnerId::new(NEXT.fetch_add(1, Ordering::Relaxed)).unwrap()
}
fn fixture() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let path = std::env::temp_dir().join(format!("fcb-desk-observed-recovery-{}-{}",
        std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&path).unwrap(); path
}
fn range(start: u64, end: u64) -> ByteRange {
    ByteRange::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap()
}
fn json(response: &HostResponse) -> Json { parse(response.as_str().as_bytes()).unwrap() }
fn state(desk: &mut DeskSession) -> Json { json(&desk.state(|| false).unwrap()) }
fn adopt(desk: &mut DeskSession, bytes: &[u8]) -> DeskPaneId {
    let owner = desk.model().owner(); let id = desk.model().next_source_identity().unwrap();
    let source = SourceCapture::from_bytes(owner, FileId::new(owner, id).unwrap(),
        SourceRevision::new(owner, id).unwrap(), "retained-target", bytes.to_vec()).unwrap();
    desk.adopt(desk.model().revision(), desk.model().last_attempt() + 1,
        source, 0, None, || false).unwrap().active.unwrap()
}
fn setup(original: &[u8], selected: ByteRange, target: &[u8],
    encoding: ObservedReaderEncoding, raw: bool) -> (DeskSession, DeskPaneId, u64) {
    let root = fixture(); let path = root.join("original"); fs::write(&path, original).unwrap();
    let mut source = ObservedReaderSession::open_file(owner(), &path, || false).unwrap();
    let window = json(&source.read_window(0, original.len().max(4), encoding, || false).unwrap());
    let mut desk = DeskSession::new(owner(), DeskLimits::default()).unwrap();
    let observation = window.get("observation").number();
    let saved = if raw {
        desk.import_observation_bytes(0, 1, &mut source, observation, selected, || false).unwrap()
    } else {
        desk.import_observation(0, 1, &mut source, observation, selected, || false).unwrap()
    };
    drop(source);
    fs::rename(&path, root.join("moved-original")).unwrap();
    fs::create_dir(&path).unwrap(); // A path-based fallback would now fail.
    let pane = adopt(&mut desk, target);
    (desk, pane, saved.passage)
}
fn copies(desk: &mut DeskSession, pane: DeskPaneId, passage: u64, sequence: u64,
    start: u64, work: u64) -> HostResponse {
    desk.observed_passage_copies(desk.model().revision(), passage, sequence, pane, start, work, || false).unwrap()
}
fn assert_null_text(preview: &Json) {
    for key in ["text", "text_original_range", "selection_window_utf8_range", "contains_replacements"] {
        assert_eq!(preview.get(key), &Json::Null, "{key}");
    }
}

#[test]
fn confirmed_recovery_preserves_shared_old_notes_and_survives_offline_checkpoint_and_export() {
    let root = fixture(); let path = root.join("old");
    fs::write(&path, b"old needle tail").unwrap();
    let mut source = ObservedReaderSession::open_file(owner(), &path, || false).unwrap();
    let window = json(&source.read_window(0, 64, ObservedReaderEncoding::Utf8, || false).unwrap());
    let mut desk = DeskSession::new(owner(), DeskLimits::default()).unwrap();
    let first = desk.import_observation(0, 1, &mut source, window.get("observation").number(),
        range(4, 10), || false).unwrap();
    let second = desk.import_observation(1, 2, &mut source, window.get("observation").number(),
        range(4, 7), || false).unwrap();
    assert_eq!(first.observation, second.observation);
    desk.edit_observed_passage(2, 3, first.passage, 1, "Moved note", "Personal\nreason\0", || false).unwrap();
    let target_path = root.join("target");
    fs::write(&target_path, b"new needle again needle end").unwrap();
    let pane = desk.open_file(3, 4, &target_path, || false).unwrap().active.unwrap();
    desk.apply(4, 5, DeskCommand::Navigate { pane, offset: 0, selection: Some(range(0, 3)) }, || false).unwrap();
    desk.apply(5, 6, DeskCommand::Annotate { pane, label: "Other note".into(), body: "Unchanged".into() }, || false).unwrap();
    desk.search(6, pane, 1, "needle", 10, 1024, || false).unwrap();
    drop(source);
    fs::rename(&path, root.join("moved-old")).unwrap(); fs::create_dir(&path).unwrap();
    fs::write(&target_path, b"unrelated live bytes").unwrap();

    let before = state(&mut desk);
    let found = json(&copies(&mut desk, pane, first.passage, 2, 0, 1024));
    assert_eq!(found.get("copies").array().len(), 2);
    let row = &found.get("copies").array()[1]; // Deliberately select the second duplicate.
    assert_eq!(row.get("range").get("start").number(), 17);
    let at = desk.model().location(pane, 6).unwrap();
    let changed = desk.reattach_observed_passage_range(6, 7, first.passage, 2, pane,
        at.file, at.revision, range(17, 23), || false).unwrap();
    assert_eq!(changed.passage, first.passage); assert_ne!(changed.observation, first.observation);
    let after = state(&mut desk);
    for key in ["panes", "bookmarks", "history", "history_cursor", "active_pane", "can_go_back", "can_go_forward",
        "initial_source_bytes_read", "query_retains_source", "accepted_query_generation", "last_query_attempt"] {
        assert_eq!(after.get(key), before.get(key), "{key}");
    }
    assert_eq!(after.get("model_revision").number(), 7); assert_eq!(after.get("last_attempt").number(), 7);
    assert_eq!(after.get("observed_passages").array()[1], before.get("observed_passages").array()[1]);
    assert_eq!(after.get("observations").array()[0], before.get("observations").array()[0]);
    let moved = &after.get("observed_passages").array()[0];
    assert_eq!(moved.get("passage").number(), first.passage);
    assert_eq!(moved.get("label").text(), "Moved note"); assert_eq!(moved.get("body").text(), "Personal\nreason\0");
    assert_eq!(moved.get("passage_kind").text(), "decoded-text"); assert_eq!(moved.get("update_sequence").number(), 3);
    assert_eq!(moved.get("selection").get("start").number(), 17);
    assert_eq!(moved.get("selection").get("end").number(), 23);
    let observation = &after.get("observations").array()[1];
    assert_eq!(observation.get("observation").number(), changed.observation);
    assert_eq!(observation.get("consistency").text(), "host-supplied-sequence");
    assert_eq!(observation.get("origin_owner").number(), desk.model().owner().get());
    assert_eq!(observation.get("origin_file").number(), at.file.get());
    assert_eq!(observation.get("origin_observation").number(), at.revision.get());
    assert_eq!(observation.get("captured_range").get("start").number(), 9);
    assert_eq!(observation.get("captured_range").get("end").number(), 27);
    assert_eq!(observation.get("observed_length").number(), 27);
    assert!(!observation.get("whole_file_immutable").flag()); assert!(!observation.get("source_reopened").flag());
    assert_eq!(after.get("retained_sources").number(), 3); assert_eq!(after.get("retained_source_bytes").number(), 60);
    assert_eq!(desk.accepted_query(), Some(1));

    let checkpoint = root.join("confirmed.fcbk");
    assert_eq!(desk.save_checkpoint(7, &checkpoint, 1024, || false).error(), None);
    drop(desk);
    let mut restored = DeskSession::new(owner(), DeskLimits::default()).unwrap();
    restored.restore_checkpoint_file(0, 1, &checkpoint, || false).unwrap();
    // Restore assigns fresh local personal IDs, with ordinary bookmarks before
    // observed passages. Resolve the accepted notes by their saved content.
    let restored_state = state(&mut restored);
    let restored_passages = restored_state.get("observed_passages").array();
    let moved_id = restored_passages.iter().find(|passage| passage.get("label").text() == "Moved note"
        && passage.get("selection").get("start").number() == 17).unwrap().get("passage").number();
    let unchanged_id = restored_passages.iter().find(|passage| passage.get("label").text() == "Retained passage"
        && passage.get("selection").get("start").number() == 4
        && passage.get("selection").get("end").number() == 7).unwrap().get("passage").number();
    let moved = json(&restored.observed_passage(1, moved_id, || false).unwrap());
    assert_eq!(moved.get("text").text(), "needle"); assert_eq!(moved.get("original_hex").text(), "6e6565646c65");
    assert_eq!(moved.get("passage").get("update_sequence").number(), 3);
    assert_eq!(moved.get("passage").get("body").text(), "Personal\nreason\0");
    assert_eq!(moved.get("observation").get("consistency").text(), "host-supplied-sequence");
    let unchanged = json(&restored.observed_passage(1, unchanged_id, || false).unwrap());
    assert_eq!(unchanged.get("text").text(), "nee");
    for key in ["origin_owner", "origin_file", "origin_observation", "captured_range", "path_hex", "extent_sha256"] {
        assert_eq!(unchanged.get("observation").get(key), before.get("observations").array()[0].get(key), "{key}");
    }
    let destination = root.join("confirmed-pack.json");
    let exported = restored.export_source_pack(1, &destination,
        fcb_app::host::desk::export::DeskSourcePackLimits::default(), || false);
    assert_eq!(exported.error(), None);
    let pack = parse(&fs::read(&destination).unwrap()).unwrap();
    let entries = pack.get("entries").array();
    assert_eq!(entries.len(), 3);
    let entry = entries.iter().filter(|entry| entry.get("capture_kind").text() == "observed-extent")
        .find(|entry| entry.get("passage_id").number() == moved_id).unwrap();
    assert_eq!(entry.get("selected_original_hex").text(), "6e6565646c65");
    assert_eq!(entry.get("selected_text").text(), "needle");
    assert_eq!(entry.get("selection").get("start").number(), 17);
    assert_eq!(entry.get("body").text(), "Personal\nreason\0");
    assert_eq!(entry.get("observation").get("consistency").text(), "host-supplied-sequence");
    assert_eq!(entry.get("observation").get("origin_file").number(), at.file.get());
}

#[test]
fn raw_confirmation_preserves_split_utf16_bytes_and_kind_across_recovery() {
    let (mut desk, pane, passage) = setup(b"\xff\xfeA\0", range(2, 4),
        b"\xff\xfe\0A\0\0", ObservedReaderEncoding::Utf16Le, true);
    let before = state(&mut desk); let at = desk.model().location(pane, 2).unwrap();
    let changed = desk.reattach_observed_passage_range(2, 3, passage, 1, pane, at.file, at.revision,
        range(3, 5), || false).unwrap();
    let saved = json(&desk.observed_passage(3, passage, || false).unwrap());
    assert_eq!(saved.get("passage_kind").text(), "original-bytes");
    assert_eq!(saved.get("original_hex").text(), "4100"); assert_eq!(saved.get("text"), &Json::Null);
    assert_eq!(saved.get("passage").get("selection").get("start").number(), 3);
    assert_eq!(saved.get("passage").get("update_sequence").number(), 2);
    assert_eq!(saved.get("passage").get("observation").number(), changed.observation);
    let after = state(&mut desk);
    assert_eq!(after.get("observations").array().len(), 1);
    assert_eq!(after.get("panes"), before.get("panes")); assert_eq!(after.get("history"), before.get("history"));
    let checkpoint = fixture().join("raw-confirmed.fcbk");
    assert_eq!(desk.save_checkpoint(3, &checkpoint, 64, || false).error(), None);
    drop(desk);
    let mut restored = DeskSession::new(owner(), DeskLimits::default()).unwrap();
    restored.restore_checkpoint_file(0, 1, &checkpoint, || false).unwrap();
    let saved = json(&restored.observed_passage(1, passage, || false).unwrap());
    assert_eq!(saved.get("passage_kind").text(), "original-bytes");
    assert_eq!(saved.get("original_hex").text(), "4100"); assert_eq!(saved.get("text"), &Json::Null);
    assert_eq!(saved.get("passage").get("selection").get("start").number(), 3);
}

#[test]
fn direct_confirmation_cannot_bypass_text_boundary_validation_or_repeat_an_accepted_attempt() {
    let (mut desk, pane, passage) = setup(b"\n", range(0, 1), b"\r\n", ObservedReaderEncoding::Utf8, false);
    let at = desk.model().location(pane, 2).unwrap();
    assert!(matches!(desk.reattach_observed_passage_range(2, 3, passage, 1, pane,
        at.file, at.revision, range(1, 2), || false),
        Err(DeskSessionError::Desk(DeskError::SelectionMismatch | DeskError::InvalidLocation))));
    assert_eq!(desk.model().revision(), 2); assert_eq!(desk.model().last_attempt(), 3);
    assert_eq!(desk.model().observed_passage(2, passage).unwrap().selection(), range(0, 1));
    assert_eq!(desk.model().observed_passage(2, passage).unwrap().update_sequence(), 1);

    let (mut desk, pane, passage) = setup(b"needle", range(0, 6), b"new needle", ObservedReaderEncoding::Utf8, false);
    let at = desk.model().location(pane, 2).unwrap();
    desk.reattach_observed_passage_range(2, 3, passage, 1, pane, at.file, at.revision, range(4, 10), || false).unwrap();
    let accepted = state(&mut desk);
    assert!(desk.reattach_observed_passage_range(3, 3, passage, 2, pane,
        at.file, at.revision, range(4, 10), || false).is_err());
    assert_eq!(state(&mut desk), accepted);
    assert_eq!(desk.model().observed_passage(3, passage).unwrap().update_sequence(), 2);
}


#[test]
fn full_width_saved_passages_locate_copies_after_checkpoint_restore_and_both_paths_change() {
    let root = fixture(); let path = root.join("large-source");
    let file = OpenOptions::new().read(true).write(true).create_new(true).open(&path).unwrap();
    let offset = (1u64 << 32) + 71;
    file.set_len(offset + 128).unwrap(); file.write_at(b"needle", offset).unwrap();
    let mut source = ObservedReaderSession::open_file(owner(), &path, || false).unwrap();
    let window = json(&source.read_window(offset, 6, ObservedReaderEncoding::Utf8, || false).unwrap());
    let mut desk = DeskSession::new(owner(), DeskLimits::default()).unwrap();
    let saved = desk.import_observation(0, 1, &mut source, window.get("observation").number(),
        range(offset, offset + 6), || false).unwrap();
    desk.edit_observed_passage(1, 2, saved.passage, 1, "Why this?", "Personal\nnote\0", || false).unwrap();
    let target_path = root.join("target"); fs::write(&target_path, b"new needle and needle").unwrap();
    let pane = desk.open_file(2, 3, &target_path, || false).unwrap().active.unwrap();
    let checkpoint = root.join("saved.fcbk");
    assert_eq!(desk.save_checkpoint(3, &checkpoint, 128, || false).error(), None);
    drop(desk); drop(source); drop(file);
    fs::rename(&path, root.join("old-large-source")).unwrap(); fs::create_dir(&path).unwrap();
    fs::write(&target_path, b"unrelated replacement").unwrap();
    let mut desk = DeskSession::new(owner(), DeskLimits::default()).unwrap();
    desk.restore_checkpoint_file(0, 1, &checkpoint, || false).unwrap();
    let pane = desk.model().pane_id(pane.get()).unwrap();
    let before = state(&mut desk);
    let response = copies(&mut desk, pane, saved.passage, 2, 0, 1024);
    assert_eq!(response.exit_code(), EXIT_OK);
    let page = json(&response);
    assert_eq!(page.get("command").text(), "observed-passage-copies");
    assert_eq!(page.get("original_range").get("start").number(), offset);
    assert_eq!(page.get("passage").get("body").text(), "Personal\nnote\0");
    assert_eq!(page.get("passage").get("update_sequence").number(), 2);
    assert_eq!(page.get("target_encoding").text(), "utf8");
    assert_eq!(page.get("target_source").get("bytes").number(), 21);
    assert_eq!(page.get("before_preview").get("original_hex").text(), "6e6565646c65");
    assert_eq!(page.get("before_preview").get("text").text(), "needle");
    assert_eq!(page.get("before_preview").get("original_range").get("start").number(), offset);
    assert!(!page.get("observation").get("whole_file_immutable").flag());
    assert!(!page.get("source_reopened").flag());
    assert_eq!(page.get("additional_source_bytes_read").number(), 0);
    assert_eq!(page.get("match_semantics").text(), "exact-bytes-not-identity-proof");
    assert_eq!(page.get("coordinate_domain").text(), "original-bytes-may-split-text");
    let found = page.get("copies").array();
    assert_eq!(found.len(), 2);
    for (row, start) in found.iter().zip([4, 15]) {
        assert_eq!(row.get("range").get("start").number(), start);
        assert!(row.get("selection_compatible").flag());
        assert_eq!(row.get("preview").get("text").text(), "needle");
        assert_eq!(row.get("preview").get("selection_window_utf8_range").get("start").number(), 0);
        assert_eq!(row.get("preview").get("selection_window_utf8_range").get("end").number(), 6);
    }
    assert_eq!(state(&mut desk), before);
}

#[test]
fn exact_copy_pages_keep_overlaps_and_explicit_unfinished_work_without_state_changes() {
    let (mut desk, pane, passage) = setup(b"aaa", range(0, 3), b"aaaaaaaaaa", ObservedReaderEncoding::Utf8, false);
    let before = state(&mut desk);
    let mut starts = Vec::new(); let mut cursor = 0;
    loop {
        let response = copies(&mut desk, pane, passage, 1, cursor, 1024);
        let page = json(&response);
        assert_eq!(page.get("start_byte").number(), cursor);
        assert!(page.get("copies").array().len() <= 4);
        for row in page.get("copies").array() { starts.push(row.get("range").get("start").number()); }
        if page.get("next_start_byte") == &Json::Null { assert_eq!(response.exit_code(), EXIT_OK); break; }
        let next = page.get("next_start_byte").number(); assert!(next > cursor); cursor = next;
        assert_eq!(response.exit_code(), EXIT_PARTIAL);
    }
    assert_eq!(starts, (0..8).collect::<Vec<_>>());
    let zero = copies(&mut desk, pane, passage, 1, 0, 0);
    assert_eq!(zero.exit_code(), EXIT_PARTIAL); let zero = json(&zero);
    assert!(zero.get("work_limited").flag()); assert!(zero.get("copies").array().is_empty());
    assert_eq!(zero.get("next_start_byte").number(), 0); assert_eq!(zero.get("work_units").number(), 0);
    assert_eq!(state(&mut desk), before);

    let (mut desk, pane, passage) = setup(b"abc", range(0, 3), b"abcxxxxxabc", ObservedReaderEncoding::Utf8, false);
    let response = copies(&mut desk, pane, passage, 1, 0, 6); let page = json(&response);
    assert_eq!(response.exit_code(), EXIT_PARTIAL); assert_eq!(page.get("copies").array().len(), 1);
    assert!(page.get("work_limited").flag()); assert_eq!(page.get("next_start_byte").number(), 1);
    assert!(page.get("work_units").number() <= 6);
    let mut starts = vec![0]; let mut cursor = 1;
    for _ in 0..10 {
        let page = json(&copies(&mut desk, pane, passage, 1, cursor, 6));
        starts.extend(page.get("copies").array().iter().map(|row| row.get("range").get("start").number()));
        if page.get("next_start_byte") == &Json::Null { break; }
        let next = page.get("next_start_byte").number(); assert!(next > cursor); cursor = next;
    }
    assert_eq!(starts, vec![0, 8]);
}

#[test]
fn text_candidates_require_compatible_encoding_and_exact_scalar_and_crlf_boundaries() {
    for (old, selected, target, encoding, target_encoding) in [
        (b"\n".as_slice(), range(0, 1), b"\r\n".as_slice(), ObservedReaderEncoding::Utf8, "utf8"),
        (b"\r".as_slice(), range(0, 1), b"\r\n".as_slice(), ObservedReaderEncoding::Utf8, "utf8"),
        (b"\xa9".as_slice(), range(0, 1), b"\xc3\xa9".as_slice(), ObservedReaderEncoding::Utf8, "utf8"),
        (b"\xff\xfeA\0".as_slice(), range(2, 4), b"\xfe\xffA\0".as_slice(), ObservedReaderEncoding::Utf16Le, "utf16be"),
        (b"\xff\xfeA\0".as_slice(), range(2, 4), b"\xff\xfe\0A\0\0".as_slice(), ObservedReaderEncoding::Utf16Le, "utf16le"),
    ] {
        let (mut desk, pane, passage) = setup(old, selected, target, encoding, false);
        let before = state(&mut desk); let page = json(&copies(&mut desk, pane, passage, 1, 0, 1024));
        assert_eq!(page.get("target_encoding").text(), target_encoding);
        assert_eq!(page.get("copies").array().len(), 1);
        let row = &page.get("copies").array()[0];
        assert!(!row.get("selection_compatible").flag()); assert_null_text(row.get("preview"));
        assert_eq!(state(&mut desk), before);

        let (mut raw, pane, passage) = setup(old, selected, target, encoding, true);
        let page = json(&copies(&mut raw, pane, passage, 1, 0, 1024));
        assert_null_text(page.get("before_preview"));
        let row = &page.get("copies").array()[0];
        assert!(row.get("selection_compatible").flag()); assert_null_text(row.get("preview"));
    }
}

#[test]
fn compatible_utf16_and_malformed_utf8_previews_keep_exact_original_bytes_and_maps() {
    for encoding in [ObservedReaderEncoding::Utf16Le, ObservedReaderEncoding::Utf16Be] {
        let encode = |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(|unit|
            if encoding == ObservedReaderEncoding::Utf16Le { unit.to_le_bytes() } else { unit.to_be_bytes() }).collect() };
        let original = encode("\u{feff}🦀"); let target = encode("\u{feff}A🦀B");
        let (mut desk, pane, passage) = setup(&original, range(2, 6), &target, encoding, false);
        let page = json(&copies(&mut desk, pane, passage, 1, 0, 1024));
        let row = &page.get("copies").array()[0];
        assert_eq!(row.get("range").get("start").number(), 4);
        assert!(row.get("selection_compatible").flag());
        assert_eq!(row.get("preview").get("text").text(), "🦀");
        assert_eq!(row.get("preview").get("selection_window_utf8_range").get("end").number(), 4);
        assert_eq!(row.get("preview").get("original_hex"), page.get("before_preview").get("original_hex"));
        assert!(!row.get("preview").get("contains_replacements").flag());
    }
    let (mut desk, pane, passage) = setup(b"A\xffB", range(1, 2), b"new \xff here", ObservedReaderEncoding::Utf8, false);
    let page = json(&copies(&mut desk, pane, passage, 1, 0, 1024));
    let preview = page.get("copies").array()[0].get("preview");
    assert_eq!(preview.get("original_hex").text(), "ff");
    assert_eq!(preview.get("text").text(), "�"); assert!(preview.get("contains_replacements").flag());
    assert_eq!(preview.get("selection_window_utf8_range").get("end").number(), 3);
}

#[test]
fn previews_bound_original_bytes_and_do_not_round_or_highlight_a_clipped_selection() {
    let mut original = vec![b'a'; 4095]; original.extend_from_slice("😀tail".as_bytes());
    let mut target = b"xx".to_vec(); target.extend_from_slice(&original);
    let (mut desk, pane, passage) = setup(&original, range(0, original.len() as u64), &target, ObservedReaderEncoding::Utf8, false);
    let page = json(&copies(&mut desk, pane, passage, 1, 0, 1_000_000));
    let row = &page.get("copies").array()[0];
    assert_eq!(row.get("range").get("end").number(), 2 + original.len() as u64);
    for (preview, start) in [(page.get("before_preview"), 0), (row.get("preview"), 2)] {
        assert_eq!(preview.get("original_range").get("start").number(), start);
        assert_eq!(preview.get("original_range").get("end").number(), start + 4096);
        assert_eq!(preview.get("original_hex").text().len(), 8192);
        assert!(preview.get("original_hex").text().ends_with("f0"));
        assert_eq!(preview.get("text").text().len(), 4095);
        assert_eq!(preview.get("text_original_range").get("start").number(), start);
        assert_eq!(preview.get("text_original_range").get("end").number(), start + 4095);
        assert_eq!(preview.get("selection_window_utf8_range"), &Json::Null);
        assert!(!preview.get("contains_replacements").flag());
    }
}

#[test]
fn long_raw_passages_verify_beyond_the_finder_prefix_and_keep_binary_previews() {
    let mut needle = vec![b'x'; 65_536]; needle.extend_from_slice(b"\xffchosen");
    let mut target = b"other ".to_vec(); target.extend_from_slice(&needle[..65_536]);
    target.extend_from_slice(b"\xffother!"); let expected = target.len() as u64;
    target.extend_from_slice(&needle); target.push(b'!');
    let (mut desk, pane, passage) = setup(&needle, range(0, needle.len() as u64), &target, ObservedReaderEncoding::Utf8, true);
    let before = state(&mut desk); let page = json(&copies(&mut desk, pane, passage, 1, 0, 8 * 1024 * 1024));
    assert_eq!(page.get("next_start_byte"), &Json::Null);
    assert_eq!(page.get("copies").array().len(), 1);
    assert_eq!(page.get("copies").array()[0].get("range").get("start").number(), expected);
    assert_null_text(page.get("before_preview")); assert_null_text(page.get("copies").array()[0].get("preview"));
    assert_eq!(state(&mut desk), before);
}

#[test]
fn stale_invalid_and_canceled_recovery_never_replace_notes_selection_or_accepted_queries() {
    let (mut desk, pane, passage) = setup(b"needle", range(0, 6), b"new needle here", ObservedReaderEncoding::Utf8, false);
    let revision = desk.model().revision();
    desk.search(revision, pane, 1, "needle", 10, 1024, || false).unwrap();
    let before = state(&mut desk); let mut polls = 0;
    desk.observed_passage_copies(revision, passage, 1, pane, 0, 1024, || { polls += 1; false }).unwrap();
    for stop in 1..=polls {
        let mut seen = 0;
        let result = desk.observed_passage_copies(revision, passage, 1, pane, 0, 1024,
            || { seen += 1; seen == stop });
        assert!(result.is_err_and(|error| error.is_canceled()));
        assert_eq!(state(&mut desk), before); assert_eq!(desk.accepted_query(), Some(1));
    }
    assert!(matches!(desk.observed_passage_copies(revision - 1, passage, 1, pane, 0, 1024, || false),
        Err(DeskComparisonError::Desk(DeskSessionError::Desk(DeskError::StaleRevision)))));
    assert!(matches!(desk.observed_passage_copies(revision, passage, 2, pane, 0, 1024, || false),
        Err(DeskComparisonError::Desk(DeskSessionError::Desk(DeskError::StalePassage)))));
    assert!(desk.observed_passage_copies(revision, passage, 1, pane, 100, 1024, || false).is_err());
    assert!(desk.observed_passage_copies(revision, passage, 1, pane, 0, 64 * 1024 * 1024 + 1, || false).is_err());
    assert_eq!(state(&mut desk), before);
    desk.apply(revision, revision + 1, DeskCommand::Close(pane), || false).unwrap();
    assert!(desk.observed_passage_copies(revision + 1, passage, 1, pane, 0, 1024, || false).is_err());
}
