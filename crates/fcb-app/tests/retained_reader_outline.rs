#![forbid(unsafe_code)]
#![cfg(unix)]

//! Actual extraction, retained source, and ordinary reader-selection workflows.
//! No native rendering or compiler-semantic qualification is asserted here.
use std::{fs, path::{Path, PathBuf}, sync::atomic::{AtomicU64, Ordering}};
use fcb::{ArenaOwnerId, ByteRange};
use fcb::search::{SymbolLanguage, SymbolNameMode, SymbolError, MAX_SYMBOL_SOURCE_BYTES};
use fcb_app::{EXIT_OK, EXIT_PARTIAL};
use fcb_app::host::reader::{ReaderSession, ReaderSessionError, ReaderOutlineOptions,
    MAX_READER_SYMBOL_QUERY_BYTES, MAX_READER_SYMBOL_PAGE};

fn reader(bytes: &[u8]) -> ReaderSession {
    ReaderSession::from_bytes(ArenaOwnerId::new(9301).unwrap(), Path::new("source.rs"), bytes, || false).unwrap()
}
fn prepare(reader: &mut ReaderSession, generation: u64) {
    reader.prepare_outline(generation, ReaderOutlineOptions::default(), || false).unwrap();
}
fn id(reader: &mut ReaderSession, generation: u64, name: &str) -> u64 {
    let response = reader.symbol_page(generation, name, SymbolNameMode::Exact, 0, 128, || false).unwrap();
    assert!(response.as_str().contains("\"matched_symbols\":\"1\""), "{}", response.as_str());
    response.as_str().split("\"symbol_id\":\"").nth(1).unwrap().split('"').next().unwrap().parse().unwrap()
}
fn bytes(reader: &ReaderSession, range: ByteRange) -> &[u8] {
    &reader.capture().bytes()[range.start().get() as usize..range.end().get() as usize]
}
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() }
fn fixture() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!("fcb-outline-{}-{}-{}", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&path).unwrap(); path
}

#[test]
fn outline_filter_jump_and_copy_use_one_retained_capture() {
    let source = b"fn first() {}\nfn second() {}\n";
    let mut r = reader(source); let address = r.capture().bytes().as_ptr();
    let out = r.prepare_outline(1, Default::default(), || false).unwrap();
    assert_eq!(out.exit_code(), EXIT_OK);
    assert!(out.as_str().contains("\"retained_symbols\":\"2\""));
    assert!(out.as_str().contains("\"semantic_complete\":false"));
    let second = id(&mut r, 1, "second");
    let selected = r.symbol_range(1, second, false).unwrap();
    assert_eq!(bytes(&r, selected), b"second");
    let window = r.symbol_window(1, second, 128, || false).unwrap();
    assert!(window.as_str().contains("\"selection_namespace\":\"outline\""));
    assert!(window.as_str().contains("\"window_utf8_range\":{\"start\":\"17\",\"end\":\"23\"}"));
    assert!(window.as_str().contains("\"declaration_line\":\"2\""));
    assert!(!window.as_str().contains("\"query_generation\":"));
    let copied = r.copy_symbol(1, second, false, || false).unwrap();
    assert!(copied.as_str().contains("\"original_hex\":\"7365636f6e64\""));
    let evidence = r.symbol_range(1, second, true).unwrap();
    assert!(evidence.start() <= selected.start() && evidence.end() >= selected.end());
    assert!(r.copy_symbol(1, second, true, || false).unwrap().as_str().contains(&format!("\"original_hex\":\"{}\"", hex(bytes(&r, evidence)))));
    assert_eq!(r.capture().bytes().as_ptr(), address);
    assert!(copied.as_str().contains("\"additional_source_bytes_read\":\"0\""));
}

