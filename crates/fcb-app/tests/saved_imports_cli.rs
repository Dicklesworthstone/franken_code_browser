#![forbid(unsafe_code)]
#![cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]

mod support;
#[path = "support/saved_desk.rs"] mod fixture;
use fixture::{Fixture, entry};
use support::{Json, parse};
use std::{ffi::OsString, fs};
use fcb::search::snapshot::{SnapshotData, SnapshotEntry};
use fcb_app::{run, EXIT_OK, EXIT_ERROR, EXIT_PARTIAL};

const STATEMENT: &[u8] = b"from .helper import run as main";
const SOURCE: &[u8] = b"# saved\nfrom .helper import run as main\n";
const TARGET: &[u8] = b"def run():\n    return 7\n";
fn invoke(script: &str) -> (u8, Vec<Json>) {
    let args = [OsString::from("desk"), OsString::from("--stdio")];
    let mut input = script.as_bytes(); let mut out = Vec::new(); let mut error = Vec::new();
    let exit = run(&args, &mut input, &mut out, &mut error, || false);
    assert!(error.is_empty(), "{}", String::from_utf8_lossy(&error));
    let rows = out.split(|b| *b == b'\n').filter(|row| !row.is_empty())
        .map(|row| parse(row).unwrap()).collect();
    (exit, rows)
}
fn result(row: &Json) -> &Json { row.get("result") }
fn error(row: &Json) -> &str { row.get("error").get("code").text() }
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }

#[test]
fn saved_import_graph_commands_follow_multiple_hops_and_keep_selected_cycle_scope() {
    let f = Fixture::new(&[entry(b"a.js", b"import './b';\n"), entry(b"b.js", b"import './c';\n"),
        entry(b"c.js", b"import './b';\n")], true);
    let script = format!(
        "0\tsaved-open\t{}\n\
         0\tsaved-imports-build\t1\t9\t64\t4096\n\
         0\tsaved-import-dependencies\t1\t9\t0\t0\t64\n\
         0\tsaved-import-dependents\t1\t9\t2\t0\t64\n\
         0\tsaved-import-cycle\t1\t9\t1\t0\t64\n\
         0\tsaved-import-cycle\t1\t9\t0\t0\t64\n\
         0\tquit\n", f.path.display());
    let (exit, rows) = invoke(&script);
    assert_eq!(exit, EXIT_OK); assert_eq!(rows.len(), 7);
    assert_eq!(result(&rows[2]).get("direction").text(), "dependencies");
    assert_eq!(result(&rows[2]).get("matching_links").number(), 3);
    assert_eq!(result(&rows[2]).get("graph_reachable_files").number(), 2);
    assert_eq!(result(&rows[3]).get("direction").text(), "dependents");
    assert_eq!(result(&rows[3]).get("matching_links").number(), 3);
    let cycle = result(&rows[4]);
    assert_eq!(cycle.get("direction").text(), "cycle");
    assert!(cycle.get("graph_has_cycle").flag());
    assert_eq!(cycle.get("links").array().iter().map(|row| row.get("link_id").number()).collect::<Vec<_>>(), vec![2, 3]);
    assert_eq!(result(&rows[5]).get("matching_links").number(), 0);
    assert!(!result(&rows[5]).get("graph_has_cycle").flag());
    for row in &rows[2..6] {
        assert_eq!(row.get("accepted_revision").number(), 0);
        assert_eq!(row.get("saved_import_generation").number(), 9);
        assert_eq!(result(row).get("graph_projection").text(), "captured-import-candidates-v1");
    }
}

