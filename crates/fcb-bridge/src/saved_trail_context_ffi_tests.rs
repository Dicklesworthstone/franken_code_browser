#![deny(unsafe_op_in_unsafe_fn)]

use super::*;
use super::super::{fcb_saved_create, fcb_saved_open, fcb_saved_info, fcb_saved_close};
use super::super::trail_write::fcb_saved_trail_write_receipt;
use std::{ffi::{CStr, CString}, path::PathBuf};
use fcb::{ArenaOwnerId, ByteLength};
use fcb::search::{ResourceAllocationId, ResourceBudget,
    snapshot::{SnapshotBytes, SnapshotData, SnapshotEntry}, trail::TrailView};

const SOURCE: &[u8] = b"fn alpha() {}\nfn beta() {}\n";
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
fn fixture() -> (PathBuf, CString) {
    let root = std::env::temp_dir().join(format!("fcb-saved-trail-context-c-{}-{}", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir_all(&root).unwrap();
    let owner = ArenaOwnerId::new(9122).unwrap();
    let budget = ResourceBudget::new(owner, ByteLength::new(64 * 1024 * 1024)).unwrap();
    let bytes = SnapshotBytes::encode(owner, true, "context-c", &[SnapshotEntry {
        path: b"raw-\xff.rs", observed_bytes: SOURCE.len() as u64, data: SnapshotData::Captured(SOURCE) }],
        Default::default(), &budget, ResourceAllocationId::new(1).unwrap(), || false).unwrap();
    let archive = root.join("saved.fcbs"); std::fs::write(&archive, bytes.bytes()).unwrap();
    (root, path_text(&archive))
}
fn prepare(saved: u64, generation: u64, reference_bytes: u64) -> String {
    take(fcb_saved_trail_context_prepare(saved, generation, 0, 3, 8, 16,
        32 * 1024 * 1024, reference_bytes))
}
fn write(saved: u64, operation: u64, generation: u64, mask: u64, destination: &Path) -> String {
    let title = "Reviewed\0context 雪"; let note = "Exact\0choice\r\n";
    take(unsafe { fcb_saved_trail_context_write(saved, operation, generation, mask,
        0, c"".as_ptr(), title.as_ptr(), title.len() as u64, note.as_ptr(), note.len() as u64,
        path_text(destination).as_ptr()) })
}

#[test]
fn actual_c_reviewed_batch_preserves_raw_path_text_and_original_descriptor() {
    let _guard = crate::reader_ffi::FFI_TEST_LOCK.lock().unwrap();
    let _: extern "C" fn(u64, u64, u64, u64, u64, u64, u64, u64) -> *mut c_char =
        fcb_saved_trail_context_prepare;
    let _: unsafe extern "C" fn(u64, u64, u64, u64, u64, *const c_char,
        *const u8, u64, *const u8, u64, *const c_char) -> *mut c_char = fcb_saved_trail_context_write;
    let header = include_str!("../include/fcb_saved_repository.h");
    for name in ["prepare", "prepare_cancelable", "page", "write", "write_cancelable"] {
        assert_eq!(header.matches(&format!("fcb_saved_trail_context_{name}(")).count(), 1);
    }
    let (root, archive) = fixture(); let saved = fcb_saved_create();
    assert_ne!(saved, 0); take(unsafe { fcb_saved_open(saved, archive.as_ptr()) });
    let review = prepare(saved, 11, 256 * 1024);
    assert!(review.contains("\"status\":\"ok\""), "{review}");
    assert!(review.contains("heuristic-outline-candidate"));
    let before = count(&take(fcb_saved_info(saved)), "member_bytes_read");
    let recovered = take(fcb_saved_trail_context_page(saved, 11));
    assert_eq!(value(&recovered, "source_digest"), value(&review, "source_digest"));
    assert_eq!(count(&take(fcb_saved_info(saved)), "member_bytes_read"), before);
    std::fs::rename(root.join("saved.fcbs"), root.join("held.fcbs")).unwrap();
    std::fs::write(root.join("saved.fcbs"), b"not the opened archive").unwrap();
    let destination = root.join("reviewed.fcbt");
    let response = write(saved, 41, 11, 7, &destination);
    assert!(response.contains("\"status\":\"ok\""), "{response}");
    let bytes = std::fs::read(&destination).unwrap();
    let trail = TrailView::open(&bytes, || false).unwrap();
    assert_eq!(trail.len(), 3);
    assert_eq!(trail.title(), "Reviewed\0context 雪");
    assert_eq!(trail.entry(0).unwrap().range, ByteRange::new(ByteOffset::new(3), ByteOffset::new(8)).unwrap());
    assert_eq!(trail.entry(0).unwrap().rationale, "Exact\0choice\r\n");
    for entry in trail.entries() {
        let entry = entry.unwrap(); assert_eq!(entry.path, b"raw-\xff.rs");
        assert_eq!(entry.source.to_hex(), value(&review, "source_digest"));
        assert_eq!(entry.source_length, SOURCE.len() as u64);
    }
    assert_eq!(take(fcb_saved_trail_write_receipt(saved, 41)), response);
    assert_eq!(count(&take(fcb_saved_info(saved)), "member_bytes_read"), before + SOURCE.len() as u64);
    assert_eq!(fcb_saved_close(saved), 1);
}

#[test]
fn actual_c_context_rejects_bad_framing_before_write_admission() {
    let _guard = crate::reader_ffi::FFI_TEST_LOCK.lock().unwrap();
    let (root, archive) = fixture(); let saved = fcb_saved_create();
    take(unsafe { fcb_saved_open(saved, archive.as_ptr()) }); prepare(saved, 1, 1024);
    let destination = root.join("not-created.fcbt"); let target = path_text(&destination);
    let title = b"T"; let invalid = [0xff];
    for (pointer, length) in [(std::ptr::null(), 1), (title.as_ptr(), 257),
        (title.as_ptr(), u64::MAX), (invalid.as_ptr(), 1)] {
        let response = take(unsafe { fcb_saved_trail_context_write(saved, 1, 1, 1,
            0, c"".as_ptr(), pointer, length, std::ptr::null(), 0, target.as_ptr()) });
        assert!(response.contains("INVALID_ARGUMENT"));
    }
    for (parent, digest) in [(0, c"unexpected"), (1, c"")] {
        let response = take(unsafe { fcb_saved_trail_context_write(saved, 1, 1, 1,
            parent, digest.as_ptr(), std::ptr::null(), 0, std::ptr::null(), 0, target.as_ptr()) });
        assert!(response.contains("INVALID_ARGUMENT"));
    }
    assert!(!destination.exists());
    assert_eq!(count(&take(fcb_saved_info(saved)), "last_trail_write_attempt"), 0);
    let response = take(fcb_saved_trail_context_prepare(saved, 2, 0, 8, 3, 16, 1024, 1024));
    assert!(response.contains("INVALID_ARGUMENT"));
    assert_eq!(count(&take(fcb_saved_info(saved)), "last_trail_context_attempt"), 1);
    assert_eq!(fcb_saved_close(saved), 1);
}

unsafe extern "C" fn stop(_: *mut c_void) -> i32 { 1 }
#[test]
fn actual_c_canceled_replacement_preserves_review_and_stale_or_foreign_review_cannot_write() {
    let _guard = crate::reader_ffi::FFI_TEST_LOCK.lock().unwrap();
    let (root, archive) = fixture(); let saved = fcb_saved_create();
    take(unsafe { fcb_saved_open(saved, archive.as_ptr()) }); prepare(saved, 1, 1024);
    let response = take(unsafe { fcb_saved_trail_context_prepare_cancelable(saved, 2, 0, 3, 8,
        16, 1024, 1024, Some(stop), std::ptr::null_mut()) });
    assert!(response.contains("CANCELED"));
    let info = take(fcb_saved_info(saved));
    assert_eq!(count(&info, "accepted_trail_context_generation"), 1);
    assert!(take(fcb_saved_trail_context_page(saved, 1)).contains("\"status\":\"ok\""));
    prepare(saved, 3, 1024);
    let stale = root.join("stale.fcbt"); let foreign = root.join("foreign.fcbt");
    assert!(write(saved, 1, 1, 1, &stale).contains("\"status\":\"error\""));
    let other = fcb_saved_create(); take(unsafe { fcb_saved_open(other, archive.as_ptr()) });
    assert!(write(other, 1, 3, 1, &foreign).contains("\"status\":\"error\""));
    assert!(!stale.exists()); assert!(!foreign.exists());
    assert!(write(saved, 2, 3, 1, &root.join("current.fcbt")).contains("\"status\":\"ok\""));
    assert_eq!(fcb_saved_close(other), 1); assert_eq!(fcb_saved_close(saved), 1);
}

#[test]
fn actual_c_review_budget_and_unknown_mask_refuse_without_silently_dropping_visits() {
    let _guard = crate::reader_ffi::FFI_TEST_LOCK.lock().unwrap();
    let (root, archive) = fixture(); let saved = fcb_saved_create();
    take(unsafe { fcb_saved_open(saved, archive.as_ptr()) }); prepare(saved, 1, 5);
    let before = count(&take(fcb_saved_info(saved)), "member_bytes_read");
    for (operation, mask) in [(1, 0), (2, 2), (3, 1 << 32), (4, 3)] {
        let path = root.join(format!("refused-{operation}.fcbt"));
        assert!(write(saved, operation, 1, mask, &path).contains("\"status\":\"error\""));
        assert!(!path.exists());
    }
    assert_eq!(count(&take(fcb_saved_info(saved)), "member_bytes_read"), before);
    let path = root.join("selected-only.fcbt");
    assert!(write(saved, 5, 1, 1, &path).contains("\"status\":\"ok\""));
    let bytes = std::fs::read(&path).unwrap(); let trail = TrailView::open(&bytes, || false).unwrap();
    assert_eq!(trail.len(), 1); assert_eq!(trail.reference_bytes(), 5);
    assert_eq!(fcb_saved_close(saved), 1);
}

unsafe extern "C" fn cancel_when_created(context: *mut c_void) -> i32 {
    i32::from(unsafe { &*context.cast::<PathBuf>() }.exists())
}
#[test]
fn actual_c_canceled_publication_retains_effect_and_never_replays() {
    let _guard = crate::reader_ffi::FFI_TEST_LOCK.lock().unwrap();
    let (root, archive) = fixture(); let saved = fcb_saved_create();
    take(unsafe { fcb_saved_open(saved, archive.as_ptr()) }); prepare(saved, 1, 1024);
    let mut path = root.join("canceled.fcbt"); let target = path_text(&path);
    let response = take(unsafe { fcb_saved_trail_context_write_cancelable(saved, 1, 1, 7,
        0, c"".as_ptr(), std::ptr::null(), 0, std::ptr::null(), 0, target.as_ptr(),
        Some(cancel_when_created), (&mut path as *mut PathBuf).cast()) });
    assert!(path.exists()); assert!(response.contains("CANCELED"));
    assert_ne!(value(&response, "effect"), "none");
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(take(fcb_saved_trail_write_receipt(saved, 1)), response);
    assert!(write(saved, 1, 1, 7, &path).contains("STALE_WRITE"));
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    assert_eq!(fcb_saved_close(saved), 1);
}
