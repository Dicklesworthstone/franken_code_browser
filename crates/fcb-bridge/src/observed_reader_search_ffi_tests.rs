#![deny(unsafe_op_in_unsafe_fn)]

use super::*;
use std::{ffi::{CStr, CString}, fs::{self, OpenOptions}, os::unix::fs::FileExt,
    sync::atomic::{AtomicU64, Ordering}, time::{SystemTime, UNIX_EPOCH}};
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
fn root() -> (std::path::PathBuf, CString) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!("fcb-observed-find-{}-{}-{}", std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&path).unwrap();
    let cpath = CString::new(path.to_str().unwrap()).unwrap();
    (path, cpath)
}
fn open(root: &CString) -> u64 {
    let handle = fcb_observed_reader_create(); assert_ne!(handle, 0);
    let relative = CString::new("736f75726365").unwrap(); // source
    let result = take(unsafe { fcb_observed_reader_open(handle, root.as_ptr(), relative.as_ptr(), None, std::ptr::null_mut()) });
    assert!(result.contains("\"status\":\"ok\""), "{result}");
    assert!(result.contains("\"payload_bytes_read\":\"0\""));
    handle
}
fn find(handle: u64, generation: u64, needle: &str, encoding: u64, hits: u64, bytes: u64) -> String {
    let needle = CString::new(needle).unwrap();
    take(unsafe { fcb_observed_reader_find(handle, generation, needle.as_ptr(), encoding, hits, bytes,
        None, std::ptr::null_mut()) })
}
fn find_counted(handle: u64, generation: u64, needle: &str, encoding: u64, hits: u64, bytes: u64) -> String {
    let needle = CString::new(needle).unwrap();
    take(unsafe { fcb_observed_reader_find_counted(handle, generation, needle.as_ptr(), encoding, hits, bytes,
        None, std::ptr::null_mut()) })
}
fn hit(handle: u64, generation: u64, index: u64) -> String {
    take(unsafe { fcb_observed_reader_observe_hit(handle, generation, index, 4096, 65_536,
        None, std::ptr::null_mut()) })
}

#[test]
fn c_captured_excerpt_opens_old_bytes_and_replays_after_find_replacement() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (root, croot) = root();
    fs::write(root.join("source"), b"before needle after").unwrap();
    let handle = open(&croot);
    let found = find(handle, 1, "needle", 1, 8, 64);
    let before = take(fcb_observed_reader_info(handle));
    fs::write(root.join("source"), b"before CHANGE after").unwrap();
    let page = take(unsafe { fcb_observed_reader_search_excerpt(handle, 1, 0, None, std::ptr::null_mut()) });
    assert!(page.contains("\"command\":\"search-excerpt\""), "{page}");
    assert!(page.contains("\"text\":\"before needle after\""));
    assert!(page.contains("\"verification\":\"retained-original-search-bytes\""));
    let id = number(&page, "observation");
    assert!(id > number(&found, "search_observation"));
    assert_eq!(number(&page, "additional_source_bytes_read"), 0);
    assert_eq!(number(&page, "observation_read_calls"), 0);
    let after = take(fcb_observed_reader_info(handle));
    assert_eq!(number(&after, "payload_bytes_read"), number(&before, "payload_bytes_read"));
    assert_eq!(number(&after, "retained_copied_bytes"), 19);
    assert!(find(handle, 2, "CHANGE", 1, 8, 64).contains("\"retained_hits\":\"1\""));
    let stale = take(unsafe { fcb_observed_reader_search_excerpt(handle, 1, 0, None, std::ptr::null_mut()) });
    assert!(stale.contains("OBSERVED_READER_STALE_QUERY"));
    let replay = take(fcb_observed_reader_retained(handle, id));
    assert!(replay.contains("\"text\":\"before needle after\""));
    assert!(replay.contains("\"query_generation\":\"1\""));
    let selected = take(fcb_observed_reader_resolve_selection(handle, id, 7, 13));
    assert!(selected.contains("\"original_hex\":\"6e6565646c65\""));
    let canceled = take(unsafe { fcb_observed_reader_search_excerpt(handle, 2, 0,
        Some(cancel_now), std::ptr::null_mut()) });
    assert!(canceled.contains("\"exit_code\":\"130\""));
    assert_eq!(fcb_observed_reader_close(handle), 1);
    let closed = take(unsafe { fcb_observed_reader_search_excerpt(handle, 2, 0, None, std::ptr::null_mut()) });
    assert!(closed.contains("OBSERVED_READER_HANDLE_UNKNOWN"));
}

#[test]
fn c_retained_search_context_survives_edits_and_byte_limits_without_io() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (root, croot) = root();
    fs::write(root.join("source"), b"before needle after").unwrap();
    let handle = open(&croot);
    let found = find(handle, 1, "needle", 1, 1, 64);
    assert!(found.contains("\"retention\":\"literal-witnesses-and-bounded-context\""), "{found}");
    assert_eq!(number(&found, "retained_context_bytes"), 19);
    let retained = take(fcb_observed_reader_search_hit(handle, 1, 0));
    assert!(retained.contains("\"context\":{\"state\":\"retained\""), "{retained}");
    assert!(retained.contains("\"text\":\"before needle after\""));
    assert!(retained.contains("\"match_decoded_range\":{\"start\":\"7\",\"end\":\"13\"}"));
    fs::write(root.join("source"), b"newest change other").unwrap();
    let before = take(fcb_observed_reader_info(handle));
    assert_eq!(take(fcb_observed_reader_search_hit(handle, 1, 0)), retained);
    assert_eq!(take(fcb_observed_reader_info(handle)), before);
    assert!(hit(handle, 1, 0).contains("OBSERVED_READER_SEARCH_HIT_CHANGED"));
    fs::write(root.join("source"), b"before needle after").unwrap();
    let limited = find(handle, 2, "needle", 1, 1, 13);
    assert_eq!(number(&limited, "payload_bytes_read"), 13);
    let clipped = take(fcb_observed_reader_search_hit(handle, 2, 0));
    assert!(clipped.contains("\"complete\":false"), "{clipped}");
    assert!(clipped.contains("\"text_unavailable_reason\":\"insufficient-scalar-context\""));
    assert!(clipped.contains("\"original_hex\":\"6265666f7265206e6565646c65\""));
    assert_eq!(number(&clipped, "additional_source_bytes_read"), 0);
    assert_eq!(fcb_observed_reader_close(handle), 1);
}