#[test]
fn saved_import_browsing_enters_annotations_and_restorable_desk_without_live_source_files() {
    let f = Fixture::new(&[entry(b"pkg/helper.py", TARGET), entry(b"pkg/main.py", SOURCE)], true);
    let checkpoint = f.root.join("import-notes.fcbk");
    let script = format!(
        "0\tsaved-open\t{}\n\
         0\tsaved-imports-build\t1\t7\t64\t4096\n\
         0\tsaved-imports-from\t1\t7\t1\t0\t64\n\
         0\tsaved-importers\t1\t7\t0\t0\t64\n\
         0\tsaved-import-source\t1\t7\t1\n\
         5\tcopy\t1\n\
         5\tannotate\t1\tWhy this import exists\tRetain the exact archived statement\n\
         7\tpin\t1\n\
         8\tsaved-import-target\t1\t7\t1\n\
         9\tread\t2\t0\t64\t4\n\
         9\tsaved-close\t1\n\
         9\trecall\t1\n\
         12\tcopy\t1\n\
         12\tsave\t{}\t1024\n\
         12\tquit\n", f.path.display(), checkpoint.display());
    let (exit, rows) = invoke(&script);
    assert_eq!(exit, EXIT_OK); assert_eq!(rows.len(), 15);
    assert_eq!(rows[1].get("saved_import_generation").number(), 7);
    assert_eq!(rows[1].get("last_saved_import_attempt").number(), 7);
    assert_eq!(rows[1].get("accepted_revision").number(), 0);
    assert_eq!(result(&rows[2]).get("direction").text(), "outgoing");
    assert_eq!(result(&rows[3]).get("direction").text(), "incoming");
    assert_eq!(result(&rows[2]).get("links"), result(&rows[3]).get("links"));
    assert_eq!(result(&rows[4]).get("selection_namespace").text(), "saved-import");
    assert_eq!(result(&rows[4]).get("import_generation").number(), 7);
    assert_eq!(result(&rows[4]).get("import_side").text(), "evidence");
    assert_eq!(result(&rows[4]).get("selection").get("start").number(), 8);
    assert_eq!(result(&rows[5]).get("original_hex").text(), hex(STATEMENT));
    assert_eq!(result(&rows[8]).get("import_side").text(), "target");
    assert_eq!(result(&rows[8]).get("selection"), &Json::Null);
    assert_eq!(result(&rows[9]).get("text").text(), std::str::from_utf8(TARGET).unwrap());
    assert_eq!(rows[10].get("saved_import_generation"), &Json::Null);
    assert_eq!(rows[10].get("last_saved_import_attempt"), &Json::Null);
    assert_eq!(result(&rows[12]).get("original_hex").text(), hex(STATEMENT));
    assert!(!f.root.join("pkg/main.py").exists() && !f.root.join("pkg/helper.py").exists());
    fs::rename(&f.path, f.root.join("retired.fcbs")).unwrap();

    let (exit, restored) = invoke(&format!("0\trestore\t{}\n1\trecall\t1\n2\tcopy\t1\n2\tquit\n",
        checkpoint.display()));
    assert_eq!(exit, EXIT_OK);
    assert_eq!(result(&restored[2]).get("original_hex").text(), hex(STATEMENT));
    assert_eq!(result(&restored[3]).get("bookmarks").array()[0].get("body").text(),
        "Retain the exact archived statement");
    assert_eq!(result(&restored[3]).get("initial_source_bytes_read").number(), 0);
    assert_eq!(restored[3].get("saved_token"), &Json::Null);
    assert_eq!(restored[3].get("saved_import_generation"), &Json::Null);
}

#[test]
fn failed_import_builds_and_clears_preserve_generation_without_aliasing_text_docs_or_archive_tokens() {
    let f = Fixture::new(&[entry(b"pkg/helper.py", TARGET), entry(b"pkg/main.py", SOURCE)], true);
    let script = format!(
        "0\tsaved-open\t{}\n\
         0\tsaved-imports-build\t1\t5\t64\t4096\n\
         0\tsaved-find\t1\t5\t10\tmain\n\
         0\tsaved-links-build\t1\t5\t64\t4096\n\
         0\tsaved-imports-build\t1\t6\t0\t4096\n\
         0\tsaved-imports-page\t1\t5\t0\t64\n\
         0\tsaved-imports-clear\t1\t6\n\
         0\tsaved-imports-clear\t1\t7\n\
         0\tsaved-imports-page\t1\t5\t0\t64\n\
         0\tsaved-imports-build\t1\t8\t64\t4096\n\
         0\tsaved-open\t{}\n\
         0\tsaved-imports-page\t1\t8\t0\t64\n\
         0\tsaved-imports-build\t11\t1\t64\t4096\n\
         0\tquit\n", f.path.display(), f.path.display());
    let (exit, rows) = invoke(&script);
    assert_eq!(exit, EXIT_ERROR); assert_eq!(rows.len(), 14);
    assert_eq!(error(&rows[4]), "SAVED_IMPORT_INVALID_LIMITS");
    assert_eq!(rows[4].get("saved_import_generation").number(), 5);
    assert_eq!(rows[4].get("last_saved_import_attempt").number(), 6);
    assert_eq!(rows[4].get("saved_query_generation").number(), 5);
    assert_eq!(rows[4].get("saved_relationship_generation").number(), 5);
    assert_eq!(result(&rows[5]).get("links").array().len(), 1);
    assert_eq!(error(&rows[6]), "SAVED_IMPORT_STALE_GENERATION");
    assert_eq!(rows[7].get("saved_import_generation"), &Json::Null);
    assert_eq!(rows[7].get("last_saved_import_attempt").number(), 7);
    assert_eq!(rows[7].get("saved_query_generation").number(), 5);
    assert_eq!(rows[7].get("saved_relationship_generation").number(), 5);
    assert_eq!(error(&rows[8]), "SAVED_IMPORT_NOT_PREPARED");
    assert_eq!(error(&rows[11]), "DESK_STALE_SAVED_REPOSITORY");
    assert_eq!(rows[12].get("saved_import_generation").number(), 1);
    assert_eq!(rows[12].get("last_saved_import_attempt").number(), 1);
    assert_eq!(rows[12].get("saved_query_generation"), &Json::Null);
    assert_eq!(rows[12].get("saved_relationship_generation"), &Json::Null);
    assert_eq!(rows[13].get("accepted_revision").number(), 0);
}

