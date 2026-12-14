use fcb_search::regex::{RegexCoverage, RegexError, RegexOptions, RegexPattern,
    MAX_REGEX_PATTERN_BYTES, MAX_REGEX_SOURCE_BYTES, MAX_REGEX_STATES,
    scan_regex_capture, scan_regex_text, regex_workspace_bytes};

fn ranges(text: &str, pattern: &str) -> Vec<(u64, u64)> {
    let pattern = RegexPattern::compile(pattern).unwrap();
    let result = scan_regex_text(text, &pattern, RegexOptions::default(), || false).unwrap();
    assert!(result.is_complete(), "{:?}", result.coverage);
    result.matches.iter().map(|hit| (hit.original_byte_range.start().get(), hit.original_byte_range.end().get())).collect()
}
fn utf16(text: &str, little: bool) -> Vec<u8> {
    let mut bytes = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&if little { unit.to_le_bytes() } else { unit.to_be_bytes() });
    }
    bytes
}

#[test]
fn large_absent_unbounded_expression_finishes_under_one_probe_pass_per_term() {
    let pattern = RegexPattern::compile(r"start.{96,}finish").unwrap();
    assert_eq!(pattern.max_match_scalars(), None);
    let bytes = vec![b'x'; MAX_REGEX_SOURCE_BYTES];
    // Full reverse analysis alone would exceed the normal per-source limit.
    assert!(pattern.state_count() * bytes.len() > RegexOptions::default().max_transitions as usize);
    let probes = 2 * (bytes.len() - 2) as u64;
    for limit in [0, 1, 1024, probes - 1, probes] {
        let options = RegexOptions { max_transitions: limit, ..RegexOptions::default() };
        let result = scan_regex_capture(&bytes, &pattern, options, || false).unwrap();
        assert_eq!(result.transitions, limit);
        assert_eq!(result.scanned_bytes, bytes.len() as u64);
        assert_eq!(result.coverage, if limit < probes { RegexCoverage::WorkLimit }
            else { RegexCoverage::Complete });
        assert_eq!(result.matches_seen, 0);
        assert!(result.matches.is_empty());
    }
    let mut calls = 0;
    let canceled = scan_regex_capture(&bytes, &pattern, RegexOptions::default(),
        || { calls += 1; calls > 5 }).unwrap();
    assert_eq!(canceled.coverage, RegexCoverage::Canceled);
    assert!((1..probes).contains(&canceled.transitions));
    assert!(canceled.matches.is_empty());
    let mut malformed = bytes;
    *malformed.last_mut().unwrap() = 0xff;
    let invalid = scan_regex_capture(&malformed, &pattern, RegexOptions::default(), || false).unwrap();
    assert_eq!(invalid.coverage, RegexCoverage::UnsupportedText);
    assert_eq!(invalid.transitions, 0);
}

#[test]
fn complete_probes_cover_split_trigrams_and_preserve_original_ranges_on_replay() {
    let pattern = RegexPattern::compile(r"(?m)^start.*finish$").unwrap();
    for offset in [1022, 1023, 1024, 2047, 16383] {
        let prefix = "x".repeat(offset - 1) + "\n";
        let spelling = "start🦀finish";
        let text = format!("{prefix}{spelling}\nstartfinish\n");
        let oracle = scan_regex_text(&text, &pattern, RegexOptions::default(), || false).unwrap();
        assert_eq!(oracle.matches_seen, 2);
        let options = RegexOptions { max_transitions: oracle.transitions,
            skip_matches: 1, max_matches: 1, ..RegexOptions::default() };
        for (bytes, original) in [
            (text.as_bytes().to_vec(), offset + spelling.len() + 1),
            (format!("\u{feff}{text}").into_bytes(), 3 + offset + spelling.len() + 1),
            (utf16(&text, true), 2 + 2 * (offset + spelling.encode_utf16().count() + 1)),
            (utf16(&text, false), 2 + 2 * (offset + spelling.encode_utf16().count() + 1)),
        ] {
            let result = scan_regex_capture(&bytes, &pattern, options, || false).unwrap();
            assert_eq!(result.coverage, RegexCoverage::Complete);
            assert_eq!(result.scanned_bytes, bytes.len() as u64);
            assert_eq!(result.transitions, oracle.transitions);
            assert_eq!(result.matches_seen, 2);
            assert_eq!(result.matches.len(), 1);
            let hit = result.matches[0];
            assert_eq!(hit.occurrence_id, 2);
            assert_eq!(hit.decoded_range, oracle.matches[1].decoded_range);
            assert_eq!(hit.original_byte_range.start().get(), original as u64);
            let limited = RegexOptions { max_transitions: oracle.transitions - 1, ..options };
            let partial = scan_regex_capture(&bytes, &pattern, limited, || false).unwrap();
            assert_eq!(partial.coverage, RegexCoverage::WorkLimit);
            assert_eq!(partial.transitions, limited.max_transitions);
            assert_eq!(partial.matches_seen, 0);
            assert!(partial.matches.is_empty());
        }
    }
}

