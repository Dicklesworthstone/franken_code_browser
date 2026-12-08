#![forbid(unsafe_code)]
#![cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]

//! Saved documentation graph/path production regressions. Source is authored
//! in the code-first campaign; the independent verifier owns execution.
mod support;
#[path = "support/saved_desk.rs"] mod fixture;
use fixture::{Fixture, entry, owner};
use support::{Json, parse};
use fcb::search::snapshot::{SnapshotData, SnapshotEntry, SnapshotLimits};
use fcb_app::{EXIT_OK, EXIT_PARTIAL, host::{HostResponse,
    saved_repository::{SavedRepositorySession, relationships::{RelationshipDirection as Direction,
        RelationshipSide as Side, SavedRelationshipError as Error}}}};

fn json(response: &HostResponse) -> Json { parse(response.as_str().as_bytes()).unwrap() }
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }
fn ids(page: &Json) -> Vec<u64> { page.get("links").array().iter().map(|row| row.get("link_id").number()).collect() }
fn has(value: &Json, key: &str) -> bool {
    match value { Json::Object(fields) => fields.contains_key(key), _ => panic!("expected object") }
}
fn reads(saved: &mut SavedRepositorySession) -> (u64, u64) {
    let info = json(&saved.info(|| false).unwrap());
    (info.get("member_bytes_read").number(), info.get("member_read_calls").number())
}
fn prepare(saved: &mut SavedRepositorySession, generation: u64) -> Json {
    json(&saved.prepare_relationships(generation, 256, 1024 * 1024, || false).unwrap())
}
fn page(saved: &mut SavedRepositorySession, member: usize, direction: Direction, start: usize, limit: usize) -> Json {
    json(&saved.relationship_page(1, Some(member), direction, start, limit, || false).unwrap())
}
fn path(saved: &mut SavedRepositorySession, source: usize, target: usize, start: usize, limit: usize) -> Json {
    json(&saved.relationship_path(1, source, target, start, limit, || false).unwrap())
}
fn diamond() -> Fixture {
    Fixture::new(&[
        entry(b"a.md", b"[b](b.md) [c](c.md) [b again](b.md) [missing](absent.rs) [blocked](unavailable.rs) [external](https://example.invalid/) [escape](../outside.md)\n"),
        entry(b"b.md", b"[detail](d.md#detail)\n"), entry(b"c.md", b"[detail](d.md)\n"),
        entry(b"d.md", b"# Detail\n\n[b](b.md)\n"), entry(b"e.rs", b"isolated"),
        entry(b"f.md", b"[other](g.rs)\n"), entry(b"g.rs", b"unrelated captured source"),
        SnapshotEntry { path: b"unavailable.rs", observed_bytes: 41, data: SnapshotData::Unavailable("READ_DENIED") },
    ], true)
}

