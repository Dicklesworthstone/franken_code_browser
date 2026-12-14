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

#[test]
fn exported_counted_groups_preserve_utf16be_witnesses_across_pages() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let mut bytes: Vec<u8> = "\u{feff}😀 éé ééé é".encode_utf16().flat_map(u16::to_be_bytes).collect();
    let handle = supplied(&bytes);
    // Supplied-source admission owns the capture independently of this buffer.
    bytes.fill(0);
    let first = find(handle, 1, "(?:é){2}", 0, 1, 1024, 0);
    assert!(first.contains("\"status\":\"ok\""), "{first}");
    assert!(first.contains("\"matches_seen\":\"2\""));
    assert!(first.contains("\"original_range\":{\"start\":\"8\",\"end\":\"12\"}"));
    assert!(first.contains("\"matched_text\":\"éé\""));
    assert!(first.contains("\"original_hex\":\"00e900e9\""));
    assert!(first.contains("\"has_more_matches\":true"));

    for (generation, pattern) in [(2, "(?:é){2,3}"), (3, "(?:é){2,}")] {
        let last = find(handle, generation, pattern, 1, 1, 1024, 0);
        assert!(last.contains("\"status\":\"ok\""), "{last}");
        assert!(last.contains("\"matches_seen\":\"2\""));
        assert!(last.contains("\"occurrence_id\":\"2\""));
        assert!(last.contains("\"original_range\":{\"start\":\"14\",\"end\":\"20\"}"));
        assert!(last.contains("\"matched_text\":\"ééé\""));
        assert!(last.contains("\"original_hex\":\"00e900e900e9\""));
        assert!(last.contains("\"has_more_matches\":false"));
        let copy = take(fcb_reader_copy_hit(handle, generation, 0));
        assert!(copy.contains("\"original_hex\":\"00e900e900e9\""), "{copy}");
        let selected = take(fcb_reader_hit(handle, generation, 0, 32));
        assert!(selected.contains("\"additional_source_bytes_read\":\"0\""));
    }
    assert!(take(fcb_reader_copy_hit(handle, 1, 0)).contains("READER_SESSION_STALE_QUERY"));
    assert_eq!(fcb_reader_close(handle), 1);
}

#[test]
fn exported_counted_pattern_failures_keep_the_last_accepted_selection() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let handle = supplied(b"idid id");
    let accepted = find(handle, 1, "(?:id){2}", 0, 1, 64, 0);
    assert!(accepted.contains("\"matched_text\":\"idid\""), "{accepted}");
    for (generation, pattern, bytes, code) in [
        (2, "id{3,2}", 64, "REGEX_SYNTAX"),
        (3, "(?:id){1000000}", 64, "REGEX_STATE_LIMIT"),
        (4, "(?:id){0}", 64, "REGEX_NULLABLE_PATTERN"),
        (5, "(?:id){2,}", 3, "READER_REGEX_BYTE_LIMIT"),
    ] {
        let error = find(handle, generation, pattern, 0, 1, bytes, 0);
        assert!(error.contains(code), "{error}");
        let copy = take(fcb_reader_copy_hit(handle, 1, 0));
        assert!(copy.contains("\"original_range\":{\"start\":\"0\",\"end\":\"4\"}"));
        assert!(copy.contains("\"original_hex\":\"69646964\""), "{copy}");
    }
    let recovered = find(handle, 6, "(?:id){2,}", 0, 1, 64, 0);
    assert!(recovered.contains("\"matched_text\":\"idid\""), "{recovered}");
    assert_eq!(fcb_reader_close(handle), 1);
}

#[test]
fn exported_ascii_boundaries_keep_exact_utf16_selections_after_refused_patterns() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let bytes: Vec<u8> = "\u{feff}écat😀 xcaty cat_ _cat cat".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let handle = supplied(&bytes);
    let first = find(handle, 1, r"\bcat\b", 0, 1, 1024, 0);
    assert!(first.contains("\"status\":\"ok\""), "{first}");
    assert!(first.contains("\"matches_seen\":\"2\""));
    assert!(first.contains("\"original_range\":{\"start\":\"4\",\"end\":\"10\"}"));
    assert!(first.contains("\"matched_text\":\"cat\""));
    let inside = find(handle, 2, r"\Bcat\B", 0, 8, 1024, 0);
    assert!(inside.contains("\"matches_seen\":\"1\""), "{inside}");
    assert!(inside.contains("\"original_range\":{\"start\":\"18\",\"end\":\"24\"}"));
    let last = find(handle, 3, r"\bcat\b", 1, 1, 1024, 0);
    assert!(last.contains("\"occurrence_id\":\"2\""));
    assert!(last.contains("\"original_range\":{\"start\":\"48\",\"end\":\"54\"}"));
    assert!(last.contains("\"has_more_matches\":false"));
    for (generation, pattern, code) in [(4, r"\b", "REGEX_NULLABLE_PATTERN"),
        (5, r"(?i:cat)", "REGEX_UNSUPPORTED_SYNTAX"), (6, r"(?m-m:cat)", "REGEX_SYNTAX")] {
        let refused = find(handle, generation, pattern, 0, 8, 1024, 0);
        assert!(refused.contains(code), "{refused}");
        let copy = take(fcb_reader_copy_hit(handle, 3, 0));
        assert!(copy.contains("\"original_range\":{\"start\":\"48\",\"end\":\"54\"}"));
        assert!(copy.contains("\"original_hex\":\"630061007400\""), "{copy}");
    }
    let selected = take(fcb_reader_hit(handle, 3, 0, 32));
    assert!(selected.contains("\"additional_source_bytes_read\":\"0\""));
    assert_eq!(fcb_reader_close(handle), 1);
}

