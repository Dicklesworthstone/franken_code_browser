#![forbid(unsafe_code)]

//! Desk Regex uses actual immutable captures, with independently specified
//! original-byte witnesses and observable authority/lifecycle assertions.
//! Code-first fcb-gjo.4; executable verification remains pending.

mod support;
use support::{Json, parse};
use fcb::{ArenaOwnerId, FileId, SourceCapture, SourceRevision};
use fcb::search::regex::{RegexError, MAX_REGEX_SOURCE_BYTES, MAX_REGEX_FINITE_CAPTURE_BYTES};
use fcb_app::{EXIT_OK, EXIT_PARTIAL};
use fcb_app::host::{HostResponse, desk::{DeskCommand, DeskError, DeskFindOptions,
    DeskLimits, DeskPaneId, DeskSession, DeskSessionError,
    open_search::{MAX_OPEN_REGEX_MATCH_BYTES, MAX_OPEN_REGEX_TRANSITIONS}}};

fn owner() -> ArenaOwnerId { ArenaOwnerId::new((1 << 54) + 8811).unwrap() }
fn session() -> DeskSession { DeskSession::new(owner(), DeskLimits::default()).unwrap() }
fn source(file: u64, revision: u64, bytes: &[u8]) -> SourceCapture {
    SourceCapture::from_bytes(owner(), FileId::new(owner(), file).unwrap(),
        SourceRevision::new(owner(), revision).unwrap(), "display-only/does-not-authorize-a-file.rs",
        bytes.to_vec()).unwrap()
}
fn apply(s: &mut DeskSession, command: DeskCommand) -> Option<DeskPaneId> {
    s.apply(s.model().revision(), s.model().last_attempt() + 1, command, || false).unwrap().active
}
fn keep(s: &mut DeskSession, capture: SourceCapture) -> DeskPaneId {
    let pane = s.adopt(s.model().revision(), s.model().last_attempt() + 1,
        capture, 0, None, || false).unwrap().active.unwrap();
    apply(s, DeskCommand::Pin { pane, pinned: true }); pane
}
fn json(response: &HostResponse) -> Json {
    let value = parse(response.as_str().as_bytes()).unwrap();
    assert_eq!(value.get("schema").text(), "fcb.reading-desk/1");
    assert_eq!(value.get("owner").number(), owner().get());
    assert_eq!(value.get("additional_source_bytes_read").number(), 0);
    assert!(!value.get("native_presented").flag());
    value
}
fn begin(s: &mut DeskSession, generation: u64, pattern: &str, rows: usize,
    bytes: u64, all: bool, skip: u64) -> Json {
    json(&s.search_open_captures_regex(s.model().revision(), generation, pattern,
        rows, bytes, all, skip, || false).unwrap())
}
fn next(s: &mut DeskSession, accepted: u64, generation: u64) -> Json {
    json(&s.next_open_capture_matches(s.model().revision(), accepted, generation, || false).unwrap())
}
fn activate(s: &mut DeskSession, generation: u64, index: usize) -> DeskPaneId {
    s.activate_open_capture_hit(s.model().revision(), s.model().last_attempt() + 1,
        generation, index, || false).unwrap().active.unwrap()
}
fn encoded(text: &str, encoding: u8) -> Vec<u8> {
    match encoding {
        0 => text.as_bytes().to_vec(),
        1 => text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        2 => text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
        _ => unreachable!(),
    }
}
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }
fn witness(hit: &Json, text: &str, prefix: &str, encoding: u8) {
    assert_eq!(hit.get("matched_text").text(), text);
    assert_eq!(hit.get("original_hex").text(), hex(&encoded(text, encoding)));
    let range = hit.get("original_range");
    let start = encoded(prefix, encoding).len() as u64;
    assert_eq!(range.get("start").number(), start);
    assert_eq!(range.get("end").number(), start + encoded(text, encoding).len() as u64);
}
fn counters(page: &Json) {
    let mut scanned = 0;
    let mut transitions = 0;
    let mut seen = 0;
    for member in page.get("sources").array() {
        assert_eq!(member.get("unsupported_at"), &Json::Null);
        assert_eq!(member.get("expression_qualified"), &Json::Null);
        assert_eq!(member.get("scan_bytes_read"), member.get("scanned_bytes"));
        scanned += member.get("scanned_bytes").number();
        transitions += member.get("transitions").number();
        seen += member.get("matches_seen").number();
        if !member.get("search_complete").flag() {
            for field in ["matches_seen", "retained_hits", "skipped_matches"] {
                assert_eq!(member.get(field).number(), 0, "incomplete member published {field}");
            }
        }
    }
    assert_eq!(page.get("scanned_bytes").number(), scanned);
    assert_eq!(page.get("scan_bytes_read").number(), scanned);
    assert_eq!(page.get("transitions").number(), transitions);
    assert_eq!(page.get("matches_seen").number(), seen);
    assert!(scanned <= page.get("max_scan_bytes").number());
    assert!(transitions <= MAX_OPEN_REGEX_TRANSITIONS);
}

