#![forbid(unsafe_code)]

//! Full-source queries keep bounded windows, global IDs and original bytes.
use fcb_analysis::symbols::{CapturedSymbols, SymbolError, SymbolLanguage, SymbolNameMode};
use fcb_core::{ArenaOwnerId, ByteLength, FileId, QueryGeneration, ResourceAllocationId,
    ResourceBudget, SourceRevision};
use fcb_source::CaptureRequest;

fn owner() -> ArenaOwnerId { ArenaOwnerId::new(9541).unwrap() }
fn request() -> CaptureRequest {
    CaptureRequest::new(FileId::new(owner(), 1).unwrap(), SourceRevision::new(owner(), 1).unwrap()).unwrap()
}
fn generation() -> QueryGeneration { QueryGeneration::new(owner(), 1).unwrap() }
fn budget() -> ResourceBudget {
    ResourceBudget::new(owner(), ByteLength::new(256 * 1024 * 1024)).unwrap()
}
#[allow(clippy::too_many_arguments)]
fn window<'source>(source: &'source [u8], language: SymbolLanguage, needle: &str,
    mode: SymbolNameMode, sensitive: bool, limit: usize, skip: u64,
    budget: &ResourceBudget, allocation: u64) -> CapturedSymbols<'source> {
    CapturedSymbols::build_matching_window(source, request(), generation(), language, None,
        needle, mode, sensitive, limit, skip, budget, ResourceAllocationId::new(allocation).unwrap(),
        || false).unwrap()
}
fn utf16(text: &str, little: bool) -> Vec<u8> {
    let mut bytes = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&if little { unit.to_le_bytes() } else { unit.to_be_bytes() });
    }
    bytes
}
fn late_source(language: SymbolLanguage) -> (String, &'static str) {
    let mut source = String::new();
    for index in 0..4200 {
        source.push_str(&match language {
            SymbolLanguage::Rust => format!("fn filler{index}() {{}}\n"),
            SymbolLanguage::Python => format!("def filler{index}(): pass\n"),
            SymbolLanguage::Go => format!("func filler{index}() {{}}\n"),
            SymbolLanguage::Cpp => format!("void filler{index}() {{}}\n"),
            _ => format!("function filler{index}() {{}}\n"),
        });
    }
    let (tail, qualified) = match language {
        SymbolLanguage::Rust => ("mod Later { fn target() {} }\n", "Later::target"),
        SymbolLanguage::Python => ("class Later:\n    def target(self): pass\n", "Later.target"),
        SymbolLanguage::Go => ("type Later struct { target int }\n", "Later.target"),
        SymbolLanguage::Cpp => ("namespace Later { void target() {} }\n", "Later::target"),
        _ => ("class Later { target() {} }\n", "Later.target"),
    };
    source.push_str(tail);
    (source, qualified)
}

#[test]
fn late_queries_keep_global_ids_skipped_ancestors_and_original_utf16_ranges() {
    for language in [SymbolLanguage::Rust, SymbolLanguage::Python, SymbolLanguage::JavaScript,
        SymbolLanguage::TypeScript, SymbolLanguage::Jsx, SymbolLanguage::Tsx,
        SymbolLanguage::Go, SymbolLanguage::Cpp] {
        let (text, qualified) = late_source(language);
        for (index, source) in [text.as_bytes().to_vec(), utf16(&text, true), utf16(&text, false)]
            .iter().enumerate() {
            let budget = budget();
            let symbols = window(source, language, qualified, SymbolNameMode::Exact, true, 1, 0, &budget, 1);
            assert!(symbols.scan_complete());
            assert!(!symbols.output_limited());
            assert_eq!(symbols.total_candidates_seen(), 4202, "{language:?}");
            assert_eq!(symbols.total_matches_counted(), 1);
            assert!(!symbols.no_recognized_declarations());
            assert_eq!(symbols.candidates().len(), 1);
            let candidate = &symbols.candidates()[0];
            assert_eq!(candidate.id(), 4202);
            assert_eq!(candidate.parent_id(), Some(4201));
            assert!(candidate.id() <= source.len() as u64);
            assert!(symbols.candidate(4201).is_none());
            assert!(symbols.candidate(1).is_none());
            let mut label = [0u8; 64];
            assert_eq!(symbols.qualified_name(4202, || false).unwrap().unwrap().copy_to(&mut label),
                Some(qualified));
            let expected = if index == 0 { b"target".to_vec() }
                else { utf16("target", index == 1)[2..].to_vec() };
            assert_eq!(symbols.name_bytes(4202).unwrap().unwrap(), expected);
            assert!(!symbols.source_bytes(4202).unwrap().is_empty());
            assert!(budget.accounting().managed().get() < 4096,
                "A one-row result must not retain thousands of declarations");
            drop(symbols);
            assert_eq!(budget.accounting().reserved().get(), 0);
        }
    }
}

