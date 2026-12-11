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
    let root = std::env::temp_dir().join(format!("fcb-atlas-regex-ffi-{}-{stamp}-{}",
        std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&root).unwrap(); root
}
fn open(root: &std::path::Path) -> u64 {
    let handle = fcb_atlas_create(); assert_ne!(handle, 0);
    let path = CString::new(root.to_str().unwrap()).unwrap();
    let result = take(unsafe { fcb_atlas_open(handle, path.as_ptr(), 20_000) });
    assert!(result.contains("\"status\":\"ok\""), "{result}"); handle
}
fn search(handle: u64, pattern: &CStr, work: u64) -> String {
    take(unsafe { fcb_atlas_stream_search_scoped_regex_page_progress(handle, pattern.as_ptr(),
        32, 4 * 1024 * 1024, 4096, work, std::ptr::null(), std::ptr::null(), 0,
        std::ptr::null(), 1, 0, None, None, None, std::ptr::null_mut()) })
}

#[test]
fn regex_atlas_c_visible_scope_keeps_variable_witnesses_beyond_capture_limit() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let root = fixture();
    let source = format!("{} id1 id22 id333", "x".repeat(1024 * 1024 + 1));
    fs::write(root.join("large.rs"), source.as_bytes()).unwrap();
    fs::write(root.join("outside.rs"), b"id99").unwrap();
    let handle = open(&root);
    let pattern = CString::new("id[0-9]{1,3}").unwrap();
    let visible = CString::new("6c617267652e7273").unwrap();
    let accepted = take(unsafe { fcb_atlas_stream_search_scoped_regex_page_progress(handle,
        pattern.as_ptr(), 2, 4 * 1024 * 1024, 4096, MAX_ATLAS_STREAM_REGEX_WORK,
        std::ptr::null(), std::ptr::null(), 3, visible.as_ptr(), 1, 1,
        None, None, None, std::ptr::null_mut()) });
    assert!(accepted.contains("\"status\":\"ok\""), "{accepted}");
    assert!(accepted.contains("\"mode\":\"decoded-text-regex\""));
    assert_eq!(field(&accepted, "eligible_files"), 1);
    assert_eq!(field(&accepted, "excluded_files"), 1);
    assert_eq!(field(&accepted, "matches_seen"), 3);
    assert_eq!(field(&accepted, "retained_hits"), 2);
    assert!(accepted.contains("\"match_count_complete\":true"));
    let generation = field(&accepted, "query_generation");
    fs::write(root.join("large.rs"), b"changed").unwrap();
    let first = take(fcb_atlas_stream_search_hit(handle, generation, 0));
    assert!(first.contains("\"text\":\"id22\""), "{first}");
    assert!(first.contains("\"original_hex\":\"69643232\""));
    let pointer = fcb_atlas_stream_search_hit(handle, generation, 1);
    assert_eq!(fcb_atlas_close(handle), 1);
    let second = take(pointer);
    assert!(second.contains("\"text\":\"id333\""), "{second}");
    assert!(second.contains("\"original_hex\":\"6964333333\""));
    assert!(second.contains("\"additional_source_bytes_read\":\"0\""));
}

unsafe extern "C" fn unexpected_poll(_: *mut c_void) -> i32 { panic!("invalid scalars invoked callback") }
unsafe extern "C" fn cancel_now(_: *mut c_void) -> i32 { 1 }

#[test]
fn regex_atlas_c_invalid_scalars_or_canceled_replacement_preserve_accepted_hits() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let root = fixture(); fs::write(root.join("a.rs"), b"id12").unwrap();
    let handle = open(&root); let pattern = CString::new("id[0-9]{2}").unwrap();
    let accepted = search(handle, &pattern, 1024 * 1024);
    let generation = field(&accepted, "query_generation");
    let bad = std::ptr::NonNull::<u8>::dangling().as_ptr().cast::<c_char>();
    for (rows, bytes, calls, work, kind, counted, skip) in [
        (0, 1024, 1024, 1, 0, 1, 0), (257, 1024, 1024, 1, 0, 1, 0),
        (32, 0, 1024, 1, 0, 1, 0), (32, 1024, 0, 1, 0, 1, 0),
        (32, 1024, 1024, MAX_ATLAS_STREAM_REGEX_WORK + 1, 0, 1, 0),
        (32, 1024, 1024, 1, 4, 1, 0), (32, 1024, 1024, 1, 0, 2, 0),
        (32, 1024, 1024, 1, 0, 1, u64::MAX - 32),
    ] {
        let rejected = take(unsafe { fcb_atlas_stream_search_scoped_regex_page_progress(handle,
            bad, rows, bytes, calls, work, bad, bad, kind, bad, counted, skip,
            Some(unexpected_poll), None, None, std::ptr::null_mut()) });
        assert!(rejected.contains("ATLAS_HANDLE_INVALID_ARGUMENT"), "{rejected}");
    }
    let canceled = take(unsafe { fcb_atlas_stream_search_scoped_regex_page_progress(handle,
        bad, 32, 1024, 1024, 1024, bad, bad, 0, bad, 1, 0,
        Some(cancel_now), None, None, std::ptr::null_mut()) });
    assert!(canceled.contains("ATLAS_HANDLE_CANCELED"), "{canceled}");
    let unbounded = CString::new("id[0-9]+").unwrap();
    assert!(search(handle, &unbounded, 1024).contains("REGEX_UNBOUNDED_MATCH"));
    assert!(take(fcb_atlas_stream_search_hit(handle, generation, 0)).contains("\"text\":\"id12\""));
    assert_eq!(fcb_atlas_close(handle), 1);
}

#[test]
fn regex_atlas_c_stops_at_global_work_limit_instead_of_restarting_each_file() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let root = fixture(); fs::write(root.join("a.rs"), b"id12 ").unwrap();
    let pattern = CString::new("id[0-9]{2}").unwrap();
    let first = open(&root); let baseline = search(first, &pattern, 1024 * 1024);
    let spent = field(&baseline, "regex_transitions"); assert!(spent > 0);
    assert_eq!(fcb_atlas_close(first), 1);
    fs::write(root.join("b.rs"), b"id12 ").unwrap();
    fs::write(root.join("c.rs"), b"id12 ").unwrap();
    let handle = open(&root); let limited = search(handle, &pattern, spent);
    assert!(limited.contains("\"stop_reason\":\"regex-work-limit\""), "{limited}");
    assert_eq!(field(&limited, "regex_transitions"), spent);
    assert_eq!(field(&limited, "matches_seen"), 1);
    assert!(limited.contains("\"match_count_complete\":false"));
    assert_eq!(fcb_atlas_close(handle), 1);
}
