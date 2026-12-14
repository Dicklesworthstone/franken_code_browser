#![deny(unsafe_op_in_unsafe_fn)]

use super::*;
use super::super::{fcb_atlas_search_begin_live_window, fcb_atlas_search_step,
    fcb_atlas_search_page, fcb_atlas_search_open_reader};
use crate::atlas_ffi::{fcb_atlas_create, fcb_atlas_open, fcb_atlas_close};
use crate::reader_ffi::{fcb_reader_create, fcb_reader_copy_range, fcb_reader_close, FFI_TEST_LOCK};
use std::{ffi::{CStr, CString}, fs, path::PathBuf};

fn take(pointer: *mut c_char) -> String {
    assert!(!pointer.is_null());
    let result = unsafe { CStr::from_ptr(pointer) }.to_str().unwrap().to_owned();
    unsafe { crate::fcb_free_string(pointer) };
    result
}

fn workspace(files: &[(&str, &[u8])]) -> (PathBuf, u64) {
    let root = std::env::temp_dir().join(format!("fcb-atlas-regex-c-{}-{}", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    fs::create_dir_all(&root).unwrap();
    for (name, bytes) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    let path = CString::new(root.to_str().unwrap()).unwrap();
    let handle = fcb_atlas_create();
    assert_ne!(handle, 0);
    let opened = take(unsafe { fcb_atlas_open(handle, path.as_ptr(), 100) });
    assert!(opened.contains("\"status\":\"ok\""), "{opened}");
    (root, handle)
}

fn begin(handle: u64, generation: u64, pattern: &CString, rows: u64, work: u64) -> String {
    take(unsafe { fcb_atlas_search_begin_regex(handle, generation, pattern.as_ptr(),
        std::ptr::null(), std::ptr::null(), 0, std::ptr::null(),
        rows, 100, 8192, 65536, work, 0) })
}

fn finish(handle: u64, generation: u64) -> String {
    for _ in 0..100 {
        let response = take(fcb_atlas_search_step(handle, generation));
        assert!(response.contains("\"status\":\"ok\""), "{response}");
        if response.contains("\"search_in_progress\":false") { return response; }
    }
    panic!("bounded regex did not finish");
}

#[test]
fn c_regex_counts_variable_utf16_matches_and_replays_exact_captures_after_changes() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let bytes: Vec<_> = "\u{feff}cat1\0cat22".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let (root, handle) = workspace(&[("src/a.rs", &bytes), ("docs/a.rs", b"cat333")]);
    let pattern = CString::new(r"cat[0-9]+\0?").unwrap();
    let extension = CString::new("rs").unwrap();
    let directory = CString::new("src").unwrap();
    let admitted = take(unsafe { fcb_atlas_search_begin_regex(handle, 1, pattern.as_ptr(),
        extension.as_ptr(), std::ptr::null(), 1, directory.as_ptr(),
        1, 100, 8192, 65536, 1_000_000, 0) });
    assert!(admitted.contains("\"status\":\"ok\""), "{admitted}");
    assert!(admitted.contains("\"source_bytes_read\":\"0\""), "{admitted}");
    // The call has copied its input and retained the compiled pattern.
    let mut expired_pattern = pattern.into_bytes_with_nul();
    expired_pattern.fill(b'x');
    let found = finish(handle, 1);
    for field in ["\"requested_mode\":\"regex\"", "\"realized_mode\":\"decoded-text-regex\"",
        "\"query_syntax\":\"fcb-bounded-regex/1\"", "\"match_policy\":\"leftmost-longest-nonoverlapping\"",
        "\"matches_seen\":\"2\"", "\"retained_hits\":\"1\"", "\"match_count_complete\":true",
        "\"search_complete\":true", "\"truncated\":true", "\"source_occurrence_id\":\"1\"",
        "\"matched_text\":\"cat1\\u0000\"", "\"original_hex\":\"63006100740031000000\""] {
        assert!(found.contains(field), "missing {field}: {found}");
    }

    fs::write(root.join("src/a.rs"), b"replacement with no matching text").unwrap();
    let admitted = take(fcb_atlas_search_begin_live_window(handle, 2, 1, 1, 1, 1));
    assert!(admitted.contains("\"status\":\"ok\""), "{admitted}");
    let later = finish(handle, 2);
    for field in ["\"source_bytes_read\":\"0\"", "\"source_occurrence_id\":\"2\"",
        "\"matched_text\":\"cat22\"", "\"original_hex\":\"63006100740032003200\""] {
        assert!(later.contains(field), "missing {field}: {later}");
    }
    let reader = fcb_reader_create();
    assert_ne!(reader, 0);
    let opened = take(fcb_atlas_search_open_reader(handle, reader, 2, 1));
    assert!(opened.contains("\"source_reopened\":false"), "{opened}");
    let owned_page = fcb_atlas_search_page(handle, 2, 0, 100);
    assert_eq!(fcb_atlas_close(handle), 1);
    assert!(take(owned_page).contains("\"matched_text\":\"cat22\""));
    let copied = take(fcb_reader_copy_range(reader, 12, 22));
    assert!(copied.contains("\"original_hex\":\"63006100740032003200\""), "{copied}");
    assert_eq!(fcb_reader_close(reader), 1);
}

#[test]
fn c_finite_regex_replays_large_utf16_and_hands_exact_late_bytes_to_an_independent_reader() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    for little_endian in [true, false] {
        let encode = |text: &str| -> Vec<u8> {
            text.encode_utf16().flat_map(|unit| if little_endian {
                unit.to_le_bytes()
            } else { unit.to_be_bytes() }).collect()
        };
        let prefix = format!("\u{feff}needle12 {}😀", "界".repeat(600_000));
        let late = encode(&prefix).len() as u64;
        let matched = encode("needle34\0");
        let original = encode(&format!("{prefix}needle34\0"));
        assert!(original.len() > 1024 * 1024);
        let witness: String = matched.iter().map(|byte| format!("{byte:02x}")).collect();
        let (root, handle) = workspace(&[("source.rs", &original)]);
        let pattern = CString::new(r"needle\d{2}\0?").unwrap();
        let admitted = take(unsafe { fcb_atlas_search_begin_regex(handle, 1, pattern.as_ptr(),
            std::ptr::null(), std::ptr::null(), 0, std::ptr::null(),
            1, 100, 32 * 1024 * 1024, 4 * 1024 * 1024, 67_108_864, 0) });
        for field in ["\"status\":\"ok\"", "\"source_bytes_read\":\"0\"",
            "\"matcher_strategy\":\"streamed-complete-capture\"", "\"max_match_scalars\":\"9\"",
            "\"max_regex_source_bytes\":\"33554432\"", "\"max_verification_step_bytes\":\"33554432\""] {
            assert!(admitted.contains(field), "missing {field}: {admitted}");
        }
        // No foreign borrow survives the call, including for the large path.
        let mut expired_pattern = pattern.into_bytes_with_nul();
        expired_pattern.fill(b'x');
        let first = finish(handle, 1);
        for field in ["\"search_complete\":true", "\"match_count_complete\":true",
            "\"matches_seen\":\"2\"", "\"retained_hits\":\"1\"",
            "\"source_occurrence_id\":\"1\"", "\"source_limited_files\":\"0\""] {
            assert!(first.contains(field), "missing {field}: {first}");
        }
        assert!(first.contains(&format!("\"source_bytes_read\":\"{}\"", original.len())), "{first}");
        assert!(first.contains(&format!("\"scanned_input_bytes\":\"{}\"", original.len())), "{first}");
        fs::write(root.join("source.rs"), b"changed live source without a match").unwrap();

        let admitted = take(fcb_atlas_search_begin_live_window(handle, 2, 1, 1, 1, 1));
        assert!(admitted.contains("\"status\":\"ok\""), "{admitted}");
        let later = finish(handle, 2);
        for field in ["\"source_bytes_read\":\"0\"", "\"read_calls\":\"0\"",
            "\"matches_seen\":\"2\"", "\"source_occurrence_id\":\"2\"",
            "\"matched_text\":\"needle34\\u0000\""] {
            assert!(later.contains(field), "missing {field}: {later}");
        }
        let range = format!("\"original_range\":{{\"start\":\"{late}\",\"end\":\"{}\"}}",
            late + matched.len() as u64);
        assert!(later.contains(&range), "{later}");
        assert!(later.contains(&format!("\"original_hex\":\"{witness}\"")), "{later}");
        let reader = fcb_reader_create();
        assert_ne!(reader, 0);
        let opened = take(fcb_atlas_search_open_reader(handle, reader, 2, 1));
        assert!(opened.contains("\"status\":\"ok\""), "{opened}");
        assert!(opened.contains("\"source_reopened\":false"), "{opened}");
        let owned_page = fcb_atlas_search_page(handle, 2, 0, 1);
        assert_eq!(fcb_atlas_close(handle), 1);
        assert!(take(owned_page).contains(&range));
        let copied = take(fcb_reader_copy_range(reader, late, late + matched.len() as u64));
        assert!(copied.contains(&format!("\"original_hex\":\"{witness}\"")), "{copied}");
        assert_eq!(fcb_reader_close(reader), 1);
    }
}