#[test]
fn leftmost_longest_selection_is_nonoverlapping_and_independent_of_alternative_order() {
    assert_eq!(ranges("aaaaa", "a|aa"), [(0, 2), (2, 4), (4, 5)]);
    assert_eq!(ranges("aaaaa", "aa|a"), [(0, 2), (2, 4), (4, 5)]);
    assert_eq!(ranges("banana", "ana"), [(1, 4)]);
    assert_eq!(ranges("xabbbcyabcz", "ab*c"), [(1, 6), (7, 10)]);
    assert_eq!(ranges("ab abb ac", "ab?"), [(0, 2), (3, 5), (7, 8)]);
    assert_eq!(ranges("ab ac xabc abc", "a(b|c)+"), [(0, 2), (3, 5), (7, 10), (11, 14)]);
}

#[test]
fn scalar_literals_dot_and_ranges_keep_unicode_boundaries() {
    assert_eq!(ranges("xé😀y é😀z", "é.ө|é.([yz])"), [(1, 8), (9, 16)]);
    assert_eq!(ranges("αβγδ 😀", "[α-γ]+"), [(0, 6)]);
    assert_eq!(ranges("a\rb\nc", "a.b|b.c"), [(0, 3)]);
    assert_eq!(ranges("hello\nworld", ".+"), [(0, 5), (6, 11)]);
    assert_eq!(ranges("a\0b", r"a\0b"), [(0, 3)]);
    assert_eq!(ranges("(a+b)?", r"\(a\+b\)\?"), [(0, 6)]);
}

#[test]
fn ascii_classes_and_complements_do_not_claim_unicode_properties() {
    assert_eq!(ranges("é_a2９ b", r"\w+"), [(2, 5), (9, 10)]);
    assert_eq!(ranges("12９34", r"\d+"), [(0, 2), (5, 7)]);
    assert_eq!(ranges("12９34", r"\D+"), [(2, 5)]);
    assert_eq!(ranges("a \t\r\n\x0b\x0c\u{a0}b", r"\s+"), [(1, 7)]);
    assert_eq!(ranges("abc123_!?", r"[^a-z\d]+"), [(6, 9)]);
    assert_eq!(ranges("-az_", "[-a-z]+"), [(0, 3)]);
    assert_eq!(ranges("a-z", "[a-]+"), [(0, 2)]);
    assert_eq!(ranges("12x34", r"[\D]+"), [(2, 3)]);
}

#[test]
fn anchors_are_whole_input_boundaries_and_do_not_match_before_final_lf() {
    assert_eq!(ranges("foo\nfoo", "^foo"), [(0, 3)]);
    assert_eq!(ranges("foo\nfoo", "foo$"), [(4, 7)]);
    assert!(ranges("foo\n", "foo$").is_empty());
    assert_eq!(ranges("foo", r"\Afoo\z"), [(0, 3)]);
    assert_eq!(ranges("a\nb", r"^a\nb$"), [(0, 3)]);
    assert!(ranges("foo\nfoo", "^foo$").is_empty());
    let pattern = RegexPattern::compile("foo$").unwrap();
    let options = RegexOptions { max_bytes_scanned: 3, ..RegexOptions::default() };
    let result = scan_regex_capture(b"fooX", &pattern, options, || false).unwrap();
    assert_eq!(result.coverage, RegexCoverage::ByteLimit);
    assert_eq!(result.scanned_bytes, 0);
    assert_eq!(result.matches_seen, 0);
    assert!(result.matches.is_empty());
}

