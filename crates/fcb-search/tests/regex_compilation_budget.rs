#![forbid(unsafe_code)]

use fcb_search::regex::{
    MAX_REGEX_STATES, RegexError, RegexOptions, RegexPattern, scan_regex_text,
};

fn states(pattern: &str) -> usize {
    RegexPattern::compile(pattern).unwrap_or_else(|error| panic!("{pattern}: {error}")).state_count()
}

fn state_limit(pattern: &str) {
    assert_eq!(RegexPattern::compile(pattern).unwrap_err(), RegexError::StateLimit, "{pattern}");
}

#[test]
fn finite_costs_include_accept_optional_splits_alternatives_and_assertions() {
    for (pattern, expected) in [
        ("a{255}", MAX_REGEX_STATES),
        ("(?:ab){127}", MAX_REGEX_STATES - 1),
        ("a{1,128}", MAX_REGEX_STATES),
        ("a{0,127}b", MAX_REGEX_STATES),
        ("(?:a{127}|b{127})", MAX_REGEX_STATES),
        ("(?:a{253})?b", MAX_REGEX_STATES),
        ("(?:a|bc){2,3}", 14),
        ("(?m)^(?:ab){2,3}$", 10),
        (r"\b(?:ab){2}\b", 7),
        ("(?:a{0}|b)c", 4),
    ] {
        assert_eq!(states(pattern), expected, "{pattern}");
    }
}

#[test]
fn open_counts_share_the_final_required_copy_with_the_loop() {
    for (pattern, expected) in [
        ("a{0,}b", 4),
        ("a{1,}b", 4),
        ("a{2,}b", 5),
        ("(?:ab){0,}c", 5),
        ("(?:ab){1,}c", 5),
        ("(?:ab){2,}c", 7),
        ("a{254,}", MAX_REGEX_STATES),
        ("(?:a{254})+", MAX_REGEX_STATES),
        ("(?:a{253})*b", MAX_REGEX_STATES),
    ] {
        assert_eq!(states(pattern), expected, "{pattern}");
    }
    state_limit("a{255,}");
    state_limit("(?:a{254})*b");
}

#[test]
fn aggregate_cost_rejects_nested_products_and_one_state_overflows() {
    for pattern in [
        "a{256}", "a{255}b", "a{1,129}", "a{0,128}b",
        "(?:ab){128}", "(?:a{254})?b", "(?:a{128}|b{127})",
        "(?:a{127}|b{127}){2}", "(?:a{3}){86}",
        "(?:a{16}){16}", "(?:(?:a{256}){256}){256}",
        r"(?ms)\b(?:a{127}|b{126})\b",
    ] {
        state_limit(pattern);
    }
    assert_eq!(states("(?:a{3}){85}"), MAX_REGEX_STATES);
}

#[test]
fn dense_class_copies_stay_within_the_same_program_admission() {
    let items = "a".repeat(MAX_REGEX_STATES);
    let admitted = format!("[{items}]{{255}}");
    assert_eq!(states(&admitted), MAX_REGEX_STATES);
    // The source class fits by itself. Its nested expansion must be refused
    // before copies of the 256-item predicate are allocated for the NFA.
    state_limit(&format!("(?:[{items}]{{16}}){{16}}"));
    state_limit(&format!("[{items}]{{255}}b"));
}

#[test]
fn zero_counts_do_not_charge_or_expand_an_erased_subtree() {
    for source in [
        "(?:a{256}){0}b",
        "(?:(?:a{256}){256}){0}b",
        "(?:(?:[ab]{256}){256}){0,0}b",
    ] {
        let pattern = RegexPattern::compile(source).unwrap();
        assert_eq!(pattern.state_count(), 2, "{source}");
        let result = scan_regex_text("ababb", &pattern, RegexOptions::default(), || false).unwrap();
        assert!(result.is_complete());
        assert_eq!(result.matches_seen, 3);
        assert_eq!(result.matches.iter().map(|hit| {
            (hit.original_byte_range.start().get(), hit.original_byte_range.end().get())
        }).collect::<Vec<_>>(), [(1, 2), (3, 4), (4, 5)]);
    }
    assert_eq!(RegexPattern::compile("(?:(?:a{256}){256}){0}").unwrap_err(),
        RegexError::NullablePattern);
    assert_eq!(RegexPattern::compile("(?:a{0}){0}b").unwrap_err(),
        RegexError::NullableRepetition);
}

#[test]
fn idempotent_leading_flags_do_not_consume_instruction_budget() {
    for prefix in ["(?m)", "(?mm)", "(?m)(?sm)(?ssm)"] {
        assert_eq!(states(&format!("{prefix}a{{255}}")), MAX_REGEX_STATES);
        state_limit(&format!("{prefix}a{{256}}"));
    }
}