#[test]
fn frozen_scope_pages_keep_original_utf8_utf16_witnesses_and_exact_activation() {
    for encoding in 0..3 {
        let mut s = session();
        let first_bytes = encoded("\u{feff}😀 id1\0 id22", encoding);
        let first = keep(&mut s, source(1, 1, &first_bytes));
        let alias = apply(&mut s, DeskCommand::Duplicate(first)).unwrap();
        let second = keep(&mut s, source(1, 2, &encoded("\u{feff}id333", encoding)));
        let frozen = s.model().revision();
        let page = begin(&mut s, 1, r"id[0-9]+\0?", 2, 1000, true, 0);
        assert_eq!(page.get("mode").text(), "decoded-text-regex");
        assert_eq!(page.get("requested_mode").text(), "regex");
        assert_eq!(page.get("realized_mode").text(), "decoded-text-regex");
        assert_eq!(page.get("query_syntax").text(), "fcb-bounded-regex/1");
        assert_eq!(page.get("match_policy").text(), "leftmost-longest-nonoverlapping");
        assert_eq!(page.get("transition_limit").number(), MAX_OPEN_REGEX_TRANSITIONS);
        assert_eq!(page.get("max_regex_source_bytes").number(), MAX_REGEX_SOURCE_BYTES as u64);
        assert_eq!(page.get("regex_strategy").text(), "complete-capture");
        assert_eq!(page.get("max_match_scalars"), &Json::Null);
        assert_eq!(page.get("max_match_witness_bytes").number(), MAX_OPEN_REGEX_MATCH_BYTES as u64);
        assert!(page.get("case_sensitive").flag());
        assert!(page.get("count_all_matches").flag());
        assert_eq!(page.get("pane_count").number(), 3);
        assert_eq!(page.get("source_count").number(), 2);
        assert_eq!(page.get("duplicate_panes").number(), 1);
        assert_eq!(page.get("matches_seen").number(), 3);
        assert_eq!(page.get("next_start_after").number(), 2);
        assert!(page.get("search_complete").flag());
        counters(&page);
        witness(&page.get("hits").array()[0], "id1\0", "\u{feff}😀 ", encoding);
        witness(&page.get("hits").array()[1], "id22", "\u{feff}😀 id1\0 ", encoding);
        assert_eq!(activate(&mut s, 1, 0), first);
        assert_eq!(json(&s.copy_selection(s.model().revision(), first, || false).unwrap())
            .get("original_hex").text(), hex(&encoded("id1\0", encoding)));

        // A later capture and closed aliases do not change the scope, original
        // source revision, ordering, or exact whole-collection match count.
        apply(&mut s, DeskCommand::Close(first));
        assert_eq!(activate(&mut s, 1, 1), alias);
        keep(&mut s, source(1, 3, b"id999 id888"));
        let later = next(&mut s, 1, 2);
        assert_eq!(later.get("scope_generation").number(), 1);
        assert_eq!(later.get("scope_model_revision").number(), frozen);
        assert_eq!(later.get("source_count").number(), 2);
        assert_eq!(later.get("matches_seen").number(), 3);
        assert_eq!(later.get("retained_hits").number(), 1);
        assert_eq!(later.get("next_start_after"), &Json::Null);
        let hit = &later.get("hits").array()[0];
        assert_eq!(hit.get("scope_occurrence_id").number(), 3);
        assert_eq!(hit.get("source_occurrence_id").number(), 1);
        assert_eq!(hit.get("source_revision").number(), 2);
        witness(hit, "id333", "\u{feff}", encoding);
        assert_eq!(activate(&mut s, 2, 0), second);
        assert!(matches!(s.activate_open_capture_hit(s.model().revision(), s.model().last_attempt() + 1,
            1, 0, || false), Err(DeskSessionError::StaleQuery)));
        counters(&later);
    }
}

#[test]
fn whole_input_anchors_nonoverlapping_matches_and_interior_bom_are_not_literal_search() {
    for encoding in 0..3 {
        let mut s = session();
        keep(&mut s, source(1, 1, &encoded("\u{feff}banana", encoding)));
        keep(&mut s, source(2, 2, &encoded("\u{feff}p\u{feff}q x\0😀", encoding)));
        let overlapping = begin(&mut s, 1, "ana|banana", 8, 1000, true, 0);
        assert_eq!(overlapping.get("matches_seen").number(), 1);
        witness(&overlapping.get("hits").array()[0], "banana", "\u{feff}", encoding);
        let anchored = begin(&mut s, 2, "^banana$", 8, 1000, true, 0);
        assert_eq!(anchored.get("matches_seen").number(), 1);
        let control = begin(&mut s, 3, "\u{feff}|x.😀", 8, 1000, true, 0);
        assert_eq!(control.get("matches_seen").number(), 2);
        witness(&control.get("hits").array()[0], "\u{feff}", "\u{feff}p", encoding);
        witness(&control.get("hits").array()[1], "x\0😀", "\u{feff}p\u{feff}q ", encoding);
        counters(&control);
    }
}

