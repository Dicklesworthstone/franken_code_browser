//! The public observed-passage ABI retains exact bytes and owns every response.
use super::*;
use std::{ffi::{CStr, CString}, fs};
use crate::observed_reader_ffi::*;

fn consume(pointer: *mut c_char) -> String {
    assert!(!pointer.is_null());
    let text = unsafe { CStr::from_ptr(pointer) }.to_str().unwrap().to_owned();
    unsafe { crate::fcb_free_string(pointer) }; text
}
fn ok(pointer: *mut c_char) -> String {
    let text = consume(pointer); assert!(text.contains("\"status\":\"ok\""), "{text}"); text
}
fn field(text: &str, key: &str) -> u64 {
    text.split_once(&format!("\"{key}\":\"")).unwrap().1.split('"').next().unwrap().parse().unwrap()
}

#[test]
fn c_observed_passage_outlives_source_and_round_trips_length_prefixed_notes() {
    let _guard = crate::reader_ffi::FFI_TEST_LOCK.lock().unwrap();
    let desk = fcb_desk_create(); assert_ne!(desk, 0); ok(fcb_desk_start(desk));
    let reader = fcb_observed_reader_create(); assert_ne!(reader, 0);
    let root = std::env::temp_dir().join(format!("fcb-desk-observed-abi-{}-{desk}", std::process::id()));
    fs::create_dir(&root).unwrap(); let path = root.join("source"); fs::write(&path, "A🦀B").unwrap();
    let path_hex: String = path.as_os_str().as_encoded_bytes().iter().map(|byte| format!("{byte:02x}")).collect();
    let path_hex = CString::new(path_hex).unwrap();
    ok(unsafe { fcb_observed_reader_open_file(reader, path_hex.as_ptr(), None, std::ptr::null_mut()) });
    ok(unsafe { fcb_observed_reader_window(reader, 0, 64, 1, None, std::ptr::null_mut()) });
    let imported = ok(fcb_desk_import_observation(desk, 0, 1, reader, 1, 1, 5));
    let passage = field(&imported, "passage");
    assert_eq!(fcb_observed_reader_close(reader), 1);
    fs::write(&path, "different live bytes").unwrap();
    let label = CString::new("Rationale").unwrap(); let body = "Keep\nexact\0evidence";
    let edited = ok(unsafe { fcb_desk_edit_observed_passage(desk, 1, 2, passage, 1,
        label.as_ptr(), body.as_ptr(), body.len() as u64) });
    assert!(edited.contains("Keep\\nexact\\u0000evidence"));
    assert!(consume(unsafe { fcb_desk_edit_observed_passage(desk, 2, 3, passage, 2,
        label.as_ptr(), std::ptr::null(), 1) }).contains("DESK_HANDLE_INVALID_ARGUMENT"));
    assert!(consume(fcb_desk_forget_observed_passage(desk, 2, 4, passage, 1))
        .contains("\"status\":\"error\""));
    let destination = root.join("observed-pack.json");
    let destination_c = CString::new(destination.as_os_str().as_encoded_bytes()).unwrap();
    let export = ok(unsafe { fcb_desk_export(desk, 2, destination_c.as_ptr(), 64 * 1024, 1024 * 1024, 1024 * 1024) });
    assert!(export.contains("\"pack_schema\":\"fcb.desk-source-pack/2\""));
    assert!(export.contains("\"observed_passages_included\":true"));
    assert_eq!(field(&export, "total_observed_passages"), 1);
    assert_eq!(field(&export, "selected_original_bytes"), 4);
    let pack = fs::read_to_string(&destination).unwrap();
    assert!(pack.contains("\"selected_original_hex\":\"f09fa680\""));
    assert!(pack.contains("Keep\\nexact\\u0000evidence"));
    assert!(pack.contains("\"capture_kind\":\"observed-extent\""));
    assert!(pack.contains("\"whole_file_immutable\":false"));
    assert!(pack.contains("\"source_reopened\":false"));
    assert!(!pack.contains("different live bytes"));
    let pending = fcb_desk_observed_passage(desk, 2, passage);
    assert_eq!(fcb_desk_close(desk), 1);
    let retained = ok(pending);
    assert!(retained.contains("\"text\":\"🦀\""));
    assert!(retained.contains("\"original_hex\":\"f09fa680\""));
    assert!(retained.contains("\"whole_file_immutable\":false"));
    assert!(retained.contains("\"source_reopened\":false"));
    assert!(retained.contains("\"additional_source_bytes_read\":\"0\""));
    assert!(consume(fcb_desk_observed_passage(desk, 2, passage)).contains("DESK_HANDLE_UNKNOWN"));
}

