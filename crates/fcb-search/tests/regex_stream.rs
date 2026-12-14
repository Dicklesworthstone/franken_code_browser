#![forbid(unsafe_code)]

//! Finite-width streaming must preserve the complete regex language across
//! bounded flushes, while keeping the caller's exact source coordinates.

use std::sync::Arc;
use fcb_search::normalized::SourceScalar;
use fcb_search::regex::{
    RegexCoverage, RegexError, RegexMatch, RegexOptions, RegexPattern,
    RegexStreamCursor, scan_regex_text,
};

#[derive(Clone, Copy)]
enum Encoding { Utf8, Utf16 }

#[derive(Debug, Eq, PartialEq)]
struct Witness { matched: RegexMatch, text: String }

struct Run {
    hits: Vec<Witness>,
    coverage: RegexCoverage,
    transitions: u64,
    matches_seen: u64,
}

fn drain(cursor: &mut RegexStreamCursor, hits: &mut Vec<Witness>) {
    while let Some(matched) = cursor.next_match() {
        assert_eq!(matched.occurrence_id, hits.len() as u64 + 1);
        let text = cursor.matched_text(&matched).unwrap().to_owned();
        hits.push(Witness { matched, text });
    }
    assert!(!cursor.has_pending_matches());
}

fn scalar(ch: char, decoded_start: u64, raw_start: u64, encoding: Encoding) -> SourceScalar {
    let raw_bytes = match encoding { Encoding::Utf8 => ch.len_utf8(), Encoding::Utf16 => ch.len_utf16() * 2 };
    SourceScalar { ch, raw_start, raw_end: raw_start + raw_bytes as u64,
        decoded_start, decoded_end: decoded_start + ch.len_utf8() as u64 }
}

fn run(pattern: Arc<RegexPattern>, text: &str, raw_base: u64,
    encoding: Encoding, limit: u64) -> Run {
    let mut cursor = RegexStreamCursor::new(pattern, limit).unwrap();
    let mut hits = Vec::new();
    let mut raw = raw_base;
    for (decoded, ch) in text.char_indices() {
        if cursor.is_finished() { break; }
        let value = scalar(ch, decoded as u64, raw, encoding);
        raw = value.raw_end;
        cursor.push(value, || false).unwrap();
        drain(&mut cursor, &mut hits);
    }
    // EOF may require several bounded flushes. Finishing an empty observation
    // and finishing after the last nonempty batch use exactly the same API.
    let mut finishes = 0;
    while !cursor.is_finished() {
        cursor.finish(|| false).unwrap();
        drain(&mut cursor, &mut hits);
        finishes += 1;
        assert!(finishes <= text.chars().count() + 2, "EOF failed to make progress");
    }
    drain(&mut cursor, &mut hits);
    Run { hits, coverage: cursor.coverage().unwrap(), transitions: cursor.transitions(),
        matches_seen: cursor.matches_seen() }
}

fn search(pattern: &str, text: &str) -> Run {
    let result = run(Arc::new(RegexPattern::compile(pattern).unwrap()), text, 0, Encoding::Utf8, u64::MAX);
    assert_eq!(result.coverage, RegexCoverage::Complete, "{pattern:?}");
    assert_eq!(result.matches_seen, result.hits.len() as u64);
    result
}

fn ranges(result: &Run) -> Vec<(u64, u64)> {
    result.hits.iter().map(|hit| (hit.matched.decoded_range.start().get(),
        hit.matched.decoded_range.end().get())).collect()
}

fn assert_oracle(pattern: Arc<RegexPattern>, text: &str) {
    let expected = scan_regex_text(text, &pattern,
        RegexOptions { max_transitions: u64::MAX, ..RegexOptions::default() }, || false).unwrap();
    assert_eq!(expected.coverage, RegexCoverage::Complete);
    let actual = run(pattern, text, 0, Encoding::Utf8, u64::MAX);
    assert_eq!(actual.coverage, RegexCoverage::Complete);
    assert_eq!(actual.matches_seen, expected.matches_seen, "{text:?}");
    assert_eq!(actual.hits.iter().map(|hit| hit.matched).collect::<Vec<_>>(), expected.matches, "{text:?}");
    for hit in &actual.hits {
        let start = hit.matched.decoded_range.start().get() as usize;
        let end = hit.matched.decoded_range.end().get() as usize;
        assert_eq!(hit.text, text[start..end], "{text:?}");
    }
}

