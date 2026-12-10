#![forbid(unsafe_code)]
#![cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]

mod support;
#[path = "support/saved_desk.rs"] mod saved_fixture;
use std::{ffi::OsString, io::{self, Read}, path::Path};
use fcb_app::{run, EXIT_ERROR, EXIT_NO_MATCH, EXIT_OK, EXIT_PARTIAL};
use saved_fixture::{entry, Fixture};
use support::{parse, Json};

struct NoInput;
impl Read for NoInput {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> { panic!("offline search used stdin") }
}
fn search(path: &Path, pattern: &str, options: &[&str]) -> (u8, Json) {
    let mut args: Vec<OsString> = vec!["snapshot".into(), "search".into(), path.into(),
        "--json".into(), "--regex".into(), pattern.into()];
    args.extend(options.iter().map(OsString::from));
    let mut out = Vec::new(); let mut err = Vec::new();
    let exit = run(&args, &mut NoInput, &mut out, &mut err, || false);
    assert!(err.is_empty(), "{}", String::from_utf8_lossy(&err));
    (exit, parse(&out).unwrap())
}

#[test]
fn scoped_saved_regex_paginates_original_bytes_without_a_live_project() {
    let wide: Vec<_> = [0xfe, 0xff].into_iter()
        .chain("😀id33 id444".encode_utf16().flat_map(u16::to_be_bytes)).collect();
    let f = Fixture::new(&[entry(b"src/a", b"id1 id22"), entry(b"src/b", &wide),
        entry(b"src2/sibling", b"id999")], true);
    let pattern = "id[0-9]+";
    let (exit, page) = search(&f.path, pattern, &["--directory", "src", "--skip-matches", "1", "--limit", "2", "--count-all"]);
    assert_eq!(exit, EXIT_OK);
    assert!(!page.get("live_roots_accessed").flag());
    assert_eq!(page.get("matches_seen").number(), 4);
    assert!(page.get("match_count_complete").flag() && page.get("truncated").flag());
    assert_eq!(page.get("next_match_offset").number(), 3);
    let hit = &page.get("hits").array()[1];
    assert_eq!(hit.get("scope_occurrence_id").number(), 3);
    assert_eq!(hit.get("occurrence_id").number(), 1);
    assert_eq!(hit.get("source_digest").text().len(), 64);
    assert_eq!(hit.get("original_range").get("start").number(), 6);
    assert_eq!(hit.get("original_range").get("end").number(), 14);
    assert_eq!(hit.get("decoded_utf8_range").get("start").number(), 4);
    let (exit, last) = search(&f.path, pattern, &["--directory", "src", "--skip-matches", "3", "--limit", "2"]);
    assert_eq!(exit, EXIT_PARTIAL);
    assert_eq!(last.get("snapshot_digest"), page.get("snapshot_digest"));
    assert_eq!(last.get("next_match_offset"), &Json::Null);
    assert_eq!(last.get("hits").array()[0].get("scope_occurrence_id").number(), 4);
    let (exit, count) = search(&f.path, pattern, &["--member", "src/b", "--count-all", "--limit", "0"]);
    assert_eq!(exit, EXIT_OK);
    assert_eq!(count.get("matches_seen").number(), 2);
    assert!(count.get("hits").array().is_empty());
    assert_eq!(count.get("next_match_offset"), &Json::Null);
    assert_eq!(search(&f.path, "^absent$", &["--directory", "src"]).0, EXIT_NO_MATCH);
}

#[test]
fn counted_groups_search_saved_utf16_with_original_member_identity() {
    let wide: Vec<_> = [0xff, 0xfe].into_iter()
        .chain("😀 id1 id22 ref333".encode_utf16().flat_map(u16::to_le_bytes)).collect();
    let f = Fixture::new(&[entry(b"src/a", &wide), entry(b"outside", b"id99")], true);
    let (exit, page) = search(&f.path, r"(?:id|ref)\d{2,3}",
        &["--member", "src/a", "--skip-matches", "1", "--limit", "1", "--count-all"]);
    assert_eq!(exit, EXIT_OK);
    assert!(!page.get("live_roots_accessed").flag());
    assert_eq!(page.get("matches_seen").number(), 2);
    assert!(page.get("match_count_complete").flag());
    let hit = &page.get("hits").array()[0];
    assert_eq!(hit.get("occurrence_id").number(), 2);
    assert_eq!(hit.get("original_range").get("start").number(), 26);
    assert_eq!(hit.get("original_range").get("end").number(), 38);
    assert_eq!(hit.get("source_digest").text().len(), 64);
    assert_eq!(page.get("next_match_offset"), &Json::Null);
}

#[test]
fn multiline_word_assertions_keep_saved_member_and_original_byte_identity() {
    let text = "😀\r\nitem é\r\nitems bad\nitem 二\n";
    let wide: Vec<_> = [0xfe, 0xff].into_iter()
        .chain(text.encode_utf16().flat_map(u16::to_be_bytes)).collect();
    let f = Fixture::new(&[entry(b"src/a", &wide)], true);
    let (exit, page) = search(&f.path, r"(?m)^\bitem\b[^\r\n]*\r?$", &["--count-all"]);
    assert_eq!(exit, EXIT_OK);
    assert!(!page.get("live_roots_accessed").flag());
    assert_eq!(page.get("matches_seen").number(), 2);
    assert!(page.get("match_count_complete").flag());
    for (hit, spelling) in page.get("hits").array().iter().zip(["item é\r", "item 二"]) {
        let start = text.find(spelling).unwrap(); let end = start + spelling.len();
        assert_eq!(hit.get("original_range").get("start").number(),
            2 + (text[..start].encode_utf16().count() * 2) as u64);
        assert_eq!(hit.get("original_range").get("end").number(),
            2 + (text[..end].encode_utf16().count() * 2) as u64);
        assert_eq!(hit.get("decoded_utf8_range").get("start").number(), start as u64);
        assert_eq!(hit.get("decoded_utf8_range").get("end").number(), end as u64);
    }
}

#[test]
fn invalid_regex_fails_before_io_and_budget_exhaustion_cannot_claim_a_miss() {
    let f = Fixture::new(&[entry(b"a", b"abc"), entry(b"b", b"def")], true);
    let absent = f.root.join("nonexistent.fcbs");
    let (exit, error) = search(&absent, "(?=abc)", &[]);
    assert_eq!(exit, EXIT_ERROR);
    assert_eq!(error.get("error").get("code").text(), "REGEX_UNSUPPORTED_SYNTAX");
    for other in [vec!["--ignore-case"], vec!["--text", "abc"], vec!["--raw-hex", "61"],
        vec!["--query", "abc"], vec!["--regex", "second"]] {
        assert_eq!(search(&absent, "abc", &other).0, EXIT_ERROR);
    }
    let (exit, partial) = search(&f.path, "absent", &["--max-scan-bytes", "0", "--count-all"]);
    assert_eq!(exit, EXIT_PARTIAL);
    assert!(!partial.get("scope_complete").flag());
    assert_eq!(partial.get("byte_limited_files").number(), 2);
    assert_eq!(partial.get("member_payload_bytes_loaded").number(), 0);
}
