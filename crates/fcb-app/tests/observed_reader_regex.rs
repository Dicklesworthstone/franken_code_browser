#![forbid(unsafe_code)]
#![cfg(unix)]

//! Regex over one opened-file observation, with bounded work and exact retained
//! witnesses. Fresh context must not reinterpret the original Regex assertions.
mod support;

use std::{fs, path::PathBuf, sync::atomic::{AtomicU64, Ordering}, time::{SystemTime, UNIX_EPOCH}};
use fcb::ArenaOwnerId;
use fcb_app::{EXIT_OK, EXIT_PARTIAL, host::{HostResponse, observed_reader::{
    ObservedReaderEncoding, ObservedReaderError, ObservedReaderSession}}};
use support::{Json, parse};

const WORK: u64 = 64 * 1024 * 1024;

struct Fixture(PathBuf);
impl Fixture {
    fn new(bytes: &[u8]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("fcb-observed-regex-{}-{now}-{}",
            std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&path).unwrap();
        let fixture = Self(path); fixture.write(bytes); fixture
    }
    fn write(&self, bytes: &[u8]) { fs::write(self.0.join("source"), bytes).unwrap(); }
    fn reader(&self) -> ObservedReaderSession {
        static NEXT: AtomicU64 = AtomicU64::new(96_000);
        ObservedReaderSession::open(ArenaOwnerId::new(NEXT.fetch_add(1, Ordering::Relaxed)).unwrap(),
            &self.0, b"source", || false).unwrap()
    }
}
fn json(response: &HostResponse) -> Json { parse(response.as_str().as_bytes()).unwrap() }
fn search(reader: &mut ObservedReaderSession, generation: u64, pattern: &str,
    count_all: bool, start_after: u64, hits: usize, bytes: u64, work: u64)
    -> Result<HostResponse, ObservedReaderError> {
    reader.find_regex_page(generation, pattern, ObservedReaderEncoding::Utf8,
        count_all, start_after, hits, bytes, work, || false)
}
fn encoded(text: &str, encoding: ObservedReaderEncoding) -> Vec<u8> {
    match encoding {
        ObservedReaderEncoding::Utf8 => text.as_bytes().to_vec(),
        ObservedReaderEncoding::Utf16Le => text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        ObservedReaderEncoding::Utf16Be => text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
    }
}
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }
fn bounds(value: &Json) -> (u64, u64) { (value.get("start").number(), value.get("end").number()) }
fn metadata(value: &Json, pattern: &str, scope: &str) {
    assert_eq!(value.get("requested_mode").text(), "regex");
    assert_eq!(value.get("mode").text(), "decoded-text-regex");
    assert_eq!(value.get("realized_mode").text(), "decoded-text-regex");
    assert!(value.get("case_sensitive").flag());
    assert_eq!(value.get("regex_pattern").text(), pattern);
    assert_eq!(value.get("regex_syntax").text(), "fcb-bounded-regex/1");
    assert_eq!(value.get("match_semantics").text(), "leftmost-longest-nonoverlapping");
    assert_eq!(value.get("anchor_scope").text(), scope);
}

