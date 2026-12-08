#![forbid(unsafe_code)]

use std::sync::Arc;
use fcb_core::{ArenaOwnerId, ByteLength, DocumentGeneration, DocumentId, FileId,
    ResourceAllocationId, ResourceBudget, SourceRevision};
use fcb_source::{CaptureRequest, CompleteCapture};
use fcb_document::{DisplayItem, native_display::{NativeDocumentDisplay, NativeDisplayError},
    reader::DocumentReader};

fn capture(bytes: &[u8]) -> CompleteCapture {
    let owner = ArenaOwnerId::new(924).unwrap();
    CompleteCapture::new(CaptureRequest::new(FileId::new(owner, 1).unwrap(),
        SourceRevision::new(owner, 1).unwrap()).unwrap(), ByteLength::new(bytes.len() as u64), Arc::from(bytes)).unwrap()
}
fn display(source: &CompleteCapture) -> NativeDocumentDisplay {
    let owner = source.request().file().owner();
    let budget = ResourceBudget::new(owner, ByteLength::new(256 * 1024 * 1024)).unwrap();
    let document = DocumentReader::prepare(source, DocumentId::new(owner, 1).unwrap(),
        DocumentGeneration::new(owner, 1).unwrap(), Default::default(), &budget,
        ResourceAllocationId::new(1).unwrap(), || false).unwrap();
    NativeDocumentDisplay::prepare(&document, 640, &budget,
        [ResourceAllocationId::new(2).unwrap(), ResourceAllocationId::new(3).unwrap()], || false).unwrap()
}
fn item(display: &NativeDocumentDisplay, expected: &str) -> usize {
    display.display().items().iter().position(|item| matches!(item,
        DisplayItem::Text(text) if text.text == expected)).expect("upstream styled text run")
}

#[test]
fn selected_styled_text_borrows_only_run_text_and_separates_enclosing_bom_markdown() {
    let source = capture("\u{feff}A **bold** word.".as_bytes());
    let display = display(&source); let index = item(&display, "bold");
    let selected = display.text_selection(640, index, 1..3, || false).unwrap();
    assert_eq!(selected.rendered_text, "ol");
    assert_eq!(selected.text_range, 1..3);
    assert_eq!(selected.utf16_range, 1..3);
    let DisplayItem::Text(run) = &display.display().items()[index] else { unreachable!() };
    assert_eq!(selected.rendered_text.as_ptr(), run.font_run.as_ref().unwrap().logical_text[1..].as_ptr(),
        "selection borrows the actual shaping input without materializing text");
    let enclosing = selected.enclosing_markdown.unwrap();
    assert_eq!(enclosing.original_range.as_usize_bounds().unwrap(), (3, source.bytes().len()));
    assert_eq!(enclosing.original_bytes, b"A **bold** word.");
    assert_eq!(enclosing.decoded_text, "A **bold** word.");
    assert_ne!(selected.rendered_text, enclosing.decoded_text);
    display.validate_delivery(&source, 1).unwrap();
    assert_eq!(display.validate_delivery(&capture(source.bytes()), 1), Err(NativeDisplayError::StaleCapture));
}

#[test]
fn utf16_source_and_run_utf8_and_native_utf16_offsets_remain_distinct() {
    for little in [true, false] {
        let markdown = "A **café** word.";
        let mut bytes = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
        for scalar in markdown.encode_utf16() {
            bytes.extend_from_slice(&if little { scalar.to_le_bytes() } else { scalar.to_be_bytes() });
        }
        let source = capture(&bytes); let display = display(&source); let index = item(&display, "café");
        let selected = display.text_selection(640, index, 3..5, || false).unwrap();
        assert_eq!(selected.rendered_text, "é");
        assert_eq!(selected.text_range, 3..5);
        assert_eq!(selected.utf16_range, 3..4);
        let enclosing = selected.enclosing_markdown.unwrap();
        assert_eq!(enclosing.original_range.as_usize_bounds().unwrap(), (2, bytes.len()));
        assert_eq!(enclosing.original_bytes, &bytes[2..]);
        assert_eq!(enclosing.decoded_text, markdown);
        assert_eq!(display.text_selection(640, index, 3..4, || false).err(), Some(NativeDisplayError::InvalidRange),
            "a UTF-16 endpoint cannot be mistaken for a UTF-8 cluster boundary");
    }
}

#[test]
fn unqualified_source_still_allows_rendered_selection_and_cancellation_preserves_display() {
    let source = capture(b"---\ntitle: metadata\n---\n\n# Target\n\nVisible body.\n");
    let display = display(&source); let index = item(&display, "Visible body.");
    assert!(!display.source_ranges_qualified());
    let selected = display.text_selection(640, index, 0..7, || false).unwrap();
    assert_eq!(selected.rendered_text, "Visible");
    assert!(selected.enclosing_markdown.is_none());
    let mut polls = 0;
    assert_eq!(display.text_selection(640, index, 0..7, || { polls += 1; polls == 2 }).err(),
        Some(NativeDisplayError::Canceled));
    for range in [0..0, 7..3, 0..usize::MAX] {
        assert_eq!(display.text_selection(640, index, range, || false).err(), Some(NativeDisplayError::InvalidRange));
    }
    assert_eq!(display.text_selection(320, index, 0..7, || false).err(), Some(NativeDisplayError::StaleGeneration));
    assert_eq!(display.text_selection(640, display.display().items().len(), 0..1, || false).err(),
        Some(NativeDisplayError::InvalidRange));
    let anchor = display.display().items().iter().position(|item| matches!(item, DisplayItem::Anchor(_))).unwrap();
    assert_eq!(display.text_selection(640, anchor, 0..1, || false).err(), Some(NativeDisplayError::InvalidRange));
    assert_eq!(display.text_selection(640, index, 0..7, || false).unwrap().rendered_text, selected.rendered_text);
}

#[test]
fn generated_list_marker_copy_never_claims_the_marker_is_literal_source() {
    let source = capture(b"- item"); let display = display(&source);
    let (index, marker) = display.display().items().iter().enumerate().find_map(|(index, item)| {
        let DisplayItem::Text(text) = item else { return None; };
        (!text.text.is_empty() && !"- item".contains(&text.text)).then_some((index, text.text.as_str()))
    }).expect("upstream replaces the Markdown hyphen with a generated bullet");
    let selected = display.text_selection(640, index, 0..marker.len(), || false).unwrap();
    assert_eq!(selected.rendered_text, marker);
    let enclosing = selected.enclosing_markdown.unwrap();
    assert_eq!(enclosing.decoded_text, "- item");
    assert_eq!(enclosing.original_bytes, b"- item");
    assert_ne!(selected.rendered_text.as_bytes(), enclosing.original_bytes);
}