#[test]
fn transitive_docs_keep_parallel_evidence_reverse_depths_cycles_and_explicit_omissions() {
    let fixture = diamond();
    let mut saved = fixture.open(59410);
    let prepared = prepare(&mut saved, 1);
    assert!(prepared.get("relationships_complete").flag());
    assert_eq!(prepared.get("retained_links").number(), 11);
    let before = reads(&mut saved);
    let descendants = page(&mut saved, 0, Direction::Dependencies, 0, 128);
    assert_eq!(descendants.get("projection").text(), "markdown-document-links");
    assert_eq!(descendants.get("graph_projection").text(), "captured-document-links-v1");
    assert_eq!(descendants.get("evidence_precision").text(), "whole-captured-markdown-document");
    assert_eq!(descendants.get("graph_nodes").number(), 6);
    assert_eq!(descendants.get("graph_edges").number(), 6);
    assert_eq!(descendants.get("graph_omitted_links").number(), 4);
    assert_eq!(descendants.get("graph_reachable_files").number(), 3);
    assert!(!descendants.get("graph_has_cycle").flag(), "a downstream cycle does not place the selected root in it");
    assert_eq!(ids(&descendants), [1, 2, 3, 8, 9, 10]);
    assert_eq!(descendants.get("links").array().iter().map(|row| row.get("graph_depth").number()).collect::<Vec<_>>(),
        [0, 0, 0, 1, 1, 2]);
    for row in descendants.get("links").array() {
        let mut original = row.clone();
        if let Json::Object(fields) = &mut original { fields.remove("graph_depth"); }
        assert_eq!(original, prepared.get("links").array()[row.get("link_id").number() as usize - 1]);
        assert_eq!(row.get("resolution").text(), "captured");
    }
    let ancestors = page(&mut saved, 3, Direction::Dependents, 0, 128);
    assert_eq!(ids(&ancestors), [1, 2, 3, 8, 9, 10]);
    assert!(ancestors.get("graph_has_cycle").flag());
    assert_eq!(ancestors.get("links").array().iter().map(|row| row.get("graph_depth").number()).collect::<Vec<_>>(),
        [2, 2, 2, 1, 1, 0]);
    let cycle = page(&mut saved, 1, Direction::Cycle, 0, 128);
    assert_eq!(ids(&cycle), [8, 10]);
    assert_eq!(cycle.get("graph_reachable_files").number(), 1);
    assert!(cycle.get("graph_has_cycle").flag());
    assert_eq!(page(&mut saved, 0, Direction::Cycle, 0, 128).get("matching_links").number(), 0);
    let isolated = page(&mut saved, 4, Direction::Dependencies, 0, 128);
    assert_eq!(isolated.get("graph_nodes").number(), 7);
    assert_eq!(isolated.get("graph_reachable_files").number(), 0);
    assert!(isolated.get("links").array().is_empty());
    let middle = page(&mut saved, 0, Direction::Dependencies, 2, 2);
    assert_eq!(ids(&middle), [3, 8]);
    assert_eq!(middle.get("offset").number(), 2);
    assert_eq!(middle.get("limit").number(), 2);
    assert_eq!(middle.get("next_offset").number(), 4);
    let end = page(&mut saved, 0, Direction::Dependencies, 6, 2);
    assert!(end.get("links").array().is_empty());
    assert_eq!(end.get("next_offset"), &Json::Null);
    let direct = page(&mut saved, 7, Direction::Incoming, 0, 128);
    assert_eq!(ids(&direct), [5], "direct inventory still explains an unavailable target");
    assert!(!has(&direct, "graph_projection"));
    assert_eq!(reads(&mut saved), before);
}

fn utf16le(text: &str) -> Vec<u8> {
    let mut bytes = vec![0xff, 0xfe];
    bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    bytes
}

