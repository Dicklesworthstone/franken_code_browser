#![forbid(unsafe_code)]

//! Public retained-reader byte Find against an independent exhaustive oracle.
//! No fixture path is opened: the source is one immutable supplied capture.

use std::{path::Path, sync::atomic::{AtomicU64, Ordering}};
use fcb::ArenaOwnerId;
use fcb_app::host::reader::{ReaderFindOptions, ReaderSession, ReaderSessionError,
    MAX_READER_MATCHES, MAX_READER_NEEDLE_BYTES};

fn reader(bytes: &[u8]) -> ReaderSession {
    static NEXT: AtomicU64 = AtomicU64::new(5_000_000);
    ReaderSession::from_bytes(ArenaOwnerId::new(NEXT.fetch_add(1, Ordering::Relaxed)).unwrap(),
        Path::new("retained-raw.bin"), bytes, || false).unwrap()
}
fn oracle(bytes: &[u8], needle: &[u8]) -> Vec<(u64, u64)> {
    bytes.windows(needle.len()).enumerate().filter_map(|(start, value)|
        (value == needle).then_some((start as u64, (start + needle.len()) as u64))).collect()
}
fn selected(reader: &ReaderSession, generation: u64, index: usize) -> (u64, u64) {
    let range = reader.hit_range(generation, index).unwrap();
    (range.start().get(), range.end().get())
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn raw_pages_match_exhaustive_overlapping_oracle_without_text_decoding() {
    let fixtures: &[(&[u8], &[u8])] = &[
        (b"bananana", b"ana"),
        (&[0, 255, 0, 255, 0, 255, 0], &[0, 255, 0]),
        (&[0xef, 0xbb, 0xbf, 0xe2, 0x82, 0xac, 0xff, 0], &[0x82]),
        (&[0xff, 0xfe, b'a', 0, b'a', 0, b'a', 0], &[0, b'a']),
        (b"no matches", &[0xff, 0]),
    ];
    for &(bytes, needle) in fixtures {
        let expected = oracle(bytes, needle);
        let mut session = reader(bytes);
        let first = session.search_bytes_page(1, needle, 0, 2, bytes.len() as u64, true, || false).unwrap();
        let receipt = first.as_str();
        assert!(receipt.contains("\"mode\":\"raw-bytes\""), "{receipt}");
        assert!(receipt.contains(&format!("\"needle\":\"{}\",\"needle_hex\":\"{}\"", hex(needle), hex(needle))));
        assert!(receipt.contains("\"case_sensitive\":true"));
        assert!(receipt.contains("\"match_count_complete\":true"));
        assert!(receipt.contains(&format!("\"matches_seen\":\"{}\"", expected.len())));
        assert!(receipt.contains(&format!("\"retained_hits\":\"{}\"", expected.len().min(2))));
        for (index, range) in expected.iter().take(2).enumerate() {
            assert_eq!(selected(&session, 1, index), *range);
        }
        let later = session.search_bytes_page(2, needle, 2, 2, bytes.len() as u64, true, || false).unwrap();
        assert!(later.as_str().contains("\"page_start_after\":\"2\""));
        assert!(later.as_str().contains(&format!("\"skipped_matches\":\"{}\"", expected.len().min(2))));
        for (index, range) in expected.iter().skip(2).take(2).enumerate() {
            assert_eq!(selected(&session, 2, index), *range);
            assert!(later.as_str().contains(&format!("\"occurrence_id\":\"{}\"", index + 3)));
        }
        // Negative control: decoded ASCII bytes are not UTF-16 text semantics.
        if bytes.starts_with(&[0xff, 0xfe]) {
            assert!(oracle(bytes, b"aa").is_empty());
            let text = session.search_page(3, "aa", 0, 4, bytes.len() as u64,
                ReaderFindOptions { case_sensitive: true, count_all_matches: true }, || false).unwrap();
            assert!(text.as_str().contains("\"matches_seen\":\"2\""), "{}", text.as_str());
        }
    }
}

#[test]
fn bom_partial_scalars_and_malformed_bytes_have_raw_witnesses_without_text_geometry() {
    let bytes = [0xef, 0xbb, 0xbf, 0xe2, 0x82, 0xac, 0xff, 0, 0xff];
    let mut session = reader(&bytes);
    for (index, (needle, expected)) in [
        (&[0xbb][..], (1, 2)), (&[0x82][..], (4, 5)), (&[0xff, 0][..], (6, 8)),
    ].into_iter().enumerate() {
        let generation = index as u64 + 1;
        session.search_bytes_page(generation, needle, 0, 4, bytes.len() as u64, true, || false).unwrap();
        assert_eq!(selected(&session, generation, 0), expected);
        let hit = session.hit_window(generation, 0, 32, || false).unwrap();
        let receipt = hit.as_str();
        assert!(receipt.contains("\"selection\":null"), "{receipt}");
        assert!(receipt.contains("\"selection_namespace\":\"raw-byte-search\""));
        assert!(receipt.contains(&format!("\"raw_selection\":{{\"query_generation\":\"{generation}\",\"original_range\":{{\"start\":\"{}\",\"end\":\"{}\"}},\"original_hex\":\"{}\"}}",
            expected.0, expected.1, hex(needle))));
        assert!(!receipt.contains("\"window_utf8_range\""));
        assert!(receipt.contains("\"additional_source_bytes_read\":\"0\""));
        let copy = session.copy_hit(generation, 0, || false).unwrap();
        assert!(copy.as_str().contains(&format!("\"original_hex\":\"{}\"", hex(needle))));
    }
    // Replacing a raw query with decoded text restores the original text
    // selection contract; the raw namespace must not leak into later queries.
    session.search_page(4, "€", 0, 2, bytes.len() as u64,
        ReaderFindOptions::default(), || false).unwrap();
    let text_hit = session.hit_window(4, 0, 32, || false).unwrap();
    assert!(text_hit.as_str().contains("\"window_utf8_range\""));
    assert!(!text_hit.as_str().contains("\"raw_selection\""));
    assert_eq!(selected(&session, 4, 0), (3, 6));
    assert_eq!(session.copy_hit(3, 0, || false).err(), Some(ReaderSessionError::StaleQuery));
}

#[test]
fn chunk_crossing_work_limits_later_windows_and_count_only_stay_distinct() {
    let mut bytes = vec![b'x'; 16 * 1024 - 2];
    bytes.extend_from_slice(&[0, 255, 0, 255, 0]);
    bytes.extend_from_slice(&[b'x'; 37]);
    let needle = [0, 255, 0];
    let expected = oracle(&bytes, &needle);
    assert_eq!(expected, [(16382, 16385), (16384, 16387)]);
    let mut session = reader(&bytes);
    let partial = session.search_bytes_page(1, &needle, 0, 1, 16 * 1024, true, || false).unwrap();
    assert!(partial.as_str().contains("\"state\":\"byte-limit\""), "{}", partial.as_str());
    assert!(partial.as_str().contains("\"match_count_complete\":false"));
    assert!(partial.as_str().contains("\"matches_seen\":\"0\""));
    let limited = session.search_bytes_page(2, &needle, 0, 1, bytes.len() as u64, false, || false).unwrap();
    assert!(limited.as_str().contains("\"has_more_matches\":true"));
    assert!(limited.as_str().contains("\"match_count_complete\":false"));
    assert_eq!(selected(&session, 2, 0), expected[0]);
    let later = session.search_bytes_page(3, &needle, 1, 1, bytes.len() as u64, true, || false).unwrap();
    assert!(later.as_str().contains("\"occurrence_id\":\"2\""));
    assert!(later.as_str().contains("\"has_more_matches\":false"));
    assert!(later.as_str().contains("\"match_count_complete\":true"));
    assert_eq!(selected(&session, 3, 0), expected[1]);
    let count = session.search_bytes_page(4, &needle, 0, 0, bytes.len() as u64, true, || false).unwrap();
    assert!(count.as_str().contains("\"matches_seen\":\"2\""));
    assert!(count.as_str().contains("\"retained_hits\":\"0\""));
    assert!(count.as_str().contains("\"literal_original_hex\":null"));
    assert_eq!(session.hit_range(4, 0).err(), Some(ReaderSessionError::MissingHit));
    let empty = session.search_bytes_page(5, &needle, bytes.len() as u64, 1, bytes.len() as u64, true, || false).unwrap();
    assert!(empty.as_str().contains("\"retained_hits\":\"0\""));
    assert!(empty.as_str().contains("\"skipped_matches\":\"2\""));
    assert!(empty.as_str().contains("\"match_count_complete\":true"));
}

#[test]
fn long_raw_needle_shares_witness_without_reducing_requested_row_capacity() {
    let needle = vec![b'a'; MAX_READER_NEEDLE_BYTES];
    let bytes = vec![b'a'; 2 * MAX_READER_NEEDLE_BYTES];
    let mut session = reader(&bytes);
    let response = session.search_bytes_page(1, &needle, 0, MAX_READER_MATCHES,
        bytes.len() as u64, true, || false).unwrap();
    assert!(response.as_str().contains("\"retained_limit\":\"4096\""));
    assert!(response.as_str().contains("\"retained_hits\":\"4096\""));
    assert!(response.as_str().contains("\"matches_seen\":\"4097\""));
    assert!(response.as_str().contains("\"has_more_matches\":true"));
    assert!(response.as_str().len() < 2 * 1024 * 1024);
    assert_eq!(selected(&session, 1, 4095), (4095, 8191));
    let copy = session.copy_hit(1, 4095, || false).unwrap();
    assert!(copy.as_str().contains(&format!("\"original_hex\":\"{}\"", hex(&needle))));
}

#[test]
fn invalid_and_canceled_replacements_preserve_accepted_bytes_and_mode() {
    let bytes = vec![b'x'; 128 * 1024];
    let mut session = reader(&bytes);
    let mut checkpoints = 0;
    session.search_bytes_page(1, b"xx", 0, 2, bytes.len() as u64, true, || {
        checkpoints += 1; false
    }).unwrap();
    assert!(checkpoints > 4);
    let oversized = vec![0; MAX_READER_NEEDLE_BYTES + 1];
    for (needle, skip, rows, count) in [
        (&[][..], 0, 1, true), (oversized.as_slice(), 0, 1, true),
        (&b"xx"[..], bytes.len() as u64 + 1, 1, true),
        (&b"xx"[..], 0, MAX_READER_MATCHES + 1, true),
        (&b"xx"[..], 0, 0, false),
    ] {
        assert_eq!(session.search_bytes_page(2, needle, skip, rows, bytes.len() as u64, count,
            || false).err(), Some(ReaderSessionError::InvalidLimits));
        assert_eq!(session.accepted_generation(), Some(1));
    }
    // Cancel at the final publication check of otherwise identical work,
    // after both scanning and private response encoding have been exercised.
    let mut polls = 0;
    assert_eq!(session.search_bytes_page(2, b"xx", 0, 2, bytes.len() as u64, true, || {
        polls += 1; polls >= checkpoints
    }).err(), Some(ReaderSessionError::Canceled));
    assert_eq!(session.accepted_generation(), Some(1));
    assert!(session.hit_window(1, 0, 0, || false).unwrap().as_str().contains("\"raw_selection\""));
    assert!(session.copy_hit(1, 0, || false).unwrap().as_str().contains("\"original_hex\":\"7878\""));
    assert_eq!(session.search_bytes_page(2, b"yy", 0, 2, bytes.len() as u64, true,
        || false).err(), Some(ReaderSessionError::StaleQuery));
    assert_eq!(session.search_bytes_page(3, b"yy", 0, 2, bytes.len() as u64, true,
        || true).err(), Some(ReaderSessionError::Canceled));
    assert_eq!(session.accepted_generation(), Some(1));
    let final_page = session.search_bytes_page(4, b"xx", 1, 1, bytes.len() as u64, false, || false).unwrap();
    assert!(final_page.as_str().contains("\"occurrence_id\":\"2\""));
    assert_eq!(selected(&session, 4, 0), (1, 3));
}