#[test]
fn c_find_beyond_complete_capture_limit_verifies_fresh_context_and_preserves_history() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (root, croot) = root();
    let source = OpenOptions::new().create_new(true).read(true).write(true).open(root.join("source")).unwrap();
    let far = 33 * 1024 * 1024u64;
    source.set_len(far + 64).unwrap();
    source.write_at(b"needle", 65_534).unwrap(); // Crosses a streaming read boundary.
    source.write_at(b"needle", far).unwrap();
    let handle = open(&croot);
    let report = find(handle, 1, "needle", 1, 256, 64 * 1024 * 1024);
    assert!(report.contains("\"search_complete\":true"), "{report}");
    assert!(report.contains("\"whole_file_immutable\":false"));
    assert_eq!(number(&report, "retained_hits"), 2);
    assert_eq!(number(&report, "matches_seen"), 2);
    assert!(report.contains(&format!("\"original_range\":{{\"start\":\"{far}\",\"end\":\"{}\"}}", far + 6)));
    let search_observation = number(&report, "search_observation");
    let selected = hit(handle, 1, 1);
    assert!(selected.contains("\"witness_verified\":true"), "{selected}");
    assert!(selected.contains("\"verification\":\"equal-original-bytes-in-new-observation\""));
    let observation = number(&selected, "observation");
    assert!(observation > search_observation, "fresh context must have a new identity");
    source.write_at(b"change", far).unwrap();
    let refused = hit(handle, 1, 1);
    assert!(refused.contains("OBSERVED_READER_SEARCH_HIT_CHANGED"), "{refused}");
    let literal = take(fcb_observed_reader_search_hit(handle, 1, 1));
    assert!(literal.contains("\"original_hex\":\"6e6565646c65\""), "{literal}");
    assert!(literal.contains("\"additional_source_bytes_read\":\"0\""));
    let retained = take(fcb_observed_reader_retained(handle, observation));
    assert!(retained.contains("\"additional_source_bytes_read\":\"0\""));
    assert!(retained.contains("\"witness_verified\":true"));
    let copy = take(fcb_observed_reader_copy(handle, observation, far, far + 6));
    assert!(copy.contains("\"original_hex\":\"6e6565646c65\""), "{copy}");
    // A later search does not revoke an already retained observation's evidence.
    assert!(find(handle, 2, "change", 1, 256, 64 * 1024 * 1024).contains("\"retained_hits\":\"1\""));
    assert!(take(fcb_observed_reader_retained(handle, observation)).contains("\"query_generation\":\"1\""));
    assert_eq!(fcb_observed_reader_close(handle), 1);
}

#[test]
fn c_find_reports_partial_limits_decoding_failure_and_original_utf16_offsets() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (root, croot) = root();
    let bytes: Vec<u8> = "\u{feff}A🦀B🦀C".encode_utf16().flat_map(u16::to_le_bytes).collect();
    fs::write(root.join("source"), &bytes).unwrap();
    let handle = open(&croot);
    let report = find(handle, 1, "🦀", 2, 256, 1024);
    assert!(report.contains("\"search_complete\":true"), "{report}");
    assert!(report.contains("\"literal_original_hex\":\"3ed880dd\""));
    assert!(report.contains("\"original_range\":{\"start\":\"4\",\"end\":\"8\"}"));
    let selected = hit(handle, 1, 0);
    assert!(selected.contains("\"witness_verified\":true"), "{selected}");
    let limited = find(handle, 2, "🦀", 2, 1, 1024);
    assert!(limited.contains("\"state\":\"match-limit\""), "{limited}");
    assert!(limited.contains("\"search_complete\":false"));
    assert_eq!(number(&limited, "matches_seen"), 2);
    assert_eq!(number(&limited, "retained_hits"), 1);
    let partial = find(handle, 3, "C", 2, 256, 8);
    assert!(partial.contains("\"state\":\"byte-limit\""), "{partial}");
    assert!(partial.contains("\"search_complete\":false"));
    let wrong_encoding = find(handle, 4, "C", 1, 256, 1024);
    assert!(wrong_encoding.contains("\"state\":\"unsupported-text\""), "{wrong_encoding}");
    assert!(wrong_encoding.contains("\"search_complete\":false"));
    assert_eq!(number(&wrong_encoding, "retained_hits"), 0);
    assert_eq!(fcb_observed_reader_close(handle), 1);
}

unsafe extern "C" fn cancel_now(_: *mut c_void) -> i32 { 1 }

#[test]
fn c_find_rejects_invalid_inputs_stale_generations_and_canceled_delivery() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (root, croot) = root();
    fs::write(root.join("source"), b"exact source\n").unwrap();
    let handle = open(&croot);
    assert!(find(handle, 1, "source", 1, 256, 1024).contains("\"search_complete\":true"));
    let needle = CString::new("source").unwrap();
    let canceled = take(unsafe { fcb_observed_reader_find(handle, 2, needle.as_ptr(), 1, 256, 1024,
        Some(cancel_now), std::ptr::null_mut()) });
    assert!(canceled.contains("\"exit_code\":\"130\""), "{canceled}");
    assert!(hit(handle, 1, 0).contains("\"witness_verified\":true"));
    assert!(hit(handle, 99, 0).contains("\"status\":\"error\""));
    assert!(hit(handle, 1, 1).contains("\"status\":\"error\""));
    for (generation, encoding, hits, bytes) in [(0, 1, 1, 1), (1, 1, 1, 1024),
        (3, 0, 1, 1024), (3, 1, 257, 1024), (4, 1, 1, u64::MAX)] {
        assert!(find(handle, generation, "source", encoding, hits, bytes).contains("\"status\":\"error\""));
    }
    assert!(find(handle, 20, "", 1, 1, 1024).contains("\"status\":\"error\""));
    let overlong = CString::new("x".repeat(MAX_OBSERVED_READER_NEEDLE_BYTES + 1)).unwrap();
    let invalid_utf8 = [255u8, 0];
    for pointer in [std::ptr::null(), overlong.as_ptr(), invalid_utf8.as_ptr().cast()] {
        let result = take(unsafe { fcb_observed_reader_find(handle, 30, pointer, 1, 1, 1024,
            None, std::ptr::null_mut()) });
        assert!(result.contains("OBSERVED_READER_HANDLE_INVALID_ARGUMENT"), "{result}");
    }
    assert_eq!(fcb_observed_reader_close(handle), 1);
    assert!(hit(handle, 1, 0).contains("OBSERVED_READER_HANDLE_UNKNOWN"));
}


