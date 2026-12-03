#![deny(unsafe_op_in_unsafe_fn)]

use super::*;
use crate::atlas_ffi::{fcb_atlas_create, fcb_atlas_open, fcb_atlas_close};
use crate::reader_ffi::FFI_TEST_LOCK;
use std::{ffi::{CStr, CString}, fs, path::PathBuf, sync::atomic::{AtomicU64, Ordering}};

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
    let root = std::env::temp_dir().join(format!("fcb-atlas-raw-ffi-{}-{stamp}-{}",
        std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&root).unwrap(); root
}
fn open(root: &std::path::Path) -> u64 {
    let handle = fcb_atlas_create(); assert_ne!(handle, 0);
    let path = CString::new(root.to_str().unwrap()).unwrap();
    let result = take(unsafe { fcb_atlas_open(handle, path.as_ptr(), 20_000) });
    assert!(result.contains("\"status\":\"ok\""), "{result}"); handle
}
fn search(handle: u64, needle: &[u8], maximum: u64, start_after: u64) -> String {
    take(unsafe { fcb_atlas_stream_search_scoped_raw_page_progress(handle,
        needle.as_ptr(), needle.len() as u64, maximum, 4 * 1024 * 1024, 4096,
        std::ptr::null(), std::ptr::null(), 0, std::ptr::null(), 1, start_after,
        None, None, None, std::ptr::null_mut()) })
}

#[test]
fn atlas_raw_c_window_scope_and_witness_survive_foreign_and_source_mutation() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let root = fixture(); fs::create_dir(root.join("src")).unwrap(); fs::create_dir(root.join("src-old")).unwrap();
    fs::write(root.join("src/data.bin"), [0, 255, 0, 255, 0, 255, 65]).unwrap();
    fs::write(root.join("src-old/decoy.bin"), [0, 255]).unwrap();
    fs::write(root.join("other.txt"), [0, 255]).unwrap();
    let handle = open(&root);
    let mut needle = [0, 255]; let directory = CString::new("src").unwrap();
    let accepted = take(unsafe { fcb_atlas_stream_search_scoped_raw_page_progress(handle,
        needle.as_ptr(), 2, 1, 4096, 4096, std::ptr::null(), std::ptr::null(),
        1, directory.as_ptr(), 1, 1, None, None, None, std::ptr::null_mut()) });
    assert!(accepted.contains("\"status\":\"ok\""), "{accepted}");
    assert!(accepted.contains("\"mode\":\"exact-raw-bytes\""));
    assert!(accepted.contains("\"needle\":null"));
    assert!(accepted.contains("\"needle_hex\":\"00ff\""));
    assert_eq!(field(&accepted, "needle_bytes"), 2);
    assert_eq!(field(&accepted, "matches_seen"), 3);
    assert_eq!(field(&accepted, "retained_hits"), 1);
    assert_eq!(field(&accepted, "skipped_matches"), 1);
    assert_eq!(field(&accepted, "eligible_files"), 1);
    assert_eq!(field(&accepted, "excluded_files"), 2);
    assert_eq!(field(&accepted, "unsupported_files"), 0);
    assert!(accepted.contains("\"match_count_complete\":true"));
    assert!(accepted.contains("\"page_has_more_matches\":true"));
    let generation = field(&accepted, "query_generation");
    needle.fill(42); fs::write(root.join("src/data.bin"), b"changed").unwrap();
    let page = take(fcb_atlas_stream_search_page(handle, generation, 0, 32));
    assert!(page.contains("\"needle_hex\":\"00ff\""));
    let pointer = fcb_atlas_stream_search_hit(handle, generation, 0);
    assert_eq!(fcb_atlas_close(handle), 1);
    let retained = take(pointer);
    assert!(retained.contains("\"encoding\":\"raw-bytes\""), "{retained}");
    assert!(retained.contains("\"original_range\":{\"start\":\"2\",\"end\":\"4\"}"));
    assert!(retained.contains("\"original_hex\":\"00ff\""));
    assert!(retained.contains("\"text\":null"));
    assert!(retained.contains("encoding-unavailable"));
    assert!(retained.contains("\"additional_source_bytes_read\":\"0\""));
    assert!(take(fcb_atlas_stream_search_hit(handle, generation, 0)).contains("ATLAS_HANDLE_UNKNOWN"));
}

#[test]
fn atlas_raw_c_matches_boms_partial_units_and_chunk_edges_without_text_alignment() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let root = fixture();
    fs::write(root.join("bom.bin"), [0xef, 0xbb, 0xbf]).unwrap();
    fs::write(root.join("utf16.bin"), [0xff, 0xfe, b'A', 0, b'B', 0]).unwrap();
    let mut large = vec![b'x'; 600 * 1024];
    large[65_535..65_539].copy_from_slice(&[0, 255, 0, 255]);
    fs::write(root.join("large.bin"), large).unwrap();
    let handle = open(&root);
    for (needle, start, end) in [(&[0xef, 0xbb, 0xbf][..], 0, 3),
        (&[b'A', 0, b'B'][..], 2, 5), (&[0, b'B'][..], 3, 5),
        (&[0, 255, 0, 255][..], 65_535, 65_539)] {
        let report = search(handle, needle, 32, 0);
        assert!(report.contains("\"search_complete\":true"), "{report}");
        assert_eq!(field(&report, "matches_seen"), 1);
        let hit = take(fcb_atlas_stream_search_hit(handle, field(&report, "query_generation"), 0));
        assert!(hit.contains(&format!("\"original_range\":{{\"start\":\"{start}\",\"end\":\"{end}\"}}")), "{hit}");
        assert!(hit.contains("\"text\":null"));
    }
    assert_eq!(fcb_atlas_close(handle), 1);
}