#[test]
fn width_admission_is_structural_and_erases_zero_count_subtrees() {
    for (pattern, width) in [
        ("a", 1), ("ab?", 2), ("a{2,4}", 4), ("(?:ab|c){1,3}", 6),
        (r"(?m:\bfoo\b)\r?", 4), ("(?:a+){0}b", 1),
        ("(?:a{256}){0}b", 1), ("(?s:.{255})", 255),
    ] {
        let compiled = Arc::new(RegexPattern::compile(pattern).unwrap());
        assert_eq!(compiled.max_match_scalars(), Some(width), "{pattern}");
        assert!(RegexStreamCursor::new(compiled, u64::MAX).is_ok(), "{pattern}");
    }
    for pattern in ["a+", "a*b", "a{1,}", "(?:a{0,2}b)+", "a|b{1,}"] {
        let compiled = Arc::new(RegexPattern::compile(pattern).unwrap());
        assert_eq!(compiled.max_match_scalars(), None, "{pattern}");
        assert_eq!(RegexStreamCursor::new(compiled, u64::MAX).err().unwrap(),
            RegexError::UnboundedMatch, "{pattern}");
    }
    assert_eq!(RegexError::UnboundedMatch.code(), "REGEX_UNBOUNDED_MATCH");
    assert_eq!(ranges(&search("(?:a+){0}b", "aab")), [(2, 3)]);
}

#[test]
fn short_languages_and_multi_window_corpora_agree_with_complete_scans() {
    let patterns = [
        "a|ab", "a{1,3}", "a?b", "(?:ab|ba){1,2}", "(?s:.{1,3})",
        "(?m:^a$)", r"\b[a-b]{1,2}\b", r"\Bé\B", r"\A(?:a|é){1,3}",
        "(?:a+){0}b", r"a(?:\n|é)?b", "(?s:a.|b.)", "(?:ab){1,2}|b",
        "(?m:^a$)|(?s:é.)", r"a\z", r"\Aa", r"a\b|a\B",
    ];
    let mut words = vec![String::new()];
    let mut frontier = vec![String::new()];
    for _ in 0..4 {
        let mut next = Vec::new();
        for prefix in &frontier {
            for ch in ['a', 'b', '\n', 'é'] {
                let mut word = prefix.clone();
                word.push(ch);
                next.push(word);
            }
        }
        words.extend(next.iter().cloned());
        frontier = next;
    }
    for pattern in patterns {
        let compiled = Arc::new(RegexPattern::compile(pattern).unwrap());
        for text in &words { assert_oracle(Arc::clone(&compiled), text); }
        // The short oracle corpus exercises EOF; these inputs also force the
        // bounded-prefix publication and retained-suffix paths several times.
        for prefix in [0, 1, 61, 62, 63, 64, 65, 126, 127, 128] {
            let text = "x".repeat(prefix) + &"aab\néaé\nabba\n".repeat(24);
            assert_oracle(Arc::clone(&compiled), &text);
        }
    }
}

#[test]
fn filtered_batches_keep_lookahead_alternatives_and_previous_match_exclusions() {
    for prefix in [61, 63, 64, 65, 126, 127, 128, 129, 191] {
        let text = format!("{}START{}END\nWARN42\nERROR99\n😀🚥\n",
            "x".repeat(prefix), "q".repeat(140));
        for pattern in [
            r"START.{140}END", r"q{70}END", r"START.{140}|q{8}END",
            r"(?m)^(?:WARN|ERROR)[0-9]{2}$", r"(?m)^(?:WARN|x{2})[0-9]{2}$",
            r"(?m)^.{0,80}END$", r"(?:ERROR)?99", r"😀🚥\n\z",
        ] {
            assert_oracle(Arc::new(RegexPattern::compile(pattern).unwrap()), &text);
        }
    }
    // A prefix alone can never prove the whole spelling or its assertions.
    let text = "not-a-needle NEEDLEx\n".repeat(80) + "\nNEEDLE";
    let result = search(r"(?m)^NEEDLE$", &text);
    assert_eq!(result.matches_seen, 1);
    assert_eq!(result.hits[0].matched.original_byte_range.start().get(), (text.len() - 6) as u64);
}

