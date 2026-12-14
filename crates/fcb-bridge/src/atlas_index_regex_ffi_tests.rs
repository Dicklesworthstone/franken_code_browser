#![deny(unsafe_op_in_unsafe_fn)]

use super::*;
use super::super::{fcb_atlas_search_step, fcb_atlas_search_page, fcb_atlas_search_open_reader};
use crate::atlas_ffi::{fcb_atlas_create, fcb_atlas_open, fcb_atlas_close};
use crate::reader_ffi::{fcb_reader_create, fcb_reader_copy_range, fcb_reader_close, FFI_TEST_LOCK};
use std::{ffi::{CStr, CString}, fs, path::PathBuf};

fn take(pointer: *mut c_char) -> String {
    assert!(!pointer.is_null());
    let text = unsafe { CStr::from_ptr(pointer) }.to_str().unwrap().to_owned();
    unsafe { crate::fcb_free_string(pointer) };
    text
}

fn workspace(files: &[(&str, &[u8])], index: u64) -> (PathBuf, u64) {
    // An uncovered gram index is still a complete captured source universe.
    workspace_with_grams(files, index, 0)
}
fn workspace_with_grams(files: &[(&str, &[u8])], index: u64, grams: u64) -> (PathBuf, u64) {
    workspace_with_limits(files, index, grams, 8192, 65536)
}
fn workspace_with_limits(files: &[(&str, &[u8])], index: u64, grams: u64,
    file_bytes: u64, source_bytes: u64) -> (PathBuf, u64) {
    let path = std::env::temp_dir().join(format!("fcb-index-regex-c-{}-{}", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    fs::create_dir_all(&path).unwrap();
    for (name, bytes) in files {
        let file = path.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, bytes).unwrap();
    }
    let root = CString::new(path.to_str().unwrap()).unwrap();
    let handle = fcb_atlas_create();
    assert_ne!(handle, 0);
    assert!(take(unsafe { fcb_atlas_open(handle, root.as_ptr(), 100) }).contains("\"status\":\"ok\""));
    let built = take(fcb_atlas_index_prepare(handle, index, 100, file_bytes, source_bytes, grams));
    assert!(built.contains("\"capture_complete\":true"), "{built}");
    (path, handle)
}

fn begin(handle: u64, generation: u64, index: u64, pattern: &CString,
    offset: u64, rows: u64, bytes: u64, work: u64) -> String {
    take(unsafe { fcb_atlas_search_indexed_begin_regex(handle, generation, index, pattern.as_ptr(),
        std::ptr::null(), std::ptr::null(), 0, std::ptr::null(), offset, rows, bytes, work) })
}

fn finish(handle: u64, generation: u64) -> String {
    for _ in 0..100 {
        let response = take(fcb_atlas_search_step(handle, generation));
        assert!(response.contains("\"status\":\"ok\""), "{response}");
        if response.contains("\"search_in_progress\":false") { return response; }
    }
    panic!("bounded indexed regex did not terminate");
}

#[test]
fn indexed_regex_skip_then_open_and_expand_the_retained_hit_after_atlas_close() {
    use crate::reader_ffi::fcb_reader_enclosing_block;
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let source = b"{foo(needle42)}";
    let (root, atlas) = workspace_with_grams(&[
        ("a.rs", b"unrelated"), ("b.rs", source), ("c.rs", b"other")], 1, 4096);
    fs::write(root.join("b.rs"), b"no brackets here").unwrap();
    let pattern = CString::new(r"needle\d+").unwrap();
    let admitted = begin(atlas, 2, 1, &pattern, 0, 1, source.len() as u64, 10_000);
    assert!(admitted.contains("\"regex_literal_probes\":\"1\""), "{admitted}");
    let result = finish(atlas, 2);
    for field in ["\"skipped_by_index\":\"2\"", "\"verified_files\":\"1\"",
        "\"match_count_complete\":true", "\"matches_seen\":\"1\"", "\"matched_text\":\"needle42\"",
        "\"original_range\":{\"start\":\"5\",\"end\":\"13\"}", "\"read_calls\":\"0\""] {
        assert!(result.contains(field), "missing {field}: {result}");
    }
    let reader = fcb_reader_create();
    let opened = take(fcb_atlas_search_open_reader(atlas, reader, 2, 1));
    assert!(opened.contains("\"source_reopened\":false"), "{opened}");
    assert_eq!(fcb_atlas_close(atlas), 1);
    let inner = take(fcb_reader_enclosing_block(reader, 5, 13));
    assert!(inner.contains("\"block_range\":{\"start\":\"4\",\"end\":\"14\"}"), "{inner}");
    let outer = take(fcb_reader_enclosing_block(reader, 4, 14));
    assert!(outer.contains("\"block_range\":{\"start\":\"0\",\"end\":\"15\"}"), "{outer}");
    assert!(outer.contains("\"additional_source_bytes_read\":\"0\""));
    assert_eq!(fcb_reader_close(reader), 1);
}

#[test]
fn c_indexed_regex_scopes_counts_and_pages_original_utf16_after_live_edits() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    const INDEX: u64 = 9_007_199_254_740_993;
    let bytes: Vec<_> = "\u{feff}cat1\0cat22".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let (root, handle) = workspace(&[("src/a.rs", &bytes), ("docs/a.rs", b"cat333")], INDEX);
    fs::write(root.join("src/a.rs"), b"unrelated current bytes").unwrap();
    fs::rename(root.join("docs/a.rs"), root.join("docs/moved.rs")).unwrap();
    let pattern = CString::new(r"cat[0-9]+\0?").unwrap();
    let extension = CString::new("rs").unwrap();
    let directory = CString::new("src").unwrap();
    let admitted = take(unsafe { fcb_atlas_search_indexed_begin_regex(handle, INDEX + 1, INDEX,
        pattern.as_ptr(), extension.as_ptr(), std::ptr::null(), 1, directory.as_ptr(),
        0, 1, 65536, 1_000_000) });
    for field in ["\"command\":\"begin-indexed-regex\"", "\"source_bytes_read\":\"0\"",
        "\"index_generation\":\"9007199254740993\"", "\"eligible_files\":\"1\""] {
        assert!(admitted.contains(field), "missing {field}: {admitted}");
    }
    // The foreign pattern need not survive admission.
    let mut expired = pattern.into_bytes_with_nul();
    expired.fill(b'x');
    let first = finish(handle, INDEX + 1);
    for field in ["\"search_strategy\":\"retained-capture-regex\"", "\"count_all_matches\":true",
        "\"matches_seen\":\"2\"", "\"retained_hits\":\"1\"", "\"truncated\":true",
        "\"match_count_complete\":true", "\"source_occurrence_id\":\"1\"",
        "\"matched_text\":\"cat1\\u0000\"", "\"original_hex\":\"63006100740031000000\"",
        "\"source_bytes_read\":\"0\"", "\"read_calls\":\"0\"", "\"skipped_by_index\":\"0\""] {
        assert!(first.contains(field), "missing {field}: {first}");
    }
    let pattern = CString::new(r"cat[0-9]+\0?").unwrap();
    let admitted = take(unsafe { fcb_atlas_search_indexed_begin_regex(handle, INDEX + 2, INDEX,
        pattern.as_ptr(), extension.as_ptr(), std::ptr::null(), 1, directory.as_ptr(),
        1, 1, 65536, 1_000_000) });
    assert!(admitted.contains("\"status\":\"ok\""), "{admitted}");
    let later = finish(handle, INDEX + 2);
    for field in ["\"result_offset\":\"1\"", "\"skipped_matches\":\"1\"",
        "\"matches_seen\":\"2\"", "\"source_occurrence_id\":\"2\"",
        "\"matched_text\":\"cat22\"", "\"original_hex\":\"63006100740032003200\""] {
        assert!(later.contains(field), "missing {field}: {later}");
    }
    let reader = fcb_reader_create();
    assert_ne!(reader, 0);
    let opened = take(fcb_atlas_search_open_reader(handle, reader, INDEX + 2, 1));
    assert!(opened.contains("\"source_reopened\":false"), "{opened}");
    let owned_page = fcb_atlas_search_page(handle, INDEX + 2, 0, 64);
    assert!(take(fcb_atlas_index_clear(handle, INDEX + 3)).contains("\"status\":\"ok\""));
    assert_eq!(fcb_atlas_close(handle), 1);
    assert!(take(owned_page).contains("\"matched_text\":\"cat22\""));
    let copied = take(fcb_reader_copy_range(reader, 12, 22));
    assert!(copied.contains("\"original_hex\":\"63006100740032003200\""), "{copied}");
    assert_eq!(fcb_reader_close(reader), 1);
}

