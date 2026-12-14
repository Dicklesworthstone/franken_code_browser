#![forbid(unsafe_code)]

//! Large retained Regex searches must earn complete coverage while keeping
//! immutable source authority, exact witnesses and the existing work limits.
mod support;
use std::{fs, path::Path};
use fcb::{ArenaOwnerId, ByteLength};
use fcb::search::StreamReadError;
use fcb::search::regex::{DEFAULT_REGEX_TRANSITIONS, MAX_REGEX_SOURCE_BYTES, RegexError};
use fcb_core::{ResourceAllocationId, ResourceBudget, ResourcePool};
use fcb_app::{EXIT_OK, host::{HostResponse, reader::{MAX_READER_SOURCE_BYTES,
    ReaderSession, ReaderSessionError}}};
use support::{Json, parse};

fn owner(value: u64) -> ArenaOwnerId { ArenaOwnerId::new(value).unwrap() }
fn reader(bytes: &[u8]) -> ReaderSession {
    ReaderSession::from_bytes(owner(9791), Path::new("large-retained-regex.txt"),
        bytes, || false).unwrap()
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
fn assert_complete(found: &Json, bytes: usize, matches: u64) {
    assert_eq!(found.get("mode").text(), "decoded-text-regex");
    assert_eq!(found.get("state").text(), "complete-observed-input");
    assert!(found.get("search_complete").flag());
    assert!(found.get("match_count_complete").flag());
    assert_eq!(found.get("scanned_bytes").number(), bytes as u64);
    assert_eq!(found.get("matches_seen").number(), matches);
    assert_eq!(found.get("transition_limit").number(), DEFAULT_REGEX_TRANSITIONS);
    assert!(found.get("transitions").number() <= DEFAULT_REGEX_TRANSITIONS);
    assert_eq!(found.get("additional_source_bytes_read").number(), 0);
}

#[test]
fn large_utf8_utf16_pages_cross_read_boundaries_and_keep_exact_witnesses() {
    let mut prefix = String::from("\u{feff}");
    prefix.push_str(&" ".repeat(MAX_REGEX_SOURCE_BYTES + 16 * 1024 - 5));
    let first = "αid123😀";
    let second = "id9\0\u{feff}END";
    let second_prefix = format!("{prefix}{first}{}", " ".repeat(16 * 1024 + 1));
    let text = format!("{second_prefix}{second}\r\n");
    let pattern = "αid[0-9]{1,3}😀|id[0-9]\\0\u{feff}END";
    for encoding in 0..3 {
        let bytes = encoded(&text, encoding);
        assert!(bytes.len() > MAX_REGEX_SOURCE_BYTES);
        let mut source = reader(&bytes);
        let identity = json(&source.info(|| false).unwrap());
        for (page, (before, spelling)) in [(&prefix, first), (&second_prefix, second)]
            .into_iter().enumerate() {
            let generation = page as u64 + 1;
            let response = source.search_regex_page(generation, pattern, page as u64,
                1, bytes.len() as u64, || false).unwrap();
            assert_eq!(response.exit_code(), EXIT_OK);
            let found = json(&response);
            assert_complete(&found, bytes.len(), 2);
            assert_eq!(found.get("skipped_matches").number(), page as u64);
            assert_eq!(found.get("has_more_matches").flag(), page == 0);
            assert_eq!(found.get("hits").array().len(), 1);
            let hit = &found.get("hits").array()[0];
            let start = encoded(before, encoding).len() as u64;
            let witness = encoded(spelling, encoding);
            assert_eq!(hit.get("occurrence_id").number(), generation);
            assert_eq!(hit.get("original_range").get("start").number(), start);
            assert_eq!(hit.get("original_range").get("end").number(), start + witness.len() as u64);
            assert_eq!(hit.get("matched_text").text(), spelling);
            assert_eq!(hit.get("original_hex").text(), hex(&witness));
            let selected = json(&source.hit_window(generation, 0, 128, || false).unwrap());
            assert_eq!(selected.get("selection").get("original_hex").text(), hex(&witness));
            assert_eq!(selected.get("additional_source_bytes_read").number(), 0);
            let copied = json(&source.copy_hit(generation, 0, || false).unwrap());
            assert_eq!(copied.get("original_hex").text(), hex(&witness));
            assert_eq!(copied.get("additional_source_bytes_read").number(), 0);
            for field in ["owner", "file_id", "source_revision"] {
                assert_eq!(selected.get(field), identity.get(field));
            }
        }
        let count = json(&source.search_regex_page(3, pattern, 1, 0,
            bytes.len() as u64, || false).unwrap());
        assert_complete(&count, bytes.len(), 2);
        assert_eq!(count.get("skipped_matches").number(), 1);
        assert!(count.get("hits").array().is_empty());
        assert!(count.get("has_more_matches").flag());
        let end = json(&source.search_regex_page(4, pattern, 2, 1,
            bytes.len() as u64, || false).unwrap());
        assert_complete(&end, bytes.len(), 2);
        assert!(end.get("hits").array().is_empty());
        assert!(!end.get("has_more_matches").flag());
        assert_eq!(source.capture_sha256().to_hex(), identity.get("capture_sha256").text());
        assert_eq!(source.capture().bytes(), bytes);
    }
}

#[test]
fn finite_regex_reaches_the_true_end_of_the_full_retained_source_limit() {
    let mut bytes = vec![b' '; MAX_READER_SOURCE_BYTES];
    let tail = b"tail12\r\n";
    let start = bytes.len() - tail.len();
    bytes[start..].copy_from_slice(tail);
    let mut source = reader(&bytes);
    let found = json(&source.search_regex_page(1, r"tail[0-9]{2}\r?\n$", 0, 1,
        bytes.len() as u64, || false).unwrap());
    assert_complete(&found, MAX_READER_SOURCE_BYTES, 1);
    assert_eq!(found.get("hits").array()[0].get("original_range").get("start").number(), start as u64);
    assert_eq!(found.get("hits").array()[0].get("original_range").get("end").number(), bytes.len() as u64);
    assert_eq!(found.get("hits").array()[0].get("matched_text").text(), "tail12\r\n");
    assert_eq!(json(&source.copy_hit(1, 0, || false).unwrap()).get("original_hex").text(), hex(tail));
}

#[test]
fn utf16_decoded_expansion_uses_the_same_finite_width_search() {
    let text = format!("\u{feff}{} marker7", "界".repeat(MAX_REGEX_SOURCE_BYTES / 3 + 17));
    assert!(text.len() > MAX_REGEX_SOURCE_BYTES);
    for encoding in 1..3 {
        let bytes = encoded(&text, encoding);
        assert!(bytes.len() < MAX_REGEX_SOURCE_BYTES);
        let mut source = reader(&bytes);
        let found = json(&source.search_regex_page(1, "marker[0-9]", 0, 1,
            bytes.len() as u64, || false).unwrap());
        assert_complete(&found, bytes.len(), 1);
        let start = encoded(&text[..text.find("marker7").unwrap()], encoding).len() as u64;
        assert_eq!(source.hit_range(1, 0).unwrap().start().get(), start);
        assert_eq!(found.get("hits").array()[0].get("original_hex").text(), hex(&encoded("marker7", encoding)));
        assert_eq!(source.search_regex_page(2, "marker[0-9]+", 0, 1,
            bytes.len() as u64, || false).err(), Some(ReaderSessionError::RegexSourceLimit));
        assert_eq!(source.accepted_generation(), Some(1));
        assert_eq!(json(&source.copy_hit(1, 0, || false).unwrap()).get("original_hex").text(),
            hex(&encoded("marker7", encoding)));
    }
}

#[test]
fn rejected_large_queries_preserve_the_previous_selection_and_consume_generations() {
    let mut bytes = vec![b' '; MAX_REGEX_SOURCE_BYTES + 64];
    bytes[..4].copy_from_slice(b"kept");
    let mut source = reader(&bytes);
    source.search(1, "kept", 1, 16, || false).unwrap();
    let accepted = source.hit_range(1, 0).unwrap();
    for (generation, pattern, allowance, expected) in [
        (2, "kept.*", bytes.len() as u64, ReaderSessionError::RegexSourceLimit),
        (3, "kept", bytes.len() as u64 - 1, ReaderSessionError::RegexByteLimit),
        (4, "[", bytes.len() as u64, ReaderSessionError::Regex(RegexError::Syntax)),
    ] {
        assert_eq!(source.search_regex_page(generation, pattern, 0, 1,
            allowance, || false).err(), Some(expected));
        assert_eq!(source.accepted_generation(), Some(1));
        assert_eq!(source.hit_range(1, 0).unwrap(), accepted);
        assert_eq!(source.search_regex_page(generation, "kept", 0, 1,
            bytes.len() as u64, || false).err(), Some(ReaderSessionError::StaleQuery));
    }
    assert_eq!(source.search_regex_page(5, "kept", 0, 1,
        bytes.len() as u64, || true).err(), Some(ReaderSessionError::Canceled));
    let mut checkpoints = 0;
    assert_eq!(source.search_regex_page(6, "kept", 0, 1,
        bytes.len() as u64, || { checkpoints += 1; checkpoints >= 1000 }).err(),
        Some(ReaderSessionError::Canceled));
    assert!(checkpoints >= 1000, "cancel after the scan has started");
    assert_eq!(source.accepted_generation(), Some(1));
    assert_eq!(source.hit_range(1, 0).unwrap(), accepted);
    assert_eq!(json(&source.copy_hit(1, 0, || false).unwrap()).get("original_hex").text(), "6b657074");
    assert_eq!(source.capture().bytes(), bytes);
}

#[test]
fn finite_patterns_keep_the_existing_work_limit_and_do_not_publish_prefix_hits() {
    let bytes = vec![b'x'; MAX_REGEX_SOURCE_BYTES + 1];
    let mut source = reader(&bytes);
    source.search(1, "x", 1, 16, || false).unwrap();
    assert_eq!(source.search_regex_page(2, "x{128}", 0, 1,
        bytes.len() as u64, || false).err(), Some(ReaderSessionError::RegexWorkLimit));
    assert_eq!(source.accepted_generation(), Some(1));
    assert_eq!(json(&source.copy_hit(1, 0, || false).unwrap()).get("original_hex").text(), "78");
}

#[test]
fn malformed_tail_cannot_turn_a_large_prefix_match_into_complete_coverage() {
    let text = format!("\u{feff}hit1 {}", " ".repeat(MAX_REGEX_SOURCE_BYTES));
    for encoding in 0..3 {
        let mut bytes = encoded(&text, encoding);
        match encoding {
            0 => bytes.push(0xff),
            1 => bytes.extend_from_slice(&0xd800u16.to_le_bytes()),
            2 => bytes.extend_from_slice(&0xd800u16.to_be_bytes()),
            _ => unreachable!(),
        }
        let mut source = reader(&bytes);
        source.search(1, "hit1", 1, 32, || false).unwrap();
        assert_eq!(source.search_regex_page(2, "hit[0-9]", 0, 1,
            bytes.len() as u64, || false).err(), Some(ReaderSessionError::RegexUnsupportedText));
        assert_eq!(source.accepted_generation(), Some(1));
        assert_eq!(json(&source.copy_hit(1, 0, || false).unwrap()).get("original_hex").text(),
            hex(&encoded("hit1", encoding)));
    }
}

#[test]
fn a_pinned_large_regex_source_survives_path_replacement_and_parent_close() {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("fcb-large-reader-regex-{}-{now}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let path = root.join("source.txt");
    let bytes = format!("{} retained42", " ".repeat(MAX_REGEX_SOURCE_BYTES + 1)).into_bytes();
    fs::write(&path, &bytes).unwrap();
    let original = ReaderSession::open(owner(9792), &path, bytes.len(), || false).unwrap();
    let digest = original.capture_sha256();
    let pointer = original.capture().bytes().as_ptr();
    // A directory at the old path makes a fresh regular-file read impossible.
    fs::rename(&path, root.join("moved.txt")).unwrap();
    fs::create_dir(&path).unwrap();
    let mut pinned = original.fork(owner(9793), || false).unwrap();
    drop(original);
    assert_eq!(pinned.capture().bytes().as_ptr(), pointer);
    let found = json(&pinned.search_regex_page(1, "retained[0-9]{2}", 0, 1,
        bytes.len() as u64, || false).unwrap());
    assert_complete(&found, bytes.len(), 1);
    assert_eq!(json(&pinned.copy_hit(1, 0, || false).unwrap()).get("original_hex").text(), hex(b"retained42"));
    let info = json(&pinned.info(|| false).unwrap());
    assert_eq!(info.get("initial_source_bytes_read").number(), 0);
    assert_eq!(info.get("initial_read_calls").number(), 0);
    assert_eq!(info.get("additional_source_bytes_read").number(), 0);
    assert_eq!(pinned.capture_sha256(), digest);
}

#[test]
fn aggregate_admission_failure_keeps_old_hits_and_releases_temporary_work() {
    let pool = ResourcePool::new(ByteLength::new(32 * 1024 * 1024)).unwrap();
    let bytes = format!("kept{}", " ".repeat(MAX_REGEX_SOURCE_BYTES)).into_bytes();
    let mut source = ReaderSession::from_bytes_in_pool(owner(9794), Path::new("retained.txt"),
        &bytes, &pool, || false).unwrap();
    source.search(1, "kept", 1, 16, || false).unwrap();
    let before = pool.accounting().reserved();
    let other = ResourceBudget::new_in_pool(owner(9795), ByteLength::new(32 * 1024 * 1024), &pool).unwrap();
    let pressure = other.try_reserve_managed(owner(9795), ResourceAllocationId::new(1).unwrap(),
        pool.accounting().ordinary_available()).unwrap();
    assert_eq!(source.search_regex_page(2, "kept", 0, 1,
        bytes.len() as u64, || false).err(), Some(ReaderSessionError::Stream(StreamReadError::ResourceDenied)));
    assert_eq!(source.accepted_generation(), Some(1));
    assert!(source.hit_range(1, 0).is_ok());
    drop(pressure);
    assert_eq!(pool.accounting().reserved(), before);
    let found = json(&source.search_regex_page(3, "kept", 0, 1,
        bytes.len() as u64, || false).unwrap());
    assert_complete(&found, bytes.len(), 1);
    drop(source);
    assert_eq!(pool.accounting().reserved().get(), 0);
}
