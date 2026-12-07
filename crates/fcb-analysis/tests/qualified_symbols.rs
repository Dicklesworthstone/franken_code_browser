#![forbid(unsafe_code)]

//! Lexical qualified lookup through real captured extractors (fcb-qtb.4).
//! Code-first cases; executable qualification remains pending.
use fcb_analysis::symbols::{CapturedSymbols, SymbolError, SymbolLanguage, SymbolNameMode,
    MAX_SYMBOL_ITEMS, SYMBOL_QUALIFICATION_BASIS, symbol_name_matches, symbol_name_match_scratch_bytes};
use fcb_core::{ArenaOwnerId, ByteLength, FileId, QueryGeneration, ResourceAllocationId,
    ResourceBudget, SourceRevision};
use fcb_source::CaptureRequest;

fn owner() -> ArenaOwnerId { ArenaOwnerId::new(88451).unwrap() }
fn budget() -> ResourceBudget {
    ResourceBudget::new(owner(), ByteLength::new(256 * 1024 * 1024)).unwrap()
}
fn build<'a>(bytes: &'a [u8], language: SymbolLanguage, budget: &ResourceBudget) -> CapturedSymbols<'a> {
    CapturedSymbols::build(bytes,
        CaptureRequest::new(FileId::new(owner(), 1).unwrap(), SourceRevision::new(owner(), 1).unwrap()).unwrap(),
        QueryGeneration::new(owner(), 1).unwrap(), language, None, MAX_SYMBOL_ITEMS,
        budget, ResourceAllocationId::new(1).unwrap(), || false).unwrap()
}
fn matches(symbols: &CapturedSymbols<'_>, query: &str, mode: SymbolNameMode, case: bool) -> Vec<u64> {
    symbols.candidates().iter().filter(|item|
        symbols.matches_qualified_name(item.id(), query, mode, case, || false).unwrap())
        .map(|item| item.id()).collect()
}
fn label(symbols: &CapturedSymbols<'_>, id: u64) -> Option<String> {
    symbols.qualified_name(id, || false).unwrap().map(|name| {
        let mut bytes = vec![0; name.byte_len()];
        name.copy_to(&mut bytes).unwrap().to_owned()
    })
}
fn utf16(text: &str, little: bool) -> Vec<u8> {
    let mut out = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
    for unit in text.encode_utf16() {
        out.extend_from_slice(&if little { unit.to_le_bytes() } else { unit.to_be_bytes() });
    }
    out
}

#[test]
fn real_languages_disambiguate_repeated_leaf_names_without_changing_source_evidence() {
    for (language, source, query, leaf) in [
        (SymbolLanguage::Rust, "mod api { fn run() {} } fn run() {}", "api::run", "run"),
        (SymbolLanguage::Python, "class Service:\n    def run(self):\n        pass\n\ndef run():\n    pass\n", "Service.run", "run"),
        (SymbolLanguage::JavaScript, "class Service { run() {} }\nfunction run() {}\n", "Service.run", "run"),
        (SymbolLanguage::TypeScript, "class Service { run(): void {} }\nfunction run(): void {}\n", "Service.run", "run"),
        (SymbolLanguage::Swift, "struct Service { func run() {} }\nfunc run() {}\n", "Service.run", "run"),
        (SymbolLanguage::Cpp, "namespace api { void run() {} }\nvoid run() {}\n", "api::run", "run"),
        (SymbolLanguage::Java, "class Service { void run() {} }\nclass Other { void run() {} }\n", "Service.run", "run"),
        (SymbolLanguage::CSharp, "class Service { void Run() {} }\nclass Other { void Run() {} }\n", "Service.Run", "Run"),
        (SymbolLanguage::Go, "type Service interface { run() }\ntype Other interface { run() }\n", "Service.run", "run"),
    ] {
        let budget = budget();
        let symbols = build(source.as_bytes(), language, &budget);
        let bare = matches(&symbols, leaf, SymbolNameMode::Exact, true);
        assert_eq!(bare.len(), 2, "{language:?}: {:?}", symbols.candidates());
        let selected = matches(&symbols, query, SymbolNameMode::Exact, true);
        assert_eq!(selected.len(), 1, "{language:?}: {query}");
        let candidate = symbols.candidate(selected[0]).unwrap();
        assert_eq!(candidate.name(), leaf);
        assert_eq!(symbols.name_bytes(candidate.id()).unwrap().unwrap(), leaf.as_bytes());
        assert_eq!(candidate.evidence_level(), "heuristic-outline-candidate");
        assert_eq!(label(&symbols, candidate.id()).as_deref(), Some(query));
        // The old leaf-only path cannot produce this qualified match.
        assert!(!candidate.matches_name(query, SymbolNameMode::Exact));
        assert_eq!(SYMBOL_QUALIFICATION_BASIS, "lexical-named-ancestors-v1");
    }
}

