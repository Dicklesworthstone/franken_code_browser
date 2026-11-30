#![forbid(unsafe_code)]
#![cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]

//! Transitive saved-import navigation uses accepted capture proofs, preserves
//! occurrence identity and never rereads archive members while filtering.
mod support;
#[path = "support/saved_desk.rs"] mod fixture;
use fixture::{Fixture, entry, owner};
use support::{Json, parse};
use fcb::search::snapshot::{SnapshotData, SnapshotEntry};
use fcb_app::{EXIT_PARTIAL, host::{HostResponse, saved_repository::{SavedRepositorySession,
    imports::{SavedImportDirection as Direction, SavedImportSide as Side}}}};

fn json(response: &HostResponse) -> Json { parse(response.as_str().as_bytes()).unwrap() }
fn page(saved: &mut SavedRepositorySession, member: usize, direction: Direction, start: usize, limit: usize) -> Json {
    json(&saved.import_page(1, Some(member), direction, start, limit, || false).unwrap())
}
fn ids(page: &Json) -> Vec<u64> { page.get("links").array().iter().map(|link| link.get("link_id").number()).collect() }
fn reads(saved: &mut SavedRepositorySession) -> (u64, u64) {
    let info = json(&saved.info(|| false).unwrap());
    (info.get("member_bytes_read").number(), info.get("member_read_calls").number())
}
fn cyclic_fixture() -> Fixture {
    Fixture::new(&[
        entry(b"a.js", b"import './b';\nimport './b';\nimport './c';\n"),
        entry(b"b.js", b"import './d';\n"), entry(b"c.js", b"import './d';\n"),
        entry(b"d.js", b"import './b';\n"), entry(b"z.js", b"export const isolated = 1;\n"),
    ], true)
}

#[test]
fn saved_diamonds_reverse_reachability_and_selected_cycles_keep_all_original_occurrences() {
    let fixture = cyclic_fixture();
    let mut saved = fixture.open(59110);
    let prepared = json(&saved.prepare_imports(1, 64, 4096, || false).unwrap());
    assert!(prepared.get("imports_complete").flag());
    let before = reads(&mut saved);
    let dependencies = page(&mut saved, 0, Direction::Dependencies, 0, 64);
    assert_eq!(dependencies.get("direction").text(), "dependencies");
    assert_eq!(dependencies.get("graph_projection").text(), "captured-import-candidates-v1");
    assert_eq!(dependencies.get("graph_nodes").number(), 4);
    assert_eq!(dependencies.get("graph_edges").number(), 5);
    assert_eq!(dependencies.get("graph_omitted_links").number(), 0);
    assert_eq!(dependencies.get("graph_reachable_files").number(), 3);
    assert!(!dependencies.get("graph_has_cycle").flag(), "a downstream cycle does not place the root in that cycle");
    assert_eq!(ids(&dependencies), vec![1, 2, 3, 4, 5, 6]);
    assert_eq!(dependencies.get("links").array().iter().map(|row| row.get("graph_depth").number()).collect::<Vec<_>>(),
        vec![0, 0, 0, 1, 1, 2]);
    let dependents = page(&mut saved, 3, Direction::Dependents, 0, 64);
    assert_eq!(ids(&dependents), vec![1, 2, 3, 4, 5, 6]);
    assert_eq!(dependents.get("graph_reachable_files").number(), 3);
    assert!(dependents.get("graph_has_cycle").flag());
    assert_eq!(dependents.get("links").array().iter().map(|row| row.get("graph_depth").number()).collect::<Vec<_>>(),
        vec![2, 2, 2, 1, 1, 0]);
    let cycle = page(&mut saved, 1, Direction::Cycle, 0, 64);
    assert_eq!(ids(&cycle), vec![4, 6]);
    assert!(cycle.get("graph_has_cycle").flag());
    assert_eq!(page(&mut saved, 0, Direction::Cycle, 0, 64).get("matching_links").number(), 0);
    let isolated = page(&mut saved, 4, Direction::Dependencies, 0, 64);
    assert_eq!(isolated.get("matching_links").number(), 0);
    assert_eq!(isolated.get("graph_nodes").number(), 5);
    assert_eq!(isolated.get("graph_reachable_files").number(), 0);
    assert_eq!(reads(&mut saved), before);

    let middle = page(&mut saved, 0, Direction::Dependencies, 2, 2);
    assert_eq!(ids(&middle), vec![3, 4]);
    assert_eq!(middle.get("next_offset").number(), 4);
    let selected = &cycle.get("links").array()[1];
    let (mut reader, receipt) = saved.open_import_reader(owner(59111), 1,
        selected.get("link_id").number(), Side::Evidence, || false).unwrap();
    assert_eq!(json(&receipt).get("selection"), selected.get("evidence_range"));
    assert!(!json(&receipt).get("live_source_reopened").flag());
    saved.clear_imports(2, || false).unwrap(); drop(saved);
    std::fs::rename(&fixture.path, fixture.root.join("moved.fcbs")).unwrap();
    let copied = json(&reader.copy_range(0, reader.capture().bytes().len() as u64, || false).unwrap());
    let expected: String = b"import './b';\n".iter().map(|byte| format!("{byte:02x}")).collect();
    assert_eq!(copied.get("original_hex").text(), expected);
}

