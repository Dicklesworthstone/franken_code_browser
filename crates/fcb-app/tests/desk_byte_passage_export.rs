#![forbid(unsafe_code)]
#![cfg(unix)]

//! Original-byte Keep → notes → checkpoint → offline evidence-pack export.
//! Production paths and independent original-byte assertions; strict RCH owns execution.
mod support;

use std::{fs, path::{Path, PathBuf}, sync::atomic::{AtomicU64, Ordering}};
use fcb::{ArenaOwnerId, ByteOffset, ByteRange};
use fcb_app::host::{HostResponse,
    desk::{DeskSession, DeskLimits, export::DeskSourcePackLimits},
    observed_reader::{ObservedReaderSession, ObservedReaderEncoding}};
use support::{Json, parse};

fn owner() -> ArenaOwnerId {
    static NEXT: AtomicU64 = AtomicU64::new(190_000);
    ArenaOwnerId::new(NEXT.fetch_add(1, Ordering::Relaxed)).unwrap()
}
fn fixture() -> PathBuf {
    let root = std::env::temp_dir().join(format!("fcb-byte-passage-export-{}-{}",
        std::process::id(), owner().get()));
    fs::create_dir(&root).unwrap();
    root
}
fn desk() -> DeskSession { DeskSession::new(owner(), DeskLimits::default()).unwrap() }
fn range(start: u64, end: u64) -> ByteRange {
    ByteRange::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap()
}
fn json(response: &HostResponse) -> Json { parse(response.as_str().as_bytes()).unwrap() }
fn observe(path: &Path, bytes: usize, encoding: ObservedReaderEncoding) -> (ObservedReaderSession, u64) {
    let mut source = ObservedReaderSession::open_file(owner(), path, || false).unwrap();
    let page = json(&source.read_window(0, bytes, encoding, || false).unwrap());
    (source, page.get("observation").number())
}
fn keep_bytes(kept: &mut DeskSession, source: &mut ObservedReaderSession, observation: u64,
    selected: ByteRange, label: &str) -> u64 {
    let imported = kept.import_observation_bytes(kept.model().revision(), kept.model().last_attempt() + 1,
        source, observation, selected, || false).unwrap();
    kept.edit_observed_passage(kept.model().revision(), kept.model().last_attempt() + 1,
        imported.passage, 1, label, "Exact original evidence\0with a note 🦀", || false).unwrap();
    imported.passage
}
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }
fn export(kept: &mut DeskSession, destination: &Path, limits: DeskSourcePackLimits) -> Json {
    let saved = kept.export_source_pack(kept.model().revision(), destination, limits, || false);
    assert_eq!(saved.error(), None);
    let bytes = fs::read(destination).unwrap();
    assert_eq!(saved.document_bytes(), bytes.len() as u64);
    assert_eq!(saved.document_scalars(), std::str::from_utf8(&bytes).unwrap().chars().count() as u64);
    let pack = parse(&bytes).unwrap();
    let receipt = json(&kept.source_pack_response(&saved).unwrap());
    assert_eq!(pack.get("coverage"), receipt.get("coverage"));
    pack
}

#[test]
fn mixed_utf16_byte_and_text_passages_export_exactly_after_offline_restore() {
    let root = fixture(); let path = root.join("unicode.bin");
    let bytes: Vec<u8> = "\u{feff}A🦀B\r\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
    fs::write(&path, &bytes).unwrap();
    let (mut source, observation) = observe(&path, bytes.len(), ObservedReaderEncoding::Utf16Le);
    let before_io = json(&source.info(|| false).unwrap()).get("payload_bytes_read").number();
    let mut kept = desk();
    // BOM byte, split code unit, half surrogate pair, and otherwise decodable A.
    let selections = [(0, 1), (3, 5), (4, 6), (2, 4)];
    for (index, (start, end)) in selections.iter().copied().enumerate() {
        keep_bytes(&mut kept, &mut source, observation, range(start, end), &format!("Byte note {index}"));
    }
    let text = kept.import_observation(kept.model().revision(), kept.model().last_attempt() + 1,
        &mut source, observation, range(8, 10), || false).unwrap();
    kept.edit_observed_passage(kept.model().revision(), kept.model().last_attempt() + 1,
        text.passage, 1, "Text note", "Decoded B stays text", || false).unwrap();
    assert_eq!(json(&source.info(|| false).unwrap()).get("payload_bytes_read").number(), before_io);
    assert_eq!(kept.model().observations().len(), 1, "text and byte passages share immutable evidence");
    let checkpoint = root.join("mixed.fcbk");
    let saved = kept.save_checkpoint(kept.model().revision(), &checkpoint,
        kept.model().retained_source_bytes(), || false);
    assert_eq!(saved.error(), None);
    drop(source); drop(kept);
    fs::rename(&path, root.join("old-unicode.bin")).unwrap();
    fs::create_dir(&path).unwrap(); // No live regular-file read can recover the evidence.

    let mut restored = desk();
    restored.restore_checkpoint_file(0, 1, &checkpoint, || false).unwrap();
    let pack = export(&mut restored, &root.join("mixed-pack.json"), DeskSourcePackLimits::default());
    assert!(pack.get("complete").flag());
    assert!(!pack.get("live_roots_accessed").flag());
    let entries = pack.get("entries").array(); assert_eq!(entries.len(), 5);
    for (index, (start, end)) in selections.iter().copied().enumerate() {
        let entry = &entries[index];
        assert_eq!(entry.get("passage_kind").text(), "original-bytes");
        assert_eq!(entry.get("selected_original_hex").text(), hex(&bytes[start as usize..end as usize]));
        assert_eq!(entry.get("selected_text"), &Json::Null);
        assert_eq!(entry.get("selected_text_status").text(), "original-bytes");
        assert_eq!(entry.get("source_encoding"), &Json::Null);
        assert_eq!(entry.get("label").text(), format!("Byte note {index}"));
        assert_eq!(entry.get("body").text(), "Exact original evidence\0with a note 🦀");
        assert_eq!(entry.get("passage_update_sequence").number(), 2);
        assert_eq!(entry.get("selection").get("start").number(), start);
        assert_eq!(entry.get("selection").get("end").number(), end);
    }
    assert_eq!(entries[4].get("passage_kind").text(), "decoded-text");
    assert_eq!(entries[4].get("selected_original_hex").text(), "4200");
    assert_eq!(entries[4].get("selected_text").text(), "B");
    assert_eq!(entries[4].get("selected_text_status").text(), "exact");
    assert_eq!(pack.get("coverage").get("selected_original_bytes").number(), 9);
}

