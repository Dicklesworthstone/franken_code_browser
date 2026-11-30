//! Public path ABI preserves ordered exact evidence and caller cancellation.
use super::*;

fn path_workspace() -> (PathBuf, u64) {
    let root = std::env::temp_dir().join(format!("fcb-atlas-import-path-c-{}-{}", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    fs::create_dir_all(&root).unwrap();
    for (path, source) in [("a.ts", b"export const answer = 1;\n".as_slice()),
        ("b.ts", b"import './a';\nimport './a';\n"), ("c.ts", b"import './a';\n"),
        ("z.ts", b"import './b';\nimport './c';\n")] {
        fs::write(root.join(path), source).unwrap();
    }
    let handle = fcb_atlas_create(); assert_ne!(handle, 0);
    let path = CString::new(root.to_str().unwrap()).unwrap();
    assert!(take(unsafe { fcb_atlas_open(handle, path.as_ptr(), 100) }).contains("\"status\":\"ok\""));
    assert!(take(fcb_atlas_index_prepare(handle, 1, 100, 8192, 65536, 65536)).contains("\"capture_complete\":true"));
    begin(handle, 1); finish(handle, 1);
    (root, handle)
}
fn path_page(handle: u64, from: &[u8], to: &[u8], start: u64, limit: u64) -> String {
    let from = CString::new(hex(from)).unwrap(); let to = CString::new(hex(to)).unwrap();
    let receipt = take(unsafe { fcb_atlas_imports_path(handle, 1, from.as_ptr(), to.as_ptr(), start, limit) });
    assert!(receipt.contains("\"status\":\"ok\""), "{receipt}");
    receipt
}

#[test]
fn c_shortest_path_receipts_keep_hop_order_zero_hops_and_retained_reader_authority() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (root, handle) = path_workspace();
    let first = path_page(handle, b"z.ts", b"a.ts", 0, 1);
    let last = path_page(handle, b"z.ts", b"a.ts", 1, 1);
    assert!(first.contains("\"command\":\"imports-path\"") && first.contains("\"path_found\":true"));
    assert_eq!(number(&first, "path_hops"), 2);
    assert!(number(&first, "link_id") > number(&last, "link_id"));
    assert_eq!(number(&first, "next_offset"), 1);
    assert!(last.contains("\"next_offset\":null"));
    assert_eq!(number(&last, "source_bytes_read"), 0);
    let same = path_page(handle, b"z.ts", b"z.ts", 0, 64);
    assert!(same.contains("\"path_found\":true"));
    assert_eq!(number(&same, "path_hops"), 0);
    assert!(same.contains("\"links\":[]"));
    let absent = path_page(handle, b"a.ts", b"z.ts", 0, 64);
    assert!(absent.contains("\"path_found\":false") && absent.contains("\"path_hops\":null"));
    fs::write(root.join("b.ts"), b"import './changed';\n").unwrap();
    assert_eq!(path_page(handle, b"z.ts", b"a.ts", 1, 1), last);
    let reader = fcb_reader_create(); assert_ne!(reader, 0);
    let receipt = take(fcb_atlas_imports_open_reader(handle, reader, 1, number(&last, "link_id"), 0));
    assert!(receipt.contains("\"source_reopened\":false"));
    assert_eq!(fcb_atlas_close(handle), 1);
    let source = b"import './a';\nimport './a';\n";
    assert!(take(fcb_reader_copy_range(reader, 0, source.len() as u64)).contains(&hex(source)));
    assert_eq!(fcb_reader_close(reader), 1);
}

#[test]
fn c_path_endpoint_limits_and_cancel_callback_preserve_the_inventory() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (_, handle) = path_workspace();
    let from = CString::new(hex(b"z.ts")).unwrap(); let to = CString::new(hex(b"a.ts")).unwrap();
    for (source, target) in [(std::ptr::null(), to.as_ptr()), (from.as_ptr(), std::ptr::null())] {
        let error = take(unsafe { fcb_atlas_imports_path(handle, 1, source, target, 0, 64) });
        assert!(error.contains("ATLAS_HANDLE_INVALID_ARGUMENT"), "{error}");
    }
    let bad = CString::new("7Z").unwrap();
    assert!(take(unsafe { fcb_atlas_imports_path(handle, 1, bad.as_ptr(), to.as_ptr(), 0, 64) })
        .contains("ATLAS_HANDLE_INVALID_ARGUMENT"));
    let oversized = vec![b'a'; 2 * MAX_SEARCH_SCOPE_PATH_BYTES + 1];
    assert!(take(unsafe { fcb_atlas_imports_path(handle, 1, oversized.as_ptr().cast(), to.as_ptr(), 0, 64) })
        .contains("ATLAS_HANDLE_INVALID_ARGUMENT"));
    for (start, limit) in [(0, 0), (0, 129), (3, 64), (u64::MAX, 1)] {
        assert!(take(unsafe { fcb_atlas_imports_path(handle, 1, from.as_ptr(), to.as_ptr(), start, limit) })
            .contains("\"status\":\"error\""));
    }
    unsafe extern "C" fn cancel(_: *mut c_void) -> i32 { 1 }
    let canceled = take(unsafe { fcb_atlas_imports_path_cancelable(handle, 1, from.as_ptr(), to.as_ptr(),
        0, 64, Some(cancel), std::ptr::null_mut()) });
    assert!(canceled.contains("\"status\":\"error\""));
    assert!(canceled.contains("CANCELED"), "{canceled}");
    assert_eq!(number(&path_page(handle, b"z.ts", b"a.ts", 0, 64), "path_hops"), 2);
    assert_eq!(fcb_atlas_close(handle), 1);
}
