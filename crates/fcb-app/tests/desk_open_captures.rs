#![forbid(unsafe_code)]

mod support;
use support::{Json, parse};
use fcb::{ArenaOwnerId, FileId, SourceCapture, SourceRevision};
use fcb::search::{QueryError, ResourceAllocationId};
use fcb_app::{EXIT_OK, EXIT_PARTIAL};
use fcb_app::host::{HostResponse, desk::{DeskCommand, DeskFindMode, DeskFindOptions,
    DeskLimits, DeskPaneId, DeskSession, DeskSessionError}};

fn owner() -> ArenaOwnerId { ArenaOwnerId::new(8141).unwrap() }
fn session() -> DeskSession { DeskSession::new(owner(), DeskLimits::default()).unwrap() }
fn source(file: u64, revision: u64, label: &str, bytes: &[u8]) -> SourceCapture {
    SourceCapture::from_bytes(owner(), FileId::new(owner(), file).unwrap(),
        SourceRevision::new(owner(), revision).unwrap(), label, bytes.to_vec()).unwrap()
}
fn apply(s: &mut DeskSession, command: DeskCommand) -> Option<DeskPaneId> {
    s.apply(s.model().revision(), s.model().last_attempt() + 1, command, || false).unwrap().active
}
fn keep(s: &mut DeskSession, capture: SourceCapture) -> DeskPaneId {
    let pane = s.adopt(s.model().revision(), s.model().last_attempt() + 1,
        capture, 0, None, || false).unwrap().active.unwrap();
    apply(s, DeskCommand::Pin { pane, pinned: true }); pane
}
fn options(mode: DeskFindMode) -> DeskFindOptions {
    DeskFindOptions { mode, count_all_matches: true, ..Default::default() }
}
fn json(response: &HostResponse) -> Json {
    let value = parse(response.as_str().as_bytes()).unwrap();
    assert_eq!(value.get("schema").text(), "fcb.reading-desk/1");
    assert_eq!(value.get("additional_source_bytes_read").number(), 0);
    value
}
fn begin(s: &mut DeskSession, generation: u64, needle: &str, limit: usize,
    budget: u64, options: DeskFindOptions) -> Json {
    json(&s.search_open_captures(s.model().revision(), generation, needle,
        limit, budget, options, || false).unwrap())
}
fn next(s: &mut DeskSession, accepted: u64, generation: u64) -> Json {
    json(&s.next_open_capture_matches(s.model().revision(), accepted, generation, || false).unwrap())
}
fn utf16(text: &str) -> Vec<u8> {
    let mut bytes = vec![0xff, 0xfe];
    for unit in text.encode_utf16() { bytes.extend_from_slice(&unit.to_le_bytes()); }
    bytes
}
fn bounds(hit: &Json) -> (u64, u64) {
    let range = hit.get("original_range");
    (range.get("start").number(), range.get("end").number())
}
fn activate(s: &mut DeskSession, generation: u64, hit: usize) -> DeskPaneId {
    s.activate_open_capture_hit(s.model().revision(), s.model().last_attempt() + 1,
        generation, hit, || false).unwrap().active.unwrap()
}