#[test]
fn shortest_path_ties_keep_first_occurrence_nonmonotonic_ids_utf16_and_independent_exact_readers() {
    let source = utf16le("# Start 🧭\r\n\r\n[b first](b.md) [a](a.md) [a again](a.md)\r\n");
    let code = b"first\r\nsecond\r\n";
    let fixture = Fixture::new(&[entry(b"a.md", b"[code](code.rs#L2)\n"),
        entry(b"b.md", b"[code](code.rs)\n"), entry(b"code.rs", code), entry(b"z.md", &source)], true);
    let mut saved = fixture.open(59420);
    let generation = 9_007_199_254_740_993;
    let prepared = prepare(&mut saved, generation);
    let before = reads(&mut saved);
    std::fs::rename(&fixture.path, fixture.root.join("original.fcbs")).unwrap();
    std::fs::write(&fixture.path, b"unrelated replacement archive pathname").unwrap();
    std::fs::write(fixture.root.join("code.rs"), b"unrelated live source").unwrap();
    let route = json(&saved.relationship_path(generation, 3, 2, 0, 128, || false).unwrap());
    assert_eq!(route.get("command").text(), "relationships-path");
    assert_eq!(route.get("relationship_generation").number(), generation);
    assert_eq!(route.get("direction").text(), "path");
    assert_eq!(route.get("path_policy").text(), "unit-hop-bfs-ascending-file-id-first-occurrence-v1");
    assert_eq!(route.get("graph_projection").text(), "captured-document-links-v1");
    assert_eq!(route.get("path_source_member").number(), 3);
    assert_eq!(route.get("path_source_file_id").number(), 4);
    assert_eq!(route.get("path_target_member").number(), 2);
    assert_eq!(route.get("path_target_file_id").number(), 3);
    assert_eq!(route.get("path_source_path").get("hex").text(), hex(b"z.md"));
    assert_eq!(route.get("path_target_path").get("hex").text(), hex(b"code.rs"));
    assert!(route.get("path_found").flag());
    assert_eq!(route.get("path_hops").number(), 2);
    assert_eq!(ids(&route), [4, 1], "lower member ID wins the tie and selects the first z-to-a occurrence");
    assert_eq!(route.get("links").array()[0], prepared.get("links").array()[3]);
    assert_eq!(route.get("links").array()[1], prepared.get("links").array()[0]);
    assert_eq!(route.get("links").array()[0].get("evidence_range").get("end").number(), source.len() as u64);
    assert!(!has(&route, "graph_reachable_files"));
    assert!(!has(&route, "graph_has_cycle"));
    assert!(!has(&route.get("links").array()[0], "graph_depth"));
    let first = json(&saved.relationship_path(generation, 3, 2, 0, 1, || false).unwrap());
    let second = json(&saved.relationship_path(generation, 3, 2, 1, 1, || false).unwrap());
    assert_eq!(ids(&first), [4]);
    assert_eq!(first.get("next_offset").number(), 1);
    assert_eq!(ids(&second), [1]);
    assert_eq!(second.get("offset").number(), 1);
    assert_eq!(second.get("next_offset"), &Json::Null);
    assert_eq!(reads(&mut saved), before);

    let (mut evidence, receipt) = saved.open_relationship_reader(owner(59421), generation, 4, Side::Evidence, || false).unwrap();
    let receipt = json(&receipt);
    assert_eq!(receipt.get("selection"), route.get("links").array()[0].get("evidence_range"));
    assert!(!receipt.get("live_source_reopened").flag());
    let (mut target, receipt) = saved.open_relationship_reader(owner(59422), generation, 1, Side::Target, || false).unwrap();
    let receipt = json(&receipt);
    assert_eq!(receipt.get("fragment_resolution").text(), "resolved-lines");
    assert_eq!(receipt.get("selection").get("start").number(), 7);
    assert_eq!(receipt.get("selection").get("end").number(), code.len() as u64);
    saved.clear_relationships(generation + 1, || false).unwrap();
    assert_eq!(saved.relationship_path(generation, 3, 2, 0, 128, || false).err(), Some(Error::MissingRelationships));
    drop(saved);
    assert_eq!(json(&evidence.copy_range(0, source.len() as u64, || false).unwrap()).get("original_hex").text(), hex(&source));
    assert_eq!(json(&target.copy_range(0, code.len() as u64, || false).unwrap()).get("original_hex").text(), hex(code));
}

#[test]
fn unavailable_endpoints_cannot_invent_zero_hop_capture_authority_and_self_links_are_real_cycles() {
    let fixture = Fixture::new(&[entry(b"a.md", b"# Here\n\n[self](#here) [blocked](b.md)\n"),
        SnapshotEntry { path: b"b.md", observed_bytes: 17, data: SnapshotData::Unavailable("READ_DENIED") },
        entry(b"c.rs", b"isolated")], true);
    let mut saved = fixture.open(59430);
    prepare(&mut saved, 1);
    let before = reads(&mut saved);
    for direction in [Direction::Dependencies, Direction::Dependents, Direction::Cycle] {
        assert_eq!(saved.relationship_page(1, Some(1), direction, 0, 128, || false).err(), Some(Error::TargetUnavailable));
    }
    for (source, target) in [(1, 1), (0, 1), (1, 0)] {
        assert_eq!(saved.relationship_path(1, source, target, 0, 128, || false).err(), Some(Error::TargetUnavailable));
    }
    let cycle = page(&mut saved, 0, Direction::Cycle, 0, 128);
    assert!(cycle.get("graph_has_cycle").flag());
    assert_eq!(cycle.get("graph_nodes").number(), 1);
    assert_eq!(cycle.get("graph_edges").number(), 1);
    assert_eq!(cycle.get("graph_reachable_files").number(), 0);
    assert_eq!(ids(&cycle), [1]);
    assert_eq!(cycle.get("links").array()[0].get("graph_depth").number(), 0);
    for member in [0, 2] {
        let same = path(&mut saved, member, member, 0, 128);
        assert!(same.get("path_found").flag());
        assert_eq!(same.get("path_hops").number(), 0);
        assert_eq!(same.get("matching_links").number(), 0);
        assert!(same.get("links").array().is_empty());
        assert_eq!(same.get("next_offset"), &Json::Null);
        assert!(!same.get("relationships_complete").flag());
    }
    let absent = path(&mut saved, 0, 2, 0, 128);
    assert!(!absent.get("path_found").flag());
    assert_eq!(absent.get("path_hops"), &Json::Null);
    assert_eq!(absent.get("graph_omitted_links").number(), 1);
    assert_eq!(absent.get("unavailable_markdown_members").number(), 1);
    assert_eq!(reads(&mut saved), before);
}

