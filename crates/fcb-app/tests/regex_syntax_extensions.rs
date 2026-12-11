#![forbid(unsafe_code)]

//! Exercise the shared regex grammar through real CLI, retained reader, and
//! progressive workspace entrypoints, including their original-byte authority.

use std::{ffi::OsString, fs, io::{self, Cursor, Read}, path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering}};

use fcb_app::host::{catalog_session::{CatalogRegexSearchOptions, CatalogRegexSearchSession,
    MAX_CATALOG_REGEX_STEPS}, reader::{ReaderSession, ReaderSessionError}};
use fcb_core::ArenaOwnerId;

fn owner(value: u64) -> ArenaOwnerId { ArenaOwnerId::new(value).unwrap() }
fn utf16(text: &str, little: bool) -> Vec<u8> {
    let mut bytes = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&if little { unit.to_le_bytes() } else { unit.to_be_bytes() });
    }
    bytes
}
fn cli(arguments: &[&str], input: &[u8]) -> (u8, String) {
    let arguments: Vec<OsString> = arguments.iter().map(OsString::from).collect();
    let mut out = Vec::new(); let mut err = Vec::new();
    let exit = fcb_app::run(&arguments, &mut Cursor::new(input), &mut out, &mut err, || false);
    assert!(err.is_empty(), "{}", String::from_utf8_lossy(&err));
    (exit, String::from_utf8(out).unwrap())
}
fn fixture() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let path = std::env::temp_dir().join(format!("fcb-regex-syntax-{}-{}-{}",
        std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
        NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&path).unwrap(); path
}

#[test]
fn cli_counted_groups_page_exact_utf8_and_utf16_original_ranges() {
    let text = "😀 id12! id123! id7! id1234!";
    let arguments = ["search", "--stdin", "--regex", "(?:id[0-9]{2,3})!",
        "--skip-matches", "1", "--limit", "1", "--json"];
    for (bytes, start, end) in [(text.as_bytes().to_vec(), 11, 17),
        (utf16(text, true), 20, 32), (utf16(text, false), 20, 32)] {
        let (exit, report) = cli(&arguments, &bytes);
        assert_eq!(exit, fcb_app::EXIT_PARTIAL, "{report}");
        assert!(report.contains("\"whole_file_complete\":true"), "{report}");
        assert!(report.contains("\"match_count_complete\":true"));
        assert!(report.contains("\"matches_seen\":\"2\""));
        assert!(report.contains("\"stored_hits\":\"1\""));
        assert!(report.contains("\"occurrence_id\":\"2\""));
        assert!(report.contains(&format!("\"original_range\":{{\"start\":\"{start}\",\"end\":\"{end}\"}}")));
        assert!(report.contains("\"window_utf8_range\":{\"start\":\"11\",\"end\":\"17\"}"));
        assert!(report.contains("\"has_more_matches\":false"));
    }
    // The trailing delimiter is required: shorter and longer identifiers do
    // not become successful prefix matches merely because repetition is bounded.
    let (exit, report) = cli(&["search", "--stdin", "--regex", "(?:id[0-9]{2,3})!", "--json"], b"id7! id1234!");
    assert_eq!(exit, fcb_app::EXIT_NO_MATCH, "{report}");
    assert!(report.contains("\"matches_seen\":\"0\""));
}

#[test]
fn cli_invalid_counts_are_rejected_before_stdin_is_read() {
    struct UnreadInput;
    impl Read for UnreadInput {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            panic!("invalid regex must not consume stdin")
        }
    }
    for (pattern, code) in [("id{3,2}", "REGEX_SYNTAX"), ("id{2", "REGEX_SYNTAX"),
        ("(?:id){1000000}", "REGEX_STATE_LIMIT"), ("(?:id){0}", "REGEX_NULLABLE_PATTERN")] {
        let arguments: Vec<OsString> = ["search", "--stdin", "--regex", pattern, "--json"]
            .iter().map(OsString::from).collect();
        let mut out = Vec::new(); let mut err = Vec::new();
        let exit = fcb_app::run(&arguments, &mut UnreadInput, &mut out, &mut err, || false);
        let report = String::from_utf8(out).unwrap();
        assert_eq!(exit, fcb_app::EXIT_ERROR, "{report}");
        assert!(report.contains(&format!("\"code\":\"{code}\"")), "{report}");
    }
    let (exit, report) = cli(&["search", "--stdin", "--regex", "^(?:id){2}$", "--json"], b"idid");
    assert_eq!(exit, fcb_app::EXIT_OK, "{report}");
    assert!(report.contains("\"matches_seen\":\"1\""));
}