#[test]
fn c_counted_find_continues_after_retention_fills_and_legacy_find_does_not() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (root, croot) = root();
    fs::write(root.join("source"), b"banana banana").unwrap();
    let handle = open(&croot);
    let legacy = find(handle, 1, "ana", 1, 1, 64);
    assert!(legacy.contains("\"state\":\"match-limit\""), "{legacy}");
    assert_eq!(number(&legacy, "matches_seen"), 2);
    assert!(legacy.contains("\"count_all_matches\":false"));

    let counted = find_counted(handle, 2, "ana", 1, 1, 64);
    assert!(counted.contains("\"state\":\"complete-observed-input\""), "{counted}");
    assert!(counted.contains("\"search_complete\":true"));
    assert!(counted.contains("\"count_all_matches\":true"));
    assert!(counted.contains("\"match_count_complete\":true"));
    assert!(counted.contains("\"truncated\":true"));
    assert_eq!(number(&counted, "matches_seen"), 4);
    assert_eq!(number(&counted, "retained_hits"), 1);
    let literal = take(fcb_observed_reader_search_hit(handle, 2, 0));
    assert!(literal.contains("\"count_all_matches\":true"), "{literal}");
    assert!(literal.contains("\"match_count_complete\":true"), "{literal}");
    assert!(literal.contains("\"original_hex\":\"616e61\""), "{literal}");
    assert_eq!(fcb_observed_reader_close(handle), 1);
}

#[test]
fn c_counted_find_keeps_budget_and_cancellation_semantics() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (root, croot) = root();
    fs::write(root.join("source"), b"banana banana").unwrap();
    let handle = open(&croot);
    let partial = find_counted(handle, 1, "ana", 1, 1, 6);
    assert!(partial.contains("\"state\":\"byte-limit\""), "{partial}");
    assert!(partial.contains("\"match_count_complete\":false"));
    assert_eq!(number(&partial, "matches_seen"), 2);
    let needle = CString::new("ana").unwrap();
    let canceled = take(unsafe { fcb_observed_reader_find_counted(handle, 2, needle.as_ptr(), 1, 1, 64,
        Some(cancel_now), std::ptr::null_mut()) });
    assert!(canceled.contains("\"exit_code\":\"130\""), "{canceled}");
    assert!(take(fcb_observed_reader_search_hit(handle, 1, 0)).contains("\"original_hex\":\"616e61\""));
    assert_eq!(fcb_observed_reader_close(handle), 1);
}

fn find_mode(handle: u64, generation: u64, needle: &str, encoding: u64, mode: u64,
    case_sensitive: u64, count_all_matches: u64, hits: u64, bytes: u64) -> String {
    let needle = CString::new(needle).unwrap();
    take(unsafe { fcb_observed_reader_find_mode(handle, generation, needle.as_ptr(), encoding,
        mode, case_sensitive, count_all_matches, hits, bytes, None, std::ptr::null_mut()) })
}

#[test]
fn c_occurrence_mode_distinguishes_tokens_from_literal_hits_and_counts_without_rows() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (root, croot) = root();
    fs::write(root.join("source"), b"cat bobcat cat2 _cat $cat cat$ // cat\n\"cat\" Cat\n").unwrap();
    let handle = open(&croot);
    let literal = find(handle, 1, "cat", 1, 16, 1024);
    assert_eq!(number(&literal, "matches_seen"), 8);
    assert!(literal.contains("\"mode\":\"exact-decoded-text\""));
    let tokens = find_mode(handle, 2, "cat", 1, 1, 1, 0, 16, 1024);
    for expected in ["\"mode\":\"whole-token-occurrences\"", "\"requested_mode\":\"occurrences\"",
        "\"realized_mode\":\"whole-token-occurrences\"", "\"case_sensitive\":true",
        "\"evidence_level\":\"whole-token-text-candidate\"", "\"includes_comments_and_literals\":true",
        "\"compiler_resolved\":false", "\"semantic_complete\":false", "\"search_complete\":true"] {
        assert!(tokens.contains(expected), "missing {expected}: {tokens}");
    }
    assert_eq!(number(&tokens, "matches_seen"), 3);
    assert_eq!(number(&tokens, "retained_hits"), 3);
    let witness = take(fcb_observed_reader_search_hit(handle, 2, 0));
    assert!(witness.contains("\"original_hex\":\"636174\""));
    assert!(witness.contains("\"mode\":\"whole-token-occurrences\""));
    let current = hit(handle, 2, 0);
    assert!(current.contains("\"token_boundaries_verified\":true"), "{current}");
    let counted = find_mode(handle, 3, "cat", 1, 1, 1, 1, 0, 1024);
    assert_eq!(number(&counted, "matches_seen"), 3);
    assert_eq!(number(&counted, "retained_hits"), 0);
    assert!(counted.contains("\"match_count_complete\":true"));
    assert!(counted.contains("\"truncated\":true"));
    assert_eq!(fcb_observed_reader_close(handle), 1);
}