#[test]
fn partial_import_coverage_and_refused_targets_still_allow_exact_source_evidence() {
    let raw = b"from .blocked import Tool\nimport os\n";
    let f = Fixture::new(&[
        SnapshotEntry { path: b"pkg/blocked.py", observed_bytes: 99, data: SnapshotData::Unavailable("READ_DENIED") },
        entry(b"pkg/main.py", raw),
    ], true);
    let script = format!(
        "0\tsaved-open\t{}\n\
         0\tsaved-imports-build\t1\t1\t64\t0\n\
         0\tsaved-imports-build\t1\t2\t64\t4096\n\
         0\tsaved-importers\t1\t2\t0\t0\t64\n\
         0\tsaved-import-target\t1\t2\t1\n\
         0\tsaved-import-source\t1\t2\t1\n\
         6\tcopy\t1\n\
         6\tsaved-import-target\t1\t2\t2\n\
         6\tquit\n", f.path.display());
    let (exit, rows) = invoke(&script);
    assert_eq!(exit, EXIT_ERROR);
    assert_eq!(rows[1].get("exit_code").number(), EXIT_PARTIAL as u64);
    assert_eq!(result(&rows[1]).get("source_limited_members").number(), 1);
    assert_eq!(result(&rows[1]).get("retained_links").number(), 0);
    assert!(!result(&rows[2]).get("imports_complete").flag());
    assert_eq!(result(&rows[2]).get("unavailable_source_members").number(), 1);
    assert_eq!(result(&rows[3]).get("links").array()[0].get("resolution").text(), "unavailable");
    assert_eq!(error(&rows[4]), "SAVED_IMPORT_TARGET_UNAVAILABLE");
    assert_eq!(rows[4].get("accepted_revision").number(), 0);
    assert_eq!(result(&rows[6]).get("original_hex").text(), hex(b"from .blocked import Tool"));
    assert_eq!(error(&rows[7]), "SAVED_IMPORT_TARGET_UNRESOLVED");
    assert_eq!(rows[7].get("accepted_revision").number(), 6);
    assert_eq!(rows[8].get("saved_import_generation").number(), 2);
}


#[test]
fn saved_literal_loads_are_navigable_and_copy_exact_call_evidence_through_stdio() {
    let source = b"const first = require('./child');\nconst later = () => import('./child');\n";
    let target = b"module.exports = 7;\n";
    let f = Fixture::new(&[entry(b"src/child.cjs", target), entry(b"src/main.cjs", source)], true);
    let script = format!(
        "0\tsaved-open\t{}\n\
         0\tsaved-imports-build\t1\t1\t64\t4096\n\
         0\tsaved-importers\t1\t1\t0\t0\t64\n\
         0\tsaved-import-source\t1\t1\t1\n\
         4\tcopy\t1\n\
         4\tsaved-import-source\t1\t1\t2\n\
         6\tcopy\t2\n\
         6\tsaved-import-target\t1\t1\t2\n\
         8\tread\t3\t0\t64\t4\n\
         8\tsaved-close\t1\n\
         8\tcopy\t1\n\
         8\tquit\n", f.path.display());
    let (exit, rows) = invoke(&script);
    assert_eq!(exit, EXIT_OK); assert_eq!(rows.len(), 12);
    let links = result(&rows[2]).get("links").array();
    assert_eq!(links.len(), 2);
    assert_eq!(links[0].get("lexical_import_kind").text(), "javascript-require");
    assert_eq!(links[1].get("lexical_import_kind").text(), "javascript-dynamic-import");
    assert!(!result(&rows[1]).get("compiler_resolved").flag());
    assert_eq!(result(&rows[4]).get("original_hex").text(), hex(b"require('./child')"));
    assert_eq!(result(&rows[6]).get("original_hex").text(), hex(b"import('./child')"));
    assert_eq!(result(&rows[8]).get("text").text(), std::str::from_utf8(target).unwrap());
    assert_eq!(result(&rows[10]).get("original_hex").text(), hex(b"require('./child')"));
    assert!(!f.root.join("src/main.cjs").exists() && !f.root.join("src/child.cjs").exists());
}