#[test]
fn every_rejected_window_charges_probes_and_obeys_cancellation_before_publication() {
    let compiled = Arc::new(RegexPattern::compile("needle").unwrap());
    assert_eq!(compiled.literal_probe_count(), 1);
    // 64 possible starts plus six lookahead bytes contain 68 trigrams.
    for (limit, cancel, coverage, filtered) in [
        (0, false, Some(RegexCoverage::WorkLimit), 0),
        (67, false, Some(RegexCoverage::WorkLimit), 0),
        (68, false, None, 1),
        (68, true, Some(RegexCoverage::Canceled), 0),
    ] {
        let mut cursor = RegexStreamCursor::new(Arc::clone(&compiled), limit).unwrap();
        for offset in 0..69 {
            cursor.push(scalar('x', offset, offset, Encoding::Utf8), || false).unwrap();
        }
        let mut polls = 0;
        cursor.push(scalar('x', 69, 69, Encoding::Utf8), || {
            polls += 1;
            cancel && polls == 3
        }).unwrap();
        assert_eq!(cursor.coverage(), coverage);
        assert_eq!(cursor.filtered_windows(), filtered);
        assert_eq!(cursor.transitions(), limit);
        assert_eq!(cursor.matches_seen(), 0);
        assert!(!cursor.has_pending_matches());
    }
}

#[test]
fn leftmost_longest_selection_survives_a_match_crossing_the_flush_cut() {
    let text = "x".repeat(63) + "ab" + &"x".repeat(130);
    for pattern in ["a|ab", "ab|a"] {
        assert_eq!(ranges(&search(pattern, &text)), [(63, 65)], "{pattern}");
    }
    let text = "a".repeat(500);
    let result = search("(?:aa|a){1,3}", &text);
    let expected: Vec<_> = (0..500u64).step_by(6).map(|start| (start, (start + 6).min(500))).collect();
    assert_eq!(ranges(&result), expected);
    assert_eq!(result.hits.last().unwrap().text, "aa");
    for hit in &result.hits[..result.hits.len() - 1] { assert_eq!(hit.text, "aaaaaa"); }
}

#[test]
fn ascii_word_context_survives_both_sides_of_every_window() {
    for prefix in [1, 61, 62, 63, 64, 65, 125, 126, 127, 128, 129, 253, 254, 255, 256] {
        let text = "x".repeat(prefix) + "foo foo_ _foo éfoo😀 (foo)\nfoo";
        let n = prefix as u64;
        assert_eq!(ranges(&search(r"\bfoo\b", &text)),
            [(n + 16, n + 19), (n + 25, n + 28), (n + 30, n + 33)]);
        assert_eq!(ranges(&search(r"\Bfoo", &text)), [(n, n + 3), (n + 10, n + 13)]);
        assert_eq!(ranges(&search(r"foo\B", &text)), [(n + 4, n + 7)]);
    }
    assert_eq!(ranges(&search(r"\Bé\B", "é😀é")), [(0, 2), (6, 8)]);
    assert_eq!(ranges(&search(r"\bé\b", "aéa")), [(1, 3)]);
}

