#![forbid(unsafe_code)]

use std::sync::Arc;
use fcb_search::normalized::SourceScalar;
use fcb_search::regex::{
    RegexCoverage, RegexOptions, RegexPattern, RegexStreamCursor,
    scan_regex_capture, scan_regex_text,
};

fn check_probes(syntax: &str, present: &[&str], expected: Option<bool>, visited: &[&str]) {
    let pattern = RegexPattern::compile(syntax).unwrap();
    let mut calls = Vec::new();
    let result = pattern.literal_filter(|literal| {
        calls.push(literal.to_owned());
        present.contains(&literal)
    });
    assert_eq!(result, expected, "{syntax}");
    assert_eq!(calls, visited, "{syntax}");
}

#[test]
fn decisive_branches_skip_callbacks_in_source_order() {
    check_probes("alpha.*bravo.*charlie", &[], Some(false), &["alpha"]);
    check_probes("alpha.*bravo.*charlie", &["alpha"], Some(false), &["alpha", "bravo"]);
    check_probes("alpha.*bravo.*charlie", &["alpha", "bravo", "charlie"],
        Some(true), &["alpha", "bravo", "charlie"]);
    check_probes("alpha|bravo|charlie", &["alpha"], Some(true), &["alpha"]);
    check_probes("alpha|bravo|charlie", &["bravo"], Some(true), &["alpha", "bravo"]);
    check_probes("alpha|bravo|charlie", &[], Some(false), &["alpha", "bravo", "charlie"]);
    check_probes("(?:alpha.*bravo|charlie).*delta", &["charlie", "delta"],
        Some(true), &["alpha", "charlie", "delta"]);
    check_probes("(?:alpha.*bravo|charlie).*delta", &["alpha", "bravo"],
        Some(false), &["alpha", "bravo", "delta"]);
    check_probes("alpha|x", &[], None, &[]);
}

#[test]
fn every_mixed_boolean_assignment_keeps_its_truth_value() {
    let pattern = RegexPattern::compile("(?:alpha.*bravo|charlie).*delta").unwrap();
    let names = ["alpha", "bravo", "charlie", "delta"];
    for bits in 0..16 {
        let values: [bool; 4] = std::array::from_fn(|index| bits & (1 << index) != 0);
        let expected = ((values[0] && values[1]) || values[2]) && values[3];
        assert_eq!(pattern.literal_filter(|literal| values[names.iter().position(|name| *name == literal).unwrap()]),
            Some(expected), "assignment {bits}");
    }
    let terms: Vec<_> = (0..17).map(|index| format!("x{index:02}")).collect();
    check_probes(&terms.join(".*"), &[], Some(false), &["x00"]);
    check_probes(&terms.join("|"), &[], None, &[]);
    // Failed alternatives roll back before child indices are linked. Prefix
    // and suffix remain independent requirements after the probe cap is hit.
    check_probes(&format!("prefix(?:{}).*suffix", terms.join("|")), &["prefix"],
        Some(false), &["prefix", "suffix"]);
}

#[test]
fn alternative_exclusion_still_requires_a_proof_for_each_branch() {
    let text = "x".repeat(4096);
    let pattern = RegexPattern::compile("alpha.*bravo|charlie.*delta").unwrap();
    let one_probe = (text.len() - 2) as u64;
    for limit in [one_probe - 1, one_probe, 2 * one_probe - 1, 2 * one_probe] {
        let result = scan_regex_text(&text, &pattern,
            RegexOptions { max_transitions: limit, ..RegexOptions::default() }, || false).unwrap();
        assert_eq!(result.coverage, if limit == 2 * one_probe { RegexCoverage::Complete }
            else { RegexCoverage::WorkLimit });
        assert_eq!(result.transitions, limit);
        assert_eq!(result.matches_seen, 0);
        assert!(result.matches.is_empty());
    }
}

