#![deny(unsafe_op_in_unsafe_fn)]

use super::*;
use super::super::reader_ffi::{fcb_reader_create, fcb_reader_close, FFI_TEST_LOCK};
use std::{ffi::{CStr, CString, OsString}, fs, os::unix::ffi::OsStringExt,
    sync::atomic::{AtomicU64, Ordering}};

fn take(pointer: *mut c_char) -> String {
    assert!(!pointer.is_null(), "expected bounded catalog-stream JSON");
    let result = unsafe { CStr::from_ptr(pointer) }.to_str().unwrap().to_owned();
    unsafe { crate::fcb_free_string(pointer) }; result
}
fn root() -> std::path::PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("fcb-catalog-stream-ffi-{}-{stamp}-{}",
        std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&root).unwrap(); root
}
fn number(text: &str, key: &str) -> u64 {
    text.split_once(&format!("\"{key}\":\"")).unwrap().1.split('"').next().unwrap().parse().unwrap()
}
fn open(handle: u64, root: &CStr, query: &[u8], mode: u64, case_sensitive: u64) -> String {
    take(unsafe { fcb_catalog_stream_open(handle, root.as_ptr(), 11, query.as_ptr(), query.len() as u64,
        mode, case_sensitive, 1, 0, std::ptr::null(), std::ptr::null(), 0, std::ptr::null(),
        32, 64 * 1024 * 1024, 1_048_576) })
}
fn drain(handle: u64) -> String {
    let mut report = take(fcb_catalog_stream_info(handle));
    for _ in 0..10_000 {
        assert!(report.contains("\"status\":\"ok\""), "{report}");
        if report.contains("\"more\":false") { return report; }
        report = take(fcb_catalog_stream_advance(handle, 11, number(&report, "revision"), 256));
    }
    panic!("bounded C query failed to finish: {report}");
}

fn open_regex(handle: u64, root: &CStr, pattern: &[u8], encoding: u64, work: u64) -> String {
    take(unsafe { fcb_catalog_stream_open_regex_with_encoding_policy(handle, root.as_ptr(), 11,
        pattern.as_ptr(), pattern.len() as u64, 1, 0, std::ptr::null(), std::ptr::null(),
        0, std::ptr::null(), 32, 64 * 1024 * 1024, 1_048_576, 0, encoding, work) })
}

#[test]
fn catalog_stream_c_soft_stop_keeps_active_regex_witnesses_and_replay_without_more_io() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    for encoding in [1, 2, 3] {
        let root = root();
        let path = root.join("large.rs");
        let text = format!(" id12 \0 id345 {}", "x".repeat(512 * 1024));
        let bytes: Vec<u8> = if encoding == 1 { text.as_bytes().to_vec() } else {
            text.encode_utf16().flat_map(|unit| if encoding == 2 { unit.to_le_bytes() } else { unit.to_be_bytes() }).collect()
        };
        fs::write(&path, &bytes).unwrap();
        let croot = CString::new(root.to_str().unwrap()).unwrap();
        let handle = fcb_catalog_stream_create(); assert_ne!(handle, 0);
        let mut report = open_regex(handle, &croot, br"id[0-9]{2,3}|\0", encoding, 64 * 1024 * 1024);
        for _ in 0..1000 {
            assert!(report.contains("\"status\":\"ok\""), "{report}");
            if number(&report, "regex_transitions") > 0 { break; }
            report = take(fcb_catalog_stream_advance(handle, 11, number(&report, "revision"), 1));
        }
        assert!(number(&report, "regex_transitions") > 0);
        assert_eq!(number(&report, "retained_hits"), 0);
        assert_eq!(number(&report, "files_examined"), 0);
        assert!(number(&report, "payload_bytes_read") < bytes.len() as u64);
        let before = [number(&report, "payload_bytes_read"), number(&report, "read_calls"), number(&report, "regex_transitions")];
        let old_revision = number(&report, "revision");
        let stopped = take(fcb_catalog_stream_stop(handle, 11));
        assert!(stopped.contains("\"stop_reason\":\"user-stopped\""), "{stopped}");
        assert!(stopped.contains("\"file_state\":\"user-stopped\""));
        assert!(stopped.contains("\"selection_available\":true"));
        assert!(stopped.contains("\"match_count_complete\":false"));
        assert_eq!(number(&stopped, "retained_hits"), 3); assert_eq!(number(&stopped, "matches_seen"), 3);
        assert_eq!(number(&stopped, "incomplete_files"), 1);
        assert_eq!(number(&stopped, "retained_witness_bytes"), if encoding == 1 { 10 } else { 20 });
        assert_eq!([number(&stopped, "payload_bytes_read"), number(&stopped, "read_calls"), number(&stopped, "regex_transitions")], before);
        let revision = number(&stopped, "revision"); assert!(revision > old_revision);
        assert!(take(fcb_catalog_stream_page(handle, 11, old_revision, 0, 32)).contains("\"status\":\"error\""));
        assert_eq!(take(fcb_catalog_stream_stop(handle, 11)), stopped);
        assert!(take(fcb_catalog_stream_advance(handle, 11, revision, 1)).contains("CATALOG_STREAM_NO_MORE_RESULTS"));
        fs::write(&path, b"live source changed after stop").unwrap();
        let pointer = fcb_catalog_stream_hit(handle, 11, revision, 1);
        assert_eq!(fcb_catalog_stream_close(handle), 1);
        let witness = take(pointer);
        let expected = if encoding == 1 { "00" } else { "0000" };
        assert!(witness.contains(&format!("\"original_hex\":\"{expected}\"")), "{witness}");
        assert!(witness.contains("\"file_state\":\"user-stopped\""));
        assert!(witness.contains("\"regex_revalidated\":false"));
        assert!(witness.contains("\"additional_source_bytes_read\":\"0\""));
    }
}

