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