#[test]
fn exact_aliases_deduplicate_but_same_label_and_new_revision_stay_separate() {
    let mut s = session();
    let first = keep(&mut s, source(1, 1, "display-only/source.rs", b"cat CAT"));
    let alias = apply(&mut s, DeskCommand::Duplicate(first)).unwrap();
    let second = keep(&mut s, source(1, 2, "display-only/source.rs", &utf16("Cat cat")));
    let frozen = s.model().revision();
    let page = begin(&mut s, 1, "cat", 3, 1000,
        DeskFindOptions { case_sensitive: false, ..options(DeskFindMode::Literal) });
    assert_eq!(page.get("pane_count").number(), 3);
    assert_eq!(page.get("source_count").number(), 2);
    assert_eq!(page.get("duplicate_panes").number(), 1);
    assert_eq!(page.get("scope_model_revision").number(), frozen);
    assert!(page.get("search_complete").flag());
    assert_eq!(page.get("matches_seen").number(), 4);
    assert_eq!(page.get("next_start_after").number(), 3);
    assert_eq!(page.get("sources").array()[0].get("panes").array(),
        &[Json::String(first.get().to_string()), Json::String(alias.get().to_string())]);
    let hits = page.get("hits").array();
    assert_eq!(hits.iter().map(|hit| hit.get("scope_occurrence_id").number()).collect::<Vec<_>>(), [1, 2, 3]);
    assert_eq!(hits.iter().map(|hit| hit.get("source_occurrence_id").number()).collect::<Vec<_>>(), [1, 2, 1]);
    assert_eq!(hits[1].get("matched_text").text(), "CAT");
    assert_eq!(hits[2].get("matched_text").text(), "Cat");
    assert_eq!(hits[2].get("original_hex").text(), "430061007400");
    assert_eq!(bounds(&hits[2]), (2, 8));

    keep(&mut s, source(3, 3, "new/source.rs", b"cat cat cat"));
    let page = next(&mut s, 1, 2);
    assert_eq!(page.get("command").text(), "find-captures-next");
    assert_eq!(page.get("scope_generation").number(), 1);
    assert_eq!(page.get("scope_model_revision").number(), frozen);
    assert_eq!(page.get("source_count").number(), 2);
    assert_eq!(page.get("matches_seen").number(), 4);
    assert_eq!(page.get("retained_hits").number(), 1);
    assert_eq!(page.get("next_start_after"), &Json::Null);
    let hit = &page.get("hits").array()[0];
    assert_eq!(hit.get("hit").number(), 0);
    assert_eq!(hit.get("scope_occurrence_id").number(), 4);
    assert_eq!(hit.get("source_occurrence_id").number(), 2);
    assert_eq!(bounds(hit), (10, 16));
    assert_eq!(activate(&mut s, 2, 0), second);
    let copied = json(&s.copy_selection(s.model().revision(), second, || false).unwrap());
    assert_eq!(copied.get("original_hex").text(), "630061007400");
}

#[test]
fn activation_uses_current_exact_aliases_and_never_reopens_a_closed_capture() {
    let mut s = session();
    let preferred = keep(&mut s, source(1, 1, "never-open-this-path", b"hit hit hit"));
    let alias = apply(&mut s, DeskCommand::Duplicate(preferred)).unwrap();
    begin(&mut s, 1, "hit", 1, 100, options(DeskFindMode::Literal));
    apply(&mut s, DeskCommand::Close(preferred));
    assert_eq!(activate(&mut s, 1, 0), alias);

    // A new alias created after scope capture is eligible for activation, but
    // does not alter scope membership, counts or search order.
    let later_alias = apply(&mut s, DeskCommand::Duplicate(alias)).unwrap();
    apply(&mut s, DeskCommand::Close(alias));
    assert_eq!(activate(&mut s, 1, 0), later_alias);
    apply(&mut s, DeskCommand::Close(later_alias));
    let revision = s.model().revision();
    assert!(matches!(s.activate_open_capture_hit(revision, s.model().last_attempt() + 1,
        1, 0, || false), Err(DeskSessionError::StaleQuery)));
    assert_eq!(s.model().revision(), revision);
    assert!(s.model().panes().is_empty());

    // Retained scope pages remain exact after every displayed alias is gone.
    let page = next(&mut s, 1, 2);
    assert_eq!(page.get("matches_seen").number(), 3);
    assert_eq!(page.get("hits").array()[0].get("scope_occurrence_id").number(), 2);
    assert_eq!(page.get("hits").array()[0].get("original_hex").text(), "686974");
}

#[test]
fn unsupported_source_does_not_hide_later_sources_and_read_ahead_spends_budget() {
    let mut s = session();
    let mut malformed = vec![b'x'; fcb::search::streaming::STREAM_BUFFER_BYTES * 2];
    malformed[0] = 0xff;
    keep(&mut s, source(1, 1, "bad.rs", &malformed));
    keep(&mut s, source(2, 2, "healthy.rs", b"needle"));
    keep(&mut s, source(3, 3, "also-healthy.rs", b"needle"));
    let page = begin(&mut s, 1, "needle", 8, malformed.len() as u64 + 12,
        options(DeskFindMode::Literal));
    assert!(!page.get("search_complete").flag());
    assert!(!page.get("match_count_complete").flag());
    assert_eq!(page.get("unavailable_sources").number(), 1);
    assert_eq!(page.get("complete_sources").number(), 2);
    assert_eq!(page.get("matches_seen").number(), 2);
    assert_eq!(page.get("occurrence_basis").text(), "observed-matches-in-frozen-source-order");
    let bad = &page.get("sources").array()[0];
    assert_eq!(bad.get("state").text(), "unsupported-text");
    assert_eq!(bad.get("matches_seen").number(), 0);
    let read_ahead = bad.get("scan_bytes_read").number();
    assert!(read_ahead > bad.get("scanned_bytes").number());
    assert_eq!(page.get("hits").array()[0].get("source_index").number(), 1);
    assert_eq!(page.get("hits").array()[0].get("scope_occurrence_id").number(), 1);
    assert_eq!(page.get("hits").array()[1].get("scope_occurrence_id").number(), 2);

    let limited = begin(&mut s, 2, "needle", 8, read_ahead + 5, options(DeskFindMode::Literal));
    assert_eq!(limited.get("scan_bytes_read").number(), read_ahead + 5);
    assert_eq!(limited.get("sources").array()[1].get("state").text(), "byte-limit");
    assert_eq!(limited.get("sources").array()[2].get("state").text(), "unexamined");
    assert_eq!(limited.get("unexamined_sources").number(), 1);
    assert_eq!(limited.get("matches_seen").number(), 0);
    assert_eq!(limited.get("retained_hits").number(), 0);
}