#[test]
fn actual_catalog_stream_c_api_retains_raw_path_utf16_witnesses_after_close() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let root = root();
    let directory = root.join(OsString::from_vec(b"src-\xff".to_vec()));
    fs::create_dir(&directory).unwrap();
    let path = directory.join(OsString::from_vec(b"raw-\xff.rs".to_vec()));
    let sibling = root.join(OsString::from_vec(b"src-\xff-old".to_vec()));
    fs::create_dir(&sibling).unwrap();
    fs::write(sibling.join("decoy.rs"), b"needle").unwrap();
    let bytes: Vec<u8> = "\u{feff}before needle after\r\n".encode_utf16().flat_map(u16::to_be_bytes).collect();
    fs::write(&path, bytes).unwrap();
    let croot = CString::new(root.to_str().unwrap()).unwrap();
    let handle = fcb_catalog_stream_create(); assert_ne!(handle, 0);
    let mut query = b"needle".to_vec();
    let scope = CString::new(b"src-\xff".to_vec()).unwrap();
    let initial = take(unsafe { fcb_catalog_stream_open(handle, croot.as_ptr(), 11,
        query.as_ptr(), query.len() as u64, 0, 1, 1, 0, std::ptr::null(), std::ptr::null(),
        1, scope.as_ptr(), 32, 64 * 1024 * 1024, 1_048_576) });
    drop(scope);
    assert!(initial.contains("\"scope_path\":null"), "{initial}");
    assert!(initial.contains("\"scope_path_hex\":\"7372632dff\""), "{initial}");
    assert!(initial.contains("\"schema\":\"fcb.catalog-stream/1\""));
    assert_eq!(number(&initial, "revision"), 1);
    assert_eq!(number(&initial, "payload_bytes_read"), 0);
    assert!(initial.contains("\"requested_encoding\":\"auto\""));
    query.fill(b'x'); // The immutable query must own its foreign bytes.
    let complete = drain(handle); let revision = number(&complete, "revision");
    assert_eq!(number(&complete, "matches_seen"), 1, "{complete}");
    assert!(complete.contains("\"search_complete\":true"));
    let page = take(fcb_catalog_stream_page(handle, 11, revision, 0, 32));
    assert!(page.contains("7261772dff2e7273"), "{page}");
    assert!(!page.contains("node_ordinal"));
    fs::write(path, b"changed after search").unwrap();
    let pointer = fcb_catalog_stream_hit(handle, 11, revision, 0);
    assert_eq!(fcb_catalog_stream_close(handle), 1);
    let hit = take(pointer);
    assert!(hit.contains("\"encoding\":\"utf16be\""), "{hit}");
    assert!(hit.contains("\"requested_encoding\":\"auto\""));
    assert!(hit.contains("\"original_hex\":\"006e006500650064006c0065\""), "{hit}");
    assert!(hit.contains("\"text\":\"needle\""));
    assert!(hit.contains("\"additional_source_bytes_read\":\"0\""));
    assert_eq!(fcb_catalog_stream_cancel(handle), 0);
    assert!(take(fcb_catalog_stream_info(handle)).contains("CATALOG_STREAM_HANDLE_UNKNOWN"));
}

#[test]
fn catalog_stream_c_scalar_bounds_precede_pointer_reads_and_handles_do_not_alias() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let handle = fcb_catalog_stream_create(); assert_ne!(handle, 0);
    let reader = fcb_reader_create(); assert_ne!(reader, 0); assert_ne!(handle, reader);
    assert!(take(fcb_catalog_stream_info(reader)).contains("CATALOG_STREAM_HANDLE_UNKNOWN"));
    let dangling = std::ptr::NonNull::<u8>::dangling().as_ptr();
    for length in [0, 1025, u64::MAX] {
        let error = take(unsafe { fcb_catalog_stream_open(handle, dangling.cast(), 11, dangling,
            length, 0, 1, 1, 0, dangling.cast(), dangling.cast(), 0, dangling.cast(), 32, 1024, 1024) });
        assert!(error.contains("CATALOG_STREAM_HANDLE_INVALID_ARGUMENT"));
    }
    for (mode, case_sensitive, count_all, path_kind, max_matches, max_bytes, max_calls) in [
        (3, 1, 1, 0, 32, 1024, 1024), (0, 2, 1, 0, 32, 1024, 1024),
        (0, 1, 2, 0, 32, 1024, 1024), (0, 1, 1, 4, 32, 1024, 1024),
        (0, 1, 0, 0, 0, 1024, 1024), (0, 1, 1, 0, 257, 1024, 1024), (0, 1, 1, 0, 32, 0, 1024),
        (0, 1, 1, 0, 32, 1024, 1_048_577),
    ] {
        let error = take(unsafe { fcb_catalog_stream_open(handle, dangling.cast(), 11, dangling,
            1, mode, case_sensitive, count_all, 0, dangling.cast(), dangling.cast(), path_kind,
            dangling.cast(), max_matches, max_bytes, max_calls) });
        assert!(error.contains("CATALOG_STREAM_HANDLE_INVALID_ARGUMENT"));
    }
    let root = root(); let croot = CString::new(root.to_str().unwrap()).unwrap();
    let invalid_utf8 = [0xff];
    let invalid = open(handle, &croot, &invalid_utf8, 0, 1);
    assert!(invalid.contains("CATALOG_STREAM_HANDLE_INVALID_ARGUMENT"));
    assert!(take(fcb_catalog_stream_info(handle)).contains("CATALOG_STREAM_HANDLE_NOT_OPEN"));
    let initial = open(handle, &croot, b"missing", 0, 1);
    assert!(initial.contains("\"status\":\"ok\""));
    let complete = drain(handle); let revision = number(&complete, "revision");
    assert!(complete.contains("\"search_complete\":true"), "{complete}");
    assert_eq!(number(&complete, "matches_seen"), 0);
    assert!(take(fcb_catalog_stream_page(handle, 12, revision, 0, 32)).contains("\"status\":\"error\""));
    assert!(take(fcb_catalog_stream_page(handle, 11, revision, 0, 33)).contains("\"status\":\"error\""));
    assert!(take(fcb_catalog_stream_hit(handle, 11, revision, 0)).contains("\"status\":\"error\""));
    assert!(take(fcb_catalog_stream_advance(handle, 11, revision, 0)).contains("\"status\":\"error\""));
    assert!(take(fcb_catalog_stream_advance(handle, 11, revision, 257)).contains("\"status\":\"error\""));
    assert_eq!(fcb_catalog_stream_close(handle), 1); assert_eq!(fcb_reader_close(reader), 1);
    for pointer in [fcb_catalog_stream_info(u64::MAX), fcb_catalog_stream_page(u64::MAX, 1, 1, 0, 1),
        fcb_catalog_stream_hit(u64::MAX, 1, 1, 0), fcb_catalog_stream_advance(u64::MAX, 1, 1, 1),
        fcb_catalog_stream_stop(u64::MAX, 1)] {
        let reply = take(pointer);
        assert!(reply.len() < 4096); assert!(reply.contains("\"status\":\"error\""));
    }
}