#[test]
fn suffix_qualification_requires_complete_ancestors_and_applies_name_mode_only_to_leaf() {
    let source = b"class Outer:\n    class Service:\n        def Runner(self):\n            pass\n    class Other:\n        def Runner(self):\n            pass\n";
    let budget = budget();
    let symbols = build(source, SymbolLanguage::Python, &budget);
    for query in ["Service.Runner", "Outer.Service.Runner"] {
        let found = matches(&symbols, query, SymbolNameMode::Exact, true);
        assert_eq!(found.len(), 1);
        assert_eq!(label(&symbols, found[0]).as_deref(), Some("Outer.Service.Runner"));
    }
    assert_eq!(matches(&symbols, "Service.Run", SymbolNameMode::Prefix, true).len(), 1);
    assert_eq!(matches(&symbols, "Service.unn", SymbolNameMode::Contains, true).len(), 1);
    for query in ["vice.Runner", "Outer.Runner", "Service..Runner", ".Service.Runner", "Service."] {
        assert!(matches(&symbols, query, SymbolNameMode::Contains, true).is_empty(), "{query}");
    }
    assert_eq!(matches(&symbols, "Runner", SymbolNameMode::Exact, true).len(), 2);
    assert!(matches(&symbols, "service.runner", SymbolNameMode::Exact, true).is_empty());
    assert_eq!(matches(&symbols, "outer.service.runner", SymbolNameMode::Exact, false).len(), 1);
    assert_eq!(matches(&symbols, "service.run", SymbolNameMode::Prefix, false).len(), 1);
    assert_eq!(matches(&symbols, "service.unn", SymbolNameMode::Contains, false).len(), 1);
}

#[test]
fn utf16_qualified_names_keep_leaf_byte_ranges_after_non_bmp_prefixes() {
    for little in [true, false] {
        let source = utf16("// 🦀\r\nmod api { fn run() {} }\r\n", little);
        let budget = budget();
        let symbols = build(&source, SymbolLanguage::Rust, &budget);
        let found = matches(&symbols, "api::run", SymbolNameMode::Exact, true);
        assert_eq!(found.len(), 1);
        let symbol = symbols.candidate(found[0]).unwrap();
        assert_eq!(symbols.name_bytes(symbol.id()).unwrap().unwrap(), &utf16("run", little)[2..]);
        assert!(symbol.name_range().unwrap().start().get() > 2);
        assert_eq!(label(&symbols, symbol.id()).as_deref(), Some("api::run"));
    }
}

#[test]
fn unnamed_trait_impl_parent_is_a_boundary_and_go_packages_are_not_inferred() {
    let source = b"mod outer { struct Service; impl Trait for Service { fn run(&self) {} } fn run() {} }";
    let budget = budget();
    let symbols = build(source, SymbolLanguage::Rust, &budget);
    let bare = matches(&symbols, "run", SymbolNameMode::Exact, true);
    assert_eq!(bare.len(), 2);
    let method = symbols.candidates().iter().find(|item| item.kind().label() == "method").unwrap();
    assert_eq!(label(&symbols, method.id()), None);
    for query in ["Service::run", "Trait::run", "impl Trait for Service::run", "outer::Service::run"] {
        assert!(matches(&symbols, query, SymbolNameMode::Exact, true).is_empty(), "{query}");
    }
    let outer = matches(&symbols, "outer::run", SymbolNameMode::Exact, true);
    assert_eq!(outer.len(), 1);
    assert_ne!(outer[0], method.id(), "do not skip the synthetic impl parent");
    drop(symbols);
    let go = build(b"package service\nfunc run() {}\n", SymbolLanguage::Go, &budget);
    assert_eq!(matches(&go, "run", SymbolNameMode::Exact, true).len(), 1);
    assert!(matches(&go, "service.run", SymbolNameMode::Exact, true).is_empty());
}