#[test]
fn partial_source_windows_replay_the_same_budget_and_keep_dense_observed_ordinals() {
    let mut s = session();
    keep(&mut s, source(1, 1, "first", b"aaaaaaaaaaaaaaaa"));
    keep(&mut s, source(2, 2, "second", b"aaaa"));
    let mut page = begin(&mut s, 1, "a", 3, 8, options(DeskFindMode::Literal));
    for (generation, expected) in [(1, vec![1, 2, 3]), (2, vec![4, 5, 6]), (3, vec![7, 8])] {
        if generation > 1 { page = next(&mut s, generation - 1, generation); }
        assert!(!page.get("search_complete").flag());
        assert_eq!(page.get("scan_bytes_read").number(), 8);
        assert_eq!(page.get("matches_seen").number(), 8);
        assert_eq!(page.get("sources").array()[1].get("state").text(), "unexamined");
        assert_eq!(page.get("hits").array().iter().map(|hit| hit.get("scope_occurrence_id").number())
            .collect::<Vec<_>>(), expected);
    }
    assert_eq!(page.get("next_start_after"), &Json::Null);
    assert!(matches!(s.next_open_capture_matches(s.model().revision(), 3, 4, || false),
        Err(DeskSessionError::NoMoreMatches)));
    assert_eq!(s.accepted_open_query(), Some(3));
}

#[test]
fn bounded_counting_stops_between_captures_and_continuation_keeps_prior_counts_stable() {
    let mut s = session();
    keep(&mut s, source(1, 1, "first", b"a a"));
    keep(&mut s, source(2, 2, "second", b"a"));
    let bounded = DeskFindOptions { count_all_matches: false, ..options(DeskFindMode::Literal) };
    let first = begin(&mut s, 1, "a", 1, 100, bounded);
    assert!(!first.get("count_all_matches").flag());
    assert_eq!(first.get("matches_seen").number(), 2);
    assert_eq!(first.get("sources").array()[0].get("state").text(), "complete-observed-input");
    assert_eq!(first.get("sources").array()[1].get("state").text(), "unexamined");
    assert!(!first.get("search_complete").flag());
    let second = next(&mut s, 1, 2);
    assert_eq!(second.get("matches_seen").number(), 3);
    assert!(second.get("search_complete").flag());
    assert_eq!(second.get("hits").array()[0].get("scope_occurrence_id").number(), 2);
    let third = next(&mut s, 2, 3);
    assert_eq!(third.get("hits").array()[0].get("scope_occurrence_id").number(), 3);
    assert_eq!(third.get("hits").array()[0].get("source_occurrence_id").number(), 1);
    assert_eq!(third.get("next_start_after"), &Json::Null);
}

