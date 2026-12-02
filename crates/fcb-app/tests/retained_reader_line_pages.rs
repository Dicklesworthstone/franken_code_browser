#![forbid(unsafe_code)]

//! Giant-line navigation must spend work on the requested page, not its unseen
//! suffix. These production ReaderSession cases retain exact capture bytes.
mod support;

use std::path::Path;
use fcb::ArenaOwnerId;
use fcb_app::{EXIT_OK, EXIT_PARTIAL, host::{HostResponse,
    reader::{ReaderSession, ReaderSessionError, MAX_READER_SOURCE_BYTES}}};
use support::{Json, parse};

fn source(bytes: &[u8]) -> ReaderSession {
    ReaderSession::from_bytes(ArenaOwnerId::new(9940).unwrap(), Path::new("source.txt"), bytes, || false).unwrap()
}
fn json(response: &HostResponse) -> Json { parse(response.as_str().as_bytes()).unwrap() }
fn encode(text: &str, encoding: u8) -> Vec<u8> {
    match encoding {
        0 => text.as_bytes().to_vec(),
        1 => text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        2 => text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
        _ => unreachable!(),
    }
}
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }
fn original(page: &Json) -> (usize, usize) {
    let range = page.get("visible_range");
    (range.get("start").number() as usize, range.get("end").number() as usize)
}
fn verify_bytes(page: &Json, bytes: &[u8]) {
    let (start, end) = original(page);
    assert_eq!(page.get("original_hex").text(), hex(&bytes[start..end]));
    assert_eq!(page.get("additional_source_bytes_read").number(), 0);
}

#[test]
fn first_page_work_does_not_grow_with_the_unseen_giant_line_suffix() {
    for encoding in 0..3 {
        let mut checks = Vec::new();
        for length in [8 * 1024 * 1024, MAX_READER_SOURCE_BYTES] {
            let mut bytes = encode("\u{feff}", encoding);
            let unit = encode("x", encoding);
            bytes.extend(unit.iter().copied().cycle().take(length - bytes.len()));
            let mut reader = source(&bytes);
            let mut calls = 0;
            let response = reader.read_lines(1, 1, 4096, || { calls += 1; false }).unwrap();
            checks.push(calls);
            assert_eq!(response.exit_code(), EXIT_PARTIAL);
            let page = json(&response);
            assert!(!page.get("requested_range_complete").flag());
            assert!(page.get("range_limited").flag());
            let requested = page.get("requested_original_range");
            assert_eq!(requested.get("start").number(), 0);
            assert!(requested.get("end").number() <= 4096 + 9);
            assert!(requested.get("end").number() < bytes.len() as u64,
                "a scan limit is not the logical line's end");
            assert_eq!(page.get("first_physical_line").number(), 1);
            let (_, end) = original(&page);
            assert_eq!(page.get("next_offset").number(), end as u64);
            verify_bytes(&page, &bytes);
            let next = json(&reader.read_window(end as u64, 4096, || false).unwrap());
            assert_eq!(original(&next).0, end, "Next must continue without a source gap");
            verify_bytes(&next, &bytes);
        }
        assert_eq!(checks[0], checks[1], "page work grew with unseen source: {checks:?}");
    }
}

#[test]
fn far_partial_line_reuses_prefix_checkpoints_and_keeps_exact_offsets() {
    let mut bytes = b"row\r\n".repeat(300_000);
    let start = bytes.len();
    bytes.extend(std::iter::repeat_n(b'x', 8 * 1024 * 1024));
    bytes.extend_from_slice(b"\r\ntail\r\n");
    let mut reader = source(&bytes);
    let mut cold_checks = 0;
    let cold = reader.read_lines(300_001, 1, 1024, || { cold_checks += 1; false }).unwrap();
    let mut warm_checks = 0;
    let warm = reader.read_lines(300_001, 1, 1024, || { warm_checks += 1; false }).unwrap();
    assert_eq!(cold.as_str(), warm.as_str());
    assert!(cold_checks > warm_checks + 15);
    let page = json(&warm);
    assert!(!page.get("requested_range_complete").flag());
    assert_eq!(original(&page), (start, start + 1024));
    assert_eq!(page.get("first_physical_line").number(), 300_001);
    verify_bytes(&page, &bytes);
    let tail = json(&reader.read_lines(300_002, 1, 64, || false).unwrap());
    assert!(tail.get("requested_range_complete").flag());
    assert_eq!(tail.get("text").text(), "tail\r\n");
    assert_eq!(reader.read_lines(300_003, 1, 64, || false).err(), Some(ReaderSessionError::MissingLine));
}

