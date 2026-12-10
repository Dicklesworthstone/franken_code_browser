use fcb_search::regex::{MAX_REGEX_PATTERN_BYTES, MAX_REGEX_STATES, RegexCoverage,
    RegexError, RegexOptions, RegexPattern, scan_regex_capture, scan_regex_text};

fn ranges(text: &str, pattern: &str) -> Vec<(u64, u64)> {
    let pattern = RegexPattern::compile(pattern).unwrap();
    matched_ranges(text, &pattern)
}
fn matched_ranges(text: &str, pattern: &RegexPattern) -> Vec<(u64, u64)> {
    let result = scan_regex_text(text, pattern, RegexOptions::default(), || false).unwrap();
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
fn leading_flags_are_global_idempotent_and_have_no_instruction_cost() {
    for prefix in ["(?ms)", "(?sm)", "(?m)(?s)", "(?s)(?m)", "(?mmss)", "(?m)(?m)(?s)(?s)"] {
        assert_eq!(ranges("x\na\nb\ny", &(prefix.to_owned() + "^a.b$")), [(2, 5)], "{prefix}");
        assert_eq!(RegexPattern::compile(&(prefix.to_owned() + "a{2}")).unwrap().state_count(), 3);
    }
    assert_eq!(ranges("a\nb\n", "(?m)^a$|^b$"), [(0, 1), (2, 3)]);
    assert_eq!(ranges("a\nb", "(?s)(?:a.b){1}"), [(0, 3)]);
    assert_eq!(ranges("(?m)", r"\(\?m\)"), [(0, 4)]);
    assert_eq!(ranges("(?ms)", "[()?ms]+"), [(0, 5)]);
    assert_eq!(ranges("FOO\nfoo", "(?ms)^foo$"), [(4, 7)]);
    let many = "(?m)".repeat(MAX_REGEX_PATTERN_BYTES / 4 - 1) + "a";
    assert_eq!(RegexPattern::compile(&many).unwrap().state_count(), 2);
    let too_long = "(?m)".repeat(MAX_REGEX_PATTERN_BYTES / 4) + "a";
    assert_eq!(RegexPattern::compile(&too_long).unwrap_err(), RegexError::PatternTooLong);
}

#[test]
fn multiline_anchors_use_lf_and_absolute_anchors_remain_strict() {
    assert!(ranges("foo\nfoo\n", "^foo$").is_empty());
    assert_eq!(ranges("foo\nfoo\n", "(?m)^foo$"), [(0, 3), (4, 7)]);
    assert_eq!(ranges("foo\nfoo", r"(?m)\Afoo"), [(0, 3)]);
    assert_eq!(ranges("foo\nfoo", r"(?m)foo\z"), [(4, 7)]);
    assert!(ranges("foo\nfoo\n", r"(?m)foo\z").is_empty());
    assert!(ranges("foo\nfoo", r"(?m)\Afoo\z").is_empty());
    assert_eq!(ranges("foo\nfoo\n", r"(?m)\Afoo\nfoo\n\z"), [(0, 8)]);
    assert!(ranges("foo\r\nfoo\rfoo", "(?m)^foo$").is_empty());
    assert_eq!(ranges("foo\r\nfoo\rfoo", r"(?m)^foo\r?$"), [(0, 4)]);
    assert_eq!(ranges("foo\rfoo", "(?m)^foo"), [(0, 3)]);
    assert_eq!(ranges("foo\rfoo", "(?m)foo$"), [(4, 7)]);
    assert!(ranges("foo\u{2028}foo", "(?m)^foo$").is_empty());
    assert_eq!(ranges("\n\n", r"(?m)^\n"), [(0, 1), (1, 2)]);
    assert_eq!(ranges("a\n\n", r"(?m)\n$"), [(1, 2), (2, 3)]);
    assert!(ranges("a\nb", "(?m)a.b").is_empty());
    assert!(ranges("x\nfoo\n", "(?s)^foo$").is_empty());
}

#[test]
fn dot_all_matches_unicode_scalars_and_preserves_longest_alternatives() {
    assert_eq!(ranges("a\nb\nc", ".+"), [(0, 1), (2, 3), (4, 5)]);
    assert_eq!(ranges("a\nb\nc", "(?s).+"), [(0, 5)]);
    assert_eq!(ranges("a\nb\nc", "(?s)^a.+c$"), [(0, 5)]);
    assert_eq!(ranges("é\n😀", "(?s)."), [(0, 2), (2, 3), (3, 7)]);
    assert_eq!(ranges("a\nz", "(?s)a|a.*z"), [(0, 3)]);
    assert_eq!(ranges("a\nz", "(?s)a.*z|a"), [(0, 3)]);
    assert_eq!(ranges(".\n", "(?s)[.]"), [(0, 1)]);
    assert_eq!(ranges("a\nb", "(?s)[^a]+"), [(1, 3)]);
    assert_eq!(ranges("\r\n", "(?m)^.$"), [(0, 1)]);
    assert_eq!(ranges("\n", "(?ms)^.$"), [(0, 1)]);
}

#[test]
fn word_assertions_use_ascii_classes_at_unicode_and_domain_edges() {
    assert_eq!(ranges("foo foo_ _foo foo2 2foo (foo)", r"\bfoo\b"), [(0, 3), (25, 28)]);
    assert_eq!(ranges("éfoo😀", r"\bfoo\b"), [(2, 5)]);
    assert_eq!(ranges("😀fooé", r"\bfoo\b"), [(4, 7)]);
    assert_eq!(ranges("foo\u{301}", r"\bfoo\b"), [(0, 3)]);
    assert_eq!(ranges("é9_é", r"\b\w+\b"), [(2, 4)]);
    assert_eq!(ranges("foobar foo", r"foo\B"), [(0, 3)]);
    assert_eq!(ranges("xfoo foo", r"\Bfoo"), [(1, 4)]);
    assert_eq!(ranges("foob oo oo!", r"\Boo\B"), [(1, 3)]);
    assert_eq!(ranges("é", r"\Bé\B"), [(0, 2)]);
    assert!(ranges("é", r"\bé\b").is_empty());
    assert_eq!(ranges("aéa", r"\bé\b"), [(1, 3)]);
    assert!(ranges("aéa", r"\Bé\B").is_empty());
    assert_eq!(ranges("!!", r"\B.\B"), [(0, 1), (1, 2)]);
    assert_eq!(ranges("_", r"\b.\b"), [(0, 1)]);
    assert_eq!(ranges("9", r"\b.\b"), [(0, 1)]);
    assert!(ranges("９", r"\b.\b").is_empty());
    assert_eq!(ranges("foobar", r"\b(?:foo|foobar)\b"), [(0, 6)]);
    assert_eq!(ranges(r"\b", r"\\b"), [(0, 2)]);
}

#[test]
fn unqualified_flags_and_nullable_assertions_remain_explicit_errors() {
    for pattern in ["(?i)a", "(?x)a", "(?M)a", "(?msi)a", "(?m-s)a", "(?-m)a",
        "(?m:a)", "(?s:a)", "(?ms:a)", "(?m)(?-s)a", "(?m)(?i)a", "a(?m)b",
        "a(?s)", "(?:a(?m))", "((?m)a)", "a|(?m)b", "(?m)a|(?s)b",
        "(?m)(?:a)(?s)", "(?=a)a", "(?m)(?=a)a", "(?)a", r"[\b]", r"[\B]"] {
        assert_eq!(RegexPattern::compile(pattern).unwrap_err(), RegexError::UnsupportedSyntax, "{pattern}");
    }
    for pattern in ["(?", "(?m", "(?ms", "(?m)(?", "(?m)a("] {
        assert_eq!(RegexPattern::compile(pattern).unwrap_err(), RegexError::Syntax, "{pattern}");
    }
    for pattern in [r"\b", r"\B", r"^\b$", r"(?:\b|\B)", "(?m)", "(?ms)^$", "(?s).*", r"(?m)\b\w*\b"] {
        assert_eq!(RegexPattern::compile(pattern).unwrap_err(), RegexError::NullablePattern, "{pattern}");
    }
    for pattern in [r"\b?a", r"\B*a", r"(?:\b)+a", r"\b{1}a", "(?m)^{2}a",
        "(?m)(?:^$)*a", r"(?m)(?:\b|a)+b"] {
        assert_eq!(RegexPattern::compile(pattern).unwrap_err(), RegexError::NullableRepetition, "{pattern}");
    }
    assert_eq!(RegexPattern::compile(r"(?ms)\ba{253}\b").unwrap().state_count(), MAX_REGEX_STATES);
    assert_eq!(RegexPattern::compile(r"(?ms)\ba{254}\b").unwrap_err(), RegexError::StateLimit);
}

#[test]
fn complete_domain_admission_never_fabricates_line_or_word_boundaries() {
    for source in [b"foobar".as_slice(), b"foo\nbar".as_slice()] {
        for query in [r"(?m)^foo$", r"(?s)\Afoo.*\z", r"\bfoo\b"] {
            let pattern = RegexPattern::compile(query).unwrap();
            let options = RegexOptions { max_bytes_scanned: 3, ..RegexOptions::default() };
            let result = scan_regex_capture(source, &pattern, options, || false).unwrap();
            assert_eq!(result.coverage, RegexCoverage::ByteLimit);
            assert_eq!(result.scanned_bytes, 0); assert_eq!(result.matches_seen, 0);
            assert!(result.matches.is_empty());
        }
    }
    let pattern = RegexPattern::compile(r"(?m)^\bfoo\b$").unwrap();
    let source = "\u{feff}foo";
    assert!(matched_ranges(source, &pattern).is_empty());
    let result = scan_regex_capture(source.as_bytes(), &pattern, RegexOptions::default(), || false).unwrap();
    assert!(result.is_complete()); assert_eq!(result.matches_seen, 1);
    assert_eq!(result.matches[0].original_byte_range.start().get(), 3);
    assert_eq!(result.matches[0].original_byte_range.end().get(), 6);
    assert_eq!(ranges(source, r"\bfoo\b"), [(3, 6)]);
}

#[test]
fn multiline_boundary_and_dot_all_captures_page_original_utf8_and_utf16_bytes() {
    let text = "😀\nfoo1\r\nxfoo2\nfoo34\néfoo56é\nfoo789\n";
    let pattern = RegexPattern::compile(r"(?m)^\bfoo\d{1,3}\b\r?$").unwrap();
    let across = RegexPattern::compile(r"(?ms)^\bfoo1\b.+\bfoo789\b$").unwrap();
    for bytes in [text.as_bytes().to_vec(), [vec![0xef, 0xbb, 0xbf], text.as_bytes().to_vec()].concat(),
        utf16(text, true), utf16(text, false)] {
        let options = RegexOptions { max_matches: 1, skip_matches: 1, ..RegexOptions::default() };
        let result = scan_regex_capture(&bytes, &pattern, options, || false).unwrap();
        assert!(result.is_complete()); assert_eq!(result.matches_seen, 3);
        assert_eq!(result.matches.len(), 1); assert_eq!(result.matches[0].occurrence_id, 2);
        assert_eq!(result.skipped_matches(), 1); assert!(result.has_more_matches());
        assert_capture(&bytes, text, result.matches[0], "foo34");
        let options = RegexOptions { max_matches: 0, ..RegexOptions::default() };
        let count = scan_regex_capture(&bytes, &pattern, options, || false).unwrap();
        assert!(count.is_complete()); assert_eq!(count.matches_seen, 3); assert!(count.matches.is_empty());
        let options = RegexOptions { max_matches: 1, skip_matches: u64::MAX, ..RegexOptions::default() };
        let past = scan_regex_capture(&bytes, &pattern, options, || false).unwrap();
        assert!(past.is_complete()); assert_eq!(past.matches_seen, 3); assert!(!past.has_more_matches());
        let result = scan_regex_capture(&bytes, &across, RegexOptions::default(), || false).unwrap();
        assert!(result.is_complete()); assert_eq!(result.matches_seen, 1);
        assert_capture(&bytes, text, result.matches[0], "foo1\r\nxfoo2\nfoo34\néfoo56é\nfoo789");
    }
}
fn assert_capture(bytes: &[u8], text: &str, hit: fcb_search::regex::RegexMatch, selected: &str) {
    let first = text.find(selected).unwrap(); let last = first + selected.len();
    assert_eq!(hit.decoded_range.start().get(), first as u64);
    assert_eq!(hit.decoded_range.end().get(), last as u64);
    let (original_first, original_last) = if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        (2 + text[..first].encode_utf16().count() * 2, 2 + text[..last].encode_utf16().count() * 2)
    } else {
        let header = if bytes.starts_with(&[0xef, 0xbb, 0xbf]) { 3 } else { 0 };
        (header + first, header + last)
    };
    assert_eq!(hit.original_byte_range.start().get(), original_first as u64);
    assert_eq!(hit.original_byte_range.end().get(), original_last as u64);
    let raw = &bytes[original_first..original_last];
    if bytes.starts_with(&[0xff, 0xfe]) { assert_eq!(raw, &utf16(selected, true)[2..]); }
    else if bytes.starts_with(&[0xfe, 0xff]) { assert_eq!(raw, &utf16(selected, false)[2..]); }
    else { assert_eq!(raw, selected.as_bytes()); }
}