#[test]
fn legacy_prefix_identity_and_matching_window_counts_are_separate() {
    for language in [SymbolLanguage::Rust, SymbolLanguage::Python, SymbolLanguage::JavaScript,
        SymbolLanguage::Go, SymbolLanguage::Cpp] {
        let (text, _) = late_source(language);
        let budget = budget();
        let legacy = CapturedSymbols::build(text.as_bytes(), request(), generation(), language, None,
            4, &budget, ResourceAllocationId::new(1).unwrap(), || false).unwrap();
        let all = window(text.as_bytes(), language, "", SymbolNameMode::Exact, true, 4, 0, &budget, 2);
        assert!(legacy.output_limited());
        assert!(!legacy.scan_complete());
        assert!(all.output_limited());
        assert!(all.scan_complete());
        assert_eq!(all.total_candidates_seen(), 4202);
        assert_eq!(all.total_matches_counted(), 4202);
        for (new, old) in all.candidates().iter().zip(legacy.candidates()) {
            assert_eq!((new.id(), new.parent_id(), new.depth(), new.name(), new.kind(), new.line()),
                (old.id(), old.parent_id(), old.depth(), old.name(), old.kind(), old.line()));
            assert_eq!(new.name_range(), old.name_range());
            assert_eq!(new.original_range(), old.original_range());
        }
        drop(all);
        drop(legacy);
        let page = window(text.as_bytes(), language, "FILLER", SymbolNameMode::Prefix,
            false, 2, 4198, &budget, 1);
        assert_eq!(page.total_matches_counted(), 4200);
        assert_eq!(page.candidates().iter().map(|row| row.id()).collect::<Vec<_>>(), [4199, 4200]);
        assert!(!page.output_limited());
        drop(page);
        for (limit, skip, limited) in [(0, 0, true), (2, u64::MAX, false)] {
            let count = window(text.as_bytes(), language, "filler", SymbolNameMode::Prefix,
                true, limit, skip, &budget, 1);
            assert!(count.scan_complete());
            assert_eq!(count.total_candidates_seen(), 4202);
            assert_eq!(count.total_matches_counted(), 4200);
            assert!(count.candidates().is_empty());
            assert_eq!(count.output_limited(), limited);
            assert!(!count.no_recognized_declarations());
        }
        let absent = window(text.as_bytes(), language, "absent", SymbolNameMode::Exact,
            true, 1, 0, &budget, 1);
        assert_eq!(absent.total_matches_counted(), 0);
        assert!(!absent.no_recognized_declarations());
    }
}