#[test]
fn atlas_raw_c_scalar_rejection_precedes_foreign_reads_and_preserves_accepted_query() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let root = fixture(); fs::write(root.join("data.bin"), [0, 255]).unwrap();
    let handle = open(&root); let accepted = search(handle, &[0, 255], 32, 0);
    let generation = field(&accepted, "query_generation");
    let dangling = std::ptr::NonNull::<u8>::dangling().as_ptr();
    for (length, hits, bytes, calls, kind, counted, start) in [
        (0, 32, 1024, 1024, 0, 1, 0), (1025, 32, 1024, 1024, 0, 1, 0),
        (u64::MAX, 32, 1024, 1024, 0, 1, 0), (1, 0, 1024, 1024, 0, 1, 0),
        (1, 257, 1024, 1024, 0, 1, 0), (1, 32, 0, 1024, 0, 1, 0),
        (1, 32, 4_294_967_297, 1024, 0, 1, 0), (1, 32, 1024, 0, 0, 1, 0),
        (1, 32, 1024, 1_048_577, 0, 1, 0), (1, 32, 1024, 1024, 4, 1, 0),
        (1, 32, 1024, 1024, 0, 2, 0), (1, 32, 1024, 1024, 0, 1, u64::MAX),
        (1, 32, 1024, 1024, 0, 1, u64::MAX - 32),
    ] {
        let rejected = take(unsafe { fcb_atlas_stream_search_scoped_raw_page_progress(handle,
            dangling, length, hits, bytes, calls, dangling.cast(), dangling.cast(), kind,
            dangling.cast(), counted, start, None, None, None, std::ptr::null_mut()) });
        assert!(rejected.contains("ATLAS_HANDLE_INVALID_ARGUMENT"), "{rejected}");
    }
    let null = take(unsafe { fcb_atlas_stream_search_scoped_raw_page_progress(handle,
        std::ptr::null(), 1, 32, 1024, 1024, std::ptr::null(), std::ptr::null(), 0,
        std::ptr::null(), 1, 0, None, None, None, std::ptr::null_mut()) });
    assert!(null.contains("ATLAS_HANDLE_INVALID_ARGUMENT"));
    assert!(take(fcb_atlas_stream_search_hit(handle, generation, 0)).contains("\"original_hex\":\"00ff\""));
    assert_eq!(fcb_atlas_close(handle), 1);
}

struct Progress { cancel: bool, stop: bool, cancel_on_hit: bool, calls: usize, raw: bool }
unsafe extern "C" fn poll(context: *mut c_void) -> i32 {
    i32::from(unsafe { &*context.cast::<Progress>() }.cancel)
}
unsafe extern "C" fn stopped(context: *mut c_void) -> i32 {
    i32::from(unsafe { &*context.cast::<Progress>() }.stop)
}
unsafe extern "C" fn progress(bytes: *const u8, length: u64, context: *mut c_void) {
    let state = unsafe { &mut *context.cast::<Progress>() };
    let text = std::str::from_utf8(unsafe { std::slice::from_raw_parts(bytes, length as usize) });
    state.calls += 1;
    if let Ok(text) = text {
        state.raw |= text.contains("\"mode\":\"exact-raw-bytes\"");
        if text.contains("\"retained_hits\":\"1\"") {
            if state.cancel_on_hit { state.cancel = true; } else { state.stop = true; }
        }
    }
}

#[test]
fn atlas_raw_c_progress_cancel_keeps_previous_query_and_stop_keeps_finalized_bytes() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let root = fixture(); fs::write(root.join("a.bin"), [0, 255]).unwrap();
    fs::write(root.join("b.bin"), [0, 255]).unwrap();
    let handle = open(&root); let accepted = search(handle, &[0, 255], 32, 0);
    let previous = field(&accepted, "query_generation");
    for cancel_on_hit in [true, false] {
        let mut state = Progress { cancel: false, stop: false, cancel_on_hit, calls: 0, raw: false };
        let needle = [0, 255];
        let result = take(unsafe { fcb_atlas_stream_search_scoped_raw_page_progress(handle,
            needle.as_ptr(), 2, 32, 4096, 4096, std::ptr::null(), std::ptr::null(), 0,
            std::ptr::null(), 1, 0, Some(poll), Some(stopped), Some(progress),
            (&mut state as *mut Progress).cast()) });
        assert!(state.calls > 0 && state.raw, "{result}");
        if cancel_on_hit {
            assert!(result.contains("\"status\":\"error\""), "{result}");
            assert!(result.contains("CANCELED"));
            assert!(take(fcb_atlas_stream_search_hit(handle, previous, 0)).contains("\"original_hex\":\"00ff\""));
        } else {
            assert!(result.contains("\"status\":\"ok\""), "{result}");
            assert!(result.contains("\"stop_reason\":\"user-stopped\""), "{result}");
            assert!(field(&result, "retained_hits") > 0);
            let hit = take(fcb_atlas_stream_search_hit(handle, field(&result, "query_generation"), 0));
            assert!(hit.contains("\"original_hex\":\"00ff\""));
        }
    }
    assert_eq!(fcb_atlas_close(handle), 1);
}

#[test]
fn atlas_raw_c_signature_matches_public_header() {
    let _: unsafe extern "C" fn(u64, *const u8, u64, u64, u64, u64,
        *const c_char, *const c_char, u64, *const c_char, u64, u64,
        Option<SearchCancellationCallback>, Option<SearchCancellationCallback>,
        Option<AtlasStreamProgressCallback>, *mut c_void) -> *mut c_char =
        fcb_atlas_stream_search_scoped_raw_page_progress;
    assert_eq!(include_str!("../include/fcb_atlas_stream_search.h")
        .matches("fcb_atlas_stream_search_scoped_raw_page_progress(").count(), 1);
}
