#![deny(unsafe_op_in_unsafe_fn)]

use super::*;
use super::super::{fcb_saved_create, fcb_saved_open, fcb_saved_info, fcb_saved_close,
    fcb_saved_search, fcb_saved_results, fcb_saved_open_hit_reader, fcb_saved_open_member_reader};
use crate::reader_ffi::{fcb_reader_create, fcb_reader_window, fcb_reader_close};
use std::{ffi::{CStr, CString}, path::{Path, PathBuf}};
use fcb::{ArenaOwnerId, ByteLength};
use fcb::search::{ResourceAllocationId, ResourceBudget,
    snapshot::{SnapshotBytes, SnapshotData, SnapshotEntry}};

fn take(pointer: *mut c_char) -> String {
    assert!(!pointer.is_null(), "expected an owned response");
    let text = unsafe { CStr::from_ptr(pointer) }.to_str().unwrap().to_owned();
    unsafe { crate::fcb_free_string(pointer) }; text
}
fn value<'a>(text: &'a str, key: &str) -> &'a str {
    text.split(&format!("\"{key}\":\"")).nth(1).unwrap().split('"').next().unwrap()
}
fn count(text: &str, key: &str) -> u64 { value(text, key).parse().unwrap() }
fn path_text(path: &Path) -> CString { CString::new(path.to_str().unwrap()).unwrap() }
fn fixture() -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("fcb-saved-catalog-c-{}-{}", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir_all(&root).unwrap();
    let owner = ArenaOwnerId::new(9026).unwrap();
    let budget = ResourceBudget::new(owner, ByteLength::new(64 * 1024 * 1024)).unwrap();
    let source = b"old needle needle\n";
    let mut utf16 = vec![0xff, 0xfe];
    for unit in "needle Ω\n".encode_utf16() { utf16.extend_from_slice(&unit.to_le_bytes()); }
    let entries = [
        SnapshotEntry { path: b"a.rs", observed_bytes: source.len() as u64, data: SnapshotData::Captured(source) },
        SnapshotEntry { path: b"wide.txt", observed_bytes: utf16.len() as u64, data: SnapshotData::Captured(&utf16) },
    ];
    let bytes = SnapshotBytes::encode(owner, true, "saved-catalog-c", &entries,
        Default::default(), &budget, ResourceAllocationId::new(1).unwrap(), || false).unwrap();
    let path = root.join("saved-e\u{301}.fcbs");
    std::fs::write(&path, bytes.bytes()).unwrap();
    (root, path)
}
fn ordinary(handle: u64, path: &Path) -> String {
    take(unsafe { fcb_saved_open(handle, path_text(path).as_ptr()) })
}
fn write(handle: u64, operation: u64, path: &Path) -> String {
    take(unsafe { fcb_saved_write_catalog(handle, operation, path_text(path).as_ptr()) })
}
fn pinned(handle: u64, archive: &Path, catalog: &Path, pin: &str) -> String {
    take(unsafe { fcb_saved_open_with_catalog(handle, path_text(archive).as_ptr(),
        path_text(catalog).as_ptr(), CString::new(pin).unwrap().as_ptr()) })
}
fn search(handle: u64, generation: u64) -> String {
    take(unsafe { fcb_saved_search(handle, generation, CString::new("needle").unwrap().as_ptr(), 32) })
}