#[test]
fn retained_python_ranges_close_after_omitted_children_and_ancestors() {
    let source = b"class Outer:\n    class Inner:\n        def target(self):\n            return 7\n        def ignored(self): pass\n    def sibling(self): pass\ndef outside(): pass\n";
    let budget = budget();
    let target = window(source, SymbolLanguage::Python, "Inner.target", SymbolNameMode::Exact,
        true, 1, 0, &budget, 1);
    assert_eq!(target.candidates()[0].id(), 3);
    assert_eq!(target.candidates()[0].parent_id(), Some(2));
    assert_eq!(target.source_bytes(3).unwrap(), b"def target(self):\n            return 7");
    let mut label = [0u8; 64];
    assert_eq!(target.qualified_name(3, || false).unwrap().unwrap().copy_to(&mut label),
        Some("Outer.Inner.target"));
    drop(target);
    let inner = window(source, SymbolLanguage::Python, "Inner", SymbolNameMode::Exact,
        true, 1, 0, &budget, 1);
    assert_eq!(inner.candidates()[0].id(), 2);
    assert!(inner.source_bytes(2).unwrap().ends_with(b"def ignored(self): pass"));
    assert_eq!(inner.total_candidates_seen(), 6);
    assert!(inner.scan_complete());
}

#[test]
fn rust_impl_and_go_receiver_qualification_are_available_before_row_retention() {
    let rust = b"mod outer { struct Box; impl Box { fn target() {} } impl UnknownTrait for Box { fn opaque() {} } }";
    let budget = budget();
    let target = window(rust, SymbolLanguage::Rust, "outer::Box::target", SymbolNameMode::Exact,
        true, 1, 0, &budget, 1);
    assert_eq!(target.candidates()[0].id(), 4);
    let mut name = [0u8; 64];
    assert_eq!(target.qualified_name(4, || false).unwrap().unwrap().copy_to(&mut name),
        Some("outer::Box::target"));
    drop(target);
    let opaque = window(rust, SymbolLanguage::Rust, "Box::opaque", SymbolNameMode::Exact,
        true, 1, 0, &budget, 1);
    assert_eq!(opaque.total_matches_counted(), 0);
    drop(opaque);
    let mut go = "func filler() {}\n".repeat(4200);
    go.push_str("type Box[T any] struct { Value T }\nfunc (b *Box[T]) Target() T { return b.Value }\n");
    let receiver = window(go.as_bytes(), SymbolLanguage::Go, "box.arget", SymbolNameMode::Contains,
        false, 1, 0, &budget, 1);
    assert_eq!(receiver.total_candidates_seen(), 4203);
    assert_eq!(receiver.total_matches_counted(), 1);
    assert_eq!(receiver.candidates()[0].id(), 4203);
    assert_eq!(receiver.candidates()[0].parent_id(), None);
    assert_eq!(receiver.candidates()[0].declared_go_receiver().unwrap().0, "Box");
    let qualified = receiver.qualified_name(4203, || false).unwrap().unwrap();
    assert_eq!(qualified.basis(), "go-declared-receiver-v1");
    assert_eq!(qualified.copy_to(&mut name), Some("Box.Target"));
}

#[test]
fn cpp_macro_merge_keeps_global_ordinals_and_open_namespace_evidence() {
    let mut source = String::new();
    for index in 0..4200 { source.push_str(&format!("#define FILLER_{index} {index}\n")); }
    source.push_str("namespace Later {\n#define INSIDE 1\nvoid target() {}\n}\n#define FINAL 2\n");
    let budget = budget();
    let target = window(source.as_bytes(), SymbolLanguage::Cpp, "Later::target", SymbolNameMode::Exact,
        true, 1, 0, &budget, 1);
    assert_eq!(target.total_candidates_seen(), 4204);
    assert_eq!(target.total_matches_counted(), 1);
    assert_eq!(target.candidates()[0].id(), 4203);
    assert_eq!(target.candidates()[0].parent_id(), Some(4201));
    assert_eq!(target.name_bytes(4203).unwrap().unwrap(), b"target");
    drop(target);
    let page = window(source.as_bytes(), SymbolLanguage::Cpp, "", SymbolNameMode::Exact,
        true, 4, 4200, &budget, 1);
    assert_eq!(page.candidates().iter().map(|row| (row.id(), row.name(), row.parent_id()))
        .collect::<Vec<_>>(), [(4201, "Later", None), (4202, "INSIDE", None),
        (4203, "target", Some(4201)), (4204, "FINAL", None)]);
    drop(page);
    let short = b"#define FIRST 1\nnamespace N {\n#define INNER 2\nvoid target() {}\n}\n#define LAST 3\n";
    let legacy = CapturedSymbols::build(short, request(), generation(), SymbolLanguage::Cpp, None,
        4, &budget, ResourceAllocationId::new(1).unwrap(), || false).unwrap();
    let query = window(short, SymbolLanguage::Cpp, "", SymbolNameMode::Exact, true, 4, 0, &budget, 2);
    for (old, new) in legacy.candidates().iter().zip(query.candidates()) {
        assert_eq!((old.id(), old.parent_id(), old.name(), old.original_range()),
            (new.id(), new.parent_id(), new.name(), new.original_range()));
    }
}

