//! Live graph views preserve accepted capture ownership and original import
//! evidence while adding transitive reachability and selected-cycle filtering.

use super::*;

const A: &[u8] = b"import './b';\nimport './b';\nimport './c';\n";
const B: &[u8] = b"import './d';\n";
const D: &[u8] = b"import './b';\n";

fn graph_fixture() -> Fixture {
    Fixture::new(&[("a.ts", A), ("b.ts", B), ("c.ts", B), ("d.ts", D),
        ("e.ts", b"import './f';\n"), ("f.ts", b""), ("isolated.ts", b""),
        ("self.ts", b"import './self';\n")])
}

fn depths(page: &Json) -> Vec<u64> {
    page.get("links").array().iter().map(|row| row.get("graph_depth").number()).collect()
}

#[test]
fn live_diamond_reverse_paths_and_selected_cycles_preserve_occurrences() {
    let mut f = graph_fixture();
    f.build(1);
    let all = f.prepare(1, 1);
    assert!(all.get("relationships_complete").flag());
    let expected: Vec<_> = all.get("links").array().iter()
        .filter(|row| [b"a.ts".as_slice(), b"b.ts", b"c.ts", b"d.ts"].iter()
            .any(|path| row.get("source_path").get("hex").text() == hex(path)))
        .map(|row| row.get("link_id").number()).collect();
    let dependencies = f.page(1, Direction::Dependencies, Some(b"a.ts"), 0, 64);
    coverage(&dependencies);
    assert_eq!(dependencies.get("direction").text(), "dependencies");
    assert_eq!(dependencies.get("graph_projection").text(), "captured-import-candidates-v1");
    assert_eq!(dependencies.get("graph_nodes").number(), 7);
    assert_eq!(dependencies.get("graph_edges").number(), 7);
    assert_eq!(dependencies.get("graph_omitted_links").number(), 0);
    assert_eq!(dependencies.get("graph_reachable_files").number(), 3);
    assert!(!dependencies.get("graph_has_cycle").flag(), "a reachable downstream cycle does not contain a.ts");
    assert_eq!(ids(&dependencies), expected);
    assert_eq!(depths(&dependencies), [0, 0, 0, 1, 1, 2]);
    assert_eq!(dependencies.get("source_bytes_read").number(), 0);
    assert_eq!(dependencies.get("read_calls").number(), 0);
    let duplicates: Vec<_> = dependencies.get("links").array().iter()
        .filter(|row| row.get("source_path").get("hex").text() == hex(b"a.ts")
            && row.get("destination").text() == "./b").collect();
    assert_eq!(duplicates.len(), 2);
    assert_ne!(duplicates[0].get("link_id"), duplicates[1].get("link_id"));
    assert_ne!(duplicates[0].get("evidence_range"), duplicates[1].get("evidence_range"));
    for duplicate in duplicates {
        assert_eq!(range(duplicate.get("evidence_range"), A), b"import './b';");
    }

    let direct = f.page(1, Direction::Incoming, Some(b"d.ts"), 0, 64);
    assert_eq!(direct.get("matching_links").number(), 2);
    let dependents = f.page(1, Direction::Dependents, Some(b"d.ts"), 0, 64);
    assert_eq!(dependents.get("direction").text(), "dependents");
    assert_eq!(ids(&dependents), expected);
    assert_eq!(depths(&dependents), [2, 2, 2, 1, 1, 0]);
    assert_eq!(dependents.get("graph_reachable_files").number(), 3);
    assert!(dependents.get("graph_has_cycle").flag());

    let cycle = f.page(1, Direction::Cycle, Some(b"b.ts"), 0, 64);
    assert_eq!(cycle.get("direction").text(), "cycle");
    assert_eq!(ids(&cycle), [link(&all, b"b.ts", "./d").get("link_id").number(),
        link(&all, b"d.ts", "./b").get("link_id").number()]);
    assert_eq!(depths(&cycle), [0, 1]);
    assert_eq!(cycle.get("graph_reachable_files").number(), 1);
    assert!(cycle.get("graph_has_cycle").flag());
    assert_eq!(f.page(1, Direction::Cycle, Some(b"a.ts"), 0, 64).get("matching_links").number(), 0);
    let self_loop = f.page(1, Direction::Cycle, Some(b"self.ts"), 0, 64);
    assert_eq!(self_loop.get("matching_links").number(), 1);
    assert_eq!(self_loop.get("graph_reachable_files").number(), 0);
    assert_eq!(depths(&self_loop), [0]);
    assert!(self_loop.get("graph_has_cycle").flag());
    let isolated = f.page(1, Direction::Cycle, Some(b"isolated.ts"), 0, 64);
    assert_eq!(isolated.get("graph_nodes").number(), 8);
    assert_eq!(isolated.get("matching_links").number(), 0);
    assert_eq!(isolated.get("graph_reachable_files").number(), 0);
    assert!(!isolated.get("graph_has_cycle").flag());

    let middle = f.page(1, Direction::Dependencies, Some(b"a.ts"), 2, 2);
    assert_eq!(ids(&middle), expected[2..4]);
    assert_eq!(depths(&middle), [0, 1]);
    assert_eq!(middle.get("next_offset").number(), 4);
    let end = f.page(1, Direction::Dependencies, Some(b"a.ts"), expected.len(), 64);
    assert!(end.get("links").array().is_empty());
    assert_eq!(end.get("next_offset"), &Json::Null);
}