#[test]
fn c_large_index_finite_handoff_survives_unbounded_partial_search_index_clear_and_close() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let mut original = vec![b'x'; 2 * 1024 * 1024];
    original[17..25].copy_from_slice(b"needle12");
    let late = original.len() - 8;
    original[late..].copy_from_slice(b"needle34");
    let (root, handle) = workspace_with_limits(&[("a.rs", &original), ("b.rs", b"needle56")],
        1, 4096, 32 * 1024 * 1024, 4 * 1024 * 1024);
    let index = take(fcb_atlas_index_info(handle));
    for field in ["\"captured_files\":\"2\"", "\"unavailable_files\":\"0\"",
        "\"indexed_files\":\"1\"", "\"uncovered_files\":\"1\""] {
        assert!(index.contains(field), "missing {field}: {index}");
    }
    fs::write(root.join("a.rs"), b"changed large live source").unwrap();
    fs::write(root.join("b.rs"), b"changed small live source").unwrap();
    let finite = CString::new(r"needle\d{2}").unwrap();
    let admitted = begin(handle, 2, 1, &finite, 1, 1, 4 * 1024 * 1024, 67_108_864);
    assert!(admitted.contains("\"status\":\"ok\""), "{admitted}");
    let found = finish(handle, 2);
    for field in ["\"matcher_strategy\":\"streamed-complete-capture\"",
        "\"max_regex_source_bytes\":\"33554432\"", "\"max_match_scalars\":\"8\"",
        "\"search_complete\":true", "\"match_count_complete\":true",
        "\"matches_seen\":\"3\"", "\"retained_hits\":\"1\"", "\"fallback_files\":\"1\"",
        "\"source_occurrence_id\":\"2\"", "\"matched_text\":\"needle34\"",
        "\"source_bytes_read\":\"0\"", "\"read_calls\":\"0\"", "\"source_limited_files\":\"0\""] {
        assert!(found.contains(field), "missing {field}: {found}");
    }
    let range = format!("\"original_range\":{{\"start\":\"{late}\",\"end\":\"{}\"}}", original.len());
    assert!(found.contains(&range), "{found}");
    let reader = fcb_reader_create();
    assert_ne!(reader, 0);
    let opened = take(fcb_atlas_search_open_reader(handle, reader, 2, 1));
    assert!(opened.contains("\"status\":\"ok\""), "{opened}");
    assert!(opened.contains("\"source_reopened\":false"), "{opened}");
    let owned_page = fcb_atlas_search_page(handle, 2, 0, 1);

    let unbounded = CString::new(r"needle\d+").unwrap();
    let admitted = begin(handle, 3, 1, &unbounded, 0, 1, 4 * 1024 * 1024, 67_108_864);
    assert!(admitted.contains("\"status\":\"ok\""), "{admitted}");
    let partial = finish(handle, 3);
    for field in ["\"matcher_strategy\":\"bounded-complete-capture\"",
        "\"max_regex_source_bytes\":\"1048576\"", "\"max_match_scalars\":null",
        "\"search_complete\":false", "\"match_count_complete\":false",
        "\"source_limited_files\":\"1\"", "\"unavailable_files\":\"1\"",
        "\"examined_files\":\"2\"", "\"scanned_files\":\"1\"", "\"verified_files\":\"1\"",
        "\"skipped_by_index\":\"0\"", "\"scoped_capture_unavailable_files\":\"0\"",
        "\"pending_files\":\"0\"", "\"verification_source_bytes\":\"8\"",
        "\"scanned_input_bytes\":\"8\"", "\"source_bytes_read\":\"0\"", "\"read_calls\":\"0\"",
        "\"matches_seen\":\"1\"", "\"matched_text\":\"needle56\"", "\"reason\":\"FILE_BYTE_LIMIT\""] {
        assert!(partial.contains(field), "missing {field}: {partial}");
    }
    assert!(take(fcb_atlas_index_clear(handle, 4)).contains("\"status\":\"ok\""));
    assert_eq!(fcb_atlas_close(handle), 1);
    assert!(take(owned_page).contains(&range));
    let copied = take(fcb_reader_copy_range(reader, late as u64, original.len() as u64));
    assert!(copied.contains("\"original_hex\":\"6e6565646c653334\""), "{copied}");
    assert_eq!(fcb_reader_close(reader), 1);
}

