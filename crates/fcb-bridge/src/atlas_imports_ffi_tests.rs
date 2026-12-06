#![deny(unsafe_op_in_unsafe_fn)]

use super::*;
use crate::atlas_ffi::{fcb_atlas_create, fcb_atlas_open, fcb_atlas_close};
use crate::atlas_ffi::search::index::{fcb_atlas_index_prepare, fcb_atlas_index_clear};
use crate::reader_ffi::{fcb_reader_create, fcb_reader_info, fcb_reader_copy_range,
    fcb_reader_close, FFI_TEST_LOCK};
use std::{ffi::{CStr, CString}, fs, path::PathBuf};

#[path = "atlas_import_graph_ffi_tests.rs"]
mod graph_cases;
#[path = "atlas_import_path_ffi_tests.rs"]
mod path_cases;

const SOURCE: &[u8] = b"// module evidence\nmod child;\nuse crate::child::Child;\n";
const CHILD: &[u8] = b"pub struct Child;\n";
fn take(pointer: *mut c_char) -> String {
    assert!(!pointer.is_null());
    let value = unsafe { CStr::from_ptr(pointer) }.to_str().unwrap().to_owned();
    unsafe { crate::fcb_free_string(pointer) }; value
}
fn workspace() -> (PathBuf, u64) {
    workspace_source(SOURCE)
}
fn workspace_source(source: &[u8]) -> (PathBuf, u64) {
    let root = std::env::temp_dir().join(format!("fcb-atlas-imports-c-{}-{}", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("README.md"), b"[source](src/lib.rs)\n").unwrap();
    fs::write(root.join("src/lib.rs"), source).unwrap();
    fs::write(root.join("src/child.rs"), CHILD).unwrap();
    let handle = fcb_atlas_create(); assert_ne!(handle, 0);
    let text = CString::new(root.to_str().unwrap()).unwrap();
    assert!(take(unsafe { fcb_atlas_open(handle, text.as_ptr(), 100) }).contains("\"status\":\"ok\""));
    let max_file_bytes = source.len().max(8192) as u64;
    assert!(take(fcb_atlas_index_prepare(handle, 1, 100, max_file_bytes,
        (max_file_bytes * 2).max(65536), 65536)).contains("\"capture_complete\":true"));
    (root, handle)
}
fn begin(handle: u64, generation: u64) -> String {
    take(fcb_atlas_imports_begin(handle, generation, 1, 100, 65536))
}
fn finish(handle: u64, generation: u64) -> String {
    for _ in 0..100 {
        let step = take(fcb_atlas_imports_step(handle, generation));
        assert!(step.contains("\"status\":\"ok\""), "{step}");
        if step.contains("\"relationships_in_progress\":false") { return step; }
    }
    panic!("bounded import inventory did not finish");
}
fn number(text: &str, key: &str) -> u64 {
    text.split(&format!("\"{key}\":\"")).nth(1).unwrap().split('"').next().unwrap().parse().unwrap()
}
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }

