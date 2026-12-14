#![cfg(unix)]
#![forbid(unsafe_code)]

//! Real capture-index Regex paths, with independent wire parsing and explicit
//! source witnesses. Code-first fcb-jvb.2; executable qualification is pending.
mod support;
use support::{Json, parse};
use std::{fs, path::PathBuf, sync::atomic::{AtomicU64, Ordering}};
use fcb::ArenaOwnerId;
use fcb::search::regex::{RegexError, RegexOptions, RegexPattern, DEFAULT_REGEX_TRANSITIONS,
    scan_regex_capture};
use fcb_app::host::{HostResponse, atlas_session::{AtlasSession, AtlasSessionOptions},
    atlas_search::{AtlasIndexOptions, AtlasSearchError, AtlasSearchPathKind, AtlasSearchScope,
        RetainedAtlasSearch, MAX_ATLAS_REGEX_TRANSITIONS}};

struct Fixture(PathBuf);
impl Fixture {
    fn new(files: &[(&str, &[u8])]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let root = std::env::temp_dir().join(format!("fcb-indexed-regex-{}-{}-{}",
            std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                .unwrap().as_nanos(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir_all(&root).unwrap();
        for (name, bytes) in files {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
        Self(root)
    }
    fn open(&self) -> AtlasSession {
        AtlasSession::open(owner(9851), &self.0, AtlasSessionOptions::default(), || false).unwrap()
    }
}
fn owner(value: u64) -> ArenaOwnerId { ArenaOwnerId::new(value).unwrap() }
fn options(grams: usize) -> AtlasIndexOptions {
    AtlasIndexOptions { max_files: 100, max_file_bytes: 1024 * 1024,
        max_source_bytes: 4 * 1024 * 1024, max_index_grams: grams }
}
fn json(response: &HostResponse) -> Json { parse(response.as_str().as_bytes()).unwrap() }
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }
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
        let progress = search.progress(atlas, generation).unwrap();
        assert!(progress.last_step_files <= 1);
        assert_eq!((progress.source_bytes_read, progress.read_calls,
            progress.last_step_source_bytes, progress.last_step_read_calls), (0, 0, 0, 0));
        if !progress.is_running() { return response; }
    }
    panic!("bounded captured Regex query did not finish");
}
fn begin(search: &mut RetainedAtlasSearch, atlas: &AtlasSession, generation: u64,
    pattern: &str, offset: u64, rows: usize) -> HostResponse {
    search.begin_indexed_regex_scoped(atlas, generation, 1, pattern, AtlasSearchScope::all(),
        offset, rows, 4 * 1024 * 1024, MAX_ATLAS_REGEX_TRANSITIONS, || false).unwrap()
}

#[test]
fn regex_windows_use_original_utf8_utf16_captures_without_literal_prefilter_exclusions() {
    // The pattern spelling itself is absent from every source. Sending it to
    // literal trigrams would return a false negative on the indexed variant.
    for grams in [0, 4096] {
        for encoding in 0..3 {
            let a = encoded("\u{feff}😀 id1\0 id22", encoding);
            let b = encoded("\u{feff}id333", encoding);
            let fixture = Fixture::new(&[("src/a.rs", &a), ("src/b.rs", &b), ("src/c.rs", b"absent")]);
            let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
            search.prepare_index(&atlas, 1, options(grams), || false).unwrap();
            fs::write(fixture.0.join("src/a.rs"), b"replacement live file").unwrap();
            fs::write(fixture.0.join("src/b.rs"), b"another replacement").unwrap();
            let pattern = r"id[0-9]+\0?";
            let admitted = json(&begin(&mut search, &atlas, 2, pattern, 0, 1));
            assert_eq!(admitted.get("command").text(), "begin-indexed-regex");
            assert_eq!(admitted.get("search_strategy").text(), "retained-capture-regex");
            assert_eq!(admitted.get("index_generation").number(), 1);
            assert_eq!(admitted.get("mode").text(), "decoded-text-regex");
            assert_eq!(admitted.get("query_syntax").text(), "fcb-bounded-regex/1");
            assert_eq!(admitted.get("worker_step_policy").text(), "one-complete-capture");
            assert_eq!(admitted.get("max_verification_step_bytes").number(), 1024 * 1024);
            assert_eq!(admitted.get("verification_source_bytes").number(), 0);
            let first = json(&finish(&mut search, &atlas, 2));
            assert!(first.get("search_complete").flag()); assert!(first.get("match_count_complete").flag());
            assert!(first.get("count_all_matches").flag()); assert!(first.get("truncated").flag());
            assert_eq!(first.get("matches_seen").number(), 3);
            assert_eq!(first.get("matching_files").number(), 2);
            assert_eq!(first.get("retained_matching_files").number(), 1);
            assert_eq!(first.get("next_match_offset").number(), 1);
            assert_eq!(first.get("skipped_by_index").number(), 0);
            for field in ["verified_files", "fallback_files", "scanned_files"] {
                assert_eq!(first.get(field).number(), 3);
            }
            let first_hit = &first.get("hits").array()[0];
            assert_eq!(first_hit.get("source_revision").number(), 1);
            assert_eq!(first_hit.get("source_occurrence_id").number(), 1);
            assert_eq!(first_hit.get("matched_text").text(), "id1\0");
            assert_eq!(first_hit.get("original_hex").text(), hex(&encoded("id1\0", encoding)));
            assert_eq!(first_hit.get("original_range").get("start").number(),
                encoded("\u{feff}😀 ", encoding).len() as u64);
            let digest = first_hit.get("capture_sha256").text().to_owned();
            begin(&mut search, &atlas, 3, pattern, 1, 2);
            let later = json(&finish(&mut search, &atlas, 3));
            assert_eq!(later.get("matches_seen").number(), 3);
            assert_eq!(later.get("skipped_matches").number(), 1);
            assert_eq!(later.get("hits").array().len(), 2);
            let hit = &later.get("hits").array()[0];
            assert_eq!(hit.get("source_occurrence_id").number(), 2);
            assert_eq!(hit.get("matched_text").text(), "id22");
            assert_eq!(hit.get("capture_sha256").text(), digest);
            assert_eq!(later.get("hits").array()[1].get("source_occurrence_id").number(), 1);
            assert_eq!(later.get("hits").array()[1].get("matched_text").text(), "id333");
            assert_eq!(later.get("next_match_offset"), &Json::Null);
            search.clear_index(&atlas, 4, || false).unwrap();
            let (mut reader, receipt) = search.open_reader(&atlas, owner(9852), 3, 1, || false).unwrap();
            assert_eq!(reader.capture().bytes(), a);
            assert!(!json(&receipt).get("source_reopened").flag());
            let reselected = json(&reader.search_regex_page(1, pattern, 1, 1, a.len() as u64, || false).unwrap());
            assert_eq!(reselected.get("hits").array()[0].get("original_hex").text(), hex(&encoded("id22", encoding)));
        }
    }
}

#[test]
fn count_only_and_full_width_offsets_preserve_exhaustive_counts_without_source_pins() {
    let fixture = Fixture::new(&[("a.rs", b"id1 id22"), ("b.rs", b"id333 id4"), ("c.rs", b"absent")]);
    let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
    search.prepare_index(&atlas, 1, options(0), || false).unwrap();
    for (generation, offset, rows) in [(2, 0, 0), (3, u64::MAX, 2)] {
        begin(&mut search, &atlas, generation, r"id\d+", offset, rows);
        let found = json(&finish(&mut search, &atlas, generation));
        assert!(found.get("search_complete").flag()); assert!(found.get("match_count_complete").flag());
        assert_eq!(found.get("matches_seen").number(), 4);
        assert_eq!(found.get("matching_files").number(), 2);
        assert_eq!(found.get("result_offset").number(), offset);
        assert_eq!(found.get("skipped_matches").number(), offset.min(4));
        assert_eq!(found.get("retained_hits").number(), 0);
        assert_eq!(found.get("retained_source_bytes").number(), 0);
        assert_eq!(found.get("retained_matching_files").number(), 0);
        assert_eq!(found.get("has_more_matches").flag(), offset == 0);
        assert_eq!(found.get("next_match_offset"), &Json::Null);
    }
}

#[test]
fn scope_is_applied_before_regex_byte_and_work_budgets() {
    let fixture = Fixture::new(&[("outside.rs", b"id999 id88 id77"),
        ("src/a.rs", b"id1\n"), ("src/b.rs", b"id22"), ("src/skip.txt", b"id333")]);
    let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
    search.prepare_index(&atlas, 1, options(4096), || false).unwrap();
    for (generation, path, expected) in [(2, "src/a.rs", 0), (3, "src/b.rs", 1)] {
        let scope = AtlasSearchScope::from_csv(Some("rs"), None).unwrap()
            .with_path(AtlasSearchPathKind::File, path).unwrap();
        search.begin_indexed_regex_scoped(&atlas, generation, 1, r"^id[0-9]+$", scope,
            0, 1, 4, MAX_ATLAS_REGEX_TRANSITIONS, || false).unwrap();
        let found = json(&finish(&mut search, &atlas, generation));
        assert!(found.get("search_complete").flag());
        assert_eq!(found.get("eligible_files").number(), 1);
        assert_eq!(found.get("excluded_files").number(), 3);
        assert_eq!(found.get("matches_seen").number(), expected);
        assert_eq!(found.get("verification_source_bytes").number(), 4);
    }
    let scope = AtlasSearchScope::from_csv(Some("rs"), None).unwrap()
        .with_path(AtlasSearchPathKind::Directory, "src").unwrap();
    search.begin_indexed_regex_scoped(&atlas, 4, 1, r"id\d+", scope,
        0, 1, 8, MAX_ATLAS_REGEX_TRANSITIONS, || false).unwrap();
    let found = json(&finish(&mut search, &atlas, 4));
    assert_eq!(found.get("eligible_files").number(), 2);
    assert_eq!(found.get("matches_seen").number(), 2);
    assert_eq!(found.get("retained_hits").number(), 1);
    assert!(found.get("search_complete").flag());
}

#[test]
fn missing_capture_scope_never_becomes_a_complete_negative_search() {
    let fixture = Fixture::new(&[("outside.rs", b"id999"), ("src/a.rs", b"id1")]);
    let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
    let scope = || AtlasSearchScope::all().with_path(AtlasSearchPathKind::Directory, "src").unwrap();
    search.prepare_index_scoped(&atlas, 1, scope(), options(0), || false).unwrap();
    begin(&mut search, &atlas, 2, r"id\d+", 0, 3);
    let broad = json(&finish(&mut search, &atlas, 2));
    assert_eq!(broad.get("stop_reason").text(), "capture-scope");
    assert_eq!(broad.get("pending_files").number(), 1);
    assert_eq!(broad.get("matches_seen").number(), 1);
    assert!(!broad.get("search_complete").flag()); assert!(!broad.get("match_count_complete").flag());
    search.begin_indexed_regex_scoped(&atlas, 3, 1, r"id\d+", scope(),
        0, 3, 3, MAX_ATLAS_REGEX_TRANSITIONS, || false).unwrap();
    let narrow = json(&finish(&mut search, &atlas, 3));
    assert_eq!(narrow.get("pending_files").number(), 0);
    assert_eq!(narrow.get("matches_seen").number(), 1);
    assert!(narrow.get("search_complete").flag());
}

#[test]
fn incomplete_index_membership_and_failed_captures_keep_their_coverage_gaps() {
    let fixture = Fixture::new(&[("a.rs", b"id1"), ("b.rs", b"id22")]);
    let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
    let mut limits = options(0); limits.max_files = 1;
    search.prepare_index(&atlas, 1, limits, || false).unwrap();
    begin(&mut search, &atlas, 2, r"id\d+", 0, 5);
    let partial = json(&finish(&mut search, &atlas, 2));
    assert_eq!(partial.get("pending_files").number(), 1);
    assert_eq!(partial.get("stop_reason").text(), "file-limit");
    assert!(!partial.get("search_complete").flag());
    limits.max_files = 100; limits.max_file_bytes = 3;
    search.prepare_index(&atlas, 3, limits, || false).unwrap();
    search.begin_indexed_regex_scoped(&atlas, 4, 3, r"id\d+", AtlasSearchScope::all(),
        0, 5, 20, MAX_ATLAS_REGEX_TRANSITIONS, || false).unwrap();
    let missing = json(&finish(&mut search, &atlas, 4));
    assert_eq!(missing.get("pending_files").number(), 0);
    assert_eq!(missing.get("scoped_capture_unavailable_files").number(), 1);
    assert_eq!(missing.get("unavailable_files").number(), 1);
    assert_eq!(missing.get("matches_seen").number(), 1);
    assert!(!missing.get("search_complete").flag());
}

#[test]
fn byte_budget_leaves_whole_next_member_pending_without_fabricating_end_of_input() {
    let fixture = Fixture::new(&[("a.rs", b"id1"), ("b.rs", b"id22")]);
    let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
    search.prepare_index(&atlas, 1, options(4096), || false).unwrap();
    search.begin_indexed_regex_scoped(&atlas, 2, 1, r"^id[0-9]+$", AtlasSearchScope::all(),
        0, 10, 6, MAX_ATLAS_REGEX_TRANSITIONS, || false).unwrap();
    let limited = json(&finish(&mut search, &atlas, 2));
    assert_eq!(limited.get("stop_reason").text(), "verification-byte-limit");
    assert_eq!(limited.get("verification_source_bytes").number(), 3);
    assert_eq!(limited.get("scanned_input_bytes").number(), 3);
    assert_eq!(limited.get("matches_seen").number(), 1);
    assert_eq!(limited.get("pending_files").number(), 1);
    assert_eq!(limited.get("unavailable_files").number(), 0);
    assert!(!limited.get("search_complete").flag());
    search.begin_indexed_regex_scoped(&atlas, 3, 1, r"^id[0-9]+$", AtlasSearchScope::all(),
        0, 10, 7, MAX_ATLAS_REGEX_TRANSITIONS, || false).unwrap();
    let complete = json(&finish(&mut search, &atlas, 3));
    assert_eq!(complete.get("matches_seen").number(), 2);
    assert!(complete.get("search_complete").flag());
}

#[test]
fn aggregate_transition_budget_discards_only_incomplete_member_matches() {
    let fixture = Fixture::new(&[("a.rs", b"id1"), ("b.rs", b"id22")]);
    let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
    search.prepare_index(&atlas, 1, options(0), || false).unwrap();
    let compiled = RegexPattern::compile(r"id\d+").unwrap();
    let first = scan_regex_capture(b"id1", &compiled, RegexOptions::default(), || false).unwrap();
    assert_eq!(first.matches_seen, 1);
    for extra in [0, 1] {
        let generation = 2 + extra;
        search.begin_indexed_regex_scoped(&atlas, generation, 1, r"id\d+", AtlasSearchScope::all(),
            0, 10, 7, first.transitions + extra, || false).unwrap();
        let limited = json(&finish(&mut search, &atlas, generation));
        assert_eq!(limited.get("stop_reason").text(), "verification-work-limit");
        assert_eq!(limited.get("matches_seen").number(), 1);
        assert_eq!(limited.get("pending_files").number(), 1 - extra);
        assert_eq!(limited.get("unavailable_files").number(), extra);
        assert!(limited.get("transitions").number() <= first.transitions + extra);
        assert!(limited.get("work_limited").flag());
        assert!(!limited.get("match_count_complete").flag());
    }
}

#[test]
fn per_member_work_limit_still_visits_later_captured_files() {
    let pattern = "a".repeat(100);
    let large = vec![b'a'; 1024 * 1024];
    let fixture = Fixture::new(&[("a.rs", &large), ("b.rs", pattern.as_bytes())]);
    let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
    search.prepare_index(&atlas, 1, options(0), || false).unwrap();
    search.begin_indexed_regex_scoped(&atlas, 2, 1, &pattern, AtlasSearchScope::all(),
        0, 2, 2 * 1024 * 1024, 2 * DEFAULT_REGEX_TRANSITIONS, || false).unwrap();
    let found = json(&finish(&mut search, &atlas, 2));
    assert_eq!(found.get("max_member_transitions").number(), DEFAULT_REGEX_TRANSITIONS);
    assert_eq!(found.get("stop_reason").text(), "all-files-examined");
    assert_eq!(found.get("pending_files").number(), 0);
    assert_eq!(found.get("unavailable_files").number(), 1);
    assert_eq!(found.get("matches_seen").number(), 1);
    assert_eq!(found.get("fallback_files").number(), 2);
    assert!(found.get("work_limited").flag()); assert!(!found.get("search_complete").flag());
    let (mut reader, _) = search.open_reader(&atlas, owner(9853), 2, 1, || false).unwrap();
    let replay = json(&reader.search_regex_page(1, &pattern, 0, 1, 1024, || false).unwrap());
    assert_eq!(replay.get("hits").array()[0].get("matched_text").text(), pattern);
}

#[test]
fn invalid_encoding_and_decoded_expansion_are_explicit_unavailable_members() {
    let expansion = encoded(&format!("\u{feff}{}", "中".repeat(400_000)), 1);
    let fixture = Fixture::new(&[("a.rs", &[0xff, 0x00, 0xfe]), ("b.rs", &expansion), ("c.rs", b"id1")]);
    let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
    search.prepare_index(&atlas, 1, options(0), || false).unwrap();
    begin(&mut search, &atlas, 2, r"id\d+", 0, 4);
    let found = json(&finish(&mut search, &atlas, 2));
    assert_eq!(found.get("matches_seen").number(), 1);
    assert_eq!(found.get("unavailable_files").number(), 2);
    assert_eq!(found.get("pending_files").number(), 0);
    let reasons: Vec<_> = found.get("diagnostics").array().iter()
        .map(|row| row.get("reason").text()).collect();
    assert!(reasons.contains(&"unsupported-text")); assert!(reasons.contains(&"decoded-limit"));
    assert!(!found.get("search_complete").flag());
    assert!(found.get("scanned_input_bytes").number() <= found.get("verification_source_bytes").number());
}

#[test]
fn invalid_attempts_and_cancellation_preserve_accepted_hits_and_index() {
    let fixture = Fixture::new(&[("a.rs", b"id1 id22")]);
    let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
    search.prepare_index(&atlas, 1, options(0), || false).unwrap();
    begin(&mut search, &atlas, 2, r"id\d+", 0, 1); finish(&mut search, &atlas, 2);
    let old_hit = search.hit(&atlas, 2, 1).unwrap();
    for (generation, pattern, expected) in [
        (3, "a*", AtlasSearchError::Regex(RegexError::NullablePattern)),
        (4, "(?=id)", AtlasSearchError::Regex(RegexError::UnsupportedSyntax)),
        (5, "[", AtlasSearchError::Regex(RegexError::Syntax)),
    ] {
        assert_eq!(search.begin_indexed_regex_scoped(&atlas, generation, 1, pattern,
            AtlasSearchScope::all(), 0, 1, 100, MAX_ATLAS_REGEX_TRANSITIONS, || false).err(), Some(expected));
        assert_eq!(search.hit(&atlas, 2, 1).unwrap(), old_hit);
        assert_eq!(search.index_generation(), Some(1));
    }
    assert_eq!(search.begin_indexed_regex_scoped(&atlas, 6, 1, "id", AtlasSearchScope::all().with_case_sensitive(false),
        0, 1, 100, MAX_ATLAS_REGEX_TRANSITIONS, || false).err(), Some(AtlasSearchError::RegexCaseUnsupported));
    assert_eq!(search.begin_indexed_regex_scoped(&atlas, 7, 99, "id", AtlasSearchScope::all(),
        0, 1, 100, MAX_ATLAS_REGEX_TRANSITIONS, || false).err(), Some(AtlasSearchError::StaleIndex));
    assert_eq!(search.begin_indexed_regex_scoped(&atlas, 8, 1, "id", AtlasSearchScope::all(),
        0, 4097, 100, MAX_ATLAS_REGEX_TRANSITIONS, || false).err(), Some(AtlasSearchError::InvalidLimits));
    assert_eq!(search.begin_indexed_regex_scoped(&atlas, 9, 1, "id", AtlasSearchScope::all(),
        0, 1, 100, MAX_ATLAS_REGEX_TRANSITIONS, || true).err(), Some(AtlasSearchError::Canceled));
    begin(&mut search, &atlas, 10, r"id\d+", 1, 1);
    assert_eq!(search.step(&atlas, 10, || true).err(), Some(AtlasSearchError::Canceled));
    assert_eq!(search.hit(&atlas, 2, 1).unwrap(), old_hit);
    assert_eq!(search.index_generation(), Some(1));
    begin(&mut search, &atlas, 11, r"id\d+", 1, 1);
    let next = json(&finish(&mut search, &atlas, 11));
    assert_eq!(next.get("hits").array()[0].get("matched_text").text(), "id22");
}

#[test]
fn cancellation_during_verification_discards_provisional_counts_and_keeps_old_source() {
    let source = "id1 ".repeat(16_384);
    let fixture = Fixture::new(&[("a.rs", source.as_bytes())]);
    let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
    search.prepare_index(&atlas, 1, options(0), || false).unwrap();
    begin(&mut search, &atlas, 2, r"id\d+", 0, 1); finish(&mut search, &atlas, 2);
    let accepted = search.hit(&atlas, 2, 1).unwrap();
    begin(&mut search, &atlas, 3, "absent", 0, 1);
    let mut polls = 0;
    let canceled = search.step(&atlas, 3, || { polls += 1; polls >= 16 });
    assert!(polls >= 16, "the entered verifier must reach the cancellation gate");
    assert_eq!(canceled.err(), Some(AtlasSearchError::Canceled));
    assert_eq!(search.accepted_generation(), Some(2));
    assert_eq!(search.hit(&atlas, 2, 1).unwrap(), accepted);
    assert_eq!(search.index_generation(), Some(1));
    begin(&mut search, &atlas, 4, r"id\d+", 16_383, 1);
    let resumed = json(&finish(&mut search, &atlas, 4));
    assert_eq!(resumed.get("matches_seen").number(), 16_384);
    assert_eq!(resumed.get("hits").array()[0].get("source_occurrence_id").number(), 16_384);
}

#[test]
fn replacement_index_retires_pending_regex_without_invalidating_accepted_captures() {
    let fixture = Fixture::new(&[("a.rs", b"id1 id22")]);
    let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
    search.prepare_index(&atlas, 1, options(0), || false).unwrap();
    begin(&mut search, &atlas, 2, r"id\d+", 0, 2); finish(&mut search, &atlas, 2);
    begin(&mut search, &atlas, 3, "id22", 0, 1);
    fs::write(fixture.0.join("a.rs"), b"id999").unwrap();
    search.prepare_index(&atlas, 4, options(0), || false).unwrap();
    assert_eq!(search.pending_generation(), None);
    assert!(search.step(&atlas, 3, || false).is_err());
    let (reader, _) = search.open_reader(&atlas, owner(9854), 2, 1, || false).unwrap();
    assert_eq!(reader.capture().bytes(), b"id1 id22");
    assert_eq!(search.begin_indexed_regex_scoped(&atlas, 5, 1, "id", AtlasSearchScope::all(),
        0, 1, 100, MAX_ATLAS_REGEX_TRANSITIONS, || false).err(), Some(AtlasSearchError::StaleIndex));
    search.begin_indexed_regex_scoped(&atlas, 6, 4, r"id\d+", AtlasSearchScope::all(),
        0, 1, 100, MAX_ATLAS_REGEX_TRANSITIONS, || false).unwrap();
    let fresh = json(&finish(&mut search, &atlas, 6));
    assert_eq!(fresh.get("hits").array()[0].get("source_revision").number(), 4);
    assert_eq!(fresh.get("hits").array()[0].get("matched_text").text(), "id999");
}

#[test]
fn unsupported_long_witness_keeps_previous_query_selectable() {
    let source = format!("id1 {}", "x".repeat(20 * 1024));
    let fixture = Fixture::new(&[("a.rs", source.as_bytes())]);
    let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
    search.prepare_index(&atlas, 1, options(0), || false).unwrap();
    begin(&mut search, &atlas, 2, r"id\d+", 0, 1); finish(&mut search, &atlas, 2);
    begin(&mut search, &atlas, 3, "x+", 0, 1);
    assert_eq!(search.step(&atlas, 3, || false).err(), Some(AtlasSearchError::RegexMatchLimit));
    assert_eq!(search.accepted_generation(), Some(2));
    let page = json(&search.page(&atlas, 2, 0, 64, || false).unwrap());
    assert_eq!(page.get("hits").array()[0].get("matched_text").text(), "id1");
    assert_eq!(search.index_generation(), Some(1));
}

#[test]
fn empty_explicit_scope_and_empty_sources_finish_without_invented_zero_width_hits() {
    let fixture = Fixture::new(&[("a.rs", b""), ("b.rs", b"id1")]);
    let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
    search.prepare_index(&atlas, 1, options(0), || false).unwrap();
    let none = AtlasSearchScope::from_csv(Some(""), Some("")).unwrap();
    search.begin_indexed_regex_scoped(&atlas, 2, 1, "id", none,
        0, 1, 0, 0, || false).unwrap();
    let empty = json(&finish(&mut search, &atlas, 2));
    assert_eq!(empty.get("eligible_files").number(), 0);
    assert_eq!(empty.get("matches_seen").number(), 0);
    assert!(empty.get("search_complete").flag());
    let file = AtlasSearchScope::all().with_path(AtlasSearchPathKind::File, "a.rs").unwrap();
    search.begin_indexed_regex_scoped(&atlas, 3, 1, "id", file,
        0, 1, 0, MAX_ATLAS_REGEX_TRANSITIONS, || false).unwrap();
    let empty_source = json(&finish(&mut search, &atlas, 3));
    assert_eq!(empty_source.get("scanned_files").number(), 1);
    assert_eq!(empty_source.get("matches_seen").number(), 0);
    assert!(empty_source.get("search_complete").flag());
}

#[test]
fn indexed_regex_eliminates_only_impossible_branches_before_scan_admission() {
    let pattern = r"(?m)^(?:load.*config|save.*result)[0-9]+$";
    for encoding in 0..3 {
        let early = encoded("\u{feff}load something result55", encoding);
        let positive = encoded("\u{feff}save😀result42\nload_config11", encoding);
        // Both conditions pass the index, but their order precludes a match.
        let decoy = encoded("\u{feff}config_before_load", encoding);
        let fixture = Fixture::new(&[("a.rs", &early), ("b.rs", &positive),
            ("c.rs", &decoy), ("d.rs", b"absent")]);
        let atlas = fixture.open();
        let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
        search.prepare_index(&atlas, 1, options(4096), || false).unwrap();
        fs::write(fixture.0.join("b.rs"), b"changed").unwrap();
        let budget = (positive.len() + decoy.len()) as u64;
        search.begin_indexed_regex_scoped(&atlas, 2, 1, pattern, AtlasSearchScope::all(),
            1, 1, budget, MAX_ATLAS_REGEX_TRANSITIONS, || false).unwrap();
        let result = json(&finish(&mut search, &atlas, 2));
        assert!(result.get("search_complete").flag());
        assert_eq!(result.get("regex_literal_probes").number(), 4);
        assert_eq!(result.get("skipped_by_index").number(), 2);
        assert_eq!(result.get("verified_files").number(), 2);
        assert_eq!(result.get("fallback_files").number(), 0);
        assert_eq!(result.get("verification_source_bytes").number(), budget);
        assert_eq!(result.get("matches_seen").number(), 2);
        let hit = &result.get("hits").array()[0];
        assert_eq!(hit.get("source_occurrence_id").number(), 2);
        assert_eq!(hit.get("matched_text").text(), "load_config11");
        let (reader, _) = search.open_reader(&atlas, owner(9917), 2, 1, || false).unwrap();
        assert_eq!(reader.capture().bytes(), positive);
        search.begin_indexed_regex_scoped(&atlas, 3, 1, r"missing.*term", AtlasSearchScope::all(),
            0, 0, 0, MAX_ATLAS_REGEX_TRANSITIONS, || false).unwrap();
        let absent = json(&finish(&mut search, &atlas, 3));
        assert!(absent.get("match_count_complete").flag());
        assert_eq!(absent.get("skipped_by_index").number(), 4);
        assert_eq!(absent.get("transitions").number(), 0);
        assert_eq!(absent.get("verification_source_bytes").number(), 0);
    }
}

#[test]
fn indexed_regex_never_hides_invalid_text_oversized_decoding_or_gram_quota_fallback() {
    let expanded = encoded(&format!("\u{feff}{}", "界".repeat(350_000)), 2);
    let fixture = Fixture::new(&[("a", &[0xff, 0xfe, 0xff]), ("b", &expanded),
        ("c", b"unrelated"), ("d", b"needle42")]);
    for grams in [0, 1_000_000] {
        let atlas = fixture.open();
        let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
        search.prepare_index(&atlas, 1, options(grams), || false).unwrap();
        begin(&mut search, &atlas, 2, r"needle\d+", 0, 4);
        let page = json(&finish(&mut search, &atlas, 2));
        assert!(!page.get("search_complete").flag());
        assert_eq!(page.get("matches_seen").number(), 1);
        assert_eq!(page.get("unavailable_files").number(), 2);
        assert_eq!(page.get("skipped_by_index").number(), u64::from(grams != 0));
        assert_eq!(page.get("fallback_files").number(), if grams == 0 { 4 } else { 2 });
        let reasons: Vec<_> = page.get("diagnostics").array().iter().map(|row| row.get("reason").text()).collect();
        assert!(reasons.contains(&"unsupported-text") && reasons.contains(&"decoded-limit"));
        // A branch with no necessary trigram disables the entire alternative.
        begin(&mut search, &atlas, 3, r"missing|un", 0, 4);
        let weak = json(&finish(&mut search, &atlas, 3));
        assert_eq!(weak.get("skipped_by_index").number(), 0);
        assert_eq!(weak.get("matches_seen").number(), 1);
        assert_eq!(weak.get("fallback_files").number(), 4);
    }
}


#[test]
fn large_index_captures_keep_bounded_grams_and_exact_zero_io_late_regex_windows() {
    let mut original = vec![b'x'; 2 * 1024 * 1024];
    original[17..25].copy_from_slice(b"needle12");
    let late = original.len() - 8; original[late..].copy_from_slice(b"needle34");
    let fixture = Fixture::new(&[("src/a.rs", &original), ("src/b.rs", b"unrelated")]);
    let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
    let limits = AtlasIndexOptions { max_file_bytes: 32 * 1024 * 1024, ..options(4096) };
    let captured = json(&search.prepare_index(&atlas, 1, limits, || false).unwrap());
    assert!(captured.get("capture_complete").flag());
    assert_eq!(captured.get("captured_files").number(), 2);
    assert_eq!(captured.get("unavailable_files").number(), 0);
    assert_eq!(captured.get("indexed_files").number(), 1);
    assert_eq!(captured.get("uncovered_files").number(), 1);
    assert_eq!(captured.get("indexed_source_bytes").number(), original.len() as u64 + 9);
    fs::write(fixture.0.join("src/a.rs"), b"new live bytes").unwrap();

    begin(&mut search, &atlas, 2, r"needle\d{2}", 0, 1);
    let first = json(&finish(&mut search, &atlas, 2));
    assert!(first.get("search_complete").flag());
    assert!(first.get("match_count_complete").flag());
    assert_eq!(first.get("matcher_strategy").text(), "streamed-complete-capture");
    assert_eq!(first.get("max_regex_source_bytes").number(), 32 * 1024 * 1024);
    assert_eq!(first.get("max_match_scalars").number(), 8);
    assert_eq!(first.get("matches_seen").number(), 2);
    assert_eq!(first.get("retained_hits").number(), 1);
    assert_eq!(first.get("verified_files").number(), 1);
    assert_eq!(first.get("fallback_files").number(), 1);
    assert_eq!(first.get("skipped_by_index").number(), 1);
    assert_eq!(first.get("verification_source_bytes").number(), original.len() as u64);
    assert_eq!(first.get("scanned_input_bytes").number(), original.len() as u64);
    let digest = first.get("hits").array()[0].get("capture_sha256").text().to_owned();

    begin(&mut search, &atlas, 3, r"needle\d{2}", 1, 1);
    let later = json(&finish(&mut search, &atlas, 3));
    assert_eq!(later.get("matches_seen").number(), 2);
    assert_eq!(later.get("hits").array().len(), 1);
    assert_eq!(later.get("next_match_offset"), &Json::Null);
    let hit = &later.get("hits").array()[0];
    assert_eq!(hit.get("source_occurrence_id").number(), 2);
    assert_eq!(hit.get("original_range").get("start").number(), late as u64);
    assert_eq!(hit.get("matched_text").text(), "needle34");
    assert_eq!(hit.get("capture_sha256").text(), digest);

    search.clear_index(&atlas, 4, || false).unwrap();
    let (mut reader, linked) = search.open_reader(&atlas, owner(9874), 3, 1, || false).unwrap();
    assert!(!json(&linked).get("source_reopened").flag());
    assert_eq!(reader.capture().bytes(), original);
    let selected = json(&reader.search_regex_page(1, r"needle\d{2}", 1, 1,
        original.len() as u64, || false).unwrap());
    assert_eq!(selected.get("hits").array()[0].get("original_hex").text(), hex(b"needle34"));
    assert_eq!(selected.get("hits").array()[0].get("original_range").get("start").number(), late as u64);
}

#[test]
fn finite_utf16_expansion_allows_exact_matches_and_certified_zero_byte_index_negatives() {
    for encoding in [1, 2] {
        let prefix = format!("\u{feff}{}", "界".repeat(400_000));
        let bytes = encoded(&format!("{prefix}needle42"), encoding);
        let fixture = Fixture::new(&[("a.rs", &bytes)]);
        let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
        search.prepare_index(&atlas, 1, options(4096), || false).unwrap();
        search.begin_indexed_regex_scoped(&atlas, 2, 1, r"absent\d{2}",
            AtlasSearchScope::all(), 0, 0, 0, MAX_ATLAS_REGEX_TRANSITIONS, || false).unwrap();
        let excluded = json(&finish(&mut search, &atlas, 2));
        assert!(excluded.get("search_complete").flag());
        assert_eq!(excluded.get("matches_seen").number(), 0);
        assert_eq!(excluded.get("skipped_by_index").number(), 1);
        assert_eq!(excluded.get("verification_source_bytes").number(), 0);
        assert_eq!(excluded.get("scanned_input_bytes").number(), 0);

        begin(&mut search, &atlas, 3, r"needle\d{2}", 0, 1);
        let positive = json(&finish(&mut search, &atlas, 3));
        assert!(positive.get("search_complete").flag());
        assert_eq!(positive.get("matches_seen").number(), 1);
        assert_eq!(positive.get("verification_source_bytes").number(), bytes.len() as u64);
        assert_eq!(positive.get("hits").array()[0].get("original_range").get("start").number(),
            encoded(&prefix, encoding).len() as u64);
        assert_eq!(positive.get("hits").array()[0].get("original_hex").text(), hex(&encoded("needle42", encoding)));

        // A valid negative for the finite verifier is not proof that the
        // whole decoded-source verifier can admit this same UTF-16 member.
        search.begin_indexed_regex_scoped(&atlas, 4, 1, r"absent\d+",
            AtlasSearchScope::all(), 0, 0, 0, MAX_ATLAS_REGEX_TRANSITIONS, || false).unwrap();
        let bounded = json(&finish(&mut search, &atlas, 4));
        assert!(!bounded.get("search_complete").flag());
        assert_eq!(bounded.get("skipped_by_index").number(), 0);
        assert_eq!(bounded.get("pending_files").number(), 1);
        assert_eq!(bounded.get("stop_reason").text(), "verification-byte-limit");
    }
}

#[test]
fn finite_index_fallback_never_publishes_a_malformed_large_prefix_or_fabricates_eof() {
    let mut bytes = vec![b'x'; 2 * 1024 * 1024];
    bytes[..8].copy_from_slice(b"needle42");
    bytes.push(0xff);
    let fixture = Fixture::new(&[("a.rs", &bytes)]);
    let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
    search.prepare_index(&atlas, 1, AtlasIndexOptions {
        max_file_bytes: 32 * 1024 * 1024, ..options(4096)
    }, || false).unwrap();
    search.begin_indexed_regex_scoped(&atlas, 2, 1, r"needle\d{2}\z",
        AtlasSearchScope::all(), 0, 1, 8, MAX_ATLAS_REGEX_TRANSITIONS, || false).unwrap();
    let refused = json(&finish(&mut search, &atlas, 2));
    assert_eq!(refused.get("pending_files").number(), 1);
    assert_eq!(refused.get("matches_seen").number(), 0);
    assert_eq!(refused.get("verification_source_bytes").number(), 0);
    assert_eq!(refused.get("stop_reason").text(), "verification-byte-limit");
    assert!(!refused.get("match_count_complete").flag());

    begin(&mut search, &atlas, 3, r"needle\d{2}", 0, 1);
    let malformed = json(&finish(&mut search, &atlas, 3));
    assert_eq!(malformed.get("fallback_files").number(), 1);
    assert_eq!(malformed.get("unavailable_files").number(), 1);
    assert_eq!(malformed.get("matches_seen").number(), 0);
    assert_eq!(malformed.get("retained_hits").number(), 0);
    assert_eq!(malformed.get("diagnostics").array()[0].get("reason").text(), "unsupported-text");
    assert!(!malformed.get("match_count_complete").flag());
}


#[test]
fn indexed_unbounded_patterns_report_unscanned_source_exclusions_and_search_later_captures() {
    let large = vec![b'x'; 2 * 1024 * 1024];
    let fixture = Fixture::new(&[("a.rs", &large), ("b.rs", b"needle42")]);
    let atlas = fixture.open(); let mut search = RetainedAtlasSearch::new(&atlas).unwrap();
    search.prepare_index(&atlas, 1, AtlasIndexOptions {
        max_file_bytes: 32 * 1024 * 1024, ..options(4096)
    }, || false).unwrap();
    begin(&mut search, &atlas, 2, r"needle\d+", 0, 1);
    let found = json(&finish(&mut search, &atlas, 2));
    assert_eq!(found.get("matcher_strategy").text(), "bounded-complete-capture");
    assert_eq!(found.get("max_regex_source_bytes").number(), 1024 * 1024);
    assert_eq!(found.get("max_match_scalars"), &Json::Null);
    assert_eq!(found.get("eligible_captured_files").number(), 2);
    assert_eq!(found.get("scoped_capture_unavailable_files").number(), 0);
    assert_eq!(found.get("examined_files").number(), 2);
    assert_eq!(found.get("scanned_files").number(), 1);
    assert_eq!(found.get("verified_files").number(), 1);
    assert_eq!(found.get("skipped_by_index").number(), 0);
    assert_eq!(found.get("source_limited_files").number(), 1);
    assert_eq!(found.get("unavailable_files").number(), 1);
    assert_eq!(found.get("pending_files").number(), 0);
    assert_eq!(found.get("verification_source_bytes").number(), 8);
    assert_eq!(found.get("scanned_input_bytes").number(), 8);
    assert_eq!(found.get("matches_seen").number(), 1);
    assert_eq!(found.get("hits").array()[0].get("matched_text").text(), "needle42");
    assert_eq!(found.get("diagnostics").array()[0].get("reason").text(), "FILE_BYTE_LIMIT");
    assert!(!found.get("match_count_complete").flag());
}
