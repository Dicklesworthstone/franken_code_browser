#![forbid(unsafe_code)]
#![cfg(unix)]

//! Real descriptor reads and create-only destinations. This suite distinguishes
//! a fresh streamed observation from old retained evidence and verifies exact
//! partial effects. Execution belongs to the independent strict-RCH verifier.
mod support;

use std::{ffi::OsString, fs::{self, OpenOptions}, os::unix::{ffi::{OsStrExt, OsStringExt},
    fs::{FileExt, PermissionsExt}}, path::{Path, PathBuf}, sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH}};
use fcb::{ArenaOwnerId, store::Sha256};
use fcb_app::{EXIT_CANCELED, EXIT_ERROR, EXIT_OK, host::{HostResponse,
    observed_reader::{ObservedReaderEncoding, ObservedReaderError, ObservedReaderSession,
        MAX_OBSERVED_READER_EXPORT_BYTES, MAX_OBSERVED_READER_EXPORT_CHUNK_BYTES}}};
use support::{Json, parse};

fn directory() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let path = std::env::temp_dir().join(format!("fcb-observed-export-{}-{now}-{}",
        std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&path).unwrap(); path
}
fn open(path: &Path) -> ObservedReaderSession {
    static NEXT: AtomicU64 = AtomicU64::new(91_000);
    ObservedReaderSession::open_file(ArenaOwnerId::new(NEXT.fetch_add(1, Ordering::Relaxed)).unwrap(),
        path, || false).unwrap()
}
fn json(response: &HostResponse) -> Json { parse(response.as_str().as_bytes()).unwrap() }
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }
fn receipt(response: &HostResponse, source: &Path, destination: &Path, start: u64, end: u64) -> Json {
    let value = json(response);
    assert_eq!(value.get("schema").text(), "fcb.observed-reader-export/1");
    assert_eq!(value.get("command").text(), "export-range");
    assert!(value.get("owner").number() > 0); assert!(value.get("file_id").number() > 0);
    assert!(value.get("export_observation").number() > 0);
    assert_eq!(value.get("path").get("hex").text(), hex(source.as_os_str().as_bytes()));
    assert_eq!(value.get("destination").get("hex").text(), hex(destination.as_os_str().as_bytes()));
    assert_eq!(value.get("original_range").get("start").number(), start);
    assert_eq!(value.get("original_range").get("end").number(), end);
    assert_eq!(value.get("export_bytes").number(), end - start);
    assert!(value.get("bytes_written").number() <= value.get("source_bytes_read").number());
    assert!(value.get("source_bytes_read").number() <= end - start);
    assert!(value.get("read_calls").number() <= 1_048_576);
    assert!(value.get("write_calls").number() <= 1_048_576);
    assert_eq!(value.get("export_domain").text(), "original-bytes");
    for field in ["source_reopened", "whole_file_immutable", "overwritten", "power_loss_qualified"] {
        assert!(!value.get(field).flag(), "{field}");
    }
    assert!(!response.as_str().contains("\"capture_sha256\""));
    assert!(!response.as_str().contains("\"source_revision\""));
    if value.get("effect").text() == "none" {
        assert_eq!(value.get("written_sha256"), &Json::Null);
        assert!(!value.get("complete").flag());
        assert_eq!(value.get("bytes_written").number(), 0);
    } else {
        let written = fs::read(destination).unwrap();
        assert_eq!(value.get("bytes_written").number(), written.len() as u64);
        assert_eq!(value.get("written_sha256").text(), Sha256::digest(&written).to_hex());
    }
    value
}