#[test]
fn c_observed_copy_confirmation_keeps_binary_evidence_and_owned_replies() {
    let _guard = crate::reader_ffi::FFI_TEST_LOCK.lock().unwrap();
    let desk = fcb_desk_create(); assert_ne!(desk, 0); ok(fcb_desk_start(desk));
    let reader = fcb_observed_reader_create(); assert_ne!(reader, 0);
    let root = std::env::temp_dir().join(format!("fcb-desk-observed-copies-abi-{}-{desk}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let path = root.join("source"); fs::write(&path, b"A\xff\0Z").unwrap();
    let path_hex: String = path.as_os_str().as_encoded_bytes().iter().map(|byte| format!("{byte:02x}")).collect();
    let path_hex = CString::new(path_hex).unwrap();
    ok(unsafe { fcb_observed_reader_open_file(reader, path_hex.as_ptr(), None, std::ptr::null_mut()) });
    ok(unsafe { fcb_observed_reader_window(reader, 0, 64, 1, None, std::ptr::null_mut()) });
    let imported = ok(fcb_desk_import_observation_bytes(desk, 0, 1, reader, 1, 1, 3));
    let passage = field(&imported, "passage");
    assert_eq!(fcb_observed_reader_close(reader), 1);
    let label = CString::new("Binary evidence").unwrap(); let body = b"Keep this\0reason";
    ok(unsafe { fcb_desk_edit_observed_passage(desk, 1, 2, passage, 1,
        label.as_ptr(), body.as_ptr(), body.len() as u64) });
    fs::write(&path, b"first \xff\0 then \xff\0").unwrap();
    let cpath = CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
    let opened = ok(unsafe { fcb_desk_open(desk, 2, 3, cpath.as_ptr()) });
    let pane = field(&opened, "pane");
    fs::write(&path, b"changed after capture").unwrap();
    let copies = ok(fcb_desk_observed_passage_copies(desk, 3, passage, 2, pane, 0, 1024));
    assert!(copies.contains("\"command\":\"observed-passage-copies\""));
    assert!(copies.contains("\"range\":{\"start\":\"6\",\"end\":\"8\"}"));
    assert!(copies.contains("\"range\":{\"start\":\"14\",\"end\":\"16\"}"));
    assert_eq!(copies.matches("\"selection_compatible\":true").count(), 2);
    assert!(copies.contains("\"original_hex\":\"ff00\""));
    assert!(copies.contains("\"text\":null"));
    assert!(copies.contains("\"next_start_byte\":null"));
    assert!(copies.contains("Keep this\\u0000reason"));
    assert_eq!(ok(fcb_desk_state(desk)), opened);
    assert!(consume(fcb_desk_observed_passage_copies(reader, 3, passage, 2, pane, 0, 1024))
        .contains("DESK_HANDLE_UNKNOWN"));
    assert!(consume(fcb_desk_observed_passage_copies(desk, 3, passage, 1, pane, 0, 1024))
        .contains("\"status\":\"error\""));
    let file = field(&opened, "file_id");
    let source_revision = field(&opened, "source_revision");
    assert!(consume(fcb_desk_reattach_observed_passage_range(reader, 3, 4, passage, 2, pane,
        file, source_revision, 14, 16)).contains("DESK_HANDLE_UNKNOWN"));
    assert!(consume(fcb_desk_reattach_observed_passage_range(desk, 3, 5, passage, 2, pane,
        file, source_revision, 16, 14)).contains("\"status\":\"error\""));
    let confirmed = ok(fcb_desk_reattach_observed_passage_range(desk, 3, 6, passage, 2, pane,
        file, source_revision, 14, 16));
    assert_eq!(field(&confirmed, "model_revision"), 6);
    assert!(confirmed.contains("\"passage_kind\":\"original-bytes\""));
    assert!(confirmed.contains("\"selection\":{\"start\":\"14\",\"end\":\"16\"}"));
    assert!(confirmed.contains("\"update_sequence\":\"3\""));
    assert!(confirmed.contains("Keep this\\u0000reason"));
    let moved = ok(fcb_desk_observed_passage(desk, 6, passage));
    assert!(moved.contains("\"text\":null"));
    assert!(moved.contains("\"contains_replacements\":null"));
    assert!(moved.contains("\"text_unavailable_reason\":\"original-bytes\""));
    assert!(moved.contains("\"original_hex\":\"ff00\""));
    assert!(moved.contains("\"source_reopened\":false"));
    assert!(consume(fcb_desk_reattach_observed_passage_range(desk, 6, 7, passage, 2, pane,
        file, source_revision, 14, 16)).contains("\"status\":\"error\""));
    let pending = fcb_desk_observed_passage_copies(desk, 6, passage, 3, pane, 7, 1024);
    assert_eq!(fcb_desk_close(desk), 1);
    let later = ok(pending);
    assert_eq!(later.matches("\"selection_compatible\":true").count(), 1);
    assert!(later.contains("\"range\":{\"start\":\"14\",\"end\":\"16\"}"));
    assert!(later.contains("\"source_reopened\":false"));
    assert!(later.contains("\"additional_source_bytes_read\":\"0\""));
}

#[test]
fn c_byte_passage_keeps_partial_scalar_without_exposing_decoder_context_or_live_replacement() {
    let _guard = crate::reader_ffi::FFI_TEST_LOCK.lock().unwrap();
    let desk = fcb_desk_create(); assert_ne!(desk, 0); ok(fcb_desk_start(desk));
    let reader = fcb_observed_reader_create(); assert_ne!(reader, 0);
    let root = std::env::temp_dir().join(format!("fcb-desk-observed-byte-abi-{}-{desk}", std::process::id()));
    fs::create_dir(&root).unwrap(); let path = root.join("source");
    fs::write(&path, b"\xef\xbb\xbfA\xf0\x9f\xa6\x80B\x00\xff").unwrap();
    let path_hex: String = path.as_os_str().as_encoded_bytes().iter().map(|byte| format!("{byte:02x}")).collect();
    let path_hex = CString::new(path_hex).unwrap();
    ok(unsafe { fcb_observed_reader_open_file(reader, path_hex.as_ptr(), None, std::ptr::null_mut()) });
    ok(unsafe { fcb_observed_reader_window(reader, 5, 1, 1, None, std::ptr::null_mut()) });
    let before = ok(fcb_observed_reader_info(reader));
    for (source, observation, start, end) in [
        (desk, 1, 5, 6), (reader, 99, 5, 6), (reader, 1, 4, 5),
        (reader, 1, 6, 7), (reader, 1, 5, 5), (reader, 1, 6, 5),
    ] {
        let rejected = consume(fcb_desk_import_observation_bytes(desk, 0, 1,
            source, observation, start, end));
        assert!(rejected.contains("\"status\":\"error\""), "{rejected}");
    }
    assert!(consume(fcb_desk_import_observation(desk, 0, 1, reader, 1, 5, 6))
        .contains("\"status\":\"error\""));
    assert!(ok(fcb_desk_state(desk)).contains("\"observed_passages\":[]"));
    let imported = ok(fcb_desk_import_observation_bytes(desk, 0, 1, reader, 1, 5, 6));
    assert!(imported.contains("\"passage_kind\":\"original-bytes\""));
    let passage = field(&imported, "passage");
    let after = ok(fcb_observed_reader_info(reader));
    for key in ["payload_bytes_read", "read_calls"] { assert_eq!(field(&before, key), field(&after, key)); }
    assert_eq!(fcb_observed_reader_close(reader), 1);
    fs::write(&path, b"unrelated current file").unwrap();
    let label = CString::new("Byte evidence").unwrap(); let body = b"One byte\0not decoded";
    let edited = ok(unsafe { fcb_desk_edit_observed_passage(desk, 1, 2, passage, 1,
        label.as_ptr(), body.as_ptr(), body.len() as u64) });
    assert!(edited.contains("\"passage_kind\":\"original-bytes\""));
    let pending = fcb_desk_observed_passage(desk, 2, passage);
    assert_eq!(fcb_desk_close(desk), 1);
    let read = ok(pending);
    assert!(read.contains("\"original_hex\":\"9f\""));
    assert!(read.contains("\"text\":null"));
    assert!(read.contains("\"contains_replacements\":null"));
    assert!(read.contains("\"text_unavailable_reason\":\"original-bytes\""));
    assert!(read.contains("One byte\\u0000not decoded"));
    assert!(read.contains("\"source_reopened\":false"));
    assert!(read.contains("\"additional_source_bytes_read\":\"0\""));
    assert!(!read.contains("unrelated current file"));
}


#[test]
fn c_stream_excerpt_import_preserves_both_query_families_and_rejects_cross_family_handles() {
    use crate::{atlas_ffi, atlas_sessions, catalog_stream_ffi};
    let _guard = crate::reader_ffi::FFI_TEST_LOCK.lock().unwrap();
    for family in [0, 1] {
        let desk = fcb_desk_create(); assert_ne!(desk, 0); ok(fcb_desk_start(desk));
        let stream = if family == 0 { atlas_ffi::fcb_atlas_create() }
            else { catalog_stream_ffi::fcb_catalog_stream_create() };
        assert_ne!(stream, 0); assert_ne!(stream, desk);
        let root = std::env::temp_dir().join(format!("fcb-desk-stream-abi-{}-{stream}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let path = root.join("evidence.rs");
        let bytes: Vec<_> = "\u{feff}prefix needle suffix 😀\r\n".encode_utf16().flat_map(u16::to_be_bytes).collect();
        fs::write(&path, &bytes).unwrap();
        let croot = CString::new(root.as_os_str().as_encoded_bytes()).unwrap();
        let (generation, revision) = if family == 0 {
            ok(unsafe { atlas_ffi::fcb_atlas_open(stream, croot.as_ptr(), 64) });
            let report = atlas_ffi::registry().unwrap().execute_stream(stream,
                atlas_sessions::StreamCommand::Search { needle: "needle",
                    options: fcb_app::host::atlas_stream_search::AtlasStreamSearchOptions::default() },
                || false).unwrap();
            (field(report.as_str(), "query_generation"), 0)
        } else {
            let query = b"needle";
            ok(unsafe { catalog_stream_ffi::fcb_catalog_stream_open(stream, croot.as_ptr(), 7,
                query.as_ptr(), query.len() as u64, 0, 1, 1, 0, std::ptr::null(), std::ptr::null(),
                0, std::ptr::null(), 32, 1024 * 1024, 1024) });
            let mut report = ok(catalog_stream_ffi::fcb_catalog_stream_info(stream));
            for _ in 0..1000 {
                if report.contains("\"more\":false") { break; }
                report = ok(catalog_stream_ffi::fcb_catalog_stream_advance(stream, 7, field(&report, "revision"), 256));
            }
            assert!(report.contains("\"more\":false"));
            (7, field(&report, "revision"))
        };
        for (bad_family, bad_generation, bad_revision, bad_index) in [
            (2, generation, revision, 0), (family, 0, revision, 0),
            (family, generation, if family == 0 { 1 } else { 0 }, 0),
            (family, generation, revision, u64::MAX),
            (1 - family, generation, if family == 0 { 1 } else { 0 }, 0),
        ] {
            let rejected = consume(fcb_desk_import_stream_excerpt(desk, 0, 1, stream,
                bad_family, bad_generation, bad_revision, bad_index));
            assert!(rejected.contains("\"status\":\"error\""), "{rejected}");
            assert!(rejected.contains("\"schema\":\"fcb.reading-desk/1\""));
        }
        assert!(ok(fcb_desk_state(desk)).contains("\"observed_passages\":[]"));
        fs::write(&path, b"replacement source").unwrap();
        let imported = ok(fcb_desk_import_stream_excerpt(desk, 0, 1, stream, family, generation, revision, 0));
        assert!(imported.contains("\"encoding\":\"utf16be\""));
        assert!(imported.contains("\"path_hex\":\"65766964656e63652e7273\""));
        let passage = field(&imported, "passage");
        let closed = if family == 0 { atlas_ffi::fcb_atlas_close(stream) }
            else { catalog_stream_ffi::fcb_catalog_stream_close(stream) };
        assert_eq!(closed, 1);
        assert!(consume(fcb_desk_import_stream_excerpt(desk, 1, 2, stream, family, generation, revision, 0))
            .contains("\"status\":\"error\""));
        let pending = fcb_desk_observed_passage(desk, 1, passage);
        assert_eq!(fcb_desk_close(desk), 1);
        let read = ok(pending);
        assert!(read.contains("\"text\":\"prefix needle suffix 😀\\r\\n\""));
        assert!(read.contains("\"additional_source_bytes_read\":\"0\""));
        assert!(read.contains("\"whole_file_immutable\":false"));
        assert!(!read.contains("replacement source"));
    }
}

#[test]
fn c_raw_stream_context_survives_both_query_families_source_close_and_export() {
    use crate::{atlas_ffi, catalog_stream_ffi};
    let _guard = crate::reader_ffi::FFI_TEST_LOCK.lock().unwrap();
    for family in [0, 1] {
        let desk = fcb_desk_create(); ok(fcb_desk_start(desk));
        let stream = if family == 0 { atlas_ffi::fcb_atlas_create() }
            else { catalog_stream_ffi::fcb_catalog_stream_create() };
        let root = std::env::temp_dir().join(format!("fcb-desk-raw-stream-{}-{stream}", std::process::id()));
        fs::create_dir(&root).unwrap(); let path = root.join("binary.rs");
        let bytes = b"\xff\xfe\0\xd8\xff\x80\0";
        fs::write(&path, bytes).unwrap();
        let croot = CString::new(root.as_os_str().as_encoded_bytes()).unwrap();
        let needle = b"\xff\x80";
        let (generation, revision) = if family == 0 {
            ok(unsafe { atlas_ffi::fcb_atlas_open(stream, croot.as_ptr(), 64) });
            let report = atlas_ffi::registry().unwrap().execute_stream_scoped_raw_page_with_progress(stream,
                needle, fcb_app::host::atlas_stream_search::AtlasStreamSearchOptions::default(),
                &fcb_app::host::atlas_search::AtlasSearchScope::all(), 0, true, || false, || false, |_| {}).unwrap();
            (field(report.as_str(), "query_generation"), 0)
        } else {
            ok(unsafe { catalog_stream_ffi::fcb_catalog_stream_open_raw(stream, croot.as_ptr(), 7,
                needle.as_ptr(), needle.len() as u64, 1, 0, std::ptr::null(), std::ptr::null(), 0,
                std::ptr::null(), 32, 1024 * 1024, 1024) });
            let mut report = ok(catalog_stream_ffi::fcb_catalog_stream_info(stream));
            for _ in 0..1000 {
                if report.contains("\"more\":false") { break; }
                report = ok(catalog_stream_ffi::fcb_catalog_stream_advance(stream, 7, field(&report, "revision"), 256));
            }
            assert!(report.contains("\"more\":false"));
            (7, field(&report, "revision"))
        };
        for (source, f, g, r, i) in [(desk, family, generation, revision, 0),
            (stream, 2, generation, revision, 0), (stream, family, generation + 1, revision, 0),
            (stream, family, generation, revision, u64::MAX),
            (stream, family, generation, if family == 0 { 1 } else { 0 }, 0)] {
            assert!(consume(fcb_desk_import_stream_byte_excerpt(desk, 0, 1, source, f, g, r, i))
                .contains("\"status\":\"error\""));
        }
        assert!(consume(fcb_desk_import_stream_excerpt(desk, 0, 1, stream, family, generation, revision, 0))
            .contains("\"status\":\"error\""));
        fs::write(&path, b"unrelated replacement").unwrap();
        let accepted = ok(fcb_desk_import_stream_byte_excerpt(desk, 0, 1, stream, family, generation, revision, 0));
        assert!(accepted.contains("\"encoding\":\"unselected\""));
        assert!(accepted.contains("\"passage_kind\":\"original-bytes\""));
        let passage = field(&accepted, "passage");
        let closed = if family == 0 { atlas_ffi::fcb_atlas_close(stream) }
            else { catalog_stream_ffi::fcb_catalog_stream_close(stream) };
        assert_eq!(closed, 1);
        let destination = root.join("raw-evidence.json");
        let cpath = CString::new(destination.as_os_str().as_encoded_bytes()).unwrap();
        ok(unsafe { fcb_desk_export(desk, 1, cpath.as_ptr(), 64 * 1024, 1024 * 1024, 1024 * 1024) });
        let pack = fs::read_to_string(&destination).unwrap();
        assert!(pack.contains("\"selected_original_hex\":\"fffe00d8ff8000\""));
        assert!(pack.contains("\"encoding\":\"unselected\""));
        assert!(!pack.contains("unrelated replacement"));
        let pending = fcb_desk_observed_passage(desk, 1, passage);
        assert_eq!(fcb_desk_close(desk), 1);
        let kept = ok(pending);
        assert!(kept.contains("\"original_hex\":\"fffe00d8ff8000\""));
        assert!(kept.contains("\"text\":null") && kept.contains("\"text_unavailable_reason\":\"original-bytes\""));
        assert!(kept.contains("\"additional_source_bytes_read\":\"0\""));
    }
}

#[test]
fn c_retained_passage_keeps_large_capture_offsets_after_reader_close_and_live_replacement() {
    use crate::reader_ffi;
    let _guard = reader_ffi::FFI_TEST_LOCK.lock().unwrap();
    let desk = fcb_desk_create(); assert_ne!(desk, 0); ok(fcb_desk_start(desk));
    let reader = reader_ffi::fcb_reader_create(); assert_ne!(reader, 0);
    let root = std::env::temp_dir().join(format!("fcb-desk-retained-passage-abi-{}-{reader}", std::process::id()));
    fs::create_dir(&root).unwrap(); let path = root.join("source.rs");
    let start = 5 * 1024 * 1024;
    let mut bytes = vec![b'x'; start]; bytes.extend_from_slice(b"exact retained evidence");
    fs::write(&path, &bytes).unwrap();
    let cpath = CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
    ok(unsafe { reader_ffi::fcb_reader_open(reader, cpath.as_ptr(), 32 * 1024 * 1024) });
    fs::write(&path, b"changed live source").unwrap();
    for (source, from, to) in [(desk, start as u64, start as u64 + 5),
        (reader, 0, 256 * 1024 + 1), (reader, 2, 2), (reader, 0, u64::MAX)] {
        assert!(consume(fcb_desk_import_reader_passage(desk, 0, 1, source, from, to))
            .contains("\"status\":\"error\""));
    }
    assert!(ok(fcb_desk_state(desk)).contains("\"observed_passages\":[]"));
    let kept = ok(fcb_desk_import_reader_passage(desk, 0, 1, reader, start as u64, start as u64 + 5));
    assert_eq!(field(&kept, "retained_source_bytes"), 21);
    assert_eq!(field(&kept, "origin_owner"), reader);
    let passage = field(&kept, "passage");
    assert_eq!(reader_ffi::fcb_reader_close(reader), 1);
    let pending = fcb_desk_observed_passage(desk, 1, passage);
    assert_eq!(fcb_desk_close(desk), 1);
    let read = ok(pending);
    assert!(read.contains("\"text\":\"exact\""));
    assert!(read.contains("\"original_hex\":\"6578616374\""));
    assert!(read.contains("\"consistency\":\"host-supplied-sequence\""));
    assert_eq!(field(&read, "observed_length"), bytes.len() as u64);
    assert!(read.contains(&format!("\"selection\":{{\"start\":\"{start}\",\"end\":\"{}\"}}", start + 5)));
    assert!(read.contains("\"additional_source_bytes_read\":\"0\""));
    assert!(read.contains("\"source_reopened\":false"));
    assert!(read.contains("\"whole_file_immutable\":false"));
}

#[test]
fn c_retained_byte_passage_keeps_partial_scalar_from_large_capture_after_source_close() {
    use crate::reader_ffi;
    let _guard = reader_ffi::FFI_TEST_LOCK.lock().unwrap();
    let desk = fcb_desk_create(); assert_ne!(desk, 0); ok(fcb_desk_start(desk));
    let reader = reader_ffi::fcb_reader_create(); assert_ne!(reader, 0);
    let root = std::env::temp_dir().join(format!("fcb-desk-retained-byte-abi-{}-{reader}", std::process::id()));
    fs::create_dir(&root).unwrap(); let path = root.join("binary-source");
    let start = 5 * 1024 * 1024;
    let mut bytes = vec![b'x'; start]; bytes.extend_from_slice(b"\xf0\x9f\xa6\x80\x00\xff");
    fs::write(&path, &bytes).unwrap();
    let cpath = CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
    ok(unsafe { reader_ffi::fcb_reader_open(reader, cpath.as_ptr(), 32 * 1024 * 1024) });
    fs::write(&path, b"unrelated current source").unwrap();
    for (source, from, to) in [(desk, start as u64 + 1, start as u64 + 3),
        (reader, 0, 256 * 1024 + 1), (reader, 2, 2), (reader, 0, u64::MAX)] {
        assert!(consume(fcb_desk_import_reader_byte_passage(desk, 0, 1, source, from, to))
            .contains("\"status\":\"error\""));
    }
    assert!(ok(fcb_desk_state(desk)).contains("\"observed_passages\":[]"));
    // Text import preserves scalar validation and consumes its attempted
    // generation before rejecting this endpoint. Raw Keep uses a fresh attempt.
    assert!(consume(fcb_desk_import_reader_passage(desk, 0, 1, reader,
        start as u64 + 1, start as u64 + 3)).contains("\"status\":\"error\""));
    let failed_text = ok(fcb_desk_state(desk));
    assert_eq!(field(&failed_text, "model_revision"), 0);
    assert_eq!(field(&failed_text, "last_attempt"), 1);
    let imported = ok(fcb_desk_import_reader_byte_passage(desk, 0, 2, reader,
        start as u64 + 1, start as u64 + 3));
    assert!(imported.contains("\"passage_kind\":\"original-bytes\""));
    assert!(field(&imported, "retained_source_bytes") <= 18);
    assert_eq!(field(&imported, "origin_owner"), reader);
    let passage = field(&imported, "passage");
    assert_eq!(reader_ffi::fcb_reader_close(reader), 1);
    let pending = fcb_desk_observed_passage(desk, 2, passage);
    assert_eq!(fcb_desk_close(desk), 1);
    let saved = ok(pending);
    assert!(saved.contains("\"original_hex\":\"9fa6\""));
    assert!(saved.contains("\"text\":null"));
    assert!(saved.contains("\"contains_replacements\":null"));
    assert!(saved.contains("\"text_unavailable_reason\":\"original-bytes\""));
    assert!(saved.contains("\"consistency\":\"host-supplied-sequence\""));
    assert_eq!(field(&saved, "observed_length"), bytes.len() as u64);
    assert!(saved.contains(&format!("\"selection\":{{\"start\":\"{}\",\"end\":\"{}\"}}", start + 1, start + 3)));
    assert!(saved.contains("\"source_reopened\":false"));
    assert!(saved.contains("\"additional_source_bytes_read\":\"0\""));
    assert!(!saved.contains("unrelated current source"));
}