#[test]
fn exported_multiline_and_dot_all_flags_copy_the_literal_crlf_bytes() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let handle = supplied("heading\r\nBEGIN\r\nα\r\nEND\r\ntail".as_bytes());
    for (generation, pattern) in [(1, r"(?ms)^BEGIN\r?\n.*^END\r?$"),
        (2, r"(?m:^BEGIN\r?\n(?s:.*)^END\r?$)")] {
        let found = find(handle, generation, pattern, 0, 8, 1024, 0);
        assert!(found.contains("\"status\":\"ok\""), "{found}");
        assert!(found.contains("\"matches_seen\":\"1\""));
        assert!(found.contains("\"original_range\":{\"start\":\"9\",\"end\":\"24\"}"));
        assert!(found.contains("\"matched_text\":\"BEGIN\\r\\nα\\r\\nEND\\r\""));
        let copy = take(fcb_reader_copy_hit(handle, generation, 0));
        assert!(copy.contains("\"original_hex\":\"424547494e0d0aceb10d0a454e440d\""), "{copy}");
    }
    // A valid changed flag scope publishes a complete empty result, while the
    // refused patterns above preserve their preceding accepted selection.
    let disabled = find(handle, 3, r"(?m-s)^BEGIN\r?\n.*^END\r?$", 0, 8, 1024, 0);
    assert!(disabled.contains("\"status\":\"ok\""), "{disabled}");
    assert!(disabled.contains("\"matches_seen\":\"0\""));
    assert!(disabled.contains("\"match_count_complete\":true"));
    assert!(disabled.contains("\"retained_hits\":\"0\""));
    assert!(take(fcb_reader_copy_hit(handle, 2, 0)).contains("READER_SESSION_STALE_QUERY"));
    assert_eq!(fcb_reader_close(handle), 1);
}

#[test]
fn exported_finite_regex_pages_search_large_captures_and_keep_exact_hit_authority() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let prefix = fcb::search::regex::MAX_REGEX_SOURCE_BYTES + 1;
    let mut bytes = format!("{}id123 id9", " ".repeat(prefix)).into_bytes();
    let length = bytes.len() as u64;
    let handle = supplied(&bytes);
    bytes.fill(0);
    let pattern = "id[0-9]{1,3}";
    let first = find(handle, 1, pattern, 0, 1, length, 0);
    assert!(first.contains("\"status\":\"ok\""), "{first}");
    assert!(first.contains("\"matches_seen\":\"2\""));
    assert!(first.contains("\"match_count_complete\":true"));
    assert!(first.contains(&format!("\"scanned_bytes\":\"{length}\"")));
    assert!(first.contains(&format!("\"original_range\":{{\"start\":\"{prefix}\",\"end\":\"{}\"}}", prefix + 5)));
    assert!(first.contains("\"original_hex\":\"6964313233\""));
    let last = find(handle, 2, pattern, 1, 1, length, 0);
    assert!(last.contains("\"status\":\"ok\""), "{last}");
    assert!(last.contains("\"occurrence_id\":\"2\""));
    assert!(last.contains("\"has_more_matches\":false"));
    assert!(last.contains("\"original_hex\":\"696439\""));
    assert!(last.contains("\"additional_source_bytes_read\":\"0\""));
    for (generation, rejected, allowance, code) in [
        (3, "id[0-9]+", length, "READER_REGEX_SOURCE_LIMIT"),
        (4, pattern, length - 1, "READER_REGEX_BYTE_LIMIT"),
    ] {
        let error = find(handle, generation, rejected, 0, 1, allowance, 0);
        assert!(error.contains(code), "{error}");
        let copy = take(fcb_reader_copy_hit(handle, 2, 0));
        assert!(copy.contains("\"original_hex\":\"696439\""), "{copy}");
        assert!(copy.contains("\"additional_source_bytes_read\":\"0\""));
    }
    let selected = take(fcb_reader_hit(handle, 2, 0, 64));
    assert!(selected.contains(&format!("\"original_range\":{{\"start\":\"{}\",\"end\":\"{length}\"}}", prefix + 6)));
    assert!(selected.contains("\"additional_source_bytes_read\":\"0\""));
    assert_eq!(fcb_reader_close(handle), 1);
}