#[test]
fn counted_line_and_word_assertions_replay_exact_frozen_sources_without_personal_notes() {
    let pattern = r"(?ms)^\b(?:id|ref)\d{2,3}\b(?:.{2}END)?$";
    let first_text = "\u{feff}😀 header\nid1\nid22\nxid33\nid4444\nref333\nxEND\n";
    let block = "ref333\nxEND";
    for encoding in 0..3 {
        let mut s = session();
        let first = keep(&mut s, source(1, 1, &encoded(first_text, encoding)));
        let alias = apply(&mut s, DeskCommand::Duplicate(first)).unwrap();
        let second = keep(&mut s, source(1, 2, &encoded("\u{feff}ref99\nid77\n", encoding)));
        apply(&mut s, DeskCommand::Annotate { pane: first,
            label: "Personal note".into(), body: "id88\nref66\nxEND\n".into() });
        let frozen = s.model().revision();
        let page = begin(&mut s, 1, pattern, 2, 1000, true, 0);
        assert!(page.get("search_complete").flag());
        assert!(page.get("match_count_complete").flag());
        assert_eq!(page.get("source_count").number(), 2);
        assert_eq!(page.get("duplicate_panes").number(), 1);
        assert_eq!(page.get("matches_seen").number(), 4);
        assert_eq!(page.get("retained_hits").number(), 2);
        assert_eq!(page.get("next_start_after").number(), 2);
        // Counted digits plus the right word boundary exclude both id1 and
        // id4444. Dot-all consumes the LF in the second exact source witness.
        witness(&page.get("hits").array()[0], "id22", "\u{feff}😀 header\nid1\n", encoding);
        witness(&page.get("hits").array()[1], block,
            "\u{feff}😀 header\nid1\nid22\nxid33\nid4444\n", encoding);
        counters(&page);
        assert_eq!(activate(&mut s, 1, 1), first);
        assert_eq!(json(&s.copy_selection(s.model().revision(), first, || false).unwrap())
            .get("original_hex").text(), hex(&encoded(block, encoding)));

        assert_eq!(s.search_open_captures_regex(s.model().revision(), 2,
            r"(?i:ref\d{2,3})", 2, 1000, true, 0, || false).err(),
            Some(DeskSessionError::Regex(RegexError::UnsupportedSyntax)));
        assert_eq!(s.accepted_open_query(), Some(1));
        apply(&mut s, DeskCommand::Close(first));
        keep(&mut s, source(1, 3, &encoded("\u{feff}id88\n", encoding)));
        assert_eq!(activate(&mut s, 1, 1), alias);
        assert_eq!(json(&s.copy_selection(s.model().revision(), alias, || false).unwrap())
            .get("original_hex").text(), hex(&encoded(block, encoding)));

        let later = next(&mut s, 1, 3);
        assert_eq!(later.get("scope_generation").number(), 1);
        assert_eq!(later.get("scope_model_revision").number(), frozen);
        assert_eq!(later.get("source_count").number(), 2);
        assert_eq!(later.get("matches_seen").number(), 4);
        assert_eq!(later.get("next_start_after"), &Json::Null);
        let hits = later.get("hits").array();
        assert_eq!(hits.len(), 2);
        for (index, (text, prefix)) in [("ref99", "\u{feff}"), ("id77", "\u{feff}ref99\n")]
            .into_iter().enumerate() {
            assert_eq!(hits[index].get("scope_occurrence_id").number(), index as u64 + 3);
            assert_eq!(hits[index].get("source_occurrence_id").number(), index as u64 + 1);
            assert_eq!(hits[index].get("source_revision").number(), 2);
            witness(&hits[index], text, prefix, encoding);
        }
        assert_eq!(activate(&mut s, 3, 1), second);
        assert_eq!(json(&s.copy_selection(s.model().revision(), second, || false).unwrap())
            .get("original_hex").text(), hex(&encoded("id77", encoding)));
        counters(&later);

        // A new scoped query freezes the current captures, including the old
        // source revision still owned by its alias after the first pane closed.
        let scoped = begin(&mut s, 4, r"(?m:^ref\d{3}$)", 2, 1000, true, 0);
        assert!(scoped.get("search_complete").flag());
        assert_eq!(scoped.get("scope_generation").number(), 4);
        assert_eq!(scoped.get("source_count").number(), 3);
        assert_eq!(scoped.get("matches_seen").number(), 1);
        assert_eq!(scoped.get("hits").array()[0].get("source_revision").number(), 1);
        witness(&scoped.get("hits").array()[0], "ref333",
            "\u{feff}😀 header\nid1\nid22\nxid33\nid4444\n", encoding);
        assert_eq!(activate(&mut s, 4, 0), alias);
        assert_eq!(json(&s.copy_selection(s.model().revision(), alias, || false).unwrap())
            .get("original_hex").text(), hex(&encoded("ref333", encoding)));
        counters(&scoped);
    }
}

