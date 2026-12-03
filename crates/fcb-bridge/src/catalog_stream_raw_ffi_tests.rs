#![deny(unsafe_op_in_unsafe_fn)]

use super::*;
use crate::reader_ffi::FFI_TEST_LOCK;
use std::{ffi::{CStr, CString, OsString}, fs, os::unix::ffi::OsStringExt,
    path::PathBuf, sync::atomic::{AtomicU64, Ordering}};

fn take(pointer: *mut c_char) -> String {
    assert!(!pointer.is_null());
    let text = unsafe { CStr::from_ptr(pointer) }.to_str().unwrap().to_owned();
    unsafe { crate::fcb_free_string(pointer) }; text
}
fn field(text: &str, key: &str) -> u64 {
    text.split_once(&format!("\"{key}\":\"")).unwrap().1.split('"').next().unwrap().parse().unwrap()
}
fn fixture() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("fcb-catalog-raw-ffi-{}-{stamp}-{}",
        std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&root).unwrap(); root
}
const GENERATION: u64 = 9_007_199_254_740_993;
fn open(handle: u64, root: &CStr, query: &[u8], limit: u64, start: u64) -> String {
    take(unsafe { fcb_catalog_stream_open_raw(handle, root.as_ptr(), GENERATION,
        query.as_ptr(), query.len() as u64, 1, start, std::ptr::null(), std::ptr::null(),
        0, std::ptr::null(), limit, 4 * 1024 * 1024, 4096) })
}
fn drain(handle: u64) -> String {
    let mut result = take(fcb_catalog_stream_info(handle));
    for _ in 0..10_000 {
        assert!(result.contains("\"status\":\"ok\""), "{result}");
        if result.contains("\"more\":false") { return result; }
        result = take(fcb_catalog_stream_advance(handle, GENERATION, field(&result, "revision"), 256));
    }
    panic!("bounded raw query did not finish: {result}");
}

#[test]
fn catalog_raw_c_keeps_binary_scopes_window_counts_and_owned_witness_after_close() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let root = fixture();
    let directory = root.join(OsString::from_vec(b"src-\xff".to_vec())); fs::create_dir(&directory).unwrap();
    let file = directory.join("data.bin"); fs::write(&file, [0, 255, 0, 255, 0, 255]).unwrap();
    fs::create_dir(root.join(OsString::from_vec(b"src-\xff-old".to_vec()))).unwrap();
    fs::write(root.join(OsString::from_vec(b"src-\xff-old".to_vec())).join("decoy.bin"), [0, 255]).unwrap();
    let croot = CString::new(root.to_str().unwrap()).unwrap();
    let handle = fcb_catalog_stream_create(); assert_ne!(handle, 0);
    let path = CString::new(b"src-\xff".to_vec()).unwrap(); let mut query = [0, 255];
    let initial = take(unsafe { fcb_catalog_stream_open_raw(handle, croot.as_ptr(), GENERATION,
        query.as_ptr(), 2, 1, 1, std::ptr::null(), std::ptr::null(), 1, path.as_ptr(),
        1, 4096, 4096) });
    assert!(initial.contains("\"status\":\"ok\""), "{initial}");
    assert_eq!(field(&initial, "query_generation"), GENERATION);
    assert_eq!(field(&initial, "payload_bytes_read"), 0);
    assert!(initial.contains("\"needle\":null"));
    query.fill(42);
    let report = drain(handle); let revision = field(&report, "revision");
    assert!(report.contains("\"needle_hex\":\"00ff\""), "{report}");
    assert_eq!(field(&report, "needle_bytes"), 2);
    assert_eq!(field(&report, "matches_seen"), 3);
    assert_eq!(field(&report, "skipped_matches"), 1);
    assert_eq!(field(&report, "retained_hits"), 1);
    assert_eq!(field(&report, "unsupported_files"), 0);
    assert!(report.contains("\"search_complete\":true"));
    assert!(report.contains("\"page_has_more_matches\":true"));
    assert!(report.contains("\"scope_path_hex\":\"7372632dff\""));
    assert!(take(fcb_catalog_stream_page(handle, GENERATION, revision, 0, 32))
        .contains("\"mode\":\"exact-raw-bytes\""));
    fs::write(file, b"changed after acceptance").unwrap();
    let pointer = fcb_catalog_stream_hit(handle, GENERATION, revision, 0);
    assert_eq!(fcb_catalog_stream_close(handle), 1);
    let hit = take(pointer);
    assert!(hit.contains("\"original_range\":{\"start\":\"2\",\"end\":\"4\"}"), "{hit}");
    assert!(hit.contains("\"original_hex\":\"00ff\""));
    assert!(hit.contains("\"encoding\":\"raw-bytes\""));
    assert!(hit.contains("\"text\":null"));
    assert!(hit.contains("encoding-unavailable"));
    assert!(hit.contains("\"additional_source_bytes_read\":\"0\""));
}

