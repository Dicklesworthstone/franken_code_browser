//! Real exported C ABI and isolated registry coverage for frozen Desk search.
//! Fixture files are retained for independent code-first verification.
use super::*;
use std::{ffi::{CStr, CString}, fs, path::PathBuf, sync::atomic::{AtomicU64, Ordering}};

fn consume(pointer: *mut c_char) -> String {
    assert!(!pointer.is_null());
    let text = unsafe { CStr::from_ptr(pointer) }.to_str().unwrap().to_owned();
    unsafe { crate::fcb_free_string(pointer) }; text
}
fn field(json: &str, key: &str) -> u64 {
    let key = format!("\"{key}\":\"");
    json.split_once(&key).unwrap().1.split('"').next().unwrap().parse().unwrap()
}
fn directory() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let path = std::env::temp_dir().join(format!("fcb-desk-capture-find-{}-{}",
        std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&path).unwrap(); path
}
fn begin(handle: u64, expected: u64, generation: u64, mode: u64, flags: u64,
    after: u64, limit: u64, bytes: u64, query: &[u8]) -> String {
    consume(unsafe { fcb_desk_find_captures(handle, expected, generation, mode, flags,
        after, limit, bytes, query.as_ptr(), query.len() as u64) })
}

#[test]
fn signatures_and_pointer_limits_are_explicit_and_recoverable() {
    let _: unsafe extern "C" fn(u64, u64, u64, u64, u64, u64, u64, u64, *const u8, u64)
        -> *mut c_char = fcb_desk_find_captures;
    let _: extern "C" fn(u64, u64, u64, u64) -> *mut c_char = fcb_desk_find_captures_next;
    let _: extern "C" fn(u64, u64, u64, u64, u64) -> *mut c_char = fcb_desk_activate_capture_hit;
    let _: extern "C" fn(u64, u64, u64) -> *mut c_char = fcb_desk_clear_capture_query;
    let header = include_str!("../include/fcb_desk.h");
    for symbol in ["fcb_desk_find_captures(", "fcb_desk_find_captures_next(",
        "fcb_desk_activate_capture_hit(", "fcb_desk_clear_capture_query("] {
        assert_eq!(header.matches(symbol).count(), 1);
    }
    let _guard = crate::reader_ffi::FFI_TEST_LOCK.lock().unwrap();
    let desk = fcb_desk_create(); assert_ne!(desk, 0); consume(fcb_desk_start(desk));
    // Invalid modes/flags/lengths reject a null pointer before any dereference.
    for (mode, flags, length) in [(4, 0, 1), (3, 1, 1), (3, 3, 1), (0, 4, 1), (0, 0, 1025),
        (0, 0, u64::MAX), (0, 0, 0), (0, 0, 1)] {
        let error = consume(unsafe { fcb_desk_find_captures(desk, 0, 1, mode,
            flags, 0, 1, 1024, std::ptr::null(), length) });
        assert!(error.contains("DESK_HANDLE_INVALID_ARGUMENT"));
        assert_eq!(field(&error, "owner"), desk);
    }
    assert!(begin(desk, 0, 1, 0, 2, 0, 4097, 1024, b"x").contains("DESK_HANDLE_INVALID_ARGUMENT"));
    assert!(begin(desk, 0, 1, 0, 2, 0, 1, 1024, &[0xff]).contains("DESK_HANDLE_INVALID_ARGUMENT"));
    let empty = begin(desk, 0, 1, 0, 2, 0, 0, 0, b"x");
    assert!(empty.contains("\"search_complete\":true"));
    assert_eq!(field(&empty, "source_count"), 0);
    assert_eq!(field(&empty, "matches_seen"), 0);
    assert!(consume(fcb_desk_find_captures_next(desk, 0, 1, 2)).contains("DESK_NO_MORE_MATCHES"));
    assert!(consume(fcb_desk_clear_capture_query(desk, 0, 1)).contains("\"accepted_capture_query_generation\":null"));
    assert_eq!(fcb_desk_close(desk), 1);
}