#[test]
fn finite_members_admit_large_sources_and_utf16_expansion_but_discard_malformed_suffixes() {
    let mut s = session();
    keep(&mut s, source(1, 1, &vec![b'x'; MAX_REGEX_SOURCE_BYTES + 1]));
    keep(&mut s, source(2, 2, b"needle\xff"));
    let expanded = encoded(&format!("\u{feff}needle{}", "\u{0800}".repeat(400_000)), 1);
    assert!(expanded.len() < MAX_REGEX_SOURCE_BYTES);
    let expanded_pane = keep(&mut s, source(3, 3, &expanded));
    let healthy = keep(&mut s, source(4, 4, b"needle"));
    let page = begin(&mut s, 1, "needle", 8, 4 * 1024 * 1024, true, 0);
    assert_eq!(page.get("regex_strategy").text(), "finite-windowed");
    assert_eq!(page.get("max_match_scalars").number(), 6);
    assert_eq!(page.get("max_regex_source_bytes").number(), MAX_REGEX_FINITE_CAPTURE_BYTES as u64);
    assert!(!page.get("search_complete").flag());
    assert!(!page.get("match_count_complete").flag());
    assert_eq!(page.get("complete_sources").number(), 3);
    assert_eq!(page.get("unavailable_sources").number(), 1);
    assert_eq!(page.get("unexamined_sources").number(), 0);
    assert_eq!(page.get("matches_seen").number(), 2);
    assert_eq!(page.get("retained_hits").number(), 2);
    let sources = page.get("sources").array();
    assert_eq!(sources.iter().map(|source| source.get("state").text()).collect::<Vec<_>>(),
        ["complete-observed-input", "unsupported-text", "complete-observed-input", "complete-observed-input"]);
    assert_eq!(sources[0].get("scanned_bytes").number(), (MAX_REGEX_SOURCE_BYTES + 1) as u64);
    assert_eq!(sources[1].get("matches_seen").number(), 0);
    assert_eq!(sources[2].get("scanned_bytes").number(), expanded.len() as u64);
    assert_eq!(page.get("hits").array()[0].get("source_index").number(), 2);
    assert_eq!(page.get("hits").array()[0].get("scope_occurrence_id").number(), 1);
    assert_eq!(activate(&mut s, 1, 0), expanded_pane);
    assert_eq!(s.model().selected_bytes(expanded_pane, s.model().revision()).unwrap(),
        encoded("needle", 1));
    assert_eq!(activate(&mut s, 1, 1), healthy);
    counters(&page);

    // Unbounded repetition still needs the complete bounded decoded domain.
    let unbounded = begin(&mut s, 2, "needle+", 8, 4 * 1024 * 1024, true, 0);
    assert_eq!(unbounded.get("regex_strategy").text(), "complete-capture");
    assert_eq!(unbounded.get("max_match_scalars"), &Json::Null);
    assert_eq!(unbounded.get("max_regex_source_bytes").number(), MAX_REGEX_SOURCE_BYTES as u64);
    assert_eq!(unbounded.get("sources").array().iter()
        .map(|source| source.get("state").text()).collect::<Vec<_>>(),
        ["regex-source-limit", "unsupported-text", "decoded-limit", "complete-observed-input"]);
    assert_eq!(unbounded.get("matches_seen").number(), 1);
    assert_eq!(unbounded.get("hits").array()[0].get("source_index").number(), 3);
    assert_eq!(activate(&mut s, 2, 0), healthy);
    counters(&unbounded);
}

