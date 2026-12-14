#![forbid(unsafe_code)]

use fcb_search::regex::{RegexCoverage, RegexOptions, RegexPattern, scan_regex_text};

fn candidate(pattern: &str, text: &str) -> Option<bool> {
    RegexPattern::compile(pattern).unwrap().literal_filter(|literal| text.contains(literal))
}

#[test]
fn probe_inventory_includes_every_branch_before_boolean_short_circuiting() {
    let pattern = RegexPattern::compile(r"(?:alpha|bravo).*(?:charlie|delta)").unwrap();
    assert_eq!(pattern.literal_probes().collect::<Vec<_>>(), ["alpha", "bravo", "charlie", "delta"]);
    assert_eq!(pattern.literal_probe_count(), 4);
    let mut visited = Vec::new();
    assert_eq!(pattern.literal_filter(|literal| { visited.push(literal.to_owned()); true }), Some(true));
    assert_eq!(visited, ["alpha", "charlie"], "evaluation intentionally skips satisfied alternatives");
    for syntax in [r"alpha|x", r"(?:alpha)?x", r".{1,3}"] {
        assert_eq!(RegexPattern::compile(syntax).unwrap().literal_probes().count(), 0);
    }
}

#[test]
fn alternative_paths_keep_their_own_conditions_and_never_require_an_optional_term() {
    let pattern = r"(?m)^(?:find.*owner|load.+path)(?:\s+extra)?$";
    for text in ["find owner", "loader.path", "path load", "load path extra"] {
        assert_eq!(candidate(pattern, text), Some(true), "{text}");
    }
    for text in ["find path", "load owner", "extra", "find"] {
        assert_eq!(candidate(pattern, text), Some(false), "{text}");
    }
    for pattern in [r"abc|x", r"foo|\d+", r"(?:long)?x", r"(?:never){0}ok", "id[0-9]+"] {
        assert_eq!(candidate(pattern, "absent"), None, "{pattern}");
    }
    assert_eq!(candidate(r"(?:long|x)xyz", "xyz"), Some(true));
    assert_eq!(candidate(r"(?:long|x)xyz", "long"), Some(false));
    assert_eq!(candidate(r"ab.?(?:c|d)", "abxc"), None);
    assert_eq!(candidate(r"ab(?:extra){0}c", "ac"), Some(false));
    assert_eq!(candidate(r"foo\.(?:bar|qux){2,4}", "foo.bar"), Some(true));
    assert_eq!(candidate(r"foo\.(?:bar|qux){2,4}", "foo.barbar"), Some(true));
    assert_eq!(candidate(r"foo\.(?:bar|qux){2,4}", "foo quxqux"), Some(false));
    assert_eq!(candidate(r"(?s:界.*)🙂", "界"), Some(false));
    assert_eq!(candidate(r"(?s:界.*)🙂", "🙂界"), Some(true));
}

#[test]
fn saturating_conjunctions_can_only_admit_more_candidates_and_disjunctions_roll_back() {
    let mut branches = Vec::new();
    for i in 0..17 { branches.push(format!("x{i:02}")); }
    let pattern = RegexPattern::compile(&branches.join(".*")).unwrap();
    assert_eq!(pattern.literal_probe_count(), 16);
    let mut calls = 0;
    assert_eq!(pattern.literal_filter(|_| { calls += 1; true }), Some(true));
    assert_eq!(calls, 16);
    let alt = branches.join("|");
    assert_eq!(candidate(&alt, "x16"), None);
    let after = format!("(?:{alt})suffix");
    assert_eq!(candidate(&after, "x16suffix"), Some(true));
    assert_eq!(candidate(&after, "x13"), Some(false));
    assert_eq!(candidate(&format!("prefix(?:{alt})"), "prefixx16"), Some(true));
    assert_eq!(candidate("(?:xyz){80}", "xyz"), Some(true));
}

#[test]
fn every_oracle_match_survives_literal_filtering_on_the_same_scalar_domain() {
    let alphabet = ['a', 'b', '界'];
    for syntax in [r"aba", r"abb|界", r"(?m)^a(?:bb|界)$", r"aa?bbb", r"(?:aab|ba界)+",
        r"(?:baa)?bbb", r"a\Bb\Ba", r"(?s:a.*界|bba)", r"aaa.{0,2}界", r"(?:aaa|b){1,2}界",
        r"aa(?:bbb){0}a", r"(?:界|a)(?:aaa|bbb)", r"a(?:b|界)?aaa", r"aa[ab]aaa"] {
        let pattern = RegexPattern::compile(syntax).unwrap();
        let mut hits = 0;
        for n in 0..3usize.pow(6) {
            let text: String = (0..6).map(|i| alphabet[(n / 3usize.pow(i)) % 3]).collect();
            let oracle = scan_regex_text(&text, &pattern, RegexOptions::default(), || false).unwrap();
            assert_eq!(oracle.coverage, RegexCoverage::Complete);
            if oracle.matches_seen > 0 {
                hits += 1;
                assert_ne!(pattern.literal_filter(|term| text.contains(term)), Some(false),
                    "{syntax:?} rejected {text:?}");
            }
        }
        if !syntax.contains('^') { assert!(hits > 0, "{syntax}"); }
    }
}