#[test]
fn large_saved_imports_enter_desk_and_copy_exact_evidence_after_archive_close() {
    let prefix = "# retained import source \u{1f980}\r\n".repeat(6000);
    let statement = "from .helper import run as main";
    for encoding in 0..3 {
        let encode = |text: &str, bom: bool| -> Vec<u8> {
            if encoding == 0 {
                let mut bytes = if bom { vec![0xef, 0xbb, 0xbf] } else { Vec::new() };
                bytes.extend_from_slice(text.as_bytes()); return bytes;
            }
            let mut bytes = if !bom { Vec::new() } else if encoding == 1 { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
            for unit in text.encode_utf16() {
                bytes.extend_from_slice(&if encoding == 1 { unit.to_le_bytes() } else { unit.to_be_bytes() });
            }
            bytes
        };
        let source = encode(&format!("{prefix}{statement}\r\n"), true);
        assert!(source.len() > 128 * 1024);
        let f = Fixture::new(&[entry(b"pkg/helper.py", TARGET), entry(b"pkg/main.py", &source)], true);
        let script = format!(
            "0\tsaved-open\t{}\n\
             0\tsaved-imports-build\t1\t1\t64\t1048576\n\
             0\tsaved-importers\t1\t1\t0\t0\t64\n\
             0\tsaved-import-source\t1\t1\t1\n\
             4\tcopy\t1\n\
             4\tsaved-import-target\t1\t1\t1\n\
             6\tread\t2\t0\t64\t4\n\
             6\tsaved-close\t1\n\
             6\tcopy\t1\n\
             6\tquit\n", f.path.display());
        let (exit, rows) = invoke(&script);
        assert_eq!(exit, EXIT_OK); assert_eq!(rows.len(), 10);
        assert!(result(&rows[1]).get("imports_complete").flag());
        assert_eq!(result(&rows[1]).get("max_member_source_bytes").number(), 1024 * 1024);
        assert_eq!(result(&rows[2]).get("matching_links").number(), 1);
        assert_eq!(result(&rows[3]).get("selection").get("start").number(),
            encode(&prefix, true).len() as u64);
        let expected = hex(&encode(statement, false));
        assert_eq!(result(&rows[4]).get("original_hex").text(), expected);
        assert_eq!(result(&rows[6]).get("text").text(), std::str::from_utf8(TARGET).unwrap());
        assert_eq!(result(&rows[8]).get("original_hex").text(), expected);
        assert_eq!(rows[8].get("saved_import_generation"), &Json::Null);
        assert!(!f.root.join("pkg/main.py").exists() && !f.root.join("pkg/helper.py").exists());
    }
}

#[test]
fn inline_rust_imports_open_exact_utf16_evidence_and_offline_desk_targets_through_stdio() {
    let prefix = "// \u{1f980} retained source\r\nmod outer {\r\npub mod child;\r\n";
    let statement = "use self::child::Thing;";
    let target = b"pub struct Thing;\n";
    for big in [false, true] {
        let encode = |text: &str, bom: bool| {
            let mut bytes = if !bom { Vec::new() } else if big { vec![0xfe, 0xff] } else { vec![0xff, 0xfe] };
            for unit in text.encode_utf16() {
                bytes.extend_from_slice(&if big { unit.to_be_bytes() } else { unit.to_le_bytes() });
            }
            bytes
        };
        let source = encode(&format!("{prefix}{statement}\r\n}}\r\n"), true);
        let f = Fixture::new(&[
            entry(b"src/\xff/lib.rs", &source), entry(b"src/\xff/outer/child.rs", target),
        ], true);
        let script = format!(
            "0\tsaved-open\t{}\n\
             0\tsaved-imports-build\t1\t9\t64\t4096\n\
             0\tsaved-imports-page\t1\t9\t0\t64\n\
             0\tsaved-importers\t1\t9\t1\t0\t64\n\
             0\tsaved-import-source\t1\t9\t2\n\
             5\tcopy\t1\n\
             5\tsaved-import-target\t1\t9\t2\n\
             7\tread\t2\t0\t128\t4\n\
             7\tsaved-close\t1\n\
             7\tcopy\t1\n\
             7\tread\t2\t0\t128\t4\n\
             7\tquit\n", f.path.display());
        let (exit, rows) = invoke(&script);
        assert_eq!(exit, EXIT_OK); assert_eq!(rows.len(), 12);
        let page = result(&rows[2]); let links = page.get("links").array();
        assert!(page.get("imports_complete").flag());
        assert!(!page.get("compiler_resolved").flag()); assert!(!page.get("semantic_complete").flag());
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].get("lexical_import_kind").text(), "rust-module");
        assert_eq!(links[0].get("destination").text(), "child");
        let imported = &links[1];
        assert_eq!(imported.get("lexical_import_kind").text(), "rust-use");
        assert_eq!(imported.get("destination").text(), "self::child::Thing");
        assert_eq!(imported.get("resolution").text(), "captured");
        assert_eq!(imported.get("resolution_basis").text(), "rust-use-module-prefix-candidate");
        for link in links {
            assert_eq!(link.get("target_member").number(), 1);
            assert_eq!(link.get("target_path").get("hex").text(), hex(b"src/\xff/outer/child.rs"));
        }
        assert_eq!(result(&rows[3]).get("links").array(), links);
        let selected = result(&rows[4]).get("selection");
        assert_eq!(selected.get("start").number(), encode(prefix, true).len() as u64);
        assert_eq!(selected.get("end").number() - selected.get("start").number(), encode(statement, false).len() as u64);
        assert_eq!(selected, imported.get("evidence_range"));
        assert_eq!(result(&rows[5]).get("original_hex").text(), hex(&encode(statement, false)));
        assert_eq!(result(&rows[6]).get("selection"), &Json::Null);
        assert_eq!(result(&rows[7]).get("text").text(), std::str::from_utf8(target).unwrap());
        assert_eq!(rows[8].get("saved_import_generation"), &Json::Null);
        assert_eq!(result(&rows[9]).get("original_hex").text(), hex(&encode(statement, false)));
        assert_eq!(result(&rows[10]).get("text").text(), std::str::from_utf8(target).unwrap());
        assert_eq!(rows[11].get("accepted_revision").number(), 7);
        assert!(!f.root.join("src").exists(), "navigation must use saved captures, not live source files");
    }
}