#[test]
fn scalar_and_crlf_adjustments_match_exact_byte_pages_in_all_encodings() {
    for encoding in 0..3 {
        let width = if encoding == 0 { 1 } else { 2 };
        for max_bytes in [4, 5, 7, 65_535, 65_536] {
            let mut bytes = encode("\u{feff}lead\r\n", encoding);
            let start = bytes.len();
            bytes.extend_from_slice(&encode(&format!("{}🦀\r\n", "x".repeat((max_bytes - 1) / width)), encoding));
            let line_end = bytes.len();
            // Keep optional whole-capture highlighting out of this line-work
            // regression. The selected line's original terminator is known.
            bytes.extend(encode("x", encoding).iter().copied().cycle().take(5 * 1024 * 1024));
            let mut reader = source(&bytes);
            let lines = json(&reader.read_lines(2, 1, max_bytes, || false).unwrap());
            let window = json(&reader.read_window(start as u64, max_bytes, || false).unwrap());
            assert_eq!(lines.get("visible_range"), window.get("visible_range"));
            assert_eq!(lines.get("text"), window.get("text"));
            assert_eq!(lines.get("original_hex"), window.get("original_hex"));
            assert!(!lines.get("has_replacements").flag());
            assert_eq!(lines.get("first_physical_line").number(), 2);
            assert!(lines.get("requested_range_complete").flag());
            assert_eq!(lines.get("requested_original_range").get("end").number(), line_end as u64);
            verify_bytes(&lines, &bytes);
        }
    }
}

#[test]
fn later_line_reuses_a_checkpoint_with_a_pending_cr_without_inventing_a_row() {
    for encoding in 0..3 {
        let width = if encoding == 0 { 1 } else { 2 };
        for terminator in ["\r\n", "\r"] {
            let mut bytes = encode("\u{feff}", encoding);
            let pad_bytes = 65_536 - width - bytes.len();
            bytes.extend(encode("x", encoding).iter().copied().cycle().take(pad_bytes));
            bytes.extend_from_slice(&encode(terminator, encoding));
            let tail_start = bytes.len();
            bytes.extend_from_slice(&encode("\u{0a41}tail\r\n", encoding));
            let tail_end = bytes.len();
            bytes.extend(encode("x", encoding).iter().copied().cycle().take(5 * 1024 * 1024));
            let mut reader = source(&bytes);
            let first = json(&reader.read_lines(1, 1, 4096, || false).unwrap());
            assert!(!first.get("requested_range_complete").flag());
            let second = json(&reader.read_lines(2, 1, 128, || false).unwrap());
            assert_eq!(second.get("text").text(), "\u{0a41}tail\r\n");
            assert_eq!(original(&second), (tail_start, tail_end));
            assert!(second.get("requested_range_complete").flag());
            verify_bytes(&second, &bytes);
        }
    }
}

#[test]
fn actual_eof_resolves_the_line_range_including_a_malformed_final_unit() {
    for encoding in 0..3 {
        let mut bytes = encode("\u{feff}one\r\ntwo", encoding);
        bytes.push(0xff);
        let mut reader = source(&bytes);
        let response = reader.read_lines(2, 1024, 64, || false).unwrap();
        assert_eq!(response.exit_code(), EXIT_OK);
        let page = json(&response);
        assert!(page.get("requested_range_complete").flag());
        assert!(!page.get("range_limited").flag());
        assert!(page.get("has_replacements").flag());
        assert_eq!(page.get("text").text(), "two�");
        assert_eq!(page.get("requested_original_range").get("end").number(), bytes.len() as u64);
        assert_eq!(page.get("next_offset"), &Json::Null);
        verify_bytes(&page, &bytes);
        assert_eq!(reader.read_lines(3, 1, 64, || false).err(), Some(ReaderSessionError::MissingLine));
    }
}

#[test]
fn cancellation_during_prefix_scan_preserves_the_capture_and_accepted_query() {
    let mut bytes = b"needle ".to_vec();
    bytes.extend(std::iter::repeat_n(b'x', 8 * 1024 * 1024));
    bytes.extend_from_slice(b"\r\ntail\n");
    let mut reader = source(&bytes);
    reader.search(1, "needle", 1, 64, || false).unwrap();
    let mut calls = 0;
    assert_eq!(reader.read_lines(2, 1, 64, || { calls += 1; calls == 4 }).err(),
        Some(ReaderSessionError::Canceled));
    assert_eq!(reader.accepted_generation(), Some(1));
    assert_eq!(json(&reader.copy_hit(1, 0, || false).unwrap()).get("original_hex").text(), hex(b"needle"));
    assert_eq!(reader.capture().bytes(), bytes);
    let tail = json(&reader.read_lines(2, 1, 64, || false).unwrap());
    assert_eq!(tail.get("text").text(), "tail\n");
    assert!(tail.get("requested_range_complete").flag());
    verify_bytes(&tail, &bytes);
}
