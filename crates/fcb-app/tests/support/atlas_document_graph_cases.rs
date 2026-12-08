//! Production captured Markdown -> bounded graph -> exact reader scenarios.
use super::*;

const A: &[u8] = b"[b](b.md) [again](b.md) [c](c.md)\n";
const B: &[u8] = b"[d](d.md)\n";
const D: &[u8] = b"[b](b.md)\n";
fn fixture() -> Fixture {
    Fixture::new(&[("a.md", A), ("b.md", B), ("c.md", B), ("d.md", D),
        ("isolated.md", b"# Isolated\n"), ("self.md", b"[self](self.md)\n")])
}
fn link<'a>(page: &'a Json, path: &[u8], destination: &str) -> &'a Json {
    page.get("links").array().iter().find(|row| row.get("source_path").get("hex").text() == hex(path)
        && row.get("destination").text() == destination).unwrap()
}
fn depths(page: &Json) -> Vec<u64> {
    page.get("links").array().iter().map(|r| r.get("graph_depth").number()).collect()
}
fn route(f: &mut Fixture, generation: u64, source: &[u8], target: &[u8], start: usize, limit: usize) -> Json {
    json(&f.search.relationships_path(&f.atlas, generation, source, target, start, limit, || false).unwrap())
}

#[test]
fn document_graph_reachability_reverse_and_cycles_preserve_original_occurrences() {
    let mut f = fixture(); f.build(1); let all = f.prepare(1, 1);
    let descendants = f.page(1, Direction::Dependencies, Some(b"a.md"), 0, 64);
    coverage(&descendants);
    assert_eq!(descendants.get("graph_projection").text(), "captured-document-links-v1");
    assert_eq!(descendants.get("matching_links").number(), 6);
    assert_eq!(descendants.get("graph_edges").number(), 6);
    assert_eq!(descendants.get("graph_nodes").number(), 5);
    assert_eq!(descendants.get("graph_reachable_files").number(), 3);
    assert!(!descendants.get("graph_has_cycle").flag());
    assert_eq!(depths(&descendants), [0, 0, 0, 1, 1, 2]);
    let duplicate = &descendants.get("links").array()[..2];
    assert_ne!(duplicate[0].get("link_id"), duplicate[1].get("link_id"));
    assert_ne!(duplicate[0].get("source_link_id"), duplicate[1].get("source_link_id"));
    for row in duplicate { whole(row.get("evidence_range"), A); }
    let ancestors = f.page(1, Direction::Dependents, Some(b"d.md"), 0, 64);
    assert_eq!(ids(&ancestors), ids(&descendants));
    assert_eq!(depths(&ancestors), [2, 2, 2, 1, 1, 0]);
    let cycle = f.page(1, Direction::Cycle, Some(b"b.md"), 0, 64);
    assert_eq!(ids(&cycle), [link(&all, b"b.md", "d.md").get("link_id").number(),
        link(&all, b"d.md", "b.md").get("link_id").number()]);
    assert_eq!(cycle.get("graph_reachable_files").number(), 1);
    assert_eq!(depths(&cycle), [0, 1]);
    assert!(cycle.get("graph_has_cycle").flag());
    let isolated = f.page(1, Direction::Cycle, Some(b"isolated.md"), 0, 64);
    assert_eq!(isolated.get("matching_links").number(), 0);
    assert!(!isolated.get("graph_has_cycle").flag());
    let self_cycle = f.page(1, Direction::Cycle, Some(b"self.md"), 0, 64);
    assert!(self_cycle.get("graph_has_cycle").flag());
    assert_eq!(self_cycle.get("matching_links").number(), 1);
    assert_eq!(self_cycle.get("graph_reachable_files").number(), 0);
    let slice = f.page(1, Direction::Dependencies, Some(b"a.md"), 2, 2);
    assert_eq!(ids(&slice), ids(&descendants)[2..4]);
    assert_eq!(slice.get("next_offset").number(), 4);
}

#[test]
fn document_paths_choose_shortest_deterministic_whole_document_evidence() {
    let mut f = fixture(); f.build(1); let all = f.prepare(1, 1);
    let path = route(&mut f, 1, b"a.md", b"d.md", 0, 1);
    coverage(&path);
    assert_eq!(path.get("command").text(), "links-path");
    assert_eq!(path.get("path_hops").number(), 2);
    assert!(path.get("path_found").flag());
    assert_eq!(path.get("path_policy").text(), "unit-hop-bfs-ascending-file-id-first-occurrence-v1");
    assert_eq!(path.get("links").array(), &[link(&all, b"a.md", "b.md").clone()]);
    assert_eq!(path.get("next_offset").number(), 1);
    let last = route(&mut f, 1, b"a.md", b"d.md", 1, 1);
    assert_eq!(last.get("links").array(), &[link(&all, b"b.md", "d.md").clone()]);
    assert_eq!(last.get("next_offset"), &Json::Null);
    let zero = route(&mut f, 1, b"isolated.md", b"isolated.md", 0, 64);
    assert!(zero.get("path_found").flag()); assert_eq!(zero.get("path_hops").number(), 0);
    let absent = route(&mut f, 1, b"d.md", b"a.md", 0, 64);
    assert!(!absent.get("path_found").flag()); assert_eq!(absent.get("path_hops"), &Json::Null);
}