#[test]
fn regex_finds_cross_buffer_and_late_hits_beyond_the_capture_limit_without_retaining_the_file() {
    let mut bytes = vec![b'x'; 1024 * 1024 + 1024];
    let late = bytes.len() - 10;
    bytes[16_382..16_387].copy_from_slice(b"ref12");
    bytes[late..late + 6].copy_from_slice(b"ref345");
    let fixture = Fixture::new(&bytes); let mut reader = fixture.reader();
    let pattern = r"ref[0-9]{2,3}";
    let response = search(&mut reader, 1, pattern, true, 0, 8, bytes.len() as u64, WORK).unwrap();
    assert_eq!(response.exit_code(), EXIT_OK);
    let found = json(&response);
    metadata(&found, pattern, "observed-stream");
    assert_eq!(found.get("needle").text(), pattern);
    for key in ["literal_text", "literal_original_hex", "literal_sha256"] {
        assert_eq!(found.get(key), &Json::Null);
    }
    assert!(found.get("search_complete").flag()); assert!(found.get("match_count_complete").flag());
    assert!(!found.get("whole_file_immutable").flag());
    assert_eq!(found.get("matches_seen").number(), 2);
    assert_eq!(found.get("payload_bytes_read").number(), bytes.len() as u64);
    assert_eq!(found.get("retained_witness_bytes").number(), 11);
    assert!(found.get("regex_transitions").number() > 0);
    assert!(found.get("regex_transitions").number() <= WORK);
    assert_eq!(found.get("max_regex_work").number(), WORK);
    let hits = found.get("hits").array();
    assert_eq!(bounds(hits[0].get("original_range")), (16_382, 16_387));
    assert_eq!(bounds(hits[1].get("original_range")), (late as u64, late as u64 + 6));
    assert_ne!(hits[0].get("witness_sha256"), hits[1].get("witness_sha256"));
    let before = json(&reader.info(|| false).unwrap());
    assert!(before.get("retained_observations").array().is_empty());
    fixture.write(b"the live file has been replaced");
    for (index, spelling) in ["ref12", "ref345"].into_iter().enumerate() {
        let selected = json(&reader.search_hit(1, index, || false).unwrap());
        metadata(&selected, pattern, "observed-stream");
        assert_eq!(selected.get("text").text(), spelling);
        assert_eq!(selected.get("original_hex").text(), hex(spelling.as_bytes()));
        assert_eq!(selected.get("witness_sha256"), hits[index].get("witness_sha256"));
        assert_eq!(selected.get("additional_source_bytes_read").number(), 0);
    }
    assert_eq!(json(&reader.info(|| false).unwrap()), before);
}

#[test]
fn utf16_surrogate_read_boundary_keeps_bom_offsets_and_differing_regex_witnesses() {
    for encoding in [ObservedReaderEncoding::Utf16Le, ObservedReaderEncoding::Utf16Be] {
        let text = format!("\u{feff}{}🦀ref12 🦀ref345", "x".repeat(8190));
        let bytes = encoded(&text, encoding);
        let fixture = Fixture::new(&bytes); let mut reader = fixture.reader();
        let pattern = "🦀ref[0-9]{2,3}";
        let found = json(&reader.find_regex_page(1, pattern, encoding, true, 0, 8,
            bytes.len() as u64, WORK, || false).unwrap());
        metadata(&found, pattern, "observed-stream");
        assert!(found.get("search_complete").flag());
        assert_eq!(found.get("matches_seen").number(), 2);
        assert_eq!(bounds(found.get("hits").array()[0].get("original_range")), (16_382, 16_396));
        assert_eq!(bounds(found.get("hits").array()[1].get("original_range")), (16_398, 16_414));
        for (index, spelling) in ["🦀ref12", "🦀ref345"].into_iter().enumerate() {
            let selected = json(&reader.search_hit(1, index, || false).unwrap());
            assert_eq!(selected.get("text").text(), spelling);
            assert_eq!(selected.get("original_hex").text(), hex(&encoded(spelling, encoding)));
            assert_eq!(selected.get("witness_sha256"), found.get("hits").array()[index].get("witness_sha256"));
            assert_eq!(selected.get("additional_source_bytes_read").number(), 0);
        }
    }
}

