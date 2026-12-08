//! Real C boundary for retained passage Find; no source payload is supplied by
//! the foreign query or fabricated as a search result. Execution is batch-pending.
use super::*;
use crate::observed_reader_ffi::*;
use std::{ffi::{CStr, CString}, fs};

fn take(pointer: *mut c_char) -> String {
    assert!(!pointer.is_null());
    let result = unsafe { CStr::from_ptr(pointer) }.to_str().unwrap().to_owned();
    unsafe { crate::fcb_free_string(pointer) }; result
}
fn ok(pointer: *mut c_char) -> String {
    let result = take(pointer); assert!(result.contains("\"status\":\"ok\""), "{result}"); result
}
fn field(text: &str, key: &str) -> u64 {
    text.split_once(&format!("\"{key}\":\"")).unwrap().1.split('"').next().unwrap().parse().unwrap()
}
fn last_field(text: &str, key: &str) -> u64 {
    text.rsplit_once(&format!("\"{key}\":\"")).unwrap().1.split('"').next().unwrap().parse().unwrap()
}
fn text_query(desk: u64, expected: u64, generation: u64, flags: u64,
    after: u64, limit: u64, budget: u64, query: &[u8]) -> String {
    take(unsafe { fcb_desk_find_passages(desk, expected, generation, flags, after,
        limit, budget, query.as_ptr(), query.len() as u64) })
}
fn byte_query(desk: u64, expected: u64, generation: u64, after: u64,
    limit: u64, budget: u64, query: &[u8]) -> String {
    take(unsafe { fcb_desk_find_passages_bytes(desk, expected, generation, after,
        limit, budget, query.as_ptr(), query.len() as u64) })
}

#[test]
fn passage_query_signatures_bounded_buffers_and_separate_full_width_generations() {
    let _: unsafe extern "C" fn(u64, u64, u64, u64, u64, u64, u64, *const u8, u64)
        -> *mut c_char = fcb_desk_find_passages;
    let _: unsafe extern "C" fn(u64, u64, u64, u64, u64, u64, *const u8, u64)
        -> *mut c_char = fcb_desk_find_passages_bytes;
    let _: extern "C" fn(u64, u64, u64, u64) -> *mut c_char = fcb_desk_find_passages_next;
    let _: extern "C" fn(u64, u64, u64, u64) -> *mut c_char = fcb_desk_read_passage_hit;
    let _: extern "C" fn(u64, u64, u64) -> *mut c_char = fcb_desk_clear_passage_query;
    let header = include_str!("../include/fcb_desk.h");
    for name in ["fcb_desk_find_passages(", "fcb_desk_find_passages_bytes(",
        "fcb_desk_find_passages_next(", "fcb_desk_read_passage_hit(", "fcb_desk_clear_passage_query("] {
        assert_eq!(header.matches(name).count(), 1);
    }
    let _guard = crate::reader_ffi::FFI_TEST_LOCK.lock().unwrap();
    let desk = fcb_desk_create(); ok(fcb_desk_start(desk));
    for (flags, limit, length) in [(2, 1, 1), (u64::MAX, 1, 1), (0, 4097, 1),
        (0, 1, 0), (0, 1, 1025), (0, 1, u64::MAX), (0, 1, 1)] {
        assert!(take(unsafe { fcb_desk_find_passages(desk, 0, 1, flags, 0, limit, 1024,
            std::ptr::null(), length) }).contains("DESK_HANDLE_INVALID_ARGUMENT"));
    }
    for (limit, length) in [(4097, 1), (1, 0), (1, 1025), (1, u64::MAX), (1, 1)] {
        assert!(take(unsafe { fcb_desk_find_passages_bytes(desk, 0, 1, 0, limit, 1024,
            std::ptr::null(), length) }).contains("DESK_HANDLE_INVALID_ARGUMENT"));
    }
    let too_large = fcb_app::host::desk::passage_search::MAX_PASSAGE_SCAN_BYTES + 1;
    assert!(take(unsafe { fcb_desk_find_passages(desk, 0, 1, 0, 0, 1, too_large,
        b"x".as_ptr(), 1) }).contains("DESK_HANDLE_INVALID_ARGUMENT"));
    assert!(take(unsafe { fcb_desk_find_passages_bytes(desk, 0, 1, 0, 1, too_large,
        b"x".as_ptr(), 1) }).contains("DESK_HANDLE_INVALID_ARGUMENT"));
    assert!(text_query(desk, 0, 1, 0, 0, 1, 1024, &[0xff]).contains("DESK_HANDLE_INVALID_ARGUMENT"));
    let generation = (1u64 << 53) + 17;
    let empty = byte_query(desk, 0, generation, u64::MAX, 0, 0, &[0xff, 0]);
    assert!(empty.contains("\"search_complete\":true"), "{empty}");
    assert!(empty.contains("\"needle_hex\":\"ff00\""));
    assert_eq!(field(&empty, "passage_count"), 0);
    assert_eq!(field(&empty, "page_start_after"), u64::MAX);
    let state = ok(fcb_desk_state(desk));
    assert_eq!(field(&state, "accepted_passage_query_generation"), generation);
    assert_eq!(field(&state, "last_passage_query_attempt"), generation);
    assert!(state.contains("\"accepted_capture_query_generation\":null"));
    assert!(take(fcb_desk_find_passages_next(desk, 0, generation, generation + 1)).contains("DESK_NO_MORE_MATCHES"));
    assert!(take(fcb_desk_clear_passage_query(desk, 0, generation - 1)).contains("DESK_STALE_QUERY"));
    assert!(ok(fcb_desk_clear_passage_query(desk, 0, generation)).contains("\"accepted_passage_query_generation\":null"));
    assert!(text_query(desk, 0, generation, 0, 0, 1, 1024, b"x").contains("DESK_STALE_QUERY"));
    assert_eq!(fcb_desk_close(desk), 1);
}

