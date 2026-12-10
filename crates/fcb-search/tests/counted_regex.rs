use fcb_search::regex::{MAX_REGEX_STATES, RegexCoverage, RegexError, RegexOptions,
    RegexPattern, scan_regex_capture, scan_regex_text};

fn ranges(text: &str, pattern: &str) -> Vec<(u64, u64)> {
    let pattern = RegexPattern::compile(pattern).unwrap();
    let result = scan_regex_text(text, &pattern, RegexOptions::default(), || false).unwrap();
    assert!(result.is_complete(), "{:?}", result.coverage);
    result.matches.iter().map(|hit| (hit.original_byte_range.start().get(),
        hit.original_byte_range.end().get())).collect()
}

fn utf16(text: &str, little: bool) -> Vec<u8> {
    let mut bytes = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&if little { unit.to_le_bytes() } else { unit.to_be_bytes() });
    }
    bytes
}

#[test]
fn exact_bounded_and_open_counts_choose_longest_nonoverlapping_matches() {
    assert_eq!(ranges("aaaaaaa", "a{2}"), [(0, 2), (2, 4), (4, 6)]);
    assert_eq!(ranges("aaaaaaa", "a{2,3}"), [(0, 3), (3, 6)]);
    assert_eq!(ranges("a aa aaaa aaa", "a{2,}"), [(2, 4), (5, 9), (10, 13)]);
    assert_eq!(ranges("b ab aab aaab aaaab", "a{0,2}b"),
        [(0, 1), (2, 4), (5, 8), (10, 13), (16, 19)]);
    assert_eq!(ranges("b ab aab aaab", "a{0,}b"), [(0, 1), (2, 4), (5, 8), (9, 13)]);
    assert_eq!(ranges("aaaaaa", "(?:a{2}){2,3}"), [(0, 6)]);
    assert_eq!(ranges("123 1234 12345", r"\d{3,4}"), [(0, 3), (4, 8), (9, 13)]);
    assert_eq!(ranges("a{2} aaaa", r"a\{2\}"), [(0, 4)]);
    assert_eq!(ranges("{}{}", "[{}]{2}"), [(0, 2), (2, 4)]);
}

#[test]
fn noncapturing_groups_compose_with_alternation_and_existing_quantifiers() {
    assert_eq!(ranges("ababb aab", "(?:a|ab){2}b"), [(0, 5), (6, 9)]);
    assert_eq!(ranges("ababb aab", "(?:ab|a){2}b"), [(0, 5), (6, 9)]);
    assert_eq!(ranges("abc ab ac", "a(?:b)?c"), [(0, 3), (7, 9)]);
    assert_eq!(ranges("abababc", "(?:ab)+c"), [(0, 7)]);
    assert_eq!(ranges("abc", "(?:abc)"), [(0, 3)]);
    assert_eq!(ranges("b ab", "a{0}b"), [(0, 1), (3, 4)]);
    assert_eq!(ranges("b ab", "a{0,0}b"), [(0, 1), (3, 4)]);
    assert_eq!(ranges("bbb", "(?:a{0}b){2}"), [(0, 2)]);
    assert_eq!(ranges("aab", "(?:)a{2}b"), [(0, 3)]);
}

#[test]
fn empty_operands_and_patterns_keep_the_existing_safety_contract() {
    for pattern in ["a{0}", "a{0,0}", "a{0,2}", "a{0,}", "(?:)", "(?:a|)",
        "^a{0,2}$", "(?:a{0}b{0})"] {
        assert_eq!(RegexPattern::compile(pattern).unwrap_err(), RegexError::NullablePattern, "{pattern}");
    }
    for pattern in ["(?:a?){1}b", "(?:a*){2,3}b", "(?:a|){1,}b", "^{2}a",
        "(?:a{0}){0}b", "(?:){0}b", "(?:a{0,1})+b"] {
        assert_eq!(RegexPattern::compile(pattern).unwrap_err(), RegexError::NullableRepetition, "{pattern}");
    }
}

#[test]
fn malformed_counts_and_unqualified_group_syntax_are_never_literals() {
    for pattern in ["a{", "a{}", "a{,2}", "a{2", "a{2,", "a{2,3", "a{3,2}",
        "a{2,,3}", "a{+2}", "a{-2}", "a{2,-3}", "a{ 2}", "a{2 }", "a{2, 3}",
        "a{2.0}", "a{٢}", "a{2x}", "(?:a"] {
        assert_eq!(RegexPattern::compile(pattern).unwrap_err(), RegexError::Syntax, "{pattern}");
    }
    for pattern in ["a{2}?", "a{2}+", "a{2}*", "a{2}{3}", "a{2,}?", "a?{2}",
        "(?i:a)", "(?=a)", "(?!a)", "(?<a>b)", "(?P<a>b)", "(?>a)", "{2}a"] {
        assert_eq!(RegexPattern::compile(pattern).unwrap_err(), RegexError::UnsupportedSyntax, "{pattern}");
    }
}