#[test]
fn pages_reuse_exact_mixed_encoding_captures_and_activate_their_original_bytes() {
    let _guard = crate::reader_ffi::FFI_TEST_LOCK.lock().unwrap();
    let root = directory(); let first = root.join("a.rs"); let second = root.join("b.txt");
    fs::write(&first, b"needle a\0b").unwrap();
    let utf16: Vec<u8> = "\u{feff}NEEDLE needle".encode_utf16().flat_map(u16::to_le_bytes).collect();
    fs::write(&second, &utf16).unwrap();
    let desk = fcb_desk_create(); assert_ne!(desk, 0); consume(fcb_desk_start(desk));
    let first_path = CString::new(first.as_os_str().as_encoded_bytes()).unwrap();
    let second_path = CString::new(second.as_os_str().as_encoded_bytes()).unwrap();
    let first_open = consume(unsafe { fcb_desk_open(desk, 0, 1, first_path.as_ptr()) });
    let first_pane = field(&first_open, "pane");
    consume(unsafe { fcb_desk_apply(desk, 1, 2, 6, first_pane, 0, 0, std::ptr::null()) });
    let second_open = consume(unsafe { fcb_desk_open(desk, 2, 3, second_path.as_ptr()) });
    let second_pane = field(&second_open, "active_pane");
    fs::write(&first, b"changed live first").unwrap();
    fs::write(&second, b"changed live second").unwrap();

    let first_page = begin(desk, 3, 1, 0, 3, 0, 1, 4096, b"needle");
    assert_eq!(field(&first_page, "source_count"), 2);
    assert_eq!(field(&first_page, "matches_seen"), 3);
    assert_eq!(field(&first_page, "scope_generation"), 1);
    assert!(first_page.contains("\"match_count_complete\":true"));
    assert!(first_page.contains("\"original_hex\":\"6e6565646c65\""));
    assert!(begin(desk, 3, 2, 1, 2, 0, 1, 4096, b"needle path:other")
        .contains("DESK_EXPRESSION_SCOPE_UNSUPPORTED"));
    let next = consume(fcb_desk_find_captures_next(desk, 3, 1, 3));
    assert_eq!(field(&next, "query_generation"), 3);
    assert_eq!(field(&next, "scope_generation"), 1);
    assert_eq!(field(&next, "page_start_after"), 1);
    assert_eq!(field(&next, "scope_occurrence_id"), 2);
    assert_eq!(field(&next, "source_occurrence_id"), 1);
    assert!(next.contains("\"original_range\":{\"start\":\"2\",\"end\":\"14\"}"));
    assert!(next.contains("\"original_hex\":\"4e004500450044004c004500\""));
    assert!(consume(fcb_desk_activate_capture_hit(desk, 3, 4, 1, 0)).contains("DESK_STALE_QUERY"));
    let activated = consume(fcb_desk_activate_capture_hit(desk, 3, 5, 3, 0));
    assert_eq!(field(&activated, "model_revision"), 5);
    assert_eq!(field(&activated, "active_pane"), second_pane);
    let window = consume(fcb_desk_window(desk, 5, second_pane, 0, 64));
    assert!(window.contains("NEEDLE needle"));
    assert!(!window.contains("changed live"));
    assert!(window.contains("\"selection\":{\"start\":\"2\",\"end\":\"14\"}"));

    // Length-prefixed ABI text preserves embedded NUL through exact matching.
    let nul = begin(desk, 5, 4, 0, 2, 0, 4, 4096, b"a\0b");
    assert_eq!(field(&nul, "matches_seen"), 1);
    assert!(nul.contains("\"original_hex\":\"610062\""));
    assert_eq!(field(&nul, "additional_source_bytes_read"), 0);
    assert_eq!(fcb_desk_close(desk), 1);
}