#[test]
fn c_occurrence_mode_keeps_utf16_witnesses_but_refuses_changed_neighbor_boundaries() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (root, croot) = root();
    let bytes: Vec<u8> = "\u{feff}cat catx cat".encode_utf16().flat_map(u16::to_le_bytes).collect();
    fs::write(root.join("source"), &bytes).unwrap();
    let handle = open(&croot);
    let tokens = find_mode(handle, 1, "cat", 2, 1, 1, 0, 16, 1024);
    assert_eq!(number(&tokens, "matches_seen"), 2);
    assert!(tokens.contains("\"original_range\":{\"start\":\"2\",\"end\":\"8\"}"));
    assert!(tokens.contains("\"original_range\":{\"start\":\"20\",\"end\":\"26\"}"));
    let current = hit(handle, 1, 0);
    assert!(current.contains("\"token_boundaries_verified\":true"), "{current}");
    let observation = number(&current, "observation");
    let file = OpenOptions::new().write(true).open(root.join("source")).unwrap();
    file.write_at(&[b'x', 0], 8).unwrap();
    assert!(hit(handle, 1, 0).contains("OBSERVED_READER_SEARCH_HIT_CHANGED"));
    let old = take(fcb_observed_reader_search_hit(handle, 1, 0));
    assert!(old.contains("\"original_hex\":\"630061007400\""));
    assert!(old.contains("\"additional_source_bytes_read\":\"0\""));
    // A later literal query does not rewrite the mode frozen in history.
    assert_eq!(number(&find(handle, 2, "cat", 2, 16, 1024), "matches_seen"), 3);
    let replay = take(fcb_observed_reader_retained(handle, observation));
    assert!(replay.contains("\"mode\":\"whole-token-occurrences\""));
    assert!(replay.contains("\"token_boundaries_verified\":true"));
    assert!(replay.contains("\"query_generation\":\"1\""));
    assert_eq!(fcb_observed_reader_close(handle), 1);
}

#[test]
fn c_occurrence_mode_rejects_unknown_flags_invalid_names_and_canceled_replacements() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (root, croot) = root();
    fs::write(root.join("source"), b"foo foobar Foo").unwrap();
    let handle = open(&croot);
    assert_eq!(number(&find_mode(handle, 1, "foo", 1, 1, 1, 0, 16, 1024), "matches_seen"), 1);
    for (mode, case_sensitive, count_all) in [(3, 1, 0), (u64::MAX, 1, 0), (1, 2, 0), (1, 1, 2)] {
        let result = find_mode(handle, 2, "foo", 1, mode, case_sensitive, count_all, 16, 1024);
        assert!(result.contains("OBSERVED_READER_HANDLE_INVALID_ARGUMENT"), "{result}");
    }
    let invalid_limits = find_mode(handle, 2, "foo", 1, 1, 0, 0, 257, 1024);
    assert!(invalid_limits.contains("OBSERVED_READER_INVALID_LIMITS"), "{invalid_limits}");
    for (generation, name) in [(3, "foo bar"), (4, "1foo"), (5, "foo-bar")] {
        let result = find_mode(handle, generation, name, 1, 1, 1, 0, 16, 1024);
        assert!(result.contains("STREAM_READ_INVALID_IDENTIFIER"), "{result}");
    }
    let needle = CString::new("foo").unwrap();
    let canceled = take(unsafe { fcb_observed_reader_find_mode(handle, 6, needle.as_ptr(),
        1, 1, 1, 0, 16, 1024, Some(cancel_now), std::ptr::null_mut()) });
    assert!(canceled.contains("\"exit_code\":\"130\""), "{canceled}");
    assert!(take(fcb_observed_reader_search_hit(handle, 1, 0)).contains("\"text\":\"foo\""));
    let lower = find_mode(handle, 7, "foo", 1, 0, 0, 1, 16, 1024);
    assert_eq!(number(&lower, "matches_seen"), 3);
    assert!(lower.contains("\"mode\":\"unicode-lowercase-text\""));
    assert_eq!(fcb_observed_reader_close(handle), 1);
}

fn find_page(handle: u64, generation: u64, needle: &str, encoding: u64, mode: u64,
    case_sensitive: u64, count_all_matches: u64, start_after: u64, hits: u64, bytes: u64) -> String {
    let needle = CString::new(needle).unwrap();
    take(unsafe { fcb_observed_reader_find_page(handle, generation, needle.as_ptr(), encoding,
        mode, case_sensitive, count_all_matches, start_after, hits, bytes, None, std::ptr::null_mut()) })
}

#[test]
fn c_find_page_reaches_later_occurrences_and_retains_page_provenance_in_history() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (root, croot) = root();
    fs::write(root.join("source"), b"cat ".repeat(300)).unwrap();
    let handle = open(&croot);
    let first = find_mode(handle, 1, "cat", 1, 1, 1, 0, 256, 4096);
    assert_eq!(number(&first, "page_start_after"), 0);
    assert_eq!(number(&first, "skipped_matches"), 0);
    assert!(first.contains("\"page_has_more_matches\":true"));
    let later = find_page(handle, 2, "cat", 1, 1, 1, 1, 256, 256, 4096);
    assert!(later.contains("\"search_complete\":true"), "{later}");
    assert!(later.contains("\"mode\":\"whole-token-occurrences\""));
    assert!(later.contains("\"count_all_matches\":true"));
    assert!(later.contains("\"truncated\":true"));
    assert!(later.contains("\"page_has_more_matches\":false"));
    assert_eq!(number(&later, "page_start_after"), 256);
    assert_eq!(number(&later, "skipped_matches"), 256);
    assert_eq!(number(&later, "matches_seen"), 300);
    assert_eq!(number(&later, "retained_hits"), 44);
    assert_eq!(number(&later, "occurrence_id"), 257);
    assert!(number(&later, "search_observation") > number(&first, "search_observation"));

    let literal = take(fcb_observed_reader_search_hit(handle, 2, 43));
    assert_eq!(number(&literal, "page_start_after"), 256);
    assert_eq!(number(&literal, "occurrence_id"), 300);
    assert!(literal.contains("\"original_hex\":\"636174\""));
    assert!(literal.contains("\"additional_source_bytes_read\":\"0\""));
    let selected = hit(handle, 2, 43);
    let observation = number(&selected, "observation");
    assert_eq!(number(&selected, "page_start_after"), 256);
    assert_eq!(number(&selected, "hit_index"), 43);
    assert_eq!(number(&selected, "occurrence_id"), 300);
    assert!(selected.contains("\"token_boundaries_verified\":true"));
    assert_eq!(number(&find_page(handle, 3, "cat", 1, 0, 1, 0, 0, 1, 4096), "page_start_after"), 0);
    let replay = take(fcb_observed_reader_retained(handle, observation));
    assert_eq!(number(&replay, "page_start_after"), 256);
    assert_eq!(number(&replay, "query_generation"), 2);
    assert_eq!(number(&replay, "occurrence_id"), 300);
    assert!(replay.contains("\"additional_source_bytes_read\":\"0\""));
    assert_eq!(fcb_observed_reader_close(handle), 1);
}