#[test]
fn bounded_ancestry_checks_cancellation_and_never_allocates_unadmitted_labels() {
    let source = format!("{}fn run() {{}}{}", "mod n {".repeat(127), "}".repeat(127));
    let budget = budget();
    let symbols = build(source.as_bytes(), SymbolLanguage::Rust, &budget);
    let id = matches(&symbols, "n::run", SymbolNameMode::Exact, true)[0];
    let name = symbols.qualified_name(id, || false).unwrap().unwrap();
    assert_eq!(name.components().count(), 128);
    let mut destination = String::new();
    assert!(matches!(name.append_to(&mut destination), Err(SymbolError::ResourceDenied)));
    assert!(destination.is_empty());
    destination.try_reserve_exact(name.byte_len()).unwrap();
    let before = destination.capacity();
    name.append_to(&mut destination).unwrap();
    assert_eq!(destination.capacity(), before);
    assert_eq!(destination, format!("{}run", "n::".repeat(127)));
    let mut tiny = [0xa5; 4];
    assert_eq!(name.copy_to(&mut tiny), None);
    assert_eq!(tiny, [0xa5; 4]);
    let mut polls = 0;
    assert!(matches!(symbols.qualified_name(id, || { polls += 1; polls == 3 }),
        Err(SymbolError::Canceled)));
    assert!(symbols.matches_qualified_name(id, "n::run", SymbolNameMode::Exact, true, || false).unwrap());
    assert!(matches!(symbols.matches_qualified_name(id, "n::run", SymbolNameMode::Exact, true, || true),
        Err(SymbolError::Canceled)));
}

#[test]
fn shared_name_matching_preserves_lowercase_expansions_and_query_bounds() {
    assert!(symbol_name_matches("İtem", "i\u{307}tem", SymbolNameMode::Exact, false, || false).unwrap());
    assert!(symbol_name_matches("Kernel", "kernel", SymbolNameMode::Exact, false, || false).unwrap());
    assert!(!symbol_name_matches("Straße", "strasse", SymbolNameMode::Exact, false, || false).unwrap());
    assert!(!symbol_name_matches("é", "e\u{301}", SymbolNameMode::Exact, false, || false).unwrap());
    let query = "a".repeat(1024);
    assert!(symbol_name_matches(&query, &query, SymbolNameMode::Exact, true, || false).unwrap());
    assert!(matches!(symbol_name_matches("a", &format!("{query}a"), SymbolNameMode::Exact, true, || false),
        Err(SymbolError::InvalidLimits)));
    assert!(matches!(symbol_name_match_scratch_bytes("", SymbolNameMode::Contains, false),
        Err(SymbolError::InvalidLimits)));
    assert_eq!(symbol_name_match_scratch_bytes("Service.run", SymbolNameMode::Exact, false).unwrap(), 0);
    assert!(symbol_name_match_scratch_bytes("Service.run", SymbolNameMode::Contains, false).unwrap() > 0);
}

