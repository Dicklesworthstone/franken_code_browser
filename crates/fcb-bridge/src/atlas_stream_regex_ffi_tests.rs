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

#[derive(Default)]
struct ActiveRegexStop {
    callbacks: usize,
    stop: bool,
    invalid: bool,
    prefix: Option<String>,
}
fn callback_field(text: &str, key: &str) -> Option<u64> {
    text.split_once(&format!("\"{key}\":\""))?.1.split('"').next()?.parse().ok()
}
unsafe extern "C" fn active_regex_cancel(context: *mut c_void) -> i32 {
    if context.is_null() { return 1; }
    i32::from(unsafe { &*context.cast::<ActiveRegexStop>() }.invalid)
}
unsafe extern "C" fn active_regex_stop(context: *mut c_void) -> i32 {
    if context.is_null() { return 1; }
    i32::from(unsafe { &*context.cast::<ActiveRegexStop>() }.stop)
}
unsafe extern "C" fn active_regex_progress(bytes: *const u8, length: u64, context: *mut c_void) {
    if context.is_null() { return; }
    let state = unsafe { &mut *context.cast::<ActiveRegexStop>() };
    // Inspect only a bounded borrowed receipt. Any failure requests hard
    // cancellation instead of panicking through the foreign callback frame.
    if bytes.is_null() || length == 0 || length > 64 * 1024 || state.callbacks >= 4 {
        state.invalid = true; return;
    }
    state.callbacks += 1;
    let bytes = unsafe { std::slice::from_raw_parts(bytes, length as usize) };
    let Ok(frame) = std::str::from_utf8(bytes) else { state.invalid = true; return; };
    let (Some(work), Some(examined), Some(hits)) = (callback_field(frame, "regex_transitions"),
        callback_field(frame, "files_examined"), callback_field(frame, "retained_hits"))
        else { state.invalid = true; return; };
    if !frame.contains("\"command\":\"progress\"")
        || !frame.contains("\"terminal\":false,\"selection_available\":false")
        || examined != 0 || hits != 0 {
        state.invalid = true; return;
    }
    if work > 0 {
        let mut copy = String::new();
        if copy.try_reserve_exact(frame.len()).is_err() { state.invalid = true; return; }
        copy.push_str(frame);
        state.prefix = Some(copy);
        state.stop = true;
    }
}

#[test]
fn regex_atlas_c_stop_keeps_active_prefix_without_more_io_or_inventing_eof() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let root = fixture();
    let mut source = b"id12 id345 ".to_vec(); source.resize(2 * 1024 * 1024, b'x');
    let path = root.join("large.rs"); fs::write(&path, &source).unwrap();
    let handle = open(&root);
    // The anchored alternative would match only at the true end, never at the
    // stopped reader's last observed or last matched input boundary.
    let pattern = CString::new("id[0-9]{2,3}|x$").unwrap();
    let mut state = ActiveRegexStop::default();
    let terminal = take(unsafe { fcb_atlas_stream_search_scoped_regex_page_progress(handle,
        pattern.as_ptr(), 32, 4 * 1024 * 1024, 4096, 64 * 1024 * 1024,
        std::ptr::null(), std::ptr::null(), 0, std::ptr::null(), 1, 0,
        Some(active_regex_cancel), Some(active_regex_stop), Some(active_regex_progress),
        std::ptr::from_mut(&mut state).cast()) });
    assert!(!state.invalid && state.stop, "{terminal}");
    let prefix = state.prefix.as_deref().expect("positive work while the first file remained active");
    assert_eq!(field(prefix, "files_examined"), 0);
    assert_eq!(field(prefix, "matches_seen"), 0);
    assert!(field(prefix, "regex_transitions") > 0);
    assert!(field(prefix, "payload_bytes_read") < source.len() as u64);
    for key in ["payload_bytes_read", "scanned_input_bytes", "read_calls", "regex_transitions"] {
        assert_eq!(field(&terminal, key), field(prefix, key), "Stop must not charge more {key}");
    }
    assert!(terminal.contains("\"status\":\"ok\""), "{terminal}");
    assert!(terminal.contains("\"stop_reason\":\"user-stopped\""));
    assert!(terminal.contains("\"terminal\":true,\"selection_available\":true"));
    assert!(terminal.contains("\"search_complete\":false"));
    assert!(terminal.contains("\"match_count_complete\":false"));
    assert_eq!(field(&terminal, "files_examined"), 1);
    assert_eq!(field(&terminal, "incomplete_files"), 1);
    assert_eq!(field(&terminal, "matches_seen"), 2, "no fabricated x$ match at Stop");
    assert_eq!(field(&terminal, "retained_hits"), 2);
    let generation = field(&terminal, "query_generation");
    fs::write(&path, b"changed").unwrap();
    let pointers = [fcb_atlas_stream_search_hit(handle, generation, 0),
        fcb_atlas_stream_search_hit(handle, generation, 1)];
    assert_eq!(fcb_atlas_close(handle), 1);
    for (pointer, text, original, end) in [(pointers[0], "id12", "69643132", 164),
        (pointers[1], "id345", "6964333435", 170)] {
        let hit = take(pointer);
        assert!(hit.contains(&format!("\"text\":\"{text}\"")), "{hit}");
        assert!(hit.contains(&format!("\"original_hex\":\"{original}\"")));
        assert!(hit.contains("\"file_state\":\"user-stopped\""));
        assert!(hit.contains("\"file_complete\":false"));
        assert!(hit.contains("\"additional_source_bytes_read\":\"0\""));
        assert!(hit.contains("\"additional_read_calls\":\"0\""));
        let context = hit.split_once("\"context\":").unwrap().1;
        let expected_hex: String = source[..end].iter().map(|byte| format!("{byte:02x}")).collect();
        assert!(context.contains(&format!("\"original_hex\":\"{expected_hex}\"")), "{hit}");
        assert!(context.contains(&format!("\"original_range\":{{\"start\":\"0\",\"end\":\"{end}\"}}")));
    }
}