#[test]
fn catalog_stream_c_modes_case_scope_and_ordinal_windows_reach_shared_search() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let root = root();
    fs::write(root.join("source.rs"), b"needle needle_tail NEEDLE\n").unwrap();
    fs::write(root.join("source.txt"), b"needle\n").unwrap();
    let croot = CString::new(root.to_str().unwrap()).unwrap();
    for (mode, case_sensitive, expected) in [(0, 1, 3), (0, 0, 4), (1, 1, 2), (2, 1, 3)] {
        let handle = fcb_catalog_stream_create(); assert_ne!(handle, 0);
        let initial = open(handle, &croot, b"needle", mode, case_sensitive);
        assert!(initial.contains("\"status\":\"ok\""), "{initial}");
        let complete = drain(handle);
        assert_eq!(number(&complete, "matches_seen"), expected, "{complete}");
        assert_eq!(fcb_catalog_stream_close(handle), 1);
    }
    let extensions = CString::new("rs").unwrap();
    let handle = fcb_catalog_stream_create(); assert_ne!(handle, 0);
    let initial = take(unsafe { fcb_catalog_stream_open(handle, croot.as_ptr(), 11, b"needle".as_ptr(),
        6, 0, 1, 1, 1, extensions.as_ptr(), std::ptr::null(), 0, std::ptr::null(), 1, 1024, 1024) });
    assert!(initial.contains("\"status\":\"ok\""), "{initial}");
    let complete = drain(handle);
    assert_eq!(number(&complete, "matches_seen"), 2, "{complete}");
    assert_eq!(number(&complete, "skipped_matches"), 1);
    assert_eq!(number(&complete, "retained_hits"), 1);
    assert_eq!(number(&complete, "eligible_files"), 1);
    assert_eq!(number(&complete, "excluded_files"), 1);
    assert_eq!(fcb_catalog_stream_close(handle), 1);
}

#[test]
fn catalog_stream_c_signatures_match_public_header() {
    let _: extern "C" fn() -> u64 = fcb_catalog_stream_create;
    let _: unsafe extern "C" fn(u64, *const c_char, u64, *const u8, u64, u64, u64, u64,
        u64, *const c_char, *const c_char, u64, *const c_char, u64, u64, u64) -> *mut c_char = fcb_catalog_stream_open;
    let _: unsafe extern "C" fn(u64, *const c_char, u64, *const u8, u64, u64, u64, u64,
        u64, *const c_char, *const c_char, u64, *const c_char, u64, u64, u64, u64, u64)
        -> *mut c_char = fcb_catalog_stream_open_with_encoding_policy;
    let _: unsafe extern "C" fn(u64, *const c_char, u64, *const u8, u64, u64, u64,
        *const c_char, *const c_char, u64, *const c_char, u64, u64, u64, u64, u64, u64)
        -> *mut c_char = fcb_catalog_stream_open_regex_with_encoding_policy;
    let _: extern "C" fn(u64) -> *mut c_char = fcb_catalog_stream_info;
    let _: extern "C" fn(u64, u64, u64, u64) -> *mut c_char = fcb_catalog_stream_advance;
    let _: extern "C" fn(u64, u64, u64, u64, u64) -> *mut c_char = fcb_catalog_stream_page;
    let _: extern "C" fn(u64, u64, u64, u64) -> *mut c_char = fcb_catalog_stream_hit;
    let _: extern "C" fn(u64, u64) -> *mut c_char = fcb_catalog_stream_stop;
    let _: extern "C" fn(u64) -> u8 = fcb_catalog_stream_cancel;
    let _: extern "C" fn(u64) -> u8 = fcb_catalog_stream_close;
    let header = include_str!("../include/fcb_catalog_stream.h");
    for name in ["create", "open", "open_with_encoding_policy", "open_regex_with_encoding_policy", "info", "advance", "page", "hit", "stop", "cancel", "close"] {
        let symbol = format!("fcb_catalog_stream_{name}(");
        assert_eq!(header.matches(&symbol).count(), 1, "{symbol}");
    }
}