#[test]
fn structural_navigation_survives_live_edit_rename_and_disappearance() {
    let root = fixture(); let path = root.join("source.rs");
    fs::write(&path, b"fn original() {}\n").unwrap();
    let mut r = ReaderSession::open(ArenaOwnerId::new(9302).unwrap(), &path, 1024, || false).unwrap();
    fs::write(&path, b"fn replacement() {}\n").unwrap();
    fs::rename(&path, root.join("moved.rs")).unwrap();
    prepare(&mut r, 1);
    let original = id(&mut r, 1, "original");
    assert_eq!(bytes(&r, r.symbol_range(1, original, false).unwrap()), b"original");
    assert!(r.symbol_window(1, original, 100, || false).unwrap().as_str().contains("fn original() {}"));
    let absent = r.symbol_page(1, "replacement", SymbolNameMode::Exact, 0, 10, || false).unwrap();
    assert!(absent.as_str().contains("\"matched_symbols\":\"0\""));
}

#[test]
fn utf16_both_endiannesses_keep_name_selection_in_original_and_window_domains() {
    for little in [true, false] {
        let encode = |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(|u| if little { u.to_le_bytes() } else { u.to_be_bytes() }).collect() };
        let source = encode("\u{feff}// 🦀\r\nfn target() {}\r\n");
        let expected = encode("target"); let mut r = reader(&source); prepare(&mut r, 1);
        let target = id(&mut r, 1, "target");
        let selected = r.symbol_range(1, target, false).unwrap();
        assert_eq!(bytes(&r, selected), expected);
        assert_eq!(selected.len().get(), 12);
        let window = r.symbol_window(1, target, 0, || false).unwrap();
        assert!(window.as_str().contains("window_utf8_range"));
        assert!(window.as_str().contains(&format!("\"original_hex\":\"{}\"", hex(&expected))));
        assert!(window.as_str().contains("\"outline_generation\":\"1\""));
    }
}

#[test]
fn filters_preserve_outline_ids_and_are_explicitly_case_sensitive() {
    let mut r = reader(b"fn alpha() {}\nfn alphabet() {}\nfn beta() {}\n"); prepare(&mut r, 1);
    let alphabet = id(&mut r, 1, "alphabet");
    let prefix = r.symbol_page(1, "alph", SymbolNameMode::Prefix, 1, 1, || false).unwrap();
    assert!(prefix.as_str().contains(&format!("\"symbol_id\":\"{alphabet}\"")));
    assert!(prefix.as_str().contains("\"matched_symbols\":\"2\""));
    let contains = r.symbol_page(1, "pha", SymbolNameMode::Contains, 0, 10, || false).unwrap();
    assert!(contains.as_str().contains("\"matched_symbols\":\"2\""));
    let upper = r.symbol_page(1, "ALPHA", SymbolNameMode::Exact, 0, 10, || false).unwrap();
    assert!(upper.as_str().contains("\"matched_symbols\":\"0\""));
    assert_eq!(id(&mut r, 1, "alphabet"), alphabet);
}

#[test]
fn paging_does_not_reextract_or_renumber_candidates() {
    let source: String = (0..80).map(|n| format!("fn item_{n}() {{}}\n")).collect();
    let mut r = reader(source.as_bytes());
    let first = r.prepare_outline(1, Default::default(), || false).unwrap();
    assert!(first.as_str().contains("\"next_offset\":\"64\""));
    let page = r.symbol_page(1, "", SymbolNameMode::Exact, 64, 128, || false).unwrap();
    assert_eq!(page.as_str().matches("\"symbol_id\":").count(), 16);
    assert!(page.as_str().contains("\"symbol_id\":\"65\""));
    assert!(page.as_str().contains("\"next_offset\":null"));
    assert!(r.symbol_page(1, "", SymbolNameMode::Exact, 80, 1, || false).unwrap().as_str().contains("\"symbols\":[]"));
    assert!(r.symbol_page(1, "", SymbolNameMode::Exact, 81, 1, || false).is_err());
}

