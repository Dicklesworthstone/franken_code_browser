#![cfg(unix)]
#![forbid(unsafe_code)]

//! Real granted-root capture, progressive Regex, retained windows and reader
//! activation. Wire expectations use an independent JSON parser and original
//! byte encoders. These portable tests do not qualify native presentation.
mod support;
use support::{Json, parse};
use std::{fs, path::PathBuf, sync::atomic::{AtomicU64, Ordering}};
use fcb::ArenaOwnerId;
use fcb::search::regex::{RegexError, RegexOptions, RegexPattern, DEFAULT_REGEX_TRANSITIONS, scan_regex_capture};
use fcb_app::{EXIT_PARTIAL, host::{HostResponse,
    atlas_session::{AtlasSession, AtlasSessionOptions},
    atlas_search::{AtlasSearchError, AtlasSearchOptions, AtlasSearchPathKind,
        AtlasSearchScope, RetainedAtlasSearch, MAX_ATLAS_REGEX_TRANSITIONS}}};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("fcb-atlas-regex-{}-{stamp}-{}",
            std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir_all(root.join("src")).unwrap(); Self(root)
    }
    fn write(&self, path: &str, bytes: &[u8]) { fs::write(self.0.join(path), bytes).unwrap(); }
    fn open(&self) -> AtlasSession {
        AtlasSession::open(owner(9821), &self.0, AtlasSessionOptions::default(), || false).unwrap()
    }
}
fn owner(id: u64) -> ArenaOwnerId { ArenaOwnerId::new(id).unwrap() }
fn options(rows: usize) -> AtlasSearchOptions {
    AtlasSearchOptions { max_matches: rows, max_source_bytes: 4 * 1024 * 1024, ..AtlasSearchOptions::default() }
}
fn json(response: &HostResponse) -> Json { parse(response.as_str().as_bytes()).unwrap() }
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() }
fn encoded(text: &str, encoding: u8) -> Vec<u8> {
    match encoding {
        0 => text.as_bytes().to_vec(),
        1 => text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        2 => text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
        _ => unreachable!(),
    }
}
fn finish(search: &mut RetainedAtlasSearch, atlas: &AtlasSession, generation: u64) -> HostResponse {
    for _ in 0..5000 {
        let response = search.step(atlas, generation, || false).unwrap();
        if !search.progress(atlas, generation).unwrap().is_running() { return response; }
    }
    panic!("bounded repository query did not finish");
}