#[test]
fn go_member_qualification_uses_declared_type_and_exact_embedded_leaf_without_package_inference() {
    let text = "// 😀\r\npackage model\r\ntype Server[T any] struct { Port int; *io.Reader; Box[T] }\r\ntype Other struct { Port string }\r\ntype Service interface { Read() error; io.Closer }\r\n";
    for source in [text.as_bytes().to_vec(), utf16(text, true), utf16(text, false)] {
        let budget = budget();
        let symbols = build(&source, SymbolLanguage::Go, &budget);
        for (query, leaf) in [("Server.Port", "Port"), ("Server.Reader", "Reader"),
            ("Server.Box", "Box"), ("Service.Read", "Read")] {
            let found = matches(&symbols, query, SymbolNameMode::Exact, true);
            assert_eq!(found.len(), 1, "{query}");
            let item = symbols.candidate(found[0]).unwrap();
            assert_eq!(item.name(), leaf);
            assert_eq!(item.depth(), 1);
            assert_eq!(label(&symbols, item.id()).as_deref(), Some(query));
            let expected = if source.starts_with(&[0xff, 0xfe]) {
                utf16(leaf, true)[2..].to_vec()
            } else if source.starts_with(&[0xfe, 0xff]) {
                utf16(leaf, false)[2..].to_vec()
            } else { leaf.as_bytes().to_vec() };
            assert_eq!(symbols.name_bytes(item.id()).unwrap().unwrap(), expected);
            assert!(!item.matches_name(query, SymbolNameMode::Exact));
        }
        assert_eq!(matches(&symbols, "Port", SymbolNameMode::Exact, true).len(), 2);
        assert_eq!(matches(&symbols, "server.po", SymbolNameMode::Prefix, false).len(), 1);
        for absent in ["model.Server.Port", "Server.io.Reader", "Server[T].Box", "Service.Closer", "io.Reader"] {
            assert!(matches(&symbols, absent, SymbolNameMode::Exact, true).is_empty(), "{absent}");
        }
    }
}


#[test]
fn written_go_receivers_qualify_out_of_line_methods_in_all_capture_encodings() {
    let text = "// 😀\r\npackage svc\r\nfunc (s *Server[T, U]) Serve() {}\r\nfunc (Worker) Serve() {}\r\nfunc (*Other[X]) Serve() {}\r\nfunc Serve() {}\r\n";
    for (bytes, encoding) in [(text.as_bytes().to_vec(), None), (utf16(text, true), Some(true)), (utf16(text, false), Some(false))] {
        let budget = budget();
        let symbols = build(&bytes, SymbolLanguage::Go, &budget);
        assert_eq!(matches(&symbols, "Serve", SymbolNameMode::Exact, true).len(), 4);
        for receiver in ["Server", "Worker", "Other"] {
            let ids = matches(&symbols, &format!("{receiver}.se"), SymbolNameMode::Prefix, false);
            assert_eq!(ids.len(), 1, "{receiver}");
            let method = symbols.candidate(ids[0]).unwrap();
            assert!(method.parent_id().is_none());
            let (name, range) = method.declared_go_receiver().unwrap();
            assert_eq!(name, receiver);
            let encoded = |s: &str| encoding.map_or_else(|| s.as_bytes().to_vec(), |le| utf16(s, le)[2..].to_vec());
            assert_eq!(&bytes[range.start().get() as usize..range.end().get() as usize], encoded(receiver));
            assert_eq!(symbols.name_bytes(method.id()).unwrap().unwrap(), encoded("Serve"));
            let qualified = symbols.qualified_name(method.id(), || false).unwrap().unwrap();
            assert_eq!(qualified.basis(), "go-declared-receiver-v1");
            assert_eq!(qualified.try_to_owned().unwrap().text(), format!("{receiver}.Serve"));
        }
        for invalid in ["svc.Server.Serve", "s.Serve", "U.Serve", "erver.Serve"] {
            assert!(matches(&symbols, invalid, SymbolNameMode::Exact, false).is_empty());
        }
    }
}

#[test]
fn unsupported_go_receiver_forms_do_not_acquire_qualified_names() {
    for receiver in ["x, y Thing", "x pkg.Thing", "x **Thing", "x Thing[]", "x Thing[p.Q]", "x Thing[T T]", "x _", "x\nThing"] {
        let text = format!("package svc\nfunc ({receiver}) Method() {{}}");
        let budget = budget();
        let symbols = build(text.as_bytes(), SymbolLanguage::Go, &budget);
        assert!(symbols.candidates().iter().all(|candidate| candidate.declared_go_receiver().is_none()), "{receiver}");
    }
}