#[test]
fn live_graphs_omit_uncaptured_destinations_and_keep_partial_coverage_visible() {
    let source = b"import './b';\nimport './hidden.js';\nimport './missing';\nimport 'external';\n";
    let mut f = Fixture::new(&[("a.ts", source), ("b.ts", b"import './c';\n"),
        ("c.ts", b""), ("hidden.js", b"import './a';\n")]);
    f.search.prepare_index_scoped(&f.atlas, 1,
        AtlasSearchScope::from_csv(Some("ts"), None).unwrap(), index_options(), || false).unwrap();
    fs::write(f.root.join("a.ts"), b"import './replacement';\n").unwrap();
    fs::write(f.root.join("hidden.js"), b"export const replacement = 1;\n").unwrap();
    let all = f.prepare(1, 1);
    assert_eq!(link(&all, b"a.ts", "./hidden.js").get("resolution").text(), "outside-capture-scope");
    assert_eq!(link(&all, b"a.ts", "./missing").get("resolution").text(), "missing");
    assert_eq!(link(&all, b"a.ts", "external").get("resolution").text(), "external");
    let response = f.search.imports_page(&f.atlas, 1, Direction::Dependencies, Some(b"a.ts"), 0, 64, || false).unwrap();
    assert_eq!(response.exit_code(), EXIT_PARTIAL);
    let graph = json(&response);
    assert!(!graph.get("relationships_complete").flag());
    assert_eq!(graph.get("outside_capture_scope_source_files").number(), 1);
    assert_eq!(graph.get("graph_omitted_links").number(), 3);
    assert_eq!(graph.get("retained_links").number(), 5);
    assert_eq!(graph.get("graph_edges").number(), 2);
    assert_eq!(graph.get("graph_nodes").number(), 3);
    assert_eq!(graph.get("graph_reachable_files").number(), 2);
    assert_eq!(graph.get("matching_links").number(), 2);
    assert!(!graph.get("graph_has_cycle").flag());
    assert_eq!(depths(&graph), [0, 1]);
    assert_eq!(graph.get("source_bytes_read").number(), 0);
    assert_eq!(f.page(1, Direction::Incoming, Some(b"hidden.js"), 0, 64).get("matching_links").number(), 1);
    let uncaptured = f.page(1, Direction::Dependents, Some(b"hidden.js"), 0, 64);
    assert_eq!(uncaptured.get("matching_links").number(), 0);
    assert_eq!(uncaptured.get("graph_reachable_files").number(), 0);
    assert_eq!(uncaptured.get("graph_omitted_links").number(), 3);

    // Omitted occurrence records are still disclosed by the original inventory
    // counters; the graph does not invent unseen edges after a retained-row cap.
    f.begin(2, 1, 1, MAX_ATLAS_IMPORT_PARSE_BYTES);
    f.finish(2);
    let capped = f.page(2, Direction::Dependencies, Some(b"a.ts"), 0, 64);
    assert!(capped.get("truncated").flag());
    assert!(!capped.get("relationships_complete").flag());
    assert_eq!(capped.get("links_seen").number(), 5);
    assert_eq!(capped.get("retained_links").number(), 1);
    assert_eq!(capped.get("matching_links").number(), 1);
    assert_eq!(capped.get("graph_reachable_files").number(), 1);
    assert_eq!(capped.get("graph_omitted_links").number(), 0);

    f.begin(3, 1, 64, source.len() as u64);
    f.finish(3);
    let unexamined = f.page(3, Direction::Dependencies, Some(b"a.ts"), 0, 64);
    assert_eq!(unexamined.get("stop_reason").text(), "parse-byte-limit");
    assert!(!unexamined.get("relationships_complete").flag());
    assert!(unexamined.get("pending_source_files").number() > 0);
    assert_eq!(unexamined.get("graph_reachable_files").number(), 1);
    assert_eq!(unexamined.get("graph_omitted_links").number(), 3);
}