#[test]
fn large_finite_regex_pages_keep_late_original_ranges_and_activate_exact_retained_bytes() {
    for encoding in 0..3 {
        let mut s = session();
        let first_prefix = format!("\u{feff}{}\n", "x".repeat(600_000));
        let last_prefix = format!("{first_prefix}needle12{}\n", "x".repeat(600_000));
        let bytes = encoded(&format!("{last_prefix}needle34"), encoding);
        assert!(bytes.len() > MAX_REGEX_SOURCE_BYTES);
        assert!(bytes.len() < 4 * 1024 * 1024);
        let pane = keep(&mut s, source(1, 1, &bytes));
        let alias = apply(&mut s, DeskCommand::Duplicate(pane)).unwrap();
        let first = begin(&mut s, 1, r"needle\d{2}", 1, bytes.len() as u64, true, 0);
        assert!(first.get("search_complete").flag());
        assert_eq!(first.get("source_count").number(), 1);
        assert_eq!(first.get("duplicate_panes").number(), 1);
        assert_eq!(first.get("matches_seen").number(), 2);
        assert_eq!(first.get("next_start_after").number(), 1);
        witness(&first.get("hits").array()[0], "needle12", &first_prefix, encoding);
        assert_eq!(activate(&mut s, 1, 0), pane);
        assert_eq!(s.model().selected_bytes(pane, s.model().revision()).unwrap(), encoded("needle12", encoding));
        counters(&first);

        apply(&mut s, DeskCommand::Close(pane));
        let later = next(&mut s, 1, 2);
        assert!(later.get("search_complete").flag());
        assert_eq!(later.get("scope_generation").number(), 1);
        assert_eq!(later.get("matches_seen").number(), 2);
        assert_eq!(later.get("next_start_after"), &Json::Null);
        let hit = &later.get("hits").array()[0];
        assert_eq!(hit.get("scope_occurrence_id").number(), 2);
        assert_eq!(hit.get("source_occurrence_id").number(), 2);
        witness(hit, "needle34", &last_prefix, encoding);
        assert_eq!(activate(&mut s, 2, 0), alias);
        assert_eq!(s.model().selected_bytes(alias, s.model().revision()).unwrap(), encoded("needle34", encoding));
        counters(&later);

        let counted = begin(&mut s, 3, r"needle\d{2}", 0, bytes.len() as u64, true, 0);
        assert!(counted.get("search_complete").flag());
        assert_eq!(counted.get("matches_seen").number(), 2);
        assert!(counted.get("hits").array().is_empty());
        counters(&counted);
        let short = begin(&mut s, 4, r"needle\d{2}\z", 8, bytes.len() as u64 - 1, true, 0);
        assert_eq!(short.get("sources").array()[0].get("state").text(), "byte-limit");
        assert_eq!(short.get("scanned_bytes").number(), 0);
        assert_eq!(short.get("matches_seen").number(), 0);
        assert_eq!(short.get("transitions").number(), 0);
        counters(&short);
        let unbounded = begin(&mut s, 5, r"needle\d+", 8, bytes.len() as u64, true, 0);
        assert_eq!(unbounded.get("sources").array()[0].get("state").text(), "regex-source-limit");
        assert_eq!(unbounded.get("matches_seen").number(), 0);
        counters(&unbounded);
    }
}

#[test]
fn byte_refusal_never_turns_a_prefix_into_regex_eof() {
    let mut s = session();
    keep(&mut s, source(1, 1, b"ok"));
    keep(&mut s, source(2, 2, b"id1x"));
    keep(&mut s, source(3, 3, b"id1"));
    let response = s.search_open_captures_regex(s.model().revision(), 1,
        "ok|id1$", 8, 5, true, 0, || false).unwrap();
    assert_eq!(response.exit_code(), EXIT_PARTIAL);
    let page = json(&response);
    assert_eq!(page.get("matches_seen").number(), 1);
    assert_eq!(page.get("scanned_bytes").number(), 2);
    let sources = page.get("sources").array();
    assert_eq!(sources[1].get("state").text(), "byte-limit");
    assert_eq!(sources[1].get("scanned_bytes").number(), 0);
    assert_eq!(sources[2].get("state").text(), "unexamined");
    assert!(!page.get("search_complete").flag());
    counters(&page);
    let full = begin(&mut s, 2, "ok|id1$", 8, 9, true, 0);
    assert!(full.get("search_complete").flag());
    assert_eq!(full.get("matches_seen").number(), 2);
    assert_eq!(full.get("hits").array()[1].get("source_index").number(), 2);
}

#[test]
fn transition_exhaustion_publishes_only_prior_complete_members() {
    let mut s = session();
    let pattern = "x".repeat(80);
    keep(&mut s, source(1, 1, pattern.as_bytes()));
    keep(&mut s, source(2, 2, &vec![b'x'; MAX_REGEX_SOURCE_BYTES]));
    keep(&mut s, source(3, 3, pattern.as_bytes()));
    let page = begin(&mut s, 1, &pattern, 8, 2 * 1024 * 1024, true, 0);
    assert_eq!(page.get("matches_seen").number(), 1);
    assert_eq!(page.get("complete_sources").number(), 1);
    assert_eq!(page.get("unavailable_sources").number(), 1);
    assert_eq!(page.get("unexamined_sources").number(), 1);
    assert_eq!(page.get("sources").array()[1].get("state").text(), "work-limit");
    assert_eq!(page.get("sources").array()[2].get("state").text(), "unexamined");
    assert_eq!(page.get("transitions").number(), MAX_OPEN_REGEX_TRANSITIONS);
    counters(&page);
}

