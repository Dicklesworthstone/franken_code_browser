#![forbid(unsafe_code)]

mod support;
use std::path::Path;
use fcb::ArenaOwnerId;
use fcb::document::{native_display::NativeDisplayError, reader::DocumentReadError};
use fcb_app::host::reader::{DocumentCopyMode, ReaderSession, ReaderSessionError, ReaderDocumentOptions};
use support::{Json, parse};

fn reader(bytes: &[u8]) -> ReaderSession {
    let mut reader = ReaderSession::from_bytes(ArenaOwnerId::new(929).unwrap(), Path::new("README.md"), bytes, || false).unwrap();
    reader.prepare_document(1, Default::default(), || false).unwrap();
    reader
}
fn text_item(packet: &str, text: &str) -> usize {
    let field = format!("\"kind\":\"text\",\"text\":\"{text}\"");
    packet.split("\"item_index\":\"").skip(1).find(|item| item.contains(&field)).unwrap()
        .split('"').next().unwrap().parse().unwrap()
}
fn copy(reader: &mut ReaderSession, item: usize, start: usize, end: usize, mode: DocumentCopyMode) -> Json {
    parse(reader.copy_document_display_selection(1, 640, item, start, end, mode, || false).unwrap()
        .as_str().as_bytes()).unwrap()
}
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }

#[test]
fn styled_copy_receipts_echo_run_identity_and_keep_rendered_and_markdown_domains_separate() {
    let bytes = "\u{feff}A **bold** word.".as_bytes(); let mut reader = reader(bytes);
    let page = reader.prepare_document_display(1, 640, || false).unwrap();
    let item = text_item(page.as_str(), "bold");
    for field in ["\"selection_scope\":\"single-display-text-run\"", "\"text_direction\":\"left-to-right\"",
        "\"text_advance\":", "\"clusters\":[{\"utf8_range\":", "\"utf16_range\":", "\"glyph_range\":",
        "\"x_start\":", "\"x_end\":"] { assert!(page.as_str().contains(field), "{field}"); }
    assert!(!page.as_str().contains("rendered_utf8_range"));
    let rendered = copy(&mut reader, item, 1, 3, DocumentCopyMode::RenderedText);
    assert_eq!(rendered.get("command").text(), "document-display-copy");
    assert_eq!(rendered.get("document_generation").number(), 1);
    assert_eq!(rendered.get("display_width_points").number(), 640);
    assert_eq!(rendered.get("item_index").number(), item as u64);
    assert_eq!(rendered.get("display_text_range").get("start").number(), 1);
    assert_eq!(rendered.get("display_text_range").get("end").number(), 3);
    assert_eq!(rendered.get("display_utf16_range"), rendered.get("display_text_range"));
    assert_eq!(rendered.get("copy_domain").text(), "styled-run-utf8");
    assert_eq!(rendered.get("text").text(), "ol");
    assert_eq!(rendered.get("source_mapping").text(), "enclosing-ast-blocks-not-glyph-exact");
    assert_eq!(rendered.get("additional_source_bytes_read").number(), 0);
    let Json::Object(fields) = &rendered else { unreachable!() };
    assert!(!fields.contains_key("original_hex") && !fields.contains_key("rendered_utf8_range"));
    let markdown = copy(&mut reader, item, 1, 3, DocumentCopyMode::EnclosingMarkdownText);
    assert_eq!(markdown.get("copy_domain").text(), "enclosing-markdown-text");
    assert_eq!(markdown.get("text").text(), "A **bold** word.");
    assert_eq!(markdown.get("original_hex").text(), hex(&bytes[3..]));
    assert_eq!(markdown.get("enclosing_original_range").get("start").number(), 3);
    assert_eq!(markdown.get("enclosing_original_range"), rendered.get("enclosing_original_range"));
    let original = copy(&mut reader, item, 1, 3, DocumentCopyMode::EnclosingMarkdown);
    assert_eq!(original.get("copy_domain").text(), "enclosing-original-markdown");
    assert_eq!(original.get("original_hex"), markdown.get("original_hex"));
    assert_eq!(reader.capture().bytes(), bytes);
}

#[test]
fn utf16_copy_returns_exact_encoded_block_and_independent_native_offsets() {
    for little in [true, false] {
        let text = "A **café** word.";
        let mut bytes = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
        for unit in text.encode_utf16() { bytes.extend_from_slice(&if little { unit.to_le_bytes() } else { unit.to_be_bytes() }); }
        let mut reader = reader(&bytes); let page = reader.prepare_document_display(1, 640, || false).unwrap();
        let item = text_item(page.as_str(), "café");
        let rendered = copy(&mut reader, item, 3, 5, DocumentCopyMode::RenderedText);
        assert_eq!(rendered.get("text").text(), "é");
        assert_eq!(rendered.get("display_text_range").get("end").number(), 5);
        assert_eq!(rendered.get("display_utf16_range").get("end").number(), 4);
        let markdown = copy(&mut reader, item, 3, 5, DocumentCopyMode::EnclosingMarkdownText);
        assert_eq!(markdown.get("text").text(), text);
        assert_eq!(markdown.get("original_hex").text(), hex(&bytes[2..]));
        assert_eq!(markdown.get("enclosing_original_range").get("start").number(), 2);
        assert_eq!(reader.copy_document_display_selection(1, 640, item, 3, 4, DocumentCopyMode::RenderedText, || false).err(),
            Some(ReaderSessionError::DocumentDisplay(NativeDisplayError::InvalidRange)));
    }
}

#[test]
fn failed_canceled_and_stale_copy_preserve_accepted_display_and_unqualified_reading() {
    let mut reader = reader(b"---\ntitle: metadata\n---\n\n# Target\n\nVisible body.\n");
    let page = reader.prepare_document_display(1, 640, || false).unwrap(); let item = text_item(page.as_str(), "Visible body.");
    let rendered = copy(&mut reader, item, 0, 7, DocumentCopyMode::RenderedText);
    assert_eq!(rendered.get("text").text(), "Visible");
    assert_eq!(rendered.get("enclosing_original_range"), &Json::Null);
    for mode in [DocumentCopyMode::EnclosingMarkdown, DocumentCopyMode::EnclosingMarkdownText] {
        assert_eq!(reader.copy_document_display_selection(1, 640, item, 0, 7, mode, || false).err(),
            Some(ReaderSessionError::DocumentDisplay(NativeDisplayError::InvalidOutput)));
    }
    let mut polls = 0;
    assert!(reader.copy_document_display_selection(1, 640, item, 0, 7, DocumentCopyMode::RenderedText,
        || { polls += 1; polls == 3 }).is_err());
    assert_eq!(reader.copy_document_display_selection(1, 320, item, 0, 7, DocumentCopyMode::RenderedText, || false).err(),
        Some(ReaderSessionError::DocumentDisplay(NativeDisplayError::StaleGeneration)));
    assert!(reader.prepare_document(2, ReaderDocumentOptions { max_flow_lines: 1, ..Default::default() }, || false).is_err());
    assert_eq!(copy(&mut reader, item, 0, 7, DocumentCopyMode::RenderedText), rendered);
    reader.prepare_document(3, Default::default(), || false).unwrap();
    assert_eq!(reader.copy_document_display_selection(1, 640, item, 0, 7, DocumentCopyMode::RenderedText, || false).err(),
        Some(ReaderSessionError::Document(DocumentReadError::StaleGeneration)));
    assert_eq!(reader.copy_document_display_selection(3, 640, item, 0, 7, DocumentCopyMode::RenderedText, || false).err(),
        Some(ReaderSessionError::DocumentDisplay(NativeDisplayError::MissingDisplay)));
}