#[test]
fn catalog_stream_policy_searches_excluded_sources_with_exact_witnesses_and_unchanged_hit_limits() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    // Keep the socket fixture short enough for macOS's sockaddr_un path.
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("fcbps-{}-{stamp}", std::process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(root.join(".gitignore"), b"ignored.rs\n").unwrap();
    fs::write(root.join("visible.rs"), b"needle ordinary").unwrap();
    fs::write(root.join("ignored.rs"), b"needle ignored").unwrap();
    fs::create_dir(root.join("target")).unwrap();
    let generated: Vec<u8> = "\u{feff}needle generated".encode_utf16().flat_map(u16::to_be_bytes).collect();
    fs::write(root.join("target/generated.rs"), generated).unwrap();
    fs::create_dir(root.join(".fcb-cache")).unwrap();
    fs::write(root.join(".fcb-cache/private.rs"), b"needle owned artifact").unwrap();
    std::os::unix::fs::symlink(root.join("ignored.rs"), root.join("alias.rs")).unwrap();
    let _socket = std::os::unix::net::UnixListener::bind(root.join("s")).unwrap();
    let croot = CString::new(root.to_str().unwrap()).unwrap();
    let ordinary = fcb_catalog_stream_create(); assert_ne!(ordinary, 0);
    assert!(open(ordinary, &croot, b"needle", 0, 1).contains("\"discovery_policy\":\"repository-rules-v1\""));
    let default_report = drain(ordinary);
    assert_eq!(number(&default_report, "matches_seen"), 1, "{default_report}");
    assert_eq!(fcb_catalog_stream_close(ordinary), 1);

    let extensions = CString::new("rs").unwrap();
    for limit in [1, 32] {
        let handle = fcb_catalog_stream_create(); assert_ne!(handle, 0);
        let initial = take(unsafe { fcb_catalog_stream_open_with_policy(handle, croot.as_ptr(), 11,
            b"needle".as_ptr(), 6, 0, 1, 1, 0, extensions.as_ptr(), std::ptr::null(),
            0, std::ptr::null(), limit, 1024, 1024, 1) });
        assert!(initial.contains("\"status\":\"ok\""), "{initial}");
        assert!(initial.contains("\"discovery_policy\":\"all-regular-files/no-rule-files-v1\""));
        assert!(initial.contains("\"rule_files_enabled\":false,\"rule_policy\":null"));
        assert_eq!(number(&initial, "payload_bytes_read"), 0);
        let report = drain(handle);
        assert!(report.contains("\"search_complete\":true"), "{report}");
        assert_eq!(number(&report, "matches_seen"), 3);
        assert_eq!(number(&report, "retained_hits"), limit.min(3));
        assert_eq!(number(&report, "max_matches"), limit);
        assert_eq!(number(&report, "symlinks_not_followed"), 1);
        assert_eq!(number(&report, "special_objects"), 1);
        if limit == 1 {
            assert!(report.contains("\"truncated\":true"));
            assert_eq!(fcb_catalog_stream_close(handle), 1);
            continue;
        }
        assert!(report.contains("\"hex\":\"7461726765742f67656e6572617465642e7273\""));
        assert!(report.contains("\"encoding\":\"utf16be\""));
        let ignored = report.split("\"index\":\"").skip(1).find_map(|row| {
            row.contains("\"hex\":\"69676e6f7265642e7273\"")
                .then(|| row.split('"').next().unwrap().parse::<u64>().unwrap())
        }).unwrap();
        let revision = number(&report, "revision");
        fs::write(root.join("ignored.rs"), b"changed after the search").unwrap();
        let pointer = fcb_catalog_stream_hit(handle, 11, revision, ignored);
        assert_eq!(fcb_catalog_stream_close(handle), 1);
        let witness = take(pointer);
        assert!(witness.contains("\"original_hex\":\"6e6565646c65\""), "{witness}");
        assert!(witness.contains("\"additional_source_bytes_read\":\"0\""));
    }
}

#[test]
fn catalog_stream_policy_rejects_unknown_values_before_pointers_and_ignores_malformed_configuration() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let root = root();
    fs::write(root.join(".gitignore"), [0xff]).unwrap();
    fs::write(root.join("kept.rs"), b"needle").unwrap();
    let croot = CString::new(root.to_str().unwrap()).unwrap();
    let ordinary = fcb_catalog_stream_create(); assert_ne!(ordinary, 0);
    let initial = open(ordinary, &croot, b"needle", 0, 1);
    assert!(initial.contains("RULE_INVALID_ENCODING"), "{initial}");
    let report = drain(ordinary);
    assert!(report.contains("\"search_complete\":false"));
    assert_eq!(number(&report, "matches_seen"), 0);
    assert_eq!(fcb_catalog_stream_close(ordinary), 1);

    let handle = fcb_catalog_stream_create(); assert_ne!(handle, 0);
    let dangling = std::ptr::NonNull::<u8>::dangling().as_ptr();
    for policy in [2, u64::MAX] {
        let error = take(unsafe { fcb_catalog_stream_open_with_policy(handle, dangling.cast(), 11,
            dangling, 1, 0, 1, 1, 0, dangling.cast(), dangling.cast(), 0, dangling.cast(),
            32, 1024, 1024, policy) });
        assert!(error.len() < 4096);
        assert!(error.contains("CATALOG_STREAM_HANDLE_INVALID_ARGUMENT"), "{error}");
        assert!(take(fcb_catalog_stream_info(handle)).contains("CATALOG_STREAM_HANDLE_NOT_OPEN"));
    }
    // The broader discovery scope cannot relax the pre-pointer scalar bounds.
    for (length, limit, bytes) in [(1025, 32, 1024), (1, 257, 1024), (1, 32, 0)] {
        let error = take(unsafe { fcb_catalog_stream_open_with_policy(handle, dangling.cast(), 11,
            dangling, length, 0, 1, 1, 0, dangling.cast(), dangling.cast(), 0, dangling.cast(),
            limit, bytes, 1024, 1) });
        assert!(error.contains("CATALOG_STREAM_HANDLE_INVALID_ARGUMENT"), "{error}");
    }
    let extensions = CString::new("rs").unwrap();
    let initial = take(unsafe { fcb_catalog_stream_open_with_policy(handle, croot.as_ptr(), 11,
        b"needle".as_ptr(), 6, 0, 1, 1, 0, extensions.as_ptr(), std::ptr::null(),
        0, std::ptr::null(), 32, 1024, 1024, 1) });
    assert!(initial.contains("\"status\":\"ok\""), "{initial}");
    assert!(initial.contains("\"rule_files_enabled\":false,\"rule_policy\":null"));
    assert!(!initial.contains("configuration_bytes_read"));
    let report = drain(handle);
    assert!(report.contains("\"search_complete\":true"), "{report}");
    assert_eq!(number(&report, "matches_seen"), 1);
    assert_eq!(number(&report, "payload_bytes_read"), 6);
    assert_eq!(fcb_catalog_stream_close(handle), 1);

    let _: unsafe extern "C" fn(u64, *const c_char, u64, *const u8, u64, u64, u64,
        u64, u64, *const c_char, *const c_char, u64, *const c_char, u64, u64, u64,
        u64) -> *mut c_char = fcb_catalog_stream_open_with_policy;
    assert_eq!(include_str!("../include/fcb_catalog_stream.h").matches("fcb_catalog_stream_open_with_policy(").count(), 1);
}