#[test]
fn regex_pages_count_all_occurrences_and_work_cutoffs_are_explicitly_partial() {
    let text: String = (0..300).map(|number| format!("ref{number:03} ")).collect();
    let fixture = Fixture::new(text.as_bytes()); let mut reader = fixture.reader();
    let pattern = r"ref[0-9]{3}";
    let first = json(&search(&mut reader, 1, pattern, false, 0, 256, 4096, WORK).unwrap());
    assert_eq!(first.get("state").text(), "match-limit");
    assert_eq!(first.get("matches_seen").number(), 257);
    assert_eq!(first.get("retained_hits").number(), 256);
    assert!(!first.get("match_count_complete").flag());
    let later = json(&search(&mut reader, 2, pattern, true, 288, 16, 4096, WORK).unwrap());
    assert!(later.get("search_complete").flag()); assert!(later.get("match_count_complete").flag());
    assert_eq!(later.get("page_start_after").number(), 288);
    assert_eq!(later.get("skipped_matches").number(), 288);
    assert_eq!(later.get("matches_seen").number(), 300);
    assert_eq!(later.get("retained_hits").number(), 12);
    assert!(!later.get("page_has_more_matches").flag());
    assert!(later.get("search_observation").number() > first.get("search_observation").number());
    let last = json(&reader.search_hit(2, 11, || false).unwrap());
    assert_eq!(last.get("occurrence_id").number(), 300);
    assert_eq!(last.get("text").text(), "ref299");
    let count = json(&search(&mut reader, 3, pattern, true, 0, 0, 4096, WORK).unwrap());
    assert_eq!(count.get("matches_seen").number(), 300);
    assert_eq!(count.get("retained_hits").number(), 0);
    assert_eq!(count.get("retained_witness_bytes").number(), 0);
    assert!(count.get("match_count_complete").flag());
    let response = search(&mut reader, 4, pattern, true, 0, 16, 4096, 0).unwrap();
    assert_eq!(response.exit_code(), EXIT_PARTIAL);
    let limited = json(&response);
    assert_eq!(limited.get("state").text(), "work-limit");
    assert_eq!(limited.get("max_regex_work").number(), 0);
    assert_eq!(limited.get("regex_transitions").number(), 0);
    assert_eq!(limited.get("matches_seen").number(), 0);
    assert!(!limited.get("input_complete").flag()); assert!(!limited.get("match_count_complete").flag());
}

#[test]
fn invalid_or_canceled_regex_attempts_preserve_the_previously_accepted_query() {
    let fixture = Fixture::new(b"ref12 ref345"); let mut reader = fixture.reader();
    search(&mut reader, 1, r"ref[0-9]{2,3}", true, 0, 8, 1024, WORK).unwrap();
    let selected = json(&reader.search_hit(1, 1, || false).unwrap());
    let before = json(&reader.info(|| false).unwrap());
    for (index, (pattern, code)) in [
        ("a+", "REGEX_UNBOUNDED_MATCH"), ("(?i:a)", "REGEX_UNSUPPORTED_SYNTAX"),
        ("ref{3,2}", "REGEX_SYNTAX"), ("a?", "REGEX_NULLABLE_PATTERN"),
    ].into_iter().enumerate() {
        let attempt = index as u64 + 2;
        let error = search(&mut reader, attempt, pattern, true, 0, 8, 1024, WORK).err().unwrap();
        assert_eq!(error.to_string(), code);
        assert_eq!(search(&mut reader, attempt, "ref12", true, 0, 8, 1024, WORK).err(), Some(ObservedReaderError::StaleQuery));
        assert_eq!(json(&reader.search_hit(1, 1, || false).unwrap()), selected);
        assert_eq!(json(&reader.info(|| false).unwrap()), before);
    }
    assert!(search(&mut reader, 10, &"x".repeat(1025), true, 0, 8, 1024, WORK).is_err());
    assert!(search(&mut reader, 11, "ref12", true, 0, 257, 1024, WORK).is_err());
    assert!(search(&mut reader, 12, "ref12", true, 0, 8, 1024, 1024 * 1024 * 1024 + 1).is_err());
    assert_eq!(reader.find_regex_page(13, "ref12", ObservedReaderEncoding::Utf8,
        true, 0, 8, 1024, WORK, || true).err(), Some(ObservedReaderError::Canceled));
    assert_eq!(json(&reader.search_hit(1, 1, || false).unwrap()), selected);
    assert_eq!(json(&reader.info(|| false).unwrap()), before);
}