#[test]
fn expressions_qualify_each_capture_and_invalid_queries_preserve_independent_pane_find() {
    let mut s = session();
    let first = keep(&mut s, source(1, 1, "display/path.rs", b"needle NEEDLE required"));
    keep(&mut s, source(2, 2, "other.rs", b"needle forbidden"));
    keep(&mut s, source(3, 3, "more.rs", b"required alone"));
    s.search(s.model().revision(), first, 1, "required", 8, 100, || false).unwrap();
    let expression = DeskFindOptions { case_sensitive: false, ..options(DeskFindMode::Expression) };
    let page = begin(&mut s, 1, "needle required -forbidden", 1, 1000, expression);
    assert_eq!(page.get("matches_seen").number(), 2);
    assert_eq!(page.get("query_syntax").text(), "fcb-bounded-expression/1");
    assert_eq!(page.get("predicate_scope").text(), "one-retained-capture");
    assert_eq!(page.get("primary_needle").text(), "needle");
    let states = page.get("sources").array();
    assert!(states[0].get("expression_qualified").flag());
    assert!(!states[1].get("expression_qualified").flag());
    assert!(!states[2].get("expression_qualified").flag());
    for (generation, text) in [(2, "needle path:path.rs"), (3, "needle lang:rust")] {
        assert!(matches!(s.search_open_captures(s.model().revision(), generation,
            text, 1, 1000, expression, || false), Err(DeskSessionError::ExpressionScopeUnsupported)));
    }
    assert!(matches!(s.search_open_captures(s.model().revision(), 4,
        "\"unclosed", 1, 1000, expression, || false), Err(DeskSessionError::Query(QueryError::SyntaxError))));
    assert_eq!(s.accepted_open_query(), Some(1));
    assert_eq!(s.accepted_query(), Some(1));
    let second = next(&mut s, 1, 5);
    assert_eq!(second.get("hits").array()[0].get("matched_text").text(), "NEEDLE");
    assert_eq!(second.get("hits").array()[0].get("original_hex").text(), "4e4545444c45");
    let cleared = json(&s.clear_open_capture_query(s.model().revision(), 5, || false).unwrap());
    assert_eq!(cleared.get("query_generation").number(), 5);
    assert_eq!(cleared.get("accepted_capture_query_generation"), &Json::Null);
    assert_eq!(s.accepted_open_query(), None);
    assert_eq!(s.accepted_query(), Some(1));
    s.activate_hit(s.model().revision(), s.model().last_attempt() + 1, first, 1, 0, || false).unwrap();
    assert_eq!(json(&s.copy_selection(s.model().revision(), first, || false).unwrap())
        .get("original_hex").text(), "7265717569726564");
}

#[test]
fn identifier_lowercase_and_embedded_nul_keep_actual_original_witnesses() {
    let mut s = session();
    keep(&mut s, source(1, 1, "tokens.rs", "K k K keeper // K".as_bytes()));
    keep(&mut s, source(2, 2, "text.txt", &utf16("K\0K")));
    let page = begin(&mut s, 1, "k", 8, 1000,
        DeskFindOptions { case_sensitive: false, ..options(DeskFindMode::Identifier) });
    assert_eq!(page.get("mode").text(), "whole-token-text-candidate");
    assert_eq!(page.get("matches_seen").number(), 6);
    let hits = page.get("hits").array();
    assert_eq!(hits[0].get("matched_text").text(), "K");
    assert_eq!(hits[0].get("original_hex").text(), "e284aa");
    assert_eq!(hits[4].get("matched_text").text(), "K");
    assert_eq!(hits[4].get("original_hex").text(), "2a21");
    let nul = begin(&mut s, 2, "\0", 8, 1000, options(DeskFindMode::Literal));
    assert_eq!(nul.get("matches_seen").number(), 1);
    assert_eq!(nul.get("hits").array()[0].get("matched_text").text(), "\0");
    assert_eq!(nul.get("hits").array()[0].get("original_hex").text(), "0000");
    assert_eq!(bounds(&nul.get("hits").array()[0]), (4, 6));
}

#[test]
fn count_only_empty_scope_and_beyond_end_windows_do_not_create_empty_continuations() {
    let mut s = session();
    let empty = s.search_open_captures(0, 1, "x", 0, 0, options(DeskFindMode::Literal), || false).unwrap();
    assert_eq!(empty.exit_code(), EXIT_OK);
    let empty = json(&empty);
    assert!(empty.get("search_complete").flag());
    assert_eq!(empty.get("source_count").number(), 0);
    assert_eq!(empty.get("next_start_after"), &Json::Null);
    keep(&mut s, source(1, 1, "one", b"aaa"));
    keep(&mut s, source(2, 2, "two", b"aa"));
    let counted = s.search_open_captures(s.model().revision(), 2, "a", 0, 5,
        options(DeskFindMode::Literal), || false).unwrap();
    assert_eq!(counted.exit_code(), EXIT_PARTIAL);
    let counted = json(&counted);
    assert_eq!(counted.get("matches_seen").number(), 5);
    assert!(counted.get("search_complete").flag());
    assert!(counted.get("has_more_matches").flag());
    assert_eq!(counted.get("next_start_after"), &Json::Null);
    assert!(matches!(s.next_open_capture_matches(s.model().revision(), 2, 3, || false),
        Err(DeskSessionError::NoMoreMatches)));
    let beyond = begin(&mut s, 3, "a", 3, 5,
        DeskFindOptions { start_after: u64::MAX, ..options(DeskFindMode::Literal) });
    assert_eq!(beyond.get("skipped_matches").number(), 5);
    assert!(beyond.get("search_complete").flag());
    assert!(!beyond.get("has_more_matches").flag());
    assert_eq!(beyond.get("retained_hits").number(), 0);
}