#[test]
fn giant_open_file_exports_a_cross_window_range_with_full_width_offsets_and_bounded_retention() {
    let root = directory(); let source = root.join("large.bin");
    let file = OpenOptions::new().write(true).create_new(true).open(&source).unwrap();
    let offset = (1u64 << 32) + 71;
    let bytes: Vec<u8> = (0..(6 * MAX_OBSERVED_READER_EXPORT_CHUNK_BYTES + 17))
        .map(|at| (at % 251) as u8).collect();
    file.set_len(offset + bytes.len() as u64 + 128).unwrap();
    file.write_all_at(&bytes, offset).unwrap();
    let mut reader = open(&source);
    let page = json(&reader.read_window(offset, 16, ObservedReaderEncoding::Utf8, || false).unwrap());
    let before = json(&reader.info(|| false).unwrap());
    let destination = root.join("range.bin");
    let response = reader.export_range(offset, offset + bytes.len() as u64, &destination, || false).unwrap();
    let value = receipt(&response, &source, &destination, offset, offset + bytes.len() as u64);
    assert_eq!(response.exit_code(), EXIT_OK); assert_eq!(value.get("status").text(), "ok");
    assert!(value.get("complete").flag()); assert_eq!(fs::read(&destination).unwrap(), bytes);
    assert_eq!(value.get("source_bytes_read").number(), bytes.len() as u64);
    assert!(value.get("read_calls").number() >= 7);
    assert_eq!(value.get("consistency").text(), "unchanged-metadata-not-atomic");
    assert_eq!(value.get("effect").text(), "complete-file-and-parent-sync-requested");
    assert_eq!(fs::metadata(&destination).unwrap().permissions().mode() & 0o077, 0);
    assert!(value.get("export_observation").number() > page.get("observation").number());
    let after = json(&reader.info(|| false).unwrap());
    assert_eq!(after.get("retained_observations"), before.get("retained_observations"));
    assert_eq!(after.get("retained_payload_bytes"), before.get("retained_payload_bytes"));
    assert_eq!(after.get("payload_bytes_read").number() - before.get("payload_bytes_read").number(), bytes.len() as u64);
    assert_eq!(after.get("read_calls").number() - before.get("read_calls").number(), value.get("read_calls").number());
    let next = json(&reader.read_window(offset, 16, ObservedReaderEncoding::Utf8, || false).unwrap());
    assert!(next.get("observation").number() > value.get("export_observation").number());
}

#[test]
fn arbitrary_original_boundaries_preserve_partial_boms_scalars_code_units_and_line_endings() {
    for bytes in [
        b"\xef\xbb\xbfA\r\n\xf0\x9f\xa6\x80\xff\0Z".to_vec(),
        vec![0xff, 0xfe, b'A', 0, 13, 0, 10, 0, 0x3e, 0xd8, 0x80, 0xdd, 0xff],
        vec![0xfe, 0xff, 0, b'A', 0, 13, 0, 10, 0xd8, 0x3e, 0xdd, 0x80, 0xff],
    ] {
        let root = directory(); let source = root.join("encoded.bin"); fs::write(&source, &bytes).unwrap();
        let mut reader = open(&source);
        for (index, (start, end)) in [(0, bytes.len()), (1, bytes.len() - 1), (3, 9), (0, 1)].into_iter().enumerate() {
            let destination = root.join(format!("range-{index}.bin"));
            let response = reader.export_range(start as u64, end as u64, &destination, || false).unwrap();
            receipt(&response, &source, &destination, start as u64, end as u64);
            assert_eq!(response.exit_code(), EXIT_OK); assert_eq!(fs::read(destination).unwrap(), bytes[start..end]);
        }
    }
}

