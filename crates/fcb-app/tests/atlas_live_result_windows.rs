#![forbid(unsafe_code)]
#![cfg(unix)]

//! Counted live result windows through real capture, matching and reader APIs.
//! Code-first, batch verification pending.
mod support;

use std::{fs, path::PathBuf, sync::atomic::{AtomicU64, Ordering}};
use fcb::ArenaOwnerId;
use fcb_app::host::{HostResponse, atlas_session::{AtlasSession, AtlasSessionOptions},
    atlas_search::{AtlasSearchError, AtlasSearchOptions, AtlasSearchScope, RetainedAtlasSearch}};
use support::{Json, parse};

struct Fixture { root: PathBuf, atlas: AtlasSession, search: RetainedAtlasSearch }
impl Fixture {
    fn new(files: &[(&str, &[u8])]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(54801);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("fcb-live-window-{}-{id}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir_all(&root).unwrap();
        for (name, bytes) in files {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
        let atlas = AtlasSession::open(owner(id), &root, AtlasSessionOptions::default(), || false).unwrap();
        let search = RetainedAtlasSearch::new(&atlas).unwrap();
        Self { root, atlas, search }
    }
    fn finish(&mut self, generation: u64) -> Json {
        for _ in 0..256 {
            if !self.search.progress(&self.atlas, generation).unwrap().is_running() {
                return json(&self.search.page(&self.atlas, generation, 0, 128, || false).unwrap());
            }
            self.search.step(&self.atlas, generation, || false).unwrap();
            assert!(self.search.progress(&self.atlas, generation).unwrap().last_step_files <= 1);
        }
        panic!("bounded query did not finish");
    }
    fn counted(&mut self, generation: u64, text: &str, limits: AtlasSearchOptions) -> Json {
        self.search.begin_counted_scoped(&self.atlas, generation, text,
            AtlasSearchScope::all(), limits, || false).unwrap();
        self.finish(generation)
    }
    fn window(&mut self, generation: u64, source: u64, displayed: u64, offset: u64, limit: usize) -> Json {
        let begin = self.search.begin_live_result_window(&self.atlas, generation, source, displayed,
            offset, limit, || false).unwrap();
        let begin = json(&begin);
        assert!(begin.get("search_in_progress").flag());
        assert!(!begin.get("search_complete").flag());
        assert_eq!(begin.get("window_verification_bytes").number(), 0);
        assert_eq!(begin.get("source_bytes_read").number(), 0);
        self.finish(generation)
    }
}
// Retain fixture evidence for independent replay; no deletion is needed here.
fn owner(value: u64) -> ArenaOwnerId { ArenaOwnerId::new(value).unwrap() }
fn limits(rows: usize) -> AtlasSearchOptions {
    AtlasSearchOptions { max_matches: rows, max_files: 100,
        max_file_bytes: 128 * 1024, max_source_bytes: 256 * 1024 }
}
fn json(response: &HostResponse) -> Json { parse(response.as_str().as_bytes()).unwrap() }
fn encode(text: &str, encoding: usize) -> Vec<u8> {
    match encoding {
        0 => text.as_bytes().to_vec(),
        1 => [b"\xef\xbb\xbf".as_slice(), text.as_bytes()].concat(),
        2 => "\u{feff}".encode_utf16().chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect(),
        _ => "\u{feff}".encode_utf16().chain(text.encode_utf16()).flat_map(u16::to_be_bytes).collect(),
    }
}
fn original_range(row: &Json) -> (u64, u64) {
    let range = row.get("original_range");
    (range.get("start").number(), range.get("end").number())
}

#[test]
fn windows_reach_rows_beyond_one_thousand_and_files_omitted_from_initial_rows_without_reopening() {
    for encoding in 0..4 {
        let first = encode(&"x".repeat(1005), encoding);
        let second = encode("xx", encoding);
        let mut f = Fixture::new(&[("a.rs", &first), ("b.rs", &second)]);
        let initial = f.counted(1, "x", limits(1000));
        assert_eq!(initial.get("matches_seen").number(), 1007);
        assert_eq!(initial.get("retained_hits").number(), 1000);
        assert_eq!(initial.get("matching_files").number(), 2);
        assert_eq!(initial.get("retained_matching_files").number(), 1);
        assert_eq!(initial.get("result_captured_matches").number(), 1007);
        assert_eq!(initial.get("result_capture_bytes").number(), (first.len() + second.len()) as u64);
        assert!(initial.get("search_complete").flag());
        assert_eq!(initial.get("next_match_offset").number(), 1000);
        let overlay = json(&f.search.overlay(&f.atlas, 1, || false).unwrap());
        assert_eq!(overlay.get("files").array().len(), 1);
        assert_eq!(overlay.get("files").array()[0].get("retained_occurrences").number(), 1000);
        fs::write(f.root.join("a.rs"), b"replaced").unwrap();
        fs::rename(f.root.join("b.rs"), f.root.join("moved.rs")).unwrap();
        fs::write(f.root.join("b.rs"), b"new path identity").unwrap();

        let page = f.window(2, 1, 1, 1000, 4);
        assert_eq!(page.get("search_strategy").text(), "retained-live-result-window");
        assert_eq!(page.get("matches_seen").number(), 1007);
        assert_eq!(page.get("hits").array().len(), 4);
        assert_eq!(page.get("next_match_offset").number(), 1004);
        let unit = if encoding < 2 { 1 } else { 2 };
        let prefix = first.len() - 1005 * unit;
        for (index, hit) in page.get("hits").array().iter().enumerate() {
            let start = prefix + (1000 + index) * unit;
            assert_eq!(original_range(hit), (start as u64, (start + unit) as u64));
            assert_eq!(hit.get("source_revision").number(), 1);
        }
        let page = f.window(3, 1, 2, 1004, 4);
        assert_eq!(page.get("hits").array().len(), 3);
        assert!(!page.get("has_more_matches").flag());
        assert_eq!(page.get("next_match_offset"), &Json::Null);
        assert_eq!(page.get("matches_seen").number(), 1007);
        assert_eq!(page.get("source_bytes_read").number(), 0);
        assert_eq!(page.get("read_calls").number(), 0);
        assert!(page.get("search_complete").flag());
        let rows = page.get("hits").array();
        assert_ne!(rows[0].get("file_id"), rows[1].get("file_id"));
        assert_eq!(rows[1].get("file_id"), rows[2].get("file_id"));
        let second_prefix = second.len() - 2 * unit;
        assert_eq!(original_range(&rows[1]), (second_prefix as u64, (second_prefix + unit) as u64));
        assert_eq!(original_range(&rows[2]), ((second_prefix + unit) as u64, second.len() as u64));
        let (reader, receipt) = f.search.open_reader(&f.atlas, owner(99001 + encoding as u64),
            3, rows[1].get("hit_id").number(), || false).unwrap();
        assert_eq!(reader.capture().bytes(), second);
        assert!(!json(&receipt).get("source_reopened").flag());
        f.search.clear(&f.atlas, 4, || false).unwrap();
        assert_eq!(reader.capture().bytes(), second);
    }
}

#[test]
fn overlapping_hits_cross_result_windows_without_deduplication_or_loss() {
    let mut f = Fixture::new(&[("a.rs", b"banana banana")]);
    let initial = f.counted(1, "ana", limits(1));
    assert_eq!(initial.get("matches_seen").number(), 4);
    let mut ranges = vec![original_range(&initial.get("hits").array()[0])];
    for (generation, offset) in [(2, 1), (3, 2), (4, 3)] {
        let page = f.window(generation, 1, generation - 1, offset, 1);
        ranges.push(original_range(&page.get("hits").array()[0]));
        assert_eq!(page.get("skipped_matches").number(), offset);
        assert_eq!(page.get("matches_seen").number(), 4);
    }
    assert_eq!(ranges, [(1, 4), (3, 6), (8, 11), (10, 13)]);
    let beyond = f.window(5, 1, 4, u64::MAX, 1);
    assert!(beyond.get("hits").array().is_empty());
    assert_eq!(beyond.get("skipped_matches").number(), 4);
    assert_eq!(beyond.get("window_verification_bytes").number(), 0);
    assert!(!beyond.get("has_more_matches").flag());
}

#[test]
fn expression_scope_predicates_and_unicode_spelling_stay_frozen_across_windows() {
    let source = encode("İ ok İ ok", 3);
    let mut f = Fixture::new(&[("src/a.rs", &source), ("src/b.rs", "İ ok banned".as_bytes()),
        ("src/c.txt", "İ ok".as_bytes()), ("other/d.rs", "İ ok".as_bytes())]);
    let query = "i ok -banned path:src/ lang:rs";
    let scope = AtlasSearchScope::all().with_case_sensitive(false);
    f.search.begin_expression_counted_scoped(&f.atlas, 1, query, scope, limits(1),
        64 * 1024, || false).unwrap();
    let initial = f.finish(1);
    assert_eq!(initial.get("matches_seen").number(), 2);
    assert_eq!(initial.get("matching_files").number(), 1);
    assert_eq!(initial.get("expression_excluded_files").number(), 2);
    assert!(initial.get("search_complete").flag());
    fs::write(f.root.join("src/a.rs"), b"changed").unwrap();
    fs::write(f.root.join("src/b.rs"), b"i ok").unwrap();
    let page = f.window(2, 1, 1, 1, 1);
    assert_eq!(page.get("expression").text(), query);
    assert_eq!(page.get("matches_seen").number(), 2);
    assert_eq!(page.get("scanned_input_bytes"), initial.get("scanned_input_bytes"));
    assert_eq!(page.get("expression_excluded_files"), initial.get("expression_excluded_files"));
    assert_eq!(page.get("examined_files"), initial.get("examined_files"));
    assert_eq!(page.get("unavailable_files"), initial.get("unavailable_files"));
    let hit = &page.get("hits").array()[0];
    assert_eq!(hit.get("matched_text").text(), "İ");
    let start = encode("İ ok ", 3).len();
    assert_eq!(original_range(hit), (start as u64, (start + 2) as u64));
    let (mut reader, _) = f.search.open_reader(&f.atlas, owner(99010), 2, 1, || false).unwrap();
    assert_eq!(reader.capture().bytes(), source);
    let copied = reader.copy_range(start as u64, (start + 2) as u64, || false).unwrap();
    assert_eq!(json(&copied).get("original_hex").text(), "0130");
}

#[test]
fn partial_expression_replay_never_searches_beyond_the_original_verified_prefix() {
    for (source, scan_bytes, counted, offset, expected) in [
        (b"xxxx".to_vec(), 3, 3, 2, (2, 3)),
        (encode("xx😀x", 2), 7, 2, 1, (4, 6)),
        (encode("xx😀x", 3), 7, 2, 1, (4, 6)),
    ] {
        let mut f = Fixture::new(&[("a.rs", &source)]);
        f.search.begin_expression_counted_scoped(&f.atlas, 1, "x", AtlasSearchScope::all(),
            limits(1), scan_bytes, || false).unwrap();
        let initial = f.finish(1);
        assert_eq!(initial.get("matches_seen").number(), counted);
        assert_eq!(initial.get("scanned_input_bytes").number(), scan_bytes);
        assert!(!initial.get("search_complete").flag());
        assert_eq!(initial.get("stop_reason").text(), "verification-byte-limit");
        assert_eq!(initial.get("result_capture_bytes").number(), source.len() as u64);
        let page = f.window(2, 1, 1, offset, 1);
        assert_eq!(page.get("matches_seen").number(), counted);
        assert_eq!(original_range(&page.get("hits").array()[0]), expected);
        assert!(!page.get("search_complete").flag());
        assert_eq!(page.get("stop_reason").text(), "verification-byte-limit");
        assert!(!page.get("has_more_matches").flag());
        assert!(page.get("window_verification_bytes").number() <= scan_bytes);
        let empty = f.window(3, 1, 2, counted, 1);
        assert!(empty.get("hits").array().is_empty());
        assert_eq!(empty.get("window_verification_bytes").number(), 0);
        assert!(!empty.get("search_complete").flag());
    }
}

#[test]
fn file_limits_and_unavailable_files_preserve_the_original_partial_coverage() {
    let mut f = Fixture::new(&[("a.rs", b"xxx"), ("b.rs", b"xxx")]);
    let initial = f.counted(1, "x", AtlasSearchOptions { max_files: 1, ..limits(1) });
    assert_eq!(initial.get("stop_reason").text(), "file-limit");
    assert_eq!(initial.get("matches_seen").number(), 3);
    let page = f.window(2, 1, 1, 2, 1);
    assert_eq!(page.get("stop_reason").text(), "file-limit");
    assert_eq!(page.get("pending_files").number(), 1);
    assert!(!page.get("match_count_complete").flag());
    assert!(!page.get("has_more_matches").flag());
    let mut f = Fixture::new(&[("a.rs", b"xxx"), ("bad.rs", b"\xffbad")]);
    let initial = f.counted(1, "x", limits(1));
    assert_eq!(initial.get("unavailable_files").number(), 1);
    let page = f.window(2, 1, 1, 1, 2);
    assert_eq!(page.get("diagnostics"), initial.get("diagnostics"));
    assert_eq!(page.get("unavailable_files").number(), 1);
    assert!(!page.get("match_count_complete").flag());
    assert_eq!(page.get("matches_seen").number(), 3);
}

#[test]
fn count_only_and_legacy_queries_do_not_offer_uncaptured_windows() {
    let mut f = Fixture::new(&[("a.rs", b"xxxx")]);
    let initial = f.counted(1, "x", limits(0));
    assert_eq!(initial.get("matches_seen").number(), 4);
    assert_eq!(initial.get("retained_source_bytes").number(), 0);
    assert_eq!(initial.get("retained_matching_files").number(), 0);
    assert_eq!(f.search.begin_live_result_window(&f.atlas, 2, 1, 1, 0, 1,
        || false).err(), Some(AtlasSearchError::MissingQuery));
    f.search.search(&f.atlas, 2, "x", limits(1), || false).unwrap();
    assert_eq!(f.search.begin_live_result_window(&f.atlas, 3, 2, 2, 1, 1,
        || false).err(), Some(AtlasSearchError::MissingQuery));
    assert_eq!(f.search.accepted_generation(), Some(2));
}

#[test]
fn every_admission_and_step_cancellation_keeps_accepted_rows_and_pending_admission() {
    let mut f = Fixture::new(&[("a.rs", b"xxxx")]);
    f.counted(1, "x", limits(1));
    let original = f.search.hit(&f.atlas, 1, 1).unwrap();
    let mut admission_checks = 0;
    f.search.begin_live_result_window(&f.atlas, 2, 1, 1, 1, 1,
        || { admission_checks += 1; false }).unwrap();
    f.search.cancel_pending();
    f.search.begin_scoped(&f.atlas, 3, "x", AtlasSearchScope::all(), limits(1), || false).unwrap();
    assert!(admission_checks > 0);
    for cancel_at in 1..=admission_checks {
        let mut checks = 0;
        assert_eq!(f.search.begin_live_result_window(&f.atlas, 4, 1, 1, 1, 1,
            || { checks += 1; checks == cancel_at }).err(), Some(AtlasSearchError::Canceled));
        assert_eq!(f.search.accepted_generation(), Some(1));
        assert_eq!(f.search.pending_generation(), Some(3));
        assert_eq!(f.search.hit(&f.atlas, 1, 1).unwrap(), original);
    }
    assert_eq!(f.search.begin_live_result_window(&f.atlas, 4, 99, 1, 1, 1,
        || false).err(), Some(AtlasSearchError::StaleQuery));
    assert_eq!(f.search.begin_live_result_window(&f.atlas, 4, 1, 99, 1, 1,
        || false).err(), Some(AtlasSearchError::StaleQuery));
    assert_eq!(f.search.begin_live_result_window(&f.atlas, 4, 1, 1, 1, 0,
        || false).err(), Some(AtlasSearchError::InvalidLimits));
    assert_eq!(f.search.pending_generation(), Some(3));
    f.search.begin_live_result_window(&f.atlas, 4, 1, 1, 2, 1, || false).unwrap();
    let mut step_checks = 0;
    f.search.step(&f.atlas, 4, || { step_checks += 1; false }).unwrap();
    assert_eq!(f.search.accepted_generation(), Some(4));
    let accepted = f.search.hit(&f.atlas, 4, 1).unwrap();
    for cancel_at in 1..=step_checks {
        let generation = 4 + cancel_at as u64;
        f.search.begin_live_result_window(&f.atlas, generation, 1, 4, 2, 1, || false).unwrap();
        let mut checks = 0;
        assert_eq!(f.search.step(&f.atlas, generation, || { checks += 1; checks == cancel_at }).err(),
            Some(AtlasSearchError::Canceled), "step checkpoint {cancel_at}");
        assert_eq!(f.search.accepted_generation(), Some(4));
        assert_eq!(f.search.hit(&f.atlas, 4, 1).unwrap(), accepted);
    }
}

#[test]
fn displayed_later_window_survives_repeated_backend_promotions_until_pin_changes_or_clear() {
    let original = encode("banana", 3);
    let mut f = Fixture::new(&[("a.rs", b"banana banana"), ("b.rs", &original)]);
    f.counted(1, "ana", limits(1));
    f.window(2, 1, 1, 4, 2);
    let displayed = f.search.hit(&f.atlas, 2, 1).unwrap();
    fs::write(f.root.join("b.rs"), b"replacement bytes").unwrap();
    // Generations 3 and 4 complete in the backend but never become displayed.
    f.window(3, 1, 2, 0, 1);
    f.window(4, 1, 2, 1, 1);
    assert_eq!(f.search.hit(&f.atlas, 2, 1).unwrap(), displayed);
    let (reader, receipt) = f.search.open_reader(&f.atlas, owner(99020), 2, 1, || false).unwrap();
    assert_eq!(reader.capture().bytes(), original);
    assert!(!json(&receipt).get("source_reopened").flag());
    assert_eq!(f.search.begin_live_result_window(&f.atlas, 5, 1, 4, 0, 1,
        || true).err(), Some(AtlasSearchError::Canceled));
    assert_eq!(f.search.hit(&f.atlas, 2, 1).unwrap(), displayed);
    // A subsequent request made from actually displayed generation 4 may
    // retire the old display pin. The initial source remains independently pinned.
    f.window(5, 1, 4, 2, 1);
    assert_eq!(f.search.hit(&f.atlas, 2, 1).err(), Some(AtlasSearchError::StaleQuery));
    assert!(f.search.hit(&f.atlas, 1, 1).is_ok());
    assert!(f.search.hit(&f.atlas, 4, 1).is_ok());
    f.search.clear(&f.atlas, 6, || false).unwrap();
    assert!(f.search.hit(&f.atlas, 4, 1).is_err());
    assert!(f.search.hit(&f.atlas, 1, 1).is_err());
    assert_eq!(reader.capture().bytes(), original);
}