#[test]
fn limited_inventory_does_not_claim_an_exhaustive_negative() {
    let mut r = reader(b"fn alpha() {}\nfn beta() {}\n");
    let out = r.prepare_outline(1, ReaderOutlineOptions { max_items: 1, ..Default::default() }, || false).unwrap();
    assert_eq!(out.exit_code(), EXIT_PARTIAL);
    assert!(out.as_str().contains("\"output_limited\":true"));
    let result = r.symbol_page(1, "beta", SymbolNameMode::Exact, 0, 10, || false).unwrap();
    assert_eq!(result.exit_code(), EXIT_PARTIAL);
    assert!(result.as_str().contains("\"count_basis\":\"retained-candidates\""));
    assert!(result.as_str().contains("\"semantic_complete\":false"));
}

#[test]
fn failed_replacement_and_canceled_clear_keep_old_outline() {
    let mut r = reader(b"fn retained() {}\n"); prepare(&mut r, 1);
    let symbol = id(&mut r, 1, "retained");
    assert!(r.prepare_outline(2, ReaderOutlineOptions { max_items: 0, ..Default::default() }, || false).is_err());
    assert_eq!(r.outline_generation(), Some(1));
    assert!(r.prepare_outline(2, Default::default(), || false).is_err());
    assert!(r.clear_outline(3, || true).is_err());
    assert!(r.copy_symbol(1, symbol, false, || false).is_ok());
    prepare(&mut r, 4);
    assert_eq!(r.symbol_range(1, symbol, false).err(), Some(ReaderSessionError::Symbol(SymbolError::StaleQuery)));
}

#[test]
fn every_observed_cancellation_boundary_preserves_published_outline() {
    let source = b"fn one() {}\nfn two() {}\n";
    let mut probe = reader(source); prepare(&mut probe, 1);
    let mut checks = 0;
    probe.prepare_outline(2, Default::default(), || { checks += 1; false }).unwrap();
    assert!(checks > 0);
    for cancel_at in 1..=checks {
        let mut r = reader(source); prepare(&mut r, 1); let mut visited = 0;
        let result = r.prepare_outline(2, Default::default(), || { visited += 1; visited == cancel_at });
        assert!(result.is_err(), "cancellation checkpoint {cancel_at}");
        assert_eq!(r.outline_generation(), Some(1));
        assert!(r.copy_symbol(1, 1, false, || false).is_ok());
    }
}

#[test]
fn search_and_outline_generations_and_selections_are_independent() {
    let mut r = reader(b"fn target() {}\n");
    r.search(1, "target", 10, 1024, || false).unwrap(); prepare(&mut r, 1);
    let symbol = id(&mut r, 1, "target");
    assert_eq!(r.hit_range(1, 0).unwrap(), r.symbol_range(1, symbol, false).unwrap());
    let symbol_window = r.symbol_window(1, symbol, 0, || false).unwrap();
    let hit_window = r.hit_window(1, 0, 0, || false).unwrap();
    assert!(!symbol_window.as_str().contains("\"query_generation\":"));
    assert!(!hit_window.as_str().contains("\"outline_generation\":"));
    r.clear_outline(2, || false).unwrap();
    assert_eq!(r.outline_generation(), None); assert_eq!(r.accepted_generation(), Some(1));
    assert!(r.copy_hit(1, 0, || false).is_ok());
    assert_eq!(r.symbol_range(1, symbol, false).err(), Some(ReaderSessionError::MissingOutline));
    prepare(&mut r, 3);
    r.search(2, "fn", 10, 1024, || false).unwrap();
    assert!(r.copy_symbol(3, symbol, false, || false).is_ok());
}

