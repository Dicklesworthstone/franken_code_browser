#![deny(unsafe_op_in_unsafe_fn)]

use super::*;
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
    let root = std::env::temp_dir().join(format!("fcb-catalog-regex-ffi-{}-{stamp}-{}",
        std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&root).unwrap(); root
}
fn open(handle: u64, root: &CStr, pattern: &[u8], work: u64) -> String {
    take(unsafe { fcb_catalog_stream_open_regex_with_encoding_policy(handle, root.as_ptr(), 11,
        pattern.as_ptr(), pattern.len() as u64, 1, 0, std::ptr::null(), std::ptr::null(),
        0, std::ptr::null(), 32, 4 * 1024 * 1024, 4096, 1, 0, work) })
}
fn drain(handle: u64) -> String {
    let mut report = take(fcb_catalog_stream_info(handle));
    for _ in 0..10_000 {
        assert!(report.contains("\"status\":\"ok\""), "{report}");
        if report.contains("\"more\":false") { return report; }
        report = take(fcb_catalog_stream_advance(handle, 11, field(&report, "revision"), 256));
    }
    panic!("bounded Regex query did not finish: {report}");
}

#[test]
fn regex_catalog_c_owns_variable_utf16_witnesses_and_replays_without_source_reads() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let root = fixture(); fs::create_dir(root.join("src")).unwrap();
    let source = format!("{}😀id1! id22! id333!", "x".repeat(600 * 1024));
    let bytes: Vec<u8> = source.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let path = root.join("src/large.rs"); fs::write(&path, bytes).unwrap();
    fs::write(root.join("outside.rs"), b"id99!").unwrap();
    let croot = CString::new(root.to_str().unwrap()).unwrap();
    let directory = CString::new("src").unwrap();
    let handle = fcb_catalog_stream_create(); assert_ne!(handle, 0);
    let mut pattern = b"(?:\xf0\x9f\x98\x80)?id[0-9]{1,3}!".to_vec();
    let opened = take(unsafe { fcb_catalog_stream_open_regex_with_encoding_policy(handle,
        croot.as_ptr(), 11, pattern.as_ptr(), pattern.len() as u64, 1, 1,
        std::ptr::null(), std::ptr::null(), 1, directory.as_ptr(), 2, 4 * 1024 * 1024,
        4096, 1, 3, MAX_ATLAS_STREAM_REGEX_WORK) });
    assert!(opened.contains("\"status\":\"ok\""), "{opened}");
    assert_eq!(field(&opened, "payload_bytes_read"), 0);
    assert_eq!(field(&opened, "max_regex_work"), MAX_ATLAS_STREAM_REGEX_WORK);
    pattern.fill(b'x'); drop(directory);
    let recovered = take(fcb_catalog_stream_info(handle));
    assert_eq!(field(&recovered, "revision"), 1);
    assert_eq!(field(&recovered, "regex_transitions"), 0);
    let step = take(fcb_catalog_stream_advance(handle, 11, 1, 2));
    let replay = take(fcb_catalog_stream_advance(handle, 11, 1, 2));
    for key in ["revision", "payload_bytes_read", "regex_transitions"] {
        assert_eq!(field(&step, key), field(&replay, key), "{key}");
    }
    let complete = drain(handle); let revision = field(&complete, "revision");
    assert_eq!(field(&complete, "matches_seen"), 3);
    assert_eq!(field(&complete, "retained_hits"), 2);
    assert!(complete.contains("\"match_count_complete\":true"));
    assert!(complete.contains("\"requested_encoding\":\"utf16be\""));
    fs::write(&path, b"changed").unwrap();
    let first = take(fcb_catalog_stream_hit(handle, 11, revision, 0));
    assert!(first.contains("\"text\":\"id22!\""), "{first}");
    assert!(first.contains("\"original_hex\":\"00690064003200320021\""));
    assert!(first.contains("\"additional_source_bytes_read\":\"0\""));
    let pointer = fcb_catalog_stream_hit(handle, 11, revision, 1);
    assert_eq!(fcb_catalog_stream_close(handle), 1);
    let second = take(pointer);
    assert!(second.contains("\"text\":\"id333!\""), "{second}");
    assert!(second.contains("\"original_hex\":\"006900640033003300330021\""));
}

