//! Shortest explanations retain original evidence even when path order runs
//! backward through occurrence IDs. Routes never authorize live-file reads.
use super::*;

const START: &[u8] = b"import './b';\nimport './c';\n";
const MIDDLE: &[u8] = b"import './a';\nimport './a';\n";
const LEAF: &[u8] = b"export const answer = 1;\n";

fn fixture() -> Fixture {
    Fixture::new(&[("a.ts", LEAF), ("b.ts", MIDDLE),
        ("c.ts", b"import './a';\n"), ("z.ts", START)])
}
fn route(f: &mut Fixture, source: &[u8], target: &[u8], start: usize, limit: usize) -> Json {
    json(&f.search.imports_path(&f.atlas, 1, source, target, start, limit, || false).unwrap())
}

#[test]
fn shortest_live_paths_order_exact_statements_and_choose_first_parallel_evidence() {
    let mut f = fixture(); f.build(1);
    let all = f.prepare(1, 1);
    let path = route(&mut f, b"z.ts", b"a.ts", 0, 64);
    coverage(&path);
    assert_eq!(path.get("command").text(), "imports-path");
    assert_eq!(path.get("direction").text(), "path");
    assert_eq!(path.get("path_policy").text(), fcb::search::imports::graph::IMPORT_PATH_POLICY);
    assert!(path.get("path_found").flag());
    assert_eq!(path.get("path_hops").number(), 2);
    assert_eq!(path.get("matching_links").number(), 2);
    assert_eq!(path.get("graph_nodes").number(), 4);
    assert_eq!(path.get("graph_edges").number(), 4);
    assert_eq!(path.get("graph_omitted_links").number(), 0);
    assert_eq!(path.get("path_source_path").get("hex").text(), hex(b"z.ts"));
    assert_eq!(path.get("path_target_path").get("hex").text(), hex(b"a.ts"));
    let expected = [link(&all, b"z.ts", "./b"), link(&all, b"b.ts", "./a")];
    assert!(expected[0].get("link_id").number() > expected[1].get("link_id").number());
    assert_eq!(&path.get("links").array()[0], expected[0]);
    assert_eq!(&path.get("links").array()[1], expected[1]);
    assert_eq!(range(path.get("links").array()[1].get("evidence_range"), MIDDLE), b"import './a';");
    assert_eq!(path.get("links").array()[1].get("evidence_range").get("start").number(), 0);
    let first = route(&mut f, b"z.ts", b"a.ts", 0, 1);
    assert_eq!(first.get("links").array(), &[expected[0].clone()]);
    assert_eq!(first.get("next_offset").number(), 1);
    let last = route(&mut f, b"z.ts", b"a.ts", 1, 1);
    assert_eq!(last.get("links").array(), &[expected[1].clone()]);
    assert_eq!(last.get("next_offset"), &Json::Null);
    let end = route(&mut f, b"z.ts", b"a.ts", 2, 64);
    assert!(end.get("links").array().is_empty() && end.get("path_found").flag());
    assert_eq!(end.get("path_hops").number(), 2);

    let same = route(&mut f, b"z.ts", b"z.ts", 0, 64);
    assert!(same.get("path_found").flag());
    assert_eq!(same.get("path_hops").number(), 0);
    assert!(same.get("links").array().is_empty());
    let absent = route(&mut f, b"a.ts", b"z.ts", 0, 64);
    assert!(!absent.get("path_found").flag());
    assert_eq!(absent.get("path_hops"), &Json::Null);
    assert_eq!(absent.get("matching_links").number(), 0);
}

#[test]
fn live_path_readers_keep_exact_sources_after_mutation_and_retirement() {
    let mut f = fixture(); f.build(1); f.prepare(1, 1);
    let path = route(&mut f, b"z.ts", b"a.ts", 0, 64);
    let selected = &path.get("links").array()[1];
    fs::write(f.root.join("b.ts"), b"import './different';\n").unwrap();
    fs::write(f.root.join("a.ts"), b"export const changed = 2;\n").unwrap();
    assert_eq!(route(&mut f, b"z.ts", b"a.ts", 0, 64), path);
    let (mut evidence, evidence_receipt) = f.search.open_import_reader(&f.atlas, owner(74501), 1,
        selected.get("link_id").number(), Side::Evidence, || false).unwrap();
    let (mut target, target_receipt) = f.search.open_import_reader(&f.atlas, owner(74502), 1,
        selected.get("link_id").number(), Side::Target, || false).unwrap();
    for receipt in [&evidence_receipt, &target_receipt] {
        assert_eq!(json(receipt).get("relationship"), selected);
        assert!(!json(receipt).get("source_reopened").flag());
        assert_eq!(json(receipt).get("additional_source_bytes_read").number(), 0);
    }
    f.search.clear_index(&f.atlas, 2, || false).unwrap();
    drop(f.search);
    assert_eq!(json(&evidence.copy_range(0, MIDDLE.len() as u64, || false).unwrap()).get("original_hex").text(), hex(MIDDLE));
    assert_eq!(json(&target.copy_range(0, LEAF.len() as u64, || false).unwrap()).get("original_hex").text(), hex(LEAF));
}