#[test]
fn multiline_is_lf_only_and_absolute_anchors_do_not_follow_windows() {
    for prefix in [1, 61, 62, 63, 64, 65, 126, 127, 128, 255] {
        let n = prefix as u64;
        let text = "x".repeat(prefix) + "\nfoo\r\nfoo\nxfoo\nfoo";
        assert_eq!(ranges(&search("(?m:^foo$)", &text)), [(n + 6, n + 9), (n + 15, n + 18)]);
        assert_eq!(ranges(&search(r"(?m:^foo\r?$)", &text)),
            [(n + 1, n + 5), (n + 6, n + 9), (n + 15, n + 18)]);
        assert!(search(r"\Afoo", &text).hits.is_empty());
        assert_eq!(ranges(&search(r"(?m:foo\z)", &text)), [(n + 15, n + 18)]);
        assert_eq!(ranges(&search("foo$", &text)), [(n + 15, n + 18)]);
        let text = "foo".to_owned() + &"x".repeat(prefix) + "foo";
        for pattern in [r"\Afoo|foo\z", "^foo|foo$"] {
            assert_eq!(ranges(&search(pattern, &text)), [(0, 3), (n + 3, n + 6)]);
        }
    }
    assert!(search("(?m:^foo$)", "x\rfoo\r").hits.is_empty());
    assert!(search("(?m:^foo$)", "x\u{2028}foo\u{2028}").hits.is_empty());
}

#[test]
fn pending_suffix_is_not_eof_and_right_assertions_wait_for_real_context() {
    for pattern in [r"foo\z", "foo$", r"\bfoo\b"] {
        for successor in [None, Some('r'), Some(' ')] {
            let mut cursor = RegexStreamCursor::new(Arc::new(RegexPattern::compile(pattern).unwrap()), u64::MAX).unwrap();
            let mut hits = Vec::new();
            let text = " ".repeat(64) + "foo";
            for (offset, ch) in text.char_indices() {
                cursor.push(scalar(ch, offset as u64, offset as u64, Encoding::Utf8), || false).unwrap();
                drain(&mut cursor, &mut hits);
            }
            assert!(hits.is_empty(), "slice exhaustion must not satisfy {pattern}");
            assert_eq!(cursor.coverage(), None);
            assert!(!cursor.is_finished());
            if let Some(ch) = successor {
                cursor.push(scalar(ch, 67, 67, Encoding::Utf8), || false).unwrap();
                drain(&mut cursor, &mut hits);
                assert!(hits.is_empty());
            }
            while !cursor.is_finished() {
                cursor.finish(|| false).unwrap();
                drain(&mut cursor, &mut hits);
            }
            let expected = successor.is_none() || (pattern == r"\bfoo\b" && successor == Some(' '));
            assert_eq!(hits.len(), usize::from(expected), "{pattern}, {successor:?}");
            if expected {
                assert_eq!(hits[0].matched.decoded_range.start().get(), 64);
                assert_eq!(hits[0].matched.decoded_range.end().get(), 67);
                assert_eq!(hits[0].text, "foo");
            }
            assert_eq!(cursor.coverage(), Some(RegexCoverage::Complete));
        }
    }
}

#[test]
fn unicode_scalars_keep_utf8_utf16_and_full_width_source_coordinates() {
    let text = "😀\ncat\né\ncat\né\r\n";
    let compiled = Arc::new(RegexPattern::compile(r"(?m:^cat$)\n(?s:é.)").unwrap());
    for (encoding, raw_base, expected_raw) in [
        (Encoding::Utf8, 0, vec![(5, 12), (12, 19)]),
        (Encoding::Utf8, 3, vec![(8, 15), (15, 22)]),
        (Encoding::Utf16, 2, vec![(8, 20), (20, 32)]),
        (Encoding::Utf16, (1u64 << 40) + 2,
            vec![((1u64 << 40) + 8, (1u64 << 40) + 20), ((1u64 << 40) + 20, (1u64 << 40) + 32)]),
    ] {
        let result = run(Arc::clone(&compiled), text, raw_base, encoding, u64::MAX);
        assert_eq!(result.coverage, RegexCoverage::Complete);
        assert_eq!(ranges(&result), [(5, 12), (12, 19)]);
        assert_eq!(result.hits.iter().map(|hit| (hit.matched.original_byte_range.start().get(),
            hit.matched.original_byte_range.end().get())).collect::<Vec<_>>(), expected_raw);
        assert_eq!(result.hits.iter().map(|hit| hit.text.as_str()).collect::<Vec<_>>(), ["cat\né\n", "cat\né\r"]);
    }
    // The cursor receives decoded scalars: a BOM skipped by the caller changes
    // raw origin only, while a supplied U+FEFF remains ordinary text.
    let anchored = Arc::new(RegexPattern::compile(r"\A😀").unwrap());
    let result = run(anchored, "😀", 2, Encoding::Utf16, u64::MAX);
    assert_eq!(ranges(&result), [(0, 4)]);
    assert_eq!(result.hits[0].matched.original_byte_range.start().get(), 2);
    assert_eq!(result.hits[0].matched.original_byte_range.end().get(), 6);
    assert!(search(r"\Afoo", "\u{feff}foo").hits.is_empty());
}

