#![forbid(unsafe_code)]
#![cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]

//! End-to-end indexed Regex searches retain the direct command's exact
//! witnesses, windows and partial-result exits across FCBI, FCBO and FCBD.

mod support;
#[path = "support/saved_desk.rs"] mod fixture;
use std::{ffi::OsString, fs::{self, OpenOptions}, io::{self, Read, Seek, SeekFrom, Write},
    path::PathBuf, process::Command};
use fcb::search::snapshot::{SnapshotData, SnapshotEntry};
use fcb_app::{run, EXIT_OK, EXIT_NO_MATCH, EXIT_PARTIAL, EXIT_ERROR, EXIT_CANCELED};
use fixture::{entry, Fixture};
use support::{Json, parse};

struct NoInput;
impl Read for NoInput {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> { panic!("saved Regex must not read stdin") }
}
struct Index { path: PathBuf, pin: String, paged: bool }
fn invoke(args: &[OsString]) -> (u8, Json) {
    let mut out = Vec::new(); let mut err = Vec::new();
    let exit = run(args, &mut NoInput, &mut out, &mut err, || false);
    assert!(err.is_empty(), "{}", String::from_utf8_lossy(&err));
    let json = parse(&out).unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&out)));
    assert_eq!(json.get("schema").text(), "fcb.cli/1");
    (exit, json)
}
fn indexes(f: &Fixture, quota: Option<&str>) -> Vec<Index> {
    ["segments", "postings", "paged"].into_iter().map(|layout| {
        let path = f.root.join(format!("regex-{layout}-{}.index", quota.unwrap_or("default")));
        let mut args = vec!["snapshot".into(), "index".into(), "build".into(), f.path.clone().into_os_string(),
            "--output".into(), path.clone().into_os_string(), "--json".into()];
        if layout == "postings" { args.push("--inverted".into()); }
        if layout == "paged" { args.push("--paged".into()); }
        if let Some(quota) = quota { args.extend(["--max-grams".into(), quota.into()]); }
        let (exit, receipt) = invoke(&args);
        assert!(matches!(exit, EXIT_OK | EXIT_PARTIAL));
        Index { path, pin: receipt.get("index_digest").text().to_owned(), paged: layout == "paged" }
    }).collect()
}
fn args(f: &Fixture, index: Option<&Index>, pattern: &str, tail: &[&str]) -> Vec<OsString> {
    let mut args = vec!["snapshot".into()];
    if index.is_some() { args.push("index".into()); }
    args.extend(["search".into(), f.path.clone().into_os_string(), "--json".into(),
        "--regex".into(), pattern.into()]);
    if let Some(index) = index {
        args.extend(["--index".into(), index.path.clone().into_os_string(),
            "--index-digest".into(), index.pin.clone().into()]);
        if index.paged { args.push("--paged".into()); }
    }
    args.extend(tail.iter().map(OsString::from)); args
}
fn parity(direct: &Json, indexed: &Json) {
    for field in ["mode", "case_sensitive", "normalization", "pattern", "anchor_scope", "match_semantics",
        "snapshot_digest", "scope", "scope_path_hex", "scope_known_members", "scope_captured_members",
        "scope_membership_complete", "scope_complete", "truncated", "count_all_matches",
        "result_offset", "skipped_matches", "has_more_matches", "next_match_offset",
        "match_count_complete", "unsupported_text_files_count", "decoded_limited_files", "matches_seen", "stored_hits", "hits"] {
        assert_eq!(indexed.get(field), direct.get(field), "{field}");
    }
    assert!(indexed.get("index_used").flag()); assert!(!direct.get("index_used").flag());
    assert!(!indexed.get("live_roots_accessed").flag());
    assert_eq!(indexed.get("index_policy").text(), "necessary-exact-literals-with-source-fallback");
    assert_eq!(indexed.get("strategy").text(), "indexed-regex-literal-filter");
    assert_eq!(indexed.get("index_eligible_files").number(), indexed.get("index_excluded_files").number()
        + indexed.get("index_candidate_files").number() + indexed.get("index_fallback_files").number());
}