#[test]
fn extraction_limits_and_incomplete_membership_qualify_missing_paths_without_inventing_edges() {
    let first = b"[b](b.md) [missing](absent.rs)\n";
    let fixture = Fixture::new(&[entry(b"a.md", first), entry(b"b.md", b"[code](c.rs)\n"), entry(b"c.rs", b"code")], true);
    let mut saved = fixture.open(59440);
    saved.prepare_relationships(1, 256, first.len() as u64, || false).unwrap();
    let before = reads(&mut saved);
    let response = saved.relationship_path(1, 0, 2, 0, 128, || false).unwrap();
    assert_eq!(response.exit_code(), EXIT_PARTIAL);
    let limited = json(&response);
    assert!(!limited.get("path_found").flag());
    assert!(!limited.get("relationships_complete").flag());
    assert_eq!(limited.get("source_limited_members").number(), 1);
    assert_eq!(limited.get("graph_edges").number(), 1);
    assert_eq!(limited.get("graph_omitted_links").number(), 1);
    assert_eq!(page(&mut saved, 0, Direction::Dependencies, 0, 128).get("graph_reachable_files").number(), 1);
    assert_eq!(reads(&mut saved), before);
    saved.prepare_relationships(2, 1, 4096, || false).unwrap();
    let capped = json(&saved.relationship_path(2, 0, 2, 0, 128, || false).unwrap());
    assert!(!capped.get("path_found").flag());
    assert!(!capped.get("relationships_complete").flag());
    assert!(capped.get("truncated").flag());
    assert_eq!(capped.get("retained_links").number(), 1);
    assert_eq!(capped.get("links_seen").number(), 3);
    assert_eq!(capped.get("graph_omitted_links").number(), 0, "omitted projected targets are separate from unretained occurrences");
    saved.prepare_relationships(3, 256, 0, || false).unwrap();
    let empty = json(&saved.relationship_path(3, 0, 2, 0, 128, || false).unwrap());
    assert!(!empty.get("path_found").flag());
    assert_eq!(empty.get("source_limited_members").number(), 2);
    assert_eq!(empty.get("graph_edges").number(), 0);
    assert!(!empty.get("relationships_complete").flag());
    let partial = Fixture::new(&[entry(b"a.md", b""), entry(b"b.rs", b"captured")], false);
    let mut saved = partial.open(59441);
    prepare(&mut saved, 1);
    let absent = path(&mut saved, 0, 1, 0, 128);
    assert!(!absent.get("discovery_complete").flag());
    assert!(!absent.get("relationships_complete").flag());
    assert!(!absent.get("path_found").flag());
}