#[test]
fn extractor_refusals_leave_large_and_malformed_sources_readable() {
    let mut source = b"fn real() {}\n".to_vec(); source.resize(MAX_SYMBOL_SOURCE_BYTES + 1, b' ');
    let mut r = reader(&source);
    assert_eq!(r.prepare_outline(1, Default::default(), || false).err(), Some(ReaderSessionError::Symbol(SymbolError::SourceLimit)));
    assert!(r.read_window(0, 128, || false).is_ok());
    assert!(r.search(1, "real", 10, source.len() as u64, || false).is_ok());
    let mut bad = reader(b"fn bad() {}\n\xff");
    assert!(bad.prepare_outline(1, Default::default(), || false).is_err());
    assert!(bad.copy_range(0, bad.capture().bytes().len() as u64, || false).is_ok());
}

#[test]
fn unsupported_language_never_becomes_an_empty_successful_outline() {
    let mut r = ReaderSession::from_bytes(ArenaOwnerId::new(9303).unwrap(), Path::new("README.md"), b"fn named() {}\n", || false).unwrap();
    assert_eq!(r.prepare_outline(1, Default::default(), || false).err(), Some(ReaderSessionError::UnsupportedOutlineLanguage));
    r.prepare_outline(2, ReaderOutlineOptions { language: Some(SymbolLanguage::Rust), ..Default::default() }, || false).unwrap();
    assert!(r.copy_symbol(2, 1, false, || false).is_ok());
}

#[test]
fn native_non_utf8_label_can_infer_an_ascii_language_suffix() {
    use std::os::unix::ffi::OsStringExt;
    let path = PathBuf::from(std::ffi::OsString::from_vec(b"raw-\xff\n.RS".to_vec()));
    let mut r = ReaderSession::from_bytes(ArenaOwnerId::new(9304).unwrap(), &path, b"fn raw() {}\n", || false).unwrap();
    let out = r.prepare_outline(1, Default::default(), || false).unwrap();
    assert!(out.as_str().contains("7261772dff0a2e5253"));
    assert!(out.as_str().contains("\"language\":\"rust\""));
    assert_eq!(bytes(&r, r.symbol_range(1, 1, false).unwrap()), b"raw");
}

#[test]
fn invalid_ids_pages_and_exhausted_generations_never_alias() {
    let mut r = reader(b"fn last() {}\n"); prepare(&mut r, u64::MAX);
    for invalid in [0, 2, u64::MAX] { assert!(r.symbol_range(u64::MAX, invalid, false).is_err()); }
    assert!(r.prepare_outline(0, Default::default(), || false).is_err());
    assert!(r.clear_outline(u64::MAX, || false).is_err());
    assert!(r.symbol_page(u64::MAX, "", SymbolNameMode::Exact, 0, MAX_READER_SYMBOL_PAGE + 1, || false).is_err());
    assert!(r.symbol_page(u64::MAX, &"x".repeat(MAX_READER_SYMBOL_QUERY_BYTES + 1), SymbolNameMode::Exact, 0, 10, || false).is_err());
    assert!(r.copy_symbol(u64::MAX, 1, false, || false).is_ok());
}

#[test]
fn response_ownership_and_absent_candidates_do_not_claim_semantic_completeness() {
    let mut r = reader(b"fn kept() {}\n");
    let outline = r.prepare_outline(1, Default::default(), || false).unwrap();
    let copy = r.copy_symbol(1, 1, false, || false).unwrap();
    r.clear_outline(2, || false).unwrap(); drop(r);
    assert!(outline.as_str().contains("kept")); assert!(copy.as_str().contains("6b657074"));
    let mut empty = reader(b"");
    let out = empty.prepare_outline(1, Default::default(), || false).unwrap();
    assert!(out.as_str().contains("\"retained_symbols\":\"0\""));
    assert!(out.as_str().contains("\"semantic_complete\":false"));
}