#[test]
fn maximum_width_is_scalars_and_witnesses_cross_several_flushes() {
    let text = "😀".repeat(765) + "é";
    let compiled = Arc::new(RegexPattern::compile("(?s:.{255})").unwrap());
    assert_eq!(compiled.max_match_scalars(), Some(255));
    for encoding in [Encoding::Utf8, Encoding::Utf16] {
        let result = run(Arc::clone(&compiled), &text, 2, encoding, u64::MAX);
        assert_eq!(result.coverage, RegexCoverage::Complete);
        assert_eq!(ranges(&result), [(0, 1020), (1020, 2040), (2040, 3060)]);
        assert_eq!(result.matches_seen, 3);
        for (ordinal, hit) in result.hits.iter().enumerate() {
            assert_eq!(hit.text.chars().count(), 255);
            assert_eq!(hit.text.len(), 1020);
            assert_eq!(hit.matched.original_byte_range.start().get(), 2 + ordinal as u64 * 1020);
            assert_eq!(hit.matched.original_byte_range.end().get(), 2 + (ordinal as u64 + 1) * 1020);
        }
    }
}

#[test]
fn work_is_cumulative_and_a_cutoff_never_publishes_an_unproved_suffix() {
    let text = "abcd ".repeat(100);
    let compiled = Arc::new(RegexPattern::compile("[a-z]{1,3}").unwrap());
    let complete = run(Arc::clone(&compiled), &text, 0, Encoding::Utf8, u64::MAX);
    assert_eq!(complete.coverage, RegexCoverage::Complete);
    assert_eq!(complete.matches_seen, 200);
    assert!(complete.transitions > 1);
    let exact = run(Arc::clone(&compiled), &text, 0, Encoding::Utf8, complete.transitions);
    assert_eq!(exact.coverage, RegexCoverage::Complete);
    assert_eq!(exact.transitions, complete.transitions);
    assert_eq!(exact.hits, complete.hits);
    let limited = run(Arc::clone(&compiled), &text, 0, Encoding::Utf8, complete.transitions - 1);
    assert_eq!(limited.coverage, RegexCoverage::WorkLimit);
    assert_eq!(limited.transitions, complete.transitions - 1);
    assert!(limited.matches_seen > 0);
    assert!(limited.matches_seen < complete.matches_seen);
    assert_eq!(limited.hits, complete.hits[..limited.hits.len()]);
    let zero = run(compiled, &text, 0, Encoding::Utf8, 0);
    assert_eq!(zero.coverage, RegexCoverage::WorkLimit);
    assert_eq!(zero.transitions, 0);
    assert_eq!(zero.matches_seen, 0);
    assert!(zero.hits.is_empty());
}