#[test]
fn expanded_state_nesting_and_decimal_limits_are_bounded_before_growth() {
    let exact = RegexPattern::compile(&format!("a{{{}}}", MAX_REGEX_STATES - 1)).unwrap();
    assert_eq!(exact.state_count(), MAX_REGEX_STATES);
    let open = RegexPattern::compile(&format!("a{{{},}}", MAX_REGEX_STATES - 2)).unwrap();
    assert_eq!(open.state_count(), MAX_REGEX_STATES);
    assert_eq!(RegexPattern::compile("a{0,127}b").unwrap().state_count(), MAX_REGEX_STATES);
    for pattern in ["a{256}", "a{255,}", "a{0,128}b", "(?:ab){128}",
        "(?:a{16}){16}", "(?:a{255}){255}", "(?:a{255}){255,}",
        "a{99999999999999999999999999999999999999}",
        "a{1,99999999999999999999999999999999999999}"] {
        assert_eq!(RegexPattern::compile(pattern).unwrap_err(), RegexError::StateLimit, "{pattern}");
    }
    // A huge number cannot be hidden behind an outer zero count. A nullable
    // nested operand cannot induce arbitrarily many no-progress expansions.
    assert_eq!(RegexPattern::compile("(?:a{999999999}){0}b").unwrap_err(), RegexError::StateLimit);
    assert_eq!(RegexPattern::compile("(?:a{0}){256}b").unwrap_err(), RegexError::NullableRepetition);
    let nested = "(?:".repeat(32) + "a" + &")".repeat(32);
    assert!(RegexPattern::compile(&nested).is_ok());
    let nested = "(?:".repeat(33) + "a" + &")".repeat(33);
    assert_eq!(RegexPattern::compile(&nested).unwrap_err(), RegexError::NestingLimit);
}

#[test]
fn counted_unicode_matches_page_and_count_against_exact_original_capture_bytes() {
    let text = "😀 é7 é42 é123 é4567 é89";
    let pattern = RegexPattern::compile(r"(?:é\d{2,3})").unwrap();
    for bytes in [text.as_bytes().to_vec(), [vec![0xef, 0xbb, 0xbf], text.as_bytes().to_vec()].concat(),
        utf16(text, true), utf16(text, false)] {
        let options = RegexOptions { max_matches: 1, skip_matches: 1, ..RegexOptions::default() };
        let result = scan_regex_capture(&bytes, &pattern, options, || false).unwrap();
        assert!(result.is_complete());
        assert_eq!(result.matches_seen, 4);
        assert_eq!(result.matches.len(), 1);
        assert_eq!(result.matches[0].occurrence_id, 2);
        assert_eq!(result.skipped_matches(), 1);
        assert!(result.has_more_matches());
        let hit = result.matches[0];
        assert_eq!(&text[hit.decoded_range.start().get() as usize..hit.decoded_range.end().get() as usize], "é123");
        let selected = &bytes[hit.original_byte_range.start().get() as usize..hit.original_byte_range.end().get() as usize];
        if bytes.starts_with(&[0xff, 0xfe]) { assert_eq!(selected, &utf16("é123", true)[2..]); }
        else if bytes.starts_with(&[0xfe, 0xff]) { assert_eq!(selected, &utf16("é123", false)[2..]); }
        else { assert_eq!(selected, "é123".as_bytes()); }
        let options = RegexOptions { max_matches: 0, ..RegexOptions::default() };
        let count = scan_regex_capture(&bytes, &pattern, options, || false).unwrap();
        assert!(count.is_complete()); assert_eq!(count.matches_seen, 4); assert!(count.matches.is_empty());
        let options = RegexOptions { max_matches: 1, skip_matches: u64::MAX, ..RegexOptions::default() };
        let past = scan_regex_capture(&bytes, &pattern, options, || false).unwrap();
        assert!(past.is_complete()); assert_eq!(past.matches_seen, 4); assert!(!past.has_more_matches());
    }
}

