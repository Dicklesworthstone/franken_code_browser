#![forbid(unsafe_code)]
#![cfg(unix)]

//! Exact byte selections remain distinct from decoded text through durable
//! notes and recovery. Fixtures use real opened observations, never live replay.
//! Execution belongs to the independent strict-RCH verification lane.
mod support;

use std::{fs, path::PathBuf, sync::atomic::{AtomicU64, Ordering}};
use fcb::{ArenaOwnerId, ByteOffset, ByteRange};
use fcb_app::host::{HostResponse, desk::{DeskLimits, DeskSession},
    observed_reader::{ObservedReaderEncoding, ObservedReaderSession, MAX_OBSERVED_READER_OBSERVATIONS}};
use support::{Json, parse};

fn fixture() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let path = std::env::temp_dir().join(format!("fcb-desk-observed-bytes-{}-{}",
        std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&path).unwrap(); path
}
fn owner() -> ArenaOwnerId {
    static NEXT: AtomicU64 = AtomicU64::new(86200);
    ArenaOwnerId::new(NEXT.fetch_add(1, Ordering::Relaxed)).unwrap()
}
fn range(start: u64, end: u64) -> ByteRange {
    ByteRange::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap()
}
fn json(response: &HostResponse) -> Json { parse(response.as_str().as_bytes()).unwrap() }
fn state(desk: &mut DeskSession) -> Json { json(&desk.state(|| false).unwrap()) }
fn keep_bytes(desk: &mut DeskSession, source: &mut ObservedReaderSession,
    observation: u64, selected: ByteRange) -> u64 {
    desk.import_observation_bytes(desk.model().revision(), desk.model().last_attempt() + 1,
        source, observation, selected, || false).unwrap().passage
}
fn read(desk: &mut DeskSession, passage: u64) -> Json {
    json(&desk.observed_passage(desk.model().revision(), passage, || false).unwrap())
}

#[test]
fn byte_passages_keep_bom_partial_scalar_and_binary_evidence_through_offline_recovery() {
    let root = fixture(); let path = root.join("source");
    let bytes = b"\xef\xbb\xbfA\xf0\x9f\xa6\x80B\x00\xff";
    fs::write(&path, bytes).unwrap();
    let mut source = ObservedReaderSession::open_file(owner(), &path, || false).unwrap();
    let page = json(&source.read_window(0, 64, ObservedReaderEncoding::Utf8, || false).unwrap());
    let observation = page.get("observation").number();
    let io_before = json(&source.info(|| false).unwrap());
    let mut desk = DeskSession::new(owner(), DeskLimits::default()).unwrap();
    let mut passages = Vec::new();
    for (start, end, hex) in [(0, 1, "ef"), (5, 7, "9fa6"), (9, 11, "00ff")] {
        let passage = keep_bytes(&mut desk, &mut source, observation, range(start, end));
        let selected = read(&mut desk, passage);
        assert_eq!(selected.get("passage_kind").text(), "original-bytes");
        assert_eq!(selected.get("passage").get("passage_kind").text(), "original-bytes");
        assert_eq!(selected.get("original_hex").text(), hex);
        assert_eq!(selected.get("text"), &Json::Null);
        assert_eq!(selected.get("contains_replacements"), &Json::Null);
        assert_eq!(selected.get("text_unavailable_reason").text(), "original-bytes");
        assert!(!selected.get("source_reopened").flag());
        passages.push(passage);
    }
    // The original text API must not silently acquire the byte API's looser
    // endpoint contract. The same observation still supports exact text notes.
    for selected in [range(0, 1), range(5, 7)] {
        assert!(desk.import_observation(desk.model().revision(), desk.model().last_attempt() + 1,
            &mut source, observation, selected, || false).is_err());
    }
    let text = desk.import_observation(desk.model().revision(), desk.model().last_attempt() + 1,
        &mut source, observation, range(3, 4), || false).unwrap().passage;
    let text_page = read(&mut desk, text);
    assert_eq!(text_page.get("passage_kind").text(), "decoded-text");
    assert_eq!(text_page.get("text").text(), "A");
    assert_eq!(text_page.get("text_unavailable_reason"), &Json::Null);
    desk.edit_observed_passage(desk.model().revision(), desk.model().last_attempt() + 1,
        passages[0], 1, "BOM evidence", "Keep the exact byte\nincluding\0notes", || false).unwrap();
    let accepted = state(&mut desk);
    assert_eq!(accepted.get("observations").array().len(), 1);
    assert_eq!(accepted.get("retained_source_bytes").number(), bytes.len() as u64);
    assert_eq!(accepted.get("observed_passages").array().len(), 4);
    let io_after = json(&source.info(|| false).unwrap());
    for key in ["payload_bytes_read", "read_calls", "retained_observations"] {
        assert_eq!(io_before.get(key), io_after.get(key), "{key}");
    }
    let checkpoint = root.join("bytes.fcbk");
    assert_eq!(desk.save_checkpoint(desk.model().revision(), &checkpoint,
        bytes.len() as u64, || false).error(), None);
    drop(source);
    fs::rename(&path, root.join("old-source")).unwrap();
    fs::create_dir(&path).unwrap(); // A live-file fallback would now fail.
    drop(desk);
    let mut restored = DeskSession::new(owner(), DeskLimits::default()).unwrap();
    restored.restore_checkpoint_file(0, 1, &checkpoint, || false).unwrap();
    let recovered = state(&mut restored);
    assert_eq!(recovered.get("initial_source_bytes_read").number(), 0);
    let saved = recovered.get("observed_passages").array();
    for (index, hex) in ["ef", "9fa6", "00ff", "41"].into_iter().enumerate() {
        let page = read(&mut restored, saved[index].get("passage").number());
        assert_eq!(page.get("original_hex").text(), hex);
        assert_eq!(page.get("additional_source_bytes_read").number(), 0);
        assert_eq!(page.get("passage_kind"), saved[index].get("passage_kind"));
        assert!(!page.get("whole_file_immutable").flag());
        if index < 3 { assert_eq!(page.get("text"), &Json::Null); }
    }
    assert_eq!(saved[0].get("body").text(), "Keep the exact byte\nincluding\0notes");
    assert_eq!(saved[0].get("update_sequence").number(), 2);
}

