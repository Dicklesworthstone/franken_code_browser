use super::*;
use std::ffi::{CString, CStr};
use crate::reader_ffi::{fcb_reader_create, fcb_reader_close, supplied::fcb_reader_open_bytes, FFI_TEST_LOCK};

fn take(pointer: *mut c_char) -> String {
    assert!(!pointer.is_null());
    let result = unsafe { CStr::from_ptr(pointer) }.to_str().unwrap().to_owned();
    unsafe { crate::fcb_free_string(pointer) };
    result
}

#[test]
fn exported_pair_api_preserves_both_roles_and_refuses_stale_or_invalid_calls() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let before = fcb_reader_create(); let after = fcb_reader_create();
    assert_ne!(before, 0); assert_ne!(after, 0);
    let label = CString::new("retained.bin").unwrap();
    for (handle, bytes) in [(before, &b"old\0\xff"[..]), (after, &b"new\0\xfe"[..])] {
        let info = take(unsafe { fcb_reader_open_bytes(handle, label.as_ptr(), bytes.as_ptr(), bytes.len() as u64) });
        assert!(info.contains("\"status\":\"ok\""));
    }
    let compared = take(fcb_reader_compare(before, after, 1, 256, 1_000_000));
    assert!(compared.contains("\"command\":\"compare\""));
    assert!(compared.contains(&format!("\"before_source\":{{\"owner\":\"{before}\"")));
    assert!(compared.contains(&format!("\"after_source\":{{\"owner\":\"{after}\"")));
    assert!(compared.contains("\"comparison_complete\":true"));
    assert!(take(fcb_reader_compare(before, after, 1, 256, 1_000_000)).contains("COMPARISON_STALE"));
    assert!(take(fcb_reader_compare(before, after, 2, u64::MAX, 1_000_000)).contains("\"status\":\"error\""));
    assert!(take(fcb_reader_compare(before, after, 2, 256, 0)).contains("\"comparison_quality\":\"work-limit\""));
    assert_eq!(fcb_reader_close(after), 1);
    assert!(take(fcb_reader_compare(before, after, 3, 256, 1_000_000)).contains("READER_HANDLE_UNKNOWN"));
    assert_eq!(fcb_reader_close(before), 1);
}

#[test]
fn exported_ranges_preserve_absolute_inputs_and_share_generation_with_whole_comparison() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let before = fcb_reader_create(); let after = fcb_reader_create();
    assert_ne!(before, 0); assert_ne!(after, 0);
    let label = CString::new("retained-range.bin").unwrap();
    for (handle, bytes) in [(before, &b"prefix old tail"[..]), (after, &b"other new tail"[..])] {
        assert!(take(unsafe { fcb_reader_open_bytes(handle, label.as_ptr(), bytes.as_ptr(), bytes.len() as u64) })
            .contains("\"status\":\"ok\""));
    }
    for (a, b, c, d) in [(5, 4, 0, 1), (0, 1, 8, 7), (u64::MAX, u64::MAX, 0, 1),
        (0, 1, 0, u64::MAX)] {
        let response = take(fcb_reader_compare_ranges(before, after, 1, a, b, c, d, 256, 1_000_000));
        assert!(response.contains("\"status\":\"error\""));
    }
    let selected = take(fcb_reader_compare_ranges(before, after, 1, 7, 10, 6, 9, 256, 1_000_000));
    assert!(selected.contains("\"command\":\"compare-ranges\""));
    assert!(selected.contains("\"comparison_scope\":\"explicit-original-ranges\""));
    assert!(selected.contains("\"before_input_range\":{\"start\":\"7\",\"end\":\"10\"}"));
    assert!(selected.contains("\"after_input_range\":{\"start\":\"6\",\"end\":\"9\"}"));
    assert!(selected.contains("\"max_source_bytes\":\"1048576\""));
    assert!(selected.contains("\"captured_bytes\":\"15\""));
    assert!(selected.contains("\"captured_bytes\":\"14\""));
    assert!(take(fcb_reader_compare(before, after, 1, 256, 1_000_000)).contains("COMPARISON_STALE"));
    let whole = take(fcb_reader_compare(before, after, 2, 256, 1_000_000));
    assert!(whole.contains("\"command\":\"compare\""));
    assert!(!whole.contains("comparison_scope"));
    assert!(take(fcb_reader_compare_ranges(before, after, 2, 0, 1, 0, 1, 256, 1_000_000))
        .contains("COMPARISON_STALE"));
    let empty = take(fcb_reader_compare_ranges(before, after, 3, 15, 15, 14, 14, 0, 0));
    assert!(empty.contains("\"comparison_complete\":true"));
    assert!(empty.contains("\"relation\":\"identical\""));
    assert!(empty.contains("\"spans\":[]"));
    assert_eq!(fcb_reader_close(after), 1);
    assert!(take(fcb_reader_compare_ranges(before, after, 4, 0, 1, 0, 1, 256, 1_000_000))
        .contains("READER_HANDLE_UNKNOWN"));
    assert_eq!(fcb_reader_close(before), 1);
}