#[test]
fn completed_window_still_rejects_late_malformed_suites_and_cancellation() {
    let mut python = "def filler(): pass\n".repeat(4200);
    python.push_str("def missing_body():\n");
    let budget = budget();
    assert!(matches!(CapturedSymbols::build_matching_window(python.as_bytes(), request(), generation(),
        SymbolLanguage::Python, None, "filler", SymbolNameMode::Exact, true, 1, 0,
        &budget, ResourceAllocationId::new(1).unwrap(), || false), Err(SymbolError::InvalidEvidence)));
    assert_eq!(budget.accounting().reserved().get(), 0);
    let (rust, _) = late_source(SymbolLanguage::Rust);
    let mut polls = 0;
    let baseline = CapturedSymbols::build_matching_window(rust.as_bytes(), request(), generation(),
        SymbolLanguage::Rust, None, "filler0", SymbolNameMode::Exact, true, 1, 0,
        &budget, ResourceAllocationId::new(1).unwrap(), || { polls += 1; false }).unwrap();
    assert!(baseline.scan_complete());
    assert!(polls > 20);
    drop(baseline);
    let cancel_at = polls - 10;
    let mut canceled_polls = 0;
    assert!(matches!(CapturedSymbols::build_matching_window(rust.as_bytes(), request(), generation(),
        SymbolLanguage::Rust, None, "filler0", SymbolNameMode::Exact, true, 1, 0,
        &budget, ResourceAllocationId::new(1).unwrap(), || {
            canceled_polls += 1;
            canceled_polls == cancel_at
        }), Err(SymbolError::Canceled)));
    assert_eq!(canceled_polls, cancel_at);
    assert_eq!(budget.accounting().reserved().get(), 0);
}

#[test]
fn ordinary_large_sources_fit_existing_admission_and_sparse_names_share_storage() {
    let mut source = b"/*".to_vec();
    source.resize(1024 * 1024 - 80, b'x');
    source.extend_from_slice(b"*/\nmod Later { fn target() {} }\n");
    let budget = ResourceBudget::new(owner(), ByteLength::new(192 * 1024 * 1024)).unwrap();
    let symbols = window(&source, SymbolLanguage::Rust, "Later::target", SymbolNameMode::Exact,
        true, 1, 0, &budget, 1);
    assert_eq!(symbols.total_candidates_seen(), 2);
    assert_eq!(symbols.total_matches_counted(), 1);
    assert!(budget.accounting().managed().get() < 4096);
    assert!(budget.accounting().peak_reserved().get() < 192 * 1024 * 1024);
    drop(symbols);
    assert_eq!(budget.accounting().reserved().get(), 0);

    let label = "P".repeat(4096);
    let mut source = format!("mod {label} {{ ");
    for index in 0..1000 { source.push_str(&format!("fn hit{index}() {{}} ")); }
    source.push('}');
    let symbols = window(source.as_bytes(), SymbolLanguage::Rust, "hit", SymbolNameMode::Prefix,
        true, 1000, 0, &budget, 1);
    assert_eq!(symbols.total_matches_counted(), 1000);
    assert!(symbols.scan_complete());
    assert!(budget.accounting().managed().get() < 1024 * 1024,
        "The same 4KiB ancestor must not be copied into every retained result");
}
