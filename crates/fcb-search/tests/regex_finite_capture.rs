#![forbid(unsafe_code)]

//! Complete-capture semantics over the same finite-width matcher used by
//! continuous observations. Expected original coordinates are encoded directly;
//! the complete small-input scanner supplies an independent adapter comparison.

use fcb_search::regex::{RegexAccumulator, RegexCoverage, RegexError, RegexOptions,
    RegexPattern, MAX_REGEX_FINITE_CAPTURE_BYTES, MAX_REGEX_SOURCE_BYTES,
    regex_finite_workspace_bytes, scan_regex_capture, scan_regex_finite_capture};

fn encoded(text: &str, encoding: u8) -> Vec<u8> {
    match encoding {
        0 => text.as_bytes().to_vec(),
        1 => text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        2 => text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
        _ => unreachable!(),
    }
}
fn options(bytes: usize, rows: usize, skip: u64) -> RegexOptions {
    RegexOptions { max_matches: rows, skip_matches: skip, max_bytes_scanned: bytes as u64,
        max_transitions: 64 * 1024 * 1024 }
}

#[test]
fn windows_and_whole_capture_agree_across_decoder_boundaries_and_regex_assertions() {
    for encoding in 0..3 {
        let text = format!("\u{feff}{}😀 id12\0\nid345\n{}\u{feff} needle42\nEND",
            " ".repeat(16_380), " ".repeat(16_379));
        let bytes = encoded(&text, encoding);
        for syntax in [r"id\d{2,3}\0?", r"(?m:^id\d{3}$)", r"\bneedle\d{2}\b",
            r"(?s:😀.{1,12})", r"\A {2}", r"END\z", "\u{feff} needle"] {
            let pattern = RegexPattern::compile(syntax).unwrap();
            for (rows, skip) in [(0, 0), (1, 0), (1, 1), (8, 0), (8, u64::MAX)] {
                let limits = options(bytes.len(), rows, skip);
                let expected = scan_regex_capture(&bytes, &pattern, limits, || false).unwrap();
                let actual = scan_regex_finite_capture(&bytes, &pattern, limits, || false).unwrap();
                assert_eq!(actual.coverage, RegexCoverage::Complete, "{syntax} / {encoding}");
                assert_eq!(actual.matches_seen, expected.matches_seen, "{syntax} / {encoding}");
                assert_eq!(actual.matches, expected.matches, "{syntax} / {encoding}");
                assert_eq!(actual.skipped_matches(), expected.skipped_matches());
                assert_eq!(actual.has_more_matches(), expected.has_more_matches());
                assert_eq!(actual.scanned_bytes, bytes.len() as u64);
            }
        }
    }
}

#[test]
fn full_32_mebibyte_capture_keeps_late_ranges_and_counts_without_source_sized_scratch() {
    let mut bytes = vec![b'x'; MAX_REGEX_FINITE_CAPTURE_BYTES];
    let first = MAX_REGEX_SOURCE_BYTES + 29;
    let last = bytes.len() - 8;
    bytes[first..first + 8].copy_from_slice(b"needle12");
    bytes[last..].copy_from_slice(b"needle99");
    let pattern = RegexPattern::compile(r"needle\d{2}").unwrap();
    let limits = options(bytes.len(), 1, 1);
    let actual = scan_regex_finite_capture(&bytes, &pattern, limits, || false).unwrap();
    assert_eq!(actual.coverage, RegexCoverage::Complete);
    assert_eq!(actual.matches_seen, 2);
    assert_eq!(actual.matches.len(), 1);
    assert_eq!(actual.matches[0].occurrence_id, 2);
    assert_eq!(actual.matches[0].original_byte_range.start().get(), last as u64);
    assert_eq!(actual.matches[0].decoded_range.start().get(), last as u64);
    assert_eq!(actual.scanned_bytes, MAX_REGEX_FINITE_CAPTURE_BYTES as u64);
    assert!(!actual.has_more_matches());
    let accumulator = RegexAccumulator::new(limits).unwrap();
    assert_eq!(accumulator.windowed_scratch_bytes(64, &pattern).unwrap(),
        accumulator.windowed_scratch_bytes(bytes.len(), &pattern).unwrap());
    assert!(regex_finite_workspace_bytes(1).unwrap() < 8 * 1024 * 1024);
}

