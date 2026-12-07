#![forbid(unsafe_code)]
#![cfg(unix)]

//! Complete retained readers keep explicitly original-byte passages at every
//! source size. Regression sources only; strict RCH owns execution.
mod support;

use std::{ffi::OsString, fs, os::unix::ffi::OsStringExt, path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering}};
use fcb::{ArenaOwnerId, ByteOffset, ByteRange};
use fcb::search::ExtentConsistency;
use fcb::ui::reading_panes::desk::DeskObservedPassageKind;
use fcb_app::host::{HostResponse, desk::{DeskLimits, DeskSession, export::DeskSourcePackLimits},
    reader::{ReaderSession, ReaderSessionError, MAX_READER_SOURCE_BYTES}};
use support::{Json, parse};

fn owner() -> ArenaOwnerId {
    static NEXT: AtomicU64 = AtomicU64::new(291_000);
    ArenaOwnerId::new(NEXT.fetch_add(1, Ordering::Relaxed)).unwrap()
}
fn fixture() -> PathBuf {
    let root = std::env::temp_dir().join(format!("fcb-desk-reader-byte-passage-{}-{}",
        std::process::id(), owner().get()));
    fs::create_dir(&root).unwrap(); root
}
fn range(start: u64, end: u64) -> ByteRange {
    ByteRange::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap()
}
fn json(reply: &HostResponse) -> Json { parse(reply.as_str().as_bytes()).unwrap() }
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }
fn desk() -> DeskSession { DeskSession::new(owner(), DeskLimits::default()).unwrap() }

#[test]
fn small_readers_keep_bom_fragments_and_partial_utf8_utf16_units_as_explicit_bytes() {
    let text = "\u{feff}A🦀B\r\n";
    let cases = [
        (b"\xef\xbb\xbfA\xc3\xa9\r\n\xff".to_vec(), "utf8", vec![(0, 1), (5, 6), (6, 7)]),
        (text.encode_utf16().flat_map(u16::to_le_bytes).collect(), "utf16le", vec![(0, 1), (4, 6), (5, 8)]),
        (text.encode_utf16().flat_map(u16::to_be_bytes).collect(), "utf16be", vec![(0, 1), (4, 6), (5, 8)]),
    ];
    for (bytes, encoding, selections) in cases {
        let mut reader = ReaderSession::from_bytes(owner(), Path::new("never-opened-source"), &bytes, || false).unwrap();
        let before = json(&reader.info(|| false).unwrap());
        for (start, end) in selections {
            let selected = range(start, end);
            let excerpt = reader.retained_passage(selected, || false).unwrap();
            let mut kept = desk();
            assert!(kept.import_reader_passage(0, 1, &excerpt, || false).is_err(),
                "text admission must reject {encoding} bytes {start}..{end}");
            assert_eq!(kept.model().revision(), 0);
            assert_eq!(kept.model().last_attempt(), 1);
            let saved = kept.import_reader_byte_passage(0, 2, &excerpt, || false).unwrap();
            assert!(kept.model().panes().is_empty()); assert!(kept.model().bookmarks().is_empty());
            assert_eq!(kept.model().observed_passage(2, saved.passage).unwrap().kind(),
                DeskObservedPassageKind::OriginalBytes);
            let response = json(&kept.observed_passage(2, saved.passage, || false).unwrap());
            assert_eq!(response.get("passage_kind").text(), "original-bytes");
            assert_eq!(response.get("text"), &Json::Null);
            assert_eq!(response.get("contains_replacements"), &Json::Null);
            assert_eq!(response.get("text_unavailable_reason").text(), "original-bytes");
            assert_eq!(response.get("original_hex").text(), hex(&bytes[start as usize..end as usize]));
            assert_eq!(response.get("observation").get("encoding").text(), encoding);
            assert_eq!(response.get("additional_source_bytes_read").number(), 0);
            assert!(!response.get("source_reopened").flag());
        }
        assert_eq!(json(&reader.info(|| false).unwrap()), before);
    }
}