#[test]
fn long_document_chains_page_by_hop_while_occurrence_ids_run_backwards() {
    let entries: Vec<_> = (0..=70).map(|n| (format!("n{n:03}.md"), if n == 0 { b"# Leaf\n".to_vec() }
        else { format!("[next](n{:03}.md)\n", n - 1).into_bytes() })).collect();
    let borrowed: Vec<_> = entries.iter().map(|(name, data)| (name.as_str(), data.as_slice())).collect();
    let mut f = Fixture::new(&borrowed); f.build(1); f.prepare(1, 1);
    let first = route(&mut f, 1, b"n070.md", b"n000.md", 0, 64);
    assert_eq!(first.get("path_hops").number(), 70);
    assert_eq!(first.get("links").array().len(), 64);
    assert!(ids(&first).windows(2).all(|pair| pair[0] > pair[1]));
    let last = route(&mut f, 1, b"n070.md", b"n000.md", 64, 64);
    assert_eq!(last.get("links").array().len(), 6);
    assert_eq!(first.get("links").array().last().unwrap().get("target_file_id"),
        last.get("links").array()[0].get("source_file_id"));
    assert_eq!(last.get("next_offset"), &Json::Null);
}

#[test]
fn omitted_targets_and_limited_document_inventories_remain_explicit() {
    let mut f = Fixture::new(&[("a.md", b"[b](b.md) [hidden](hidden.md) [missing](absent.md) [remote](https://example.invalid)\n"),
        ("b.md", b"# B\n"), ("hidden.md", b"[a](a.md)\n")]);
    let scope = AtlasSearchScope::from_csv(None, Some("a.md,b.md")).unwrap();
    f.search.prepare_index_scoped(&f.atlas, 1, scope, index_options(), || false).unwrap();
    f.prepare(1, 1);
    let graph = f.page(1, Direction::Dependencies, Some(b"a.md"), 0, 64);
    assert_eq!(graph.get("graph_omitted_links").number(), 3);
    assert_eq!(graph.get("graph_edges").number(), 1);
    assert_eq!(graph.get("graph_reachable_files").number(), 1);
    assert!(!graph.get("relationships_complete").flag());
    assert_eq!(graph.get("outside_capture_scope_markdown_files").number(), 1);
    for (source, target) in [(b"a.md".as_slice(), b"hidden.md".as_slice()),
        (b"hidden.md".as_slice(), b"a.md".as_slice()), (b"hidden.md".as_slice(), b"hidden.md".as_slice())] {
        assert_eq!(f.search.relationships_path(&f.atlas, 1, source, target, 0, 64, || false).err(),
            Some(Error::RelationshipTargetUnavailable));
    }
    for direction in [Direction::Dependencies, Direction::Dependents, Direction::Cycle] {
        assert_eq!(f.search.relationships_page(&f.atlas, 1, direction, Some(b"hidden.md"), 0, 64, || false).err(),
            Some(Error::RelationshipTargetUnavailable));
    }
    let direct = f.page(1, Direction::Incoming, Some(b"hidden.md"), 0, 64);
    assert_eq!(direct.get("matching_links").number(), 1);
    assert_eq!(direct.get("links").array()[0].get("resolution").text(), "outside-capture-scope");
    f.begin(2, 1, 1, MAX_ATLAS_RELATIONSHIP_PARSE_BYTES); f.finish(2);
    let capped = f.page(2, Direction::Dependencies, Some(b"a.md"), 0, 64);
    assert!(capped.get("truncated").flag());
    assert!(!capped.get("relationships_complete").flag());
    assert_eq!(capped.get("retained_links").number(), 1);
}