#[test]
fn possible_alternative_preserves_work_for_exact_match_verification() {
    let text = "alpha bravo ".to_owned() + &"x".repeat(4096);
    let pattern = RegexPattern::compile("alpha.*bravo|charlie.*delta").unwrap();
    // The first branch needs one comparison for alpha and seven for bravo.
    // Its possibility lets the verifier use the rest of the allowance rather
    // than scanning the unrelated alternative's absent literals.
    let work = ((text.len() + 1) * pattern.state_count()) as u64 + 8;
    let result = scan_regex_text(&text, &pattern,
        RegexOptions { max_transitions: work, ..RegexOptions::default() }, || false).unwrap();
    assert_eq!(result.coverage, RegexCoverage::Complete);
    assert_eq!(result.transitions, work);
    assert_eq!(result.matches_seen, 1);
    assert_eq!(result.matches[0].original_byte_range.start().get(), 0);
    assert_eq!(result.matches[0].original_byte_range.end().get(), 11);
}

#[test]
fn utf16_captures_use_the_same_decisive_negative_proof() {
    let text = "界".repeat(512);
    let pattern = RegexPattern::compile("start.{96,}finish").unwrap();
    let work = (text.len() - 2) as u64;
    for little in [true, false] {
        let mut bytes = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
        for unit in text.encode_utf16() {
            bytes.extend_from_slice(&if little { unit.to_le_bytes() } else { unit.to_be_bytes() });
        }
        let result = scan_regex_capture(&bytes, &pattern,
            RegexOptions { max_transitions: work, ..RegexOptions::default() }, || false).unwrap();
        assert_eq!(result.coverage, RegexCoverage::Complete);
        assert_eq!(result.transitions, work);
        assert_eq!(result.scanned_bytes, bytes.len() as u64);
        assert_eq!(result.matches_seen, 0);
        assert!(result.matches.is_empty());
    }
}

#[test]
fn streaming_skips_a_proved_window_without_spending_on_other_required_terms() {
    let pattern = Arc::new(RegexPattern::compile("alpha.{0,4}bravo").unwrap());
    let window = 64 + pattern.max_match_scalars().unwrap();
    let work = (window - 2) as u64;
    for limit in [work - 1, work] {
        let mut cursor = RegexStreamCursor::new(Arc::clone(&pattern), limit).unwrap();
        for offset in 0..window as u64 {
            cursor.push(SourceScalar { ch: 'x', raw_start: offset, raw_end: offset + 1,
                decoded_start: offset, decoded_end: offset + 1 }, || false).unwrap();
        }
        assert_eq!(cursor.coverage(), if limit == work { None } else { Some(RegexCoverage::WorkLimit) });
        assert_eq!(cursor.filtered_windows(), u64::from(limit == work));
        assert_eq!(cursor.transitions(), limit);
        assert_eq!(cursor.matches_seen(), 0);
        assert!(!cursor.has_pending_matches());
        if limit == work {
            // A skipped window is not EOF. Retained lookahead still needs work
            // and must report a cutoff when the shared allowance is exhausted.
            cursor.finish(|| false).unwrap();
            assert_eq!(cursor.coverage(), Some(RegexCoverage::WorkLimit));
            assert_eq!(cursor.transitions(), work);
        }
    }
}

#[test]
fn cancellation_after_a_decisive_probe_still_prevents_complete_coverage() {
    let pattern = RegexPattern::compile("alpha.*bravo").unwrap();
    let mut polls = 0;
    let result = scan_regex_text(&"x".repeat(64), &pattern,
        RegexOptions { max_transitions: 62, ..RegexOptions::default() }, || {
            polls += 1;
            polls == 3 // Admission, the one probe chunk, then publication.
        }).unwrap();
    assert_eq!(result.coverage, RegexCoverage::Canceled);
    assert_eq!(result.transitions, 62);
    assert_eq!(result.matches_seen, 0);
    assert!(result.matches.is_empty());
}