#[test]
fn fresh_export_uses_the_open_descriptor_without_relabeling_old_retained_evidence() {
    let root = directory(); let source = root.join("source"); let opened = root.join("opened-object");
    let original = b"old byte evidence\r\n"; fs::write(&source, original).unwrap();
    let handle = OpenOptions::new().write(true).open(&source).unwrap();
    let mut reader = open(&source);
    let page = json(&reader.read_window(0, original.len(), ObservedReaderEncoding::Utf8, || false).unwrap());
    fs::rename(&source, &opened).unwrap(); fs::write(&source, b"different pathname target").unwrap();
    let destination = root.join("opened.bin");
    let first = reader.export_range(0, original.len() as u64, &destination, || false).unwrap();
    let first = receipt(&first, &source, &destination, 0, original.len() as u64);
    assert_eq!(fs::read(destination).unwrap(), original);
    let fresh = b"NEW byte evidence\r\n"; handle.write_all_at(fresh, 0).unwrap();
    let destination = root.join("fresh.bin");
    let second = reader.export_range(0, fresh.len() as u64, &destination, || false).unwrap();
    let second = receipt(&second, &source, &destination, 0, fresh.len() as u64);
    assert_eq!(fs::read(destination).unwrap(), fresh);
    assert!(second.get("export_observation").number() > first.get("export_observation").number());
    let old = json(&reader.copy_range(page.get("observation").number(), 0, original.len() as u64, || false).unwrap());
    assert_eq!(old.get("original_hex").text(), hex(original));
    assert_eq!(old.get("additional_source_bytes_read").number(), 0);
}

#[test]
fn invalid_ranges_and_destination_paths_fail_before_creation_or_payload_reads() {
    let root = directory(); let source = root.join("source"); fs::write(&source, b"abc").unwrap();
    let mut reader = open(&source); let destination = root.join("must-not-exist");
    for (start, end) in [(2, 1), (0, 4), (u64::MAX, u64::MAX)] {
        assert_eq!(reader.export_range(start, end, &destination, || false).err(), Some(ObservedReaderError::InvalidRange));
        assert!(!destination.exists());
    }
    assert_eq!(reader.export_range(0, MAX_OBSERVED_READER_EXPORT_BYTES + 1, &destination, || false).err(),
        Some(ObservedReaderError::InvalidLimits));
    for path in [Path::new("relative.bin"), Path::new(""), Path::new("/"), Path::new("/tmp/../range.bin")] {
        assert_eq!(reader.export_range(0, 3, path, || false).err(), Some(ObservedReaderError::InvalidPath));
    }
    let info = json(&reader.info(|| false).unwrap());
    assert_eq!(info.get("payload_bytes_read").number(), 0); assert_eq!(info.get("read_calls").number(), 0);
}

#[test]
fn existing_files_symlinks_and_the_source_itself_are_never_overwritten() {
    let root = directory(); let source = root.join("source"); fs::write(&source, b"source bytes").unwrap();
    let destination = root.join("existing"); fs::write(&destination, b"keep this").unwrap();
    let link = root.join("link"); std::os::unix::fs::symlink(&destination, &link).unwrap();
    let mut reader = open(&source);
    for path in [&source, &destination, &link] {
        let response = reader.export_range(0, 12, path, || false).unwrap();
        let value = receipt(&response, &source, path, 0, 12);
        assert_eq!(response.exit_code(), EXIT_ERROR); assert_eq!(value.get("effect").text(), "none");
        assert_eq!(value.get("error").get("code").text(), "OBSERVED_READER_EXPORT_DESTINATION_EXISTS");
        assert_eq!(value.get("source_bytes_read").number(), 0); assert_eq!(value.get("write_calls").number(), 0);
    }
    assert_eq!(fs::read(source).unwrap(), b"source bytes");
    assert_eq!(fs::read(destination).unwrap(), b"keep this");
}