#[test]
fn counting_windows_and_full_width_skip_offsets_remain_independent() {
    let mut s = session();
    keep(&mut s, source(1, 1, b"id1 id22"));
    keep(&mut s, source(2, 2, b"id333"));
    let limited = begin(&mut s, 1, r"id\d+", 1, 100, false, 0);
    assert_eq!(limited.get("matches_seen").number(), 2);
    assert!(!limited.get("search_complete").flag());
    assert_eq!(limited.get("sources").array()[1].get("state").text(), "unexamined");
    let later = next(&mut s, 1, 2);
    assert_eq!(later.get("matches_seen").number(), 3);
    assert!(later.get("search_complete").flag());
    assert_eq!(later.get("hits").array()[0].get("scope_occurrence_id").number(), 2);
    let last = next(&mut s, 2, 3);
    assert_eq!(last.get("hits").array()[0].get("scope_occurrence_id").number(), 3);
    assert_eq!(last.get("hits").array()[0].get("source_occurrence_id").number(), 1);
    assert_eq!(last.get("next_start_after"), &Json::Null);
    for (generation, skip, rows) in [(4, 0, 0), (5, u64::MAX, 8)] {
        let page = begin(&mut s, generation, r"id\d+", rows, 100, true, skip);
        assert_eq!(page.get("matches_seen").number(), 3);
        assert_eq!(page.get("skipped_matches").number(), skip.min(3));
        assert_eq!(page.get("retained_hits").number(), 0);
        assert_eq!(page.get("has_more_matches").flag(), skip == 0);
        assert_eq!(page.get("next_start_after"), &Json::Null);
        assert!(page.get("search_complete").flag());
        counters(&page);
    }
}

#[test]
fn invalid_patterns_and_cancellation_preserve_the_accepted_scope_and_pane_query() {
    let mut s = session();
    let pane = keep(&mut s, source(1, 1, b"id1 id22"));
    s.search(s.model().revision(), pane, 41, "id1", 8, 100, || false).unwrap();
    begin(&mut s, 1, r"id\d+", 1, 100, true, 0);
    for (index, (pattern, error)) in [("", RegexError::EmptyPattern), ("a*", RegexError::NullablePattern),
        ("(?=id)", RegexError::UnsupportedSyntax), (r"(id)\1", RegexError::UnsupportedSyntax),
        ("[", RegexError::Syntax)].into_iter().enumerate() {
        let generation = index as u64 + 2;
        assert_eq!(s.search_open_captures_regex(s.model().revision(), generation, pattern,
            8, 100, true, 0, || false).err(), Some(DeskSessionError::Regex(error)));
        assert_eq!(s.accepted_open_query(), Some(1));
        assert_eq!(s.accepted_query(), Some(41));
        assert_eq!(s.search_open_captures_regex(s.model().revision(), generation, "id1",
            8, 100, true, 0, || false).err(), Some(DeskSessionError::StaleQuery));
    }
    assert_eq!(s.search_open_captures_regex(s.model().revision(), 7, "id1",
        8, 100, true, 0, || true).err(), Some(DeskSessionError::Desk(DeskError::Canceled)));
    assert_eq!(s.accepted_open_query(), Some(1));
    assert_eq!(activate(&mut s, 1, 0), pane);
    let state = json(&s.state(|| false).unwrap());
    assert_eq!(state.get("last_capture_query_attempt").number(), 7);
    assert_eq!(state.get("accepted_capture_query_generation").number(), 1);
    assert_eq!(state.get("accepted_query_generation").number(), 41);
    let cleared = json(&s.clear_open_capture_query(s.model().revision(), 1, || false).unwrap());
    assert_eq!(cleared.get("accepted_capture_query_generation"), &Json::Null);
    assert_eq!(s.accepted_query(), Some(41));
    assert_eq!(s.accepted_open_query(), None);
    // The same namespace still accepts ordinary text after clearing Regex.
    s.search_open_captures(s.model().revision(), 8, "id1", 8, 100,
        DeskFindOptions::default(), || false).unwrap();
    assert_eq!(s.accepted_open_query(), Some(8));
}

#[test]
fn cancellation_at_final_publication_and_lost_delivery_do_not_replay_or_retarget() {
    let mut s = session();
    let pane = keep(&mut s, source(1, 1, b"id1 id22"));
    let mut complete_checks = 0;
    s.search_open_captures_regex(s.model().revision(), 1, r"id\d+", 8, 100, true, 0,
        || { complete_checks += 1; false }).unwrap();
    assert!(complete_checks > 10);
    let revision = s.model().revision();
    let mut checks = 0;
    assert_eq!(s.search_open_captures_regex(revision, 2, r"id\d+", 8, 100, true, 0,
        || { checks += 1; checks == complete_checks }).err(),
        Some(DeskSessionError::Desk(DeskError::Canceled)));
    assert_eq!(checks, complete_checks);
    assert_eq!(s.accepted_open_query(), Some(1));
    assert_eq!(s.model().revision(), revision);
    // Discard a successful reply, then reconcile current state without replay.
    drop(s.search_open_captures_regex(revision, 3, "id22", 8, 100, true, 0, || false).unwrap());
    let state = json(&s.state(|| false).unwrap());
    assert_eq!(state.get("accepted_capture_query_generation").number(), 3);
    assert_eq!(state.get("last_capture_query_attempt").number(), 3);
    assert_eq!(activate(&mut s, 3, 0), pane);
    assert_eq!(json(&s.copy_selection(s.model().revision(), pane, || false).unwrap())
        .get("original_hex").text(), "69643232");
}