#[test]
fn selected_utf16_and_byte_passages_search_offline_and_cannot_retarget_edited_notes() {
    let _guard = crate::reader_ffi::FFI_TEST_LOCK.lock().unwrap();
    let desk = fcb_desk_create(); ok(fcb_desk_start(desk));
    let reader = fcb_observed_reader_create();
    let root = std::env::temp_dir().join(format!("fcb-desk-passage-find-{}-{desk}", std::process::id()));
    fs::create_dir(&root).unwrap(); let path = root.join("evidence.txt");
    let source: Vec<_> = "\u{feff}prefix NEEDLE needle needle".encode_utf16().flat_map(u16::to_le_bytes).collect();
    fs::write(&path, &source).unwrap();
    let path_hex: String = path.as_os_str().as_encoded_bytes().iter().map(|b| format!("{b:02x}")).collect();
    let path_hex = CString::new(path_hex).unwrap();
    ok(unsafe { fcb_observed_reader_open_file(reader, path_hex.as_ptr(), None, std::ptr::null_mut()) });
    ok(unsafe { fcb_observed_reader_window(reader, 0, 64, 2, None, std::ptr::null_mut()) });
    let text_passage = field(&ok(fcb_desk_import_observation(desk, 0, 1, reader, 1, 16, 42)), "passage");
    let byte_passage = last_field(&ok(fcb_desk_import_observation_bytes(desk, 1, 2, reader, 1, 30, 42)), "passage");
    assert_ne!(text_passage, byte_passage);
    assert_eq!(fcb_observed_reader_close(reader), 1);
    fs::write(&path, b"unrelated live replacement").unwrap();

    let generation = (1u64 << 53) + 41;
    let first = text_query(desk, 2, generation, 1, 0, 1, 4096, b"needle");
    assert_eq!(field(&first, "passage_count"), 2);
    assert_eq!(field(&first, "excluded_passages"), 1);
    assert_eq!(field(&first, "matches_seen"), 2);
    assert!(first.contains("\"original_range\":{\"start\":\"16\",\"end\":\"28\"}"));
    assert!(first.contains("\"original_hex\":\"4e004500450044004c004500\""));
    assert!(first.contains("\"search_complete\":true"));
    let next = ok(fcb_desk_find_passages_next(desk, 2, generation, generation + 1));
    assert_eq!(field(&next, "scope_generation"), generation);
    assert_eq!(field(&next, "page_start_after"), 1);
    assert_eq!(field(&next, "passage_occurrence_id"), 2);
    assert!(next.contains("\"original_range\":{\"start\":\"30\",\"end\":\"42\"}"));
    assert!(take(fcb_desk_read_passage_hit(desk, 2, generation, 0)).contains("DESK_STALE_QUERY"));
    let read = ok(fcb_desk_read_passage_hit(desk, 2, generation + 1, 0));
    assert!(read.contains("\"text\":\"NEEDLE needle\""));
    assert!(read.contains("\"matched_text\":\"needle\""));
    assert_eq!(field(&read, "additional_source_bytes_read"), 0);

    let needle: Vec<_> = "needle".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let raw = byte_query(desk, 2, generation + 2, 0, 16, 4096, &needle);
    assert_eq!(field(&raw, "matches_seen"), 2, "the same source occurrence belongs to two saved passages");
    assert_eq!(field(&raw, "excluded_passages"), 0);
    assert!(raw.contains("\"matched_text\":null"));
    let label = CString::new("Edited note").unwrap();
    ok(unsafe { fcb_desk_edit_observed_passage(desk, 2, 3, text_passage, 1,
        label.as_ptr(), b"personal text".as_ptr(), 13) });
    assert!(take(fcb_desk_read_passage_hit(desk, 3, generation + 2, 0)).contains("DESK_STALE_QUERY"));
    let retained = fcb_desk_read_passage_hit(desk, 3, generation + 2, 1);
    assert_eq!(fcb_desk_close(desk), 1);
    let saved = ok(retained);
    assert_eq!(field(&saved, "passage"), byte_passage);
    assert!(saved.contains("\"original_hex\":\"6e006500650064006c006500\""));
    assert!(saved.contains("\"text\":null"));
    assert!(saved.contains("\"source_reopened\":false"));
    assert!(!saved.contains("unrelated live replacement"));
}
