#![forbid(unsafe_code)]

//! Explicit inherent-impl scope evidence, not compiler type resolution.
use fcb_analysis::{OutlineItemKind, symbols::{CapturedSymbols, SymbolError, SymbolLanguage, SymbolNameMode}};
use fcb_core::{ArenaOwnerId, ByteLength, FileId, QueryGeneration, ResourceAllocationId, ResourceBudget, SourceRevision};
use fcb_source::CaptureRequest;

fn owner() -> ArenaOwnerId { ArenaOwnerId::new(88561).unwrap() }
fn budget() -> ResourceBudget { ResourceBudget::new(owner(), ByteLength::new(128 * 1024 * 1024)).unwrap() }
fn build<'a>(source: &'a [u8], budget: &ResourceBudget, limit: usize) -> CapturedSymbols<'a> {
    CapturedSymbols::build(source,
        CaptureRequest::new(FileId::new(owner(), 1).unwrap(), SourceRevision::new(owner(), 1).unwrap()).unwrap(),
        QueryGeneration::new(owner(), 1).unwrap(), SymbolLanguage::Rust, None, limit,
        budget, ResourceAllocationId::new(1).unwrap(), || false).unwrap()
}
fn matches(symbols: &CapturedSymbols<'_>, query: &str, mode: SymbolNameMode, case: bool) -> Vec<u64> {
    symbols.candidates().iter().filter(|item|
        symbols.matches_qualified_name(item.id(), query, mode, case, || false).unwrap())
        .map(|item| item.id()).collect()
}
fn label(symbols: &CapturedSymbols<'_>, id: u64) -> Option<String> {
    symbols.qualified_name(id, || false).unwrap().map(|name| {
        let mut buffer = vec![0; name.byte_len()];
        name.copy_to(&mut buffer).unwrap().to_owned()
    })
}
fn encoded(text: &str, encoding: u8) -> Vec<u8> {
    match encoding {
        0 => text.as_bytes().to_vec(),
        1 => text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        2 => text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
        _ => unreachable!(),
    }
}

#[test]
fn inherent_targets_disambiguate_methods_without_changing_impl_labels_or_leaf_bytes() {
    let source = b"mod api { struct Service<T>(T); impl<T> Service<T> where T: Clone {
        fn run(&self) {} const LIMIT: u32 = 8; type Item = T;
    } struct Other; impl Other { fn run(&self) {} } fn run() {} }";
    let budget = budget();
    let symbols = build(source, &budget, 64);
    assert_eq!(matches(&symbols, "run", SymbolNameMode::Exact, true).len(), 3);
    let found = matches(&symbols, "Service::run", SymbolNameMode::Exact, true);
    assert_eq!(found.len(), 1);
    let method = symbols.candidate(found[0]).unwrap();
    assert_eq!(label(&symbols, method.id()).as_deref(), Some("api::Service::run"));
    assert_eq!(symbols.name_bytes(method.id()).unwrap().unwrap(), b"run");
    assert_eq!(method.evidence_level(), "heuristic-outline-candidate");
    let implementation = symbols.candidate(method.parent_id().unwrap()).unwrap();
    assert!(matches!(implementation.kind(), OutlineItemKind::Impl));
    assert!(implementation.name().starts_with("impl "));
    assert!(implementation.name().contains("where"));
    assert_eq!(implementation.name_range(), None);
    assert_eq!(symbols.name_bytes(implementation.id()).unwrap(), None);
    assert_eq!(implementation.lexical_scope_name(), Some("Service"));
    let (start, end) = implementation.lexical_scope_name_range().unwrap().as_usize_bounds().unwrap();
    assert_eq!(&source[start..end], b"Service");
    assert!(start > implementation.original_range().start().get() as usize);
    assert_eq!(label(&symbols, implementation.id()), None, "a synthesized impl is not renamed into a type declaration");
    assert_eq!(matches(&symbols, "api::Service::run", SymbolNameMode::Exact, true), found);
    assert_eq!(matches(&symbols, "service::RU", SymbolNameMode::Prefix, false), found);
    assert_eq!(matches(&symbols, "Service::u", SymbolNameMode::Contains, true), found);
    for query in ["Service::LIMIT", "api::Service::Item", "Other::run", "api::run"] {
        assert_eq!(matches(&symbols, query, SymbolNameMode::Exact, true).len(), 1, "{query}");
    }
    for query in ["T::run", "vice::run", "impl Service::run", "api::run::run", "Service::RUN"] {
        assert!(matches(&symbols, query, SymbolNameMode::Exact, true).is_empty(), "{query}");
    }
}