#[test]
fn decodable_small_selection_keeps_its_byte_kind_while_sharing_text_observation_storage() {
    let bytes = b"prefix__needle__suffix";
    let mut reader = ReaderSession::from_bytes(owner(), Path::new("small-source"), bytes, || false).unwrap();
    let excerpt = reader.retained_passage(range(8, 14), || false).unwrap();
    let mut kept = desk();
    let text = kept.import_reader_passage(0, 1, &excerpt, || false).unwrap();
    let raw = kept.import_reader_byte_passage(1, 2, &excerpt, || false).unwrap();
    assert_eq!(text.observation, raw.observation);
    assert_eq!(kept.model().observations().len(), 1);
    assert_eq!(kept.model().retained_source_bytes(), bytes.len() as u64);
    let text_page = json(&kept.observed_passage(2, text.passage, || false).unwrap());
    let raw_page = json(&kept.observed_passage(2, raw.passage, || false).unwrap());
    assert_eq!(text_page.get("text").text(), "needle");
    assert_eq!(raw_page.get("text"), &Json::Null);
    assert_eq!(raw_page.get("passage_kind").text(), "original-bytes");
    assert_eq!(raw_page.get("original_hex"), text_page.get("original_hex"));
    kept.edit_observed_passage(2, 3, raw.passage, 1, "Raw evidence", "Do not infer text", || false).unwrap();
    kept.forget_observed_passage(3, 4, text.passage, 1, || false).unwrap();
    assert_eq!(kept.model().observations().len(), 1);
    assert_eq!(kept.model().observed_passage(4, raw.passage).unwrap().kind(),
        DeskObservedPassageKind::OriginalBytes);
}

#[test]
fn large_reader_keeps_bounded_byte_evidence_and_recovers_notes_and_export_without_live_source() {
    let root = fixture();
    let path = root.join(OsString::from_vec(b"source-\xff.bin".to_vec()));
    let mut bytes = vec![b'x'; 5 * 1024 * 1024];
    let base = bytes.len() as u64;
    bytes.extend_from_slice(b"A\xf0\x9f\xa6\x80\0\xffB\r\ncontext-tail");
    let selected = range(base + 2, base + 7);
    let expected_hex = hex(&bytes[selected.start().get() as usize..selected.end().get() as usize]);
    fs::write(&path, &bytes).unwrap();
    let source_owner = owner();
    let mut reader = ReaderSession::open(source_owner, &path, MAX_READER_SOURCE_BYTES, || false).unwrap();
    let before = json(&reader.info(|| false).unwrap());
    fs::write(&path, b"changed live bytes").unwrap();
    let excerpt = reader.retained_passage(selected, || false).unwrap();
    assert_eq!(excerpt.extent().consistency(), ExtentConsistency::HostSupplied);
    assert_eq!(excerpt.extent().range(), range(selected.start().get() - 8, selected.end().get() + 8));
    assert_eq!(excerpt.extent().observed_length().get(), bytes.len() as u64);
    assert_eq!(excerpt.extent().range_bytes(selected).unwrap(),
        &bytes[selected.start().get() as usize..selected.end().get() as usize]);
    let mut kept = desk();
    assert!(kept.import_reader_passage(0, 1, &excerpt, || false).is_err());
    let saved = kept.import_reader_byte_passage(0, 2, &excerpt, || false).unwrap();
    drop(excerpt);
    assert_eq!(json(&reader.info(|| false).unwrap()), before);
    drop(reader);
    assert_eq!(kept.model().retained_source_bytes(), selected.len().get() + 16);
    kept.edit_observed_passage(2, 3, saved.passage, 1, "Keep bytes", "Exact\0evidence\r\n🦀", || false).unwrap();
    let evidence = json(&kept.state(|| false).unwrap()).get("observations").array()[0].clone();
    assert_eq!(evidence.get("origin_owner").number(), source_owner.get());
    assert_eq!(evidence.get("origin_file").number(), 1);
    assert_eq!(evidence.get("origin_observation").number(), 1);
    assert!(evidence.get("path_hex").text().ends_with("736f757263652dff2e62696e"));
    assert_eq!(evidence.get("consistency").text(), "host-supplied-sequence");
    assert!(!evidence.get("whole_file_immutable").flag());
    let checkpoint = root.join("saved.fcbk");
    assert_eq!(kept.save_checkpoint(3, &checkpoint, selected.len().get() + 16, || false).error(), None);
    assert_eq!(&fs::read(&checkpoint).unwrap()[10..12], &3u16.to_le_bytes());
    drop(kept);
    fs::rename(&path, root.join("changed-live-file")).unwrap();
    fs::create_dir(&path).unwrap();

    let mut restored = desk();
    restored.restore_checkpoint_file(0, 1, &checkpoint, || false).unwrap();
    let restored_id = restored.model().observed_passages()[0].id();
    let page = json(&restored.observed_passage(1, restored_id, || false).unwrap());
    assert_eq!(page.get("observation"), &evidence);
    assert_eq!(page.get("passage").get("body").text(), "Exact\0evidence\r\n🦀");
    assert_eq!(page.get("passage").get("selection").get("start").number(), selected.start().get());
    assert_eq!(page.get("original_hex").text(), expected_hex);
    assert_eq!(page.get("text"), &Json::Null);
    assert_eq!(page.get("additional_source_bytes_read").number(), 0);

    let destination = root.join("byte-pack.json");
    let exported = restored.export_source_pack(1, &destination, DeskSourcePackLimits::default(), || false);
    assert_eq!(exported.error(), None);
    let pack = parse(&fs::read(&destination).unwrap()).unwrap();
    assert!(pack.get("complete").flag()); assert!(!pack.get("live_roots_accessed").flag());
    let entry = &pack.get("entries").array()[0];
    assert_eq!(entry.get("passage_kind").text(), "original-bytes");
    assert_eq!(entry.get("selected_original_hex").text(), expected_hex);
    assert_eq!(entry.get("selected_text"), &Json::Null);
    assert_eq!(entry.get("selected_text_status").text(), "original-bytes");
    assert_eq!(entry.get("source_encoding"), &Json::Null);
    assert_eq!(entry.get("body").text(), "Exact\0evidence\r\n🦀");
    assert_eq!(entry.get("observation"), &evidence);
    assert_eq!(pack.get("coverage").get("selected_original_bytes").number(), selected.len().get());
}

