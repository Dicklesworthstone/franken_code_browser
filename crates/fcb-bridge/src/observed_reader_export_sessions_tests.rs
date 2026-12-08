#![forbid(unsafe_code)]

use super::*;
use fcb::store::Sha256;
use std::{fs, path::PathBuf, time::{SystemTime, UNIX_EPOCH}};

fn directory() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!("fcb-observed-export-registry-{}-{}-{}",
        std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos(),
        NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&path).unwrap(); path
}
fn open(readers: &ObservedReaderSessions, bytes: &[u8]) -> (u64, PathBuf) {
    let root = directory();
    fs::write(root.join("source.bin"), bytes).unwrap();
    let handle = readers.create().unwrap();
    readers.open_file(handle, &root.join("source.bin"), || false).unwrap();
    (handle, root)
}
fn assert_prefix(response: &HostResponse, written: &[u8], original: &[u8]) {
    assert_eq!(written, &original[..written.len()]);
    assert!(response.as_str().contains("\"schema\":\"fcb.observed-reader-export/1\""),
        "{}", response.as_str());
    assert!(response.as_str().contains(&format!("\"bytes_written\":\"{}\"", written.len())));
    assert!(response.as_str().contains(&format!("\"written_sha256\":\"{}\"",
        Sha256::digest(written).to_hex())));
}

#[test]
fn cancellation_epoch_preserves_written_prefix_receipt_and_accepted_reader_state() {
    let readers = ObservedReaderSessions::new();
    let bytes = vec![b'x'; 5 * 64 * 1024 + 17];
    let (handle, root) = open(&readers, &bytes);
    readers.execute(handle, Command::Window { offset: 0, bytes: 8,
        encoding: ObservedReaderEncoding::Utf8 }, || false).unwrap();
    readers.execute(handle, Command::Find { generation: 9, needle: "absent",
        encoding: ObservedReaderEncoding::Utf8, max_matches: 1,
        max_scan_bytes: bytes.len() as u64 }, || false).unwrap();
    let destination = root.join("interrupted.bin"); let mut revoked = false;
    let response = readers.export_range(handle, 0, bytes.len() as u64, &destination, || {
        if !revoked && fs::metadata(&destination).is_ok_and(|m| m.len() >= 64 * 1024) {
            revoked = true; readers.cancel(handle).unwrap();
        }
        false // The epoch change, rather than this flag, cancels the writer.
    }).unwrap();
    assert!(revoked);
    let written = fs::read(&destination).unwrap();
    assert!(!written.is_empty() && written.len() < bytes.len());
    assert_prefix(&response, &written, &bytes);
    assert!(response.as_str().contains("OBSERVED_READER_EXPORT_CANCELED"));
    assert!(response.as_str().contains("\"effect\":\"destination-created-incomplete\""));
    assert!(response.as_str().contains("\"complete\":false"));
    let info = readers.execute(handle, Command::Info, || false).unwrap();
    assert!(info.as_str().contains("\"accepted_search_generation\":\"9\""));
    assert!(info.as_str().contains("\"retained_observations\":[\"1\"]"));
    let old = readers.execute(handle, Command::Copy { observation: 1, start: 0, end: 4 }, || false).unwrap();
    assert!(old.as_str().contains("\"original_hex\":\"78787878\""));
    assert!(old.as_str().contains("\"additional_source_bytes_read\":\"0\""));
    readers.close(handle).unwrap();
}