#[test]
fn generic_headers_comments_and_original_encodings_keep_separate_scope_evidence() {
    let text = "// 🦀\r\nmod api { impl<T: Fn() -> u8, const N: usize> /* target */ Service<T, N> where T: Clone { fn Runner(&self) {} } }\r\n";
    for encoding in 0..3 {
        let mut source = match encoding { 0 => vec![0xef, 0xbb, 0xbf], 1 => vec![0xff, 0xfe], _ => vec![0xfe, 0xff] };
        let bom = source.len();
        source.extend_from_slice(&encoded(text, encoding));
        let budget = budget();
        let symbols = build(&source, &budget, 32);
        let found = matches(&symbols, "api::Service::Run", SymbolNameMode::Prefix, true);
        assert_eq!(found.len(), 1, "encoding {encoding}");
        let method = symbols.candidate(found[0]).unwrap();
        let implementation = symbols.candidate(method.parent_id().unwrap()).unwrap();
        assert_eq!(implementation.lexical_scope_name(), Some("Service"));
        let (start, end) = implementation.lexical_scope_name_range().unwrap().as_usize_bounds().unwrap();
        assert_eq!(&source[start..end], encoded("Service", encoding));
        assert_eq!(start, bom + encoded(&text[..text.find("Service").unwrap()], encoding).len());
        assert_eq!(symbols.name_bytes(method.id()).unwrap().unwrap(), encoded("Runner", encoding));
        assert_eq!(method.line(), 2);
        assert_eq!(label(&symbols, method.id()).as_deref(), Some("api::Service::Runner"));
    }
}

#[test]
fn trait_qualified_projected_and_compound_targets_remain_hard_boundaries() {
    for header in ["impl Trait for Service", "impl<T> Trait<T> for Service<T>",
        "impl other::Service", "impl crate::Service", "impl<T> <T as Trait>::Service",
        "impl (Service,)", "impl &Service", "impl !Trait for Service"] {
        let source = format!("mod outer {{ {header} {{ fn run(&self) {{}} }} fn outside() {{}} }}");
        let budget = budget();
        let symbols = build(source.as_bytes(), &budget, 32);
        let found = matches(&symbols, "run", SymbolNameMode::Exact, true);
        assert_eq!(found.len(), 1, "{header}");
        let method = symbols.candidate(found[0]).unwrap();
        let implementation = symbols.candidate(method.parent_id().unwrap()).unwrap();
        assert_eq!(implementation.lexical_scope_name(), None, "{header}");
        assert_eq!(implementation.lexical_scope_name_range(), None);
        assert_eq!(label(&symbols, method.id()), None, "{header}");
        for query in ["Service::run", "Trait::run", "other::Service::run", "outer::run"] {
            assert!(matches(&symbols, query, SymbolNameMode::Exact, true).is_empty(), "{header}: {query}");
        }
        assert_eq!(matches(&symbols, "outer::outside", SymbolNameMode::Exact, true).len(), 1);
    }
}

#[test]
fn raw_target_spelling_is_preserved_and_no_type_declaration_is_required() {
    let source = b"mod outer { impl r#type { fn r#match(&self) {} } }";
    let budget = budget();
    let symbols = build(source, &budget, 16);
    let found = matches(&symbols, "r#type::r#match", SymbolNameMode::Exact, true);
    assert_eq!(found.len(), 1);
    assert_eq!(label(&symbols, found[0]).as_deref(), Some("outer::r#type::r#match"));
    assert_eq!(symbols.name_bytes(found[0]).unwrap().unwrap(), b"r#match");
    assert!(matches(&symbols, "type::match", SymbolNameMode::Exact, true).is_empty());
}

#[test]
fn output_limits_cancellation_and_name_capacity_remain_bounded() {
    let mut source = String::from("mod api { impl Service {");
    for n in 0..300 { source.push_str(&format!("fn method_{n}(&self) {{}}")); }
    source.push_str("} }");
    let budget = budget();
    let symbols = build(source.as_bytes(), &budget, 8);
    assert!(symbols.output_limited());
    assert_eq!(symbols.candidates().len(), 8);
    let found = matches(&symbols, "Service::method_", SymbolNameMode::Prefix, true);
    assert_eq!(found.len(), 6);
    let name = symbols.qualified_name(found[0], || false).unwrap().unwrap();
    let mut buffer = String::new();
    assert!(matches!(name.append_to(&mut buffer), Err(SymbolError::ResourceDenied)));
    assert!(buffer.is_empty());
    let mut polls = 0;
    assert!(matches!(symbols.qualified_name(found[0], || { polls += 1; polls == 3 }), Err(SymbolError::Canceled)));
    assert!(matches!(symbols.matches_qualified_name(found[0], "Service::method_", SymbolNameMode::Prefix,
        true, || true), Err(SymbolError::Canceled)));
    drop(symbols);
    assert_eq!(budget.accounting().reserved().get(), 0);
}