#[test]
fn c_imports_open_exact_statement_and_target_from_frozen_captures() {
    let _guard = FFI_TEST_LOCK.lock().unwrap(); let (root, handle) = workspace();
    let admitted = begin(handle, 1);
    assert!(admitted.contains("\"schema\":\"fcb.atlas-imports/1\""), "{admitted}");
    assert!(admitted.contains("\"command\":\"imports-begin\""));
    let finished = finish(handle, 1);
    assert_eq!(number(&finished, "retained_links"), 2, "{finished}");
    assert!(finished.contains("\"compiler_resolved\":false"));
    assert!(finished.contains("\"semantic_complete\":false"));
    let path = CString::new(hex(b"src/child.rs")).unwrap();
    let incoming = take(unsafe { fcb_atlas_imports_page(handle, 1, 2, path.as_ptr(), 1, 1) });
    assert_eq!(number(&incoming, "matching_links"), 2);
    assert_eq!(incoming.matches("\"link_id\":").count(), 1);
    assert!(incoming.contains("\"lexical_import_kind\":\"rust-use\""), "{incoming}");
    assert!(incoming.contains("\"resolution_basis\":\"rust-use-module-prefix-candidate\""));
    assert!(incoming.contains("\"resolver\":\"fcb-closed-catalog-imports-v18\""));
    assert!(incoming.contains("\"source_bytes_read\":\"0\""));
    let id = number(&incoming, "link_id");
    fs::write(root.join("src/lib.rs"), b"mod changed;\n").unwrap();
    fs::write(root.join("src/child.rs"), b"pub struct Changed;\n").unwrap();
    let evidence = fcb_reader_create(); let target = fcb_reader_create();
    assert_ne!(evidence, 0); assert_ne!(target, 0);
    let statement = b"use crate::child::Child;";
    let start = SOURCE.windows(statement.len()).position(|w| w == statement).unwrap() as u64;
    for (reader, side, expected) in [(evidence, 0, start), (target, 1, 0)] {
        let receipt = take(fcb_atlas_imports_open_reader(handle, reader, 1, id, side));
        assert!(receipt.contains("\"command\":\"imports-open-reader\""), "{receipt}");
        assert!(receipt.contains("\"relationship\":{") && receipt.contains("\"evidence_precision\":\"exact-import-source-range\""));
        assert!(receipt.contains("\"source_reopened\":false"));
        assert!(receipt.contains("\"resolution_basis\":\"rust-use-module-prefix-candidate\""));
        assert_eq!(number(&receipt, "initial_original_offset"), expected);
        assert!(receipt.contains(&format!("\"reader_owner\":\"{reader}\"")));
    }
    let retained_reply = unsafe { fcb_atlas_imports_page(handle, 1, 0, std::ptr::null(), 0, 128) };
    assert!(take(fcb_atlas_index_clear(handle, 2)).contains("\"status\":\"ok\""));
    assert!(take(unsafe { fcb_atlas_imports_page(handle, 1, 0, std::ptr::null(), 0, 128) }).contains("\"status\":\"error\""));
    assert_eq!(fcb_atlas_close(handle), 1);
    assert!(take(retained_reply).contains("\"destination\":\"child\""));
    for (reader, bytes) in [(evidence, SOURCE), (target, CHILD)] {
        assert!(take(fcb_reader_copy_range(reader, 0, bytes.len() as u64)).contains(&hex(bytes)));
        assert_eq!(fcb_reader_close(reader), 1);
    }
}

#[test]
fn c_import_path_limits_and_unresolved_targets_do_not_install_live_readers() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let source = b"mod child;\nuse external_crate::Child;\n";
    let (_, handle) = workspace_source(source);
    begin(handle, 1); finish(handle, 1);
    for path in ["", "0", "6A", "zz", "00", "2e2e2f7372632f6c69622e7273", "616273656e742e7273"] {
        let path = CString::new(path).unwrap();
        let refused = take(unsafe { fcb_atlas_imports_page(handle, 1, 1, path.as_ptr(), 0, 128) });
        assert!(refused.contains("\"status\":\"error\""), "{refused}");
    }
    let oversized = vec![b'a'; 2 * MAX_SEARCH_SCOPE_PATH_BYTES + 1];
    assert!(take(unsafe { fcb_atlas_imports_page(handle, 1, 1, oversized.as_ptr().cast(), 0, 128) })
        .contains("ATLAS_HANDLE_INVALID_ARGUMENT"));
    for (direction, start, limit) in [(1, 0, 128), (3, 0, 128), (4, 0, 128), (5, 0, 128),
        (6, 0, 128), (0, 0, 0), (0, 0, 129), (0, u64::MAX, 1)] {
        assert!(take(unsafe { fcb_atlas_imports_page(handle, 1, direction, std::ptr::null(), start, limit) })
            .contains("\"status\":\"error\""));
    }
    let reader = fcb_reader_create(); assert_ne!(reader, 0);
    // A bare crate name has no local-catalog navigation authority.
    for (id, side) in [(0, 0), (999, 0), (1, 2), (2, 1)] {
        assert!(take(fcb_atlas_imports_open_reader(handle, reader, 1, id, side)).contains("\"status\":\"error\""));
        assert!(take(fcb_reader_info(reader)).contains("READER_HANDLE_NOT_OPEN"));
    }
    assert!(take(fcb_atlas_imports_open_reader(handle, reader, 1, 2, 0)).contains("\"status\":\"ok\""));
    assert!(take(fcb_reader_copy_range(reader, 0, source.len() as u64)).contains(&hex(source)));
    assert!(take(fcb_atlas_imports_open_reader(handle, reader, 1, 1, 1)).contains("\"status\":\"error\""));
    assert!(take(fcb_reader_copy_range(reader, 0, source.len() as u64)).contains(&hex(source)));
    assert_eq!(fcb_reader_close(reader), 1); assert_eq!(fcb_atlas_close(handle), 1);
}