#[test]
fn swift_outline_inference_override_filter_and_copy_preserve_the_retained_capture() {
    let text = "// 😀\r\nactor Loader {\r\n    func `repeat`() {}\r\n}\n";
    for little in [true, false] {
        let encode = |s: &str| -> Vec<u8> { s.encode_utf16().flat_map(|unit|
            if little { unit.to_le_bytes() } else { unit.to_be_bytes() }).collect() };
        let mut source = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
        source.extend_from_slice(&encode(text));
        let mut r = ReaderSession::from_bytes(ArenaOwnerId::new(9311).unwrap(),
            Path::new("Loader.SWIFT"), &source, || false).unwrap();
        let address = r.capture().bytes().as_ptr();
        let outline = r.prepare_outline(1, Default::default(), || false).unwrap();
        assert_eq!(outline.exit_code(), EXIT_OK);
        assert!(outline.as_str().contains("\"language\":\"swift\""));
        assert!(outline.as_str().contains("\"kind\":\"actor\""));
        assert!(outline.as_str().contains("\"semantic_complete\":false"));
        let target = id(&mut r, 1, "repeat");
        let selected = r.symbol_range(1, target, false).unwrap();
        assert_eq!(bytes(&r, selected), encode("repeat"));
        let page = r.symbol_window(1, target, 256, || false).unwrap();
        assert!(page.as_str().contains("\"declaration_line\":\"3\""));
        assert!(page.as_str().contains("\"selection_namespace\":\"outline\""));
        let copied = r.copy_symbol(1, target, false, || false).unwrap();
        assert!(copied.as_str().contains(&format!("\"original_hex\":\"{}\"", hex(&encode("repeat")))));
        assert!(copied.as_str().contains("\"additional_source_bytes_read\":\"0\""));
        assert_eq!(r.capture().bytes().as_ptr(), address);
        r.prepare_outline(2, ReaderOutlineOptions { language: Some(SymbolLanguage::Swift),
            ..Default::default() }, || false).unwrap();
        let replacement = id(&mut r, 2, "repeat");
        assert_eq!(bytes(&r, r.symbol_range(2, replacement, false).unwrap()), encode("repeat"));
        assert_eq!(r.symbol_range(1, target, false).err(),
            Some(ReaderSessionError::Symbol(SymbolError::StaleQuery)));
    }
}

#[test]
fn malformed_swift_outline_refusal_preserves_source_reading() {
    let source = b"struct Incomplete { func kept() {}";
    let mut r = ReaderSession::from_bytes(ArenaOwnerId::new(9312).unwrap(),
        Path::new("Incomplete.swift"), source, || false).unwrap();
    assert_eq!(r.prepare_outline(1, Default::default(), || false).err(),
        Some(ReaderSessionError::Symbol(SymbolError::InvalidEvidence)));
    assert!(r.read_window(0, source.len(), || false).is_ok());
    assert!(r.copy_range(0, source.len() as u64, || false).is_ok());
    assert_eq!(r.outline_generation(), None);
}

#[test]
fn javascript_family_methods_use_exact_retained_names_and_the_correct_markup_language() {
    for (extension, language) in [("js", "javascript"), ("ts", "typescript"), ("jsx", "jsx"), ("tsx", "tsx")] {
        let body = if extension.ends_with('x') { "return <div>function Fake()</div>;" } else { "return this;" };
        let source = format!("/* function open() {{}} */\nclass Browser {{\n    open(\n        value\n    ) {{ {body} }}\n}}\n");
        let filename = format!("Browser.{extension}");
        let mut reader = ReaderSession::from_bytes(ArenaOwnerId::new(9307).unwrap(), Path::new(&filename),
            source.as_bytes(), || false).unwrap();
        let address = reader.capture().bytes().as_ptr();
        let response = reader.prepare_outline(1, Default::default(), || false).unwrap();
        assert_eq!(response.exit_code(), EXIT_OK);
        assert!(response.as_str().contains(&format!("\"language\":\"{language}\"")));
        assert!(response.as_str().contains("\"retained_symbols\":\"2\""));
        assert!(response.as_str().contains("\"semantic_complete\":false"));
        let target = id(&mut reader, 1, "open");
        assert_eq!(bytes(&reader, reader.symbol_range(1, target, false).unwrap()), b"open");
        let window = reader.symbol_window(1, target, 128, || false).unwrap();
        assert!(window.as_str().contains("\"selection_namespace\":\"outline\""));
        assert!(window.as_str().contains("\"declaration_line\":\"3\""));
        let copy = reader.copy_symbol(1, target, false, || false).unwrap();
        assert!(copy.as_str().contains("\"original_hex\":\"6f70656e\""));
        assert!(copy.as_str().contains("\"additional_source_bytes_read\":\"0\""));
        assert_eq!(reader.capture().bytes().as_ptr(), address);
    }
}