fn seeded() -> DeskSession {
    let mut s = session();
    let pane = keep(&mut s, source(1, 1, "first", b"old new new"));
    keep(&mut s, source(2, 2, "second", b"old new new"));
    s.search(s.model().revision(), pane, 1, "old", 1, 100, || false).unwrap();
    begin(&mut s, 1, "old", 1, 100, options(DeskFindMode::Literal));
    s
}

#[test]
fn cancellation_at_early_scan_and_final_publication_keeps_old_query_authority() {
    let mut probe = seeded();
    let mut total = 0;
    probe.search_open_captures(probe.model().revision(), 2, "new", 1, 100,
        options(DeskFindMode::Literal), || { total += 1; false }).unwrap();
    assert!(total > 5);
    for cancel_at in [1, total / 2, total] {
        let mut s = seeded();
        let revision = s.model().revision();
        let history = s.model().history().len();
        let mut polls = 0;
        let result = s.search_open_captures(revision, 2, "new", 1, 100,
            options(DeskFindMode::Literal), || { polls += 1; polls == cancel_at });
        assert!(matches!(result, Err(error) if error.is_canceled()));
        assert_eq!(s.accepted_open_query(), Some(1));
        assert_eq!(s.accepted_query(), Some(1));
        assert_eq!(s.model().revision(), revision);
        assert_eq!(s.model().history().len(), history);
        assert!(s.clear_open_capture_query(revision, 1, || true).is_err());
        assert_eq!(s.accepted_open_query(), Some(1));
        activate(&mut s, 1, 0);
    }
}

#[test]
fn only_successful_checkpoint_restore_clears_both_queries_and_keeps_attempt_high_water() {
    let mut s = seeded();
    let checkpoint = s.model().checkpoint(s.model().revision(),
        ResourceAllocationId::new(90_001).unwrap(), || false).unwrap();
    let revision = s.model().revision();
    assert!(s.restore_checkpoint_bytes(revision, s.model().last_attempt() + 1,
        checkpoint.bytes(), || true).is_err());
    assert_eq!(s.accepted_open_query(), Some(1));
    assert_eq!(s.accepted_query(), Some(1));
    assert_eq!(s.model().revision(), revision);
    s.restore_checkpoint_bytes(revision, s.model().last_attempt() + 1,
        checkpoint.bytes(), || false).unwrap();
    assert_eq!(s.accepted_open_query(), None);
    assert_eq!(s.accepted_query(), None);
    let state = json(&s.state(|| false).unwrap());
    assert_eq!(state.get("last_capture_query_attempt").number(), 1);
    assert!(!state.get("capture_query_retains_sources").flag());
    assert!(matches!(s.search_open_captures(s.model().revision(), 1, "old", 8, 100,
        options(DeskFindMode::Literal), || false), Err(DeskSessionError::StaleQuery)));
    let restored = begin(&mut s, 2, "old", 8, 100, options(DeskFindMode::Literal));
    assert_eq!(restored.get("matches_seen").number(), 2);
    assert!(restored.get("search_complete").flag());
}

#[test]
fn large_json_witnesses_emit_complete_prefixes_and_continue_after_actual_rows() {
    let mut s = session();
    let needle = "\n".repeat(1024);
    let bytes = vec![b'\n'; 1024 + 4096 + 3];
    keep(&mut s, source(1, 1, "escaped/source", &bytes));
    let page = begin(&mut s, 1, &needle, 4096, bytes.len() as u64, options(DeskFindMode::Literal));
    assert_eq!(page.get("matches_seen").number(), 4100);
    let retained = page.get("retained_hits").number();
    assert!(retained > 0 && retained < 4096);
    assert_eq!(page.get("next_start_after").number(), retained);
    assert_eq!(page.get("hits").array().last().unwrap().get("scope_occurrence_id").number(), retained);
    let later = next(&mut s, 1, 2);
    assert_eq!(later.get("page_start_after").number(), retained);
    assert_eq!(later.get("matches_seen").number(), 4100);
    assert_eq!(later.get("hits").array()[0].get("scope_occurrence_id").number(), retained + 1);
    assert_eq!(bounds(&later.get("hits").array()[0]), (retained, retained + 1024));
    assert_eq!(s.accepted_open_query(), Some(2));
}