#[test]
fn closed_aliases_keep_regex_continuation_but_refuse_activation() {
    let mut s = session();
    let pane = keep(&mut s, source(1, 1, b"id1 id22"));
    begin(&mut s, 1, r"id\d+", 1, 100, true, 0);
    apply(&mut s, DeskCommand::Close(pane));
    keep(&mut s, source(2, 2, b"id999"));
    let page = next(&mut s, 1, 2);
    assert_eq!(page.get("matches_seen").number(), 2);
    assert_eq!(page.get("hits").array()[0].get("matched_text").text(), "id22");
    assert!(matches!(s.activate_open_capture_hit(s.model().revision(), s.model().last_attempt() + 1,
        2, 0, || false), Err(DeskSessionError::StaleQuery)));
    assert_eq!(s.model().panes().len(), 1);
}

#[test]
fn large_witness_refusal_preserves_old_results_while_count_only_remains_useful() {
    let mut s = session();
    let mut bytes = vec![b'x'; MAX_OPEN_REGEX_MATCH_BYTES]; bytes.push(b'y');
    let pane = keep(&mut s, source(1, 1, &bytes));
    let accepted = begin(&mut s, 1, "x+", 1, 100_000, true, 0);
    assert_eq!(accepted.get("hits").array()[0].get("matched_text").text().len(), MAX_OPEN_REGEX_MATCH_BYTES);
    assert_eq!(s.search_open_captures_regex(s.model().revision(), 2, ".+", 1, 100_000,
        true, 0, || false).err(), Some(DeskSessionError::RegexMatchLimit));
    assert_eq!(s.accepted_open_query(), Some(1));
    assert_eq!(activate(&mut s, 1, 0), pane);
    let page = begin(&mut s, 3, ".+", 0, 100_000, true, 0);
    assert!(page.get("search_complete").flag());
    assert_eq!(page.get("matches_seen").number(), 1);
    assert_eq!(page.get("retained_hits").number(), 0);
    assert_eq!(page.get("next_start_after"), &Json::Null);
    assert_eq!(s.model().selected_bytes(pane, s.model().revision()).unwrap(), &bytes[..MAX_OPEN_REGEX_MATCH_BYTES]);
    counters(&page);
}

#[test]
fn response_budget_shrinks_whole_rows_and_continues_after_the_actual_emitted_prefix() {
    let mut s = session();
    let mut part = vec![0; MAX_OPEN_REGEX_MATCH_BYTES]; part.push(b'x');
    keep(&mut s, source(1, 1, &part.repeat(63)));
    keep(&mut s, source(2, 2, &part.repeat(2)));
    // Each NUL takes six bytes in the JSON spelling plus its exact hex. Sixty-
    // four maximum witnesses exceed the response bound before row metadata.
    let first = begin(&mut s, 1, r"\0+", 64, 2 * 1024 * 1024, true, 0);
    let retained = first.get("retained_hits").number();
    assert!(retained > 0 && retained < 64);
    assert_eq!(first.get("matches_seen").number(), 65);
    assert_eq!(first.get("next_start_after").number(), retained);
    assert!(first.get("search_complete").flag());
    counters(&first);
    let later = next(&mut s, 1, 2);
    assert_eq!(later.get("page_start_after").number(), retained);
    assert_eq!(later.get("hits").array()[0].get("scope_occurrence_id").number(), retained + 1);
    assert_eq!(later.get("hits").array()[0].get("source_occurrence_id").number(), retained + 1);
    assert_eq!(later.get("hits").array()[0].get("original_range").get("start").number(),
        retained * part.len() as u64);
    assert_eq!(later.get("matches_seen").number(), 65);
    assert_eq!(later.get("retained_hits").number(), 65 - retained);
    assert_eq!(later.get("next_start_after"), &Json::Null);
    counters(&later);
}

#[test]
fn cancellation_inside_the_verifier_never_publishes_partial_member_hits() {
    let mut s = session();
    let pane = keep(&mut s, source(1, 1, &b"id1 ".repeat(8192)));
    begin(&mut s, 1, "id1", 1, 100_000, true, 0);
    let mut checks = 0;
    assert_eq!(s.search_open_captures_regex(s.model().revision(), 2, r"id\d+", 64,
        100_000, true, 0, || { checks += 1; checks >= 100 }).err(),
        Some(DeskSessionError::Desk(DeskError::Canceled)));
    assert!(checks >= 100);
    assert_eq!(s.accepted_open_query(), Some(1));
    assert_eq!(activate(&mut s, 1, 0), pane);
    assert_eq!(s.model().selected_bytes(pane, s.model().revision()).unwrap(), b"id1");
}