#[test]
fn decoder_windows_do_not_introduce_word_or_line_boundaries() {
    let text = "x".repeat(8190) + "foo\nfoo";
    for (query, start, end) in [(r"\Bfoo\b", 16382, 16388), (r"\bfoo\b", 16390, 16396),
        (r"(?m)^foo$", 16390, 16396), (r"(?s)\Bfoo\b.+\bfoo\z", 16382, 16396)] {
        let pattern = RegexPattern::compile(query).unwrap();
        for little in [true, false] {
            let result = scan_regex_capture(&utf16(&text, little), &pattern, RegexOptions::default(), || false).unwrap();
            assert!(result.is_complete()); assert_eq!(result.matches_seen, 1, "{query}");
            assert_eq!(result.matches[0].original_byte_range.start().get(), start, "{query}");
            assert_eq!(result.matches[0].original_byte_range.end().get(), end, "{query}");
        }
    }
}

#[test]
fn assertions_keep_linear_work_accounting_and_clear_canceled_enumerations() {
    let text = "a\n".repeat(200);
    let pattern = RegexPattern::compile(r"(?ms)^\ba|^\ba.*\bz$").unwrap();
    let options = RegexOptions { max_matches: 3, skip_matches: 190, ..RegexOptions::default() };
    let result = scan_regex_text(&text, &pattern, options, || false).unwrap();
    assert!(result.is_complete()); assert_eq!(result.matches_seen, 200);
    assert_eq!(result.matches.iter().map(|hit| hit.occurrence_id).collect::<Vec<_>>(), [191, 192, 193]);
    assert!(result.has_more_matches());
    let full_work = (text.chars().count() as u64 + 1) * pattern.state_count() as u64;
    assert_eq!(result.transitions, full_work);
    for max_transitions in [0, 1, full_work - 1] {
        let options = RegexOptions { max_transitions, ..RegexOptions::default() };
        let result = scan_regex_text(&text, &pattern, options, || false).unwrap();
        assert_eq!(result.coverage, RegexCoverage::WorkLimit);
        assert_eq!(result.transitions, max_transitions); assert_eq!(result.matches_seen, 0);
        assert!(result.matches.is_empty());
    }
    let options = RegexOptions { max_transitions: full_work, max_matches: 0, ..RegexOptions::default() };
    let result = scan_regex_text(&text, &pattern, options, || false).unwrap();
    assert!(result.is_complete()); assert_eq!(result.matches_seen, 200);
    for after in [0, 7, text.chars().count() + 5] {
        let mut calls = 0;
        let result = scan_regex_text(&text, &pattern, RegexOptions::default(),
            || { calls += 1; calls > after }).unwrap();
        assert_eq!(result.coverage, RegexCoverage::Canceled);
        assert_eq!(result.matches_seen, 0); assert!(result.matches.is_empty());
    }
}