#[test]
fn count_only_text_and_raw_queries_report_matches_without_witnesses() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let root = root();
    fs::write(root.join("one.txt"), b"banana").unwrap();
    let root = CString::new(root.to_str().unwrap()).unwrap();
    let needle = b"ana";
    for raw in [false, true] {
        let handle = fcb_catalog_stream_create();
        let empty = std::ptr::null();
        let first = if raw {
            unsafe { fcb_catalog_stream_open_raw(handle, root.as_ptr(), 11, needle.as_ptr(), 3,
                1, 0, empty, empty, 0, empty, 0, 1024, 1024) }
        } else {
            unsafe { fcb_catalog_stream_open(handle, root.as_ptr(), 11, needle.as_ptr(), 3,
                0, 1, 1, 0, empty, empty, 0, empty, 0, 1024, 1024) }
        };
        assert!(take(first).contains("\"status\":\"ok\""));
        let terminal = drain(handle);
        assert!(terminal.contains(if raw { "\"requested_encoding\":null" }
            else { "\"requested_encoding\":\"auto\"" }), "{terminal}");
        assert_eq!(number(&terminal, "matches_seen"), 2);
        assert_eq!(number(&terminal, "retained_hits"), 0);
        assert!(terminal.contains("\"match_count_complete\":true"));
        assert_eq!(fcb_catalog_stream_close(handle), 1);
    }
}

#[test]
fn explicit_catalog_decoders_retain_bomless_utf16_windows_and_immutable_receipts() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let needle = "😀 Cafe\u{301}";
    for (encoding, name, expected_hex) in [
        (2, "utf16le", "3dd800de200043006100660065000103"),
        (3, "utf16be", "d83dde00002000430061006600650301"),
    ] {
        let root = root();
        fs::write(root.join(".gitignore"), b"ignored.rs\n").unwrap();
        let path = root.join("ignored.rs");
        let content = format!("{needle} first\n{needle} second\n");
        let bytes: Vec<_> = content.encode_utf16().flat_map(|unit|
            if encoding == 2 { unit.to_le_bytes() } else { unit.to_be_bytes() }).collect();
        fs::write(&path, &bytes).unwrap();
        let root = CString::new(root.to_str().unwrap()).unwrap();
        let extensions = CString::new("rs").unwrap();
        let handle = fcb_catalog_stream_create(); assert_ne!(handle, 0);
        let mut query = needle.as_bytes().to_vec();
        let initial = take(unsafe { fcb_catalog_stream_open_with_encoding_policy(handle, root.as_ptr(),
            11, query.as_ptr(), query.len() as u64, 0, 1, 1, 1, extensions.as_ptr(),
            std::ptr::null(), 0, std::ptr::null(), 1, 1024, 1024, 1, encoding) });
        query.fill(b'x');
        drop(extensions);
        let requested = format!("\"requested_encoding\":\"{name}\"");
        assert!(initial.contains(&requested), "{initial}");
        assert!(initial.contains("\"discovery_policy\":\"all-regular-files/no-rule-files-v1\""));
        assert_eq!(number(&initial, "payload_bytes_read"), 0);
        let advanced = take(fcb_catalog_stream_advance(handle, 11, 1, 2));
        let replay = take(fcb_catalog_stream_advance(handle, 11, 1, 256));
        assert_eq!(number(&advanced, "revision"), number(&replay, "revision"));
        assert_eq!(number(&advanced, "payload_bytes_read"), number(&replay, "payload_bytes_read"));
        let complete = drain(handle);
        let revision = number(&complete, "revision");
        assert!(complete.contains("\"search_complete\":true"), "{complete}");
        assert_eq!(number(&complete, "matches_seen"), 2);
        assert_eq!(number(&complete, "skipped_matches"), 1);
        assert_eq!(number(&complete, "retained_hits"), 1);
        assert_eq!(number(&complete, "payload_bytes_read"), bytes.len() as u64);
        let page = take(fcb_catalog_stream_page(handle, 11, revision, 0, 32));
        let info = take(fcb_catalog_stream_info(handle));
        let stopped = take(fcb_catalog_stream_stop(handle, 11));
        for receipt in [&advanced, &replay, &complete, &page, &info, &stopped] {
            assert!(receipt.contains(&requested), "{receipt}");
        }
        fs::write(&path, b"the live source changed").unwrap();
        let pointer = fcb_catalog_stream_hit(handle, 11, revision, 0);
        assert_eq!(fcb_catalog_stream_close(handle), 1);
        let hit = take(pointer);
        assert!(hit.contains(&requested), "{hit}");
        assert!(hit.contains(&format!("\"encoding\":\"{name}\"")), "{hit}");
        assert!(hit.contains(&format!("\"text\":\"{needle}\"")), "{hit}");
        assert!(hit.contains(&format!("\"original_hex\":\"{expected_hex}\"")), "{hit}");
        assert!(hit.contains("\"original_range\":{\"start\":\"30\",\"end\":\"46\"}"), "{hit}");
        assert!(hit.contains("\"additional_source_bytes_read\":\"0\""));
    }
}