#[test]
fn nullable_patterns_and_nullable_loops_are_specific_errors() {
    for pattern in ["a*", "a?", "^$", "(a|)", "()", "a|b*", "^a?$"] {
        assert_eq!(RegexPattern::compile(pattern).unwrap_err(), RegexError::NullablePattern, "{pattern}");
    }
    for pattern in ["(a?)*b", "(a*)+b", "(a|)*b", "(^)+b", "(a?b?)*c"] {
        assert_eq!(RegexPattern::compile(pattern).unwrap_err(), RegexError::NullableRepetition, "{pattern}");
    }
    assert_eq!(ranges("aaab", "(a+)+b"), [(0, 4)]);
    assert_eq!(ranges("babb", "(a?b)+"), [(0, 4)]);
}

#[test]
fn syntax_and_complexity_limits_refuse_unsupported_interpretations() {
    assert_eq!(RegexPattern::compile("").unwrap_err(), RegexError::EmptyPattern);
    for pattern in ["[", "[z-a]", "[]", "(", "a)", "a\\", "*a"] {
        assert_eq!(RegexPattern::compile(pattern).unwrap_err(), RegexError::Syntax, "{pattern}");
    }
    for pattern in ["a{2}?", "a*?", "a++", "(?i)a", "(?=a)a", r"(a)\1", r"\p{L}", r"\q", "[a&&b]", "[a--b]", "[a~~b]"] {
        assert_eq!(RegexPattern::compile(pattern).unwrap_err(), RegexError::UnsupportedSyntax, "{pattern}");
    }
    assert_eq!(RegexPattern::compile(&"a".repeat(MAX_REGEX_PATTERN_BYTES + 1)).unwrap_err(), RegexError::PatternTooLong);
    assert_eq!(RegexPattern::compile(&"a".repeat(MAX_REGEX_STATES)).unwrap_err(), RegexError::StateLimit);
    let nested = "(".repeat(33) + "a" + &")".repeat(33);
    assert_eq!(RegexPattern::compile(&nested).unwrap_err(), RegexError::NestingLimit);
}

#[test]
fn greedy_failing_alternatives_count_later_matches_without_quadratic_replays() {
    let pattern = RegexPattern::compile("a|a.*z").unwrap();
    let options = RegexOptions { max_matches: 3, skip_matches: 19_990, ..RegexOptions::default() };
    let result = scan_regex_text(&"a".repeat(20_000), &pattern, options, || false).unwrap();
    assert!(result.is_complete());
    assert_eq!(result.matches_seen, 20_000);
    assert_eq!(result.matches.iter().map(|hit| hit.occurrence_id).collect::<Vec<_>>(), [19_991, 19_992, 19_993]);
    assert_eq!(result.matches[0].original_byte_range.start().get(), 19_990);
    assert!(result.has_more_matches());
    assert!(result.rows_truncated());
    assert_eq!(result.skipped_matches(), 19_990);
    assert_eq!(result.transitions, (20_000 + 1) * pattern.state_count() as u64);

    let pattern = RegexPattern::compile("(a+)+b").unwrap();
    let result = scan_regex_text(&"a".repeat(50_000), &pattern, RegexOptions::default(), || false).unwrap();
    assert!(result.is_complete());
    assert_eq!(result.matches_seen, 0);
    assert_eq!(result.transitions, (50_000 + 1) * pattern.state_count() as u64);
}

#[test]
fn count_only_empty_and_past_end_windows_have_exact_counts() {
    let pattern = RegexPattern::compile("a+").unwrap();
    let options = RegexOptions { max_matches: 0, ..RegexOptions::default() };
    let result = scan_regex_text("aa ba a", &pattern, options, || false).unwrap();
    assert!(result.is_complete()); assert_eq!(result.matches_seen, 3); assert!(result.matches.is_empty());
    let options = RegexOptions { skip_matches: u64::MAX, max_matches: 2, ..RegexOptions::default() };
    let result = scan_regex_text("aa ba a", &pattern, options, || false).unwrap();
    assert!(result.is_complete()); assert_eq!(result.matches_seen, 3); assert!(!result.has_more_matches());
    let options = RegexOptions { max_bytes_scanned: 0, ..RegexOptions::default() };
    let result = scan_regex_capture(b"", &pattern, options, || false).unwrap();
    assert!(result.is_complete()); assert_eq!(result.matches_seen, 0);
}

