#![forbid(unsafe_code)]
#![cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]

//! Saved qualified navigation with exact captured leaf evidence (fcb-qtb.4).
mod support;
#[path = "support/saved_desk.rs"] mod saved_fixture;
use std::fs;
use saved_fixture::{entry, owner, Fixture};
use support::{parse, Json};
use fcb_app::host::HostResponse;
use fcb::search::SymbolNameMode;
use fcb::search::snapshot_structure::{StructureMode, StructureScope};

fn json(response: &HostResponse) -> Json { parse(response.as_str().as_bytes()).unwrap() }
fn utf16(text: &str, little: bool) -> Vec<u8> {
    let mut out = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
    for unit in text.encode_utf16() {
        out.extend_from_slice(&if little { unit.to_le_bytes() } else { unit.to_be_bytes() });
    }
    out
}
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }

#[test]
fn saved_qualified_windows_preserve_raw_scope_utf16_leaf_selection_and_independent_readers() {
    for little in [true, false] {
        let text = "// 🦀\r\nmod outer { mod api { fn Run() {} fn Runner() {} } mod other { fn Run() {} } }\r\n";
        let source = utf16(text, little);
        let fixture = Fixture::new(&[entry(b"src/\xff.rs", &source), entry(b"src-old/other.rs", &source)], true);
        let mut saved = fixture.open(88461);
        let page = json(&saved.structure_search_scoped_page(1, StructureMode::Symbols, SymbolNameMode::Prefix,
            "api::ru", 1, source.len() as u64, false, true, 1, StructureScope::Directory(b"src"), || false).unwrap());
        assert!(page.get("complete").flag());
        assert_eq!(page.get("matches_seen").number(), 2);
        assert_eq!(page.get("retained_hits").number(), 1);
        assert_eq!(page.get("members_loaded").number(), 1);
        assert_eq!(page.get("member_bytes_read").number(), source.len() as u64);
        assert_eq!(page.get("metadata_bytes").number(), ("Runner".len() + "outer::api::Runner".len()) as u64);
        let row = &page.get("hits").array()[0];
        assert_eq!(row.get("path").get("hex").text(), hex(b"src/\xff.rs"));
        assert_eq!(row.get("structure").get("name").text(), "Runner");
        assert_eq!(row.get("structure").get("qualified_name").text(), "outer::api::Runner");
        assert_eq!(row.get("structure").get("qualification_basis").text(), "lexical-named-ancestors-v1");
        let range = row.get("original_range");
        let leaf = utf16("Runner", little);
        assert_eq!(&source[range.get("start").number() as usize..range.get("end").number() as usize], &leaf[2..]);
        let before = json(&saved.structure_results(1, 0, 64, || false).unwrap());
        assert!(matches!(saved.structure_search_scoped_page(2, StructureMode::Symbols, SymbolNameMode::Exact,
            "other::Run", 8, source.len() as u64, true, true, 0,
            StructureScope::Directory(b"src"), || true), Err(error) if error.is_canceled()));
        assert_eq!(json(&saved.structure_results(1, 0, 64, || false).unwrap()), before);
        let (reader, receipt) = saved.open_structure_hit_reader(owner(88462), 1, 1, || false).unwrap();
        assert_eq!(json(&receipt).get("selection").get("original_hex").text(), hex(&leaf[2..]));
        assert!(!json(&receipt).get("live_source_reopened").flag());
        saved.clear_structure(3, || false).unwrap();
        drop(saved);
        fs::rename(&fixture.path, fixture.root.join("moved.fcbs")).unwrap();
        assert_eq!(reader.capture().bytes(), source);
    }
}

#[test]
fn oversized_ancestry_keeps_bare_leaf_rows_but_withholds_qualified_rows_without_receipts() {
    let text = format!("mod {} {{ mod {} {{ mod short {{ fn run() {{}} }} }} }}",
        "A".repeat(2050), "B".repeat(2050));
    let fixture = Fixture::new(&[entry(b"long.rs", text.as_bytes())], true);
    let mut saved = fixture.open(88471);
    for (generation, query) in [(1, "run"), (2, "short::run")] {
        let page = json(&saved.structure_search_scoped_page(generation, StructureMode::Symbols,
            SymbolNameMode::Exact, query, 8, text.len() as u64, true, true, 0,
            StructureScope::Archive, || false).unwrap());
        assert_eq!(page.get("matches_seen").number(), 1);
        if query == "short::run" {
            assert_eq!(page.get("metadata_omitted").number(), 1);
            assert_eq!(page.get("retained_hits").number(), 0);
            assert!(page.get("hits").array().is_empty());
            continue;
        }
        assert!(page.get("complete").flag());
        assert_eq!(page.get("retained_hits").number(), 1);
        assert_eq!(page.get("metadata_omitted").number(), 0);
        assert_eq!(page.get("metadata_bytes").number(), 3);
        let row = &page.get("hits").array()[0];
        let structure = row.get("structure");
        assert_eq!(structure.get("name").text(), "run");
        let Json::Object(fields) = structure else { panic!("structural metadata object"); };
        assert!(!fields.contains_key("qualified_name"));
        assert!(!fields.contains_key("qualification_basis"));
        let range = row.get("original_range");
        assert_eq!(&text.as_bytes()[range.get("start").number() as usize..range.get("end").number() as usize], b"run");
    }
}