#[test]
fn c_find_page_preserves_limits_lowercase_utf16_and_canceled_accepted_results() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (root, croot) = root();
    let bytes: Vec<u8> = "\u{feff}K K k".encode_utf16().flat_map(u16::to_le_bytes).collect();
    fs::write(root.join("source"), &bytes).unwrap();
    let handle = open(&croot);
    let lower = find_page(handle, 1, "k", 2, 0, 0, 1, 1, 1, 1024);
    assert!(lower.contains("\"mode\":\"unicode-lowercase-text\""), "{lower}");
    assert_eq!(number(&lower, "page_start_after"), 1);
    assert_eq!(number(&lower, "matches_seen"), 3);
    assert_eq!(number(&lower, "retained_hits"), 1);
    assert!(lower.contains("\"page_has_more_matches\":true"));
    let witness = take(fcb_observed_reader_search_hit(handle, 1, 0));
    assert!(witness.contains("\"original_hex\":\"4b00\""));
    assert_eq!(number(&witness, "occurrence_id"), 2);
    for (mode, case_sensitive, count_all) in [(3, 1, 0), (0, 2, 0), (0, 1, 2)] {
        let invalid = find_page(handle, 2, "k", 2, mode, case_sensitive, count_all, 2, 1, 1024);
        assert!(invalid.contains("OBSERVED_READER_HANDLE_INVALID_ARGUMENT"), "{invalid}");
    }
    let needle = CString::new("k").unwrap();
    let canceled = take(unsafe { fcb_observed_reader_find_page(handle, 2, needle.as_ptr(),
        2, 0, 0, 1, 2, 1, 1024, Some(cancel_now), std::ptr::null_mut()) });
    assert!(canceled.contains("\"exit_code\":\"130\""), "{canceled}");
    assert_eq!(take(fcb_observed_reader_search_hit(handle, 1, 0)), witness);

    let limited = find_page(handle, 3, "k", 2, 0, 0, 1, 2, 1, 4);
    assert!(limited.contains("\"state\":\"byte-limit\""), "{limited}");
    assert_eq!(number(&limited, "payload_bytes_read"), 4);
    assert_eq!(number(&limited, "skipped_matches"), 1);
    assert_eq!(number(&limited, "retained_hits"), 0);
    assert!(limited.contains("\"page_has_more_matches\":false"));
    assert!(limited.contains("\"match_count_complete\":false"));
    let beyond = find_page(handle, 4, "k", 2, 0, 0, 1, u64::MAX, 256, 1024);
    assert_eq!(number(&beyond, "page_start_after"), u64::MAX);
    assert_eq!(number(&beyond, "skipped_matches"), 3);
    assert_eq!(number(&beyond, "retained_hits"), 0);
    assert!(beyond.contains("\"search_complete\":true"));
    assert!(beyond.contains("\"page_has_more_matches\":false"));
    assert_eq!(fcb_observed_reader_close(handle), 1);
}

#[test]
fn c_expression_mode_qualifies_primary_pages_and_retains_original_predicates_in_history() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (root, croot) = root();
    fs::write(root.join("source"), b"banana permit\n").unwrap();
    let handle = open(&croot);
    let raw = "\"ana\" permit -blocked";
    let found = find_mode(handle, 1, raw, 1, 2, 1, 0, 1, 1024);
    for expected in ["\"requested_mode\":\"expression\"", "\"mode\":\"decoded-text-expression\"",
        "\"realized_mode\":\"decoded-text-expression\"", "\"expression\":\"\\\"ana\\\" permit -blocked\"",
        "\"needle\":\"\\\"ana\\\" permit -blocked\"", "\"primary_needle\":\"ana\"", "\"literal_text\":\"ana\"",
        "\"query_syntax\":\"fcb-bounded-expression/1\"", "\"predicate_scope\":\"same-observed-stream\"",
        "\"expression_qualified\":true", "\"search_complete\":true", "\"match_count_complete\":true",
        "\"count_all_matches\":false", "\"literal_original_hex\":\"616e61\"", "\"truncated\":true"] {
        assert!(found.contains(expected), "missing {expected}: {found}");
    }
    assert_eq!(number(&found, "matches_seen"), 2);
    assert_eq!(number(&found, "retained_hits"), 1);
    assert_eq!(number(&found, "payload_bytes_read"), 14);
    let later = find_page(handle, 2, raw, 1, 2, 1, 0, 1, 1, 1024);
    assert!(later.contains("\"expression_qualified\":true"), "{later}");
    assert!(later.contains("\"page_has_more_matches\":false"));
    assert_eq!(number(&later, "matches_seen"), 2);
    assert_eq!(number(&later, "occurrence_id"), 2);
    let before = take(fcb_observed_reader_info(handle));
    let selected = take(fcb_observed_reader_search_hit(handle, 2, 0));
    assert!(selected.contains("\"expression\":\"\\\"ana\\\" permit -blocked\""), "{selected}");
    assert!(selected.contains("\"text\":\"ana\"")); assert!(selected.contains("\"original_hex\":\"616e61\""));
    assert_eq!(number(&selected, "additional_source_bytes_read"), 0);
    assert_eq!(take(fcb_observed_reader_info(handle)), before);

    // Fresh context retains the primary; its old whole-input qualification is
    // provenance, not an assertion about these now-changed surrounding bytes.
    fs::write(root.join("source"), b"banana denied\n").unwrap();
    let current = hit(handle, 2, 0);
    assert!(current.contains("\"predicate_scope\":\"original-search-observation\""), "{current}");
    assert!(current.contains("\"expression_qualified\":true"));
    assert!(current.contains("\"expression_revalidated\":false"));
    assert!(current.contains("\"witness_verified\":true"));
    assert!(current.contains("\"token_boundaries_verified\":false"));
    assert!(current.contains("\"requested_mode\":\"expression\""));
    let observation = number(&current, "observation");
    assert!(observation > number(&later, "search_observation"));
    assert!(find(handle, 3, "denied", 1, 8, 1024).contains("\"retained_hits\":\"1\""));
    let before = take(fcb_observed_reader_info(handle));
    let replay = take(fcb_observed_reader_retained(handle, observation));
    assert!(replay.contains("\"expression\":\"\\\"ana\\\" permit -blocked\""), "{replay}");
    assert!(replay.contains("\"expression_revalidated\":false"));
    assert!(replay.contains("\"query_generation\":\"2\""));
    assert_eq!(number(&replay, "additional_source_bytes_read"), 0);
    assert_eq!(take(fcb_observed_reader_info(handle)), before);
    assert!(!take(fcb_observed_reader_search_hit(handle, 3, 0)).contains("\"expression\""));
    assert_eq!(fcb_observed_reader_close(handle), 1);
}