#[test]
fn retained_counted_queries_preserve_capture_and_hits_when_replacements_fail() {
    let mut original = utf16("😀 id12! id123! id7! id1234!", true);
    let length = original.len() as u64;
    let mut reader = ReaderSession::from_bytes(owner(79601), Path::new("supplied-counted.txt"),
        &original, || false).unwrap();
    original.fill(0);
    let pattern = "(?:id[0-9]{2,3})!";
    let accepted = reader.search_regex_page(1, pattern, 0, 1, length, || false).unwrap();
    assert!(accepted.as_str().contains("\"matches_seen\":\"2\""));
    assert!(accepted.as_str().contains("\"matched_text\":\"id12!\""));
    assert!(accepted.as_str().contains("\"original_range\":{\"start\":\"8\",\"end\":\"18\"}"));
    assert!(accepted.as_str().contains("\"original_hex\":\"69006400310032002100\""));

    for (generation, invalid, code) in [(2, "id{3,2}", "REGEX_SYNTAX"),
        (3, "(?:id){1000000}", "REGEX_STATE_LIMIT"), (4, "(?:id){0}", "REGEX_NULLABLE_PATTERN")] {
        let error = reader.search_regex_page(generation, invalid, 0, 1, length, || false)
            .err().expect("invalid pattern must be rejected");
        assert_eq!(error.to_string(), code);
        assert_eq!(reader.accepted_generation(), Some(1));
        let copy = reader.copy_hit(1, 0, || false).unwrap();
        assert!(copy.as_str().contains("\"original_hex\":\"69006400310032002100\""));
    }
    assert!(matches!(reader.search_regex_page(5, pattern, 0, 1, length, || true),
        Err(ReaderSessionError::Canceled)));
    assert!(matches!(reader.search_regex_page(6, pattern, 0, 1, length - 1, || false),
        Err(ReaderSessionError::RegexByteLimit)));
    assert_eq!(reader.accepted_generation(), Some(1));
    assert_eq!(reader.hit_range(1, 0).unwrap().start().get(), 8);
    let last = reader.search_regex_page(7, pattern, 1, 1, length, || false).unwrap();
    assert!(last.as_str().contains("\"occurrence_id\":\"2\""));
    assert!(last.as_str().contains("\"original_range\":{\"start\":\"20\",\"end\":\"32\"}"));
    assert!(last.as_str().contains("\"matched_text\":\"id123!\""));
    assert!(last.as_str().contains("\"has_more_matches\":false"));
    assert!(matches!(reader.copy_hit(1, 0, || false), Err(ReaderSessionError::StaleQuery)));
    let selected = reader.hit_window(7, 0, 32, || false).unwrap();
    assert!(selected.as_str().contains("\"additional_source_bytes_read\":\"0\""));
    let copy = reader.copy_hit(7, 0, || false).unwrap();
    assert!(copy.as_str().contains("\"original_hex\":\"690064003100320033002100\""));
}

