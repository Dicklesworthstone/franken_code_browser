#![forbid(unsafe_code)]

//! Original-byte windows remain distinct from scalar-aligned text. Fixtures
//! independently name every byte and copy interval, including malformed input.
mod support;

use std::{path::Path, sync::atomic::{AtomicU64, Ordering}};
use fcb::ArenaOwnerId;
use fcb_app::{host::{HostResponse, reader::{
    ReaderColumnKind, ReaderSession, MAX_READER_WINDOW_BYTES}}, EXIT_OK};
use support::{Json, parse};

fn source(bytes: &[u8]) -> ReaderSession {
    static NEXT: AtomicU64 = AtomicU64::new(98_100);
    ReaderSession::from_bytes(ArenaOwnerId::new(NEXT.fetch_add(1, Ordering::Relaxed)).unwrap(),
        Path::new("byte-window.bin"), bytes, || false).unwrap()
}
fn json(response: &HostResponse) -> Json { parse(response.as_str().as_bytes()).unwrap() }
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }
fn bounds(value: &Json) -> (u64, u64) { (value.get("start").number(), value.get("end").number()) }
fn assert_window(page: &Json, bytes: &[u8], start: u64, end: u64) {
    let window = page.get("byte_window");
    assert_eq!(bounds(window.get("original_range")), (start, end));
    assert_eq!(window.get("original_hex").text(), hex(&bytes[start as usize..end as usize]));
    if start < end && end < bytes.len() as u64 {
        assert_eq!(window.get("next_offset").number(), end);
    } else { assert_eq!(window.get("next_offset"), &Json::Null); }
    let (text_start, text_end) = bounds(page.get("visible_range"));
    assert_eq!(page.get("original_hex").text(), hex(&bytes[text_start as usize..text_end as usize]),
        "the existing original_hex remains the text window's exact witness");
    assert_eq!(page.get("additional_source_bytes_read").number(), 0);
}
fn assert_copy(reader: &mut ReaderSession, page: &Json, start: u64, end: u64, bytes: &[u8]) {
    let copied = json(&reader.copy_range(start, end, || false).unwrap());
    assert_eq!(copied.get("copy_domain").text(), "original-bytes");
    assert_eq!(bounds(copied.get("original_range")), (start, end));
    assert_eq!(copied.get("original_hex").text(), hex(&bytes[start as usize..end as usize]));
    for field in ["owner", "file_id", "source_revision", "captured_bytes"] {
        assert_eq!(copied.get(field), page.get(field));
    }
}

#[test]
fn empty_and_bom_only_captures_have_exact_byte_pages_despite_empty_text() {
    for bytes in [b"".as_slice(), b"\xef\xbb\xbf", b"\xff\xfe", b"\xfe\xff"] {
        let mut reader = source(bytes);
        let response = reader.read_window(0, 4, || false).unwrap();
        assert_eq!(response.exit_code(), EXIT_OK);
        let page = json(&response);
        assert_window(&page, bytes, 0, bytes.len() as u64);
        assert_eq!(page.get("text").text(), "");
        assert_eq!(bounds(page.get("visible_range")), (bytes.len() as u64, bytes.len() as u64));
        assert_copy(&mut reader, &page, 0, bytes.len() as u64, bytes);
        let eof = json(&reader.read_window(bytes.len() as u64, 4, || false).unwrap());
        assert_window(&eof, bytes, bytes.len() as u64, bytes.len() as u64);
    }
}

#[test]
fn nul_malformed_utf8_controls_and_partial_scalars_are_copied_without_rounding() {
    let bytes = b"\x00\xff\x80\x1bA\xef\xbb\xbf\xf0\x9f\x98\x80B\r\n";
    let mut reader = source(bytes);
    let page = json(&reader.read_window(0, 4, || false).unwrap());
    assert_window(&page, bytes, 0, 4);
    assert!(page.get("has_replacements").flag());
    assert_copy(&mut reader, &page, 0, 4, bytes);

    // Starts inside the four-byte emoji; the raw and text origins differ.
    let page = json(&reader.read_window(9, 4, || false).unwrap());
    assert_window(&page, bytes, 9, 13);
    assert!(bounds(page.get("visible_range")).0 < 9);
    assert_copy(&mut reader, &page, 9, 11, bytes);
}