#[test]
fn unavailable_and_unresolved_destinations_remain_explicit_omissions_not_transitive_edges() {
    let fixture = Fixture::new(&[entry(b"a.js", b"import './blocked';\nimport './missing';\nimport 'external';\n"),
        SnapshotEntry { path: b"blocked.js", observed_bytes: 64, data: SnapshotData::Unavailable("READ_DENIED") }], true);
    let mut saved = fixture.open(59120);
    saved.prepare_imports(1, 64, 4096, || false).unwrap();
    let before = reads(&mut saved);
    let direct = page(&mut saved, 0, Direction::Outgoing, 0, 64);
    assert_eq!(direct.get("matching_links").number(), 3);
    for direction in [Direction::Dependencies, Direction::Dependents, Direction::Cycle] {
        let projected = saved.import_page(1, Some(0), direction, 0, 64, || false).unwrap();
        assert_eq!(projected.exit_code(), EXIT_PARTIAL);
        let projected = json(&projected);
        assert!(!projected.get("imports_complete").flag());
        assert_eq!(projected.get("graph_omitted_links").number(), 3);
        assert_eq!(projected.get("graph_edges").number(), 0);
        assert_eq!(projected.get("graph_nodes").number(), 1);
        assert_eq!(projected.get("graph_reachable_files").number(), 0);
        assert_eq!(projected.get("matching_links").number(), 0);
    }
    assert_eq!(reads(&mut saved), before);
}

#[test]
fn graph_cancellation_invalid_pages_and_stale_generations_preserve_the_accepted_inventory() {
    let fixture = cyclic_fixture();
    let mut saved = fixture.open(59130);
    saved.prepare_imports(1, 64, 4096, || false).unwrap();
    let accepted = page(&mut saved, 0, Direction::Dependencies, 0, 64);
    let before = reads(&mut saved);
    let mut checkpoints = 0;
    saved.import_page(1, Some(0), Direction::Dependencies, 0, 64,
        || { checkpoints += 1; false }).unwrap();
    assert!(checkpoints > 12);
    for stop in [4, checkpoints / 2, checkpoints - 1] {
        let mut checks = 0;
        let error = saved.import_page(1, Some(0), Direction::Dependencies, 0, 64,
            || { checks += 1; checks == stop }).unwrap_err();
        assert!(error.is_canceled());
        assert_eq!(saved.import_generation(), Some(1));
    }
    assert!(saved.import_page(1, None, Direction::Dependencies, 0, 64, || false).is_err());
    assert!(saved.import_page(1, Some(5), Direction::Cycle, 0, 64, || false).is_err());
    assert!(saved.import_page(1, Some(0), Direction::Dependencies, 7, 64, || false).is_err());
    assert!(saved.import_page(2, Some(0), Direction::Dependencies, 0, 64, || false).is_err());
    assert_eq!(saved.import_generation(), Some(1));
    assert_eq!(page(&mut saved, 0, Direction::Dependencies, 0, 64), accepted);
    assert_eq!(reads(&mut saved), before);
}

#[test]
fn a_saved_self_import_is_a_real_one_file_candidate_cycle() {
    let source = b"import './a';\n";
    let fixture = Fixture::new(&[entry(b"a.js", source)], true);
    let mut saved = fixture.open(59150);
    saved.prepare_imports(1, 64, 4096, || false).unwrap();
    let cycle = page(&mut saved, 0, Direction::Cycle, 0, 64);
    assert!(cycle.get("graph_has_cycle").flag());
    assert_eq!(cycle.get("graph_nodes").number(), 1);
    assert_eq!(cycle.get("graph_edges").number(), 1);
    assert_eq!(cycle.get("graph_reachable_files").number(), 0);
    assert_eq!(ids(&cycle), vec![1]);
    let row = &cycle.get("links").array()[0];
    assert_eq!(row.get("graph_depth").number(), 0);
    assert_eq!(row.get("source_file_id"), row.get("target_file_id"));
    let (_, receipt) = saved.open_import_reader(owner(59151), 1, 1, Side::Target, || false).unwrap();
    assert_eq!(json(&receipt).get("source_bytes").number(), source.len() as u64);
}

