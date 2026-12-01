#![forbid(unsafe_code)]
#![cfg(unix)]

//! Identifier navigation from actual retained pages, with independent original
//! byte expectations for UTF-8 and both UTF-16 byte orders.
mod support;
use std::{fs, path::Path, sync::atomic::{AtomicU64, Ordering}};
use fcb::ArenaOwnerId;
use fcb_app::host::{HostResponse, reader::ReaderSession};
use support::{Json, parse};

fn source(bytes: &[u8]) -> ReaderSession {
    ReaderSession::from_bytes(ArenaOwnerId::new(9942).unwrap(), Path::new("source.rs"), bytes, || false).unwrap()
}
fn json(response: &HostResponse) -> Json { parse(response.as_str().as_bytes()).unwrap() }
fn encoded(text: &str, encoding: u8) -> Vec<u8> {
    match encoding {
        0 => text.as_bytes().to_vec(),
        1 => text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        2 => text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
        _ => unreachable!(),
    }
}
fn assert_range(value: &Json, start: u64, end: u64) {
    assert_eq!(value.get("start").number(), start);
    assert_eq!(value.get("end").number(), end);
}

#[test]
fn identifier_caret_resolves_complete_tokens_across_both_page_edges() {
    for encoding in 0..3 {
        let prefix = "same\r\n";
        let name = "$target🦀e\u{301}";
        let text = format!("{prefix}{name} same");
        let mut bytes = match encoding { 0 => vec![0xef, 0xbb, 0xbf],
            1 => vec![0xff, 0xfe], _ => vec![0xfe, 0xff] };
        let bom = bytes.len();
        bytes.extend_from_slice(&encoded(&text, encoding));
        let first = (bom + encoded(prefix, encoding).len()) as u64;
        let last = first + encoded(name, encoding).len() as u64;
        let mut reader = source(&bytes);
        let window_start = first + encoded("$t", encoding).len() as u64;
        let window_bytes = encoded("arge", encoding).len();
        let page = json(&reader.read_window(window_start, window_bytes, || false).unwrap());
        assert_eq!(page.get("text").text(), "arge");
        let receipt = json(&reader.identifier_at_caret(window_start,
            window_start + window_bytes as u64, 2, || false).unwrap());
        assert_eq!(receipt.get("command").text(), "identifier-at-caret");
        assert_eq!(receipt.get("text").text(), name);
        assert_eq!(receipt.get("evidence_level").text(), "whole-token-text-candidate");
        assert_range(receipt.get("original_range"), first, last);
        assert_eq!(receipt.get("caret_original_offset").number(), window_start + encoded("ar", encoding).len() as u64);
        let expected: String = encoded(name, encoding).iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(receipt.get("original_hex").text(), expected);
        assert_eq!(receipt.get("additional_source_bytes_read").number(), 0);

        let after_supplementary = (prefix.len() + "$target🦀".len()) as u64;
        assert_eq!(json(&reader.identifier_at_caret(bom as u64, bytes.len() as u64,
            after_supplementary, || false).unwrap()).get("text").text(), name);
        assert!(reader.identifier_at_caret(bom as u64, bytes.len() as u64,
            after_supplementary - 1, || false).is_err());
        assert!(reader.identifier_at_caret(0, bytes.len() as u64, 0, || false).is_err(),
            "a fake visible page containing stripped BOM bytes was accepted");
    }
}

#[test]
fn identifier_caret_limits_keep_retained_source_after_live_replacement_and_cancellation() {
    let name = "a".repeat(1024);
    let mut bytes = vec![b' '; 70_000];
    let first = bytes.len() as u64;
    bytes.extend_from_slice(name.as_bytes()); bytes.push(b' ');
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!("fcb-reader-caret-{}-{}-{}",
        std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
        NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::write(&path, &bytes).unwrap();
    let mut reader = ReaderSession::open(ArenaOwnerId::new(9943).unwrap(), &path, 131072, || false).unwrap();
    fs::write(&path, b"replacement").unwrap();
    let receipt = json(&reader.identifier_at_caret(first + 500, first + 504, 2, || false).unwrap());
    assert_eq!(receipt.get("text").text(), name);
    assert_range(receipt.get("original_range"), first, first + 1024);
    assert_eq!(receipt.get("source_revision").number(), 1);
    assert_eq!(receipt.get("additional_source_bytes_read").number(), 0);
    assert!(reader.identifier_at_caret(first + 500, first + 504, u64::MAX, || false).is_err());
    assert!(reader.identifier_at_caret(first, first + 4, 0, || true).is_err());
    assert_eq!(json(&reader.identifier_at_caret(first, first + 4, 0, || false).unwrap()).get("text").text(), name);

    for bytes in [b"1bad".to_vec(), b"a\xffb".to_vec(), b"  .  ".to_vec(), vec![b'x'; 20_000]] {
        let mut reader = source(&bytes);
        assert!(reader.identifier_at_caret(0, bytes.len() as u64, 2, || false).is_err());
    }
}

#[test]
fn caret_at_start_end_and_non_ascii_token_boundaries_stays_exact() {
    let mut reader = source("foo.bar e\u{301}  z".as_bytes());
    for (at, expected, range) in [(0, "foo", (0, 3)), (3, "foo", (0, 3)),
        (4, "bar", (4, 7)), (7, "bar", (4, 7)), (8, "e\u{301}", (8, 11)),
        (11, "e\u{301}", (8, 11)), (14, "z", (13, 14))] {
        let reply = json(&reader.identifier_at_caret(0, 14, at, || false).unwrap());
        assert_eq!(reply.get("text").text(), expected);
        assert_range(reply.get("original_range"), range.0, range.1);
    }
    assert!(reader.identifier_at_caret(0, 14, 12, || false).is_err());
}