#[test]
fn every_layout_preserves_mixed_boolean_regex_utf16_scope_and_paged_counts() {
    let wide: Vec<_> = [0xfe, 0xff].into_iter().chain(
        "😀bravo three charlie\nalpha four delta".encode_utf16().flat_map(u16::to_be_bytes)).collect();
    let f = Fixture::new(&[entry(b"src/a", b"alpha one charlie\nbravo two delta"),
        entry(b"src/b", b"alpha only"), entry(b"src/c", &wide), entry(b"src/d", b"irrelevant"),
        entry(b"src-other/decoy", b"alpha outside charlie"),
        SnapshotEntry { path: b"lost", observed_bytes: 4, data: SnapshotData::Unavailable("SOURCE_UNAVAILABLE") }], true);
    let pattern = r"(?:alpha|bravo)[^\n]*(?:charlie|delta)";
    let indexes = indexes(&f, None);
    for tail in [
        vec!["--directory", "src", "--count-all", "--skip-matches", "1", "--limit", "2"],
        vec!["--directory", "src", "--skip-matches", "3", "--limit", "2"],
        vec!["--directory", "src", "--count-all", "--skip-matches", "99", "--limit", "2"],
        vec!["--directory", "src", "--count-all", "--limit", "0"],
    ] {
        let (expected, direct) = invoke(&args(&f, None, pattern, &tail));
        assert_eq!(direct.get("matches_seen").number(), 4);
        for index in &indexes {
            let (exit, page) = invoke(&args(&f, Some(index), pattern, &tail));
            assert_eq!(exit, expected); parity(&direct, &page);
            assert_eq!(page.get("index_literal_probes").number(), 4);
            assert_eq!(page.get("index_excluded_files").number(), 2);
            assert_eq!(page.get("index_candidate_files").number(), 2);
            assert_eq!(page.get("index_fallback_files").number(), 0);
            assert_eq!(page.get("files_searched").number(), 2);
            assert!(page.get("member_payload_bytes_loaded").number() < direct.get("member_payload_bytes_loaded").number());
            assert_eq!(page.get("index_digest").text(), index.pin);
            assert!(page.get("match_count_complete").flag());
            if index.paged {
                assert_eq!(page.get("index_pin_scope").text(), "page-manifest-envelope-sha256");
                assert!(!page.get("index_body_verified_on_open").flag());
                assert!(page.get("index_page_loads").number() > 0);
                assert!(page.get("index_page_bytes_read").number() > 0);
                assert_eq!(page.get("candidate_strategy").text(), "regex-literal-posting-intersection");
            } else {
                assert_eq!(page.get("index_pin_scope").text(), "full-artifact-sha256");
                assert!(page.get("index_body_verified_on_open").flag());
                assert_eq!(page.get("index_page_bytes_read").number(), 0);
            }
            if page.get("stored_hits").number() == 0 { assert_eq!(page.get("next_match_offset"), &Json::Null); }
        }
    }
}

#[test]
fn pinned_catalog_and_index_negative_read_no_payload_while_candidates_still_verify_saved_bytes() {
    let original = b"common source bytes";
    let f = Fixture::new(&[entry(b"a", original), entry(b"b", b"other source bytes")], true);
    let indexes = indexes(&f, None); let catalog = f.root.join("saved.fcbc");
    let (exit, receipt) = invoke(&["snapshot".into(), "catalog".into(), f.path.clone().into_os_string(),
        "--output".into(), catalog.clone().into_os_string(), "--json".into()]);
    assert_eq!(exit, EXIT_OK); let catalog_pin = receipt.get("catalog_digest").text();
    let at = f.bytes.windows(original.len()).position(|bytes| bytes == original).unwrap();
    let mut changed = OpenOptions::new().write(true).open(&f.path).unwrap();
    changed.seek(SeekFrom::Start(at as u64)).unwrap(); changed.write_all(b"X").unwrap(); changed.flush().unwrap();
    for index in &indexes {
        let with_catalog = |pattern: &str, tail: &[&str]| {
            let mut input = args(&f, Some(index), pattern, tail);
            input.extend(["--catalog".into(), catalog.clone().into_os_string(), "--catalog-digest".into(), catalog_pin.into()]);
            input
        };
        let (exit, absent) = invoke(&with_catalog("needle[0-9]+", &["--count-all", "--max-scan-bytes", "0", "--limit", "0"]));
        assert_eq!(exit, EXIT_NO_MATCH); assert!(absent.get("match_count_complete").flag());
        assert_eq!(absent.get("archive_validation_bytes").number(), 56);
        assert!(!absent.get("archive_body_verified_on_open").flag());
        assert_eq!(absent.get("member_payload_bytes_loaded").number(), 0);
        assert_eq!(absent.get("member_read_calls").number(), 0);
        assert_eq!(absent.get("index_excluded_files").number(), 2);
        let (exit, failed) = invoke(&with_catalog("common", &["--count-all"]));
        assert_eq!(exit, EXIT_ERROR); assert_eq!(failed.get("effect").text(), "none");
        assert_eq!(failed.get("status").text(), "error");
    }
}

#[test]
fn zero_coverage_and_unconstrained_patterns_fall_back_without_losing_matches_or_partial_members() {
    let f = Fixture::new(&[entry(b"a", b"needle1 needle22"), entry(b"b", b"filler"),
        entry(b"c", b"\xffbroken")], true);
    let normal = indexes(&f, None); let uncovered = indexes(&f, Some("0"));
    for pattern in ["needle[0-9]+", "[a-z]+", "ne"] {
        let tail = ["--count-all", "--skip-matches", "1", "--limit", "2"];
        let (expected, direct) = invoke(&args(&f, None, pattern, &tail));
        assert_eq!(expected, EXIT_PARTIAL); assert_eq!(direct.get("unsupported_text_files_count").number(), 1);
        for index in normal.iter().chain(&uncovered) {
            let (exit, actual) = invoke(&args(&f, Some(index), pattern, &tail));
            assert_eq!(exit, expected); parity(&direct, &actual);
        }
        for index in &uncovered {
            let (_, actual) = invoke(&args(&f, Some(index), pattern, &tail));
            assert_eq!(actual.get("index_excluded_files").number(), 0);
            assert_eq!(actual.get("index_fallback_files").number(), 3);
            assert_eq!(actual.get("index_literal_probes").number(), 0);
            assert_eq!(actual.get("index_page_bytes_read").number(), 0);
        }
    }
    for index in &normal {
        let (exit, limited) = invoke(&args(&f, Some(index), "needle[0-9]+",
            &["--count-all", "--max-scan-bytes", "0"]));
        assert_eq!(exit, EXIT_PARTIAL); assert!(!limited.get("match_count_complete").flag());
        assert_eq!(limited.get("index_excluded_files").number(), 1);
        assert_eq!(limited.get("index_candidate_files").number(), 1);
        assert_eq!(limited.get("index_fallback_files").number(), 1);
        assert_eq!(limited.get("byte_limited_files").number(), 2);
    }
}