#[test]
fn truncated_source_coverage_cannot_turn_a_retained_dependency_prefix_into_complete_impact() {
    let first = b"import './b';\n";
    let fixture = Fixture::new(&[entry(b"a.js", first), entry(b"b.js", b"import './c';\n"),
        entry(b"c.js", b"export const leaf = 1;\n")], true);
    let mut saved = fixture.open(59140);
    saved.prepare_imports(1, 64, first.len() as u64, || false).unwrap();
    let dependencies = page(&mut saved, 0, Direction::Dependencies, 0, 64);
    assert!(!dependencies.get("imports_complete").flag());
    assert_eq!(dependencies.get("source_limited_members").number(), 2);
    assert_eq!(dependencies.get("graph_reachable_files").number(), 1);
    assert_eq!(dependencies.get("graph_edges").number(), 1);
    assert_eq!(dependencies.get("graph_omitted_links").number(), 0);
    assert_eq!(dependencies.get("matching_links").number(), 1);
}

const PATH_START: &[u8] = b"// retained start\nimport './b';\nimport './a';\nimport './a';\n";
const PATH_END: &[u8] = b"import './z';\n";

fn path_fixture() -> Fixture {
    Fixture::new(&[entry(b"a.js", b"import './c';\n"), entry(b"b.js", b"import './c';\n"),
        entry(b"c.js", PATH_END), entry(b"z.js", PATH_START), entry(b"zz-isolated.js", b"")], true)
}
fn path_page(saved: &mut SavedRepositorySession, source: usize, target: usize, start: usize, limit: usize) -> Json {
    json(&saved.import_path(1, source, target, start, limit, || false).unwrap())
}
fn contains_field(value: &Json, key: &str) -> bool {
    match value { Json::Object(fields) => fields.contains_key(key), _ => panic!("expected object") }
}

#[test]
fn saved_shortest_paths_keep_hop_order_first_occurrence_and_exact_paging_without_reads() {
    let fixture = path_fixture();
    let mut saved = fixture.open(59210);
    let prepared = json(&saved.prepare_imports(1, 64, 4096, || false).unwrap());
    assert!(prepared.get("imports_complete").flag());
    let before = reads(&mut saved);
    // Preserve the opened archive identity even after its pathname changes.
    std::fs::rename(&fixture.path, fixture.root.join("moved.fcbs")).unwrap();
    std::fs::write(fixture.root.join("z.js"), b"unrelated live source").unwrap();
    let path = path_page(&mut saved, 3, 2, 0, 64);
    assert_eq!(path.get("command").text(), "imports-path");
    assert_eq!(path.get("direction").text(), "path");
    assert_eq!(path.get("path_policy").text(), "unit-hop-bfs-ascending-file-id-first-occurrence-v1");
    assert_eq!(path.get("graph_projection").text(), "captured-import-candidates-v1");
    assert_eq!(path.get("graph_nodes").number(), 4);
    assert_eq!(path.get("graph_edges").number(), 5);
    assert_eq!(path.get("graph_omitted_links").number(), 0);
    assert_eq!(path.get("path_source_member").number(), 3);
    assert_eq!(path.get("path_target_member").number(), 2);
    assert_eq!(path.get("path_source_file_id").number(), 4);
    assert_eq!(path.get("path_target_file_id").number(), 3);
    assert_eq!(path.get("path_source_path").get("hex").text(), "7a2e6a73");
    assert_eq!(path.get("path_target_path").get("hex").text(), "632e6a73");
    assert!(path.get("path_found").flag());
    assert_eq!(path.get("path_hops").number(), 2);
    assert_eq!(path.get("matching_links").number(), 2);
    // z imports b first, but the equal-cost route through lower file ID a wins.
    // The first z->a occurrence is ID 5; the second is ID 6.
    assert_eq!(ids(&path), [5, 1]);
    assert_eq!(&path.get("links").array()[0], &prepared.get("links").array()[4]);
    assert_eq!(&path.get("links").array()[1], &prepared.get("links").array()[0]);
    assert!(!contains_field(&path, "graph_reachable_files"));
    assert!(!contains_field(&path, "graph_has_cycle"));
    for row in path.get("links").array() { assert!(!contains_field(row, "graph_depth")); }

    let first = path_page(&mut saved, 3, 2, 0, 1);
    let second = path_page(&mut saved, 3, 2, 1, 1);
    assert_eq!(ids(&first), [5]);
    assert_eq!(first.get("next_offset").number(), 1);
    assert_eq!(ids(&second), [1]);
    assert_eq!(second.get("offset").number(), 1);
    assert_eq!(second.get("next_offset"), &Json::Null);
    let end = path_page(&mut saved, 3, 2, 2, 64);
    assert!(end.get("links").array().is_empty());
    assert_eq!(end.get("matching_links").number(), 2);
    assert_eq!(end.get("next_offset"), &Json::Null);
    let cycle_route = path_page(&mut saved, 2, 0, 0, 64);
    assert_eq!(ids(&cycle_route), [3, 5]);
    for same in [2, 4] {
        let zero = path_page(&mut saved, same, same, 0, 64);
        assert!(zero.get("path_found").flag());
        assert_eq!(zero.get("path_hops").number(), 0);
        assert_eq!(zero.get("matching_links").number(), 0);
        assert!(zero.get("links").array().is_empty());
        assert_eq!(zero.get("next_offset"), &Json::Null);
    }
    for (source, target) in [(3, 4), (4, 2)] {
        let absent = path_page(&mut saved, source, target, 0, 64);
        assert!(!absent.get("path_found").flag());
        assert_eq!(absent.get("path_hops"), &Json::Null);
        assert_eq!(absent.get("matching_links").number(), 0);
        assert!(absent.get("links").array().is_empty());
    }
    assert_eq!(reads(&mut saved), before);
    assert_eq!(saved.import_generation(), Some(1));
    assert_eq!(saved.last_import_attempt(), 1);
}

