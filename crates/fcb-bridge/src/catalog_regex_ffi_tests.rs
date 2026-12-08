#![deny(unsafe_op_in_unsafe_fn)]

use super::*;
use super::super::reader_ffi::{fcb_reader_create, fcb_reader_info, fcb_reader_copy_range,
    fcb_reader_close, FFI_TEST_LOCK};
use std::{ffi::{CStr, CString, OsString}, fs, os::unix::ffi::OsStringExt,
    sync::atomic::{AtomicU64, Ordering}};

const GENERATION: u64 = 9_007_199_254_740_993;
fn take(pointer: *mut c_char) -> String {
    assert!(!pointer.is_null(), "expected bounded Regex JSON");
    let value = unsafe { CStr::from_ptr(pointer) }.to_str().unwrap().to_owned();
    unsafe { crate::fcb_free_string(pointer) }; value
}
fn root() -> std::path::PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let root = std::env::temp_dir().join(format!("fcb-catalog-regex-ffi-{}-{}-{}",
        std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
        NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&root).unwrap(); root
}
fn number(text: &str, key: &str) -> u64 {
    text.split_once(&format!("\"{key}\":\"")).unwrap().1.split('"').next().unwrap().parse().unwrap()
}
fn open(handle: u64, root: &CStr, pattern: &[u8], max_matches: u64) -> String {
    take(unsafe { fcb_catalog_regex_open_with_policy(handle, root.as_ptr(), GENERATION,
        pattern.as_ptr(), pattern.len() as u64, 0, std::ptr::null(), std::ptr::null(),
        0, std::ptr::null(), max_matches, 64 * 1024 * 1024, 1_048_576, 256 * 1024 * 1024, 0) })
}
fn drain(handle: u64) -> String {
    let mut report = take(fcb_catalog_regex_info(handle));
    for _ in 0..10_000 {
        assert!(report.contains("\"status\":\"ok\""), "{report}");
        if report.contains("\"more\":false") { return report; }
        report = take(fcb_catalog_regex_advance(handle, GENERATION, number(&report, "revision"), 16));
    }
    panic!("bounded C Regex search did not finish: {report}");
}

#[test]
fn raw_path_utf16_regex_captures_survive_file_replacement_and_search_retirement() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let root = root(); let path = root.join(OsString::from_vec(b"raw-\xff.txt".to_vec()));
    let source: Vec<u8> = "\u{feff}target\n".encode_utf16().flat_map(u16::to_be_bytes).collect();
    fs::write(&path, &source).unwrap();
    fs::write(root.join("raw-�.txt"), b"target\n").unwrap();
    let croot = CString::new(root.to_str().unwrap()).unwrap();
    let scope = CString::new(b"raw-\xff.txt".to_vec()).unwrap();
    let mut pattern = b"tar(get|pit)".to_vec();
    let handle = fcb_catalog_regex_create(); assert_ne!(handle, 0);
    let opened = take(unsafe { fcb_catalog_regex_open_with_policy(handle, croot.as_ptr(), GENERATION,
        pattern.as_ptr(), pattern.len() as u64, 0, std::ptr::null(), std::ptr::null(),
        2, scope.as_ptr(), 32, 64 * 1024 * 1024, 1_048_576, 256 * 1024 * 1024, 0) });
    assert!(opened.contains("\"schema\":\"fcb.catalog-regex/1\""), "{opened}");
    assert_eq!(number(&opened, "query_generation"), GENERATION);
    assert_eq!(number(&opened, "payload_bytes_read"), 0);
    assert!(opened.contains("\"scope_path_hex\":\"7261772dff2e747874\""));
    pattern.fill(b'x'); drop(scope);
    let report = drain(handle); let revision = number(&report, "revision");
    assert_eq!(number(&report, "matches_seen"), 1, "{report}");
    assert!(report.contains("\"search_complete\":true"));
    let page = take(fcb_catalog_regex_page(handle, GENERATION, revision, 0, 32));
    assert!(page.contains("\"matched_text\":\"target\""), "{page}");
    assert!(page.contains("\"encoding\":\"utf16be\""));
    assert!(page.contains("\"witness_complete\":true"));
    let reader = fcb_reader_create(); assert_ne!(reader, 0);
    assert!(take(fcb_catalog_regex_open_hit_reader(handle, reader, GENERATION, 1, 0))
        .contains("CATALOG_REGEX_STALE_REVISION"));
    assert!(take(fcb_reader_info(reader)).contains("READER_HANDLE_NOT_OPEN"));
    fs::write(path, b"replacement\n").unwrap();
    let receipt = take(fcb_catalog_regex_open_hit_reader(handle, reader, GENERATION, revision, 0));
    assert!(receipt.contains("\"activation_source\":\"retained-search-capture\""), "{receipt}");
    assert_eq!(number(&receipt, "reader_owner"), reader);
    assert!(receipt.contains("\"additional_source_bytes_read\":\"0\""));
    let pointer = fcb_catalog_regex_hit(handle, GENERATION, revision, 0);
    assert_eq!(fcb_catalog_regex_close(handle), 1);
    let hit = take(pointer);
    assert!(hit.contains("\"original_hex\":\"007400610072006700650074\""), "{hit}");
    let copied = take(fcb_reader_copy_range(reader, 0, source.len() as u64));
    let exact = source.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    assert!(copied.contains(&format!("\"original_hex\":\"{exact}\"")), "{copied}");
    assert_eq!(fcb_reader_close(reader), 1);
    assert_eq!(fcb_catalog_regex_cancel(handle), 0);
}