#[test]
fn saved_path_commands_page_in_hop_order_and_reuse_exact_offline_reader_actions() {
    let source = b"// retained start\nimport './b';\nimport './a';\nimport './a';\n";
    let target = b"import './z';\n";
    let f = Fixture::new(&[
        entry(b"a.js", b"import './c';\n"), entry(b"b.js", b"import './c';\n"),
        entry(b"c.js", target), entry(b"z.js", source), entry(b"zz-isolated.js", b""),
    ], true);
    let script = format!(
        "0\tsaved-open\t{}\n\
         0\tsaved-imports-build\t1\t9\t64\t4096\n\
         0\tsaved-info\t1\n\
         0\tsaved-import-path\t1\t9\t3\t2\t0\t1\n\
         0\tsaved-import-path\t1\t9\t3\t2\t1\t1\n\
         0\tsaved-import-path\t1\t9\t3\t3\t0\t64\n\
         0\tsaved-import-path\t1\t9\t4\t2\t0\t64\n\
         0\tsaved-info\t1\n\
         0\tsaved-import-source\t1\t9\t5\n\
         9\tcopy\t1\n\
         9\tsaved-import-target\t1\t9\t1\n\
         11\tread\t2\t0\t64\t4\n\
         11\tsaved-close\t1\n\
         11\tcopy\t1\n\
         11\tquit\n", f.path.display());
    let (exit, rows) = invoke(&script);
    assert_eq!(exit, EXIT_OK); assert_eq!(rows.len(), 15);
    let first = result(&rows[3]); let second = result(&rows[4]);
    assert_eq!(first.get("command").text(), "imports-path");
    assert_eq!(first.get("direction").text(), "path");
    assert_eq!(first.get("path_policy").text(), "unit-hop-bfs-ascending-file-id-first-occurrence-v1");
    assert!(first.get("path_found").flag());
    assert_eq!(first.get("path_hops").number(), 2);
    assert_eq!(first.get("path_source_member").number(), 3);
    assert_eq!(first.get("path_target_member").number(), 2);
    assert_eq!(first.get("links").array().len(), 1);
    assert_eq!(first.get("links").array()[0].get("link_id").number(), 5);
    assert_eq!(first.get("next_offset").number(), 1);
    assert_eq!(second.get("links").array().len(), 1);
    assert_eq!(second.get("links").array()[0].get("link_id").number(), 1);
    assert_eq!(second.get("next_offset"), &Json::Null);
    assert_eq!(second.get("offset").number(), 1);
    assert_eq!(second.get("matching_links").number(), 2);
    let same = result(&rows[5]);
    assert!(same.get("path_found").flag());
    assert_eq!(same.get("path_hops").number(), 0);
    assert!(same.get("links").array().is_empty());
    let absent = result(&rows[6]);
    assert!(!absent.get("path_found").flag());
    assert_eq!(absent.get("path_hops"), &Json::Null);
    assert!(absent.get("links").array().is_empty());
    for row in &rows[2..8] {
        assert_eq!(row.get("accepted_revision").number(), 0);
        assert_eq!(row.get("saved_import_generation").number(), 9);
        assert_eq!(row.get("last_saved_import_attempt").number(), 9);
    }
    for key in ["member_bytes_read", "member_read_calls"] {
        assert_eq!(result(&rows[2]).get(key), result(&rows[7]).get(key));
    }
    assert_eq!(result(&rows[8]).get("import_side").text(), "evidence");
    assert_eq!(result(&rows[9]).get("original_hex").text(), hex(b"import './a';"));
    assert_eq!(result(&rows[10]).get("import_side").text(), "target");
    assert_eq!(result(&rows[11]).get("text").text(), std::str::from_utf8(target).unwrap());
    assert_eq!(rows[12].get("saved_import_generation"), &Json::Null);
    assert_eq!(result(&rows[13]).get("original_hex").text(), hex(b"import './a';"));
    assert_eq!(rows[14].get("accepted_revision").number(), 11);
    assert!(!f.root.join("z.js").exists() && !f.root.join("c.js").exists());
}