struct PollCounter { calls: usize, stop_at: usize }
unsafe extern "C" fn poll(context: *mut c_void) -> i32 {
    let counter = unsafe { &mut *context.cast::<PollCounter>() };
    counter.calls += 1; i32::from(counter.calls >= counter.stop_at)
}
#[test]
fn c_cooperative_import_cancellation_preserves_the_accepted_inventory() {
    let _guard = FFI_TEST_LOCK.lock().unwrap(); let (_, handle) = workspace();
    begin(handle, 1); finish(handle, 1);
    let mut counter = PollCounter { calls: 0, stop_at: 1 };
    let canceled = take(unsafe { fcb_atlas_imports_begin_cancelable(handle, 2, 1, 100, 65536,
        Some(poll), (&mut counter as *mut PollCounter).cast()) });
    assert!(canceled.contains("CANCELED"), "{canceled}"); assert_eq!(counter.calls, 1);
    assert!(begin(handle, 2).contains("\"status\":\"ok\""), "Pre-entry refusal must not consume a host generation");
    counter.calls = 0; counter.stop_at = 2;
    let canceled = take(unsafe { fcb_atlas_imports_step_cancelable(handle, 2,
        Some(poll), (&mut counter as *mut PollCounter).cast()) });
    assert!(canceled.contains("CANCELED"), "{canceled}"); assert!(counter.calls >= 2);
    let previous = take(unsafe { fcb_atlas_imports_page(handle, 1, 0, std::ptr::null(), 0, 128) });
    assert_eq!(number(&previous, "retained_links"), 2);
    assert!(begin(handle, 3).contains("\"status\":\"ok\""));
    assert_eq!(number(&finish(handle, 3), "retained_links"), 2);
    assert_eq!(fcb_atlas_close(handle), 1);
}

#[test]
fn c_import_signatures_and_hex_paths_preserve_raw_bytes_without_normalization() {
    let _: extern "C" fn(u64, u64, u64, u64, u64) -> *mut c_char = fcb_atlas_imports_begin;
    let _: unsafe extern "C" fn(u64, u64, u64, u64, u64, Option<SearchCancellationCallback>, *mut c_void)
        -> *mut c_char = fcb_atlas_imports_begin_cancelable;
    let _: extern "C" fn(u64, u64) -> *mut c_char = fcb_atlas_imports_step;
    let _: unsafe extern "C" fn(u64, u64, Option<SearchCancellationCallback>, *mut c_void)
        -> *mut c_char = fcb_atlas_imports_step_cancelable;
    let _: unsafe extern "C" fn(u64, u64, u64, *const c_char, u64, u64) -> *mut c_char = fcb_atlas_imports_page;
    let _: extern "C" fn(u64, u64, u64, u64, u64) -> *mut c_char = fcb_atlas_imports_open_reader;
    let header = include_str!("../include/fcb_atlas_imports.h");
    for name in ["fcb_atlas_imports_begin(", "fcb_atlas_imports_begin_cancelable(", "fcb_atlas_imports_step(",
        "fcb_atlas_imports_step_cancelable(", "fcb_atlas_imports_page(", "fcb_atlas_imports_open_reader("] {
        assert_eq!(header.matches(name).count(), 1);
    }
    let raw = b"src/e\xcc\x81-\xff.rs";
    let encoded = CString::new(hex(raw)).unwrap();
    assert_eq!(unsafe { decode_path(encoded.as_ptr()) }.unwrap().as_deref(), Some(raw.as_slice()));
    assert_eq!(unsafe { decode_path(std::ptr::null()) }.unwrap(), None);
    let maximum = CString::new("61".repeat(MAX_SEARCH_SCOPE_PATH_BYTES)).unwrap();
    assert_eq!(unsafe { decode_path(maximum.as_ptr()) }.unwrap().unwrap().len(), MAX_SEARCH_SCOPE_PATH_BYTES);
    let unterminated = vec![b'0'; 2 * MAX_SEARCH_SCOPE_PATH_BYTES + 1];
    assert_eq!(unsafe { decode_path(unterminated.as_ptr().cast()) }.err(), Some(AccessError::InvalidArgument));
}