#[test]
fn saved_path_absence_remains_qualified_by_unavailable_targets_and_partial_extraction() {
    let source = b"import './b';\nimport './blocked';\nimport './missing';\nimport 'external';\n";
    let fixture = Fixture::new(&[entry(b"a.js", source), entry(b"b.js", b"import './c';\n"),
        SnapshotEntry { path: b"blocked.js", observed_bytes: 42, data: SnapshotData::Unavailable("READ_DENIED") },
        entry(b"c.js", b"")], true);
    let mut saved = fixture.open(59220);
    saved.prepare_imports(1, 64, 4096, || false).unwrap();
    let before = reads(&mut saved);
    let response = saved.import_path(1, 0, 3, 0, 64, || false).unwrap();
    assert_eq!(response.exit_code(), EXIT_PARTIAL);
    let path = json(&response);
    assert!(!path.get("imports_complete").flag());
    assert_eq!(path.get("unavailable_source_members").number(), 1);
    assert_eq!(path.get("graph_omitted_links").number(), 3);
    assert_eq!(path.get("graph_edges").number(), 2);
    assert_eq!(ids(&path), [1, 5]);
    let blocked = path_page(&mut saved, 0, 2, 0, 64);
    assert!(!blocked.get("path_found").flag());
    assert_eq!(blocked.get("path_hops"), &Json::Null);
    assert_eq!(blocked.get("graph_omitted_links").number(), 3);
    assert!(!blocked.get("imports_complete").flag());
    assert_eq!(reads(&mut saved), before);

    saved.prepare_imports(2, 64, source.len() as u64, || false).unwrap();
    let before = reads(&mut saved);
    let limited = json(&saved.import_path(2, 0, 3, 0, 64, || false).unwrap());
    assert!(!limited.get("path_found").flag());
    assert!(!limited.get("imports_complete").flag());
    assert_eq!(limited.get("source_limited_members").number(), 1);
    assert_eq!(limited.get("graph_edges").number(), 1);
    assert_eq!(limited.get("graph_omitted_links").number(), 3);
    assert!(json(&saved.import_path(2, 0, 1, 0, 64, || false).unwrap()).get("path_found").flag());
    assert_eq!(reads(&mut saved), before);

    saved.prepare_imports(3, 1, 4096, || false).unwrap();
    let before = reads(&mut saved);
    let capped = json(&saved.import_path(3, 0, 3, 0, 64, || false).unwrap());
    assert!(!capped.get("path_found").flag());
    assert!(!capped.get("imports_complete").flag());
    assert!(capped.get("truncated").flag());
    assert_eq!(capped.get("links_seen").number(), 5);
    assert_eq!(capped.get("retained_links").number(), 1);
    assert_eq!(capped.get("graph_omitted_links").number(), 0);
    assert_eq!(reads(&mut saved), before);
}