#[test]
fn work_limits_and_cancellation_never_publish_suffix_counts_or_hits() {
    let pattern = RegexPattern::compile("a+").unwrap();
    for limit in [0, 1, 10] {
        let options = RegexOptions { max_transitions: limit, ..RegexOptions::default() };
        let result = scan_regex_text("a a a a a", &pattern, options, || false).unwrap();
        assert_eq!(result.coverage, RegexCoverage::WorkLimit);
        assert_eq!(result.transitions, limit);
        assert_eq!(result.matches_seen, 0); assert!(result.matches.is_empty());
    }
    let mut calls = 0;
    let result = scan_regex_text("a a a a a", &pattern, RegexOptions::default(), || { calls += 1; calls > 7 }).unwrap();
    assert_eq!(result.coverage, RegexCoverage::Canceled);
    assert_eq!(result.matches_seen, 0); assert!(result.matches.is_empty());
    // Cancel after reverse analysis, during forward enumeration.
    let mut calls = 0;
    let result = scan_regex_text("a a a a a", &pattern, RegexOptions::default(), || { calls += 1; calls > 14 }).unwrap();
    assert_eq!(result.coverage, RegexCoverage::Canceled);
    assert_eq!(result.matches_seen, 0); assert!(result.matches.is_empty());
}

#[test]
fn captures_map_utf8_and_utf16_to_exact_original_bytes_across_decoder_windows() {
    let text = "😀prefix é42 suffix é123";
    let pattern = RegexPattern::compile(r"é\d+").unwrap();
    for bytes in [text.as_bytes().to_vec(), [vec![0xef, 0xbb, 0xbf], text.as_bytes().to_vec()].concat(), utf16(text, true), utf16(text, false)] {
        let result = scan_regex_capture(&bytes, &pattern, RegexOptions::default(), || false).unwrap();
        assert!(result.is_complete()); assert_eq!(result.matches_seen, 2);
        for (hit, expected) in result.matches.iter().zip(["é42", "é123"]) {
            assert_eq!(&text[hit.decoded_range.start().get() as usize..hit.decoded_range.end().get() as usize], expected);
            let raw = &bytes[hit.original_byte_range.start().get() as usize..hit.original_byte_range.end().get() as usize];
            if bytes.starts_with(&[0xff, 0xfe]) { assert_eq!(raw, &utf16(expected, true)[2..]); }
            else if bytes.starts_with(&[0xfe, 0xff]) { assert_eq!(raw, &utf16(expected, false)[2..]); }
            else { assert_eq!(raw, expected.as_bytes()); }
        }
    }
    let text = "a".repeat(8190) + "😀b";
    let pattern = RegexPattern::compile("😀b$").unwrap();
    for little in [true, false] {
        let result = scan_regex_capture(&utf16(&text, little), &pattern, RegexOptions::default(), || false).unwrap();
        assert!(result.is_complete()); assert_eq!(result.matches_seen, 1);
        assert_eq!(result.matches[0].original_byte_range.start().get(), 16382);
        assert_eq!(result.matches[0].original_byte_range.end().get(), 16388);
    }
}

#[test]
fn text_input_preserves_leading_feff_but_capture_input_skips_only_its_header() {
    let pattern = RegexPattern::compile("\u{feff}x").unwrap();
    let result = scan_regex_text("\u{feff}x", &pattern, RegexOptions::default(), || false).unwrap();
    assert_eq!(result.matches_seen, 1); assert_eq!(result.matches[0].original_byte_range.start().get(), 0);
    let result = scan_regex_capture("\u{feff}x".as_bytes(), &pattern, RegexOptions::default(), || false).unwrap();
    assert!(result.is_complete()); assert_eq!(result.matches_seen, 0);
    let result = scan_regex_capture("\u{feff}\u{feff}x".as_bytes(), &pattern, RegexOptions::default(), || false).unwrap();
    assert!(result.is_complete()); assert_eq!(result.matches_seen, 1);
    assert_eq!(result.matches[0].original_byte_range.start().get(), 3);
}

