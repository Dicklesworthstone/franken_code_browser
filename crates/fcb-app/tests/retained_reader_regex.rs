#![forbid(unsafe_code)]

//! Public retained regex search and ordinary exact hit/copy actions. Expected
//! source witnesses are independently encoded, never produced by the matcher.
mod support;
use std::path::Path;
use fcb::ArenaOwnerId;
use fcb::search::regex::{RegexError, MAX_REGEX_SOURCE_BYTES};
use fcb_app::{EXIT_OK, host::{HostResponse, reader::{ReaderSession, ReaderSessionError}}};
use support::{Json, parse};

fn reader(bytes: &[u8]) -> ReaderSession {
    ReaderSession::from_bytes(ArenaOwnerId::new(9781).unwrap(),
        Path::new("retained-regex.txt"), bytes, || false).unwrap()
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

#[test]
fn regex_pages_keep_variable_utf8_utf16_witnesses_and_exact_selection() {
    for encoding in 0..3 {
        let bytes = encoded("\u{feff}😀 id1 id22 id333", encoding);
        let mut source = reader(&bytes);
        let identity = json(&source.info(|| false).unwrap());
        for (page, spelling) in ["id1", "id22", "id333"].into_iter().enumerate() {
            let generation = page as u64 + 1;
            let response = source.search_regex_page(generation, r"id[0-9]+", page as u64,
                1, bytes.len() as u64, || false).unwrap();
            assert_eq!(response.exit_code(), EXIT_OK);
            let found = json(&response);
            assert_eq!(found.get("mode").text(), "decoded-text-regex");
            assert_eq!(found.get("requested_mode").text(), "regex");
            assert_eq!(found.get("realized_mode").text(), "decoded-text-regex");
            assert_eq!(found.get("query_syntax").text(), "fcb-bounded-regex/1");
            assert_eq!(found.get("match_policy").text(), "leftmost-longest-nonoverlapping");
            assert_eq!(found.get("needle").text(), r"id[0-9]+");
            assert!(found.get("case_sensitive").flag());
            assert!(found.get("count_all_matches").flag());
            assert!(found.get("search_complete").flag());
            assert!(found.get("match_count_complete").flag());
            assert_eq!(found.get("matches_seen").number(), 3);
            assert_eq!(found.get("retained_hits").number(), 1);
            assert_eq!(found.get("skipped_matches").number(), page as u64);
            assert_eq!(found.get("has_more_matches").flag(), page < 2);
            assert_eq!(found.get("literal_original_hex"), &Json::Null);
            let hit = &found.get("hits").array()[0];
            let prefix = ["\u{feff}😀 ", "\u{feff}😀 id1 ", "\u{feff}😀 id1 id22 "][page];
            let start = encoded(prefix, encoding).len() as u64;
            assert_eq!(hit.get("occurrence_id").number(), generation);
            assert_eq!(hit.get("original_range").get("start").number(), start);
            assert_eq!(hit.get("original_range").get("end").number(),
                start + encoded(spelling, encoding).len() as u64);
            assert_eq!(hit.get("matched_text").text(), spelling);
            let witness = hex(&encoded(spelling, encoding));
            assert_eq!(hit.get("original_hex").text(), witness);
            let selected = json(&source.hit_window(generation, 0, 64, || false).unwrap());
            assert_eq!(selected.get("selection").get("original_hex").text(), witness);
            assert_eq!(json(&source.copy_hit(generation, 0, || false).unwrap())
                .get("original_hex").text(), witness);
            for field in ["owner", "file_id", "source_revision"] {
                assert_eq!(selected.get(field), identity.get(field));
            }
            // The digest belongs to info, while hit receipts carry the same
            // owner/file/revision and select directly from this pinned source.
            assert_eq!(source.capture_sha256().to_hex(), identity.get("capture_sha256").text());
            assert_eq!(selected.get("additional_source_bytes_read").number(), 0);
        }
        assert_eq!(source.capture().bytes(), bytes);
    }
}

#[test]
fn counted_groups_keep_copy_authority_after_rejected_replacement() {
    let text = "\u{feff}😀 id1 id22 ref333 id4444";
    let pattern = r"(?:id|ref)\d{2,3}";
    for encoding in 0..3 {
        let bytes = encoded(text, encoding);
        let mut source = reader(&bytes);
        let found = json(&source.search_regex_page(1, pattern, 1, 1,
            bytes.len() as u64, || false).unwrap());
        assert_eq!(found.get("matches_seen").number(), 3);
        let hit = &found.get("hits").array()[0];
        assert_eq!(hit.get("occurrence_id").number(), 2);
        assert_eq!(hit.get("matched_text").text(), "ref333");
        let expected = hex(&encoded("ref333", encoding));
        let start = encoded(&text[..text.find("ref333").unwrap()], encoding).len() as u64;
        assert_eq!(hit.get("original_range").get("start").number(), start);
        assert_eq!(hit.get("original_hex").text(), expected);
        assert_eq!(source.search_regex_page(2, "id{999999}", 0, 1,
            bytes.len() as u64, || false).err(), Some(ReaderSessionError::Regex(RegexError::StateLimit)));
        assert_eq!(source.accepted_generation(), Some(1));
        assert_eq!(json(&source.copy_hit(1, 0, || false).unwrap()).get("original_hex").text(), expected);
        let selected = json(&source.hit_window(1, 0, 64, || false).unwrap());
        assert_eq!(selected.get("selection").get("original_hex").text(), expected);
        assert_eq!(selected.get("additional_source_bytes_read").number(), 0);
        assert_eq!(source.capture().bytes(), bytes);
    }
}

#[test]
fn combined_flags_and_word_assertions_select_the_longest_retained_block() {
    let text = "\u{feff}😀\nBEGIN\nfoo\nEND\r\nnoise\nBEGIN\nbar\nEND";
    let spelling = &text[text.find("BEGIN").unwrap()..];
    for encoding in 0..3 {
        let bytes = encoded(text, encoding);
        let mut source = reader(&bytes);
        let found = json(&source.search_regex_page(1, r"(?ms)^\bBEGIN\b.*\bEND\b$", 0, 2,
            bytes.len() as u64, || false).unwrap());
        assert!(found.get("match_count_complete").flag());
        assert_eq!(found.get("matches_seen").number(), 1);
        let hit = &found.get("hits").array()[0];
        let witness = hex(&encoded(spelling, encoding));
        let start = encoded(&text[..text.find("BEGIN").unwrap()], encoding).len() as u64;
        assert_eq!(hit.get("matched_text").text(), spelling);
        assert_eq!(hit.get("original_range").get("start").number(), start);
        assert_eq!(hit.get("original_range").get("end").number(), bytes.len() as u64);
        assert_eq!(hit.get("original_hex").text(), witness);
        let selected = json(&source.hit_window(1, 0, 128, || false).unwrap());
        assert_eq!(selected.get("selection").get("original_hex").text(), witness);
        assert_eq!(selected.get("additional_source_bytes_read").number(), 0);
        assert_eq!(json(&source.copy_hit(1, 0, || false).unwrap()).get("original_hex").text(), witness);
    }
}

#[test]
fn regex_witnesses_preserve_nul_and_interior_bom_scalars() {
    for encoding in 0..3 {
        let bytes = encoded("\u{feff}p\u{feff}q x\0😀", encoding);
        let mut source = reader(&bytes);
        for (index, (pattern, spelling)) in [("\u{feff}", "\u{feff}"), ("x.😀", "x\0😀")]
            .into_iter().enumerate() {
            let generation = index as u64 + 1;
            let found = json(&source.search_regex_page(generation, pattern, 0, 4,
                bytes.len() as u64, || false).unwrap());
            assert_eq!(found.get("matches_seen").number(), 1);
            let hit = &found.get("hits").array()[0];
            assert_eq!(hit.get("matched_text").text(), spelling);
            assert_eq!(hit.get("original_hex").text(), hex(&encoded(spelling, encoding)));
            let selected = json(&source.hit_window(generation, 0, 64, || false).unwrap());
            assert_eq!(selected.get("selection").get("original_hex").text(),
                hex(&encoded(spelling, encoding)));
        }
    }
}

#[test]
fn regex_failures_preserve_accepted_hits_and_consume_attempt_generations() {
    let mut source = reader(b"id1 id22");
    source.search_regex_page(1, r"id\d+", 0, 2, 32, || false).unwrap();
    let first = source.hit_range(1, 0).unwrap();
    for (index, (pattern, budget, expected)) in [
        ("a*", 32, ReaderSessionError::Regex(RegexError::NullablePattern)),
        ("(?=id)", 32, ReaderSessionError::Regex(RegexError::UnsupportedSyntax)),
        ("[", 32, ReaderSessionError::Regex(RegexError::Syntax)),
        ("id[0-9]+$", 3, ReaderSessionError::RegexByteLimit),
    ].into_iter().enumerate() {
        let generation = index as u64 + 2;
        assert_eq!(source.search_regex_page(generation, pattern, 0, 2, budget,
            || false).err(), Some(expected));
        assert_eq!(source.accepted_generation(), Some(1));
        assert_eq!(source.hit_range(1, 0).unwrap(), first);
        assert_eq!(source.search_regex_page(generation, "id1", 0, 2, 32,
            || false).err(), Some(ReaderSessionError::StaleQuery));
    }
    assert_eq!(source.search_regex_page(6, "id1", 0, 2, 32,
        || true).err(), Some(ReaderSessionError::Canceled));
    assert_eq!(source.accepted_generation(), Some(1));
    assert_eq!(json(&source.copy_hit(1, 0, || false).unwrap()).get("original_hex").text(), "696431");
}

#[test]
fn source_and_witness_limits_preserve_ordinary_reader_actions() {
    let mut source = reader(&vec![b'x'; MAX_REGEX_SOURCE_BYTES + 1]);
    source.search(1, "x", 1, 16, || false).unwrap();
    assert_eq!(source.search_regex_page(2, "x+", 0, 1, u64::MAX,
        || false).err(), Some(ReaderSessionError::RegexSourceLimit));
    assert_eq!(source.accepted_generation(), Some(1));
    assert!(source.hit_range(1, 0).is_ok());
    let mut source = reader(&vec![b'x'; 20 * 1024]);
    source.search(1, "x", 1, 16, || false).unwrap();
    assert_eq!(source.search_regex_page(2, "x+", 0, 1, u64::MAX,
        || false).err(), Some(ReaderSessionError::RegexMatchLimit));
    assert_eq!(source.accepted_generation(), Some(1));
    assert!(source.hit_window(1, 0, 16, || false).is_ok());
    let mut source = reader(b"id1\xff");
    assert_eq!(source.search_regex_page(1, "id1", 0, 1, 64,
        || false).err(), Some(ReaderSessionError::RegexUnsupportedText));
    assert_eq!(source.accepted_generation(), None);
}

#[test]
fn empty_later_pages_and_zero_row_counts_keep_exact_totals() {
    let mut source = reader(b"id1 id22 id333");
    let count = json(&source.search_regex_page(1, r"id\d+", 1, 0, 64, || false).unwrap());
    assert_eq!(count.get("matches_seen").number(), 3);
    assert_eq!(count.get("skipped_matches").number(), 1);
    assert!(count.get("has_more_matches").flag());
    assert!(count.get("hits").array().is_empty());
    let end = json(&source.search_regex_page(2, r"id\d+", 3, 4, 64, || false).unwrap());
    assert_eq!(end.get("matches_seen").number(), 3);
    assert_eq!(end.get("skipped_matches").number(), 3);
    assert!(!end.get("has_more_matches").flag());
    assert!(end.get("hits").array().is_empty());
    let mut empty = reader(b"");
    let found = json(&empty.search_regex_page(1, "a+", 0, 1, 0, || false).unwrap());
    assert!(found.get("search_complete").flag());
    assert_eq!(found.get("matches_seen").number(), 0);
    assert_eq!(found.get("scanned_bytes").number(), 0);
}

#[test]
fn wire_bounded_pages_reach_every_long_match_without_losing_counts() {
    let bytes = format!("{}\n", "x".repeat(4096)).repeat(120).into_bytes();
    let mut source = reader(&bytes);
    let first = json(&source.search_regex_page(1, "x+", 0, 4096,
        bytes.len() as u64, || false).unwrap());
    let kept = first.get("retained_hits").number();
    assert!(kept > 0 && kept < 120);
    assert_eq!(first.get("retained_limit").number(), kept);
    assert_eq!(first.get("matches_seen").number(), 120);
    assert!(first.get("has_more_matches").flag());
    assert!(first.get("search_complete").flag());
    let second = json(&source.search_regex_page(2, "x+", kept, 4096,
        bytes.len() as u64, || false).unwrap());
    assert_eq!(second.get("matches_seen").number(), 120);
    assert_eq!(second.get("retained_hits").number() + kept, 120);
    assert!(!second.get("has_more_matches").flag());
    assert_eq!(second.get("hits").array()[0].get("occurrence_id").number(), kept + 1);
    assert_eq!(source.hit_range(2, 0).unwrap().start().get(), kept * 4097);
}