#[test]
fn regex_catalog_c_rejects_invalid_scalars_before_reading_foreign_memory() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let handle = fcb_catalog_stream_create(); assert_ne!(handle, 0);
    let bad = std::ptr::NonNull::<u8>::dangling().as_ptr();
    // generation, length, count, skip, kind, rows, bytes, calls, policy, encoding, work
    for values in [
        [0, 1, 1, 0, 0, 32, 1024, 1024, 0, 0, 1],
        [1, 0, 1, 0, 0, 32, 1024, 1024, 0, 0, 1],
        [1, 1025, 1, 0, 0, 32, 1024, 1024, 0, 0, 1],
        [1, 1, 2, 0, 0, 32, 1024, 1024, 0, 0, 1],
        [1, 1, 1, u64::MAX - 32, 0, 32, 1024, 1024, 0, 0, 1],
        [1, 1, 1, 0, 4, 32, 1024, 1024, 0, 0, 1],
        [1, 1, 0, 0, 0, 0, 1024, 1024, 0, 0, 1],
        [1, 1, 1, 0, 0, 257, 1024, 1024, 0, 0, 1],
        [1, 1, 1, 0, 0, 32, 0, 1024, 0, 0, 1],
        [1, 1, 1, 0, 0, 32, 1024, 0, 0, 0, 1],
        [1, 1, 1, 0, 0, 32, 1024, 1024, 2, 0, 1],
        [1, 1, 1, 0, 0, 32, 1024, 1024, 0, 4, 1],
        [1, 1, 1, 0, 0, 32, 1024, 1024, 0, 0, MAX_ATLAS_STREAM_REGEX_WORK + 1],
    ] {
        let [generation, length, count, skip, kind, rows, bytes, calls, policy, encoding, work] = values;
        let result = take(unsafe { fcb_catalog_stream_open_regex_with_encoding_policy(handle,
            bad.cast(), generation, bad, length, count, skip, bad.cast(), bad.cast(),
            kind, bad.cast(), rows, bytes, calls, policy, encoding, work) });
        assert!(result.contains("CATALOG_STREAM_HANDLE_INVALID_ARGUMENT"), "{result}");
    }
    assert!(take(fcb_catalog_stream_info(handle)).contains("CATALOG_STREAM_HANDLE_NOT_OPEN"));
    assert_eq!(fcb_catalog_stream_close(handle), 1);
}

#[test]
fn regex_catalog_c_refusal_preserves_empty_handle_and_zero_work_is_explicit_partial() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let root = fixture(); fs::write(root.join("one.rs"), b"id12").unwrap();
    let missing = CString::new(root.join("missing").to_str().unwrap()).unwrap();
    let croot = CString::new(root.to_str().unwrap()).unwrap();
    let handle = fcb_catalog_stream_create();
    let refused = open(handle, &missing, b"id[0-9]+", 1024);
    assert!(refused.contains("REGEX_UNBOUNDED_MATCH"), "{refused}");
    assert!(take(fcb_catalog_stream_info(handle)).contains("CATALOG_STREAM_HANDLE_NOT_OPEN"));
    let admitted = open(handle, &croot, b"id[0-9]{2}", 0);
    assert!(admitted.contains("\"status\":\"ok\""), "{admitted}");
    let limited = drain(handle);
    assert!(limited.contains("\"stop_reason\":\"regex-work-limit\""), "{limited}");
    assert!(limited.contains("\"match_count_complete\":false"));
    assert_eq!(field(&limited, "regex_transitions"), 0);
    assert_eq!(field(&limited, "matches_seen"), 0);
    assert_eq!(fcb_catalog_stream_close(handle), 1);
}