#[test]
fn typescript_utf16_method_activation_copies_original_units_from_the_retained_capture() {
    for little in [false, true] {
        let encode = |s: &str| -> Vec<u8> {
            s.encode_utf16().flat_map(|u| if little { u.to_le_bytes() } else { u.to_be_bytes() }).collect()
        };
        let source = encode("\u{feff}// 😀\r\nclass Browser {\r\n    open(): string { return \"ok\"; }\r\n}\r\n");
        let mut reader = ReaderSession::from_bytes(ArenaOwnerId::new(9308).unwrap(), Path::new("Browser.ts"),
            &source, || false).unwrap();
        prepare(&mut reader, 1);
        let target = id(&mut reader, 1, "open");
        let expected = encode("open");
        assert_eq!(bytes(&reader, reader.symbol_range(1, target, false).unwrap()), expected);
        let selected = reader.symbol_window(1, target, 0, || false).unwrap();
        assert!(selected.as_str().contains("\"declaration_line\":\"3\""));
        assert!(selected.as_str().contains(&format!("\"original_hex\":\"{}\"", hex(&expected))));
        assert!(reader.copy_symbol(1, target, false, || false).unwrap().as_str()
            .contains(&format!("\"original_hex\":\"{}\"", hex(&expected))));
    }
}

#[test]
fn cpp_outline_ignores_comment_and_raw_string_decoys_and_copies_retained_methods() {
    let source = br#"/*
struct Ghost {};
*/
const char *text = R"tag(
class Phantom {};
)tag";
namespace demo {
struct Widget {
    int open(int n) const { return n; }
};
}
"#;
    let mut reader = ReaderSession::from_bytes(ArenaOwnerId::new(9313).unwrap(),
        Path::new("Widget.hpp"), source, || false).unwrap();
    let address = reader.capture().bytes().as_ptr();
    let response = reader.prepare_outline(1, Default::default(), || false).unwrap();
    assert_eq!(response.exit_code(), EXIT_OK);
    assert!(response.as_str().contains("\"language\":\"cpp\""));
    assert!(response.as_str().contains("\"retained_symbols\":\"3\""));
    assert!(response.as_str().contains("\"semantic_complete\":false"));
    for absent in ["Ghost", "Phantom"] {
        let page = reader.symbol_page(1, absent, SymbolNameMode::Exact, 0, 16, || false).unwrap();
        assert!(page.as_str().contains("\"matched_symbols\":\"0\""));
    }
    let target = id(&mut reader, 1, "open");
    let name = reader.symbol_range(1, target, false).unwrap();
    assert_eq!(bytes(&reader, name), b"open");
    let declaration = reader.symbol_range(1, target, true).unwrap();
    assert_eq!(bytes(&reader, declaration), b"int open(int n) const { return n; }");
    let window = reader.symbol_window(1, target, 128, || false).unwrap();
    assert!(window.as_str().contains("\"declaration_line\":\"9\""));
    assert!(window.as_str().contains("\"selection_namespace\":\"outline\""));
    let copy = reader.copy_symbol(1, target, false, || false).unwrap();
    assert!(copy.as_str().contains("\"original_hex\":\"6f70656e\""));
    assert!(copy.as_str().contains("\"additional_source_bytes_read\":\"0\""));
    assert_eq!(reader.capture().bytes().as_ptr(), address);
    reader.prepare_outline(2, Default::default(), || false).unwrap();
    assert_eq!(reader.symbol_range(1, target, false).err(),
        Some(ReaderSessionError::Symbol(SymbolError::StaleQuery)));
}

