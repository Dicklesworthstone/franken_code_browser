#![deny(unsafe_op_in_unsafe_fn)]
use super::*;
use crate::reader_ffi::{fcb_reader_create, fcb_reader_open, fcb_reader_info,
    fcb_reader_find, fcb_reader_copy_hit, fcb_reader_close, FFI_TEST_LOCK};
use std::{ffi::{CStr, CString}, fs, sync::atomic::{AtomicU64, Ordering}};

fn take(pointer: *mut c_char) -> String {
    assert!(!pointer.is_null());
    let result = unsafe { CStr::from_ptr(pointer) }.to_str().unwrap().to_owned();
    unsafe { crate::fcb_free_string(pointer) }; result
}
fn source(bytes: &[u8]) -> (std::path::PathBuf, u64) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!("fcb-reference-c-{}-{}-{}.rs", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::write(&path, bytes).unwrap(); let cpath = CString::new(path.to_str().unwrap()).unwrap();
    let handle = fcb_reader_create(); assert_ne!(handle, 0);
    let opened = take(unsafe { fcb_reader_open(handle, cpath.as_ptr(),
        fcb_app::host::reader::MAX_READER_SOURCE_BYTES as u64) });
    assert!(opened.contains("\"status\":\"ok\""), "{opened}"); (path, handle)
}

#[test]
fn c_occurrence_navigation_copy_replacement_and_clear_keep_capture() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (path, handle) = source(b"foo foobar\n// foo\n\"foo\"\n");
    fs::write(&path, b"replacement").unwrap();
    let name = CString::new("foo").unwrap();
    let inventory = take(unsafe { fcb_reader_references(handle, 1, name.as_ptr(), 4096) });
    assert!(inventory.contains("\"retained_references\":\"3\""), "{inventory}");
    assert!(inventory.contains("\"evidence_level\":\"whole-token-text-candidate\""));
    assert!(inventory.contains("\"includes_comments_and_literals\":true"));
    let next = take(fcb_reader_reference_page(handle, 1, 1, 1));
    assert!(next.contains("\"reference_id\":\"2\""));
    assert!(next.contains("\"next_offset\":\"2\""));
    let saved = fcb_reader_reference(handle, 1, 2, 128);
    let copy = take(fcb_reader_copy_reference(handle, 1, 3));
    assert!(copy.contains("\"original_hex\":\"666f6f\""));
    assert!(take(fcb_reader_reference(handle, 1, 0, 0)).contains("REFERENCE_NOT_FOUND"));
    assert!(take(fcb_reader_reference_page(handle, 1, 0, 0)).contains("INVALID_LIMITS"));
    assert!(take(fcb_reader_reference(handle, 1, 1, 16385)).contains("INVALID_LIMITS"));
    let find = take(unsafe { fcb_reader_find(handle, 1, name.as_ptr(), 10, 1024) });
    assert!(find.contains("\"status\":\"ok\""));
    take(unsafe { fcb_reader_references(handle, 2, name.as_ptr(), 4096) });
    assert!(take(fcb_reader_reference(handle, 1, 2, 0)).contains("REFERENCE_STALE_QUERY"));
    assert!(take(fcb_reader_references_clear(handle, 3)).contains("\"retained_references\":\"0\""));
    assert!(take(fcb_reader_copy_hit(handle, 1, 0)).contains("666f6f"));
    assert!(take(fcb_reader_reference(handle, 2, 1, 0)).contains("NO_REFERENCES"));
    assert_eq!(fcb_reader_close(handle), 1);
    let retained = take(saved);
    assert!(retained.contains("\"selection_namespace\":\"reference\""));
    // The metadata key "has_replacements" says nothing about which file
    // supplied this page. Check the entire retained text after close.
    assert!(retained.contains(r#""text":"foo foobar\n// foo\n\"foo\"\n""#), "{retained}");
    assert!(take(fcb_reader_copy_reference(handle, 2, 1)).contains("READER_HANDLE_UNKNOWN"));
}

#[test]
fn c_utf16_occurrences_preserve_original_byte_and_decoded_ranges() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    for little in [true, false] {
        let mut bytes = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
        for unit in "𐐀();\r\nfoo foo_ foo".encode_utf16() {
            bytes.extend_from_slice(&if little { unit.to_le_bytes() } else { unit.to_be_bytes() });
        }
        let (_, handle) = source(&bytes); let name = CString::new("foo").unwrap();
        let out = take(unsafe { fcb_reader_references(handle, 1, name.as_ptr(), 4096) });
        assert!(out.contains("\"retained_references\":\"2\""), "{out}");
        assert!(out.contains("\"original_range\":{\"start\":\"16\",\"end\":\"22\"}"));
        let window = take(fcb_reader_reference(handle, 1, 1, 0));
        // The four-byte boundary guard retains the two preceding UTF-16
        // CR/LF units; selection offsets address the decoded UTF-8 window.
        assert!(window.contains("\"window_utf8_range\":{\"start\":\"2\",\"end\":\"5\"}"), "{window}");
        assert!(window.contains("\"selection_namespace\":\"reference\""));
        assert!(!window.contains("\"query_generation\":"));
        let expected = if little { "66006f006f00" } else { "0066006f006f" };
        assert!(take(fcb_reader_copy_reference(handle, 1, 1)).contains(expected));
        assert_eq!(fcb_reader_close(handle), 1);
    }
}

