#![deny(unsafe_op_in_unsafe_fn)]

//! The real exported API shares ordinary retained hit/copy authority.
use super::*;
use std::ffi::{CStr, CString};

fn take(pointer: *mut c_char) -> String {
    assert!(!pointer.is_null());
    let response = unsafe { CStr::from_ptr(pointer) }.to_str().unwrap().to_owned();
    unsafe { crate::fcb_free_string(pointer) };
    response
}
fn find(handle: u64, generation: u64, pattern: &str, skip: u64, rows: u64,
    bytes: u64, flags: u64) -> String {
    let pattern = CString::new(pattern).unwrap();
    take(unsafe { fcb_reader_find_regex_page(handle, generation, pattern.as_ptr(),
        skip, rows, bytes, flags) })
}
fn supplied(bytes: &[u8]) -> u64 {
    let handle = fcb_reader_create(); assert_ne!(handle, 0);
    // Use the same safe registry admission as supplied-source bridge callers.
    let response = READERS.get().unwrap().initialize_prepared(handle, |owner, stop| {
        let mut source = fcb_app::host::reader::ReaderSession::from_bytes(owner,
            std::path::Path::new("regex-source.txt"), bytes, &mut *stop)
            .map_err(AccessError::from)?;
        let response = source.info(stop).map_err(AccessError::from)?;
        Ok::<_, AccessError>((source, response))
    }, || false).unwrap();
    assert!(response.as_str().contains("\"status\":\"ok\""));
    handle
}

#[test]
fn exported_regex_pages_select_variable_utf16_witnesses_from_the_same_capture() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let bytes: Vec<u8> = "\u{feff}😀 id1 id22 id333".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let handle = supplied(&bytes);
    let first = find(handle, 1, r"id\d+", 0, 1, 1024, 0);
    assert!(first.contains("\"status\":\"ok\""), "{first}");
    assert!(first.contains("\"mode\":\"decoded-text-regex\""));
    assert!(first.contains("\"matches_seen\":\"3\""));
    assert!(first.contains("\"count_all_matches\":true"));
    assert!(first.contains("\"matched_text\":\"id1\""));
    assert!(first.contains("\"literal_original_hex\":null"));
    let last = find(handle, 2, r"id\d+", 2, 1, 1024, 0);
    assert!(last.contains("\"occurrence_id\":\"3\""));
    assert!(last.contains("\"has_more_matches\":false"));
    assert!(last.contains("\"original_hex\":\"69006400330033003300\""));
    assert!(take(fcb_reader_copy_hit(handle, 2, 0))
        .contains("\"original_hex\":\"69006400330033003300\""));
    assert!(take(fcb_reader_hit(handle, 2, 0, 64))
        .contains("\"additional_source_bytes_read\":\"0\""));
    assert!(take(fcb_reader_copy_hit(handle, 1, 0)).contains("READER_SESSION_STALE_QUERY"));
    assert_eq!(fcb_reader_close(handle), 1);
}

#[test]
fn exported_regex_refusals_preserve_hits_and_validate_reserved_flags_and_pointers() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let handle = supplied(b"id1 id22");
    assert!(find(handle, 1, r"id\d+", 0, 1, 64, 0).contains("\"status\":\"ok\""));
    for (generation, pattern, bytes, code) in [
        (2, "a*", 64, "REGEX_NULLABLE_PATTERN"),
        (3, "(?=id)", 64, "REGEX_UNSUPPORTED_SYNTAX"),
        (4, "id1$", 3, "READER_REGEX_BYTE_LIMIT"),
    ] {
        let error = find(handle, generation, pattern, 0, 1, bytes, 0);
        assert!(error.contains(code), "{error}");
        assert!(take(fcb_reader_copy_hit(handle, 1, 0)).contains("\"original_hex\":\"696431\""));
    }
    assert!(find(handle, 5, "id1", 0, 1, 64, 1).contains("READER_HANDLE_INVALID_ARGUMENT"));
    assert!(find(handle, 5, "id1", u64::MAX, 1, 64, 0).contains("READER_SESSION_INVALID_LIMITS"));
    assert!(find(handle, 5, "id1", 0, u64::MAX, 64, 0).contains("\"status\":\"error\""));
    let null = take(unsafe { fcb_reader_find_regex_page(handle, 5,
        std::ptr::null(), 0, 1, 64, 0) });
    assert!(null.contains("READER_HANDLE_INVALID_ARGUMENT"));
    let invalid = [0xffu8, 0];
    let invalid = take(unsafe { fcb_reader_find_regex_page(handle, 5,
        invalid.as_ptr().cast(), 0, 1, 64, 0) });
    assert!(invalid.contains("READER_HANDLE_INVALID_ARGUMENT"));
    assert!(take(fcb_reader_copy_hit(handle, 1, 0)).contains("\"original_hex\":\"696431\""));
    assert_eq!(fcb_reader_close(handle), 1);
}