// A scalar-based oracle tests assertions against the complete surrounding
// input. It enumerates substrings and contains no parser or NFA. In particular,
// its Unicode-neighbour checks do not use the production byte optimisation.
#[derive(Clone, Copy)]
enum Edge { Domain, Line, Word, NonWord }
#[derive(Clone, Copy)]
enum Body { One(bool), Run(bool), Words }
fn reference_word(ch: char) -> bool { matches!(ch, 'A'..='Z' | 'a'..='z' | '0'..='9' | '_') }
fn edge(edge: Edge, text: &[char], at: usize, first: bool) -> bool {
    match edge {
        Edge::Domain => if first { at == 0 } else { at == text.len() },
        Edge::Line => if first { at == 0 || text[at - 1] == '\n' } else { at == text.len() || text[at] == '\n' },
        Edge::Word | Edge::NonWord => {
            let left = text[..at].last().copied().is_some_and(reference_word);
            let right = text[at..].first().copied().is_some_and(reference_word);
            (left != right) == matches!(edge, Edge::Word)
        }
    }
}
fn reference(text: &str, first: Edge, last: Edge, body: Body) -> Vec<(u64, u64)> {
    let scalars = text.chars().collect::<Vec<_>>();
    let offsets = text.char_indices().map(|(at, _)| at).chain(std::iter::once(text.len())).collect::<Vec<_>>();
    let mut hits = Vec::new(); let mut start = 0;
    while start < scalars.len() {
        let end = (start + 1..=scalars.len()).rev().find(|&end| {
            if !edge(first, &scalars, start, true) || !edge(last, &scalars, end, false) { return false; }
            match body {
                Body::One(dot_all) => end == start + 1 && (dot_all || scalars[start] != '\n'),
                Body::Run(dot_all) => dot_all || !scalars[start..end].contains(&'\n'),
                Body::Words => scalars[start..end].iter().all(|&ch| reference_word(ch)),
            }
        });
        if let Some(end) = end { hits.push((offsets[start] as u64, offsets[end] as u64)); start = end; }
        else { start += 1; }
    }
    hits
}