#[test]
fn workspace_and_progressive_counted_groups_activate_the_original_capture() {
    let root = fixture();
    let original = utf16("😀 ab abab ababab", false);
    let path = root.join("source.txt");
    fs::write(&path, &original).unwrap();
    fs::write(root.join("near-miss.txt"), b"ab a").unwrap();
    let pattern = "(?:ab){2,}";
    let (exit, report) = cli(&["search", root.to_str().unwrap(), "--workspace", "--regex", pattern,
        "--skip-matches", "1", "--limit", "1", "--json"], b"");
    assert_eq!(exit, fcb_app::EXIT_PARTIAL, "{report}");
    assert!(report.contains("\"match_count_complete\":true"));
    assert!(report.contains("\"matches_seen\":\"2\""));
    assert!(report.contains("\"scope_occurrence_id\":\"2\""));
    assert!(report.contains("\"original_range\":{\"start\":\"24\",\"end\":\"36\"}"));

    let options = CatalogRegexSearchOptions { start_after: 1, max_matches: 1, ..Default::default() };
    let mut session = CatalogRegexSearchSession::open(owner(79610), &root, 17, pattern, options, || false).unwrap();
    let mut completed = None;
    for revision in 1..128 {
        let response = session.advance(17, revision, MAX_CATALOG_REGEX_STEPS, || false).unwrap();
        if response.as_str().contains("\"terminal\":true") {
            assert!(response.as_str().contains("\"search_complete\":true"), "{}", response.as_str());
            assert!(response.as_str().contains("\"matches_seen\":\"2\""));
            assert!(response.as_str().contains("\"retained_hits\":\"1\""));
            completed = Some(revision + 1); break;
        }
    }
    let revision = completed.expect("two small files must finish within the bounded advance calls");
    let page = session.page(17, revision, 0, 1, || false).unwrap();
    assert!(page.as_str().contains("\"occurrence_id\":\"2\""));
    assert!(page.as_str().contains("\"original_range\":{\"start\":\"24\",\"end\":\"36\"}"));
    assert!(page.as_str().contains("\"matched_text\":\"ababab\""));
    assert!(page.as_str().contains("\"original_hex\":\"006100620061006200610062\""));

    fs::write(&path, b"changed after search").unwrap();
    let (mut reader, activation) = session.open_hit_reader(owner(79611), 17, revision, 0, || false).unwrap();
    assert!(activation.as_str().contains("\"activation_source\":\"retained-search-capture\""));
    assert!(activation.as_str().contains("\"additional_source_bytes_read\":\"0\""));
    assert_eq!(reader.capture().bytes(), original.as_slice());
    let selected = reader.search_regex_page(1, pattern, 1, 1, original.len() as u64, || false).unwrap();
    assert!(selected.as_str().contains("\"original_range\":{\"start\":\"24\",\"end\":\"36\"}"));
    let copy = reader.copy_hit(1, 0, || false).unwrap();
    assert!(copy.as_str().contains("\"original_hex\":\"006100620061006200610062\""));
}

#[test]
fn retained_word_boundaries_use_ascii_membership_and_exact_original_ranges() {
    let text = "écat😀 xcaty cat_ _cat cat";
    for (index, (bytes, first, last, inner)) in [
        (text.as_bytes().to_vec(), (2, 5), (26, 29), (11, 14)),
        (utf16(text, true), (4, 10), (48, 54), (18, 24)),
        (utf16(text, false), (4, 10), (48, 54), (18, 24)),
    ].into_iter().enumerate() {
        let mut reader = ReaderSession::from_bytes(owner(79620 + index as u64),
            Path::new("boundary-source.txt"), &bytes, || false).unwrap();
        let page = reader.search_regex_page(1, r"\bcat\b", 0, 1, bytes.len() as u64, || false).unwrap();
        // Non-ASCII letters and emoji are nonword neighbors, consistently with
        // the engine's ASCII \w; underscores and ASCII letters remain word.
        assert!(page.as_str().contains("\"matches_seen\":\"2\""), "{}", page.as_str());
        assert!(page.as_str().contains("\"matched_text\":\"cat\""));
        let range = reader.hit_range(1, 0).unwrap();
        assert_eq!((range.start().get(), range.end().get()), first);
        let page = reader.search_regex_page(2, r"\bcat\b", 1, 1, bytes.len() as u64, || false).unwrap();
        assert!(page.as_str().contains("\"occurrence_id\":\"2\""));
        assert!(page.as_str().contains("\"has_more_matches\":false"));
        let range = reader.hit_range(2, 0).unwrap();
        assert_eq!((range.start().get(), range.end().get()), last);
        let page = reader.search_regex_page(3, r"\Bcat\B", 0, 8, bytes.len() as u64, || false).unwrap();
        assert!(page.as_str().contains("\"matches_seen\":\"1\""), "{}", page.as_str());
        let range = reader.hit_range(3, 0).unwrap();
        assert_eq!((range.start().get(), range.end().get()), inner);
        let before = reader.copy_hit(3, 0, || false).unwrap();
        let error = reader.search_regex_page(4, r"\b", 0, 8, bytes.len() as u64, || false)
            .err().expect("zero-width-only patterns must be refused");
        assert_eq!(error.to_string(), "REGEX_NULLABLE_PATTERN");
        assert_eq!(reader.accepted_generation(), Some(3));
        let after = reader.copy_hit(3, 0, || false).unwrap();
        assert_eq!(before.as_str(), after.as_str());
    }
}