#[test]
fn c_regex_count_only_and_work_exhaustion_have_independent_coverage() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (_, handle) = workspace(&[("a.rs", b"a1 a22 a333")]);
    let pattern = CString::new(r"a\d+").unwrap();
    assert!(begin(handle, 1, &pattern, 0, 1_000_000).contains("\"status\":\"ok\""));
    let counted = finish(handle, 1);
    for field in ["\"matches_seen\":\"3\"", "\"retained_hits\":\"0\"",
        "\"match_count_complete\":true", "\"search_complete\":true", "\"truncated\":true"] {
        assert!(counted.contains(field), "missing {field}: {counted}");
    }
    let no_captures = take(fcb_atlas_search_begin_live_window(handle, 2, 1, 1, 0, 1));
    assert!(no_captures.contains("\"status\":\"error\""), "{no_captures}");
    assert!(begin(handle, 3, &pattern, 10, 0).contains("\"status\":\"ok\""));
    let exhausted = finish(handle, 3);
    for field in ["\"matches_seen\":\"0\"", "\"match_count_complete\":false",
        "\"search_complete\":false", "verification-work-limit"] {
        assert!(exhausted.contains(field), "missing {field}: {exhausted}");
    }
    assert_eq!(fcb_atlas_close(handle), 1);
}