#[test]
fn catalog_raw_c_incremental_retry_pause_and_stop_preserve_finalized_evidence() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let root = fixture(); fs::write(root.join("a.bin"), [0, 255]).unwrap();
    fs::write(root.join("z.bin"), vec![0; 1024 * 1024]).unwrap();
    let croot = CString::new(root.to_str().unwrap()).unwrap();
    let handle = fcb_catalog_stream_create(); assert_ne!(handle, 0);
    let mut report = open(handle, &croot, &[0, 255], 32, 0);
    for _ in 0..100 {
        assert!(report.contains("\"status\":\"ok\""), "{report}");
        if field(&report, "retained_hits") == 1 { break; }
        let predecessor = field(&report, "revision");
        let next = take(fcb_catalog_stream_advance(handle, GENERATION, predecessor, 1));
        assert_eq!(next, take(fcb_catalog_stream_advance(handle, GENERATION, predecessor, 1)));
        report = next;
    }
    assert_eq!(field(&report, "retained_hits"), 1, "{report}");
    assert!(report.contains("\"more\":true"), "{report}");
    let revision = field(&report, "revision");
    let paused = take(fcb_catalog_stream_hit(handle, GENERATION, revision, 0));
    assert!(paused.contains("\"original_hex\":\"00ff\""));
    assert_eq!(field(&take(fcb_catalog_stream_info(handle)), "revision"), revision);
    fs::write(root.join("a.bin"), b"different live bytes").unwrap();
    let stopped = take(fcb_catalog_stream_stop(handle, GENERATION));
    assert!(stopped.contains("\"stop_reason\":\"user-stopped\""), "{stopped}");
    assert!(stopped.contains("\"search_complete\":false"));
    let retained = take(fcb_catalog_stream_hit(handle, GENERATION, field(&stopped, "revision"), 0));
    assert!(retained.contains("\"original_hex\":\"00ff\""));
    assert_eq!(fcb_catalog_stream_close(handle), 1);
}

#[test]
fn catalog_raw_c_preserves_discovery_policies_and_text_abi_semantics() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let root = fixture(); fs::write(root.join(".gitignore"), b"ignored.bin\n").unwrap();
    fs::write(root.join("visible.bin"), [0, 255]).unwrap();
    fs::write(root.join("ignored.bin"), [0, 255]).unwrap();
    fs::create_dir(root.join("target")).unwrap(); fs::write(root.join("target/generated.bin"), [0, 255]).unwrap();
    fs::create_dir(root.join(".fcb-cache")).unwrap(); fs::write(root.join(".fcb-cache/private.bin"), [0, 255]).unwrap();
    let croot = CString::new(root.to_str().unwrap()).unwrap();
    let extension = CString::new("bin").unwrap(); let query = [0, 255];
    for (policy, expected) in [(0, 1), (1, 3)] {
        let handle = fcb_catalog_stream_create(); assert_ne!(handle, 0);
        let initial = take(unsafe { fcb_catalog_stream_open_raw_with_policy(handle, croot.as_ptr(), GENERATION,
            query.as_ptr(), 2, 1, 0, extension.as_ptr(), std::ptr::null(), 0, std::ptr::null(),
            32, 4096, 4096, policy) });
        assert!(initial.contains("\"status\":\"ok\""), "{initial}");
        assert_eq!(field(&initial, "payload_bytes_read"), 0);
        let report = drain(handle);
        assert_eq!(field(&report, "matches_seen"), expected, "{report}");
        if policy == 1 { assert!(report.contains("all-regular-files/no-rule-files-v1")); }
        assert_eq!(fcb_catalog_stream_close(handle), 1);
    }
    let handle = fcb_catalog_stream_create(); assert_ne!(handle, 0);
    let invalid_text = take(unsafe { fcb_catalog_stream_open(handle, croot.as_ptr(), GENERATION,
        query.as_ptr(), 2, 0, 1, 1, 0, std::ptr::null(), std::ptr::null(), 0,
        std::ptr::null(), 32, 4096, 4096) });
    assert!(invalid_text.contains("CATALOG_STREAM_HANDLE_INVALID_ARGUMENT"));
    assert!(take(fcb_catalog_stream_info(handle)).contains("CATALOG_STREAM_HANDLE_NOT_OPEN"));
    assert!(open(handle, &croot, &query, 32, 0).contains("\"status\":\"ok\""));
    assert_eq!(field(&drain(handle), "matches_seen"), 1);
    assert_eq!(fcb_catalog_stream_close(handle), 1);
}