#[test]
fn variable_utf8_utf16_hits_replay_and_open_the_same_capture_after_live_replacement() {
    for encoding in 0..3 {
        let fixture = Fixture::new();
        let original = encoded("\u{feff}😀 id1\0 id22", encoding);
        fixture.write("src/a.rs", &original);
        fixture.write("src/b.rs", &encoded("\u{feff}id333", encoding));
        let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
        let pattern = r"id[0-9]+\0?";
        let begin = json(&search.begin_regex_scoped(&atlas, 1, pattern, AtlasSearchScope::all(),
            options(1), MAX_ATLAS_REGEX_TRANSITIONS, || false).unwrap());
        assert_eq!(begin.get("source_bytes_read").number(), 0);
        assert_eq!(begin.get("mode").text(), "decoded-text-regex");
        assert_eq!(begin.get("query_syntax").text(), "fcb-bounded-regex/1");
        assert_eq!(begin.get("worker_step_policy").text(), "one-complete-capture");
        assert_eq!(begin.get("max_verification_step_bytes").number(), 1024 * 1024);
        let first = json(&finish(&mut search, &atlas, 1));
        assert!(first.get("search_complete").flag()); assert!(first.get("match_count_complete").flag());
        assert!(first.get("count_all_matches").flag()); assert!(first.get("truncated").flag());
        assert_eq!(first.get("matches_seen").number(), 3);
        assert_eq!(first.get("matching_files").number(), 2);
        assert_eq!(first.get("retained_matching_files").number(), 1);
        assert_eq!(first.get("next_match_offset").number(), 1);
        let hit = &first.get("hits").array()[0];
        assert_eq!(hit.get("source_occurrence_id").number(), 1);
        assert_eq!(hit.get("matched_text").text(), "id1\0");
        assert_eq!(hit.get("original_hex").text(), hex(&encoded("id1\0", encoding)));
        assert_eq!(hit.get("original_range").get("start").number(), encoded("\u{feff}😀 ", encoding).len() as u64);
        let original_digest = hit.get("capture_sha256").text().to_owned();

        fixture.write("src/a.rs", b"new bytes without the previous matches");
        fixture.write("src/b.rs", b"changed independently");
        search.begin_live_result_window(&atlas, 2, 1, 1, 1, 2, || false).unwrap();
        let later = json(&finish(&mut search, &atlas, 2));
        assert_eq!(later.get("source_bytes_read").number(), 0);
        assert_eq!(later.get("read_calls").number(), 0);
        assert_eq!(later.get("matches_seen").number(), 3);
        assert_eq!(later.get("needle").text(), pattern);
        assert_eq!(later.get("hits").array().len(), 2);
        assert_eq!(later.get("hits").array()[0].get("hit_id").number(), 1);
        assert_eq!(later.get("hits").array()[0].get("source_occurrence_id").number(), 2);
        assert_eq!(later.get("hits").array()[0].get("matched_text").text(), "id22");
        assert_eq!(later.get("hits").array()[0].get("capture_sha256").text(), original_digest);
        assert_eq!(later.get("hits").array()[1].get("source_occurrence_id").number(), 1);
        assert_eq!(later.get("hits").array()[1].get("matched_text").text(), "id333");
        assert_eq!(later.get("next_match_offset"), &Json::Null);
        let (mut reader, linked) = search.open_reader(&atlas, owner(9822), 2, 1, || false).unwrap();
        assert_eq!(reader.capture().bytes(), original);
        assert!(!json(&linked).get("source_reopened").flag());
        let selected = json(&reader.search_regex_page(1, pattern, 1, 1, original.len() as u64, || false).unwrap());
        assert_eq!(selected.get("hits").array()[0].get("original_hex").text(), hex(&encoded("id22", encoding)));
        search.begin_live_result_window(&atlas, 3, 1, 2, 2, 1, || false).unwrap();
        let last = json(&finish(&mut search, &atlas, 3));
        assert_eq!(last.get("hits").array()[0].get("matched_text").text(), "id333");
        assert_eq!(last.get("hits").array()[0].get("source_occurrence_id").number(), 1);
        assert_eq!(last.get("window_verification_bytes").number(), encoded("\u{feff}id333", encoding).len() as u64);
        assert_eq!(last.get("source_bytes_read").number(), 0);
    }
}

#[test]
fn count_only_keeps_matching_file_counts_without_retaining_sources_or_rows() {
    let fixture = Fixture::new(); fixture.write("src/a.rs", b"id1 id22");
    fixture.write("src/b.rs", b"id333 id4"); fixture.write("src/c.rs", b"absent");
    let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
    search.begin_regex_scoped(&atlas, 1, r"id\d+", AtlasSearchScope::all(), options(0),
        MAX_ATLAS_REGEX_TRANSITIONS, || false).unwrap();
    let found = json(&finish(&mut search, &atlas, 1));
    assert!(found.get("search_complete").flag()); assert!(found.get("match_count_complete").flag());
    assert_eq!(found.get("matches_seen").number(), 4);
    assert_eq!(found.get("matching_files").number(), 2);
    assert_eq!(found.get("retained_matching_files").number(), 0);
    assert_eq!(found.get("retained_hits").number(), 0);
    assert_eq!(found.get("retained_source_bytes").number(), 0);
    assert_eq!(found.get("scanned_files").number(), 3);
    assert!(found.get("hits").array().is_empty());
    assert_eq!(search.begin_live_result_window(&atlas, 2, 1, 1, 1, 1, || false).err(),
        Some(AtlasSearchError::MissingQuery));
}