#[test]
fn live_path_pages_remain_ordered_and_bounded_on_a_long_reverse_id_chain() {
    let entries: Vec<(String, Vec<u8>)> = (0..=70).map(|index| {
        (format!("n{index:03}.ts"), if index == 0 { LEAF.to_vec() }
            else { format!("import './n{:03}';\n", index - 1).into_bytes() })
    }).collect();
    let borrowed: Vec<_> = entries.iter().map(|(name, bytes)| (name.as_str(), bytes.as_slice())).collect();
    let mut f = Fixture::new(&borrowed); f.build(1); f.prepare(1, 1);
    let first = route(&mut f, b"n070.ts", b"n000.ts", 0, 64);
    assert_eq!(first.get("path_hops").number(), 70);
    assert_eq!(first.get("links").array().len(), 64);
    assert_eq!(first.get("next_offset").number(), 64);
    assert!(ids(&first).windows(2).all(|ids| ids[0] > ids[1]));
    let last = route(&mut f, b"n070.ts", b"n000.ts", 64, 64);
    assert_eq!(last.get("links").array().len(), 6);
    assert_eq!(last.get("next_offset"), &Json::Null);
    assert_eq!(first.get("links").array().last().unwrap().get("target_file_id"),
        last.get("links").array()[0].get("source_file_id"));
    assert_eq!(last.get("links").array().last().unwrap().get("target_path").get("hex").text(), hex(b"n000.ts"));
    let end = route(&mut f, b"n070.ts", b"n000.ts", 70, 128);
    assert!(end.get("links").array().is_empty() && end.get("path_found").flag());
    assert_eq!(end.get("path_hops").number(), 70);
}

#[test]
fn live_path_cancellation_stale_endpoints_and_partial_inventory_keep_accepted_evidence() {
    let mut f = fixture(); f.build(1); f.prepare(1, 1); f.begin(2, 1, 64, 4096);
    assert_eq!(f.search.imports_path(&f.atlas, 2, b"z.ts", b"a.ts", 0, 64, || false).err(),
        Some(Error::InvalidLimits));
    let mut polls = 0;
    let accepted = json(&f.search.imports_path(&f.atlas, 1, b"z.ts", b"a.ts", 0, 64,
        || { polls += 1; false }).unwrap());
    for cancel_at in [1, 3, polls / 2, polls] {
        let mut calls = 0;
        assert_eq!(f.search.imports_path(&f.atlas, 1, b"z.ts", b"a.ts", 0, 64,
            || { calls += 1; calls == cancel_at }).err(), Some(Error::Canceled));
        assert_eq!(calls, cancel_at);
        assert_eq!(f.search.import_generation(), Some(1));
        assert_eq!(f.search.pending_import_generation(), Some(2));
        assert_eq!(route(&mut f, b"z.ts", b"a.ts", 0, 64), accepted);
    }
    for (start, limit) in [(0, 0), (0, 129), (3, 64)] {
        assert_eq!(f.search.imports_path(&f.atlas, 1, b"z.ts", b"a.ts", start, limit, || false).err(),
            Some(Error::InvalidLimits));
    }
    assert_eq!(f.search.imports_path(&f.atlas, 1, b"z.ts", b"absent.ts", 0, 64, || false).err(),
        Some(Error::MissingImportPath));
    assert_eq!(f.search.imports_path(&f.atlas, 1, b"", b"a.ts", 0, 64, || false).err(), Some(Error::InvalidScope));
    assert_eq!(f.search.imports_path(&f.atlas, 1, b"z.ts", b"a\0.ts", 0, 64, || false).err(), Some(Error::InvalidScope));
    f.finish(2);
    assert!(f.search.imports_path(&f.atlas, 1, b"z.ts", b"a.ts", 0, 64, || false).is_err());
    f.begin(3, 1, 1, MAX_ATLAS_IMPORT_PARSE_BYTES); f.finish(3);
    let partial = f.search.imports_path(&f.atlas, 3, b"z.ts", b"a.ts", 0, 64, || false).unwrap();
    assert_eq!(partial.exit_code(), EXIT_PARTIAL);
    let partial = json(&partial);
    assert!(partial.get("truncated").flag() && !partial.get("relationships_complete").flag());
    assert!(!partial.get("path_found").flag());
    assert_eq!(partial.get("path_hops"), &Json::Null);
    assert_eq!(partial.get("retained_links").number(), 1);
    assert_eq!(partial.get("source_bytes_read").number(), 0);
}

#[test]
fn live_path_omissions_do_not_create_routes_through_uncaptured_targets() {
    let mut f = Fixture::new(&[("a.ts", LEAF), ("z.ts", b"import './a';\nimport './hidden.js';\nimport 'external';\n"),
        ("hidden.js", b"import './a';\n")]);
    f.search.prepare_index_scoped(&f.atlas, 1,
        AtlasSearchScope::from_csv(Some("ts"), None).unwrap(), index_options(), || false).unwrap();
    f.prepare(1, 1);
    let found = route(&mut f, b"z.ts", b"a.ts", 0, 64);
    assert!(found.get("path_found").flag());
    assert_eq!(found.get("graph_omitted_links").number(), 2);
    assert!(!found.get("relationships_complete").flag());
    let missing = route(&mut f, b"z.ts", b"hidden.js", 0, 64);
    assert!(!missing.get("path_found").flag());
    assert_eq!(missing.get("path_hops"), &Json::Null);
    assert_eq!(missing.get("graph_omitted_links").number(), 2);
    assert_eq!(missing.get("read_calls").number(), 0);
}