#[test]
fn canceled_graphs_paths_and_invalid_requests_keep_the_accepted_inventory_and_read_counters() {
    let fixture = diamond();
    let mut saved = fixture.open(59450);
    prepare(&mut saved, 1);
    let before = reads(&mut saved);
    let graph = page(&mut saved, 0, Direction::Dependencies, 0, 128);
    let route = path(&mut saved, 0, 3, 0, 128);
    for is_path in [false, true] {
        let mut polls = 0;
        if is_path { saved.relationship_path(1, 0, 3, 0, 128, || { polls += 1; false }).unwrap(); }
        else { saved.relationship_page(1, Some(0), Direction::Dependencies, 0, 128, || { polls += 1; false }).unwrap(); }
        assert!(polls > 12);
        for stop in [1, 4, polls / 2, polls] {
            let mut calls = 0;
            let error = if is_path {
                saved.relationship_path(1, 0, 3, 0, 128, || { calls += 1; calls == stop }).unwrap_err()
            } else {
                saved.relationship_page(1, Some(0), Direction::Dependencies, 0, 128,
                    || { calls += 1; calls == stop }).unwrap_err()
            };
            assert!(error.is_canceled());
            assert_eq!(calls, stop);
            assert_eq!(saved.relationship_generation(), Some(1));
        }
    }
    for (member, direction, start, limit) in [(None, Direction::Dependencies, 0, 128),
        (Some(8), Direction::Cycle, 0, 128), (Some(usize::MAX), Direction::Dependents, 0, 128),
        (Some(0), Direction::Dependencies, 7, 128), (Some(0), Direction::Dependencies, 0, 0),
        (Some(0), Direction::Dependencies, 0, 129)] {
        assert_eq!(saved.relationship_page(1, member, direction, start, limit, || false).err(), Some(Error::InvalidLimits));
    }
    for (source, target, start, limit) in [(8, 3, 0, 128), (0, 8, 0, 128), (usize::MAX, 3, 0, 128),
        (0, 3, 3, 128), (0, 0, 1, 128), (4, 0, 1, 128), (0, 3, 0, 0), (0, 3, 0, 129)] {
        assert_eq!(saved.relationship_path(1, source, target, start, limit, || false).err(), Some(Error::InvalidLimits));
    }
    assert_eq!(saved.relationship_path(2, 0, 3, 0, 128, || false).err(), Some(Error::StaleGeneration));
    assert_eq!(saved.relationship_page(2, Some(0), Direction::Cycle, 0, 128, || false).err(), Some(Error::StaleGeneration));
    assert_eq!(page(&mut saved, 0, Direction::Dependencies, 0, 128), graph);
    assert_eq!(path(&mut saved, 0, 3, 0, 128), route);
    assert_eq!(reads(&mut saved), before);

    prepare(&mut saved, 2);
    assert_eq!(saved.relationship_path(1, 0, 3, 0, 128, || false).err(), Some(Error::StaleGeneration));
    assert_eq!(saved.open_relationship_reader(owner(59451), 1, 1, Side::Evidence, || false).err(), Some(Error::StaleGeneration));
    saved.clear_relationships(3, || false).unwrap();
    assert_eq!(saved.relationship_page(2, Some(0), Direction::Cycle, 0, 128, || false).err(), Some(Error::MissingRelationships));
}

#[test]
fn long_raw_paths_shrink_graph_and_path_pages_without_dropping_or_reordering_evidence() {
    let parent = "p".repeat(16_000);
    let names: Vec<_> = (0..=130).map(|n| format!("{parent}/n{n:03}.md")).collect();
    let sources: Vec<_> = (0..=130).map(|n| if n == 130 { String::new() }
        else { format!("[next](n{:03}.md)\n", n + 1) }).collect();
    let entries: Vec<_> = names.iter().zip(&sources).map(|(name, source)| entry(name.as_bytes(), source.as_bytes())).collect();
    let limits = SnapshotLimits { max_path_bytes: 16_384, ..Default::default() };
    let fixture = Fixture::with_limits(&entries, true, limits);
    let mut saved = SavedRepositorySession::open(owner(59460), &fixture.path, limits, || false).unwrap();
    let prepared = saved.prepare_relationships(1, 256, 1024 * 1024, || false).unwrap();
    assert_eq!(prepared.exit_code(), EXIT_OK);
    assert_eq!(json(&prepared).get("retained_links").number(), 130);
    drop(prepared);
    let before = reads(&mut saved);
    for is_path in [false, true] {
        let mut start = 0usize;
        let mut all = Vec::new();
        let mut shrank = false;
        loop {
            let response = if is_path { saved.relationship_path(1, 0, 130, start, 128, || false).unwrap() }
                else { saved.relationship_page(1, Some(0), Direction::Dependencies, start, 128, || false).unwrap() };
            assert_eq!(response.exit_code(), EXIT_OK);
            assert!(response.as_str().len() <= fcb_app::output::MAX_RESPONSE_BYTES);
            let page = json(&response);
            assert_eq!(page.get("offset").number(), start as u64);
            assert_eq!(page.get("limit").number(), 128);
            assert_eq!(page.get("matching_links").number(), 130);
            let rows = ids(&page);
            assert!(!rows.is_empty());
            assert_eq!(rows[0], start as u64 + 1);
            assert_eq!(page.get("links").array()[0].get("source_path").get("hex").text(), hex(names[start].as_bytes()));
            all.extend_from_slice(&rows);
            if page.get("next_offset") == &Json::Null { break; }
            shrank |= rows.len() < 128;
            assert_eq!(page.get("next_offset").number(), (start + rows.len()) as u64);
            start = page.get("next_offset").number() as usize;
            assert!(start < 130);
        }
        assert!(shrank, "the byte bound must reduce a requested 128-row page for these full raw paths");
        assert_eq!(all, (1..=130).collect::<Vec<u64>>());
    }
    assert_eq!(reads(&mut saved), before);
}
