#![deny(unsafe_op_in_unsafe_fn)]
#![cfg(unix)]

//! Exported byte-query ABI, pointer admission and retained navigation/copy.
use super::*;
use std::{ffi::{CStr, CString}, fs, sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH}};

fn take(pointer: *mut c_char) -> String {
    assert!(!pointer.is_null(), "expected JSON response");
    let response = unsafe { CStr::from_ptr(pointer) }.to_str().unwrap().to_owned();
    unsafe { crate::fcb_free_string(pointer) };
    response
}
fn open(bytes: &[u8]) -> (std::path::PathBuf, u64) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let path = std::env::temp_dir().join(format!("fcb-reader-raw-{}-{now}-{}",
        std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::write(&path, bytes).unwrap();
    let name = CString::new(path.to_str().unwrap()).unwrap();
    let handle = fcb_reader_create(); assert_ne!(handle, 0);
    let info = take(unsafe { fcb_reader_open(handle, name.as_ptr(), 1024 * 1024) });
    assert!(info.contains("\"status\":\"ok\""), "{info}");
    (path, handle)
}
fn find(handle: u64, generation: u64, needle: &[u8], skip: u64, rows: u64,
    bytes: u64, count: u64) -> String {
    take(unsafe { fcb_reader_find_bytes_page(handle, generation, needle.as_ptr(),
        needle.len() as u64, skip, rows, bytes, count) })
}

#[test]
fn exported_raw_find_keeps_binary_witnesses_pages_and_source_after_live_replacement() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let _: unsafe extern "C" fn(u64, u64, *const u8, u64, u64, u64, u64, u64)
        -> *mut c_char = fcb_reader_find_bytes_page;
    let bytes = [0xef, 0xbb, 0xbf, 0xe2, 0x82, 0xac, 0xff, 0, 0xff, 0, 0xff];
    let (path, handle) = open(&bytes);
    fs::write(&path, b"live replacement must not become captured evidence").unwrap();
    let first = find(handle, 1, &vec![0xff, 0, 0xff], 0, 1, 1024, 1);
    assert!(first.contains("\"mode\":\"raw-bytes\""), "{first}");
    assert!(first.contains("\"needle\":\"ff00ff\",\"needle_hex\":\"ff00ff\""));
    assert!(first.contains("\"case_sensitive\":true"));
    assert!(first.contains("\"count_all_matches\":true"));
    assert!(first.contains("\"matches_seen\":\"2\""));
    assert!(first.contains("\"retained_hits\":\"1\""));
    assert!(first.contains("\"literal_original_hex\":\"ff00ff\""));
    assert!(first.contains("\"original_range\":{\"start\":\"6\",\"end\":\"9\"}"));
    assert!(first.contains("\"has_more_matches\":true"));
    let second = find(handle, 2, &[0xff, 0, 0xff], 1, 1, 1024, 1);
    assert!(second.contains("\"occurrence_id\":\"2\""));
    assert!(second.contains("\"skipped_matches\":\"1\""));
    assert!(second.contains("\"has_more_matches\":false"));
    let hit = take(fcb_reader_hit(handle, 2, 0, 32));
    assert!(hit.contains("\"status\":\"ok\""), "{hit}");
    assert!(hit.contains("\"selection\":null"));
    assert!(hit.contains("\"selection_namespace\":\"raw-byte-search\""));
    assert!(hit.contains("\"raw_selection\":{\"query_generation\":\"2\",\"original_range\":{\"start\":\"8\",\"end\":\"11\"},\"original_hex\":\"ff00ff\"}"));
    assert!(!hit.contains("\"window_utf8_range\""));
    assert!(hit.contains("\"additional_source_bytes_read\":\"0\""));
    assert!(take(fcb_reader_copy_hit(handle, 2, 0)).contains("\"original_hex\":\"ff00ff\""));
    assert!(take(fcb_reader_copy_hit(handle, 1, 0)).contains("READER_SESSION_STALE_QUERY"));
    assert_eq!(fcb_reader_close(handle), 1);
}

