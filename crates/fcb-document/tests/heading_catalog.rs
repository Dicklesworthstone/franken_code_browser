#![forbid(unsafe_code)]

use std::sync::Arc;
use fcb_core::{ArenaOwnerId, ByteLength, DocumentGeneration, DocumentId, FileId,
    ResourceAllocationId, ResourceBudget, SourceRevision};
use fcb_document::{SourceSpan, reader::{DocumentReadError, DocumentReadOptions,
    DocumentReader, HeadingCatalog, MAX_HEADING_SEARCH_SOURCE_BYTES}};
use fcb_source::{CaptureRequest, CompleteCapture};

fn owner() -> ArenaOwnerId { ArenaOwnerId::new(811).unwrap() }
fn allocation(n: u64) -> ResourceAllocationId { ResourceAllocationId::new(n).unwrap() }
fn budget(mib: u64) -> ResourceBudget { ResourceBudget::new(owner(), ByteLength::new(mib * 1024 * 1024)).unwrap() }
fn capture(bytes: &[u8]) -> CompleteCapture {
    let request = CaptureRequest::new(FileId::new(owner(), 1).unwrap(), SourceRevision::new(owner(), 1).unwrap()).unwrap();
    CompleteCapture::new(request, ByteLength::new(bytes.len() as u64), Arc::from(bytes)).unwrap()
}
fn utf16(text: &str, little: bool) -> Vec<u8> {
    "\u{feff}".encode_utf16().chain(text.encode_utf16())
        .flat_map(|unit| if little { unit.to_le_bytes() } else { unit.to_be_bytes() }).collect()
}

#[test]
fn catalog_and_qualified_preview_agree_on_order_titles_duplicate_slugs_and_encoded_ranges() {
    let text = "# Café 😀\r\n\r\nA **bold** paragraph.\r\n\r\n## Repeat\r\n\r\n## Repeat\r\n\r\n## Repeat-2\r\n";
    for bytes in [text.as_bytes().to_vec(), format!("\u{feff}{text}").into_bytes(),
            utf16(text, true), utf16(text, false)] {
        let source = capture(&bytes);
        let budget = budget(32);
        let preview = DocumentReader::prepare(&source, DocumentId::new(owner(), 1).unwrap(),
            DocumentGeneration::new(owner(), 1).unwrap(), DocumentReadOptions::default(),
            &budget, allocation(1), || false).unwrap();
        preview.qualify_heading_source_ranges(&budget, allocation(2), || false).unwrap();
        let catalog = HeadingCatalog::prepare(&source, &budget, allocation(3), || false).unwrap();
        assert!(std::ptr::eq(catalog.capture(), &source));
        assert_eq!(catalog.headings(), preview.headings());
        assert_eq!(catalog.headings().len(), 4);
        let mut previous = 0;
        for heading in catalog.headings() {
            let range = catalog.original_span(heading.source_span).unwrap();
            assert_eq!(range, preview.original_span(heading.source_span).unwrap());
            assert!(range.start().get() >= previous && !range.is_empty());
            previous = range.end().get();
            let fragment = SourceSpan { start: heading.source_span.start, end: heading.source_span.end - 1 };
            assert_eq!(catalog.original_span(fragment), Err(DocumentReadError::InvalidRange));
        }
        assert_eq!(source.bytes(), bytes);
    }
}

#[test]
fn late_heading_at_the_ceiling_needs_no_flow_rows_or_second_full_document_parse() {
    let paragraph = format!("{}\n\n", "a".repeat(126));
    let mut text = paragraph.repeat(4095);
    let start = text.len();
    text.push_str(&format!("## {}\n", "x".repeat(124)));
    assert_eq!(text.len(), MAX_HEADING_SEARCH_SOURCE_BYTES);
    let source = capture(text.as_bytes());
    let budget = budget(288);
    let catalog = HeadingCatalog::prepare(&source, &budget, allocation(1), || false).unwrap();
    assert_eq!(catalog.headings().len(), 1);
    let tail = &catalog.headings()[0];
    assert_eq!(tail.block_index, 4095);
    assert_eq!(tail.title, "x".repeat(124));
    assert_eq!(catalog.original_span(tail.source_span).unwrap().start().get(), start as u64);
    let full_ast = source.bytes().len() as u64 * 512;
    let counters = budget.accounting();
    assert!(counters.peak_reserved().get() >= full_ast && counters.peak_reserved().get() < 2 * full_ast);
    assert!(counters.reserved().get() < 4096, "only the one verified anchor and range survive");
    drop(catalog);
    assert_eq!(budget.accounting().reserved().get(), 0);
    text.push('\n');
    assert_eq!(HeadingCatalog::prepare(&capture(text.as_bytes()), &budget, allocation(2), || false).err(),
        Some(DocumentReadError::SourceLimit));
}