#[test]
fn wide_regex_match_keeps_its_full_range_and_count_only_keeps_no_sources() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let root = root(); fs::write(root.join("wide.txt"), b"x".repeat(20_000)).unwrap();
    let croot = CString::new(root.to_str().unwrap()).unwrap();
    let handle = fcb_catalog_regex_create();
    assert!(open(handle, &croot, b"x+", 1).contains("\"status\":\"ok\""));
    let report = drain(handle); let revision = number(&report, "revision");
    assert_eq!(number(&report, "matches_seen"), 1);
    assert!(report.contains("\"original_range\":{\"start\":\"0\",\"end\":\"20000\"}"), "{report}");
    assert!(report.contains("\"witness_range\":{\"start\":\"0\",\"end\":\"1024\"}"));
    assert!(report.contains("\"witness_complete\":false"));
    let reader = fcb_reader_create();
    let activation = take(fcb_catalog_regex_open_hit_reader(handle, reader, GENERATION, revision, 0));
    assert!(activation.contains("\"original_range\":{\"start\":\"0\",\"end\":\"20000\"}"));
    assert_eq!(fcb_catalog_regex_close(handle), 1);
    assert!(!take(fcb_reader_copy_range(reader, 0, 20_000)).contains("\"status\":\"error\""));
    assert_eq!(fcb_reader_close(reader), 1);
    let counts = fcb_catalog_regex_create();
    assert!(open(counts, &croot, b"x+", 0).contains("\"status\":\"ok\""));
    let report = drain(counts);
    assert_eq!(number(&report, "matches_seen"), 1);
    assert_eq!(number(&report, "retained_hits"), 0);
    assert_eq!(number(&report, "retained_source_bytes"), 0);
    assert!(report.contains("\"match_count_complete\":true"));
    assert_eq!(fcb_catalog_regex_close(counts), 1);
}