#[test]
fn empty_scope_and_empty_captures_have_complete_zero_counts() {
    let mut s = session();
    let empty = s.search_open_captures_regex(0, 1, "needle", 0, 0, true, 0, || false).unwrap();
    assert_eq!(empty.exit_code(), EXIT_OK);
    assert!(json(&empty).get("search_complete").flag());
    keep(&mut s, source(1, 1, b""));
    let page = begin(&mut s, 2, "needle", 8, 0, true, 0);
    assert!(page.get("search_complete").flag());
    assert_eq!(page.get("matches_seen").number(), 0);
    assert_eq!(page.get("complete_sources").number(), 1);
    counters(&page);
}

#[test]
fn finite_large_and_expanded_captures_keep_frozen_windows_and_exact_selection() {
    for encoding in [1, 2] {
        let mut s = session();
        let mut large = vec![b'x'; 2 * 1024 * 1024];
        large[17..25].copy_from_slice(b"needle12");
        let late = large.len() - 8; large[late..].copy_from_slice(b"needle34");
        let large_pane = keep(&mut s, source(1, 1, &large));
        let prefix = format!("\u{feff}{}", "界".repeat(400_000));
        let expanded = encoded(&format!("{prefix}needle56"), encoding);
        let expanded_pane = keep(&mut s, source(2, 2, &expanded));
        let frozen = s.model().revision();
        let first = begin(&mut s, 1, r"needle\d{2}", 1, 4 * 1024 * 1024, true, 0);
        assert!(first.get("match_count_complete").flag());
        assert_eq!(first.get("regex_strategy").text(), "finite-windowed");
        assert_eq!(first.get("max_regex_source_bytes").number(), 32 * 1024 * 1024);
        assert_eq!(first.get("max_match_scalars").number(), 8);
        assert_eq!(first.get("matches_seen").number(), 3);
        assert_eq!(first.get("complete_sources").number(), 2);
        assert_eq!(first.get("unavailable_sources").number(), 0);
        assert_eq!(first.get("scanned_bytes").number(), (large.len() + expanded.len()) as u64);
        counters(&first);

        keep(&mut s, source(3, 3, b"needle77"));
        let second = next(&mut s, 1, 2);
        assert_eq!(second.get("source_count").number(), 2);
        assert_eq!(second.get("scope_model_revision").number(), frozen);
        assert_eq!(second.get("matches_seen").number(), 3);
        let hit = &second.get("hits").array()[0];
        assert_eq!(hit.get("source_occurrence_id").number(), 2);
        assert_eq!(hit.get("scope_occurrence_id").number(), 2);
        assert_eq!(hit.get("original_range").get("start").number(), late as u64);
        assert_eq!(hit.get("matched_text").text(), "needle34");
        assert_eq!(activate(&mut s, 2, 0), large_pane);
        assert_eq!(json(&s.copy_selection(s.model().revision(), large_pane, || false).unwrap())
            .get("original_hex").text(), hex(b"needle34"));
        counters(&second);

        let third = next(&mut s, 2, 3);
        assert_eq!(third.get("matches_seen").number(), 3);
        assert_eq!(third.get("next_start_after"), &Json::Null);
        witness(&third.get("hits").array()[0], "needle56", &prefix, encoding);
        assert_eq!(activate(&mut s, 3, 0), expanded_pane);
        assert_eq!(json(&s.copy_selection(s.model().revision(), expanded_pane, || false).unwrap())
            .get("original_hex").text(), hex(&encoded("needle56", encoding)));
        counters(&third);
    }
}

#[test]
fn finite_desk_malformed_suffix_and_whole_member_byte_limits_publish_no_tentative_counts() {
    let mut s = session();
    let mut large = vec![b'x'; 2 * 1024 * 1024];
    large[..8].copy_from_slice(b"needle12"); large.push(0xff);
    keep(&mut s, source(1, 1, &large));
    keep(&mut s, source(2, 2, b"needle34"));
    let refused = begin(&mut s, 1, r"needle\d{2}\z", 8, 8, true, 0);
    assert_eq!(refused.get("matches_seen").number(), 0);
    assert_eq!(refused.get("scanned_bytes").number(), 0);
    assert!(!refused.get("match_count_complete").flag());
    counters(&refused);

    let found = begin(&mut s, 2, r"needle\d{2}", 8, 4 * 1024 * 1024, true, 0);
    assert_eq!(found.get("matches_seen").number(), 1);
    assert_eq!(found.get("complete_sources").number(), 1);
    assert_eq!(found.get("unavailable_sources").number(), 1);
    assert_eq!(found.get("hits").array()[0].get("matched_text").text(), "needle34");
    assert!(!found.get("match_count_complete").flag());
    counters(&found);
}