#[test]
fn invalid_patterns_case_and_witness_failures_preserve_the_accepted_generation() {
    let fixture = Fixture::new(); fixture.write("src/a.rs", format!("old {}", "x".repeat(20 * 1024)).as_bytes());
    let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
    search.search(&atlas, 1, "old", options(2), || false).unwrap();
    for (generation, pattern, expected) in [
        (2, "a*", AtlasSearchError::Regex(RegexError::NullablePattern)),
        (3, "(?=old)", AtlasSearchError::Regex(RegexError::UnsupportedSyntax)),
        (4, "[", AtlasSearchError::Regex(RegexError::Syntax)),
    ] {
        assert_eq!(search.begin_regex_scoped(&atlas, generation, pattern, AtlasSearchScope::all(),
            options(2), MAX_ATLAS_REGEX_TRANSITIONS, || false).err(), Some(expected));
        assert_eq!(search.accepted_generation(), Some(1));
        assert!(search.hit(&atlas, 1, 1).is_ok());
        assert_eq!(search.begin_regex_scoped(&atlas, generation, "old", AtlasSearchScope::all(),
            options(2), MAX_ATLAS_REGEX_TRANSITIONS, || false).err(), Some(AtlasSearchError::StaleQuery));
    }
    assert_eq!(search.begin_regex_scoped(&atlas, 5, "old", AtlasSearchScope::all().with_case_sensitive(false),
        options(2), MAX_ATLAS_REGEX_TRANSITIONS, || false).err(), Some(AtlasSearchError::RegexCaseUnsupported));
    search.begin_regex_scoped(&atlas, 6, "x+", AtlasSearchScope::all(), options(2),
        MAX_ATLAS_REGEX_TRANSITIONS, || false).unwrap();
    assert_eq!(search.step(&atlas, 6, || false).err(), Some(AtlasSearchError::RegexMatchLimit));
    assert_eq!(search.accepted_generation(), Some(1)); assert!(search.hit(&atlas, 1, 1).is_ok());
    search.begin_regex_scoped(&atlas, 7, "old", AtlasSearchScope::all(), options(2),
        MAX_ATLAS_REGEX_TRANSITIONS, || false).unwrap();
    assert_eq!(search.step(&atlas, 7, || true).err(), Some(AtlasSearchError::Canceled));
    assert_eq!(search.accepted_generation(), Some(1));
    assert!(search.hit(&atlas, 1, 1).is_ok());
    assert_eq!(search.begin_regex_scoped(&atlas, 8, "old", AtlasSearchScope::all(), options(2),
        MAX_ATLAS_REGEX_TRANSITIONS + 1, || false).err(), Some(AtlasSearchError::InvalidLimits));
}

#[test]
fn incomplete_text_and_source_limits_never_become_complete_zero_matches() {
    let fixture = Fixture::new(); fixture.write("src/a.rs", b"id1\xff"); fixture.write("src/b.rs", b"id2");
    let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
    search.begin_regex_scoped(&atlas, 1, r"id\d+", AtlasSearchScope::all(), options(8),
        MAX_ATLAS_REGEX_TRANSITIONS, || false).unwrap();
    let response = finish(&mut search, &atlas, 1); assert_eq!(response.exit_code(), EXIT_PARTIAL);
    let found = json(&response);
    assert!(!found.get("search_complete").flag()); assert!(!found.get("match_count_complete").flag());
    assert_eq!(found.get("matches_seen").number(), 1);
    assert_eq!(found.get("matching_files").number(), 1);
    assert_eq!(found.get("unavailable_files").number(), 1);
    assert_eq!(found.get("diagnostics").array()[0].get("reason").text(), "unsupported-text");
    let small = AtlasSearchOptions { max_file_bytes: 2, ..options(8) };
    search.begin_regex_scoped(&atlas, 2, r"id\d+", AtlasSearchScope::all(), small,
        MAX_ATLAS_REGEX_TRANSITIONS, || false).unwrap();
    let found = json(&finish(&mut search, &atlas, 2));
    assert_eq!(found.get("source_bytes_read").number(), 0);
    assert_eq!(found.get("unavailable_files").number(), 2);
    assert!(!found.get("match_count_complete").flag());
    search.begin_regex_scoped(&atlas, 3, r"id\d+", AtlasSearchScope::all(), options(8), 0, || false).unwrap();
    let found = json(&finish(&mut search, &atlas, 3));
    assert_eq!(found.get("stop_reason").text(), "verification-work-limit");
    assert!(found.get("work_limited").flag());
    assert_eq!(found.get("source_bytes_read").number(), 0);
    assert_eq!(found.get("pending_files").number(), 2);
    assert_eq!(found.get("matches_seen").number(), 0);
    assert!(!found.get("match_count_complete").flag());
}