#[test]
fn c_python_import_candidates_keep_exact_evidence_and_targets_after_live_edits() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let root = std::env::temp_dir().join(format!("fcb-python-imports-c-{}-{}", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    let source = b"# Python evidence\nfrom .worker import Tool\n";
    let worker = b"class Tool:\n    pass\n";
    fs::create_dir_all(root.join("pkg")).unwrap();
    fs::write(root.join("pkg/__init__.py"), b"").unwrap();
    fs::write(root.join("pkg/main.py"), source).unwrap();
    fs::write(root.join("pkg/worker.py"), worker).unwrap();
    let atlas = fcb_atlas_create(); assert_ne!(atlas, 0);
    let path = CString::new(root.to_str().unwrap()).unwrap();
    assert!(take(unsafe { fcb_atlas_open(atlas, path.as_ptr(), 100) }).contains("\"status\":\"ok\""));
    assert!(take(fcb_atlas_index_prepare(atlas, 1, 100, 8192, 65536, 65536)).contains("\"capture_complete\":true"));
    assert!(begin(atlas, 1).contains("\"status\":\"ok\""));
    let result = finish(atlas, 1);
    assert_eq!(number(&result, "retained_links"), 1, "{result}");
    assert!(result.contains("\"language\":\"python\""));
    assert!(result.contains("\"extraction_policy\":\"rust-inline-modules-file-includes-use-tree-js-literal-loads-python-cpp-go-java-v10\""));
    let filter = CString::new(hex(b"pkg/worker.py")).unwrap();
    let incoming = take(unsafe { fcb_atlas_imports_page(atlas, 1, 2, filter.as_ptr(), 0, 64) });
    assert_eq!(number(&incoming, "matching_links"), 1);
    assert!(incoming.contains("\"resolution_basis\":\"python-relative-module-candidate\""));
    let id = number(&incoming, "link_id");
    fs::write(root.join("pkg/main.py"), b"import changed\n").unwrap();
    fs::write(root.join("pkg/worker.py"), b"changed source\n").unwrap();
    let evidence = fcb_reader_create(); let target = fcb_reader_create();
    assert_ne!(evidence, 0); assert_ne!(target, 0);
    for (reader, side, start) in [(evidence, 0, b"# Python evidence\n".len() as u64), (target, 1, 0)] {
        let receipt = take(fcb_atlas_imports_open_reader(atlas, reader, 1, id, side));
        assert!(receipt.contains("\"status\":\"ok\""), "{receipt}");
        assert!(receipt.contains("\"lexical_import_kind\":\"python-from\""));
        assert!(receipt.contains("\"source_reopened\":false"));
        assert_eq!(number(&receipt, "initial_original_offset"), start);
    }
    assert_eq!(fcb_atlas_close(atlas), 1);
    for (reader, bytes) in [(evidence, source.as_slice()), (target, worker.as_slice())] {
        assert!(take(fcb_reader_copy_range(reader, 0, bytes.len() as u64)).contains(&hex(bytes)));
        assert_eq!(fcb_reader_close(reader), 1);
    }
}

#[test]
fn c_literal_require_and_import_calls_reach_exact_frozen_source_and_targets() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let root = std::env::temp_dir().join(format!("fcb-javascript-imports-c-{}-{}", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    let source = b"const value = require('./child');\nconst later = () => import('./child');\n";
    let child = b"module.exports = 7;\n";
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/main.cjs"), source).unwrap();
    fs::write(root.join("src/child.cjs"), child).unwrap();
    let atlas = fcb_atlas_create(); assert_ne!(atlas, 0);
    let path = CString::new(root.to_str().unwrap()).unwrap();
    assert!(take(unsafe { fcb_atlas_open(atlas, path.as_ptr(), 100) }).contains("\"status\":\"ok\""));
    assert!(take(fcb_atlas_index_prepare(atlas, 1, 100, 8192, 65536, 65536)).contains("\"capture_complete\":true"));
    begin(atlas, 1); let result = finish(atlas, 1);
    assert_eq!(number(&result, "retained_links"), 2, "{result}");
    assert!(result.contains("\"relationships_complete\":true"));
    let filter = CString::new(hex(b"src/child.cjs")).unwrap();
    fs::write(root.join("src/main.cjs"), b"require('./replacement')").unwrap();
    fs::write(root.join("src/child.cjs"), b"replacement").unwrap();
    for (ordinal, kind, spelling) in [
        (0, "javascript-require", b"require('./child')".as_slice()),
        (1, "javascript-dynamic-import", b"import('./child')".as_slice()),
    ] {
        let incoming = take(unsafe { fcb_atlas_imports_page(atlas, 1, 2, filter.as_ptr(), ordinal, 1) });
        assert_eq!(number(&incoming, "matching_links"), 2);
        assert!(incoming.contains(&format!("\"lexical_import_kind\":\"{kind}\"")));
        assert!(incoming.contains("\"resolution_basis\":\"unique-relative-module-candidate\""));
        let id = number(&incoming, "link_id");
        let start = source.windows(spelling.len()).position(|w| w == spelling).unwrap() as u64;
        let evidence = fcb_reader_create(); let target = fcb_reader_create();
        assert_ne!(evidence, 0); assert_ne!(target, 0);
        for (reader, side, offset) in [(evidence, 0, start), (target, 1, 0)] {
            let receipt = take(fcb_atlas_imports_open_reader(atlas, reader, 1, id, side));
            assert!(receipt.contains("\"status\":\"ok\""), "{receipt}");
            assert!(receipt.contains(&format!("\"lexical_import_kind\":\"{kind}\"")));
            assert!(!receipt.contains("\"compiler_resolved\":true"));
            assert!(receipt.contains("\"source_reopened\":false"));
            assert_eq!(number(&receipt, "initial_original_offset"), offset);
        }
        for (reader, bytes) in [(evidence, source.as_slice()), (target, child.as_slice())] {
            assert!(take(fcb_reader_copy_range(reader, 0, bytes.len() as u64)).contains(&hex(bytes)));
            assert_eq!(fcb_reader_close(reader), 1);
        }
    }
    assert_eq!(fcb_atlas_close(atlas), 1);
}


#[test]
fn c_large_imports_keep_late_utf16_evidence_after_project_and_index_close() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let prefix = "// retained import source \u{1f980}\r\n".repeat(6000);
    let statement = "mod child;";
    for big in [false, true] {
        let encode = |text: &str, bom: bool| -> Vec<u8> {
            let mut bytes = if !bom { Vec::new() } else if big { vec![0xfe, 0xff] } else { vec![0xff, 0xfe] };
            for unit in text.encode_utf16() {
                bytes.extend_from_slice(&if big { unit.to_be_bytes() } else { unit.to_le_bytes() });
            }
            bytes
        };
        let source = encode(&format!("{prefix}{statement}\r\n"), true);
        assert!(source.len() > 128 * 1024);
        let (root, handle) = workspace_source(&source);
        assert!(take(fcb_atlas_imports_begin(handle, 1, 1, 100, 1024 * 1024)).contains("\"status\":\"ok\""));
        let page = finish(handle, 1);
        assert!(page.contains("\"relationships_complete\":true"), "{page}");
        assert_eq!(number(&page, "max_source_bytes"), 1024 * 1024);
        assert_eq!(number(&page, "retained_links"), 1);
        let id = number(&page, "link_id");
        let start = encode(&prefix, true).len() as u64;
        let expected = encode(statement, false);
        fs::write(root.join("src/lib.rs"), b"mod changed;").unwrap();
        let reader = fcb_reader_create(); assert_ne!(reader, 0);
        let receipt = take(fcb_atlas_imports_open_reader(handle, reader, 1, id, 0));
        assert_eq!(number(&receipt, "initial_original_offset"), start);
        assert_eq!(number(&receipt, "additional_source_bytes_read"), 0);
        assert!(receipt.contains("\"source_reopened\":false"));
        let retained_page = unsafe { fcb_atlas_imports_page(handle, 1, 0, std::ptr::null(), 0, 64) };
        assert!(take(fcb_atlas_index_clear(handle, 2)).contains("\"status\":\"ok\""));
        assert_eq!(fcb_atlas_close(handle), 1);
        assert!(take(retained_page).contains("\"destination\":\"child\""));
        assert!(take(fcb_reader_copy_range(reader, start, start + expected.len() as u64)).contains(&hex(&expected)));
        assert_eq!(fcb_reader_close(reader), 1);
    }
}

#[test]
fn c_package_import_navigation_uses_captured_metadata_and_independent_source_handles() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let root = std::env::temp_dir().join(format!("fcb-package-imports-c-{}-{}", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    fs::create_dir_all(root.join("app")).unwrap();
    fs::create_dir_all(root.join("core")).unwrap();
    let manifest = br#"{"dependencies":{"@local/core":"file:../core"}}"#;
    let dependency = br#"{"name":"@local/core","exports":"./index.ts"}"#;
    let source = b"import { value } from '@local/core';\n";
    let bytes = b"export const value = 7;\n";
    fs::write(root.join("app/package.json"), manifest).unwrap();
    fs::write(root.join("app/main.ts"), source).unwrap();
    fs::write(root.join("core/package.json"), dependency).unwrap();
    fs::write(root.join("core/index.ts"), bytes).unwrap();
    let handle = fcb_atlas_create(); assert_ne!(handle, 0);
    let path = CString::new(root.to_str().unwrap()).unwrap();
    assert!(take(unsafe { fcb_atlas_open(handle, path.as_ptr(), 100) }).contains("\"status\":\"ok\""));
    assert!(take(fcb_atlas_index_prepare(handle, 1, 100, 8192, 65536, 65536)).contains("\"capture_complete\":true"));
    fs::write(root.join("app/package.json"), b"{}").unwrap();
    fs::write(root.join("core/package.json"), b"{}").unwrap();
    fs::write(root.join("app/main.ts"), b"import 'replacement';\n").unwrap();
    fs::write(root.join("core/index.ts"), b"replacement bytes\n").unwrap();
    assert!(begin(handle, 1).contains("\"status\":\"ok\""));
    let complete = finish(handle, 1);
    assert_eq!(number(&complete, "parsed_module_bytes"), (manifest.len() + dependency.len()) as u64);
    let target_path = CString::new(hex(b"core/index.ts")).unwrap();
    let incoming = take(unsafe { fcb_atlas_imports_page(handle, 1, 2, target_path.as_ptr(), 0, 64) });
    assert_eq!(number(&incoming, "matching_links"), 1);
    assert!(incoming.contains("\"resolver\":\"fcb-closed-catalog-imports-v18\""));
    assert!(incoming.contains("\"resolution_basis\":\"javascript-package-target\""));
    assert!(incoming.contains("\"destination\":\"@local/core\""));
    assert!(incoming.contains("\"source_bytes_read\":\"0\""));
    let link = number(&incoming, "link_id");
    let evidence = fcb_reader_create(); let target = fcb_reader_create();
    assert_ne!(evidence, 0); assert_ne!(target, 0);
    for (reader, side) in [(evidence, 0), (target, 1)] {
        let receipt = take(fcb_atlas_imports_open_reader(handle, reader, 1, link, side));
        assert!(receipt.contains("\"status\":\"ok\""), "{receipt}");
        assert!(receipt.contains("\"resolution_basis\":\"javascript-package-target\""));
        assert!(receipt.contains("\"source_reopened\":false"));
        assert!(receipt.contains("\"compiler_resolved\":false"));
    }
    assert_eq!(fcb_atlas_close(handle), 1);
    for (reader, expected) in [(evidence, source.as_slice()), (target, bytes.as_slice())] {
        assert!(take(fcb_reader_copy_range(reader, 0, expected.len() as u64)).contains(&hex(expected)));
        assert_eq!(fcb_reader_close(reader), 1);
    }
}
