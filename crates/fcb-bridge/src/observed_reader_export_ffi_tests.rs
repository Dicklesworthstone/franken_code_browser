#![deny(unsafe_op_in_unsafe_fn)]

use super::*;
use crate::observed_reader_ffi::{fcb_observed_reader_create, fcb_observed_reader_open_file,
    fcb_observed_reader_window, fcb_observed_reader_copy, fcb_observed_reader_info,
    fcb_observed_reader_cancel, fcb_observed_reader_close};
use crate::reader_ffi::FFI_TEST_LOCK;
use fcb::store::Sha256;
use std::{ffi::{CStr, CString}, fs::{self, OpenOptions}, os::unix::{ffi::OsStrExt, fs::FileExt},
    path::PathBuf, sync::atomic::{AtomicU64, Ordering}, time::{SystemTime, UNIX_EPOCH}};

fn take(pointer: *mut c_char) -> String {
    assert!(!pointer.is_null(), "entered writer effects require an owned terminal receipt");
    let result = unsafe { CStr::from_ptr(pointer) }.to_str().unwrap().to_owned();
    unsafe { crate::fcb_free_string(pointer) }; result
}
fn directory() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let root = std::env::temp_dir().join(format!("fcb-observed-export-ffi-{}-{}-{}",
        std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos(),
        NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&root).unwrap(); root
}
fn open(path: &Path) -> u64 {
    let hex = CString::new(path.as_os_str().as_bytes().iter()
        .map(|byte| format!("{byte:02x}")).collect::<String>()).unwrap();
    let handle = fcb_observed_reader_create(); assert_ne!(handle, 0);
    let response = take(unsafe { fcb_observed_reader_open_file(handle, hex.as_ptr(), None, std::ptr::null_mut()) });
    assert!(response.contains("\"status\":\"ok\""), "{response}"); handle
}
fn export(handle: u64, start: u64, end: u64, path: &Path,
    poll: Option<SearchCancellationCallback>, context: *mut c_void) -> *mut c_char {
    let destination = CString::new(path.to_str().unwrap()).unwrap();
    unsafe { fcb_observed_reader_export_range_cancelable(handle, start, end,
        destination.as_ptr(), poll, context) }
}

#[test]
fn c_export_streams_fresh_binary_bytes_past_four_gib_and_keeps_old_window_evidence() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let root = directory(); let source = root.join("huge.bin");
    let file = OpenOptions::new().read(true).write(true).create_new(true).open(&source).unwrap();
    let offset = (1u64 << 32) + 123;
    let bytes: Vec<u8> = (0..5 * 64 * 1024 + 31).map(|at| (at % 251) as u8).collect();
    file.set_len(offset + bytes.len() as u64).unwrap();
    file.write_all_at(b"before", offset).unwrap();
    let handle = open(&source);
    let page = take(unsafe { fcb_observed_reader_window(handle, offset, 6, 1, None, std::ptr::null_mut()) });
    assert!(page.contains("\"observation\":\"1\""));
    assert!(page.contains("\"text\":\"before\""));
    file.write_all_at(&bytes, offset).unwrap();
    fs::rename(&source, root.join("moved.bin")).unwrap();
    fs::write(&source, b"replacement pathname is not export authority").unwrap();
    let destination = root.join("selected.bin");
    let start = offset + 1; let end = offset + bytes.len() as u64 - 1;
    let pointer = export(handle, start, end, &destination, None, std::ptr::null_mut());
    let old = take(fcb_observed_reader_copy(handle, 1, offset, offset + 6));
    assert!(old.contains("\"original_hex\":\"6265666f7265\""));
    assert!(old.contains("\"additional_source_bytes_read\":\"0\""));
    assert_eq!(fcb_observed_reader_close(handle), 1);
    let receipt = take(pointer); // The response still owns its bytes after close.
    let expected = &bytes[1..bytes.len() - 1];
    assert_eq!(fs::read(&destination).unwrap(), expected);
    assert!(receipt.contains("\"schema\":\"fcb.observed-reader-export/1\""), "{receipt}");
    assert!(receipt.contains("\"status\":\"ok\""));
    assert!(receipt.contains("\"export_observation\":\"2\""));
    assert!(receipt.contains("\"whole_file_immutable\":false"));
    assert!(receipt.contains("\"source_reopened\":false"));
    assert!(receipt.contains(&format!("\"original_range\":{{\"start\":\"{start}\",\"end\":\"{end}\"}}")));
    assert!(receipt.contains(&format!("\"bytes_written\":\"{}\"", expected.len())));
    assert!(receipt.contains(&format!("\"written_sha256\":\"{}\"", Sha256::digest(expected).to_hex())));
    assert!(!receipt.contains("\"capture_sha256\""));
}

struct Cancel { handle: u64, calls: u64, stop_at: u64, canceled: bool }
unsafe extern "C" fn cancel_at_poll(context: *mut c_void) -> i32 {
    let state = unsafe { &mut *context.cast::<Cancel>() };
    state.calls += 1;
    if state.calls == state.stop_at {
        state.canceled = true;
        let _ = fcb_observed_reader_cancel(state.handle);
        return 1;
    }
    0
}