#[test]
fn c_indexed_regex_count_only_and_byte_work_limits_have_separate_coverage() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (_, handle) = workspace(&[("a.rs", b"a1 a22 a333")], 1);
    let pattern = CString::new(r"a\d+").unwrap();
    assert!(begin(handle, 2, 1, &pattern, 0, 0, 65536, 1_000_000).contains("\"status\":\"ok\""));
    let counted = finish(handle, 2);
    for field in ["\"matches_seen\":\"3\"", "\"retained_hits\":\"0\"",
        "\"match_count_complete\":true", "\"search_complete\":true", "\"truncated\":true"] {
        assert!(counted.contains(field), "missing {field}: {counted}");
    }
    assert!(begin(handle, 3, 1, &pattern, 0, 10, 0, 1_000_000).contains("\"status\":\"ok\""));
    let no_bytes = finish(handle, 3);
    assert!(no_bytes.contains("verification-byte-limit"), "{no_bytes}");
    assert!(no_bytes.contains("\"match_count_complete\":false"), "{no_bytes}");
    assert!(begin(handle, 4, 1, &pattern, 0, 10, 65536, 0).contains("\"status\":\"ok\""));
    let no_work = finish(handle, 4);
    for field in ["verification-work-limit", "\"matches_seen\":\"0\"",
        "\"match_count_complete\":false", "\"source_bytes_read\":\"0\""] {
        assert!(no_work.contains(field), "missing {field}: {no_work}");
    }
    assert_eq!(fcb_atlas_close(handle), 1);
}