#[test]
fn malformed_original_input_and_admission_limits_do_not_become_no_match_success() {
    let pattern = RegexPattern::compile("a+").unwrap();
    for bytes in [b"aaaa\xff".to_vec(), vec![0xff, 0xfe, b'a', 0, 0], vec![0xfe, 0xff, 0xd8, 0x00]] {
        let result = scan_regex_capture(&bytes, &pattern, RegexOptions::default(), || false).unwrap();
        assert_eq!(result.coverage, RegexCoverage::UnsupportedText);
        assert_eq!(result.matches_seen, 0); assert!(result.matches.is_empty());
    }
    let result = scan_regex_capture(&vec![b'a'; MAX_REGEX_SOURCE_BYTES + 1], &pattern, RegexOptions::default(), || false).unwrap();
    assert_eq!(result.coverage, RegexCoverage::ByteLimit); assert_eq!(result.scanned_bytes, 0);
    let expanded = utf16(&"\u{800}".repeat(MAX_REGEX_SOURCE_BYTES / 2 - 1), true);
    let result = scan_regex_capture(&expanded, &pattern, RegexOptions::default(), || false).unwrap();
    assert_eq!(result.coverage, RegexCoverage::DecodedLimit); assert_eq!(result.matches_seen, 0);
    assert!(regex_workspace_bytes(MAX_REGEX_SOURCE_BYTES, 4096).unwrap() < 32 * 1024 * 1024);
    assert_eq!(regex_workspace_bytes(100, 4097).unwrap_err(), RegexError::InvalidOptions);
}

/// Independent finite-language oracle: enumerate substring lengths and use
/// direct concatenation splits/repetition reachability. It shares neither NFA
/// instructions nor reverse dynamic-programming state with production search.
enum Language { A, B, Seq(Box<Language>, Box<Language>), Alt(Box<Language>, Box<Language>), Star(Box<Language>) }
impl Language {
    fn accepts(&self, text: &[u8]) -> bool {
        match self {
            Self::A => text == b"a", Self::B => text == b"b",
            Self::Alt(left, right) => left.accepts(text) || right.accepts(text),
            Self::Seq(left, right) => (0..=text.len()).any(|split| left.accepts(&text[..split]) && right.accepts(&text[split..])),
            Self::Star(part) => {
                let mut reachable = vec![false; text.len() + 1]; reachable[0] = true;
                for end in 1..=text.len() {
                    reachable[end] = (0..end).any(|start| reachable[start] && part.accepts(&text[start..end]));
                }
                reachable[text.len()]
            }
        }
    }
    fn matches(&self, text: &[u8]) -> Vec<(u64, u64)> {
        let mut hits = Vec::new(); let mut start = 0;
        while start < text.len() {
            if let Some(end) = (start + 1..=text.len()).rev().find(|&end| self.accepts(&text[start..end])) {
                hits.push((start as u64, end as u64)); start = end;
            } else { start += 1; }
        }
        hits
    }
}
fn seq(left: Language, right: Language) -> Language { Language::Seq(Box::new(left), Box::new(right)) }
fn alt(left: Language, right: Language) -> Language { Language::Alt(Box::new(left), Box::new(right)) }
fn star(part: Language) -> Language { Language::Star(Box::new(part)) }

#[test]
fn exhaustive_small_corpus_agrees_with_independent_language_oracle() {
    use Language::{A, B};
    let cases = [
        ("a", A), ("ab", seq(A, B)), ("a|b", alt(A, B)),
        ("a|ab", alt(A, seq(A, B))), ("ab|a", alt(seq(A, B), A)),
        ("a*b", seq(star(A), B)), ("ab*", seq(A, star(B))),
        ("(ab)*a", seq(star(seq(A, B)), A)),
        ("(a|b)+", seq(alt(A, B), star(alt(A, B)))),
        ("(a+)+b", seq(seq(A, star(A)), seq(star(seq(A, star(A))), B))),
    ];
    let mut checked = 0;
    for (pattern, language) in cases {
        for length in 0..=7 {
            for mask in 0..1usize << length {
                let text: String = (0..length).map(|bit| if mask & (1 << bit) == 0 { 'a' } else { 'b' }).collect();
                assert_eq!(ranges(&text, pattern), language.matches(text.as_bytes()), "pattern={pattern}, text={text}");
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 2550);
}