#[test]
fn cancellation_preserves_only_previously_finalized_matches() {
    let compiled = Arc::new(RegexPattern::compile("a").unwrap());
    let mut immediate = RegexStreamCursor::new(Arc::clone(&compiled), u64::MAX).unwrap();
    immediate.push(scalar('a', 0, 0, Encoding::Utf8), || true).unwrap();
    assert_eq!(immediate.coverage(), Some(RegexCoverage::Canceled));
    assert!(immediate.is_finished());
    assert_eq!(immediate.matches_seen(), 0);
    assert_eq!(immediate.transitions(), 0);
    assert!(immediate.next_match().is_none());

    let mut cursor = RegexStreamCursor::new(compiled, u64::MAX).unwrap();
    let mut hits = Vec::new();
    for offset in 0..70 {
        cursor.push(scalar('a', offset, offset, Encoding::Utf8), || false).unwrap();
        drain(&mut cursor, &mut hits);
    }
    assert_eq!(hits.len(), 64);
    let accepted = cursor.matches_seen();
    cursor.push(scalar('a', 70, 70, Encoding::Utf8), || true).unwrap();
    drain(&mut cursor, &mut hits);
    assert_eq!(cursor.coverage(), Some(RegexCoverage::Canceled));
    assert!(cursor.is_finished());
    assert_eq!(cursor.matches_seen(), accepted);
    assert_eq!(hits.len(), 64);
    assert_eq!(hits.last().unwrap().matched.decoded_range.end().get(), 64);
}

#[test]
fn invalid_scalar_ranges_and_undrained_batches_preserve_the_accepted_position() {
    let pattern = Arc::new(RegexPattern::compile("a").unwrap());
    let mut cursor = RegexStreamCursor::new(Arc::clone(&pattern), u64::MAX).unwrap();
    for offset in 0..65 {
        cursor.push(scalar('a', offset, offset, Encoding::Utf8), || false).unwrap();
    }
    assert!(cursor.has_pending_matches());
    assert_eq!(cursor.matches_seen(), 64);
    assert_eq!(cursor.push(scalar('a', 65, 65, Encoding::Utf8), || false), Err(RegexError::InvalidOptions));
    assert_eq!(cursor.finish(|| false), Err(RegexError::InvalidOptions));
    let mut hits = Vec::new();
    drain(&mut cursor, &mut hits);
    assert_eq!(hits.len(), 64);

    for invalid in [
        SourceScalar { ch: 'a', raw_start: 65, raw_end: 66, decoded_start: 66, decoded_end: 67 },
        SourceScalar { ch: 'a', raw_start: 65, raw_end: 66, decoded_start: 65, decoded_end: 67 },
        SourceScalar { ch: 'a', raw_start: 66, raw_end: 67, decoded_start: 65, decoded_end: 66 },
        SourceScalar { ch: 'a', raw_start: 64, raw_end: 65, decoded_start: 65, decoded_end: 66 },
        SourceScalar { ch: 'a', raw_start: 65, raw_end: 65, decoded_start: 65, decoded_end: 66 },
        SourceScalar { ch: 'a', raw_start: 65, raw_end: 70, decoded_start: 65, decoded_end: 66 },
    ] {
        assert_eq!(cursor.push(invalid, || false), Err(RegexError::InvalidRange));
        assert_eq!(cursor.coverage(), None);
        assert_eq!(cursor.matches_seen(), 64);
        assert_eq!(cursor.matched_text(&hits[0].matched).unwrap(), "a");
    }
    cursor.push(scalar('a', 65, 65, Encoding::Utf8), || false).unwrap();
    while !cursor.is_finished() {
        cursor.finish(|| false).unwrap();
        drain(&mut cursor, &mut hits);
    }
    assert_eq!(cursor.coverage(), Some(RegexCoverage::Complete));
    assert_eq!(hits.len(), 66);
    assert_eq!(hits.last().unwrap().matched.decoded_range.end().get(), 66);

    let mut high = RegexStreamCursor::new(pattern, u64::MAX).unwrap();
    assert_eq!(high.push(scalar('a', 1, 40, Encoding::Utf8), || false), Err(RegexError::InvalidRange));
    high.push(scalar('a', 0, u64::MAX - 1, Encoding::Utf8), || false).unwrap();
    high.finish(|| false).unwrap();
    let matched = high.next_match().unwrap();
    assert_eq!(matched.original_byte_range.start().get(), u64::MAX - 1);
    assert_eq!(matched.original_byte_range.end().get(), u64::MAX);
    assert_eq!(high.matched_text(&matched).unwrap(), "a");
    assert!(high.next_match().is_none());
    assert_eq!(high.coverage(), Some(RegexCoverage::Complete));
}