#[test]
fn raw_selection_refuses_decoder_context_stale_ids_empty_ranges_and_canceled_transfers() {
    let root = fixture(); let path = root.join("source"); fs::write(&path, b"0123456789abcdef").unwrap();
    let mut source = ObservedReaderSession::open_file(owner(), &path, || false).unwrap();
    let page = json(&source.read_window(4, 2, ObservedReaderEncoding::Utf8, || false).unwrap());
    let observation = page.get("observation").number();
    assert_eq!(page.get("byte_window").get("original_range").get("start").number(), 4);
    assert_eq!(page.get("byte_window").get("original_range").get("end").number(), 6);
    let mut desk = DeskSession::new(owner(), DeskLimits::default()).unwrap();
    let before = state(&mut desk);
    for selected in [range(0, 1), range(3, 5), range(5, 7), range(6, 8), range(4, 4)] {
        assert!(desk.import_observation_bytes(0, 1, &mut source, observation, selected, || false).is_err());
        assert_eq!(state(&mut desk), before);
    }
    assert!(desk.import_observation_bytes(0, 1, &mut source, observation,
        range(4, 6), || true).is_err_and(|error| error.is_canceled()));
    assert_eq!(state(&mut desk), before);
    let passage = keep_bytes(&mut desk, &mut source, observation, range(4, 6));
    let accepted = state(&mut desk);
    assert!(desk.import_observation_bytes(0, 2, &mut source, observation, range(4, 6), || false).is_err());
    for _ in 0..MAX_OBSERVED_READER_OBSERVATIONS {
        source.read_window(8, 2, ObservedReaderEncoding::Utf8, || false).unwrap();
    }
    assert!(desk.import_observation_bytes(desk.model().revision(), desk.model().last_attempt() + 1,
        &mut source, observation, range(4, 6), || false).is_err());
    assert_eq!(state(&mut desk), accepted);
    fs::write(&path, b"unrelated replacement").unwrap();
    assert_eq!(read(&mut desk, passage).get("original_hex").text(), "3435");
}

