#![forbid(unsafe_code)]

//! Lexical and scoped m/s extensions, preserving the existing global grammar.

use fcb_search::regex::{
    MAX_REGEX_PATTERN_BYTES, MAX_REGEX_STATES, RegexCoverage, RegexError,
    RegexOptions, RegexPattern, RegexResult, scan_regex_capture, scan_regex_text,
};

fn search(pattern: &str, text: &str) -> RegexResult {
    let compiled = RegexPattern::compile(pattern)
        .unwrap_or_else(|error| panic!("{pattern:?}: {error}"));
    let result = scan_regex_text(text, &compiled, RegexOptions::default(), || false).unwrap();
    assert_eq!(result.coverage, RegexCoverage::Complete, "{pattern:?}");
    result
}

fn ranges(result: &RegexResult) -> Vec<(u64, u64)> {
    result.matches.iter().map(|matched| {
        (matched.decoded_range.start().get(), matched.decoded_range.end().get())
    }).collect()
}

fn mapped_ranges(result: &RegexResult) -> Vec<(u64, u64, u64, u64)> {
    result.matches.iter().map(|matched| {
        (matched.original_byte_range.start().get(), matched.original_byte_range.end().get(),
            matched.decoded_range.start().get(), matched.decoded_range.end().get())
    }).collect()
}

fn utf16(text: &str, little: bool) -> Vec<u8> {
    let mut bytes = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&if little { unit.to_le_bytes() } else { unit.to_be_bytes() });
    }
    bytes
}

#[test]
fn previously_refused_lexical_and_scoped_spellings_now_match() {
    for pattern in ["(?m-s)a", "(?-m)a", "(?m:a)", "(?s:a)", "(?ms:a)",
        "(?m)(?-s)a", "a(?s)", "(?:a(?m))", "((?m)a)", "(?m)(?:a)(?s)"] {
        assert_eq!(ranges(&search(pattern, "a")), [(0, 1)], "{pattern}");
    }
    assert_eq!(ranges(&search("a(?m)b", "ab")), [(0, 2)]);
    for pattern in ["a|(?m)b", "(?m)a|(?s)b"] {
        assert_eq!(ranges(&search(pattern, "ab")), [(0, 1), (1, 2)], "{pattern}");
    }
}

#[test]
fn prefix_flags_apply_from_their_lexical_position() {
    assert!(search(r"a.(?s)b.", "a\nb\n").matches.is_empty());
    assert_eq!(ranges(&search(r"a.(?s)b.", "axb\n")), [(0, 4)]);
    assert_eq!(ranges(&search(r"a(?s).b.", "a\nb\n")), [(0, 4)]);
    assert_eq!(ranges(&search(r"(?s)a.(?-s)b.", "a\nbc")), [(0, 4)]);
    assert!(search(r"(?s)a.(?-s)b.", "a\nb\n").matches.is_empty());
    assert_eq!(ranges(&search(r"a\n(?m)^b$", "a\nb\n")), [(0, 3)]);
    assert!(search(r"(?m)^a$\n(?-m)^b$", "a\nb").matches.is_empty());
}

#[test]
fn ordinary_noncapturing_and_scoped_groups_restore_their_parent_flags() {
    for pattern in [r"(?s:a.)b.", r"((?s)a.)b.", r"(?:(?s)a.)b."] {
        assert_eq!(ranges(&search(pattern, "a\nbc")), [(0, 4)], "{pattern}");
        assert!(search(pattern, "a\nb\n").matches.is_empty(), "{pattern}");
    }
    for pattern in [r"(?m:^cat$)\n^tail", r"((?m)^cat$)\n^tail", r"(?:(?m)^cat$)\n^tail"] {
        assert!(search(pattern, "noise\ncat\ntail").matches.is_empty(), "{pattern}");
    }
    assert_eq!(ranges(&search(r"(?m:^cat$)\ntail", "noise\ncat\ntail")), [(6, 14)]);
    assert_eq!(ranges(&search(r"(?s)a(?-s:.)b.", "axb\n")), [(0, 4)]);
    assert!(search(r"(?s)a(?-s:.)b.", "a\nb\n").matches.is_empty());
    assert_eq!(ranges(&search(r"(?s)(?-s:a(?s:.)b).", "a\nb\n")), [(0, 4)]);
}