#[test]
fn catalog_raw_c_scalar_bounds_precede_foreign_reads_and_leave_handle_reusable() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let handle = fcb_catalog_stream_create(); assert_ne!(handle, 0);
    let dangling = std::ptr::NonNull::<u8>::dangling().as_ptr();
    for (generation, length, counted, start, kind, hits, bytes, calls, policy) in [
        (0, 1, 1, 0, 0, 32, 1024, 1024, 0), (1, 0, 1, 0, 0, 32, 1024, 1024, 0),
        (1, 1025, 1, 0, 0, 32, 1024, 1024, 0), (1, u64::MAX, 1, 0, 0, 32, 1024, 1024, 0),
        (1, 1, 2, 0, 0, 32, 1024, 1024, 0), (1, 1, 1, u64::MAX, 0, 32, 1024, 1024, 0),
        (1, 1, 1, u64::MAX - 32, 0, 32, 1024, 1024, 0), (1, 1, 1, 0, 4, 32, 1024, 1024, 0),
        (1, 1, 1, 0, 0, 0, 1024, 1024, 0), (1, 1, 1, 0, 0, 257, 1024, 1024, 0),
        (1, 1, 1, 0, 0, 32, 0, 1024, 0), (1, 1, 1, 0, 0, 32, 4_294_967_297, 1024, 0),
        (1, 1, 1, 0, 0, 32, 1024, 0, 0), (1, 1, 1, 0, 0, 32, 1024, 1_048_577, 0),
        (1, 1, 1, 0, 0, 32, 1024, 1024, 2),
    ] {
        let result = take(unsafe { fcb_catalog_stream_open_raw_with_policy(handle, dangling.cast(),
            generation, dangling, length, counted, start, dangling.cast(), dangling.cast(), kind,
            dangling.cast(), hits, bytes, calls, policy) });
        assert!(result.contains("CATALOG_STREAM_HANDLE_INVALID_ARGUMENT"), "{result}");
    }
    assert!(take(fcb_catalog_stream_info(handle)).contains("CATALOG_STREAM_HANDLE_NOT_OPEN"));
    let root = fixture(); let croot = CString::new(root.to_str().unwrap()).unwrap();
    let query = vec![255; 1024]; fs::write(root.join("limit.bin"), &query).unwrap();
    assert!(open(handle, &croot, &query, 32, 0).contains("\"status\":\"ok\""));
    let complete = drain(handle); assert_eq!(field(&complete, "matches_seen"), 1);
    let hit = take(fcb_catalog_stream_hit(handle, GENERATION, field(&complete, "revision"), 0));
    assert!(hit.contains(&format!("\"original_hex\":\"{}\"", "ff".repeat(1024))));
    assert_eq!(fcb_catalog_stream_close(handle), 1);
}

#[test]
fn catalog_raw_c_signatures_match_public_header() {
    let _: unsafe extern "C" fn(u64, *const c_char, u64, *const u8, u64, u64, u64,
        *const c_char, *const c_char, u64, *const c_char, u64, u64, u64) -> *mut c_char = fcb_catalog_stream_open_raw;
    let _: unsafe extern "C" fn(u64, *const c_char, u64, *const u8, u64, u64, u64,
        *const c_char, *const c_char, u64, *const c_char, u64, u64, u64, u64) -> *mut c_char =
        fcb_catalog_stream_open_raw_with_policy;
    let header = include_str!("../include/fcb_catalog_stream.h");
    for name in ["fcb_catalog_stream_open_raw(", "fcb_catalog_stream_open_raw_with_policy("] {
        assert_eq!(header.matches(name).count(), 1);
    }
}
