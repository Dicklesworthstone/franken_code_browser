//! Exercise the three transitive directions through the public C ABI, including
//! occurrence-preserving pagination and transfer into independent exact readers.

use super::*;

fn graph_workspace() -> (PathBuf, u64) {
    let root = std::env::temp_dir().join(format!("fcb-atlas-import-graph-c-{}-{}", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    fs::create_dir_all(&root).unwrap();
    for (path, source) in [
        ("a.ts", b"import './b';\nimport './b';\nimport './c';\n".as_slice()),
        ("b.ts", b"import './d';\n"), ("c.ts", b"import './d';\n"),
        ("d.ts", b"import './b';\n"), ("self.ts", b"import './self';\n"),
    ] {
        fs::write(root.join(path), source).unwrap();
    }
    let handle = fcb_atlas_create();
    assert_ne!(handle, 0);
    let path = CString::new(root.to_str().unwrap()).unwrap();
    assert!(take(unsafe { fcb_atlas_open(handle, path.as_ptr(), 100) }).contains("\"status\":\"ok\""));
    assert!(take(fcb_atlas_index_prepare(handle, 1, 100, 8192, 65536, 65536)).contains("\"capture_complete\":true"));
    assert!(begin(handle, 1).contains("\"status\":\"ok\""));
    assert!(finish(handle, 1).contains("\"relationships_complete\":true"));
    (root, handle)
}

fn graph_page(handle: u64, direction: u64, path: &[u8], start: u64, limit: u64) -> String {
    let path = CString::new(hex(path)).unwrap();
    let result = take(unsafe { fcb_atlas_imports_page(handle, 1, direction, path.as_ptr(), start, limit) });
    assert!(result.contains("\"status\":\"ok\""), "{result}");
    assert!(result.contains("\"graph_projection\":\"captured-import-candidates-v1\""), "{result}");
    assert!(result.contains("\"compiler_resolved\":false"));
    assert_eq!(number(&result, "source_bytes_read"), 0);
    result
}

#[test]
fn c_transitive_modes_preserve_depths_cycles_and_duplicate_occurrence_ids() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (_, handle) = graph_workspace();
    let dependencies = graph_page(handle, 3, b"a.ts", 0, 64);
    assert!(dependencies.contains("\"direction\":\"dependencies\""));
    assert!(dependencies.contains("\"graph_has_cycle\":false"));
    assert_eq!(number(&dependencies, "graph_edges"), 6);
    assert_eq!(number(&dependencies, "graph_reachable_files"), 3);
    assert_eq!(number(&dependencies, "matching_links"), 6);
    let mut ids = Vec::new();
    for (ordinal, depth) in [0, 0, 0, 1, 1, 2].into_iter().enumerate() {
        let page = graph_page(handle, 3, b"a.ts", ordinal as u64, 1);
        assert_eq!(page.matches("\"link_id\":").count(), 1);
        assert_eq!(number(&page, "graph_depth"), depth);
        let direct = take(unsafe { fcb_atlas_imports_page(handle, 1, 0, std::ptr::null(), ordinal as u64, 1) });
        assert_eq!(number(&page, "link_id"), number(&direct, "link_id"));
        ids.push(number(&page, "link_id"));
    }
    assert_ne!(ids[0], ids[1], "two import occurrences must survive one collapsed graph edge");
    let dependents = graph_page(handle, 4, b"d.ts", 0, 64);
    assert!(dependents.contains("\"direction\":\"dependents\""));
    assert!(dependents.contains("\"graph_has_cycle\":true"));
    assert_eq!(number(&dependents, "matching_links"), 6);
    assert_eq!(number(&dependents, "graph_reachable_files"), 3);
    for (ordinal, depth) in [2, 2, 2, 1, 1, 0].into_iter().enumerate() {
        let page = graph_page(handle, 4, b"d.ts", ordinal as u64, 1);
        assert_eq!(number(&page, "link_id"), ids[ordinal]);
        assert_eq!(number(&page, "graph_depth"), depth);
    }
    let cycle = graph_page(handle, 5, b"b.ts", 0, 1);
    assert!(cycle.contains("\"direction\":\"cycle\""));
    assert!(cycle.contains("\"graph_has_cycle\":true"));
    assert_eq!(number(&cycle, "matching_links"), 2);
    assert_eq!(number(&cycle, "link_id"), ids[3]);
    assert_eq!(number(&cycle, "next_offset"), 1);
    assert_eq!(number(&graph_page(handle, 5, b"b.ts", 1, 1), "link_id"), ids[5]);
    assert_eq!(number(&graph_page(handle, 5, b"a.ts", 0, 64), "matching_links"), 0);
    let self_loop = graph_page(handle, 5, b"self.ts", 0, 64);
    assert_eq!(number(&self_loop, "matching_links"), 1);
    assert_eq!(number(&self_loop, "graph_reachable_files"), 0);
    assert!(self_loop.contains("\"graph_has_cycle\":true"));

    let path = CString::new(hex(b"a.ts")).unwrap();
    let unknown = take(unsafe { fcb_atlas_imports_page(handle, 1, 6, path.as_ptr(), 0, 64) });
    assert!(unknown.contains("ATLAS_HANDLE_INVALID_ARGUMENT"), "{unknown}");
    for direction in 3..=5 {
        let refused = take(unsafe { fcb_atlas_imports_page(handle, 1, direction, std::ptr::null(), 0, 64) });
        assert!(refused.contains("ATLAS_HANDLE_INVALID_ARGUMENT"), "{refused}");
    }
    let out_of_bounds = take(unsafe { fcb_atlas_imports_page(handle, 1, 3, path.as_ptr(), 7, 64) });
    assert!(out_of_bounds.contains("\"status\":\"error\""));
    assert_eq!(number(&graph_page(handle, 3, b"a.ts", 0, 64), "matching_links"), 6);
    assert_eq!(fcb_atlas_close(handle), 1);
}

#[test]
fn c_transitive_evidence_and_target_readers_outlive_mutated_sources_and_closed_atlas() {
    let _guard = FFI_TEST_LOCK.lock().unwrap();
    let (root, handle) = graph_workspace();
    let selected = graph_page(handle, 3, b"a.ts", 3, 1);
    assert_eq!(number(&selected, "graph_depth"), 1);
    let id = number(&selected, "link_id");
    fs::write(root.join("b.ts"), b"import './replacement';\n").unwrap();
    fs::write(root.join("d.ts"), b"export const changed = 1;\n").unwrap();
    assert_eq!(graph_page(handle, 3, b"a.ts", 3, 1), selected);
    let evidence = fcb_reader_create();
    let target = fcb_reader_create();
    assert_ne!(evidence, 0);
    assert_ne!(target, 0);
    for (reader, side) in [(evidence, 0), (target, 1)] {
        let receipt = take(fcb_atlas_imports_open_reader(handle, reader, 1, id, side));
        assert!(receipt.contains("\"status\":\"ok\""), "{receipt}");
        assert_eq!(number(&receipt, "link_id"), id);
        assert_eq!(number(&receipt, "initial_original_offset"), 0);
        assert_eq!(number(&receipt, "additional_source_bytes_read"), 0);
        assert!(receipt.contains("\"source_reopened\":false"));
    }
    assert!(take(fcb_atlas_index_clear(handle, 2)).contains("\"status\":\"ok\""));
    let path = CString::new(hex(b"a.ts")).unwrap();
    assert!(take(unsafe { fcb_atlas_imports_page(handle, 1, 3, path.as_ptr(), 0, 64) })
        .contains("\"status\":\"error\""));
    assert_eq!(fcb_atlas_close(handle), 1);
    for (reader, source) in [(evidence, b"import './d';\n"), (target, b"import './b';\n")] {
        let copied = take(fcb_reader_copy_range(reader, 0, source.len() as u64));
        assert!(copied.contains(&hex(source)), "{copied}");
        assert_eq!(fcb_reader_close(reader), 1);
    }
}
