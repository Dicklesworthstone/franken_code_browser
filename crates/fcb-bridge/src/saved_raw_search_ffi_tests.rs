#![deny(unsafe_op_in_unsafe_fn)]

// Real C boundary -> saved host -> archive matcher -> independent reader.
use super::*;
use crate::saved_ffi::{fcb_saved_create, fcb_saved_open, fcb_saved_close,
    fcb_saved_search_page, fcb_saved_results, fcb_saved_clear_results,
    fcb_saved_open_hit_reader, SAVED};
use fcb::{ArenaOwnerId, ByteLength};
use fcb::search::{ResourceAllocationId, ResourceBudget,
    snapshot::{SnapshotBytes, SnapshotData, SnapshotEntry}};
use fcb_app::host::saved_repository::SnapshotScope;
use std::{ffi::{CStr, CString}, io::{Seek, SeekFrom, Write}, path::PathBuf};

fn take(pointer: *mut c_char) -> String {
    assert!(!pointer.is_null());
    let text = unsafe { CStr::from_ptr(pointer) }.to_str().unwrap().to_owned();
    unsafe { crate::fcb_free_string(pointer) }; text
}
fn field(text: &str, name: &str) -> u64 {
    text.split(&format!("\"{name}\":\"")).nth(1).unwrap()
        .split('"').next().unwrap().parse().unwrap()
}
fn entry<'a>(path: &'a [u8], bytes: &'a [u8]) -> SnapshotEntry<'a> {
    SnapshotEntry { path, observed_bytes: bytes.len() as u64, data: SnapshotData::Captured(bytes) }
}
fn fixture(entries: &[SnapshotEntry<'_>]) -> (PathBuf, CString) {
    let root = std::env::temp_dir().join(format!("fcb-saved-raw-c-{}-{}", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("saved.fcbs");
    let owner = ArenaOwnerId::new(99127).unwrap();
    let budget = ResourceBudget::new(owner, ByteLength::new(64 * 1024 * 1024)).unwrap();
    let encoded = SnapshotBytes::encode(owner, true, "raw-c", entries, Default::default(),
        &budget, ResourceAllocationId::new(1).unwrap(), || false).unwrap();
    std::fs::write(&path, encoded.bytes()).unwrap();
    let foreign = CString::new(path.to_str().unwrap()).unwrap();
    (path, foreign)
}
fn opened(path: &CString) -> u64 {
    let handle = fcb_saved_create(); assert_ne!(handle, 0);
    let response = take(unsafe { fcb_saved_open(handle, path.as_ptr()) });
    assert!(response.contains("\"status\":\"ok\""), "{response}"); handle
}
fn raw(handle: u64, generation: u64, needle: &[u8], limit: u64, skip: u64) -> String {
    take(unsafe { fcb_saved_search_raw_page(handle, generation, needle.as_ptr(),
        needle.len() as u64, 1, limit, skip) })
}
fn raw_proof(text: &str, hex: &str, bytes: u64) {
    assert!(text.contains("\"mode\":\"exact-raw-bytes\""), "{text}");
    assert!(text.contains("\"case_sensitive\":true"), "{text}");
    assert!(text.contains("\"needle\":null"), "{text}");
    assert!(text.contains(&format!("\"needle_hex\":\"{hex}\"")), "{text}");
    assert_eq!(field(text, "needle_bytes"), bytes);
}

#[test]
fn raw_search_signatures_match_the_public_c_header() {
    let _: unsafe extern "C" fn(u64, u64, *const u8, u64, u64, u64, u64)
        -> *mut c_char = fcb_saved_search_raw_page;
    let _: unsafe extern "C" fn(u64, u64, *const u8, u64, u64, u64, u64, u64,
        *const u8, u64) -> *mut c_char = fcb_saved_search_raw_scoped_page;
    let header = include_str!("../include/fcb_saved_repository.h");
    for symbol in ["fcb_saved_search_raw_page(", "fcb_saved_search_raw_scoped_page("] {
        assert_eq!(header.matches(symbol).count(), 1, "{symbol}");
    }
}

#[test]
fn binary_scoped_windows_own_inputs_and_open_exact_readers_after_replacement() {
    let _guard = crate::reader_ffi::FFI_TEST_LOCK.lock().unwrap();
    let (_, path) = fixture(&[
        entry(b"outside.bin", b"\0\xff\0\xff\0"),
        entry(b"src/a.bin", b"\0\xff\0\xff\0"),
        entry(b"src/\xff.bin", b"\0\xff\0"),
    ]);
    let handle = opened(&path);
    let mut needle = vec![0, 255, 0];
    let mut directory = b"src".to_vec();
    let searched = take(unsafe { fcb_saved_search_raw_scoped_page(handle, 1,
        needle.as_ptr(), needle.len() as u64, 1, 1, 1, 1, directory.as_ptr(), directory.len() as u64) });
    raw_proof(&searched, "00ff00", 3);
    assert_eq!(field(&searched, "matches_seen"), 3);
    assert_eq!(field(&searched, "retained_hits"), 1);
    assert_eq!(field(&searched, "skipped_matches"), 1);
    assert_eq!(field(&searched, "next_match_offset"), 2);
    assert!(searched.contains("\"scope\":\"saved-directory\""));
    assert!(searched.contains("\"scope_path_hex\":\"737263\""));
    assert!(searched.contains("\"start\":\"2\",\"end\":\"5\""));
    needle.fill(97); directory.fill(98);
    // Both returned strings and accepted metadata outlive the foreign buffers.
    let retained = fcb_saved_results(handle, 1, 0, 10);
    assert!(!retained.is_null());
    let reader = crate::reader_ffi::fcb_reader_create(); assert_ne!(reader, 0);
    let selected = take(fcb_saved_open_hit_reader(handle, reader, 1, 1));
    assert!(selected.contains("\"status\":\"ok\""), "{selected}");
    assert!(selected.contains("\"mode\":\"exact-raw-bytes\""));
    assert!(selected.contains("\"text\":null"));
    assert!(selected.contains("\"needle_hex\":\"00ff00\""));
    assert!(selected.contains("\"original_hex\":\"00ff00\""));
    assert!(selected.contains("\"index_generation\":null"));
    assert!(selected.contains("\"index_pin\":null"));
    assert!(selected.contains("\"index_policy\":\"direct-verified-member-scan\""));

    let later = take(unsafe { fcb_saved_search_raw_scoped_page(handle, 2,
        b"\0\xff\0".as_ptr(), 3, 1, 1, 2, 1, b"src".as_ptr(), 3) });
    raw_proof(&later, "00ff00", 3);
    assert_eq!(field(&later, "matches_seen"), 3);
    assert!(later.contains("\"has_more_matches\":false"));
    assert!(later.contains("\"path_hex\":\"7372632fff2e62696e\""));
    assert!(take(fcb_saved_results(handle, 1, 0, 10)).contains("SAVED_SESSION_STALE_QUERY"));
    let text_needle = CString::new("needle").unwrap();
    let text = take(unsafe { fcb_saved_search_page(handle, 3, text_needle.as_ptr(), 1, 1, 10, 0) });
    assert!(text.contains("\"mode\":\"exact-decoded-literal\""), "{text}");
    assert!(text.contains("\"needle\":\"needle\""));
    assert!(!text.contains("\"mode\":\"exact-raw-bytes\""));
    assert!(take(fcb_saved_clear_results(handle, 4)).contains("\"accepted_query_generation\":null"));
    assert_eq!(fcb_saved_close(handle), 1);
    let old = take(retained);
    raw_proof(&old, "00ff00", 3);
    assert!(old.contains("\"scope_path_hex\":\"737263\""));
    let copied = take(crate::reader_ffi::fcb_reader_copy_range(reader, 2, 5));
    assert!(copied.contains("\"original_hex\":\"00ff00\""), "{copied}");
    assert_eq!(crate::reader_ffi::fcb_reader_close(reader), 1);
}

#[test]
fn bom_and_partial_utf16_units_activate_as_bytes_without_a_text_witness() {
    let _guard = crate::reader_ffi::FFI_TEST_LOCK.lock().unwrap();
    let wide: Vec<_> = "\u{feff}A😀\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let (_, path) = fixture(&[entry(b"wide.txt", &wide)]);
    let handle = opened(&path);
    for (generation, needle, hex, start, end) in [
        (1, b"\xff\xfe".as_slice(), "fffe", 0, 2),
        (2, b"\x00\x3d".as_slice(), "003d", 3, 5),
        (3, b"A".as_slice(), "41", 2, 3),
    ] {
        let response = raw(handle, generation, needle, 8, 0);
        raw_proof(&response, hex, needle.len() as u64);
        assert_eq!(field(&response, "matches_seen"), 1);
        assert!(response.contains("\"search_complete\":true"), "{response}");
        let reader = crate::reader_ffi::fcb_reader_create(); assert_ne!(reader, 0);
        let selected = take(fcb_saved_open_hit_reader(handle, reader, generation, 1));
        assert!(selected.contains("\"status\":\"ok\""), "{selected}");
        assert!(selected.contains("\"text\":null"));
        assert!(selected.contains(&format!("\"start\":\"{start}\",\"end\":\"{end}\"")));
        assert!(selected.contains(&format!("\"original_hex\":\"{hex}\"")));
        let copied = take(crate::reader_ffi::fcb_reader_copy_range(reader, start, end));
        assert!(copied.contains(&format!("\"original_hex\":\"{hex}\"")), "{copied}");
        assert_eq!(crate::reader_ffi::fcb_reader_close(reader), 1);
    }
    let needle = CString::new("A").unwrap();
    let text = take(unsafe { fcb_saved_search_page(handle, 4, needle.as_ptr(), 1, 1, 8, 0) });
    assert!(text.contains("\"mode\":\"exact-decoded-literal\""));
    assert!(text.contains("\"start\":\"2\",\"end\":\"4\""), "{text}");
    assert_eq!(fcb_saved_close(handle), 1);
}

#[test]
fn malformed_foreign_frames_preserve_counted_results_and_do_not_echo_bytes() {
    let _guard = crate::reader_ffi::FFI_TEST_LOCK.lock().unwrap();
    let (_, path) = fixture(&[entry(b"data.bin", b"aaa\0\xff")]);
    let handle = opened(&path);
    let counted = raw(handle, 1, b"aa", 0, 0);
    assert_eq!(field(&counted, "matches_seen"), 2);
    assert_eq!(field(&counted, "retained_hits"), 0);
    assert!(counted.contains("\"search_complete\":true"));
    for (pointer, length, flag) in [
        (std::ptr::null(), 1, 1), (b"aa".as_ptr(), 0, 1),
        (b"aa".as_ptr(), 1025, 1), (b"aa".as_ptr(), u64::MAX, 1),
        (b"aa".as_ptr(), 2, 2),
    ] {
        let error = take(unsafe { fcb_saved_search_raw_page(handle, 2, pointer, length, flag, 4, 0) });
        assert!(error.contains("SAVED_HANDLE_INVALID_ARGUMENT"), "{error}");
        assert!(!error.contains("needle_hex"));
    }
    for (kind, pointer, length) in [
        (0, b"src".as_ptr(), 3), (1, std::ptr::null(), 3),
        (2, b"src".as_ptr(), 0), (3, std::ptr::null(), 0),
        (1, b"src".as_ptr(), u64::MAX),
    ] {
        let error = take(unsafe { fcb_saved_search_raw_scoped_page(handle, 2,
            b"aa".as_ptr(), 2, 1, 4, 0, kind, pointer, length) });
        assert!(error.contains("SAVED_HANDLE_INVALID_ARGUMENT"), "{error}");
    }
    let invalid_limits = take(unsafe { fcb_saved_search_raw_page(handle, 2, b"aa".as_ptr(), 2, 0, 0, 0) });
    assert!(invalid_limits.contains("SAVED_SESSION_INVALID_LIMITS"), "{invalid_limits}");
    let retained = take(fcb_saved_results(handle, 1, 0, 10));
    raw_proof(&retained, "6161", 2);
    assert_eq!(field(&retained, "matches_seen"), 2);
    let next = raw(handle, 3, b"\0\xff", 4, 0);
    raw_proof(&next, "00ff", 2);
    assert_eq!(field(&next, "matches_seen"), 1);
    assert_eq!(fcb_saved_close(handle), 1);
}

#[test]
fn cancellation_preserves_raw_query_and_changed_members_cannot_publish_new_readers() {
    let _guard = crate::reader_ffi::FFI_TEST_LOCK.lock().unwrap();
    let source = b"before\0\xffafter";
    let (path, foreign) = fixture(&[entry(b"binary.dat", source)]);
    let handle = opened(&foreign);
    assert_eq!(field(&raw(handle, 1, b"\0\xff", 4, 0), "matches_seen"), 1);
    let retained_reader = crate::reader_ffi::fcb_reader_create();
    assert!(take(fcb_saved_open_hit_reader(handle, retained_reader, 1, 1))
        .contains("\"status\":\"ok\""));
    let rejected = SAVED.get().unwrap().execute(handle, Command::SearchRawScopedPage {
        scope: SnapshotScope::Archive, generation: 2, needle: b"before", limit: 4,
        count_all_matches: true, skip_matches: 0,
    }, || true);
    assert!(rejected.is_err());
    raw_proof(&take(fcb_saved_results(handle, 1, 0, 10)), "00ff", 2);
    let archive = std::fs::read(&path).unwrap();
    let offset = archive.windows(source.len()).position(|bytes| bytes == source).unwrap() as u64;
    let mut writer = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    writer.seek(SeekFrom::Start(offset + 6)).unwrap(); writer.write_all(b"X").unwrap(); writer.flush().unwrap();
    let rejected_reader = crate::reader_ffi::fcb_reader_create();
    let rejected = take(fcb_saved_open_hit_reader(handle, rejected_reader, 1, 1));
    assert!(rejected.contains("SNAPSHOT_MEMBER_CHANGED"), "{rejected}");
    assert!(take(crate::reader_ffi::fcb_reader_info(rejected_reader)).contains("\"status\":\"error\""));
    assert_eq!(crate::reader_ffi::fcb_reader_close(rejected_reader), 1);
    assert_eq!(fcb_saved_close(handle), 1);
    let copied = take(crate::reader_ffi::fcb_reader_copy_range(retained_reader, 6, 8));
    assert!(copied.contains("\"original_hex\":\"00ff\""), "{copied}");
    assert_eq!(crate::reader_ffi::fcb_reader_close(retained_reader), 1);
}