#[test]
fn saved_inherent_method_windows_retain_original_leaf_bytes_after_search_and_archive_close() {
    for little in [true, false] {
        let text = "// 🦀\r\nmod api { impl<T> Service<T> where T: Clone { fn Run(&self) {} fn Runner(&self) {} } impl Other { fn Run(&self) {} } }\r\n";
        let source = utf16(text, little);
        let fixture = Fixture::new(&[entry(b"src/\xff.rs", &source)], true);
        let mut saved = fixture.open(88562);
        let reply = json(&saved.structure_search_scoped_page(1, StructureMode::Symbols,
            SymbolNameMode::Prefix, "Service::ru", 1, source.len() as u64, false, true, 1,
            StructureScope::Directory(b"src"), || false).unwrap());
        assert!(reply.get("complete").flag());
        assert_eq!(reply.get("matches_seen").number(), 2);
        assert_eq!(reply.get("retained_hits").number(), 1);
        let row = &reply.get("hits").array()[0];
        assert_eq!(row.get("structure").get("qualified_name").text(), "api::Service::Runner");
        assert_eq!(row.get("path").get("hex").text(), hex(b"src/\xff.rs"));
        let (reader, receipt) = saved.open_structure_hit_reader(owner(88563), 1, 1, || false).unwrap();
        assert_eq!(json(&receipt).get("selection").get("original_hex").text(), hex(&utf16("Runner", little)[2..]));
        assert!(!json(&receipt).get("live_source_reopened").flag());
        saved.clear_structure(2, || false).unwrap(); drop(saved);
        fs::rename(&fixture.path, fixture.root.join("moved.fcbs")).unwrap();
        assert_eq!(reader.capture().bytes(), source);
    }
}

#[test]
fn saved_go_receiver_lookup_opens_only_the_requested_methods_leaf() {
    let source = utf16("package svc\nfunc (s *Server[T]) Start() {}\nfunc (s Other) Start() {}\n", false);
    let fixture = Fixture::new(&[entry(b"svc/methods.go", &source)], true);
    let mut saved = fixture.open(88470);
    let response = json(&saved.structure_search_scoped_page(1, StructureMode::Symbols, SymbolNameMode::Exact,
        "server.start", 8, source.len() as u64, false, true, 0, StructureScope::Directory(b"svc"), || false).unwrap());
    assert!(response.get("complete").flag());
    assert_eq!(response.get("matches_seen").number(), 1);
    let row = &response.get("hits").array()[0];
    let evidence = row.get("structure");
    assert_eq!(evidence.get("name").text(), "Start");
    assert_eq!(evidence.get("qualified_name").text(), "Server.Start");
    assert_eq!(evidence.get("qualification_basis").text(), "go-declared-receiver-v1");
    let (reader, receipt) = saved.open_structure_hit_reader(owner(88471), 1, 1, || false).unwrap();
    assert_eq!(json(&receipt).get("selection").get("original_hex").text(), hex(&utf16("Start", false)[2..]));
    drop(saved);
    assert_eq!(reader.capture().bytes(), source);
}