#[test]
fn document_graph_cancellation_stale_queries_and_reader_lifetimes_keep_exact_captures() {
    let mut f = fixture(); f.build(1); f.prepare(1, 1); f.begin(2, 1, 64, 4096);
    assert_eq!(f.search.relationships_path(&f.atlas, 2, b"a.md", b"d.md", 0, 64, || false).err(), Some(Error::InvalidLimits));
    assert_eq!(f.search.relationships_page(&f.atlas, 2, Direction::Cycle, Some(b"b.md"), 0, 64, || false).err(), Some(Error::InvalidLimits));
    let mut polls = 0;
    let accepted = json(&f.search.relationships_path(&f.atlas, 1, b"a.md", b"d.md", 0, 64,
        || { polls += 1; false }).unwrap());
    for at in [1, 3, polls / 2, polls] {
        let mut seen = 0;
        assert_eq!(f.search.relationships_path(&f.atlas, 1, b"a.md", b"d.md", 0, 64,
            || { seen += 1; seen == at }).err(), Some(Error::Canceled));
        assert_eq!(f.search.relationship_generation(), Some(1));
        assert_eq!(f.search.pending_relationship_generation(), Some(2));
        assert_eq!(route(&mut f, 1, b"a.md", b"d.md", 0, 64), accepted);
    }
    let mut graph_polls = 0;
    let graph = json(&f.search.relationships_page(&f.atlas, 1, Direction::Dependencies, Some(b"a.md"), 0, 64,
        || { graph_polls += 1; false }).unwrap());
    for at in [1, graph_polls / 2, graph_polls] {
        let mut seen = 0;
        assert_eq!(f.search.relationships_page(&f.atlas, 1, Direction::Dependencies, Some(b"a.md"), 0, 64,
            || { seen += 1; seen == at }).err(), Some(Error::Canceled));
        assert_eq!(f.page(1, Direction::Dependencies, Some(b"a.md"), 0, 64), graph);
    }
    for (start, limit) in [(0, 0), (0, 129), (3, 64)] {
        assert_eq!(f.search.relationships_path(&f.atlas, 1, b"a.md", b"d.md", start, limit, || false).err(), Some(Error::InvalidLimits));
    }
    assert_eq!(f.search.relationships_path(&f.atlas, 1, b"a.md", b"missing.md", 0, 64, || false).err(), Some(Error::MissingRelationshipPath));
    let selected = accepted.get("links").array()[1].get("link_id").number();
    fs::write(f.root.join("b.md"), b"changed").unwrap(); fs::write(f.root.join("d.md"), b"changed").unwrap();
    let (evidence, _) = f.search.open_relationship_reader(&f.atlas, owner(74601), 1, selected, Side::Evidence, || false).unwrap();
    let (target, _) = f.search.open_relationship_reader(&f.atlas, owner(74602), 1, selected, Side::Target, || false).unwrap();
    f.search.clear_index(&f.atlas, 2, || false).unwrap();
    assert!(f.search.open_relationship_reader(&f.atlas, owner(74603), 1, selected, Side::Target, || false).is_err());
    drop(f.search);
    assert_eq!(evidence.capture().bytes(), B); assert_eq!(target.capture().bytes(), D);
}

#[test]
fn utf16_document_paths_retain_original_witnesses_and_full_width_query_identity() {
    for big_endian in [true, false] {
        let encode = |text: &str| -> Vec<u8> {
            std::iter::once(0xfeff).chain(text.encode_utf16()).flat_map(|unit|
                if big_endian { unit.to_be_bytes() } else { unit.to_le_bytes() }).collect()
        };
        let a = encode("# 😀\r\n[b](b.md)\n");
        let b = encode("# 🦀\r\n[leaf](leaf.rs#L2)\n");
        let leaf = encode("first\r\nsecond\n");
        let mut f = Fixture::new(&[("a.md", &a), ("b.md", &b), ("leaf.rs", &leaf)]);
        f.build(1);
        let generation = (1u64 << 53) + 1;
        f.prepare(generation, 1);
        let path = route(&mut f, generation, b"a.md", b"leaf.rs", 0, 64);
        assert_eq!(path.get("relationship_generation").number(), generation);
        assert_eq!(path.get("path_hops").number(), 2);
        whole(path.get("links").array()[0].get("evidence_range"), &a);
        whole(path.get("links").array()[1].get("evidence_range"), &b);
        let selected = path.get("links").array()[1].get("link_id").number();
        fs::write(f.root.join("leaf.rs"), b"replaced").unwrap();
        let (reader, response) = f.search.open_relationship_reader(&f.atlas, owner(74701),
            generation, selected, Side::Target, || false).unwrap();
        assert_eq!(reader.capture().bytes(), leaf);
        assert_eq!(json(&response).get("fragment_status").text(), "resolved-lines");
        assert_eq!(json(&response).get("initial_original_offset").number(), encode("first\r\n").len() as u64);
        assert_eq!(path.get("source_bytes_read").number(), 0);
    }
}