#[test]
fn counted_patterns_preserve_complete_input_and_terminal_failure_boundaries() {
    let pattern = RegexPattern::compile(r"\A(?:ab){2,3}\z").unwrap();
    assert_eq!(ranges("ababab", r"\A(?:ab){2,3}\z"), [(0, 6)]);
    let options = RegexOptions { max_bytes_scanned: 6, ..RegexOptions::default() };
    let result = scan_regex_capture(b"abababX", &pattern, options, || false).unwrap();
    assert_eq!(result.coverage, RegexCoverage::ByteLimit);
    assert_eq!(result.matches_seen, 0); assert!(result.matches.is_empty());

    let text = "ab".repeat(200);
    let pattern = RegexPattern::compile("(?:a{1,3}b){2,}").unwrap();
    for max_transitions in [0, 1, 100] {
        let options = RegexOptions { max_transitions, ..RegexOptions::default() };
        let result = scan_regex_text(&text, &pattern, options, || false).unwrap();
        assert_eq!(result.coverage, RegexCoverage::WorkLimit);
        assert_eq!(result.transitions, max_transitions);
        assert_eq!(result.matches_seen, 0); assert!(result.matches.is_empty());
    }
    for after in [0, 5, text.len() + 4] {
        let mut calls = 0;
        let result = scan_regex_text(&text, &pattern, RegexOptions::default(),
            || { calls += 1; calls > after }).unwrap();
        assert_eq!(result.coverage, RegexCoverage::Canceled);
        assert_eq!(result.matches_seen, 0); assert!(result.matches.is_empty());
    }
    for bytes in [b"abab\xff".to_vec(), vec![0xff, 0xfe, b'a', 0, 0xd8]] {
        let result = scan_regex_capture(&bytes, &pattern, RegexOptions::default(), || false).unwrap();
        assert_eq!(result.coverage, RegexCoverage::UnsupportedText);
        assert_eq!(result.matches_seen, 0); assert!(result.matches.is_empty());
    }
}

/// An independent finite-language oracle. It constructs the actual accepted
/// words by Cartesian concatenation, then checks substrings by set membership.
/// It shares no parser, NFA or dynamic-programming frontier with production.
fn concatenate(left: &[Vec<u8>], right: &[Vec<u8>]) -> Vec<Vec<u8>> {
    left.iter().flat_map(|left| right.iter().map(move |right| {
        let mut word = left.clone(); word.extend_from_slice(right); word
    })).collect()
}
fn words(parts: &[&[u8]], minimum: usize, maximum: usize) -> Vec<Vec<u8>> {
    let parts = parts.iter().map(|part| part.to_vec()).collect::<Vec<_>>();
    let mut result = Vec::new(); let mut exact = vec![Vec::new()];
    for count in 0..=maximum {
        if count >= minimum { result.extend(exact.iter().cloned()); }
        exact = concatenate(&exact, &parts);
    }
    result
}
fn reference(text: &[u8], accepted: &[Vec<u8>]) -> Vec<(u64, u64)> {
    let mut matches = Vec::new(); let mut start = 0;
    while start < text.len() {
        if let Some(end) = (start + 1..=text.len()).rev()
            .find(|&end| accepted.iter().any(|word| word.as_slice() == &text[start..end])) {
            matches.push((start as u64, end as u64)); start = end;
        } else { start += 1; }
    }
    matches
}

#[test]
fn exhaustive_short_inputs_match_independent_counted_languages() {
    let a: &[u8] = b"a"; let b: &[u8] = b"b"; let ab: &[u8] = b"ab";
    let cases = [
        ("a{2}", words(&[a], 2, 2)),
        ("(?:a|b){2,3}", words(&[a, b], 2, 3)),
        ("(?:a|ab){2,3}", words(&[a, ab], 2, 3)),
        ("(?:ab|a){2,3}", words(&[ab, a], 2, 3)),
        ("(?:ab){1,}", words(&[ab], 1, 7)),
        ("a{2,}", words(&[a], 2, 7)),
        ("a{0,2}b", concatenate(&words(&[a], 0, 2), &[b.to_vec()])),
        ("a{0,}b", concatenate(&words(&[a], 0, 7), &[b.to_vec()])),
        ("(?:a{1,2}b){2}", words(&[ab, b"aab"], 2, 2)),
        ("a{0}b", vec![b.to_vec()]),
    ];
    let mut checked = 0;
    for (pattern, accepted) in cases {
        for length in 0..=7 {
            for mask in 0..1usize << length {
                let text: String = (0..length).map(|bit| if mask & (1 << bit) == 0 { 'a' } else { 'b' }).collect();
                assert_eq!(ranges(&text, pattern), reference(text.as_bytes(), &accepted), "pattern={pattern}, text={text}");
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 2550);
}