#[test]
fn c_invalid_names_and_source_limits_are_errors_with_intact_reader() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (_, handle) = source(b"foo foo"); let name = CString::new("foo").unwrap();
    take(unsafe { fcb_reader_references(handle, 1, name.as_ptr(), 4096) });
    assert!(take(unsafe { fcb_reader_references(handle, 2, std::ptr::null(), 4096) }).contains("INVALID_ARGUMENT"));
    let invalid_utf8 = [0xff_u8, 0];
    assert!(take(unsafe { fcb_reader_references(handle, 2, invalid_utf8.as_ptr().cast(), 4096) }).contains("INVALID_ARGUMENT"));
    let composite = CString::new("foo.bar").unwrap();
    assert!(take(unsafe { fcb_reader_references(handle, 2, composite.as_ptr(), 4096) }).contains("REFERENCE_INVALID_NAME"));
    assert!(take(fcb_reader_info(handle)).contains("\"accepted_reference_generation\":\"1\""));
    assert!(take(fcb_reader_reference_page(handle, 1, 0, 128)).contains("\"retained_references\":\"2\""));
    assert_eq!(fcb_reader_close(handle), 1);
    let (_, malformed) = source(b"foo\xff");
    assert!(take(unsafe { fcb_reader_references(malformed, 1, name.as_ptr(), 4096) }).contains("REFERENCE_UNSUPPORTED_ENCODING"));
    assert_eq!(fcb_reader_close(malformed), 1);
    // The occurrence ceiling now matches complete-reader admission. A sparse
    // file exercises that boundary without constructing another giant buffer.
    let (path, original) = source(b"foo");
    assert_eq!(fcb_reader_close(original), 1);
    let maximum = fcb_app::host::reader::MAX_READER_SOURCE_BYTES as u64;
    let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_len(maximum + 1).unwrap();
    drop(file);
    let cpath = CString::new(path.to_str().unwrap()).unwrap();
    let handle = fcb_reader_create(); assert_ne!(handle, 0);
    let refused = take(unsafe { fcb_reader_open(handle, cpath.as_ptr(), maximum) });
    assert!(refused.contains("\"status\":\"error\""), "{refused}");
    assert!(take(fcb_reader_info(handle)).contains("READER_HANDLE_NOT_OPEN"));
    // A failed admission leaves the handle usable for a valid complete source.
    fs::write(&path, b"foo").unwrap();
    let opened = take(unsafe { fcb_reader_open(handle, cpath.as_ptr(), maximum) });
    assert!(opened.contains("\"status\":\"ok\""), "{opened}");
    assert!(take(unsafe { fcb_reader_references(handle, 1, name.as_ptr(), 4096) })
        .contains("\"retained_references\":\"1\""));
    assert_eq!(fcb_reader_close(handle), 1);
}

#[test]
fn c_limited_and_zero_cap_results_do_not_claim_exhaustive_counts() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (_, handle) = source(b"foo foo foo foo"); let name = CString::new("foo").unwrap();
    let limited = take(unsafe { fcb_reader_references(handle, 1, name.as_ptr(), 2) });
    for field in ["\"retained_references\":\"2\"", "\"matches_counted\":\"3\"",
        "\"search_complete\":false", "\"count_complete\":false", "\"output_limited\":true"] {
        assert!(limited.contains(field), "{limited}");
    }
    let lookahead = take(unsafe { fcb_reader_references(handle, 2, name.as_ptr(), 0) });
    assert!(lookahead.contains("\"retained_references\":\"0\""));
    assert!(lookahead.contains("\"matches_counted\":\"1\""));
    assert!(take(fcb_reader_reference(handle, 2, 1, 0)).contains("REFERENCE_NOT_FOUND"));
    assert_eq!(fcb_reader_close(handle), 1);
}