#[test]
fn byte_source_budget_preserves_notes_and_omits_whole_selections() {
    let root = fixture(); let path = root.join("binary.dat");
    fs::write(&path, [0xff, 0, 0x80, b'A', b'B', b'C', b'D', b'E', b'F']).unwrap();
    let (mut source, observation) = observe(&path, 9, ObservedReaderEncoding::Utf8);
    let mut kept = desk();
    for (start, end, label) in [(0, 4, "First"), (4, 6, "Second"), (6, 9, "Third")] {
        keep_bytes(&mut kept, &mut source, observation, range(start, end), label);
    }
    let pack = export(&mut kept, &root.join("limited.json"), DeskSourcePackLimits {
        source_bytes: 6, ..Default::default()
    });
    assert!(!pack.get("complete").flag());
    let entries = pack.get("entries").array(); assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].get("selected_original_hex").text(), "ff008041");
    assert_eq!(entries[1].get("selected_original_hex").text(), "4243");
    assert_eq!(entries[2].get("selected_original_hex"), &Json::Null);
    assert_eq!(entries[2].get("reason").text(), "DESK_EXPORT_SOURCE_BYTE_LIMIT");
    assert_eq!(entries[2].get("selected_text_status").text(), "source-unavailable");
    for (entry, label) in entries.iter().zip(["First", "Second", "Third"]) {
        assert_eq!(entry.get("passage_kind").text(), "original-bytes");
        assert_eq!(entry.get("label").text(), label);
        assert_eq!(entry.get("selected_text"), &Json::Null);
        assert_eq!(entry.get("body").text(), "Exact original evidence\0with a note 🦀");
    }
    assert_eq!(pack.get("coverage").get("exported_selections").number(), 2);
    assert_eq!(pack.get("coverage").get("omitted_source_limit").number(), 1);
}

#[test]
fn bounded_byte_output_can_skip_a_large_passage_and_export_later_evidence() {
    let root = fixture(); let path = root.join("large.bin");
    let bytes = vec![0xff; 8193]; fs::write(&path, &bytes).unwrap();
    let (mut source, observation) = observe(&path, bytes.len(), ObservedReaderEncoding::Utf8);
    let mut kept = desk();
    keep_bytes(&mut kept, &mut source, observation, range(0, 8192), "Large evidence");
    keep_bytes(&mut kept, &mut source, observation, range(8192, 8193), "Later evidence");
    for (name, output_bytes, output_scalars, reason) in [
        ("byte-limit.json", 9000, 20_000, "DESK_EXPORT_OUTPUT_BYTE_LIMIT"),
        ("scalar-limit.json", 20_000, 9000, "DESK_EXPORT_OUTPUT_SCALAR_LIMIT"),
    ] {
        let pack = export(&mut kept, &root.join(name), DeskSourcePackLimits {
            source_bytes: 8193, output_bytes, output_scalars,
        });
        let entries = pack.get("entries").array();
        assert_eq!(entries[0].get("selected_original_hex"), &Json::Null);
        assert_eq!(entries[0].get("reason").text(), reason);
        assert_eq!(entries[1].get("selected_original_hex").text(), "ff");
        assert_eq!(entries[1].get("selected_text_status").text(), "original-bytes");
        assert_eq!(pack.get("coverage").get("exported_selections").number(), 1);
        assert_eq!(pack.get("coverage").get("selected_original_bytes").number(), 1);
        assert_eq!(pack.get("coverage").get("omitted_output_limit").number(), 1);
        let serialized = fs::read(root.join(name)).unwrap();
        assert!(serialized.len() <= output_bytes);
        assert!(std::str::from_utf8(&serialized).unwrap().chars().count() <= output_scalars);
    }
}