#[test]
fn lexical_flags_cross_later_alternatives_but_not_enclosing_group_ends() {
    assert_eq!(ranges(&search(r"a(?s).|b.", "b\n")), [(0, 2)]);
    assert_eq!(ranges(&search(r"(?m)^a$|(?-m)^b$", "a\nb")), [(0, 1)]);
    for pattern in [r"(a(?s).|b.)c.", r"(?:a(?s).|b.)c."] {
        assert_eq!(ranges(&search(pattern, "b\ncx")), [(0, 4)], "{pattern}");
        assert!(search(pattern, "b\nc\n").matches.is_empty(), "{pattern}");
    }
    assert_eq!(ranges(&search(r"(?s:a|a.*z)", "a\nz")), [(0, 3)]);
}

#[test]
fn duplicates_on_one_side_are_idempotent_and_opposite_sides_conflict() {
    for prefix in ["(?mm-ss)", "(?mmm-sss)", "(?m)(?m)(?-s)(?-s)"] {
        let pattern = format!("{prefix}^a.b$");
        assert_eq!(ranges(&search(&pattern, "pre\naXb\npost")), [(4, 7)], "{prefix}");
        assert!(search(&pattern, "a\nb").matches.is_empty(), "{prefix}");
    }
    assert_eq!(ranges(&search(r"(?mm-ss:^a.b$)", "pre\naXb\npost")), [(4, 7)]);
    assert_eq!(ranges(&search(r"(?ss-mm:^a.b$)", "a\nb")), [(0, 3)]);
    assert_eq!(ranges(&search(r"(?ms)(?-mmss:a.b)", "axb")), [(0, 3)]);
    assert!(search(r"(?ms)(?-mmss:a.b)", "a\nb").matches.is_empty());
    for pattern in [r"(?m-m)a", r"(?s-s:a)", r"(?mm-m:a)", r"(?ms-sm)a", r"(?s-mms:a)"] {
        assert_eq!(RegexPattern::compile(pattern).unwrap_err(), RegexError::Syntax, "{pattern}");
    }
}

#[test]
fn malformed_disable_groups_and_unknown_flags_have_explicit_errors() {
    for pattern in [r"(?-)a", r"(?m-)a", r"(?-:a)", r"(?m-:a)", r"(?m--s)a"] {
        assert!(RegexPattern::compile(pattern).is_err(), "{pattern}");
    }
    for pattern in [r"(?m-s", r"(?m:a", r"(?-m:a", r"(?s-m:a"] {
        assert_eq!(RegexPattern::compile(pattern).unwrap_err(), RegexError::Syntax, "{pattern}");
    }
    for pattern in [r"(?i:a)", r"(?m-i:a)", r"(?-x)a", r"(?m:q(?i:a))", r"(?s:(?=a)a)"] {
        assert_eq!(RegexPattern::compile(pattern).unwrap_err(), RegexError::UnsupportedSyntax, "{pattern}");
    }
    for pattern in [r"(?m:)", r"(?-ms:)", r"(?m)(?-s)", r"(?s:.*)"] {
        assert_eq!(RegexPattern::compile(pattern).unwrap_err(), RegexError::NullablePattern, "{pattern}");
    }
    for pattern in [r"(?m:^)+a", r"(?s:){2}a", r"(?m:\b)*a"] {
        assert_eq!(RegexPattern::compile(pattern).unwrap_err(), RegexError::NullableRepetition, "{pattern}");
    }
}

#[test]
fn leading_flag_budget_compatibility_survives_a_scoped_body() {
    let body = "(?-m:a)";
    let prefix = "(?m)".repeat((MAX_REGEX_PATTERN_BYTES - body.len()) / 4);
    let pattern = format!("{prefix}{body}");
    assert_eq!(RegexPattern::compile(&pattern).unwrap().state_count(), 2);
    assert_eq!(ranges(&search(&pattern, "a")), [(0, 1)]);
    let longest = format!("(?{}:a)", "m".repeat(MAX_REGEX_PATTERN_BYTES - 5));
    assert_eq!(longest.len(), MAX_REGEX_PATTERN_BYTES);
    assert_eq!(RegexPattern::compile(&longest).unwrap().state_count(), 2);
    assert_eq!(RegexPattern::compile(&(longest + "a")).unwrap_err(), RegexError::PatternTooLong);
}