#[test]
fn invalid_and_canceled_saved_path_queries_preserve_inventory_and_attempt_identity() {
    let fixture = path_fixture();
    let mut saved = fixture.open(59230);
    saved.prepare_imports(1, 64, 4096, || false).unwrap();
    let before = reads(&mut saved);
    let mut polls = 0;
    let response = saved.import_path(1, 3, 2, 0, 64, || { polls += 1; false }).unwrap();
    let accepted = json(&response);
    assert!(polls > 12);
    for stop in [1, 4, polls / 2, polls] {
        let mut calls = 0;
        let error = saved.import_path(1, 3, 2, 0, 64,
            || { calls += 1; calls == stop }).unwrap_err();
        assert!(error.is_canceled());
        assert_eq!(calls, stop);
        assert_eq!(saved.import_generation(), Some(1));
        assert_eq!(saved.last_import_attempt(), 1);
        assert_eq!(path_page(&mut saved, 3, 2, 0, 64), accepted);
    }
    for (source, target, start, limit) in [(5, 2, 0, 64), (3, 5, 0, 64),
        (usize::MAX, 2, 0, 64), (3, 2, 3, 64), (3, 3, 1, 64),
        (3, 4, 1, 64), (3, 2, 0, 0), (3, 2, 0, 129)] {
        assert_eq!(saved.import_path(1, source, target, start, limit, || false).err(),
            Some(fcb_app::host::saved_repository::imports::SavedImportError::InvalidLimits));
    }
    assert_eq!(saved.import_path(2, 3, 2, 0, 64, || false).err(),
        Some(fcb_app::host::saved_repository::imports::SavedImportError::StaleGeneration));
    assert_eq!(saved.import_generation(), Some(1));
    assert_eq!(saved.last_import_attempt(), 1);
    assert_eq!(reads(&mut saved), before);
    assert_eq!(path_page(&mut saved, 3, 2, 0, 64), accepted);
    saved.clear_imports(2, || false).unwrap();
    assert_eq!(saved.import_path(1, 3, 2, 0, 64, || false).err(),
        Some(fcb_app::host::saved_repository::imports::SavedImportError::MissingImports));
}

#[test]
fn saved_path_occurrences_reuse_exact_evidence_and_terminal_target_reader_actions() {
    let fixture = path_fixture();
    let mut saved = fixture.open(59240);
    saved.prepare_imports(1, 64, 4096, || false).unwrap();
    let path = path_page(&mut saved, 3, 2, 0, 64);
    let rows = path.get("links").array();
    let selected = &rows[0];
    let range = selected.get("evidence_range");
    let start = range.get("start").number();
    let end = range.get("end").number();
    let statement = b"import './a';";
    assert_eq!(start as usize, PATH_START.windows(statement.len()).position(|window| window == statement).unwrap());
    assert_eq!(&PATH_START[start as usize..end as usize], statement);
    std::fs::rename(&fixture.path, fixture.root.join("moved.fcbs")).unwrap();
    std::fs::write(fixture.root.join("z.js"), b"different live source").unwrap();
    let (mut evidence, receipt) = saved.open_import_reader(owner(59241), 1,
        selected.get("link_id").number(), Side::Evidence, || false).unwrap();
    assert_eq!(json(&receipt).get("relationship"), selected);
    assert_eq!(json(&receipt).get("selection"), range);
    assert!(!json(&receipt).get("live_source_reopened").flag());
    let (mut target, receipt) = saved.open_import_reader(owner(59242), 1,
        rows[1].get("link_id").number(), Side::Target, || false).unwrap();
    assert_eq!(json(&receipt).get("path").get("hex").text(), "632e6a73");
    assert_eq!(json(&receipt).get("relationship"), &rows[1]);
    saved.clear_imports(2, || false).unwrap();
    drop(saved);
    let expected: String = statement.iter().map(|byte| format!("{byte:02x}")).collect();
    assert_eq!(json(&evidence.copy_range(start, end, || false).unwrap()).get("original_hex").text(), expected);
    let expected: String = PATH_END.iter().map(|byte| format!("{byte:02x}")).collect();
    assert_eq!(json(&target.copy_range(0, PATH_END.len() as u64, || false).unwrap()).get("original_hex").text(), expected);
}