#[test]
fn transition_allowance_is_shared_across_members_and_partial_members_publish_no_hits() {
    let fixture = Fixture::new(); fixture.write("src/a.rs", b"id1"); fixture.write("src/b.rs", b"id1");
    let compiled = RegexPattern::compile(r"id\d+").unwrap();
    let one = scan_regex_capture(b"id1", &compiled, RegexOptions::default(), || false).unwrap();
    assert!(one.is_complete()); assert!(one.transitions > 1);
    let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
    for (generation, extra) in [(1, 0), (2, 1)] {
        search.begin_regex_scoped(&atlas, generation, r"id\d+", AtlasSearchScope::all(),
            options(8), one.transitions + extra, || false).unwrap();
        let found = json(&finish(&mut search, &atlas, generation));
        assert_eq!(found.get("matches_seen").number(), 1);
        assert_eq!(found.get("hits").array().len(), 1);
        assert_eq!(found.get("matching_files").number(), 1);
        assert_eq!(found.get("stop_reason").text(), "verification-work-limit");
        assert!(!found.get("match_count_complete").flag());
        assert!(found.get("transitions").number() <= one.transitions + extra);
        assert_eq!(found.get("pending_files").number(), 1 - extra);
        assert_eq!(found.get("unavailable_files").number(), extra);
    }
}

#[test]
fn a_member_work_limit_does_not_spend_the_remaining_collection_allowance_or_hide_later_files() {
    let fixture = Fixture::new(); let pattern = "a".repeat(100);
    fixture.write("src/a.rs", &vec![b'a'; 1024 * 1024]);
    fixture.write("src/b.rs", pattern.as_bytes());
    let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
    search.begin_regex_scoped(&atlas, 1, &pattern, AtlasSearchScope::all(), options(2),
        2 * DEFAULT_REGEX_TRANSITIONS, || false).unwrap();
    let found = json(&finish(&mut search, &atlas, 1));
    assert_eq!(found.get("max_member_transitions").number(), DEFAULT_REGEX_TRANSITIONS);
    assert_eq!(found.get("stop_reason").text(), "all-files-examined");
    assert_eq!(found.get("pending_files").number(), 0);
    assert_eq!(found.get("unavailable_files").number(), 1);
    assert_eq!(found.get("matches_seen").number(), 1);
    assert_eq!(found.get("matching_files").number(), 1);
    assert!(found.get("work_limited").flag()); assert!(!found.get("match_count_complete").flag());
    assert!(found.get("transitions").number() < 2 * DEFAULT_REGEX_TRANSITIONS);
    let (mut reader, _) = search.open_reader(&atlas, owner(9823), 1, 1, || false).unwrap();
    let replay = json(&reader.search_regex_page(1, &pattern, 0, 1, 1024, || false).unwrap());
    assert_eq!(replay.get("matches_seen").number(), 1);
    assert_eq!(replay.get("hits").array()[0].get("matched_text").text(), pattern);
}