#[test]
fn raw_reader_passage_limits_cancellation_and_attempt_replay_never_publish_partial_state() {
    let limit = fcb::search::extents::MAX_EXTENT_TEXT_BYTES;
    let bytes = vec![0xff; limit + 16];
    let mut reader = ReaderSession::from_bytes(owner(), Path::new("bounded-source"), &bytes, || false).unwrap();
    for selected in [range(8, 8), range(8, 9 + limit as u64), range(0, bytes.len() as u64 + 1)] {
        assert!(matches!(reader.retained_passage(selected, || false), Err(ReaderSessionError::InvalidRange)));
    }
    let excerpt = reader.retained_passage(range(8, 8 + limit as u64), || false).unwrap();
    let mut limited = DeskSession::new(owner(), DeskLimits {
        source_bytes: (limit + 15) as u64, ..Default::default()
    }).unwrap();
    assert!(limited.import_reader_byte_passage(0, 1, &excerpt, || false).is_err());
    assert_eq!(limited.model().revision(), 0); assert_eq!(limited.model().retained_source_bytes(), 0);

    let mut kept = desk();
    assert!(kept.import_reader_byte_passage(0, 1, &excerpt, || true).is_err_and(|error| error.is_canceled()));
    assert_eq!(kept.model().revision(), 0); assert!(kept.model().observed_passages().is_empty());
    let saved = kept.import_reader_byte_passage(0, 2, &excerpt, || false).unwrap();
    assert_eq!(kept.model().retained_source_bytes(), (limit + 16) as u64);
    assert_eq!(kept.model().observed_passage(2, saved.passage).unwrap().selection().len().get(), limit as u64);
    assert!(kept.import_reader_byte_passage(2, 2, &excerpt, || false).is_err());
    assert_eq!(kept.model().revision(), 2); assert_eq!(kept.model().observed_passages().len(), 1);
}