#[test]
fn cli_multiline_and_dot_all_scopes_preserve_crlf_and_original_byte_ranges() {
    let text = "heading\r\nBEGIN\r\nα\r\nEND\r\ntail";
    for (bytes, start, end) in [(text.as_bytes().to_vec(), 9, 24), (utf16(text, true), 20, 48)] {
        for pattern in [r"(?ms)^BEGIN\r?\n.*^END\r?$", r"(?m:^BEGIN\r?\n(?s:.*)^END\r?$)"] {
            let (exit, report) = cli(&["search", "--stdin", "--regex", pattern, "--json"], &bytes);
            assert_eq!(exit, fcb_app::EXIT_OK, "{report}");
            assert!(report.contains("\"matches_seen\":\"1\""));
            assert!(report.contains("\"match_count_complete\":true"));
            assert!(report.contains(&format!("\"original_range\":{{\"start\":\"{start}\",\"end\":\"{end}\"}}")));
            assert!(report.contains("\"window_utf8_range\":{\"start\":\"9\",\"end\":\"24\"}"));
        }
        for pattern in [r"(?m-s)^BEGIN\r?\n.*^END\r?$",
            r"(?ms)^BEGIN\r?\n(?-s:.*)^END\r?$",
            r"(?ms)^BEGIN\r?\n.*(?-m:^END\r?$)",
            r"(?ms)^BEGIN\r?\n.*(?-m)^END\r?$", r"(?m)^END$"] {
            let (exit, report) = cli(&["search", "--stdin", "--regex", pattern, "--json"], &bytes);
            assert_eq!(exit, fcb_app::EXIT_NO_MATCH, "{pattern}: {report}");
            assert!(report.contains("\"matches_seen\":\"0\""));
            assert!(report.contains("\"match_count_complete\":true"));
        }
    }
}

#[test]
fn progressive_multiline_boundary_matches_activate_a_retained_utf16_capture() {
    let root = fixture();
    let original = utf16("heading\r\nBEGIN\r\nα\r\nEND\r\ntail", false);
    let path = root.join("block.txt");
    fs::write(&path, &original).unwrap();
    fs::write(root.join("near-miss.txt"), b"BEGIN\nmissing terminator").unwrap();
    let pattern = r"(?ms)^\bBEGIN\b\r?\n.*^\bEND\b\r?$";
    let mut session = CatalogRegexSearchSession::open(owner(79630), &root, 19, pattern,
        CatalogRegexSearchOptions { max_matches: 1, ..Default::default() }, || false).unwrap();
    let mut completed = None;
    for revision in 1..128 {
        let response = session.advance(19, revision, MAX_CATALOG_REGEX_STEPS, || false).unwrap();
        if response.as_str().contains("\"terminal\":true") {
            assert!(response.as_str().contains("\"search_complete\":true"), "{}", response.as_str());
            assert!(response.as_str().contains("\"matches_seen\":\"1\""));
            completed = Some(revision + 1); break;
        }
    }
    let revision = completed.expect("the bounded workspace must finish");
    let page = session.page(19, revision, 0, 1, || false).unwrap();
    assert!(page.as_str().contains("\"original_range\":{\"start\":\"20\",\"end\":\"48\"}"));
    assert!(page.as_str().contains("\"matched_text\":\"BEGIN\\r\\nα\\r\\nEND\\r\""));
    assert!(page.as_str().contains("\"original_hex\":\"0042004500470049004e000d000a03b1000d000a0045004e0044000d\""));
    fs::write(&path, b"changed after search").unwrap();
    let (mut reader, activation) = session.open_hit_reader(owner(79631), 19, revision, 0, || false).unwrap();
    assert_eq!(reader.capture().bytes(), original.as_slice());
    assert!(activation.as_str().contains("\"activation_source\":\"retained-search-capture\""));
    assert!(activation.as_str().contains("\"additional_source_bytes_read\":\"0\""));
    let found = reader.search_regex_page(1, pattern, 0, 1, original.len() as u64, || false).unwrap();
    assert!(found.as_str().contains("\"matches_seen\":\"1\""));
    let copy = reader.copy_hit(1, 0, || false).unwrap();
    assert!(copy.as_str().contains("\"original_range\":{\"start\":\"20\",\"end\":\"48\"}"));
    assert!(copy.as_str().contains("\"original_hex\":\"0042004500470049004e000d000a03b1000d000a0045004e0044000d\""));
}