#[test]
fn c_cancel_callback_and_epoch_preserve_partial_and_complete_write_receipts() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let bytes = vec![b'z'; 5 * 64 * 1024 + 11];
    let root = directory(); let source = root.join("source.bin");
    fs::write(&source, &bytes).unwrap(); let handle = open(&source);
    let mut probe = Cancel { handle, calls: 0, stop_at: 0, canceled: false };
    let completed = take(export(handle, 0, bytes.len() as u64, &root.join("completed.bin"),
        Some(cancel_at_poll), std::ptr::from_mut(&mut probe).cast()));
    assert!(completed.contains("\"status\":\"ok\""));
    assert!(probe.calls > 1);
    let mut saw_no_file = false; let mut saw_partial = false; let mut saw_complete = false;
    // Exercise every actual cooperative boundary without assuming a particular
    // number/order of gates. The foreign poll itself does no filesystem work.
    for stop_at in 1..=probe.calls {
        let destination = root.join(format!("interrupted-{stop_at}.bin"));
        let mut state = Cancel { handle, calls: 0, stop_at, canceled: false };
        let context = std::ptr::from_mut(&mut state).cast();
        let receipt = take(export(handle, 0, bytes.len() as u64, &destination,
            Some(cancel_at_poll), context));
        assert!(state.canceled);
        if destination.exists() {
            assert!(receipt.contains("\"schema\":\"fcb.observed-reader-export/1\""), "{receipt}");
            assert!(receipt.contains("OBSERVED_READER_EXPORT_CANCELED"), "{receipt}");
            let written = fs::read(&destination).unwrap();
            assert!(written.len() <= bytes.len());
            assert_eq!(written, bytes[..written.len()]);
            assert!(receipt.contains(&format!("\"bytes_written\":\"{}\"", written.len())));
            assert!(receipt.contains(&format!("\"written_sha256\":\"{}\"", Sha256::digest(&written).to_hex())));
            if written.len() == bytes.len() {
                saw_complete = true;
                assert!(receipt.contains("\"complete\":true"));
                assert!(!receipt.contains("\"effect\":\"destination-created-incomplete\""));
            } else {
                saw_partial = true;
                assert!(receipt.contains("\"complete\":false"));
                assert!(receipt.contains("\"effect\":\"destination-created-incomplete\""));
            }
        } else {
            saw_no_file = true;
            assert!(receipt.contains("\"status\":\"error\""));
            assert!(receipt.contains("CANCELED"));
        }
        assert!(take(fcb_observed_reader_info(handle)).contains("\"status\":\"ok\""));
    }
    assert!(saw_no_file && saw_partial && saw_complete,
        "cancel coverage must include no effect, partial writes and all bytes written");
    assert_eq!(fcb_observed_reader_close(handle), 1);
}

#[test]
fn c_export_rejects_bad_arguments_and_preserves_existing_destinations() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let root = directory(); let source = root.join("source.bin"); fs::write(&source, b"abc").unwrap();
    let handle = open(&source); let destination = root.join("new.bin");
    for (start, end) in [(2, 1), (0, 4), (0, u64::MAX)] {
        let response = take(export(handle, start, end, &destination, None, std::ptr::null_mut()));
        assert!(response.contains("\"schema\":\"fcb.observed-reader/1\""));
        assert!(response.contains("\"status\":\"error\""));
        assert!(!destination.exists());
    }
    let null = take(unsafe { fcb_observed_reader_export_range_cancelable(handle, 0, 3,
        std::ptr::null(), None, std::ptr::null_mut()) });
    assert!(null.contains("OBSERVED_READER_HANDLE_INVALID_ARGUMENT"));
    for invalid in [CString::new(vec![0xff]).unwrap(), CString::new("x".repeat(MAX_PATH_BYTES + 1)).unwrap()] {
        let response = take(unsafe { fcb_observed_reader_export_range_cancelable(handle, 0, 3,
            invalid.as_ptr(), None, std::ptr::null_mut()) });
        assert!(response.contains("OBSERVED_READER_HANDLE_INVALID_ARGUMENT"));
    }
    assert!(!destination.exists());
    fs::write(&destination, b"earlier export").unwrap();
    let response = take(export(handle, 0, 3, &destination, None, std::ptr::null_mut()));
    assert!(response.contains("OBSERVED_READER_EXPORT_DESTINATION_EXISTS"));
    assert!(response.contains("\"effect\":\"none\""));
    assert!(response.contains("\"written_sha256\":null"));
    assert_eq!(fs::read(&destination).unwrap(), b"earlier export");
    assert_eq!(fcb_observed_reader_close(handle), 1);
    let absent = root.join("closed.bin");
    assert!(take(export(handle, 0, 3, &absent, None, std::ptr::null_mut()))
        .contains("OBSERVED_READER_HANDLE_UNKNOWN"));
    assert!(!absent.exists());
}

#[test]
fn c_export_signature_matches_its_bounded_effect_preserving_header() {
    let _: unsafe extern "C" fn(u64, u64, u64, *const c_char,
        Option<SearchCancellationCallback>, *mut c_void) -> *mut c_char =
        fcb_observed_reader_export_range_cancelable;
    let header = include_str!("../include/fcb_observed_reader.h");
    assert_eq!(header.matches("char *fcb_observed_reader_export_range_cancelable(").count(), 1);
    assert!(header.contains("ALWAYS deliver the terminal receipt"));
}