#[test]
fn actual_c_catalog_roundtrip_preserves_query_and_opens_exact_independent_reader() {
    let _guard = crate::reader_ffi::FFI_TEST_LOCK.lock().unwrap();
    let _: unsafe extern "C" fn(u64, *const c_char, *const c_char, *const c_char) -> *mut c_char =
        fcb_saved_open_with_catalog;
    let _: unsafe extern "C" fn(u64, *const c_char, *const c_char, *const c_char,
        Option<crate::SearchCancellationCallback>, *mut c_void) -> *mut c_char = fcb_saved_open_with_catalog_cancelable;
    let _: unsafe extern "C" fn(u64, u64, *const c_char) -> *mut c_char = fcb_saved_write_catalog;
    let _: unsafe extern "C" fn(u64, u64, *const c_char, Option<crate::SearchCancellationCallback>,
        *mut c_void) -> *mut c_char = fcb_saved_write_catalog_cancelable;
    let _: extern "C" fn(u64, u64) -> *mut c_char = fcb_saved_catalog_receipt;
    let header = include_str!("../include/fcb_saved_repository.h");
    for name in ["open_with_catalog", "open_with_catalog_cancelable", "write_catalog",
        "write_catalog_cancelable", "catalog_receipt"] {
        assert_eq!(header.matches(&format!("fcb_saved_{name}(")).count(), 1);
    }

    let (root, archive) = fixture();
    let full = fcb_saved_create(); assert_ne!(full, 0);
    let opened = ordinary(full, &archive);
    assert!(opened.contains("\"archive_open_validation\":\"full-archive\""));
    assert!(opened.contains("\"can_write_catalog\":true"));
    assert_eq!(count(&search(full, 1), "retained_hits"), 3);
    let held = root.join("retained.fcbs");
    std::fs::rename(&archive, &held).unwrap();
    let catalog = root.join("opening-e\u{301}.fcbc");
    let written = write(full, 1, &catalog);
    assert!(written.contains("\"status\":\"ok\""));
    assert!(written.contains("\"catalog_pin_scope\":\"full-artifact-sha256\""));
    assert!(written.contains("\"archive_path_reopened\":false"));
    assert!(written.contains("\"source_payload_in_catalog\":false"));
    assert!(written.contains("\"open_eligible\":true"));
    assert_eq!(count(&written, "catalog_bytes"), std::fs::metadata(&catalog).unwrap().len());
    assert_eq!(count(&written, "bytes_written"), count(&written, "catalog_bytes"));
    assert_eq!(count(&written, "member_bytes_read"), 0);
    assert_eq!(count(&written, "member_read_calls"), 0);
    assert_eq!(count(&take(fcb_saved_info(full)), "accepted_query_generation"), 1);
    assert_eq!(count(&take(fcb_saved_results(full, 1, 0, 32)), "retained_hits"), 3);
    let pin = value(&written, "catalog_digest"); assert_eq!(pin.len(), 64);
    let replay = fcb_saved_catalog_receipt(full, 1);

    let selective = fcb_saved_create(); assert_ne!(selective, 0);
    let opened = pinned(selective, &held, &catalog, pin);
    assert!(opened.contains("\"status\":\"ok\""));
    assert!(opened.contains("\"archive_open_validation\":\"trusted-catalog-and-boundaries\""));
    assert!(opened.contains("\"archive_body_verified_on_open\":false"));
    assert!(opened.contains("\"member_verification\":\"digest-before-publication\""));
    assert!(opened.contains("\"can_write_catalog\":false"));
    assert_eq!(value(&opened, "catalog_digest"), pin);
    assert_eq!(count(&opened, "initial_archive_bytes_read"), 56);
    assert_eq!(count(&opened, "catalog_bytes_read"), std::fs::metadata(&catalog).unwrap().len());
    assert!(count(&opened, "catalog_read_calls") >= 2);
    assert_eq!(count(&opened, "member_bytes_read"), 0);
    assert_eq!(count(&search(selective, 1), "retained_hits"), 3);
    let reader = fcb_reader_create(); assert_ne!(reader, 0);
    assert!(take(fcb_saved_open_hit_reader(selective, reader, 1, 1)).contains("\"status\":\"ok\""));
    let refusal_path = root.join("not-reminted.fcbc");
    let refused = write(selective, 1, &refusal_path);
    assert!(refused.contains("CATALOG_FULL_VALIDATION_REQUIRED"));
    assert!(refused.contains("\"effect\":\"none\""));
    assert!(!refusal_path.exists());
    assert_eq!(take(fcb_saved_catalog_receipt(selective, 1)), refused);
    assert_eq!(count(&take(fcb_saved_results(selective, 1, 0, 32)), "retained_hits"), 3);
    assert_eq!(fcb_saved_close(full), 1); assert_eq!(fcb_saved_close(selective), 1);
    assert_eq!(take(replay), written);
    assert!(take(fcb_reader_window(reader, 0, 64)).contains("old needle needle"));
    assert_eq!(fcb_reader_close(reader), 1);
}

unsafe extern "C" fn cancel_immediately(_: *mut c_void) -> i32 { 1 }