#[test]
fn registry_cancel_preserves_the_accepted_frozen_query_and_does_not_affect_another_desk() {
    let root = directory(); let source = root.join("source.rs");
    fs::write(&source, b"hit hit hit").unwrap();
    let desks = DeskSessions::new(); let desk = desks.create().unwrap(); let other = desks.create().unwrap();
    desks.start(desk, || false).unwrap(); desks.start(other, || false).unwrap();
    desks.execute(desk, Command::Open { expected: 0, attempt: 1, path: &source }, || false).unwrap();
    let options = DeskFindOptions { count_all_matches: true, ..Default::default() };
    desks.execute(desk, Command::FindCaptures { expected: 1, generation: 1, needle: "hit",
        max_matches: 1, max_scan_bytes: 4096, options }, || false).unwrap();
    let mut polls = 0;
    let canceled = desks.execute(desk, Command::FindCaptures { expected: 1, generation: 2, needle: "absent",
        max_matches: 1, max_scan_bytes: 4096, options }, || {
            polls += 1;
            if polls == 2 { desks.cancel(desk).unwrap(); }
            false
        });
    assert!(matches!(canceled, Err(AccessError::Canceled)));
    let page = desks.execute(desk, Command::NextCaptureMatches {
        expected: 1, accepted_generation: 1, generation: 3 }, || false).unwrap();
    assert_eq!(field(page.as_str(), "scope_generation"), 1);
    assert_eq!(field(page.as_str(), "page_start_after"), 1);
    assert_eq!(field(page.as_str(), "matches_seen"), 3);
    let foreign = desks.execute(other, Command::ActivateCaptureHit {
        expected: 0, attempt: 1, generation: 3, index: 0 }, || false);
    assert!(matches!(foreign, Err(AccessError::Desk(fcb_app::host::desk::DeskSessionError::MissingQuery))));
    assert_eq!(field(desks.execute(other, Command::State, || false).unwrap().as_str(), "model_revision"), 0);
    desks.close(desk).unwrap(); desks.close(other).unwrap();
}

#[test]
fn regex_abi_freezes_mixed_encodings_pages_and_exact_activation_without_reopening_sources() {
    let _guard = crate::reader_ffi::FFI_TEST_LOCK.lock().unwrap();
    let root = directory(); let first = root.join("first.txt"); let second = root.join("second.txt");
    fs::write(&first, b"a1 a22").unwrap();
    let utf16: Vec<u8> = "\u{feff}a333".encode_utf16().flat_map(u16::to_le_bytes).collect();
    fs::write(&second, &utf16).unwrap();
    let first_path = CString::new(first.as_os_str().as_encoded_bytes()).unwrap();
    let second_path = CString::new(second.as_os_str().as_encoded_bytes()).unwrap();
    let desk = fcb_desk_create(); assert_ne!(desk, 0); consume(fcb_desk_start(desk));
    let opened = consume(unsafe { fcb_desk_open(desk, 0, 1, first_path.as_ptr()) });
    consume(unsafe { fcb_desk_apply(desk, 1, 2, 6, field(&opened, "pane"), 0, 0, std::ptr::null()) });
    let opened = consume(unsafe { fcb_desk_open(desk, 2, 3, second_path.as_ptr()) });
    let second_pane = field(&opened, "active_pane");
    fs::write(&first, b"replaced").unwrap(); fs::write(&second, b"replaced").unwrap();
    let generation = 9_007_199_254_740_993;
    let page = begin(desk, 3, generation, 3, 2, 0, 1, 4096, b"a[0-9]+");
    assert!(page.contains("\"mode\":\"decoded-text-regex\""));
    assert!(page.contains("\"query_syntax\":\"fcb-bounded-regex/1\""));
    assert_eq!(field(&page, "matches_seen"), 3);
    assert!(page.contains("\"matched_text\":\"a1\""));
    assert!(begin(desk, 3, generation + 1, 3, 2, 0, 1, 4096, b"(?=a)").contains("REGEX_UNSUPPORTED_SYNTAX"));
    let later = consume(fcb_desk_find_captures_next(desk, 3, generation, generation + 2));
    assert!(later.contains("\"matched_text\":\"a22\""));
    let last = consume(fcb_desk_find_captures_next(desk, 3, generation + 2, generation + 3));
    assert_eq!(field(&last, "scope_generation"), generation);
    assert_eq!(field(&last, "scope_occurrence_id"), 3);
    assert!(last.contains("\"original_range\":{\"start\":\"2\",\"end\":\"10\"}"));
    assert!(last.contains("\"original_hex\":\"6100330033003300\""));
    let activated = consume(fcb_desk_activate_capture_hit(desk, 3, 4, generation + 3, 0));
    assert_eq!(field(&activated, "active_pane"), second_pane);
    let selected = consume(fcb_desk_window(desk, 4, second_pane, 0, 64));
    assert!(selected.contains("a333") && !selected.contains("replaced"));
    assert!(selected.contains("\"selection\":{\"start\":\"2\",\"end\":\"10\"}"));
    assert_eq!(field(&last, "additional_source_bytes_read"), 0);
    assert_eq!(fcb_desk_close(desk), 1);
}