#[test]
fn explicit_catalog_decoders_reach_all_text_modes_and_do_not_switch_for_conflicting_boms() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    for (encoding, name) in [(1, "utf8"), (2, "utf16le"), (3, "utf16be")] {
        let root = root();
        let content = "needle needle_tail NEEDLE required";
        let bytes: Vec<u8> = match encoding {
            1 => [b"\xef\xbb\xbf".as_slice(), content.as_bytes()].concat(),
            2 => content.encode_utf16().flat_map(u16::to_le_bytes).collect(),
            _ => content.encode_utf16().flat_map(u16::to_be_bytes).collect(),
        };
        fs::write(root.join("source.rs"), bytes).unwrap();
        let root = CString::new(root.to_str().unwrap()).unwrap();
        for (mode, case_sensitive, query) in [(0, 1, "needle"), (1, 0, "needle"), (2, 1, "needle required")] {
            let handle = fcb_catalog_stream_create(); assert_ne!(handle, 0);
            let initial = take(unsafe { fcb_catalog_stream_open_with_encoding_policy(handle,
                root.as_ptr(), 11, query.as_ptr(), query.len() as u64, mode, case_sensitive, 1, 0,
                std::ptr::null(), std::ptr::null(), 0, std::ptr::null(), 32, 1024, 1024, 0, encoding) });
            assert!(initial.contains("\"status\":\"ok\""), "{initial}");
            let complete = drain(handle);
            assert!(complete.contains(&format!("\"requested_encoding\":\"{name}\"")), "{complete}");
            assert!(complete.contains("\"search_complete\":true"), "{complete}");
            assert_eq!(number(&complete, "matches_seen"), 2, "{complete}");
            assert_eq!(fcb_catalog_stream_close(handle), 1);
        }
    }
    let root = root();
    fs::write(root.join("utf16.rs"), b"\xff\xfen\0e\0e\0d\0l\0e\0").unwrap();
    let root = CString::new(root.to_str().unwrap()).unwrap();
    let handle = fcb_catalog_stream_create(); assert_ne!(handle, 0);
    let initial = take(unsafe { fcb_catalog_stream_open_with_encoding_policy(handle, root.as_ptr(),
        11, b"needle".as_ptr(), 6, 0, 1, 1, 0, std::ptr::null(), std::ptr::null(),
        0, std::ptr::null(), 32, 1024, 1024, 0, 1) });
    assert!(initial.contains("\"requested_encoding\":\"utf8\""));
    let complete = drain(handle);
    assert_eq!(number(&complete, "unsupported_files"), 1, "{complete}");
    assert_eq!(number(&complete, "matches_seen"), 0);
    assert!(complete.contains("\"search_complete\":false"));
    assert_eq!(fcb_catalog_stream_close(handle), 1);
}

#[test]
fn explicit_catalog_decoder_and_window_refusals_precede_every_foreign_pointer_read() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let handle = fcb_catalog_stream_create(); assert_ne!(handle, 0);
    let dangling = std::ptr::NonNull::<u8>::dangling().as_ptr();
    for (policy, encoding, start_after, matches) in [
        (0, 4, 0, 32), (1, u64::MAX, 0, 32), (2, 2, 0, 32),
        (0, 2, u64::MAX, 0), (1, 3, u64::MAX - 32, 32),
        (0, 1, u64::MAX, 1),
    ] {
        let error = take(unsafe { fcb_catalog_stream_open_with_encoding_policy(handle,
            dangling.cast(), 11, dangling, 1, 0, 1, 1, start_after, dangling.cast(),
            dangling.cast(), 0, dangling.cast(), matches, 1024, 1024, policy, encoding) });
        assert!(error.contains("CATALOG_STREAM_HANDLE_INVALID_ARGUMENT"), "{error}");
        assert!(error.len() < 4096);
        assert!(take(fcb_catalog_stream_info(handle)).contains("CATALOG_STREAM_HANDLE_NOT_OPEN"));
    }
    // Legacy text admission shares the checked result-window arithmetic.
    let error = take(unsafe { fcb_catalog_stream_open(handle, dangling.cast(), 11, dangling,
        1, 0, 1, 1, u64::MAX, dangling.cast(), dangling.cast(), 0, dangling.cast(), 32, 1024, 1024) });
    assert!(error.contains("CATALOG_STREAM_HANDLE_INVALID_ARGUMENT"), "{error}");
    let root = root();
    fs::write(root.join("source.rs"), b"n\0e\0e\0d\0l\0e\0").unwrap();
    let root = CString::new(root.to_str().unwrap()).unwrap();
    let initial = take(unsafe { fcb_catalog_stream_open_with_encoding_policy(handle, root.as_ptr(),
        11, b"needle".as_ptr(), 6, 0, 1, 1, 0, std::ptr::null(), std::ptr::null(),
        0, std::ptr::null(), 32, 1024, 1024, 0, 2) });
    assert!(initial.contains("\"status\":\"ok\""), "{initial}");
    assert_eq!(number(&drain(handle), "matches_seen"), 1);
    assert_eq!(fcb_catalog_stream_close(handle), 1);
}