#[test]
fn exhaustive_short_unicode_inputs_match_independent_assertion_oracle() {
    use Edge::{Domain, Line, NonWord, Word};
    let cases = [
        (r"\b\w+\b", Word, Word, Body::Words),
        (r"\B\w+\B", NonWord, NonWord, Body::Words),
        (r"\b.\b", Word, Word, Body::One(false)),
        (r"\B.\B", NonWord, NonWord, Body::One(false)),
        (r"(?s)\b.\b", Word, Word, Body::One(true)),
        (r"(?s)\B.\B", NonWord, NonWord, Body::One(true)),
        (r"(?m)^\w+$", Line, Line, Body::Words),
        (r"(?m)^.+$", Line, Line, Body::Run(false)),
        (r"(?ms)^.+$", Line, Line, Body::Run(true)),
        (r"(?m)\A\w+\z", Domain, Domain, Body::Words),
        (r"(?s)^.+$", Domain, Domain, Body::Run(true)),
        (r"^.+$", Domain, Domain, Body::Run(false)),
    ];
    let alphabet = ['a', ' ', '\n', '\r', 'é'];
    let mut checked = 0;
    for (query, first, last, body) in cases {
        let pattern = RegexPattern::compile(query).unwrap();
        for length in 0..=4 {
            for mut index in 0..alphabet.len().pow(length) {
                let text: String = (0..length).map(|_| {
                    let ch = alphabet[index % alphabet.len()]; index /= alphabet.len(); ch
                }).collect();
                assert_eq!(matched_ranges(&text, &pattern), reference(&text, first, last, body), "query={query}, text={text:?}");
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 9372);
}
