#![deny(unsafe_op_in_unsafe_fn)]

use super::fcb_observed_reader_compare_ranges;
use crate::observed_reader_ffi::{fcb_observed_reader_create, fcb_observed_reader_open,
    fcb_observed_reader_window, fcb_observed_reader_copy, fcb_observed_reader_close};
use crate::reader_ffi::FFI_TEST_LOCK;
use std::{ffi::{c_char, CStr, CString}, fs, path::PathBuf,
    sync::atomic::{AtomicU64, Ordering}, time::{SystemTime, UNIX_EPOCH}};

fn take(pointer: *mut c_char) -> String {
    assert!(!pointer.is_null(), "expected an independently owned bounded receipt");
    let result = unsafe { CStr::from_ptr(pointer) }.to_str().unwrap().to_owned();
    unsafe { crate::fcb_free_string(pointer) };
    result
}
fn fixture() -> ([u64; 2], PathBuf) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!("fcb-observed-comparison-ffi-{}-{}-{}",
        std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos(),
        NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&path).unwrap();
    fs::write(path.join("before.rs"), b"abcXdef\n").unwrap();
    fs::write(path.join("after.rs"), b"abcYdef\n").unwrap();
    let root = CString::new(path.to_str().unwrap()).unwrap();
    let handles = [fcb_observed_reader_create(), fcb_observed_reader_create()];
    for (handle, name) in handles.into_iter().zip([b"before.rs".as_slice(), b"after.rs"]) {
        assert_ne!(handle, 0);
        let hex = CString::new(name.iter().map(|byte| format!("{byte:02x}")).collect::<String>()).unwrap();
        let info = take(unsafe { fcb_observed_reader_open(handle, root.as_ptr(), hex.as_ptr(),
            None, std::ptr::null_mut()) });
        assert!(info.contains("\"status\":\"ok\""), "{info}");
        let page = take(unsafe { fcb_observed_reader_window(handle, 0, 8, 1, None, std::ptr::null_mut()) });
        assert!(page.contains("\"observation\":\"1\""), "{page}");
    }
    (handles, path)
}

#[test]
fn c_observed_comparison_owns_its_receipt_preserves_roles_and_copies_original_bytes() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let ([before, after], path) = fixture();
    fs::write(path.join("before.rs"), b"new unrelated live bytes").unwrap();
    fs::write(path.join("after.rs"), b"more changed bytes").unwrap();
    let pointer = fcb_observed_reader_compare_ranges(before, 1, 0, 8, after, 1, 0, 8,
        1, 512, 64 * 1024 * 1024);
    let copied = take(fcb_observed_reader_copy(before, 1, 0, 8));
    assert!(copied.contains("\"original_hex\":\"616263586465660a\""));
    assert!(copied.contains("\"additional_source_bytes_read\":\"0\""));
    let stale = take(fcb_observed_reader_compare_ranges(before, 1, 0, 8, after, 1, 0, 8,
        1, 512, 64 * 1024 * 1024));
    assert!(stale.contains("COMPARISON_STALE"), "{stale}");
    assert_eq!(fcb_observed_reader_close(before), 1);
    assert_eq!(fcb_observed_reader_close(after), 1);
    let report = take(pointer);
    assert!(report.starts_with(&format!("{{\"schema\":\"fcb.observed-reader/1\",\"status\":\"ok\",\"command\":\"compare-ranges\",\"owner\":\"{before}\"")), "{report}");
    assert!(report.contains("\"comparison_scope\":\"retained-observed-ranges\""));
    assert!(report.contains(&format!("\"before_source\":{{\"owner\":\"{before}\"")));
    assert!(report.contains(&format!("\"after_source\":{{\"owner\":\"{after}\"")));
    assert_eq!(report.matches("\"source_revision\":\"1\"").count(), 2);
    assert_eq!(report.matches("\"observation\":\"1\"").count(), 2);
    assert_eq!(report.matches("\"extent_sha256\":").count(), 2);
    assert!(report.contains("\"whole_file_comparison\":false"));
    assert!(report.contains("\"source_reopened\":false"));
    assert!(report.contains("\"comparison_complete\":true"));
    assert!(report.contains("\"edit_distance\":\"2\""));
    assert!(!report.contains("\"capture_sha256\""));
    assert!(!report.contains("\"original_hex\""), "input payload belongs to frozen original observations");
}

#[test]
fn c_pair_ranges_limits_and_empty_observed_points_have_explicit_outcomes() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let ([before, after], _) = fixture();
    let reversed = take(fcb_observed_reader_compare_ranges(before, 1, 5, 4, after, 1, 0, 8, 1, 512, 1024));
    assert!(reversed.contains("OBSERVED_READER_HANDLE_INVALID_ARGUMENT"));
    let same = take(fcb_observed_reader_compare_ranges(before, 1, 0, 8, before, 1, 0, 8, 1, 512, 1024));
    assert!(same.contains("OBSERVED_READER_HANDLE_INVALID_ARGUMENT"));
    let absent = take(fcb_observed_reader_compare_ranges(before, u64::MAX, 0, 8, after, 1, 0, 8, 1, 512, 1024));
    assert!(absent.contains("OBSERVED_READER_OBSERVATION_UNAVAILABLE"));
    let unknown = take(fcb_observed_reader_compare_ranges(before, 1, 0, 8, 0, 1, 0, 8, 1, 512, 1024));
    assert!(unknown.contains("OBSERVED_READER_HANDLE_UNKNOWN"));
    for (edits, work) in [(513, 1024), (512, 64 * 1024 * 1024 + 1)] {
        let limited = take(fcb_observed_reader_compare_ranges(before, 1, 0, 8, after, 1, 0, 8, 1, edits, work));
        assert!(limited.contains("COMPARISON_LIMIT"), "{limited}");
    }
    let empty = take(fcb_observed_reader_compare_ranges(before, 1, 8, 8, after, 1, 8, 8, 1, 512, 1024));
    assert!(empty.contains("\"comparison_complete\":true"), "{empty}");
    assert!(empty.contains("\"relation\":\"identical\""));
    let hole = take(fcb_observed_reader_compare_ranges(before, 1, 9, 9, after, 1, 8, 8, 2, 512, 1024));
    assert!(hole.contains("OBSERVED_READER_INVALID_RANGE"), "{hole}");
    let partial = take(fcb_observed_reader_compare_ranges(before, 1, 0, 8, after, 1, 0, 8, 2, 0, 0));
    assert!(partial.contains("\"comparison_complete\":false"), "{partial}");
    assert!(partial.contains("\"kind\":\"unresolved\""));
    assert_eq!(fcb_observed_reader_close(before), 1);
    assert_eq!(fcb_observed_reader_close(after), 1);
}