#[test]
fn utf16_decoded_expansion_no_longer_removes_a_valid_finite_member() {
    for encoding in [1, 2] {
        let prefix = format!("\u{feff}{}", "界".repeat(400_000));
        let bytes = encoded(&format!("{prefix}needle42"), encoding);
        assert!(bytes.len() < MAX_REGEX_SOURCE_BYTES);
        let pattern = RegexPattern::compile(r"needle\d{2}").unwrap();
        let limits = options(bytes.len(), 8, 0);
        assert_eq!(scan_regex_capture(&bytes, &pattern, limits, || false).unwrap().coverage,
            RegexCoverage::DecodedLimit);
        let actual = scan_regex_finite_capture(&bytes, &pattern, limits, || false).unwrap();
        assert!(actual.is_complete());
        assert_eq!(actual.matches_seen, 1);
        assert_eq!(actual.matches[0].original_byte_range.start().get(), encoded(&prefix, encoding).len() as u64);
        assert_eq!(actual.matches[0].decoded_range.start().get(), 1_200_000);
    }
}

#[test]
fn malformed_suffix_discards_already_finalized_prefix_matches() {
    for encoding in 0..3 {
        let mut bytes = encoded(&format!("\u{feff}needle12 {}", " ".repeat(40_000)), encoding);
        bytes.push(0xff); // malformed UTF-8, or a trailing half UTF-16 code unit
        let pattern = RegexPattern::compile(r"needle\d{2}").unwrap();
        let actual = scan_regex_finite_capture(&bytes, &pattern, options(bytes.len(), 8, 0), || false).unwrap();
        assert_eq!(actual.coverage, RegexCoverage::UnsupportedText);
        assert_eq!(actual.matches_seen, 0);
        assert!(actual.matches.is_empty());
        assert!(actual.transitions > 0);
    }
}

#[test]
fn byte_work_and_cancellation_limits_never_publish_tentative_members() {
    let pattern = RegexPattern::compile(r"needle\d{2}\z").unwrap();
    let bytes = b"needle12x";
    let limited = scan_regex_finite_capture(bytes, &pattern, options(bytes.len() - 1, 8, 0), || false).unwrap();
    assert_eq!(limited.coverage, RegexCoverage::ByteLimit);
    assert_eq!(limited.scanned_bytes, 0);
    assert!(limited.matches.is_empty());
    let work = scan_regex_finite_capture(bytes, &pattern,
        RegexOptions { max_transitions: 0, ..options(bytes.len(), 8, 0) }, || false).unwrap();
    assert_eq!(work.coverage, RegexCoverage::WorkLimit);
    assert_eq!((work.matches_seen, work.transitions), (0, 0));
    let empty = scan_regex_finite_capture(b"", &pattern,
        RegexOptions { max_transitions: 0, ..options(0, 8, 0) }, || false).unwrap();
    assert!(empty.is_complete());
    assert_eq!(scan_regex_finite_capture(b"x", &RegexPattern::compile("x+").unwrap(),
        options(1, 8, 0), || false).unwrap_err(), RegexError::UnboundedMatch);
    let mut total = 0;
    scan_regex_finite_capture(bytes, &pattern, options(bytes.len(), 8, 0), || { total += 1; false }).unwrap();
    for cancel_at in 1..=total {
        let mut calls = 0;
        let result = scan_regex_finite_capture(bytes, &pattern, options(bytes.len(), 8, 0),
            || { calls += 1; calls >= cancel_at }).unwrap();
        assert_eq!(result.coverage, RegexCoverage::Canceled, "checkpoint {cancel_at}");
        assert!(result.matches.is_empty()); assert_eq!(result.matches_seen, 0);
    }
}

#[test]
fn collection_windows_share_work_and_discard_incomplete_member_counts() {
    let pattern = RegexPattern::compile(r"id\d{2}").unwrap();
    let first = scan_regex_finite_capture(b"id12 id34", &pattern, options(9, 8, 0), || false).unwrap();
    let mut scan = RegexAccumulator::new(RegexOptions {
        max_transitions: first.transitions + 1, ..options(20, 1, 1)
    }).unwrap();
    let member = scan.scan_capture_windowed_with_transition_limit(b"id12 id34", &pattern, u64::MAX, || false).unwrap();
    assert_eq!(member.result.matches_seen, 2);
    assert_eq!(member.result.matches[0].occurrence_id, 2);
    assert_eq!(member.global_occurrence_id(&member.result.matches[0]).unwrap(), 2);
    let incomplete = scan.scan_capture_windowed_with_transition_limit(b"id56", &pattern, u64::MAX, || false).unwrap();
    assert_eq!(incomplete.result.coverage, RegexCoverage::WorkLimit);
    assert_eq!(incomplete.result.matches_seen, 0);
    assert!(incomplete.result.matches.is_empty());
    assert_eq!((scan.stats().matches_seen, scan.stats().stored_hits), (2, 1));
    assert_eq!(scan.stats().incomplete_members, 1);
    assert!(scan.stats().transitions <= first.transitions + 1);
    let count_only = scan_regex_finite_capture(b"id12 id34", &pattern, options(9, 0, 0), || false).unwrap();
    assert!(count_only.is_complete()); assert_eq!(count_only.matches_seen, 2);
    assert!(count_only.matches.is_empty());
}