#[test]
fn c_indexed_regex_rejects_bounded_foreign_inputs_and_keeps_accepted_results() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (_, handle) = workspace(&[("a.rs", b"cat1")], 1);
    let pattern = CString::new(r"cat\d+").unwrap();
    assert!(begin(handle, 2, 1, &pattern, 0, 10, 65536, 1_000_000).contains("\"status\":\"ok\""));
    finish(handle, 2);
    for (generation, invalid, code) in [(3, "", "REGEX_EMPTY"), (4, "[", "REGEX_SYNTAX"),
        (5, "(?i)cat", "REGEX_UNSUPPORTED_SYNTAX"), (6, "a*", "REGEX_NULLABLE_PATTERN")] {
        let invalid = CString::new(invalid).unwrap();
        let error = begin(handle, generation, 1, &invalid, 0, 10, 65536, 1_000_000);
        assert!(error.contains(code), "{error}");
        assert!(take(fcb_atlas_search_page(handle, 2, 0, 64)).contains("\"matched_text\":\"cat1\""));
    }
    let invalid_utf8 = [0xff_u8, 0];
    let unterminated = [b'x'; 1025];
    for pointer in [std::ptr::null(), invalid_utf8.as_ptr().cast(), unterminated.as_ptr().cast()] {
        let error = take(unsafe { fcb_atlas_search_indexed_begin_regex(handle, 7, 1, pointer,
            std::ptr::null(), std::ptr::null(), 0, std::ptr::null(), 0, 10, 65536, 1_000_000) });
        assert!(error.contains("INVALID_ARGUMENT"), "{error}");
    }
    // Foreign refusals did not consume the next host generation.
    assert!(begin(handle, 7, 1, &pattern, 0, 10, 65536, 1_000_000).contains("\"status\":\"ok\""));
    finish(handle, 7);
    for (generation, rows, bytes, work) in [(8, 4097, 65536, 1_000_000),
        (9, 10, 33_554_433, 1_000_000), (10, 10, 65536, 1_073_741_825)] {
        let error = begin(handle, generation, 1, &pattern, 0, rows, bytes, work);
        assert!(error.contains("INVALID_LIMITS"), "{error}");
        assert!(take(fcb_atlas_search_page(handle, 7, 0, 64)).contains("\"matched_text\":\"cat1\""));
    }
    assert_eq!(fcb_atlas_close(handle), 1);
    let unknown = begin(handle, 11, 1, &pattern, 0, 10, 65536, 1_000_000);
    assert!(unknown.contains("\"status\":\"error\""), "{unknown}");
    assert!(!unknown.contains("cat1"));
}

#[test]
fn indexed_regex_public_signature_and_declaration_match() {
    let _: unsafe extern "C" fn(u64, u64, u64, *const c_char, *const c_char, *const c_char,
        u64, *const c_char, u64, u64, u64, u64) -> *mut c_char = fcb_atlas_search_indexed_begin_regex;
    let header = include_str!("../include/fcb_atlas_index.h");
    assert_eq!(header.matches("char *fcb_atlas_search_indexed_begin_regex(").count(), 1);
    assert!(header.contains("retained-capture-regex"));
    assert!(header.contains("fcb_atlas_regex.h"));
}