#[test]
fn c_later_occurrence_windows_count_and_activate_large_retained_sources() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let name = CString::new("foo").unwrap();
    for little in [None, Some(true), Some(false)] {
        let prefix_bytes = 600 * 1024;
        let text = format!("{}😀\r\n{}", " ".repeat(prefix_bytes), "foo\r\n".repeat(5005));
        let bytes: Vec<u8> = match little {
            None => text.as_bytes().to_vec(),
            Some(little) => format!("\u{feff}{text}").encode_utf16()
                .flat_map(|unit| if little { unit.to_le_bytes() } else { unit.to_be_bytes() }).collect(),
        };
        assert!(bytes.len() > 512 * 1024);
        let (first_start, width) = if little.is_some() {
            (2 + prefix_bytes * 2 + 8 + 4500 * 10, 6)
        } else {
            (prefix_bytes + 6 + 4500 * 5, 3)
        };
        let (path, handle) = source(&bytes);
        fs::write(path, b"replacement").unwrap();
        let inventory = take(unsafe { fcb_reader_references_window(handle, 1, name.as_ptr(), 2, 1, 4500) });
        for fragment in ["\"matches_counted\":\"5005\"", "\"retained_references\":\"2\"",
            "\"result_offset\":\"4500\"", "\"skipped_matches\":\"4500\"", "\"reference_id\":\"1\"",
            "\"occurrence_id\":\"4501\"", "\"next_match_offset\":\"4502\"", "\"count_all_matches\":true",
            "\"count_complete\":true", "\"search_complete\":true", "\"output_limited\":true",
            "\"has_more_matches\":true", "\"additional_source_bytes_read\":\"0\""] {
            assert!(inventory.contains(fragment), "{fragment}: {inventory}");
        }
        assert!(inventory.contains(&format!("\"original_range\":{{\"start\":\"{first_start}\",\"end\":\"{}\"}}",
            first_start + width)), "{inventory}");
        assert!(inventory.contains(&format!("\"max_source_bytes\":\"{}\"",
            fcb_app::host::reader::MAX_READER_REFERENCE_SOURCE_BYTES)), "{inventory}");
        let page = take(fcb_reader_reference_page(handle, 1, 1, 1));
        assert!(page.contains("\"reference_id\":\"2\""));
        assert!(page.contains("\"occurrence_id\":\"4502\""));
        assert!(page.contains("\"next_offset\":null"));
        assert!(take(fcb_reader_reference(handle, 1, 4501, 0)).contains("REFERENCE_NOT_FOUND"));
        let window = take(fcb_reader_reference(handle, 1, 1, 128));
        assert!(window.contains("\"reference_line\":\"4502\""));
        assert!(window.contains("\"window_utf8_range\":"));
        let copy = fcb_reader_copy_reference(handle, 1, 2);
        let last = take(unsafe { fcb_reader_references_window(handle, 2, name.as_ptr(), 2, 0, 5003) });
        assert!(last.contains("\"occurrence_id\":\"5005\""));
        assert!(last.contains("\"count_complete\":true"));
        assert!(last.contains("\"has_more_matches\":false"));
        assert!(last.contains("\"next_match_offset\":null"));
        assert!(take(fcb_reader_reference(handle, 1, 1, 0)).contains("REFERENCE_STALE_QUERY"));
        assert_eq!(fcb_reader_close(handle), 1);
        let expected = match little {
            None => "666f6f", Some(true) => "66006f006f00", Some(false) => "0066006f006f",
        };
        assert!(take(copy).contains(expected));
    }
}

#[test]
fn c_window_flags_refusals_full_width_offsets_and_zero_storage_keep_exact_contracts() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (_, handle) = source(b"foo foo foo foo foo"); let name = CString::new("foo").unwrap();
    take(unsafe { fcb_reader_references_window(handle, 1, name.as_ptr(), 2, 1, 0) });
    assert!(take(unsafe { fcb_reader_references_window(handle, 2, name.as_ptr(), 2, 2, 2) })
        .contains("INVALID_ARGUMENT"));
    assert!(take(unsafe { fcb_reader_references_window(handle, 2, std::ptr::null(), 2, 1, 2) })
        .contains("INVALID_ARGUMENT"));
    assert!(take(unsafe { fcb_reader_references_window(handle, 2, name.as_ptr(), 4097, 1, 2) })
        .contains("REFERENCE_INVALID_LIMITS"));
    assert!(take(fcb_reader_info(handle)).contains("\"accepted_reference_generation\":\"1\""));
    assert!(take(fcb_reader_reference_page(handle, 1, 0, 128)).contains("\"occurrence_id\":\"1\""));
    let beyond = take(unsafe { fcb_reader_references_window(handle, 3, name.as_ptr(), 2, 0, u64::MAX) });
    for fragment in ["\"result_offset\":\"18446744073709551615\"", "\"skipped_matches\":\"5\"",
        "\"matches_counted\":\"5\"", "\"references\":[]", "\"search_complete\":true",
        "\"has_more_matches\":false", "\"next_match_offset\":null"] {
        assert!(beyond.contains(fragment), "{fragment}: {beyond}");
    }
    let counted = take(unsafe { fcb_reader_references_window(handle, 4, name.as_ptr(), 0, 1, 0) });
    for fragment in ["\"matches_counted\":\"5\"", "\"retained_references\":\"0\"",
        "\"search_complete\":true", "\"has_more_matches\":true", "\"next_match_offset\":null"] {
        assert!(counted.contains(fragment), "{fragment}: {counted}");
    }
    let legacy = take(unsafe { fcb_reader_references(handle, 5, name.as_ptr(), 2) });
    assert!(!legacy.contains("\"result_offset\":")); assert!(!legacy.contains("\"occurrence_id\":"));
    assert!(legacy.contains("\"matches_counted\":\"3\""));
    assert!(legacy.contains("\"count_complete\":false"));
    assert_eq!(fcb_reader_close(handle), 1);
}