#[test]
fn byte_selection_accepts_one_utf16_code_unit_byte_without_decoding_it() {
    for encoding in [ObservedReaderEncoding::Utf16Le, ObservedReaderEncoding::Utf16Be] {
        let root = fixture(); let path = root.join("utf16");
        let bytes: Vec<u8> = "\u{feff}A🦀B".encode_utf16().flat_map(|unit|
            if encoding == ObservedReaderEncoding::Utf16Le { unit.to_le_bytes() } else { unit.to_be_bytes() }).collect();
        fs::write(&path, &bytes).unwrap();
        let mut source = ObservedReaderSession::open_file(owner(), &path, || false).unwrap();
        source.read_window(0, 64, encoding, || false).unwrap();
        let mut desk = DeskSession::new(owner(), DeskLimits::default()).unwrap();
        let passage = keep_bytes(&mut desk, &mut source, 1, range(5, 6));
        assert!(desk.import_observation(desk.model().revision(), desk.model().last_attempt() + 1,
            &mut source, 1, range(5, 6), || false).is_err());
        let selected = read(&mut desk, passage);
        assert_eq!(selected.get("original_hex").text(), format!("{:02x}", bytes[5]));
        assert_eq!(selected.get("text"), &Json::Null);
        assert_eq!(selected.get("observation").get("encoding").text(), encoding.code());
    }
}

#[test]
fn raw_find_excerpt_keeps_partial_surrogate_bytes_after_source_changes_and_reader_closes() {
    for encoding in [ObservedReaderEncoding::Utf16Le, ObservedReaderEncoding::Utf16Be] {
        let root = fixture(); let path = root.join("utf16-search");
        let bytes: Vec<u8> = "\u{feff}A🦀B".encode_utf16().flat_map(|unit|
            if encoding == ObservedReaderEncoding::Utf16Le { unit.to_le_bytes() } else { unit.to_be_bytes() }).collect();
        fs::write(&path, &bytes).unwrap();
        let needle = &bytes[5..8];
        let expected_hex: String = needle.iter().map(|byte| format!("{byte:02x}")).collect();
        let mut source = ObservedReaderSession::open_file(owner(), &path, || false).unwrap();
        let found = json(&source.find_bytes_page(1, needle, encoding, true, 0, 8, 64, || false).unwrap());
        assert!(found.get("search_complete").flag());
        assert_eq!(found.get("matches_seen").number(), 1);
        let hit = &found.get("hits").array()[0];
        assert_eq!(hit.get("original_range").get("start").number(), 5);
        assert_eq!(hit.get("original_range").get("end").number(), 8);
        let io_before = json(&source.info(|| false).unwrap());
        fs::write(&path, b"a different current file").unwrap();
        // Opening the already captured Find excerpt uses its retained context,
        // including byte ranges that cannot be selected through a text decoder.
        let page = json(&source.open_search_excerpt(1, 0, || false).unwrap());
        assert_eq!(page.get("text_kind").text(), "original-bytes");
        assert_eq!(page.get("text"), &Json::Null);
        assert_eq!(page.get("additional_source_bytes_read").number(), 0);
        let observation = page.get("observation").number();
        let selected = range(5, 8);
        assert!(source.retained_selection(observation, selected, || false).is_err());
        {
            let retained = source.retained_byte_selection(observation, selected, || false).unwrap();
            assert_eq!(retained.extent.range_bytes(selected).unwrap(), needle);
        }
        let mut desk = DeskSession::new(owner(), DeskLimits::default()).unwrap();
        assert!(desk.import_observation(0, 1, &mut source, observation, selected, || false).is_err());
        let passage = keep_bytes(&mut desk, &mut source, observation, selected);
        let io_after = json(&source.info(|| false).unwrap());
        for key in ["payload_bytes_read", "read_calls"] {
            assert_eq!(io_before.get(key), io_after.get(key), "{key}");
        }
        drop(source);
        let saved = read(&mut desk, passage);
        assert_eq!(saved.get("passage_kind").text(), "original-bytes");
        assert_eq!(saved.get("original_hex").text(), expected_hex);
        assert_eq!(saved.get("text"), &Json::Null);
        assert_eq!(saved.get("contains_replacements"), &Json::Null);
        assert_eq!(saved.get("text_unavailable_reason").text(), "original-bytes");
        assert!(!saved.get("source_reopened").flag());
        assert_eq!(saved.get("observation").get("origin_observation").number(), observation);
    }
}
