#![forbid(unsafe_code)]

//! Query windows use the production recognizers and independent original-byte
//! expectations, including lexical parents omitted from the retained page.
use fcb_analysis::symbols::{CapturedSymbols, SymbolCandidate, SymbolLanguage, SymbolNameMode};
use fcb_core::{ArenaOwnerId, ByteLength, FileId, QueryGeneration, ResourceAllocationId,
    ResourceBudget, SourceRevision};
use fcb_source::CaptureRequest;

fn owner() -> ArenaOwnerId { ArenaOwnerId::new(9537).unwrap() }
fn request() -> CaptureRequest {
    CaptureRequest::new(FileId::new(owner(), 1).unwrap(), SourceRevision::new(owner(), 1).unwrap()).unwrap()
}
fn generation() -> QueryGeneration { QueryGeneration::new(owner(), 1).unwrap() }
fn budget() -> ResourceBudget {
    ResourceBudget::new(owner(), ByteLength::new(256 * 1024 * 1024)).unwrap()
}
fn utf16(text: &str, little: bool) -> Vec<u8> {
    let mut bytes = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&if little { unit.to_le_bytes() } else { unit.to_be_bytes() });
    }
    bytes
}
#[allow(clippy::too_many_arguments)]
fn window<'source>(source: &'source [u8], language: SymbolLanguage, needle: &str,
    mode: SymbolNameMode, limit: usize, skip: u64, budget: &ResourceBudget, allocation: u64)
    -> CapturedSymbols<'source> {
    CapturedSymbols::build_matching_window(source, request(), generation(), language, None,
        needle, mode, true, limit, skip, budget, ResourceAllocationId::new(allocation).unwrap(),
        || false).unwrap()
}
fn late_source(language: SymbolLanguage) -> (String, &'static str, u64) {
    let mut source = if language == SymbolLanguage::CSharp { "namespace Root;\n".to_owned() }
        else { String::new() };
    for ordinal in 0..4200 {
        source.push_str(&match language {
            SymbolLanguage::Swift => format!("func filler{ordinal}() {{}}\n"),
            _ => format!("class Filler{ordinal} {{}}\n"),
        });
    }
    source.push_str(match language {
        SymbolLanguage::Swift => "class Browser { func target() {} }\n",
        _ => "class Browser { void target() {} }\n",
    });
    if language == SymbolLanguage::CSharp { (source, "Root.Browser.target", 4203) }
    else { (source, "Browser.target", 4202) }
}

#[test]
fn sparse_parent_evidence_preserves_worker_transfer_traits() {
    fn require_send_sync<T: Send + Sync>() {}
    require_send_sync::<SymbolCandidate>();
    require_send_sync::<CapturedSymbols<'static>>();
}

#[test]
fn late_swift_java_and_csharp_queries_keep_unretained_parents_and_exact_utf16_names() {
    for language in [SymbolLanguage::Swift, SymbolLanguage::Java, SymbolLanguage::CSharp] {
        let (text, name, ordinal) = late_source(language);
        let sources = [text.as_bytes().to_vec(), utf16(&text, true), utf16(&text, false)];
        for (encoding, source) in sources.iter().enumerate() {
            let budget = budget();
            let symbols = window(source, language, name, SymbolNameMode::Exact, 1, 0, &budget, 1);
            assert!(symbols.scan_complete());
            assert!(!symbols.output_limited());
            assert_eq!(symbols.total_candidates_seen(), ordinal);
            assert_eq!(symbols.total_matches_counted(), 1);
            assert_eq!(symbols.candidates().len(), 1);
            let candidate = &symbols.candidates()[0];
            assert_eq!(candidate.id(), ordinal);
            assert_eq!(candidate.parent_id(), Some(ordinal - 1));
            assert!(symbols.candidate(ordinal - 1).is_none(), "Qualification must not retain the whole parent inventory");
            assert!(symbols.candidate(1).is_none(), "Global ordinals are not indexes into the sparse result page");
            let qualified = symbols.qualified_name(ordinal, || false).unwrap().unwrap();
            let mut label = [0u8; 128];
            assert_eq!(qualified.copy_to(&mut label), Some(name));
            let expected = if encoding == 0 { b"target".to_vec() }
                else { utf16("target", encoding == 1)[2..].to_vec() };
            assert_eq!(symbols.name_bytes(ordinal).unwrap().unwrap(), expected);
            assert!(symbols.source_bytes(ordinal).unwrap().len() > expected.len());
            drop(symbols);
            assert_eq!(budget.accounting().reserved().get(), 0);
        }
    }
}

#[test]
fn query_windows_preserve_legacy_prefix_ids_and_count_without_retaining_rows() {
    for language in [SymbolLanguage::Swift, SymbolLanguage::Java, SymbolLanguage::CSharp] {
        let (text, name, total) = late_source(language);
        let source = text.as_bytes();
        let budget = budget();
        let legacy = CapturedSymbols::build(source, request(), generation(), language, None,
            4, &budget, ResourceAllocationId::new(1).unwrap(), || false).unwrap();
        let first = window(source, language, "", SymbolNameMode::Exact, 4, 0, &budget, 2);
        assert!(legacy.output_limited());
        assert!(first.output_limited());
        assert!(first.scan_complete());
        assert_eq!(first.total_matches_counted(), total);
        assert_eq!(first.candidates().len(), legacy.candidates().len());
        for (new, old) in first.candidates().iter().zip(legacy.candidates()) {
            assert_eq!(new.id(), old.id());
            assert_eq!(new.parent_id(), old.parent_id());
            assert_eq!(new.depth(), old.depth());
            assert_eq!(new.name(), old.name());
            assert_eq!(new.kind(), old.kind());
            assert_eq!(new.name_range(), old.name_range());
            assert_eq!(new.original_range(), old.original_range());
        }
        drop(first);
        drop(legacy);
        for (limit, skip) in [(0, 0), (1, 1), (1, u64::MAX)] {
            let count = window(source, language, name, SymbolNameMode::Exact, limit, skip, &budget, 1);
            assert!(count.scan_complete());
            assert_eq!(count.total_candidates_seen(), total);
            assert_eq!(count.total_matches_counted(), 1);
            assert!(count.candidates().is_empty());
        }
        assert_eq!(budget.accounting().reserved().get(), 0);
    }
}

#[test]
fn late_prefix_windows_count_only_matching_declarations_and_preserve_global_ids() {
    for language in [SymbolLanguage::Swift, SymbolLanguage::Java, SymbolLanguage::CSharp] {
        let (mut text, _, before) = late_source(language);
        for ordinal in 0..4 {
            text.push_str(&match language {
                SymbolLanguage::Swift => format!("func Page{ordinal}() {{}}\n"),
                _ => format!("class Page{ordinal} {{}}\n"),
            });
        }
        let budget = budget();
        for skip in [0, 2, 4, u64::MAX] {
            let symbols = window(text.as_bytes(), language, "Page", SymbolNameMode::Prefix,
                2, skip, &budget, 1);
            assert!(symbols.scan_complete());
            assert_eq!(symbols.total_candidates_seen(), before + 4);
            assert_eq!(symbols.total_matches_counted(), 4);
            let expected = if skip < 4 { 2 } else { 0 };
            assert_eq!(symbols.candidates().len(), expected);
            for (index, candidate) in symbols.candidates().iter().enumerate() {
                assert_eq!(candidate.id(), before + skip + index as u64 + 1);
                assert_eq!(candidate.name(), format!("Page{}", skip + index as u64));
            }
        }
        assert_eq!(budget.accounting().reserved().get(), 0);
    }
}