#[test]
fn scoped_membership_precedes_quotas_and_anchors_use_the_whole_capture() {
    let fixture = Fixture::new(); fixture.write("outside.rs", &vec![b'x'; 1024 * 1024]);
    fixture.write("src/a.rs", b"id1\n"); fixture.write("src/b.rs", b"id22");
    let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
    for (generation, path, expected) in [(1, "src/a.rs", 0), (2, "src/b.rs", 1)] {
        let scope = AtlasSearchScope::all().with_path(AtlasSearchPathKind::File, path).unwrap();
        let limited = AtlasSearchOptions { max_files: 1, max_source_bytes: 4, ..options(2) };
        search.begin_regex_scoped(&atlas, generation, r"^id[0-9]+$", scope, limited,
            MAX_ATLAS_REGEX_TRANSITIONS, || false).unwrap();
        let found = json(&finish(&mut search, &atlas, generation));
        assert!(found.get("search_complete").flag());
        assert_eq!(found.get("eligible_files").number(), 1);
        assert_eq!(found.get("excluded_files").number(), 2);
        assert_eq!(found.get("source_bytes_read").number(), 4);
        assert_eq!(found.get("matches_seen").number(), expected);
    }
}

#[test]
fn unbounded_decoded_utf16_expansion_remains_an_unavailable_member() {
    let fixture = Fixture::new();
    fixture.write("src/a.rs", &encoded(&format!("\u{feff}{}", "中".repeat(400_000)), 1));
    let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
    search.begin_regex_scoped(&atlas, 1, "中+", AtlasSearchScope::all(), options(1),
        MAX_ATLAS_REGEX_TRANSITIONS, || false).unwrap();
    let found = json(&finish(&mut search, &atlas, 1));
    assert_eq!(found.get("matches_seen").number(), 0);
    assert_eq!(found.get("unavailable_files").number(), 1);
    assert_eq!(found.get("diagnostics").array()[0].get("reason").text(), "decoded-limit");
    assert!(!found.get("search_complete").flag());
}

#[test]
fn large_escaped_witness_pages_shrink_without_losing_rows_or_emitting_partial_json() {
    let fixture = Fixture::new();
    let mut bytes = Vec::new();
    for _ in 0..60 { bytes.extend_from_slice(&vec![0; 16 * 1024]); bytes.push(b'\n'); }
    fixture.write("src/a.rs", &bytes); fixture.write("src/b.rs", &bytes);
    let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
    search.begin_regex_scoped(&atlas, 1, r"\0+", AtlasSearchScope::all(), options(120),
        MAX_ATLAS_REGEX_TRANSITIONS, || false).unwrap();
    let done = finish(&mut search, &atlas, 1);
    assert_eq!(json(&done).get("matches_seen").number(), 120);
    drop(done);
    let mut offset = 0; let mut ids = Vec::new(); let mut shrank = false;
    loop {
        let response = search.page(&atlas, 1, offset, 128, || false).unwrap();
        assert!(response.as_str().len() <= fcb_app::output::MAX_RESPONSE_BYTES);
        let page = json(&response); let rows = page.get("hits").array();
        assert!(!rows.is_empty());
        shrank |= rows.len() < (120 - offset).min(128);
        for row in rows {
            ids.push(row.get("hit_id").number());
            assert_eq!(row.get("matched_text").text(), "\0".repeat(16 * 1024));
            assert_eq!(row.get("original_hex").text(), "00".repeat(16 * 1024));
        }
        offset += rows.len();
        match page.get("next_offset") {
            Json::Null => break,
            next => assert_eq!(next.number(), offset as u64),
        }
    }
    assert!(shrank); assert_eq!(offset, 120);
    assert_eq!(ids, (1..=120).collect::<Vec<_>>());
}