#[test]
fn c_regex_refusals_preserve_the_accepted_query_and_bound_foreign_reads() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (_, handle) = workspace(&[("a.rs", b"cat1")]);
    let pattern = CString::new(r"cat\d+").unwrap();
    assert!(begin(handle, 1, &pattern, 10, 1_000_000).contains("\"status\":\"ok\""));
    finish(handle, 1);
    for (generation, invalid, code) in [(2, "", "REGEX_EMPTY"),
        (3, "[", "REGEX_SYNTAX"), (4, "(?i)cat", "REGEX_UNSUPPORTED_SYNTAX"),
        (5, "a*", "REGEX_NULLABLE_PATTERN")] {
        let invalid = CString::new(invalid).unwrap();
        let error = begin(handle, generation, &invalid, 10, 1_000_000);
        assert!(error.contains(code), "{error}");
        let accepted = take(fcb_atlas_search_page(handle, 1, 0, 100));
        assert!(accepted.contains("\"matched_text\":\"cat1\""), "{accepted}");
    }
    let invalid_utf8 = [0xff_u8, 0];
    let unterminated = [b'x'; MAX_REGEX_PATTERN_BYTES + 1];
    for pointer in [std::ptr::null(), invalid_utf8.as_ptr().cast(), unterminated.as_ptr().cast()] {
        let error = take(unsafe { fcb_atlas_search_begin_regex(handle, 6, pointer,
            std::ptr::null(), std::ptr::null(), 0, std::ptr::null(),
            10, 100, 8192, 65536, 1_000_000, 0) });
        assert!(error.contains("INVALID_ARGUMENT"), "{error}");
    }
    let flags = take(unsafe { fcb_atlas_search_begin_regex(handle, 6, pattern.as_ptr(),
        std::ptr::null(), std::ptr::null(), 0, std::ptr::null(),
        10, 100, 8192, 65536, 1_000_000, 1) });
    assert!(flags.contains("INVALID_ARGUMENT"), "{flags}");
    // Rejected foreign input did not enter host generation admission.
    assert!(begin(handle, 6, &pattern, 10, 1_000_000).contains("\"status\":\"ok\""));
    assert!(finish(handle, 6).contains("\"matches_seen\":\"1\""));
    assert_eq!(fcb_atlas_close(handle), 1);
}

#[test]
fn regex_public_abi_and_bounded_pattern_contract_agree() {
    let _: unsafe extern "C" fn(u64, u64, *const c_char, *const c_char, *const c_char,
        u64, *const c_char, u64, u64, u64, u64, u64, u64) -> *mut c_char = fcb_atlas_search_begin_regex;
    let header = include_str!("../include/fcb_atlas_regex.h");
    assert_eq!(header.matches("char *fcb_atlas_search_begin_regex(").count(), 1);
    assert!(header.contains("FCB_ATLAS_REGEX_MAX_TRANSITIONS UINT64_C(1073741824)"));
    let limit = CString::new("x".repeat(MAX_REGEX_PATTERN_BYTES)).unwrap();
    assert_eq!(unsafe { bounded_pattern(limit.as_ptr()) }.unwrap().len(), MAX_REGEX_PATTERN_BYTES);
    let unterminated = [b'x'; MAX_REGEX_PATTERN_BYTES + 1];
    assert_eq!(unsafe { bounded_pattern(unterminated.as_ptr().cast()) }.err(), Some(AccessError::InvalidArgument));
    let empty = CString::new("").unwrap();
    assert_eq!(unsafe { bounded_pattern(empty.as_ptr()) }.unwrap(), "");
}