#[test]
fn invalid_saved_path_commands_preserve_the_accepted_inventory_and_desk_revision() {
    let f = Fixture::new(&[entry(b"a.js", b"import './b';\n"), entry(b"b.js", b"")], true);
    let script = format!(
        "0\tsaved-open\t{}\n\
         0\tsaved-imports-build\t1\t5\t64\t4096\n\
         0\tsaved-import-path\t1\t5\t99\t1\t0\t64\n\
         0\tsaved-import-path\t1\t5\t0\t0\t1\t64\n\
         0\tsaved-import-path\t1\t6\t0\t1\t0\t64\n\
         0\tsaved-import-path\t1\t5\t0\t1\t0\t0\n\
         0\tsaved-import-path\t999\t5\t0\t1\t0\t64\n\
         0\tsaved-import-path\t1\t5\t0\t1\t0\t64\n\
         0\tquit\n", f.path.display());
    let (exit, rows) = invoke(&script);
    assert_eq!(exit, EXIT_ERROR); assert_eq!(rows.len(), 9);
    assert_eq!(error(&rows[2]), "SAVED_IMPORT_INVALID_LIMITS");
    assert_eq!(error(&rows[3]), "SAVED_IMPORT_INVALID_LIMITS");
    assert_eq!(error(&rows[4]), "SAVED_IMPORT_STALE_GENERATION");
    assert_eq!(error(&rows[5]), "SAVED_IMPORT_INVALID_LIMITS");
    assert_eq!(error(&rows[6]), "DESK_STALE_SAVED_REPOSITORY");
    for row in &rows[2..] {
        assert_eq!(row.get("accepted_revision").number(), 0);
        assert_eq!(row.get("saved_import_generation").number(), 5);
        assert_eq!(row.get("last_saved_import_attempt").number(), 5);
    }
    assert!(result(&rows[7]).get("path_found").flag());
    assert_eq!(result(&rows[7]).get("path_hops").number(), 1);
    assert_eq!(result(&rows[7]).get("links").array()[0].get("link_id").number(), 1);
}