#[test]
fn syntax_option_and_pin_failures_precede_any_untrusted_negative_result() {
    let f = Fixture::new(&[entry(b"a", b"filler")], true);
    let absent = Index { path: f.root.join("absent.index"), pin: "00".repeat(32), paged: true };
    for (pattern, tail, expected) in [
        ("(?=needle)", vec![], "REGEX_UNSUPPORTED_SYNTAX"),
        ("[", vec![], "REGEX_SYNTAX"),
        ("needle", vec!["--ignore-case"], "CLI_INCOMPATIBLE_OPTIONS"),
        ("needle", vec!["--query", "other"], "CLI_INCOMPATIBLE_OPTIONS"),
        ("needle", vec!["--text", "other"], "CLI_INCOMPATIBLE_OPTIONS"),
        ("needle", vec!["--raw-hex", "78"], "CLI_INCOMPATIBLE_OPTIONS"),
        ("needle", vec!["--regex", "other"], "CLI_DUPLICATE_OPTION"),
    ] {
        let mut input = args(&f, Some(&absent), pattern, &tail);
        input[3] = f.root.join("absent.fcbs").into_os_string();
        let (exit, error) = invoke(&input); assert_eq!(exit, EXIT_ERROR);
        assert_eq!(error.get("error").get("code").text(), expected);
    }
    for mut index in indexes(&f, None) {
        index.pin = "00".repeat(32);
        let input = args(&f, Some(&index), "needle", &["--count-all", "--max-scan-bytes", "0"]);
        let (exit, error) = invoke(&input); assert_eq!(exit, EXIT_ERROR);
        assert_eq!(error.get("error").get("code").text(), "SAVED_INDEX_PIN_MISMATCH");
        let mut out = Vec::new(); let mut err = Vec::new();
        assert_eq!(run(&input, &mut NoInput, &mut out, &mut err, || true), EXIT_CANCELED);
        assert!(err.is_empty());
        assert_eq!(parse(&out).unwrap().get("error").get("code").text(), "SNAPSHOT_CANCELED");
    }
}

#[test]
fn changed_required_posting_pages_fail_before_publishing_matches() {
    let f = Fixture::new(&[entry(b"a", b"needle1")], true);
    let index = indexes(&f, None).pop().unwrap();
    assert!(index.paged);
    let mut bytes = fs::read(&index.path).unwrap();
    let body = 32 + u64::from_le_bytes(bytes[8..16].try_into().unwrap()) as usize;
    bytes[body] ^= 1; fs::write(&index.path, bytes).unwrap();
    let (exit, failed) = invoke(&args(&f, Some(&index), "needle[0-9]+", &["--count-all"]));
    assert_eq!(exit, EXIT_ERROR); assert_eq!(failed.get("effect").text(), "none");
    assert_eq!(failed.get("error").get("code").text(), "PAGED_INDEX_CHANGED_PAGE");
}

#[test]
fn binary_and_human_routes_surface_indexed_regex_matches() {
    let f = Fixture::new(&[entry(b"src/a", b"needle1 needle22"), entry(b"src/b", b"filler")], true);
    let index = indexes(&f, None).pop().unwrap();
    let input = args(&f, Some(&index), "needle[0-9]+", &["--directory", "src", "--count-all"]);
    let result = Command::new(env!("CARGO_BIN_EXE_fcb")).args(&input).output().unwrap();
    assert_eq!(result.status.code(), Some(EXIT_OK as i32)); assert!(result.stderr.is_empty());
    let json = parse(&result.stdout).unwrap(); assert_eq!(json.get("matches_seen").number(), 2);
    assert_eq!(json.get("index_excluded_files").number(), 1);
    let human_args: Vec<_> = input.into_iter().filter(|value| value != "--json").collect();
    let mut out = Vec::new(); let mut err = Vec::new();
    assert_eq!(run(&human_args, &mut NoInput, &mut out, &mut err, || false), EXIT_OK);
    assert!(err.is_empty()); let text = String::from_utf8(out).unwrap();
    assert!(text.contains("Scope: saved-directory"));
    assert!(text.contains("Exact saved regex occurrences: 2"));
    assert!(text.contains("Index-certified exclusions: 1"));
    assert!(text.contains("unread backing integrity remains unchecked"));
}