#[test]
fn both_utf16_byte_orders_preserve_bom_odd_offsets_and_unpaired_units() {
    for little in [true, false] {
        let bytes: Vec<u8> = "\u{feff}A😀B".encode_utf16()
            .flat_map(|unit| if little { unit.to_le_bytes() } else { unit.to_be_bytes() }).collect();
        let mut reader = source(&bytes);
        let first = json(&reader.read_window(0, 4, || false).unwrap());
        assert_window(&first, &bytes, 0, 4);
        assert_eq!(bounds(first.get("visible_range")).0, 2);
        let odd = json(&reader.read_window(5, 4, || false).unwrap());
        assert_window(&odd, &bytes, 5, 9);
        assert_ne!(odd.get("byte_window").get("original_range"), odd.get("visible_range"));
        assert_copy(&mut reader, &odd, 5, 7, &bytes);

        let mut malformed = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
        malformed.extend(if little { 0xd800u16.to_le_bytes() } else { 0xd800u16.to_be_bytes() });
        malformed.push(0x7f);
        let mut reader = source(&malformed);
        let page = json(&reader.read_window(1, 4, || false).unwrap());
        assert_window(&page, &malformed, 1, 5);
        assert!(page.get("has_replacements").flag());
        assert_copy(&mut reader, &page, 3, 5, &malformed);
    }
}

#[test]
fn line_position_and_raw_hit_pages_share_the_exact_byte_window_contract() {
    let bytes = b"\xef\xbb\xbffirst\r\nsecond";
    let mut reader = source(bytes);
    let lines = json(&reader.read_lines(1, 1, 64, || false).unwrap());
    let (start, end) = bounds(lines.get("requested_original_range"));
    assert_window(&lines, bytes, start, end);
    assert_eq!(start, 0);
    assert!(lines.get("byte_window").get("original_hex").text().starts_with("efbbbf"));

    let position = json(&reader.read_position(2, 2, ReaderColumnKind::UnicodeScalar, 8, || false).unwrap());
    let (start, end) = bounds(position.get("requested_original_range"));
    assert_window(&position, bytes, start, end);

    reader.search_bytes_page(1, b"\xbb", 0, 4, bytes.len() as u64, true, || false).unwrap();
    let hit = json(&reader.hit_window(1, 0, 0, || false).unwrap());
    let (start, end) = bounds(hit.get("requested_original_range"));
    assert_window(&hit, bytes, start, end);
    assert_eq!(hit.get("raw_selection").get("original_hex").text(), "bb");
    assert_eq!(hit.get("selection"), &Json::Null);
    assert_copy(&mut reader, &hit, 1, 2, bytes);
}

#[test]
fn page_boundaries_continue_every_original_byte_without_decoder_gaps() {
    let bytes = "\u{feff}😀A😀\r\nB".as_bytes();
    let mut reader = source(bytes);
    let mut offset = 0;
    let mut reconstructed = String::new();
    loop {
        let page = json(&reader.read_window(offset, 4, || false).unwrap());
        let end = (offset + 4).min(bytes.len() as u64);
        assert_window(&page, bytes, offset, end);
        reconstructed.push_str(page.get("byte_window").get("original_hex").text());
        match page.get("byte_window").get("next_offset") {
            Json::Null => break,
            next => { let next = next.number(); assert!(next > offset); offset = next; }
        }
    }
    assert_eq!(reconstructed, hex(bytes));
}

#[test]
fn maximum_byte_page_excludes_context_and_cancellation_keeps_capture_available() {
    let bytes = vec![b'x'; MAX_READER_WINDOW_BYTES + 32];
    let mut reader = source(&bytes);
    let page = json(&reader.read_window(8, MAX_READER_WINDOW_BYTES, || false).unwrap());
    assert_window(&page, &bytes, 8, 8 + MAX_READER_WINDOW_BYTES as u64);
    assert_eq!(page.get("byte_window").get("original_hex").text().len(), 2 * MAX_READER_WINDOW_BYTES);

    let bytes = b"\x00\xffA\xf0\x9f\x98\x80B";
    let mut baseline = source(bytes);
    let mut polls = 0;
    baseline.read_window(0, 4, || { polls += 1; false }).unwrap();
    assert!(polls > 1);
    let mut reader = source(bytes);
    let before = reader.capture_sha256();
    let mut seen = 0;
    let error = reader.read_window(0, 4, || { seen += 1; seen == polls }).err().unwrap();
    assert!(error.is_canceled());
    assert_eq!(reader.capture_sha256(), before);
    let page = json(&reader.read_window(0, 4, || false).unwrap());
    assert_window(&page, bytes, 0, 4);
    assert_copy(&mut reader, &page, 0, 2, bytes);
}