#[test]
fn c_reference_types_and_public_header_declarations_agree() {
    let _: unsafe extern "C" fn(u64, u64, *const c_char, u64) -> *mut c_char = fcb_reader_references;
    let _: unsafe extern "C" fn(u64, u64, *const c_char, u64, u64, u64) -> *mut c_char = fcb_reader_references_window;
    let _: unsafe extern "C" fn(u64, u64, *const c_char, u64, u64, u64, u64) -> *mut c_char
        = fcb_reader_references_window_matching;
    let _: extern "C" fn(u64, u64, u64, u64) -> *mut c_char = fcb_reader_reference_page;
    let _: extern "C" fn(u64, u64, u64, u64) -> *mut c_char = fcb_reader_reference;
    let _: extern "C" fn(u64, u64, u64) -> *mut c_char = fcb_reader_copy_reference;
    let _: extern "C" fn(u64, u64) -> *mut c_char = fcb_reader_references_clear;
    let header = include_str!("../include/fcb_reader_references.h");
    assert!(header.contains(&format!(
        "#define FCB_READER_REFERENCE_SOURCE_BYTES UINT64_C({})",
        fcb_app::host::reader::MAX_READER_REFERENCE_SOURCE_BYTES)));
    for name in ["fcb_reader_references(", "fcb_reader_references_window(", "fcb_reader_references_window_matching(", "fcb_reader_reference_page(", "fcb_reader_reference(",
        "fcb_reader_copy_reference(", "fcb_reader_references_clear("] {
        assert_eq!(header.matches(name).count(), 1, "{name}");
    }
}

#[test]
fn c_lowercase_occurrence_windows_copy_original_utf16_and_preserve_matching_receipts() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let name = CString::new("K").unwrap();
    for little in [true, false] {
        let bytes: Vec<_> = "\u{feff}k K K kx _K".encode_utf16()
            .flat_map(|unit| if little { unit.to_le_bytes() } else { unit.to_be_bytes() }).collect();
        let (path, handle) = source(&bytes);
        fs::write(path, b"replacement").unwrap();
        let inventory = take(unsafe { fcb_reader_references_window_matching(handle, 1,
            name.as_ptr(), 1, 0, 1, 2) });
        for fragment in ["\"name_case\":\"unicode-lowercase\"", "\"matches_counted\":\"3\"",
            "\"retained_references\":\"1\"", "\"reference_id\":\"1\"", "\"occurrence_id\":\"3\"",
            "\"count_complete\":true", "\"has_more_matches\":false", "\"next_match_offset\":null",
            "\"original_range\":{\"start\":\"10\",\"end\":\"12\"}"] {
            assert!(inventory.contains(fragment), "{fragment}: {inventory}");
        }
        let page = take(fcb_reader_reference_page(handle, 1, 0, 1));
        assert!(page.contains("\"name_case\":\"unicode-lowercase\""));
        for (case_sensitive, counted) in [(2, 0), (0, 2), (u64::MAX, 1)] {
            let refused = take(unsafe { fcb_reader_references_window_matching(handle, 2,
                std::ptr::null(), 1, case_sensitive, counted, 0) });
            assert!(refused.contains("INVALID_ARGUMENT"));
        }
        assert!(take(fcb_reader_info(handle)).contains("\"accepted_reference_generation\":\"1\""));
        let copy = fcb_reader_copy_reference(handle, 1, 1);
        let legacy = take(unsafe { fcb_reader_references_window(handle, 2, name.as_ptr(), 4, 1, 0) });
        assert!(legacy.contains("\"name_case\":\"sensitive\""));
        assert!(legacy.contains("\"matches_counted\":\"1\""));
        assert!(take(fcb_reader_reference(handle, 1, 1, 0)).contains("REFERENCE_STALE_QUERY"));
        assert_eq!(fcb_reader_close(handle), 1);
        let expected = if little { "2a21" } else { "212a" };
        assert!(take(copy).contains(&format!("\"original_hex\":\"{expected}\"")));
    }
}