#[test]
fn finite_large_captures_replay_late_windows_and_open_original_bytes_after_replacement() {
    let fixture = Fixture::new();
    let mut original = vec![b'x'; 2 * 1024 * 1024];
    let late = original.len() - 8;
    original[17..25].copy_from_slice(b"needle12");
    original[late..].copy_from_slice(b"needle34");
    fixture.write("src/a.rs", &original);
    fixture.write("src/b.rs", b"needle56");
    let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
    let large = AtlasSearchOptions { max_file_bytes: 32 * 1024 * 1024, ..options(1) };
    let admitted = json(&search.begin_regex_scoped(&atlas, 1, r"needle\d{2}",
        AtlasSearchScope::all(), large, MAX_ATLAS_REGEX_TRANSITIONS, || false).unwrap());
    assert_eq!(admitted.get("matcher_strategy").text(), "streamed-complete-capture");
    assert_eq!(admitted.get("max_match_scalars").number(), 8);
    assert_eq!(admitted.get("max_regex_source_bytes").number(), 32 * 1024 * 1024);
    assert_eq!(admitted.get("max_verification_step_bytes").number(), 32 * 1024 * 1024);
    let first = json(&finish(&mut search, &atlas, 1));
    assert!(first.get("search_complete").flag());
    assert!(first.get("match_count_complete").flag());
    assert_eq!(first.get("matches_seen").number(), 3);
    assert_eq!(first.get("matching_files").number(), 2);
    assert_eq!(first.get("retained_hits").number(), 1);
    assert_eq!(first.get("source_bytes_read").number(), original.len() as u64 + 8);
    assert_eq!(first.get("scanned_input_bytes").number(), original.len() as u64 + 8);
    let digest = first.get("hits").array()[0].get("capture_sha256").text().to_owned();

    fixture.write("src/a.rs", b"replaced live source");
    fixture.write("src/b.rs", b"also replaced");
    search.begin_live_result_window(&atlas, 2, 1, 1, 1, 2, || false).unwrap();
    let replay = json(&finish(&mut search, &atlas, 2));
    assert_eq!(replay.get("matches_seen").number(), 3);
    assert_eq!(replay.get("source_bytes_read").number(), 0);
    assert_eq!(replay.get("read_calls").number(), 0);
    assert_eq!(replay.get("hits").array().len(), 2);
    let hit = &replay.get("hits").array()[0];
    assert_eq!(hit.get("source_occurrence_id").number(), 2);
    assert_eq!(hit.get("original_range").get("start").number(), late as u64);
    assert_eq!(hit.get("matched_text").text(), "needle34");
    assert_eq!(hit.get("original_hex").text(), hex(b"needle34"));
    assert_eq!(hit.get("capture_sha256").text(), digest);
    assert_eq!(replay.get("hits").array()[1].get("matched_text").text(), "needle56");
    let (mut reader, linked) = search.open_reader(&atlas, owner(9844), 2, 1, || false).unwrap();
    assert!(!json(&linked).get("source_reopened").flag());
    assert_eq!(reader.capture().bytes(), original);
    let selected = json(&reader.search_regex_page(1, r"needle\d{2}", 1, 1,
        original.len() as u64, || false).unwrap());
    assert_eq!(selected.get("matches_seen").number(), 2);
    assert_eq!(selected.get("hits").array()[0].get("original_range").get("start").number(), late as u64);
    assert_eq!(selected.get("hits").array()[0].get("original_hex").text(), hex(b"needle34"));
}

#[test]
fn finite_expanded_utf16_members_count_and_map_beyond_the_old_decoded_limit() {
    for encoding in [1, 2] {
        let prefix = format!("\u{feff}{}", "界".repeat(400_000));
        let bytes = encoded(&format!("{prefix}needle42"), encoding);
        assert!(bytes.len() < 1024 * 1024);
        let fixture = Fixture::new(); fixture.write("src/a.rs", &bytes);
        let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
        search.begin_regex_scoped(&atlas, 1, r"needle\d{2}", AtlasSearchScope::all(),
            options(1), MAX_ATLAS_REGEX_TRANSITIONS, || false).unwrap();
        let found = json(&finish(&mut search, &atlas, 1));
        assert!(found.get("search_complete").flag());
        assert_eq!(found.get("unavailable_files").number(), 0);
        assert_eq!(found.get("matches_seen").number(), 1);
        assert_eq!(found.get("scanned_input_bytes").number(), bytes.len() as u64);
        let hit = &found.get("hits").array()[0];
        assert_eq!(hit.get("original_range").get("start").number(), encoded(&prefix, encoding).len() as u64);
        assert_eq!(hit.get("original_hex").text(), hex(&encoded("needle42", encoding)));
    }
}