#[test]
fn heading_search_does_not_need_a_preview_to_fit_the_line_budget() {
    let text = format!("# Start\n\n```text\n{}```\n\n## End\n", "body\n".repeat(8500));
    let source = capture(text.as_bytes());
    let budget = budget(128);
    let preview = DocumentReader::prepare(&source, DocumentId::new(owner(), 1).unwrap(),
        DocumentGeneration::new(owner(), 1).unwrap(), DocumentReadOptions::default(),
        &budget, allocation(1), || false);
    assert_eq!(preview.err(), Some(DocumentReadError::EngineBudget));
    let catalog = HeadingCatalog::prepare(&source, &budget, allocation(2), || false).unwrap();
    assert_eq!(catalog.headings().len(), 2);
    assert_eq!(catalog.headings()[1].title, "End");
}

#[test]
fn a_smaller_host_limit_must_cover_both_encoded_bytes_and_decoded_parser_input() {
    let budget = budget(8);
    for text in ["# Short\n", "# 界界界界界界界界\n"] {
        let source = capture(&utf16(text, true));
        let required = source.bytes().len().max(text.len());
        assert_eq!(HeadingCatalog::prepare_with_limit(&source, required - 1,
            &budget, allocation(1), || false).err(), Some(DocumentReadError::SourceLimit));
        assert_eq!(budget.accounting().reserved().get(), 0);
        let exact = HeadingCatalog::prepare_with_limit(&source, required,
            &budget, allocation(1), || false).unwrap();
        assert_eq!(exact.headings().len(), 1);
        assert_eq!(exact.original_span(exact.headings()[0].source_span).unwrap().start().get(), 2);
    }
}

#[test]
fn reject_unqualified_catalogs_and_decoder_or_parser_amplification_without_leaking_scratch() {
    let budget = budget(256);
    for (bytes, expected) in [
        (b"# Visible\n\n> ## Nested\n".to_vec(), DocumentReadError::InvalidOutput),
        (b"---\ntitle: hidden\n---\n# Actual\n".to_vec(), DocumentReadError::InvalidOutput),
        (vec![0xff, 0xfe, b'#'], DocumentReadError::InvalidUtf8),
        (utf16(&"界".repeat(180_000), true), DocumentReadError::SourceLimit),
        (utf16(&format!("[a]: {}\n\n{}", "x".repeat(8192), "[a] ".repeat(2048)), false),
            DocumentReadError::EngineBudget),
    ] {
        let source = capture(&bytes);
        assert_eq!(HeadingCatalog::prepare(&source, &budget, allocation(1), || false).err(), Some(expected));
        assert_eq!(budget.accounting().reserved().get(), 0);
    }
}

#[test]
fn cancellation_after_the_audit_and_denied_overlap_never_publish_a_partial_inventory() {
    let source = capture(format!("# Header\n\n{}\n\n## Last\n", "z".repeat(16 * 1024)).as_bytes());
    let denied = budget(12);
    assert_eq!(HeadingCatalog::prepare(&source, &denied, allocation(1), || false).err(),
        Some(DocumentReadError::ResourceDenied));
    assert!(denied.accounting().peak_reserved().get() > 8 * 1024 * 1024);
    assert_eq!(denied.accounting().reserved().get(), 0);
    let budget = budget(32);
    let result = HeadingCatalog::prepare(&source, &budget, allocation(1), || {
        // The final reconciliation occurs only after both original ranges
        // have been verified and the parser / map have been released.
        let now = budget.accounting().reserved().get();
        now != 0 && now < 4096
    });
    assert_eq!(result.err(), Some(DocumentReadError::Canceled));
    assert_eq!(budget.accounting().active_allocations(), 0);
    let catalog = HeadingCatalog::prepare(&source, &budget, allocation(1), || false).unwrap();
    assert_eq!(catalog.headings().len(), 2);
}