#[test]
fn catalog_stream_regex_c_retains_distinct_utf16_and_nul_witnesses_after_close() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    for (encoding, name, first_hex, last_hex) in [
        (2, "utf16le", "3ed880dd6900640031003200", "3ed880dd69006400330034003500"),
        (3, "utf16be", "d83edd800069006400310032", "d83edd8000690064003300340035"),
    ] {
        let root = root();
        let path = root.join("source.rs");
        let bytes: Vec<_> = "🦀id12 \0 🦀id345".encode_utf16().flat_map(|unit|
            if encoding == 2 { unit.to_le_bytes() } else { unit.to_be_bytes() }).collect();
        fs::write(&path, &bytes).unwrap();
        let croot = CString::new(root.to_str().unwrap()).unwrap();
        let handle = fcb_catalog_stream_create(); assert_ne!(handle, 0);
        let mut pattern = r"🦀id[0-9]{2,3}|\0".as_bytes().to_vec();
        let initial = open_regex(handle, &croot, &pattern, encoding, 64 * 1024 * 1024);
        pattern.fill(b'x');
        assert!(initial.contains("\"mode\":\"decoded-text-regex\""), "{initial}");
        assert!(initial.contains("\"capture_kind\":\"match-witnesses-with-context\""));
        assert!(initial.contains("\"anchor_scope\":\"observed-stream\""));
        assert_eq!(number(&initial, "payload_bytes_read"), 0);
        assert_eq!(number(&initial, "regex_transitions"), 0);
        let complete = drain(handle);
        assert!(complete.contains("\"search_complete\":true"), "{complete}");
        assert!(complete.contains(&format!("\"requested_encoding\":\"{name}\"")));
        assert_eq!(number(&complete, "matches_seen"), 3);
        assert_eq!(number(&complete, "retained_hits"), 3);
        assert_eq!(number(&complete, "payload_bytes_read"), bytes.len() as u64);
        assert!(number(&complete, "regex_transitions") > 0);
        let revision = number(&complete, "revision");
        let page = take(fcb_catalog_stream_page(handle, 11, revision, 1, 2));
        assert_eq!(number(&page, "payload_bytes_read"), bytes.len() as u64);
        fs::write(&path, b"the live source changed").unwrap();
        let pointers = [fcb_catalog_stream_hit(handle, 11, revision, 0),
            fcb_catalog_stream_hit(handle, 11, revision, 1),
            fcb_catalog_stream_hit(handle, 11, revision, 2)];
        assert_eq!(fcb_catalog_stream_close(handle), 1);
        // Every returned string owns its response even after the source and
        // native session have gone away; each variable-length hit owns its bytes.
        for (pointer, start, end, original) in [
            (pointers[0], 0, 12, first_hex), (pointers[1], 14, 16, "0000"),
            (pointers[2], 18, 32, last_hex),
        ] {
            let hit = take(pointer);
            assert!(hit.contains(&format!("\"original_range\":{{\"start\":\"{start}\",\"end\":\"{end}\"}}")), "{hit}");
            assert!(hit.contains(&format!("\"original_hex\":\"{original}\"")), "{hit}");
            assert!(hit.contains("\"additional_source_bytes_read\":\"0\""));
        }
    }
}

#[test]
fn catalog_stream_regex_c_shares_work_across_files_and_completes_empty_zero_work() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let reference = root();
    let text = b"r1 ".repeat(1024);
    fs::write(reference.join("one.rs"), &text).unwrap();
    let reference = CString::new(reference.to_str().unwrap()).unwrap();
    let single = fcb_catalog_stream_create(); assert_ne!(single, 0);
    assert!(open_regex(single, &reference, b"r[0-9]", 0, 64 * 1024 * 1024).contains("\"status\":\"ok\""));
    let single_report = drain(single);
    assert!(single_report.contains("\"search_complete\":true"), "{single_report}");
    let one_file_work = number(&single_report, "regex_transitions");
    assert!(one_file_work > 1);
    assert_eq!(fcb_catalog_stream_close(single), 1);

    let files = root();
    for name in ["a.rs", "b.rs", "c.rs"] { fs::write(files.join(name), &text).unwrap(); }
    let files = CString::new(files.to_str().unwrap()).unwrap();
    let handle = fcb_catalog_stream_create(); assert_ne!(handle, 0);
    let allowance = one_file_work + one_file_work / 2;
    assert!(open_regex(handle, &files, b"r[0-9]", 0, allowance).contains("\"status\":\"ok\""));
    let partial = drain(handle);
    assert!(partial.contains("\"stop_reason\":\"regex-work-limit\""), "{partial}");
    assert!(partial.contains("\"search_complete\":false"));
    assert!(partial.contains("\"match_count_complete\":false"));
    assert_eq!(number(&partial, "files_examined"), 2);
    assert_eq!(number(&partial, "max_regex_work"), allowance);
    assert_eq!(number(&partial, "regex_transitions"), allowance);
    assert!(number(&partial, "matches_seen") >= 1024);
    assert!(number(&partial, "matches_seen") < 3072);
    assert!(number(&partial, "payload_bytes_read") <= 2 * text.len() as u64);
    assert_eq!(fcb_catalog_stream_close(handle), 1);

    let empty = root();
    fs::write(empty.join("a.rs"), b"").unwrap();
    fs::write(empty.join("b.rs"), b"").unwrap();
    let cempty = CString::new(empty.to_str().unwrap()).unwrap();
    for nonempty in [false, true] {
        if nonempty { fs::write(empty.join("a.rs"), b"r1").unwrap(); }
        let handle = fcb_catalog_stream_create(); assert_ne!(handle, 0);
        assert!(open_regex(handle, &cempty, b"r[0-9]", 0, 0).contains("\"status\":\"ok\""));
        let report = drain(handle);
        assert_eq!(number(&report, "regex_transitions"), 0);
        assert_eq!(number(&report, "matches_seen"), 0);
        if nonempty {
            assert!(report.contains("\"stop_reason\":\"regex-work-limit\""), "{report}");
            assert!(report.contains("\"search_complete\":false"));
        } else {
            assert!(report.contains("\"search_complete\":true"), "{report}");
            assert_eq!(number(&report, "files_examined"), 2);
            assert_eq!(number(&report, "payload_bytes_read"), 0);
        }
        assert_eq!(fcb_catalog_stream_close(handle), 1);
    }
}