#[test]
fn exported_raw_pointer_flag_and_limit_refusals_preserve_the_accepted_page() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (_, handle) = open(b"banana");
    assert!(find(handle, 1, b"ana", 0, 1, 64, 1).contains("\"matches_seen\":\"2\""));
    // Null/zero/oversized lengths are rejected before any pointer borrow.
    let dangling = std::ptr::NonNull::<u8>::dangling().as_ptr();
    for (pointer, length, count) in [
        (std::ptr::null(), 1, 0), (dangling.cast_const(), 0, 0),
        (dangling.cast_const(), 4097, 0), (dangling.cast_const(), u64::MAX, 0),
        (dangling.cast_const(), 1, 2),
    ] {
        let refused = take(unsafe { fcb_reader_find_bytes_page(handle, 2,
            pointer, length, 0, 1, 64, count) });
        assert!(refused.contains("READER_HANDLE_INVALID_ARGUMENT"), "{refused}");
    }
    for (skip, rows, count) in [(7, 1, 1), (0, 4097, 1), (0, 0, 0)] {
        let refused = find(handle, 2, b"ana", skip, rows, 64, count);
        assert!(refused.contains("READER_SESSION_INVALID_LIMITS"), "{refused}");
    }
    assert!(take(fcb_reader_info(handle)).contains("\"accepted_query_generation\":\"1\""));
    assert!(take(fcb_reader_copy_hit(handle, 1, 0)).contains("\"original_hex\":\"616e61\""));
    // A canceled idle epoch neither discards the capture nor poisons later work.
    assert_eq!(fcb_reader_cancel(handle), 1);
    assert!(take(fcb_reader_copy_hit(handle, 1, 0)).contains("\"original_hex\":\"616e61\""));
    assert!(find(handle, 2, b"ana", 1, 1, 64, 1).contains("\"occurrence_id\":\"2\""));
    assert!(find(handle, 1, b"ana", 0, 1, 64, 1).contains("READER_SESSION_STALE_QUERY"));
    assert_eq!(fcb_reader_close(handle), 1);
}

#[test]
fn exported_raw_bom_and_partial_utf16_units_stay_separate_from_decoded_text() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let bytes: Vec<u8> = "\u{feff}banana".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let (_, handle) = open(&bytes);
    let raw_ascii = find(handle, 1, b"ana", 0, 4, 64, 1);
    assert!(raw_ascii.contains("\"matches_seen\":\"0\""));
    assert!(raw_ascii.contains("\"match_count_complete\":true"));
    let literal = CString::new("ana").unwrap();
    let decoded = take(unsafe { fcb_reader_find_page(handle, 2, literal.as_ptr(), 0, 4, 64, 2) });
    assert!(decoded.contains("\"matches_seen\":\"2\""));
    assert!(decoded.contains("\"literal_original_hex\":\"61006e006100\""));
    assert!(!take(fcb_reader_hit(handle, 2, 0, 16)).contains("\"raw_selection\""));
    let partial_unit = find(handle, 3, &[0, b'n'], 0, 4, 64, 1);
    assert!(partial_unit.contains("\"original_range\":{\"start\":\"5\",\"end\":\"7\"}"));
    let hit = take(fcb_reader_hit(handle, 3, 0, 16));
    assert!(hit.contains("\"status\":\"ok\""), "{hit}");
    assert!(hit.contains("\"selection\":null"));
    assert!(hit.contains("\"raw_selection\":{\"query_generation\":\"3\",\"original_range\":{\"start\":\"5\",\"end\":\"7\"},\"original_hex\":\"006e\"}"));
    assert!(find(handle, 4, &[0xff], 0, 1, 64, 1).contains("\"matches_seen\":\"1\""));
    let bom = take(fcb_reader_hit(handle, 4, 0, 16));
    assert!(bom.contains("\"status\":\"ok\""), "{bom}");
    assert!(bom.contains("\"raw_selection\":{\"query_generation\":\"4\",\"original_range\":{\"start\":\"0\",\"end\":\"1\"},\"original_hex\":\"ff\"}"));
    let count = find(handle, 5, &[0], 0, 0, 64, 1);
    assert!(count.contains("\"matches_seen\":\"6\""));
    assert!(count.contains("\"retained_hits\":\"0\""));
    assert!(count.contains("\"literal_original_hex\":null"));
    assert!(take(fcb_reader_hit(handle, 5, 0, 16)).contains("READER_SESSION_MISSING_HIT"));
    assert_eq!(fcb_reader_close(handle), 1);
}