#[test]
fn cpp_callable_search_uses_written_declarators_and_keeps_exact_leaf_bytes() {
    let text = "// 😀\nnamespace lexical { int net /* trivia */ :: Client :: read() { return 1; }
int Other::read() { return 2; } int Vector<int>::read() { return 3; }
ret::Type plain(); } net::Client::Client() {} net::Client::~Client() {}";
    for (bytes, encoding) in [(text.as_bytes().to_vec(), None), (utf16(text, true), Some(true)),
        (utf16(text, false), Some(false))] {
        let budget = budget();
        let symbols = build(&bytes, SymbolLanguage::Cpp, &budget);
        assert_eq!(matches(&symbols, "read", SymbolNameMode::Exact, true).len(), 3);
        for (query, name) in [("net::Client::read", "read"), ("Client::Client", "Client"),
            ("Client::~Client", "~Client"), ("Other::read", "read")] {
            let ids = matches(&symbols, query, SymbolNameMode::Exact, true);
            assert_eq!(ids.len(), 1, "{query}");
            let id = ids[0];
            let qualified = symbols.qualified_name(id, || false).unwrap().unwrap();
            assert_eq!(qualified.basis(), "cpp-written-declarator-v1");
            let owned = qualified.try_to_owned().unwrap();
            assert!(owned.matches_qualified(name, SymbolLanguage::Cpp, query,
                SymbolNameMode::Exact, true, || false).unwrap());
            let expected = encoding.map_or_else(|| name.as_bytes().to_vec(), |le| utf16(name, le)[2..].to_vec());
            assert_eq!(symbols.name_bytes(id).unwrap().unwrap(), expected);
        }
        assert_eq!(matches(&symbols, "client::RE", SymbolNameMode::Prefix, false).len(), 1);
        assert_eq!(matches(&symbols, "lexical::plain", SymbolNameMode::Exact, true).len(), 1);
        for wrong in ["lexical::read", "lexical::net::Client::read", "Vector::read", "ret::Type::plain"] {
            assert!(matches(&symbols, wrong, SymbolNameMode::Exact, true).is_empty(), "{wrong}");
        }
    }
}

#[test]
fn python_data_model_fields_and_aliases_keep_qualified_original_evidence() {
    let source = concat!(
        "# 😀\r\n",
        "type Pair[T] = tuple[T, T]\r\n",
        "LIMIT = 42\r\n",
        "config: dict[str, Pair[int]] = {}\r\n",
        "@dataclass\r\n",
        "class Record:\r\n",
        "    café: str = field(\r\n",
        "        default='label: hidden'\r\n",
        "    )\r\n",
        "    enabled = LIMIT == 42\r\n",
        "    type Row[T] = list[T]\r\n",
        "    if enabled:\r\n",
        "        conditional: int = 0\r\n",
        "    def load(self):\r\n",
        "        local: int = 1\r\n",
        "        self.computed = 2\r\n",
        "class Other:\r\n",
        "    café: str\r\n",
        "left, right = 1, 2\r\n",
        "CHAIN = OTHER = 123\r\n",
        "LIMIT == 43\r\n",
        "obj.field = 0\r\n",
        "data = {'not_a_field': 1}\r\n",
    );
    for little in [None, Some(true), Some(false)] {
        let encoded = |text: &str| little.map_or_else(|| text.as_bytes().to_vec(), |le| utf16(text, le));
        let bytes = encoded(source);
        let budget = budget();
        let symbols = build(&bytes, SymbolLanguage::Python, &budget);
        let entries = symbols.candidates().iter().map(|entry| (entry.name(), entry.kind().label()))
            .collect::<Vec<_>>();
        assert_eq!(entries, [("Pair", "type"), ("LIMIT", "const"), ("config", "variable"),
            ("Record", "class"), ("café", "property"), ("enabled", "property"), ("Row", "type"),
            ("load", "method"), ("Other", "class"), ("café", "property")]);
        let id = matches(&symbols, "Record.café", SymbolNameMode::Exact, true);
        assert_eq!(id.len(), 1);
        let bom = if little.is_some() { 2 } else { 0 };
        assert_eq!(symbols.name_bytes(id[0]).unwrap().unwrap(), &encoded("café")[bom..]);
        assert_eq!(symbols.source_bytes(id[0]).unwrap(),
            &encoded("café: str = field(\r\n        default='label: hidden'\r\n    )")[bom..]);
        assert_eq!(matches(&symbols, "Record.Row", SymbolNameMode::Exact, true), [7]);
    }
}