#[test]
fn live_graph_page_failures_and_cancellation_preserve_accepted_and_pending_inventories() {
    let mut f = graph_fixture();
    f.build(1);
    f.prepare(1, 1);
    f.begin(2, 1, 64, 4096);
    assert_eq!(f.search.imports_page(&f.atlas, 2, Direction::Dependencies, Some(b"a.ts"),
        0, 64, || false).err(), Some(Error::InvalidLimits));
    let mut polls = 0;
    let response = f.search.imports_page(&f.atlas, 1, Direction::Dependencies, Some(b"a.ts"),
        0, 64, || { polls += 1; false }).unwrap();
    let expected = json(&response);
    assert!(polls > 8);
    for cancel_at in [1, 3, polls / 2, polls] {
        let mut calls = 0;
        assert_eq!(f.search.imports_page(&f.atlas, 1, Direction::Dependencies, Some(b"a.ts"),
            0, 64, || { calls += 1; calls == cancel_at }).err(), Some(Error::Canceled));
        assert_eq!(calls, cancel_at);
        assert_eq!(f.search.import_generation(), Some(1));
        assert_eq!(f.search.pending_import_generation(), Some(2));
        let retry = f.page(1, Direction::Dependencies, Some(b"a.ts"), 0, 64);
        assert_eq!(retry.get("links"), expected.get("links"));
        assert_eq!(retry.get("capture_manifest"), expected.get("capture_manifest"));
    }
    for (start, limit) in [(0, 0), (0, 129), (7, 64)] {
        assert_eq!(f.search.imports_page(&f.atlas, 1, Direction::Dependencies, Some(b"a.ts"),
            start, limit, || false).err(), Some(Error::InvalidLimits));
    }
    for direction in [Direction::Dependencies, Direction::Dependents, Direction::Cycle] {
        assert_eq!(f.search.imports_page(&f.atlas, 1, direction, None, 0, 64, || false).err(),
            Some(Error::InvalidLimits));
    }
    assert_eq!(f.search.imports_page(&f.atlas, 1, Direction::Dependencies, Some(b"absent.ts"),
        0, 64, || false).err(), Some(Error::MissingImportPath));
    assert_eq!(f.search.import_generation(), Some(1));
    assert_eq!(f.search.pending_import_generation(), Some(2));
    f.finish(2);
    assert_eq!(f.search.import_generation(), Some(2));
    assert_eq!(f.search.pending_import_generation(), None);
    assert_eq!(f.page(2, Direction::Dependencies, Some(b"a.ts"), 0, 64).get("links"), expected.get("links"));
}

#[test]
fn live_graph_occurrences_open_exact_readers_after_source_mutation_and_index_clear() {
    let mut f = graph_fixture();
    f.build(1);
    f.prepare(1, 1);
    let graph = f.page(1, Direction::Dependencies, Some(b"a.ts"), 0, 64);
    let selected = link(&graph, b"b.ts", "./d");
    assert_eq!(selected.get("graph_depth").number(), 1);
    let id = selected.get("link_id").number();
    fs::write(f.root.join("b.ts"), b"import './replacement';\n").unwrap();
    fs::write(f.root.join("d.ts"), b"export const replaced = 1;\n").unwrap();
    let unchanged = f.page(1, Direction::Dependencies, Some(b"a.ts"), 0, 64);
    assert_eq!(unchanged.get("links"), graph.get("links"));
    let (mut evidence, evidence_receipt) = f.search.open_import_reader(&f.atlas, owner(74401),
        1, id, Side::Evidence, || false).unwrap();
    let (mut target, target_receipt) = f.search.open_import_reader(&f.atlas, owner(74402),
        1, id, Side::Target, || false).unwrap();
    for receipt in [&evidence_receipt, &target_receipt] {
        let receipt = json(receipt);
        assert_eq!(receipt.get("link_id").number(), id);
        assert_eq!(receipt.get("relationship").get("evidence_range"), selected.get("evidence_range"));
        assert!(!receipt.get("source_reopened").flag());
        assert_eq!(receipt.get("additional_source_bytes_read").number(), 0);
    }
    assert_eq!(json(&evidence_receipt).get("initial_original_offset"), selected.get("evidence_range").get("start"));
    assert_eq!(json(&target_receipt).get("source_sha256").text(), Sha256::digest(D).to_hex());
    f.search.clear_index(&f.atlas, 2, || false).unwrap();
    assert_eq!(f.search.imports_page(&f.atlas, 1, Direction::Dependencies, Some(b"a.ts"),
        0, 64, || false).err(), Some(Error::MissingImports));
    drop(f.search);
    assert_eq!(json(&evidence.copy_range(0, B.len() as u64, || false).unwrap()).get("original_hex").text(), hex(B));
    assert_eq!(json(&target.copy_range(0, D.len() as u64, || false).unwrap()).get("original_hex").text(), hex(D));
}