#[test]
fn fresh_context_verifies_retained_bytes_without_rerunning_original_regex_assertions() {
    let original = b"before\nref12\nafter\n";
    let fixture = Fixture::new(original); let mut reader = fixture.reader();
    let pattern = r"(?m:^ref[0-9]{2}$)";
    let found = json(&search(&mut reader, 1, pattern, true, 0, 8, 1024, WORK).unwrap());
    assert_eq!(found.get("matches_seen").number(), 1);
    let witness = json(&reader.search_hit(1, 0, || false).unwrap());
    fixture.write(b"beforexref12xafter\n");
    let mut control = fixture.reader();
    assert_eq!(json(&search(&mut control, 1, pattern, true, 0, 8, 1024, WORK).unwrap()).get("matches_seen").number(), 0);
    let fresh = json(&reader.observe_hit(1, 0, 8, 64, || false).unwrap());
    let fresh_id = fresh.get("observation").number();
    let proof = fresh.get("find_hit");
    metadata(proof, pattern, "original-search-observation");
    assert!(!proof.get("regex_revalidated").flag());
    assert!(proof.get("witness_verified").flag()); assert!(!proof.get("token_boundaries_verified").flag());
    assert_eq!(proof.get("search_observation"), found.get("search_observation"));
    assert!(fresh.get("text").text().contains("xref12x"));
    let before_excerpt = json(&reader.info(|| false).unwrap());
    let excerpt = json(&reader.open_search_excerpt(1, 0, || false).unwrap());
    let excerpt_id = excerpt.get("observation").number();
    assert_eq!(excerpt.get("text").text(), std::str::from_utf8(original).unwrap());
    metadata(excerpt.get("find_hit"), pattern, "original-search-observation");
    assert_eq!(excerpt.get("additional_source_bytes_read").number(), 0);
    assert_eq!(json(&reader.info(|| false).unwrap()).get("payload_bytes_read"), before_excerpt.get("payload_bytes_read"));
    fixture.write(b"beforexREF12xafter\n");
    assert_eq!(reader.observe_hit(1, 0, 8, 64, || false).err(), Some(ObservedReaderError::SearchHitChanged));
    assert_eq!(json(&reader.search_hit(1, 0, || false).unwrap()), witness);
    search(&mut reader, 2, "REF[0-9]{2}", true, 0, 8, 1024, WORK).unwrap();
    let before = json(&reader.info(|| false).unwrap());
    let replay = json(&reader.retained_window(fresh_id, || false).unwrap());
    assert_eq!(replay.get("find_hit"), proof);
    assert_eq!(replay.get("text"), fresh.get("text"));
    let replay_excerpt = json(&reader.retained_window(excerpt_id, || false).unwrap());
    assert_eq!(replay_excerpt.get("find_hit"), excerpt.get("find_hit"));
    assert_eq!(replay_excerpt.get("text"), excerpt.get("text"));
    assert_eq!(json(&reader.info(|| false).unwrap()), before);
}

#[test]
fn an_observed_byte_limit_never_supplies_regex_eof() {
    let fixture = Fixture::new(b"ref12x"); let mut reader = fixture.reader();
    let partial = json(&search(&mut reader, 1, "ref12$", true, 0, 8, 5, WORK).unwrap());
    assert_eq!(partial.get("state").text(), "byte-limit");
    assert_eq!(partial.get("matches_seen").number(), 0);
    assert!(!partial.get("search_complete").flag());
    fixture.write(b"ref12");
    let complete = json(&search(&mut reader, 2, "ref12$", true, 0, 8, 1024, WORK).unwrap());
    assert!(complete.get("search_complete").flag());
    assert_eq!(complete.get("matches_seen").number(), 1);
    assert_eq!(json(&reader.search_hit(2, 0, || false).unwrap()).get("text").text(), "ref12");
}