#[test]
fn large_outlines_keep_late_original_names_across_live_replacement_and_reader_forks() {
    let prefix = "// 🦀 retained comment\r\n".repeat(5_000);
    let text = format!("{prefix}fn late_target() {{}}\r\n");
    for encoding in 0..3 {
        let encode = |text: &str| -> Vec<u8> {
            match encoding {
                0 => text.as_bytes().to_vec(),
                1 => text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
                _ => text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
            }
        };
        let source = encode(&format!("\u{feff}{text}"));
        assert!(source.len() > 64 * 1024 && source.len() < MAX_SYMBOL_SOURCE_BYTES);
        let root = fixture(); let path = root.join("large.rs");
        fs::write(&path, &source).unwrap();
        let mut r = ReaderSession::open(ArenaOwnerId::new(9340 + encoding).unwrap(),
            &path, MAX_SYMBOL_SOURCE_BYTES, || false).unwrap();
        fs::write(&path, b"fn replacement() {}\n").unwrap();
        let outline = r.prepare_outline(1, Default::default(), || false).unwrap();
        assert_eq!(outline.exit_code(), EXIT_OK);
        assert!(outline.as_str().contains("\"declaration_line\":\"5001\""));
        let symbol = id(&mut r, 1, "late_target");
        let selected = r.symbol_range(1, symbol, false).unwrap();
        let expected = encode("late_target");
        assert_eq!(bytes(&r, selected), expected);
        assert_eq!(selected.start().get(), encode(&format!("\u{feff}{prefix}fn ")).len() as u64);
        let copied = r.copy_symbol(1, symbol, false, || false).unwrap();
        assert!(copied.as_str().contains(&format!("\"original_hex\":\"{}\"", hex(&expected))));
        assert!(copied.as_str().contains("\"additional_source_bytes_read\":\"0\""));
        assert!(r.prepare_outline(2, Default::default(), || true).is_err());
        assert_eq!(r.outline_generation(), Some(1));
        let mut fork = r.fork(ArenaOwnerId::new(9350 + encoding).unwrap(), || false).unwrap();
        drop(r);
        prepare(&mut fork, 1);
        let fork_symbol = id(&mut fork, 1, "late_target");
        assert_eq!(bytes(&fork, fork.symbol_range(1, fork_symbol, false).unwrap()), expected);
        assert_eq!(fork.capture().bytes(), source);
        assert!(copied.as_str().contains("\"outline_generation\":\"1\""));
    }
}

#[test]
fn maximum_outline_source_is_admitted_and_one_more_byte_keeps_plain_reading_available() {
    assert_eq!(MAX_SYMBOL_SOURCE_BYTES, 1024 * 1024);
    let declaration = b"fn final_symbol() {}\n";
    let mut source = vec![b' '; MAX_SYMBOL_SOURCE_BYTES - declaration.len()];
    source.extend_from_slice(declaration);
    let mut accepted = reader(&source); prepare(&mut accepted, 1);
    let symbol = id(&mut accepted, 1, "final_symbol");
    assert_eq!(bytes(&accepted, accepted.symbol_range(1, symbol, false).unwrap()), b"final_symbol");
    source.push(b' ');
    let mut refused = reader(&source);
    assert_eq!(refused.prepare_outline(1, Default::default(), || false).err(),
        Some(ReaderSessionError::Symbol(SymbolError::SourceLimit)));
    assert_eq!(refused.outline_generation(), None);
    assert!(refused.read_window(0, 128, || false).is_ok());
}

