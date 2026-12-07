#![deny(unsafe_op_in_unsafe_fn)]

use super::*;
use std::{ffi::{CStr, CString}, fs, sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH}};
use crate::reader_ffi::FFI_TEST_LOCK;

fn take(pointer: *mut c_char) -> String {
    assert!(!pointer.is_null(), "expected a bounded response");
    let text = unsafe { CStr::from_ptr(pointer) }.to_str().unwrap().to_owned();
    unsafe { crate::fcb_free_string(pointer) };
    text
}
fn number(json: &str, key: &str) -> u64 {
    let prefix = format!("\"{key}\":\"");
    json.split_once(prefix.as_str()).unwrap().1.split('"').next().unwrap().parse().unwrap()
}
fn open(bytes: &[u8]) -> (std::path::PathBuf, u64) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let root = std::env::temp_dir().join(format!("fcb-observed-raw-ffi-{}-{}-{}",
        std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos(),
        NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&root).unwrap();
    fs::write(root.join("source"), bytes).unwrap();
    let handle = fcb_observed_reader_create();
    assert_ne!(handle, 0);
    let path = CString::new(root.to_str().unwrap()).unwrap();
    let relative = CString::new("736f75726365").unwrap();
    let response = take(unsafe { fcb_observed_reader_open(handle, path.as_ptr(),
        relative.as_ptr(), None, std::ptr::null_mut()) });
    assert!(response.contains("\"status\":\"ok\""), "{response}");
    assert_eq!(number(&response, "payload_bytes_read"), 0);
    (root, handle)
}
fn find(handle: u64, generation: u64, needle: &[u8], encoding: u64,
    count_all: u64, start_after: u64, max_matches: u64, max_bytes: u64) -> String {
    take(unsafe { fcb_observed_reader_find_bytes_page(handle, generation, needle.as_ptr(),
        needle.len() as u64, encoding, count_all, start_after, max_matches, max_bytes,
        None, std::ptr::null_mut()) })
}
fn hit(handle: u64, generation: u64, index: u64, bytes: u64) -> String {
    take(unsafe { fcb_observed_reader_observe_hit(handle, generation, index, 0, bytes,
        None, std::ptr::null_mut()) })
}
unsafe extern "C" fn cancel_now(_: *mut c_void) -> i32 { 1 }

#[test]
fn binary_needle_crosses_nul_and_opens_byte_only_verified_pages() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let needle = [0, 0xff, 0xc3, 0x28];
    let mut bytes = vec![0xef, 0xbb, 0xbf];
    bytes.extend_from_slice(&needle);
    bytes.extend_from_slice(b"middle");
    bytes.extend_from_slice(&needle);
    let (root, handle) = open(&bytes);
    let report = find(handle, 1, &needle, 2, 1, 0, 8, 64);
    assert!(report.contains("\"requested_mode\":\"raw-bytes\""), "{report}");
    assert!(report.contains("\"realized_mode\":\"raw-bytes\""), "{report}");
    assert!(report.contains("\"needle\":null"), "{report}");
    assert!(report.contains("\"needle_hex\":\"00ffc328\""), "{report}");
    assert!(report.contains("\"literal_text\":null"), "{report}");
    assert!(report.contains("\"search_complete\":true"), "{report}");
    assert_eq!(number(&report, "retained_hits"), 2);
    let witness = take(fcb_observed_reader_search_hit(handle, 1, 0));
    assert!(witness.contains("\"text\":null"), "{witness}");
    assert!(witness.contains("\"original_hex\":\"00ffc328\""), "{witness}");
    let page = hit(handle, 1, 0, 4);
    assert!(page.contains("\"status\":\"ok\""), "{page}");
    assert!(page.contains("\"text_kind\":\"original-bytes\""), "{page}");
    assert!(page.contains("\"text\":null"), "{page}");
    assert!(page.contains("\"has_replacements\":null"), "{page}");
    assert!(page.contains("\"decoded_utf8_range\":null"), "{page}");
    assert!(page.contains("\"verification\":\"equal-original-bytes-in-new-observation\""), "{page}");
    assert!(page.contains("\"original_range\":{\"start\":\"3\",\"end\":\"7\"}"), "{page}");
    let observation = number(&page, "observation");
    let copy = take(fcb_observed_reader_copy(handle, observation, 3, 7));
    assert!(copy.contains("\"original_hex\":\"00ffc328\""), "{copy}");
    assert!(take(fcb_observed_reader_resolve_selection(handle, observation, 0, 3))
        .contains("\"status\":\"error\""));
    bytes[3] = 1;
    fs::write(root.join("source"), &bytes).unwrap();
    assert!(hit(handle, 1, 0, 4).contains("OBSERVED_READER_SEARCH_HIT_CHANGED"));
    assert_eq!(take(fcb_observed_reader_search_hit(handle, 1, 0)), witness);
    let replay = take(fcb_observed_reader_retained(handle, observation));
    assert!(replay.contains("\"text_kind\":\"original-bytes\""), "{replay}");
    assert!(replay.contains("\"original_hex\":\"00ffc328\""), "{replay}");
    assert_eq!(fcb_observed_reader_close(handle), 1);
}