#[test]
fn actual_c_catalog_rejects_bad_trust_and_checks_selected_bytes_after_selective_open() {
    let _guard = crate::reader_ffi::FFI_TEST_LOCK.lock().unwrap();
    let (root, archive) = fixture(); let full = fcb_saved_create();
    ordinary(full, &archive);
    let catalog = root.join("trusted.fcbc"); let written = write(full, 1, &catalog);
    let pin = value(&written, "catalog_digest");
    let candidate = fcb_saved_create();
    // A missing archive must not mask an invalid catalog pin: trust is checked first.
    let bad = pinned(candidate, &root.join("absent.fcbs"), &catalog, &"0".repeat(64));
    assert!(bad.contains("CATALOG_PIN_MISMATCH"));
    assert!(take(fcb_saved_info(candidate)).contains("SAVED_HANDLE_NOT_OPEN"));
    assert!(pinned(candidate, &archive, &catalog, "invalid").contains("SAVED_HANDLE_INVALID_ARGUMENT"));
    let canceled = take(unsafe { fcb_saved_open_with_catalog_cancelable(candidate,
        path_text(&archive).as_ptr(), path_text(&catalog).as_ptr(), CString::new(pin).unwrap().as_ptr(),
        Some(cancel_immediately), std::ptr::null_mut()) });
    assert!(canceled.contains("CANCELED"));
    assert!(take(fcb_saved_info(candidate)).contains("SAVED_HANDLE_NOT_OPEN"));

    let mut bytes = std::fs::read(&archive).unwrap();
    let source = b"old needle needle\n";
    let at = bytes.windows(source.len()).position(|part| part == source).unwrap();
    bytes[at] ^= 1;
    std::fs::write(&archive, bytes).unwrap(); // same framing/footer, damaged unselected body
    let opened = pinned(candidate, &archive, &catalog, pin);
    assert!(opened.contains("\"status\":\"ok\""));
    assert_eq!(count(&opened, "initial_archive_bytes_read"), 56);
    let damaged = fcb_reader_create();
    assert!(take(fcb_saved_open_member_reader(candidate, damaged, 0)).contains("SNAPSHOT_MEMBER_CHANGED"));
    assert_eq!(fcb_reader_close(damaged), 1);
    let intact = fcb_reader_create();
    assert!(take(fcb_saved_open_member_reader(candidate, intact, 1)).contains("\"status\":\"ok\""));
    assert!(take(fcb_reader_window(intact, 0, 64)).contains("needle"));
    let full_check = fcb_saved_create();
    assert!(ordinary(full_check, &archive).contains("\"status\":\"error\""));
    assert!(take(fcb_saved_info(full_check)).contains("SAVED_HANDLE_NOT_OPEN"));
    assert_eq!(fcb_saved_close(full_check), 1); assert_eq!(fcb_saved_close(candidate), 1);
    assert_eq!(fcb_saved_close(full), 1); assert_eq!(fcb_reader_close(intact), 1);
}

unsafe extern "C" fn cancel_after_create(context: *mut c_void) -> i32 {
    let path = unsafe { &*(context.cast::<PathBuf>()) };
    if path.exists() { 1 } else { 0 }
}

#[test]
fn actual_c_catalog_publication_preserves_existing_files_and_canceled_write_receipts() {
    let _guard = crate::reader_ffi::FFI_TEST_LOCK.lock().unwrap();
    let (root, archive) = fixture(); let saved = fcb_saved_create();
    ordinary(saved, &archive); search(saved, 1);
    let existing = root.join("existing.fcbc"); std::fs::write(&existing, b"user-owned file").unwrap();
    let refused = write(saved, 1, &existing);
    assert!(refused.contains("SAVED_CATALOG_DESTINATION_EXISTS"));
    assert!(refused.contains("\"effect\":\"none\""));
    assert_eq!(std::fs::read(&existing).unwrap(), b"user-owned file");
    let stale = root.join("stale.fcbc");
    assert!(write(saved, 1, &stale).contains("STALE")); assert!(!stale.exists());
    let mut destination = root.join("canceled.fcbc");
    let response = take(unsafe { fcb_saved_write_catalog_cancelable(saved, 2,
        path_text(&destination).as_ptr(), Some(cancel_after_create),
        (&mut destination as *mut PathBuf).cast::<c_void>()) });
    assert!(response.contains("SAVED_CATALOG_WRITE_CANCELED"));
    assert!(response.contains("\"effect\":\"destination-created-incomplete\""));
    assert!(response.contains("\"open_eligible\":false"));
    assert_eq!(count(&response, "bytes_written"), 0);
    assert_eq!(std::fs::metadata(&destination).unwrap().len(), 0);
    std::fs::write(&destination, b"external change after cancellation").unwrap();
    assert_eq!(take(fcb_saved_catalog_receipt(saved, 2)), response);
    assert_eq!(std::fs::read(&destination).unwrap(), b"external change after cancellation");
    assert_eq!(count(&take(fcb_saved_results(saved, 1, 0, 32)), "retained_hits"), 3);
    assert_eq!(fcb_saved_close(saved), 1);
}