#[test]
fn close_during_export_retires_authority_but_keeps_receipt_source_and_permit_until_drain() {
    let readers = ObservedReaderSessions::new();
    let bytes = vec![b'y'; 5 * 64 * 1024 + 1];
    let (handle, root) = open(&readers, &bytes);
    let (neighbor, _) = open(&readers, b"neighbor");
    let reserved: Vec<_> = (0..MAX_SESSIONS - 2).map(|_| readers.create().unwrap()).collect();
    let destination = root.join("closed.bin"); let mut closed = false;
    let response = readers.export_range(handle, 0, bytes.len() as u64, &destination, || {
        if !closed && fs::metadata(&destination).is_ok_and(|m| m.len() >= 64 * 1024) {
            closed = true; readers.close(handle).unwrap();
            assert_eq!(readers.live.load(Ordering::Acquire), MAX_SESSIONS);
            assert_eq!(readers.create().err(), Some(AccessError::Capacity));
            assert_eq!(readers.execute(handle, Command::Info, || false).err(), Some(AccessError::Unknown));
        }
        false
    }).unwrap();
    assert!(closed);
    assert!(response.as_str().contains("OBSERVED_READER_EXPORT_CANCELED"));
    let written = fs::read(&destination).unwrap();
    assert!(written.len() >= 64 * 1024 && written.len() < bytes.len());
    assert_prefix(&response, &written, &bytes);
    assert_eq!(readers.live.load(Ordering::Acquire), MAX_SESSIONS - 1);
    let replacement = readers.create().unwrap(); assert_ne!(replacement, handle);
    let intact = readers.execute(neighbor, Command::Window { offset: 0, bytes: 8,
        encoding: ObservedReaderEncoding::Utf8 }, || false).unwrap();
    assert!(intact.as_str().contains("\"text\":\"neighbor\""));
    readers.close(replacement).unwrap(); readers.close(neighbor).unwrap();
    for handle in reserved { readers.close(handle).unwrap(); }
}

#[test]
fn cancel_after_last_write_preserves_complete_effect_and_exact_digest() {
    let readers = ObservedReaderSessions::new();
    let bytes = b"\xff\xfeA\0\r\0\n\0\x3e\xd8\x80\xdd\xff";
    let (handle, root) = open(&readers, bytes);
    let destination = root.join("complete.bin"); let mut revoked = false;
    let response = readers.export_range(handle, 0, bytes.len() as u64, &destination, || {
        if !revoked && fs::metadata(&destination).is_ok_and(|m| m.len() == bytes.len() as u64) {
            revoked = true; readers.cancel(handle).unwrap(); return true;
        }
        false
    }).unwrap();
    assert!(revoked);
    assert_prefix(&response, &fs::read(&destination).unwrap(), bytes);
    assert!(response.as_str().contains("\"complete\":true"), "{}", response.as_str());
    assert!(response.as_str().contains("\"effect\":\"complete-file-sync-unconfirmed\""));
    assert!(response.as_str().contains("OBSERVED_READER_EXPORT_CANCELED"));
    readers.close(handle).unwrap();
}

#[test]
fn foreign_unopened_busy_and_retired_handles_cannot_create_an_export() {
    let readers = ObservedReaderSessions::new();
    let root = directory(); let denied = root.join("denied.bin");
    let unopened = readers.create().unwrap();
    assert_eq!(readers.export_range(unopened, 0, 0, &denied, || false).err(), Some(AccessError::NotOpen));
    readers.close(unopened).unwrap();
    let (handle, _) = open(&readers, b"current source");
    let foreign = ObservedReaderSessions::new();
    assert_eq!(foreign.export_range(handle, 0, 3, &denied, || false).err(), Some(AccessError::Unknown));
    let destination = root.join("accepted.bin"); let mut probed = false;
    let response = readers.export_range(handle, 0, 3, &destination, || {
        if !probed {
            probed = true;
            assert_eq!(readers.export_range(handle, 0, 3, &denied, || false).err(), Some(AccessError::Busy));
        }
        false
    }).unwrap();
    assert!(probed); assert!(response.as_str().contains("\"status\":\"ok\""));
    assert_eq!(fs::read(&destination).unwrap(), b"cur");
    assert!(!denied.exists());
    readers.close(handle).unwrap();
    assert_eq!(readers.export_range(handle, 0, 3, &denied, || false).err(), Some(AccessError::Unknown));
    assert!(!denied.exists());
}