#[test]
fn rejected_binary_pointer_lengths_and_flags_preserve_accepted_query() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (_, handle) = open(&[0, 0xff, 0, 0xff]);
    assert!(find(handle, 1, &[0, 0xff], 1, 1, 0, 8, 64).contains("\"status\":\"ok\""));
    let witness = take(fcb_observed_reader_search_hit(handle, 1, 0));
    let before = take(fcb_observed_reader_info(handle));
    let valid = [0u8];
    let dangling = std::ptr::NonNull::<u8>::dangling().as_ptr() as *const u8;
    for (pointer, length, encoding, count_all) in [
        (std::ptr::null(), 1u64, 1u64, 0u64),
        (dangling, 0, 1, 0),
        (dangling, MAX_OBSERVED_READER_RAW_NEEDLE_BYTES as u64 + 1, 1, 0),
        (dangling, u64::MAX, 1, 0),
        (valid.as_ptr(), 1, 0, 0),
        (valid.as_ptr(), 1, 1, 2),
    ] {
        let result = take(unsafe { fcb_observed_reader_find_bytes_page(handle, 2, pointer,
            length, encoding, count_all, 0, 8, 64, None, std::ptr::null_mut()) });
        assert!(result.contains("OBSERVED_READER_HANDLE_INVALID_ARGUMENT"), "{result}");
        assert_eq!(take(fcb_observed_reader_search_hit(handle, 1, 0)), witness);
        assert_eq!(take(fcb_observed_reader_info(handle)), before);
    }
    assert_eq!(fcb_observed_reader_close(handle), 1);
}

#[test]
fn counted_raw_pages_keep_overlaps_and_preserve_zero_hit_needle() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (_, handle) = open(&[0xff, 0, 0, 0, 0xff]);
    let first = find(handle, 1, &[0, 0], 3, 1, 0, 1, 64);
    assert_eq!(number(&first, "matches_seen"), 2);
    assert_eq!(number(&first, "retained_hits"), 1);
    assert!(first.contains("\"page_has_more_matches\":true"), "{first}");
    let next = find(handle, 2, &[0, 0], 3, 1, 1, 1, 64);
    assert_eq!(number(&next, "page_start_after"), 1);
    assert_eq!(number(&next, "skipped_matches"), 1);
    assert_eq!(number(&next, "retained_hits"), 1);
    let witness = take(fcb_observed_reader_search_hit(handle, 2, 0));
    assert_eq!(number(&witness, "occurrence_id"), 2);
    assert!(witness.contains("\"original_range\":{\"start\":\"2\",\"end\":\"4\"}"), "{witness}");
    assert!(take(fcb_observed_reader_search_hit(handle, 1, 0)).contains("OBSERVED_READER_STALE_QUERY"));
    let none = find(handle, 3, &[0xde, 0xad], 2, 1, 0, 8, 64);
    assert_eq!(number(&none, "retained_hits"), 0);
    assert!(none.contains("\"needle_hex\":\"dead\""), "{none}");
    assert!(none.contains("\"needle\":null"), "{none}");
    assert_eq!(fcb_observed_reader_close(handle), 1);
}

#[test]
fn byte_limited_raw_excerpt_needs_no_missing_scalar_suffix_or_source_reread() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let needle = [0, 0xff, 0xc3];
    let mut bytes = b"prefix".to_vec();
    bytes.extend_from_slice(&needle);
    bytes.extend_from_slice(b"suffix");
    let (root, handle) = open(&bytes);
    let report = find(handle, 1, &needle, 1, 1, 0, 8, 9);
    assert_eq!(number(&report, "retained_hits"), 1);
    assert!(report.contains("\"search_complete\":false"), "{report}");
    let before = take(fcb_observed_reader_info(handle));
    fs::write(root.join("source"), b"changed-current").unwrap();
    let page = take(unsafe { fcb_observed_reader_search_excerpt(handle, 1, 0,
        None, std::ptr::null_mut()) });
    assert!(page.contains("\"status\":\"ok\""), "{page}");
    assert!(page.contains("\"text_kind\":\"original-bytes\""), "{page}");
    assert!(page.contains("\"verification\":\"retained-original-search-bytes\""), "{page}");
    assert!(page.contains("\"text_unavailable_reason\":\"raw-bytes\""), "{page}");
    assert!(page.contains("\"original_hex\":\"70726566697800ffc3\""), "{page}");
    assert!(page.contains("\"next_offset\":\"9\""), "{page}");
    assert_eq!(number(&page, "observation_read_calls"), 0);
    assert_eq!(number(&page, "additional_source_bytes_read"), 0);
    let after = take(fcb_observed_reader_info(handle));
    assert_eq!(number(&before, "payload_bytes_read"), number(&after, "payload_bytes_read"));
    let observation = number(&page, "observation");
    let copy = take(fcb_observed_reader_copy(handle, observation, 6, 9));
    assert!(copy.contains("\"original_hex\":\"00ffc3\""), "{copy}");
    assert_eq!(fcb_observed_reader_close(handle), 1);
}

#[test]
fn canceled_raw_attempt_does_not_replace_old_query_or_read_source() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (_, handle) = open(&[0, 0xff, 0, 0xff]);
    let needle = [0, 0xff];
    assert!(find(handle, 1, &needle, 1, 1, 0, 8, 64).contains("\"status\":\"ok\""));
    let witness = take(fcb_observed_reader_search_hit(handle, 1, 0));
    let before = take(fcb_observed_reader_info(handle));
    let canceled = take(unsafe { fcb_observed_reader_find_bytes_page(handle, 2,
        needle.as_ptr(), needle.len() as u64, 1, 1, 0, 8, 64,
        Some(cancel_now), std::ptr::null_mut()) });
    assert!(canceled.contains("\"exit_code\":\"130\""), "{canceled}");
    assert_eq!(take(fcb_observed_reader_search_hit(handle, 1, 0)), witness);
    assert_eq!(take(fcb_observed_reader_info(handle)), before);
    assert_eq!(fcb_observed_reader_close(handle), 1);
}