#[test]
fn c_expression_negative_partial_and_invalid_queries_keep_qualification_and_io_distinct() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (root, croot) = root();
    fs::write(root.join("source"), b"banana permit blocked").unwrap();
    let handle = open(&croot);
    let denied = find_mode(handle, 1, "ana permit -blocked", 1, 2, 1, 0, 1, 1024);
    assert!(denied.contains("\"expression_qualified\":false"), "{denied}");
    assert!(denied.contains("\"search_complete\":true"));
    assert_eq!(number(&denied, "matches_seen"), 0); assert_eq!(number(&denied, "retained_hits"), 0);
    let partial = find_mode(handle, 2, "ana permit -blocked", 1, 2, 1, 0, 1, 13);
    assert!(partial.contains("\"expression_qualified\":null"), "{partial}");
    assert!(partial.contains("\"search_complete\":false"));
    assert!(partial.contains("\"state\":\"byte-limit\""));
    assert_eq!(number(&partial, "matches_seen"), 0); assert_eq!(number(&partial, "payload_bytes_read"), 13);
    let accepted = find_mode(handle, 3, "ana permit", 1, 2, 1, 1, 8, 1024);
    assert!(accepted.contains("\"expression_qualified\":true"));
    let selected = take(fcb_observed_reader_search_hit(handle, 3, 0));
    let before = take(fcb_observed_reader_info(handle));
    for (offset, (raw, code)) in [
        ("", "QUERY_EMPTY"), ("\"unclosed", "QUERY_SYNTAX_ERROR"),
        ("re:ana", "QUERY_REGEX_UNQUALIFIED"),
        ("ana path:src", "OBSERVED_READER_EXPRESSION_SCOPE_UNSUPPORTED"),
        ("ana -lang:rust", "OBSERVED_READER_EXPRESSION_SCOPE_UNSUPPORTED"),
        ("ana type:js", "OBSERVED_READER_EXPRESSION_SCOPE_UNSUPPORTED"),
    ].into_iter().enumerate() {
        let rejected = find_mode(handle, 4 + offset as u64, raw, 1, 2, 1, 1, 8, 1024);
        assert!(rejected.contains(code), "{rejected}");
        assert_eq!(take(fcb_observed_reader_search_hit(handle, 3, 0)), selected);
        assert_eq!(take(fcb_observed_reader_info(handle)), before);
    }
    let too_long = find_mode(handle, 20, &"x".repeat(1025), 1, 2, 1, 1, 8, 1024);
    assert!(too_long.contains("QUERY_NEEDLE_TOO_LONG"), "{too_long}");
    assert_eq!(take(fcb_observed_reader_info(handle)), before);
    let count = find_mode(handle, 21, "ana permit", 1, 2, 1, 0, 0, 1024);
    assert!(count.contains("\"expression_qualified\":true"));
    assert!(count.contains("\"match_count_complete\":true"));
    assert_eq!(number(&count, "matches_seen"), 2); assert_eq!(number(&count, "retained_witness_bytes"), 0);
    assert_eq!(fcb_observed_reader_close(handle), 1);
}

#[test]
fn c_expression_lowercase_utf16_witnesses_keep_primary_spelling_and_exact_bytes() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (root, croot) = root();
    let bytes: Vec<u8> = "\u{feff}K K k Permit".encode_utf16().flat_map(u16::to_le_bytes).collect();
    fs::write(root.join("source"), &bytes).unwrap();
    let handle = open(&croot);
    let found = find_mode(handle, 1, "\"k\" permit -blocked", 2, 2, 0, 1, 8, 1024);
    assert!(found.contains("\"expression_qualified\":true"), "{found}");
    assert!(found.contains("\"case_sensitive\":false"));
    assert!(found.contains("\"literal_original_hex\":null")); assert!(found.contains("\"literal_sha256\":null"));
    assert_eq!(number(&found, "matches_seen"), 3);
    let selected = take(fcb_observed_reader_search_hit(handle, 1, 0));
    assert!(selected.contains("\"primary_needle\":\"k\""), "{selected}");
    assert!(selected.contains("\"text\":\"K\"")); assert!(selected.contains("\"original_hex\":\"2a21\""));
    assert!(selected.contains("\"original_range\":{\"start\":\"2\",\"end\":\"4\"}"));
    let page = hit(handle, 1, 0);
    assert!(page.contains("\"expression_revalidated\":false"), "{page}");
    assert!(page.contains("\"case_sensitive\":false"));
    assert_eq!(fcb_observed_reader_close(handle), 1);
}