#[test]
fn catalog_stream_regex_c_refuses_invalid_inputs_without_fallback_and_recovers_idle_cancel() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let handle = fcb_catalog_stream_create(); assert_ne!(handle, 0);
    let dangling = std::ptr::NonNull::<u8>::dangling().as_ptr();
    for (index, invalid) in [(0, 0), (1, 0), (1, 1025), (1, u64::MAX), (2, 2),
        (3, u64::MAX), (4, 4), (5, 257), (6, 0), (6, 4 * 1024 * 1024 * 1024 + 1),
        (7, 0), (7, 1_048_577), (8, 2), (9, 4), (10, 1024 * 1024 * 1024 + 1)] {
        let mut args = [11, 1, 1, 0, 0, 32, 1024, 1024, 0, 0, 64 * 1024 * 1024];
        args[index] = invalid;
        let [generation, length, count, start, kind, rows, bytes, calls, policy, encoding, work] = args;
        let error = take(unsafe { fcb_catalog_stream_open_regex_with_encoding_policy(handle, dangling.cast(), generation,
            dangling, length, count, start, dangling.cast(), dangling.cast(), kind,
            dangling.cast(), rows, bytes, calls, policy, encoding, work) });
        assert!(error.contains("CATALOG_STREAM_HANDLE_INVALID_ARGUMENT"), "{error}");
        assert!(error.len() < 4096);
        assert!(take(fcb_catalog_stream_info(handle)).contains("CATALOG_STREAM_HANDLE_NOT_OPEN"));
    }
    let root = root();
    fs::write(root.join("source.rs"), b"id12").unwrap();
    let root = CString::new(root.to_str().unwrap()).unwrap();
    for (root_pointer, pattern, length) in [(root.as_ptr(), std::ptr::null(), 1),
        (std::ptr::null(), b"id12".as_ptr(), 4), (root.as_ptr(), b"\xff".as_ptr(), 1)] {
        let error = take(unsafe { fcb_catalog_stream_open_regex_with_encoding_policy(handle, root_pointer, 11,
            pattern, length, 1, 0, std::ptr::null(), std::ptr::null(), 0,
            std::ptr::null(), 32, 1024, 1024, 0, 0, 1024) });
        assert!(error.contains("CATALOG_STREAM_HANDLE_INVALID_ARGUMENT"), "{error}");
        assert!(take(fcb_catalog_stream_info(handle)).contains("CATALOG_STREAM_HANDLE_NOT_OPEN"));
    }
    for (pattern, code) in [("a+", "REGEX_UNBOUNDED_MATCH"), ("a?", "REGEX_NULLABLE_PATTERN"),
        ("(?i:a)", "REGEX_UNSUPPORTED_SYNTAX")] {
        let error = open_regex(handle, &root, pattern.as_bytes(), 0, 1024);
        assert!(error.contains(code), "{error}");
        assert!(take(fcb_catalog_stream_info(handle)).contains("CATALOG_STREAM_HANDLE_NOT_OPEN"));
    }
    for mode in [3, 4] {
        let error = open(handle, &root, b"id[0-9]{2}", mode, 1);
        assert!(error.contains("CATALOG_STREAM_HANDLE_INVALID_ARGUMENT"), "{error}");
        assert!(take(fcb_catalog_stream_info(handle)).contains("CATALOG_STREAM_HANDLE_NOT_OPEN"));
    }
    let initial = open_regex(handle, &root, b"id[0-9]{2}", 0, 1024);
    assert!(initial.contains("\"status\":\"ok\""), "{initial}");
    // Cancel interrupts work currently using an epoch. An idle query remains
    // recoverable, whereas close always retires the handle and its authority.
    assert_eq!(fcb_catalog_stream_cancel(handle), 1);
    let recovered = take(fcb_catalog_stream_info(handle));
    assert!(recovered.contains("\"status\":\"ok\""), "{recovered}");
    assert_eq!(number(&recovered, "payload_bytes_read"), 0);
    let complete = drain(handle);
    assert_eq!(number(&complete, "matches_seen"), 1);
    let revision = number(&complete, "revision");
    assert_eq!(fcb_catalog_stream_close(handle), 1);
    assert_eq!(fcb_catalog_stream_cancel(handle), 0);
    assert_eq!(fcb_catalog_stream_close(handle), 0);
    assert!(take(fcb_catalog_stream_hit(handle, 11, revision, 0)).contains("CATALOG_STREAM_HANDLE_UNKNOWN"));
}