#[test]
fn detached_reader_outline_filters_qualified_names_and_copies_the_captured_leaf() {
    let source = utf16("package svc\nfunc (s *Server[T]) Start() {}\nfunc (s Other) Start() {}\nfunc Start() {}\n", true);
    let fixture = Fixture::new(&[entry(b"pkg/server.go", &source)], true);
    let mut saved = fixture.open(88480);
    saved.structure_search_scoped_page(1, StructureMode::Symbols, SymbolNameMode::Exact, "Other.Start",
        8, source.len() as u64, true, true, 0, StructureScope::Archive, || false).unwrap();
    let (mut reader, _) = saved.open_structure_hit_reader(owner(88481), 1, 1, || false).unwrap();
    drop(saved);
    fs::rename(&fixture.path, fixture.root.join("moved.fcbs")).unwrap();

    let outline = json(&reader.prepare_outline(1, Default::default(), || false).unwrap());
    assert_eq!(outline.get("qualified_names_omitted").number(), 0);
    let all = json(&reader.symbol_page(1, "Start", SymbolNameMode::Exact, 0, 8, || false).unwrap());
    assert_eq!(all.get("matched_symbols").number(), 3);
    let page = json(&reader.symbol_page(1, "Server.St", SymbolNameMode::Prefix, 0, 8, || false).unwrap());
    assert_eq!(page.get("matched_symbols").number(), 1);
    let row = &page.get("symbols").array()[0];
    assert_eq!(row.get("name").text(), "Start");
    assert_eq!(row.get("qualified_name").text(), "Server.Start");
    assert_eq!(row.get("qualification_basis").text(), "go-declared-receiver-v1");
    assert_eq!(row.get("declaration_line").number(), 2);
    let id = row.get("symbol_id").number();
    let range = reader.symbol_range(1, id, false).unwrap();
    assert_eq!(&reader.capture().bytes()[range.start().get() as usize..range.end().get() as usize], &utf16("Start", true)[2..]);
    for query in ["erver.Start", "svc.Server.Start", "server.Start"] {
        let empty = json(&reader.symbol_page(1, query, SymbolNameMode::Contains, 0, 8, || false).unwrap());
        assert_eq!(empty.get("matched_symbols").number(), 0);
    }
    assert!(reader.prepare_outline(2, Default::default(), || true).is_err());
    assert_eq!(json(&reader.symbol_page(1, "Server.St", SymbolNameMode::Prefix, 0, 8, || false).unwrap()), page);
}

#[test]
fn oversized_reader_ancestry_reports_omission_and_keeps_bare_leaf_navigation() {
    let text = format!("mod {} {{ mod {} {{ fn run() {{}} }} }}", "A".repeat(2050), "B".repeat(2050));
    let fixture = Fixture::new(&[entry(b"long.rs", text.as_bytes())], true);
    let mut saved = fixture.open(88482);
    saved.structure_search_scoped_page(1, StructureMode::Symbols, SymbolNameMode::Exact, "run",
        8, text.len() as u64, true, true, 0, StructureScope::Archive, || false).unwrap();
    let (mut reader, _) = saved.open_structure_hit_reader(owner(88483), 1, 1, || false).unwrap();
    let initial = json(&reader.prepare_outline(1, Default::default(), || false).unwrap());
    assert_eq!(initial.get("qualified_names_omitted").number(), 2);
    let bare = json(&reader.symbol_page(1, "run", SymbolNameMode::Exact, 0, 8, || false).unwrap());
    assert_eq!(bare.get("matched_symbols").number(), 1);
    let id = bare.get("symbols").array()[0].get("symbol_id").number();
    let range = reader.symbol_range(1, id, false).unwrap();
    assert_eq!(&reader.capture().bytes()[range.start().get() as usize..range.end().get() as usize], b"run");
}

#[test]
fn saved_cpp_declarator_selects_its_exact_out_of_line_body_after_archive_move() {
    let text = "// 😀\nint First::run() {return 1;}\nint other::Second::run() {return 2;}\n";
    let source = utf16(text, false);
    let fixture = Fixture::new(&[entry(b"run.cpp", &source)], true);
    let mut saved = fixture.open(88495);
    let page = json(&saved.structure_search_scoped_page(1, StructureMode::Symbols, SymbolNameMode::Exact,
        "other::Second::run", 4, source.len() as u64, true, true, 0, StructureScope::Archive,
        || false).unwrap());
    assert_eq!(page.get("matches_seen").number(), 1);
    let row = &page.get("hits").array()[0];
    let structure = row.get("structure");
    assert_eq!(structure.get("qualified_name").text(), "other::Second::run");
    assert_eq!(structure.get("qualification_basis").text(), "cpp-written-declarator-v1");
    let (mut reader, receipt) = saved.open_structure_hit_reader(owner(88496), 1, 1, || false).unwrap();
    assert_eq!(json(&receipt).get("selection").get("original_hex").text(), hex(&utf16("run", false)[2..]));
    drop(saved);
    fs::rename(&fixture.path, fixture.root.join("moved.fcbs")).unwrap();
    reader.prepare_outline(1, Default::default(), || false).unwrap();
    let page = json(&reader.symbol_page(1, "Second::run", SymbolNameMode::Exact, 0, 4, || false).unwrap());
    let row = &page.get("symbols").array()[0];
    let range = reader.symbol_range(1, row.get("symbol_id").number(), false).unwrap();
    assert_eq!(range.start().get(), 2 + 2 * text[..text.rfind("run").unwrap()].encode_utf16().count() as u64);
    assert_eq!(&reader.capture().bytes()[range.start().get() as usize..range.end().get() as usize],
        &utf16("run", false)[2..]);
}