#[test]
fn c_lowercase_occurrences_support_both_case_policies_and_original_witness_pages() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    for encoding in [1, 2, 3] {
        let encode = |text: &str| -> Vec<u8> {
            match encoding {
                2 => text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
                3 => text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
                _ => text.as_bytes().to_vec(),
            }
        };
        let (root, croot) = root();
        let source = encode("\u{feff}K k K Ko _k k_ 1K // K");
        fs::write(root.join("source"), &source).unwrap();
        let handle = open(&croot);
        let exact = find_mode(handle, 1, "k", encoding, 1, 1, 1, 8, 1024);
        assert!(exact.contains("\"status\":\"ok\""), "{exact}");
        assert!(exact.contains("\"case_sensitive\":true"));
        assert_eq!(number(&exact, "matches_seen"), 1);

        let lower = find_mode(handle, 2, "k", encoding, 1, 0, 1, 8, 1024);
        for expected in ["\"status\":\"ok\"", "\"mode\":\"whole-token-occurrences\"",
            "\"case_sensitive\":false", "\"match_count_complete\":true",
            "\"literal_original_hex\":null", "\"literal_sha256\":null",
            "\"compiler_resolved\":false"] {
            assert!(lower.contains(expected), "missing {expected}: {lower}");
        }
        assert_eq!(number(&lower, "matches_seen"), 4);
        let page = find_page(handle, 3, "k", encoding, 1, 0, 1, 1, 2, 1024);
        assert!(page.contains("\"case_sensitive\":false"), "{page}");
        assert!(page.contains("\"match_count_complete\":true"));
        assert_eq!(number(&page, "matches_seen"), 4);
        assert_eq!(number(&page, "skipped_matches"), 1);
        assert_eq!(number(&page, "retained_hits"), 2);

        let before = take(fcb_observed_reader_info(handle));
        fs::write(root.join("source"), b"replaced after the accepted scan").unwrap();
        for (position, spelling) in ["k", "K"].iter().enumerate() {
            let witness = take(fcb_observed_reader_search_hit(handle, 3, position as u64));
            let original_hex: String = encode(spelling).iter().map(|byte| format!("{byte:02x}")).collect();
            assert!(witness.contains("\"mode\":\"whole-token-occurrences\""), "{witness}");
            assert!(witness.contains("\"case_sensitive\":false"));
            assert!(witness.contains(format!("\"text\":\"{spelling}\"").as_str()));
            assert!(witness.contains(format!("\"original_hex\":\"{original_hex}\"").as_str()));
            assert_eq!(number(&witness, "occurrence_id"), position as u64 + 2);
            assert_eq!(number(&witness, "additional_source_bytes_read"), 0);
        }
        let after = take(fcb_observed_reader_info(handle));
        assert_eq!(number(&after, "payload_bytes_read"), number(&before, "payload_bytes_read"));
        assert_eq!(fcb_observed_reader_close(handle), 1);
    }
}

fn find_regex_page(handle: u64, generation: u64, pattern: &str, encoding: u64,
    count_all: u64, start_after: u64, hits: u64, bytes: u64, work: u64) -> String {
    let pattern = CString::new(pattern).unwrap();
    take(unsafe { fcb_observed_reader_find_regex_page(handle, generation, pattern.as_ptr(), encoding,
        count_all, start_after, hits, bytes, work, None, std::ptr::null_mut()) })
}

#[test]
fn c_regex_pages_keep_variable_utf16_witnesses_after_live_file_replacement() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    for encoding in [2, 3] {
        let encode = |text: &str| -> Vec<u8> {
            if encoding == 2 { text.encode_utf16().flat_map(u16::to_le_bytes).collect() }
            else { text.encode_utf16().flat_map(u16::to_be_bytes).collect() }
        };
        let (root, croot) = root();
        fs::write(root.join("source"), encode("\u{feff}🦀ref12 🦀ref345 🦀ref67")).unwrap();
        let handle = open(&croot);
        let found = find_regex_page(handle, 1, "🦀ref[0-9]{2,3}", encoding, 1, 1, 2, 1024, 64 * 1024 * 1024);
        for expected in ["\"requested_mode\":\"regex\"", "\"mode\":\"decoded-text-regex\"",
            "\"realized_mode\":\"decoded-text-regex\"", "\"case_sensitive\":true",
            "\"regex_syntax\":\"fcb-bounded-regex/1\"", "\"anchor_scope\":\"observed-stream\"",
            "\"match_semantics\":\"leftmost-longest-nonoverlapping\"", "\"literal_text\":null",
            "\"literal_original_hex\":null", "\"literal_sha256\":null", "\"search_complete\":true",
            "\"page_has_more_matches\":false", "\"retention\":\"match-witnesses-and-bounded-context\""] {
            assert!(found.contains(expected), "missing {expected}: {found}");
        }
        assert_eq!(number(&found, "matches_seen"), 3);
        assert_eq!(number(&found, "skipped_matches"), 1);
        assert_eq!(number(&found, "retained_hits"), 2);
        assert!(number(&found, "regex_transitions") > 0);
        let before = take(fcb_observed_reader_info(handle));
        fs::write(root.join("source"), b"new live bytes").unwrap();
        for (index, spelling) in ["🦀ref345", "🦀ref67"].into_iter().enumerate() {
            let selected = take(fcb_observed_reader_search_hit(handle, 1, index as u64));
            let original_hex: String = encode(spelling).iter().map(|byte| format!("{byte:02x}")).collect();
            assert!(selected.contains(&format!("\"text\":\"{spelling}\"")), "{selected}");
            assert!(selected.contains(&format!("\"original_hex\":\"{original_hex}\"")));
            assert!(selected.contains("\"witness_sha256\":\""));
            assert_eq!(number(&selected, "occurrence_id"), index as u64 + 2);
            assert_eq!(number(&selected, "additional_source_bytes_read"), 0);
        }
        assert_eq!(take(fcb_observed_reader_info(handle)), before);
        assert_eq!(fcb_observed_reader_close(handle), 1);
    }
}