#[test]
fn go_field_and_interface_navigation_keep_parent_ids_and_retained_original_bytes() {
    let text = "// 😀\r\npackage model\r\ntype Server struct {\r\n Port int `json:\"port\"`\r\n *io.Reader\r\n}\r\ntype Service interface {\r\n Read(p []byte) (n int, err error)\r\n}\r\n";
    for encoding in 0..3 {
        let encode = |text: &str| -> Vec<u8> { match encoding {
            0 => text.as_bytes().to_vec(),
            1 => text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
            _ => text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
        }};
        let source = encode(&format!("\u{feff}{text}"));
        let root = fixture(); let path = root.join("model.go");
        fs::write(&path, &source).unwrap();
        let mut r = ReaderSession::open(ArenaOwnerId::new(9360 + encoding).unwrap(),
            &path, 4096, || false).unwrap();
        let address = r.capture().bytes().as_ptr();
        fs::write(&path, b"package changed\ntype Replacement struct{}\n").unwrap();
        fs::rename(&path, root.join("moved.go")).unwrap();
        let outline = r.prepare_outline(1, Default::default(), || false).unwrap();
        assert_eq!(outline.exit_code(), EXIT_OK);
        assert!(outline.as_str().contains("\"language\":\"go\""));
        assert!(outline.as_str().contains("\"retained_symbols\":\"5\""));
        let server = id(&mut r, 1, "Server");
        let service = id(&mut r, 1, "Service");
        for (name, declaration, parent, line, kind) in [
            ("Port", "Port int `json:\"port\"`", server, 4, "property"),
            ("Reader", "*io.Reader", server, 5, "property"),
            ("Read", "Read(p []byte) (n int, err error)", service, 8, "method"),
        ] {
            let symbol = id(&mut r, 1, name);
            let page = r.symbol_page(1, name, SymbolNameMode::Exact, 0, 16, || false).unwrap();
            assert!(page.as_str().contains(&format!("\"parent_id\":\"{parent}\"")));
            assert!(page.as_str().contains("\"depth\":\"1\""));
            assert!(page.as_str().contains(&format!("\"kind\":\"{kind}\"")));
            let selected = r.symbol_range(1, symbol, false).unwrap();
            assert_eq!(bytes(&r, selected), encode(name));
            let decoded_start = text.find(declaration).unwrap() + declaration.find(name).unwrap();
            let expected_start = encode(&format!("\u{feff}{}", &text[..decoded_start])).len();
            assert_eq!(selected.start().get(), expected_start as u64);
            let evidence = r.symbol_range(1, symbol, true).unwrap();
            assert_eq!(bytes(&r, evidence), encode(declaration));
            let window = r.symbol_window(1, symbol, 64, || false).unwrap();
            assert!(window.as_str().contains("\"selection_namespace\":\"outline\""));
            assert!(window.as_str().contains(&format!("\"declaration_line\":\"{line}\"")));
            assert!(window.as_str().contains("\"window_utf8_range\":"));
            let copied = r.copy_symbol(1, symbol, false, || false).unwrap();
            assert!(copied.as_str().contains(&format!("\"original_hex\":\"{}\"", hex(&encode(name)))));
            assert!(copied.as_str().contains("\"additional_source_bytes_read\":\"0\""));
            let whole = r.copy_symbol(1, symbol, true, || false).unwrap();
            assert!(whole.as_str().contains(&format!("\"original_hex\":\"{}\"", hex(&encode(declaration)))));
        }
        assert_eq!(r.capture().bytes().as_ptr(), address);
        assert_eq!(r.capture().bytes(), source);
        assert!(r.prepare_outline(2, Default::default(), || true).is_err());
        assert_eq!(r.outline_generation(), Some(1));
        let absent = r.symbol_page(1, "Replacement", SymbolNameMode::Exact, 0, 16, || false).unwrap();
        assert!(absent.as_str().contains("\"matched_symbols\":\"0\""));
    }
}