#[test]
fn cancellation_reports_no_file_created_empty_prefix_and_complete_written_effects() {
    let bytes: Vec<u8> = (0..(2 * MAX_OBSERVED_READER_EXPORT_CHUNK_BYTES + 17)).map(|at| (at % 251) as u8).collect();
    for threshold in [None, Some(0), Some(MAX_OBSERVED_READER_EXPORT_CHUNK_BYTES as u64), Some(bytes.len() as u64)] {
        let root = directory(); let source = root.join("source"); fs::write(&source, &bytes).unwrap();
        let mut reader = open(&source); let destination = root.join("canceled.bin");
        let response = reader.export_range(0, bytes.len() as u64, &destination, || {
            threshold.map_or(true, |size| fs::metadata(&destination).is_ok_and(|m| m.len() >= size))
        }).unwrap();
        let value = receipt(&response, &source, &destination, 0, bytes.len() as u64);
        assert_eq!(response.exit_code(), EXIT_CANCELED);
        assert_eq!(value.get("error").get("code").text(), "OBSERVED_READER_EXPORT_CANCELED");
        assert_eq!(value.get("bytes_written").number(), threshold.unwrap_or(0));
        assert_eq!(value.get("source_bytes_read").number(), threshold.unwrap_or(0));
        assert_eq!(value.get("complete").flag(), threshold == Some(bytes.len() as u64));
        if let Some(count) = threshold {
            assert_eq!(fs::read(&destination).unwrap(), bytes[..count as usize]);
            assert_eq!(value.get("effect").text(), if count == bytes.len() as u64 {
                "complete-file-sync-unconfirmed"
            } else { "destination-created-incomplete" });
        } else { assert!(!destination.exists()); assert_eq!(value.get("effect").text(), "none"); }
        let info = json(&reader.info(|| false).unwrap());
        assert_eq!(info.get("payload_bytes_read").number(), value.get("source_bytes_read").number());
        assert_eq!(info.get("read_calls").number(), value.get("read_calls").number());
    }
}

#[test]
fn cancellation_after_file_sync_preserves_the_completed_terminal_receipt() {
    let root = directory(); let source = root.join("source"); let bytes = b"exact observed bytes";
    fs::write(&source, bytes).unwrap(); let mut reader = open(&source);
    let destination = root.join("synced.bin"); let mut complete_polls = 0;
    let response = reader.export_range(0, bytes.len() as u64, &destination, || {
        if fs::metadata(&destination).is_ok_and(|m| m.len() == bytes.len() as u64) {
            complete_polls += 1; return complete_polls == 2;
        }
        false
    }).unwrap();
    let value = receipt(&response, &source, &destination, 0, bytes.len() as u64);
    assert_eq!(response.exit_code(), EXIT_CANCELED); assert!(value.get("complete").flag());
    assert_eq!(value.get("effect").text(), "complete-file-sync-requested");
    assert_eq!(fs::read(destination).unwrap(), bytes);
}

#[test]
fn source_changes_are_reported_even_when_the_entire_new_sequence_was_written_and_synced() {
    let root = directory(); let source = root.join("source");
    let chunk = MAX_OBSERVED_READER_EXPORT_CHUNK_BYTES;
    let bytes = vec![b'a'; 3 * chunk + 17]; fs::write(&source, &bytes).unwrap();
    let source_writer = OpenOptions::new().write(true).open(&source).unwrap();
    let mut reader = open(&source); let destination = root.join("changed.bin"); let mut changed = false;
    let response = reader.export_range(0, bytes.len() as u64, &destination, || {
        if !changed && fs::metadata(&destination).is_ok_and(|m| m.len() >= chunk as u64) {
            changed = true;
            source_writer.write_all_at(b"NEW", chunk as u64 + 7).unwrap();
            source_writer.set_len(bytes.len() as u64 + 1).unwrap();
        }
        false
    }).unwrap();
    let value = receipt(&response, &source, &destination, 0, bytes.len() as u64);
    assert!(changed); assert_eq!(response.exit_code(), EXIT_ERROR);
    assert_eq!(value.get("error").get("code").text(), "OBSERVED_READER_EXPORT_SOURCE_CHANGED");
    assert_eq!(value.get("consistency").text(), "changed-during-read");
    assert_eq!(value.get("observed_length").number(), bytes.len() as u64);
    assert_eq!(value.get("final_observed_length").number(), bytes.len() as u64 + 1);
    assert!(value.get("complete").flag());
    assert_eq!(value.get("effect").text(), "complete-file-and-parent-sync-requested");
    let mut expected = bytes.clone(); expected[chunk + 7..chunk + 10].copy_from_slice(b"NEW");
    assert_eq!(fs::read(destination).unwrap(), expected);
    assert_ne!(value.get("written_sha256").text(), Sha256::digest(&bytes).to_hex(),
        "an old capture digest cannot attest this newly observed sequence");
}