#[test]
fn unbounded_queries_refuse_large_members_before_io_even_when_the_caller_allows_them() {
    let fixture = Fixture::new();
    fixture.write("src/a.rs", &vec![b'x'; 2 * 1024 * 1024]);
    fixture.write("src/b.rs", b"needle42");
    let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
    let large = AtlasSearchOptions { max_file_bytes: 32 * 1024 * 1024, ..options(8) };
    search.begin_regex_scoped(&atlas, 1, r"needle\d+", AtlasSearchScope::all(),
        large, MAX_ATLAS_REGEX_TRANSITIONS, || false).unwrap();
    let found = json(&finish(&mut search, &atlas, 1));
    assert_eq!(found.get("matcher_strategy").text(), "bounded-complete-capture");
    assert_eq!(found.get("max_match_scalars"), &Json::Null);
    assert_eq!(found.get("max_regex_source_bytes").number(), 1024 * 1024);
    assert_eq!(found.get("unavailable_files").number(), 1);
    assert_eq!(found.get("diagnostics").array()[0].get("reason").text(), "FILE_BYTE_LIMIT");
    assert_eq!(found.get("source_limited_files").number(), 1);
    assert_eq!(found.get("source_bytes_read").number(), 8);
    assert_eq!(found.get("scanned_input_bytes").number(), 8);
    assert_eq!(found.get("matches_seen").number(), 1);
    assert!(!found.get("search_complete").flag());
}

#[test]
fn finite_count_only_scopes_precede_large_capture_file_and_source_quotas() {
    let fixture = Fixture::new();
    fixture.write("outside.rs", &vec![b'x'; 3 * 1024 * 1024]);
    let mut bytes = vec![b'x'; 2 * 1024 * 1024];
    bytes[0..8].copy_from_slice(b"needle12");
    let late = bytes.len() - 8; bytes[late..].copy_from_slice(b"needle34");
    fixture.write("src/a.rs", &bytes);
    let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
    let scope = AtlasSearchScope::all().with_path(AtlasSearchPathKind::File, "src/a.rs").unwrap();
    let limits = AtlasSearchOptions { max_matches: 0, max_files: 1,
        max_file_bytes: 32 * 1024 * 1024, max_source_bytes: bytes.len() };
    search.begin_regex_scoped(&atlas, 1, r"needle\d{2}", scope.clone(), limits,
        MAX_ATLAS_REGEX_TRANSITIONS, || false).unwrap();
    let counted = json(&finish(&mut search, &atlas, 1));
    assert!(counted.get("match_count_complete").flag());
    assert_eq!(counted.get("eligible_files").number(), 1);
    assert_eq!(counted.get("excluded_files").number(), 1);
    assert_eq!(counted.get("matches_seen").number(), 2);
    assert_eq!(counted.get("matching_files").number(), 1);
    assert_eq!(counted.get("retained_source_bytes").number(), 0);
    assert_eq!(counted.get("retained_hits").number(), 0);
    assert_eq!(counted.get("source_bytes_read").number(), bytes.len() as u64);

    search.begin_regex_scoped(&atlas, 2, r"needle\d{2}", scope, limits, 0, || false).unwrap();
    let no_work = json(&finish(&mut search, &atlas, 2));
    assert_eq!(no_work.get("source_bytes_read").number(), 0);
    assert_eq!(no_work.get("pending_files").number(), 1);
    assert_eq!(no_work.get("matches_seen").number(), 0);
    assert!(!no_work.get("match_count_complete").flag());
}