#[test]
fn invalid_scalars_refuse_before_foreign_pointer_reads_and_pattern_errors_allow_retry() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let handle = fcb_catalog_regex_create(); let reader = fcb_reader_create();
    assert_ne!(handle, reader);
    assert!(take(fcb_catalog_regex_info(reader)).contains("CATALOG_REGEX_HANDLE_UNKNOWN"));
    let dangling = std::ptr::NonNull::<u8>::dangling().as_ptr();
    for (generation, length, offset, kind, hits, bytes, calls, work, policy) in [
        (0, 1, 0, 0, 32, 1024, 1024, 1024, 0),
        (1, 0, 0, 0, 32, 1024, 1024, 1024, 0),
        (1, 1025, 0, 0, 32, 1024, 1024, 1024, 0),
        (1, 1, u64::MAX, 0, 32, 1024, 1024, 1024, 0),
        (1, 1, 0, 4, 32, 1024, 1024, 1024, 0),
        (1, 1, 0, 0, 257, 1024, 1024, 1024, 0),
        (1, 1, 0, 0, 32, 0, 1024, 1024, 0),
        (1, 1, 0, 0, 32, 1024, 1_048_577, 1024, 0),
        (1, 1, 0, 0, 32, 1024, 1024, 0, 0),
        (1, 1, 0, 0, 32, 1024, 1024, 4_294_967_297, 0),
        (1, 1, 0, 0, 32, 1024, 1024, 1024, 2),
    ] {
        let refused = take(unsafe { fcb_catalog_regex_open_with_policy(handle, dangling.cast(),
            generation, dangling, length, offset, dangling.cast(), dangling.cast(), kind,
            dangling.cast(), hits, bytes, calls, work, policy) });
        assert!(refused.contains("CATALOG_REGEX_HANDLE_INVALID_ARGUMENT"), "{refused}");
        assert!(refused.len() < 4096);
    }
    let root = root(); fs::write(root.join("a.txt"), b"target").unwrap();
    let croot = CString::new(root.to_str().unwrap()).unwrap();
    let invalid = open(handle, &croot, b"(?=target)", 32);
    assert!(invalid.contains("\"status\":\"error\"") && invalid.contains("REGEX_"), "{invalid}");
    assert!(take(fcb_catalog_regex_info(handle)).contains("CATALOG_REGEX_HANDLE_NOT_OPEN"));
    assert!(open(handle, &croot, b"tar(get|pit)", 32).contains("\"status\":\"ok\""));
    assert_eq!(number(&drain(handle), "matches_seen"), 1);
    assert_eq!(fcb_catalog_regex_close(handle), 1); assert_eq!(fcb_reader_close(reader), 1);
}

#[test]
fn public_header_names_and_rust_entrypoint_signatures_agree() {
    let _: extern "C" fn() -> u64 = fcb_catalog_regex_create;
    let _: unsafe extern "C" fn(u64, *const c_char, u64, *const u8, u64, u64,
        *const c_char, *const c_char, u64, *const c_char, u64, u64, u64, u64, u64) -> *mut c_char = fcb_catalog_regex_open_with_policy;
    let _: extern "C" fn(u64) -> *mut c_char = fcb_catalog_regex_info;
    let _: extern "C" fn(u64, u64, u64, u64) -> *mut c_char = fcb_catalog_regex_advance;
    let _: extern "C" fn(u64, u64, u64, u64, u64) -> *mut c_char = fcb_catalog_regex_page;
    let _: extern "C" fn(u64, u64, u64, u64) -> *mut c_char = fcb_catalog_regex_hit;
    let _: extern "C" fn(u64, u64, u64, u64, u64) -> *mut c_char = fcb_catalog_regex_open_hit_reader;
    let _: extern "C" fn(u64, u64) -> *mut c_char = fcb_catalog_regex_stop;
    let _: extern "C" fn(u64) -> u8 = fcb_catalog_regex_cancel;
    let _: extern "C" fn(u64) -> u8 = fcb_catalog_regex_close;
    let header = include_str!("../include/fcb_catalog_regex.h");
    for name in ["create", "open_with_policy", "info", "advance", "page", "hit", "open_hit_reader", "stop", "cancel", "close"] {
        assert_eq!(header.matches(&format!("fcb_catalog_regex_{name}(")).count(), 1);
    }
}