#[test]
fn scoped_groups_keep_nesting_and_expansion_bounds() {
    let deepest = format!("{}a{}", "(?s:".repeat(32), ")".repeat(32));
    assert_eq!(ranges(&search(&deepest, "a")), [(0, 1)]);
    let too_deep = format!("{}a{}", "(?s:".repeat(33), ")".repeat(33));
    assert_eq!(RegexPattern::compile(&too_deep).unwrap_err(), RegexError::NestingLimit);
    assert_eq!(RegexPattern::compile("(?s:a{255})").unwrap().state_count(), MAX_REGEX_STATES);
    assert_eq!(RegexPattern::compile("(?s:a{256})").unwrap_err(), RegexError::StateLimit);
    assert_eq!(ranges(&search(r"(?s:a.){2}.", "a\na\nx")), [(0, 5)]);
    assert!(search(r"(?s:a.){2}.", "a\na\n\n").matches.is_empty());
}

#[test]
fn scoped_multiline_keeps_absolute_anchors_and_lf_only_line_semantics() {
    assert_eq!(ranges(&search(r"(?m:\Acat$)", "cat\ncat")), [(0, 3)]);
    assert_eq!(ranges(&search(r"(?m:^cat\z)", "cat\ncat")), [(4, 7)]);
    assert!(search(r"(?m)(?-m:^cat$)", "cat\ncat").matches.is_empty());
    assert_eq!(ranges(&search(r"(?m)(?-m:^cat$)", "cat")), [(0, 3)]);
    assert_eq!(ranges(&search(r"(?m:^cat$)", "cat\r\ncat\n")), [(5, 8)]);
    assert!(search(r"(?m:^cat$)", "x\rcat").matches.is_empty());
    assert!(search(r"(?m:^cat$)", "x\u{2028}cat").matches.is_empty());
}

#[test]
fn scoped_flags_preserve_unicode_and_original_encoding_ranges() {
    let text = "😀\ncat\né\ncat\né\r\n";
    let pattern = RegexPattern::compile(r"(?m:^cat$)\n(?s:é.)").unwrap();
    let utf8_bom = [vec![0xef, 0xbb, 0xbf], text.as_bytes().to_vec()].concat();
    for (bytes, expected) in [
        (text.as_bytes().to_vec(), vec![(5, 12, 5, 12), (12, 19, 12, 19)]),
        (utf8_bom, vec![(8, 15, 5, 12), (15, 22, 12, 19)]),
        (utf16(text, true), vec![(8, 20, 5, 12), (20, 32, 12, 19)]),
        (utf16(text, false), vec![(8, 20, 5, 12), (20, 32, 12, 19)]),
    ] {
        let result = scan_regex_capture(&bytes, &pattern, RegexOptions::default(), || false).unwrap();
        assert!(result.is_complete());
        assert_eq!(result.matches_seen, 2);
        assert_eq!(mapped_ranges(&result), expected);
        let options = RegexOptions { skip_matches: 1, max_matches: 1, ..RegexOptions::default() };
        let page = scan_regex_capture(&bytes, &pattern, options, || false).unwrap();
        assert!(page.is_complete());
        assert_eq!(page.matches_seen, 2);
        assert_eq!(page.matches[0].occurrence_id, 2);
        assert_eq!(page.matches, result.matches[1..]);
        assert!(!page.has_more_matches());
    }
    assert_eq!(ranges(&search(r"(?s:^a.b$)", "a😀b")), [(0, 6)]);
}

#[test]
fn scoped_flags_keep_exact_instruction_work_and_cutoff_accounting() {
    let text = "😀\ncat\né\ncat\né\r\n";
    let pattern = RegexPattern::compile(r"(?m:^cat$)\n(?s:é.)").unwrap();
    let complete = scan_regex_text(text, &pattern, RegexOptions::default(), || false).unwrap();
    assert!(complete.is_complete());
    assert_eq!(complete.matches_seen, 2);
    let work = pattern.state_count() as u64 * (text.chars().count() as u64 + 1);
    assert_eq!(complete.transitions, work);
    let options = RegexOptions { max_transitions: work, ..RegexOptions::default() };
    let exact = scan_regex_text(text, &pattern, options, || false).unwrap();
    assert!(exact.is_complete());
    assert_eq!(exact.matches, complete.matches);
    let options = RegexOptions { max_transitions: work - 1, ..options };
    let limited = scan_regex_text(text, &pattern, options, || false).unwrap();
    assert_eq!(limited.coverage, RegexCoverage::WorkLimit);
    assert_eq!(limited.transitions, work - 1);
    assert_eq!(limited.matches_seen, 0);
    assert!(limited.matches.is_empty());
}