#[test]
fn truncation_retains_only_the_actual_prefix_and_counts_the_terminal_eof_read() {
    let root = directory(); let source = root.join("source");
    let chunk = MAX_OBSERVED_READER_EXPORT_CHUNK_BYTES;
    let bytes = vec![b'x'; 3 * chunk]; fs::write(&source, &bytes).unwrap();
    let source_writer = OpenOptions::new().write(true).open(&source).unwrap();
    let mut reader = open(&source); let destination = root.join("short.bin"); let mut truncated = false;
    let response = reader.export_range(0, bytes.len() as u64, &destination, || {
        if !truncated && fs::metadata(&destination).is_ok_and(|m| m.len() >= chunk as u64) {
            truncated = true; source_writer.set_len(chunk as u64 + 7).unwrap();
        }
        false
    }).unwrap();
    let value = receipt(&response, &source, &destination, 0, bytes.len() as u64);
    assert_eq!(response.exit_code(), EXIT_ERROR); assert!(!value.get("complete").flag());
    assert_eq!(value.get("effect").text(), "destination-created-incomplete");
    assert_eq!(value.get("error").get("code").text(), "OBSERVED_READER_EXPORT_SHORT_READ");
    assert_eq!(value.get("consistency").text(), "short-read");
    assert_eq!(value.get("source_bytes_read").number(), chunk as u64 + 7);
    assert_eq!(value.get("bytes_written").number(), chunk as u64 + 7);
    assert_eq!(value.get("final_observed_length").number(), chunk as u64 + 7);
    assert!(value.get("read_calls").number() >= 3);
    assert_eq!(fs::read(destination).unwrap(), bytes[..chunk + 7]);
}

#[test]
fn empty_ranges_and_nonunicode_destinations_have_exact_receipts_without_source_reads() {
    for bytes in [b"".as_slice(), b"abc".as_slice()] {
        let root = directory(); let source = root.join("source"); fs::write(&source, bytes).unwrap();
        let mut reader = open(&source); let at = bytes.len() as u64;
        let destination = root.join(OsString::from_vec(b"empty-\xff-\n.bin".to_vec()));
        let response = reader.export_range(at, at, &destination, || false).unwrap();
        let value = receipt(&response, &source, &destination, at, at);
        assert_eq!(response.exit_code(), EXIT_OK); assert!(value.get("complete").flag());
        assert_eq!(value.get("source_bytes_read").number(), 0); assert_eq!(value.get("read_calls").number(), 0);
        assert_eq!(value.get("write_calls").number(), 0);
        assert_eq!(value.get("written_sha256").text(), Sha256::digest(b"").to_hex());
    }
}

#[test]
fn missing_parent_has_a_known_none_effect_without_reading_source_payload() {
    let root = directory(); let source = root.join("source"); fs::write(&source, b"data").unwrap();
    let mut reader = open(&source); let destination = root.join("missing").join("range.bin");
    let response = reader.export_range(0, 4, &destination, || false).unwrap();
    let value = receipt(&response, &source, &destination, 0, 4);
    assert_eq!(response.exit_code(), EXIT_ERROR); assert_eq!(value.get("effect").text(), "none");
    assert_eq!(value.get("error").get("code").text(), "OBSERVED_READER_EXPORT_IO");
    assert_eq!(value.get("source_bytes_read").number(), 0); assert!(!destination.exists());
}