#[test]
fn c_regex_context_keeps_original_assertion_scope_and_frozen_history() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (root, croot) = root();
    fs::write(root.join("source"), b"before\nref12\nafter\n").unwrap();
    let handle = open(&croot);
    let pattern = "(?m:^ref[0-9]{2}$)";
    let found = find_regex_page(handle, 1, pattern, 1, 1, 0, 8, 1024, 64 * 1024 * 1024);
    assert_eq!(number(&found, "matches_seen"), 1);
    let selected = take(fcb_observed_reader_search_hit(handle, 1, 0));
    fs::write(root.join("source"), b"beforexref12xafter\n").unwrap();
    let fresh = hit(handle, 1, 0);
    assert!(fresh.contains("\"witness_verified\":true"), "{fresh}");
    assert!(fresh.contains("\"regex_revalidated\":false"));
    assert!(fresh.contains("\"anchor_scope\":\"original-search-observation\""));
    assert!(fresh.contains("\"token_boundaries_verified\":false"));
    assert!(fresh.contains(&format!("\"regex_pattern\":\"{pattern}\"")));
    let fresh_id = number(&fresh, "observation");
    let before = take(fcb_observed_reader_info(handle));
    let excerpt = take(unsafe { fcb_observed_reader_search_excerpt(handle, 1, 0, None, std::ptr::null_mut()) });
    assert!(excerpt.contains("\"text\":\"before\\nref12\\nafter\\n\""), "{excerpt}");
    assert!(excerpt.contains("\"verification\":\"retained-original-search-bytes\""));
    assert_eq!(number(&excerpt, "additional_source_bytes_read"), 0);
    let excerpt_id = number(&excerpt, "observation");
    assert_eq!(number(&take(fcb_observed_reader_info(handle)), "payload_bytes_read"), number(&before, "payload_bytes_read"));
    fs::write(root.join("source"), b"beforexREF12xafter\n").unwrap();
    assert!(hit(handle, 1, 0).contains("OBSERVED_READER_SEARCH_HIT_CHANGED"));
    assert_eq!(take(fcb_observed_reader_search_hit(handle, 1, 0)), selected);
    assert!(find(handle, 2, "after", 1, 8, 1024).contains("\"search_complete\":true"));
    for observation in [fresh_id, excerpt_id] {
        let history = take(fcb_observed_reader_retained(handle, observation));
        assert!(history.contains(&format!("\"regex_pattern\":\"{pattern}\"")), "{history}");
        assert!(history.contains("\"query_generation\":\"1\""));
        assert!(history.contains("\"regex_revalidated\":false"));
        assert_eq!(number(&history, "additional_source_bytes_read"), 0);
    }
    assert_eq!(fcb_observed_reader_close(handle), 1);
}

#[test]
fn c_regex_rejects_bad_arguments_and_preserves_queries_until_a_partial_scan_is_accepted() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (root, croot) = root();
    fs::write(root.join("source"), b"ref12x ref345").unwrap();
    let handle = open(&croot);
    let found = find_regex_page(handle, 1, "ref[0-9]{2,3}", 1, 1, 0, 8, 1024, 64 * 1024 * 1024);
    assert_eq!(number(&found, "matches_seen"), 2);
    let selected = take(fcb_observed_reader_search_hit(handle, 1, 1));
    let before = take(fcb_observed_reader_info(handle));
    for (generation, pattern, code) in [(2, "a+", "REGEX_UNBOUNDED_MATCH"),
        (3, "(?i:a)", "REGEX_UNSUPPORTED_SYNTAX"), (4, "a{3,2}", "REGEX_SYNTAX")] {
        let rejected = find_regex_page(handle, generation, pattern, 1, 1, 0, 8, 1024, 64 * 1024 * 1024);
        assert!(rejected.contains(code), "{rejected}");
    }
    let pattern = CString::new("ref12").unwrap();
    let overlong = CString::new("x".repeat(1025)).unwrap();
    let invalid_utf8 = [255u8, 0];
    for pointer in [std::ptr::null(), overlong.as_ptr(), invalid_utf8.as_ptr().cast()] {
        let rejected = take(unsafe { fcb_observed_reader_find_regex_page(handle, 5, pointer, 1,
            1, 0, 8, 1024, 1024, None, std::ptr::null_mut()) });
        assert!(rejected.contains("OBSERVED_READER_HANDLE_INVALID_ARGUMENT"), "{rejected}");
    }
    for (generation, encoding, count, hits, work) in [(6, 0, 1, 8, 1024), (7, 1, 2, 8, 1024),
        (8, 1, 1, 257, 1024), (9, 1, 1, 8, 1024 * 1024 * 1024 + 1)] {
        let rejected = find_regex_page(handle, generation, "ref12", encoding, count, 0, hits, 1024, work);
        assert!(rejected.contains("\"status\":\"error\""), "{rejected}");
    }
    let canceled = take(unsafe { fcb_observed_reader_find_regex_page(handle, 10, pattern.as_ptr(), 1,
        1, 0, 8, 1024, 1024, Some(cancel_now), std::ptr::null_mut()) });
    assert!(canceled.contains("\"exit_code\":\"130\""), "{canceled}");
    assert_eq!(take(fcb_observed_reader_search_hit(handle, 1, 1)), selected);
    assert_eq!(take(fcb_observed_reader_info(handle)), before);

    let partial = find_regex_page(handle, 11, "ref12$", 1, 1, 0, 8, 5, 1024);
    assert!(partial.contains("\"state\":\"byte-limit\""), "{partial}");
    assert_eq!(number(&partial, "matches_seen"), 0);
    assert!(partial.contains("\"match_count_complete\":false"));
    let work = find_regex_page(handle, 12, "ref[0-9]{2,3}", 1, 1, 0, 8, 1024, 0);
    assert!(work.contains("\"state\":\"work-limit\""), "{work}");
    assert_eq!(number(&work, "max_regex_work"), 0);
    assert_eq!(number(&work, "regex_transitions"), 0);
    assert!(work.contains("\"search_complete\":false"));
    assert_eq!(fcb_observed_reader_close(handle), 1);
    let closed = find_regex_page(handle, 13, "ref12", 1, 1, 0, 8, 1024, 1024);
    assert!(closed.contains("OBSERVED_READER_HANDLE_UNKNOWN"), "{closed}");
}
