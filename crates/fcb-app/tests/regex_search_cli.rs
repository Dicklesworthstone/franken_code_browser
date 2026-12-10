#![forbid(unsafe_code)]

mod support;
use std::{ffi::OsString, io::{self, Read}};
use fcb_app::{run, EXIT_CANCELED, EXIT_ERROR, EXIT_NO_MATCH, EXIT_OK, EXIT_PARTIAL};
use fcb::store::Sha256;
use support::{Json, parse};

fn args(values: &[&str]) -> Vec<OsString> { values.iter().map(OsString::from).collect() }
fn invoke(values: &[&str], input: &[u8]) -> (u8, Json) {
    invoke_args(&args(values), &mut &input[..])
}
fn invoke_args(values: &[OsString], input: &mut impl Read) -> (u8, Json) {
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let exit = run(values, input, &mut stdout, &mut stderr, || false);
    assert!(stderr.is_empty(), "{:?}", String::from_utf8_lossy(&stderr));
    let document = parse(&stdout).unwrap_or_else(|error| panic!("{error}: {:?}", String::from_utf8_lossy(&stdout)));
    assert_eq!(document.get("schema").text(), "fcb.cli/1");
    (exit, document)
}
struct NeverRead;
impl Read for NeverRead {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> { panic!("this route must not read stdin") }
}
fn encoded(text: &str, kind: usize) -> Vec<u8> {
    match kind {
        0 => text.as_bytes().to_vec(),
        1 => { let mut bytes = vec![0xef, 0xbb, 0xbf]; bytes.extend_from_slice(text.as_bytes()); bytes }
        _ => {
            let little = kind == 2;
            let mut bytes = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
            for unit in text.encode_utf16() {
                bytes.extend_from_slice(&if little { unit.to_le_bytes() } else { unit.to_be_bytes() });
            }
            bytes
        }
    }
}
fn original_offset(text: &str, offset: usize, kind: usize) -> u64 {
    match kind { 0 => offset as u64, 1 => offset as u64 + 3,
        _ => 2 + (text[..offset].encode_utf16().count() * 2) as u64 }
}
fn sha256(bytes: &[u8]) -> String {
    let mut hash = Sha256::new(); hash.update(bytes); hash.finalize().to_hex()
}
fn range(value: &Json) -> (u64, u64) {
    (value.get("start").number(), value.get("end").number())
}

#[test]
fn stdin_regex_preserves_utf8_utf16_bom_and_interior_bom_coordinates() {
    let source = "α fn foo12\nfn bar7 \u{feff}fn foo3\n";
    let expected: Vec<_> = ["fn foo12", "fn bar7", "fn foo3"].into_iter()
        .map(|needle| { let start = source.find(needle).unwrap(); (start, start + needle.len()) }).collect();
    for kind in 0..4 {
        let bytes = encoded(source, kind);
        let (exit, result) = invoke(&["search", "--stdin", "--regex", r"fn[ \t]+(foo|bar)[0-9]+", "--json"], &bytes);
        assert_eq!(exit, EXIT_OK);
        assert_eq!(result.get("mode").text(), "decoded-text-regex");
        assert_eq!(result.get("match_semantics").text(), "leftmost-longest-nonoverlapping");
        assert!(result.get("case_sensitive").flag());
        assert_eq!(result.get("normalization").text(), "exact");
        assert!(result.get("count_all_matches").flag());
        assert!(!result.get("count_all_matches_requested").flag());
        assert!(result.get("scope_complete").flag());
        assert!(result.get("match_count_complete").flag());
        assert_eq!(result.get("coverage").text(), "complete");
        assert_eq!(result.get("matches_seen").number(), 3);
        assert_eq!(result.get("stored_hits").number(), 3);
        assert_eq!(result.get("capture_sha256").text(), sha256(&bytes));
        assert_eq!(result.get("capture_digest_scope").text(), "captured-range");
        for (index, (hit, &(start, end))) in result.get("hits").array().iter().zip(&expected).enumerate() {
            assert_eq!(hit.get("occurrence_id").number(), index as u64 + 1);
            assert_eq!(range(hit.get("original_range")),
                (original_offset(source, start, kind), original_offset(source, end, kind)));
            assert_eq!(range(hit.get("window_utf8_range")), (start as u64, end as u64));
        }
    }
}

#[test]
fn counted_groups_reach_later_matches_with_exact_encoded_coordinates() {
    let source = "😀 id1 id22 ref333 id4444";
    let pattern = r"(?:id|ref)[0-9]{2,3}";
    for kind in 0..4 {
        let bytes = encoded(source, kind);
        let (exit, result) = invoke(&["search", "--stdin", "--regex", pattern,
            "--skip-matches", "1", "--limit", "1", "--json"], &bytes);
        assert_eq!(exit, EXIT_PARTIAL);
        assert_eq!(result.get("matches_seen").number(), 3);
        assert!(result.get("match_count_complete").flag());
        assert_eq!(result.get("stored_hits").number(), 1);
        assert_eq!(result.get("next_match_offset").number(), 2);
        let hit = &result.get("hits").array()[0];
        let start = source.find("ref333").unwrap();
        assert_eq!(hit.get("occurrence_id").number(), 2);
        assert_eq!(range(hit.get("original_range")),
            (original_offset(source, start, kind), original_offset(source, start + 6, kind)));
        assert_eq!(range(hit.get("window_utf8_range")), (start as u64, start as u64 + 6));
        assert_eq!(result.get("capture_sha256").text(), sha256(&bytes));
    }
}

#[test]
fn leftmost_longest_nonoverlapping_counts_are_independent_of_retained_rows() {
    for limit in 0..=3 {
        let limit_text = limit.to_string();
        let (exit, result) = invoke(&["search", "--stdin", "--regex", "(a|aa)+", "--limit", &limit_text, "--json"], b"aaa aa a");
        assert_eq!(exit, if limit < 3 { EXIT_PARTIAL } else { EXIT_OK });
        assert_eq!(result.get("matches_seen").number(), 3);
        assert_eq!(result.get("stored_hits").number(), limit);
        assert!(result.get("scope_match_count_complete").flag());
        assert!(result.get("match_count_complete").flag());
        assert!(result.get("whole_file_complete").flag());
        assert_eq!(result.get("truncated").flag(), limit < 3);
        let expected = [(0, 3), (4, 6), (7, 8)];
        for (hit, expected) in result.get("hits").array().iter().zip(expected) {
            assert_eq!(range(hit.get("original_range")), expected);
        }
    }
    let (exit, result) = invoke(&["search", "--stdin", "--regex", "a+", "--count-all", "--limit", "0", "--json"], b"aaa aa a");
    assert_eq!(exit, EXIT_PARTIAL);
    assert!(result.get("count_all_matches_requested").flag());
    assert_eq!(result.get("matches_seen").number(), 3);
    let (exit, result) = invoke(&["search", "--stdin", "--text", "(a|aa)+", "--json"], b"aaa aa a");
    assert_eq!(exit, EXIT_NO_MATCH);
    assert_eq!(result.get("matches_seen").number(), 0, "literal search is not reinterpreted");
}

#[test]
fn anchors_are_strict_input_boundaries_and_patterns_can_cross_lines() {
    for source in [&b"foo\n"[..], &b"prefix\nfoo"[..], &[][..]] {
        let (exit, result) = invoke(&["search", "--stdin", "--regex", "^foo$", "--json"], source);
        assert_eq!(exit, EXIT_NO_MATCH); assert!(result.get("match_count_complete").flag());
    }
    let (exit, result) = invoke(&["search", "--stdin", "--regex", r"^foo\s+bar$", "--json"], b"foo\nbar");
    assert_eq!(exit, EXIT_OK);
    assert_eq!(range(result.get("hits").array()[0].get("original_range")), (0, 7));
    let (exit, result) = invoke(&["search", "--stdin", "--regex", "FOO", "--json"], b"foo");
    assert_eq!(exit, EXIT_NO_MATCH); assert_eq!(result.get("matches_seen").number(), 0);
}

#[test]
fn leading_multiline_and_dotall_flags_preserve_encoded_input_domains() {
    let source = "😀\r\nfn run() {}\r\nprefix_fn nope\nstruct X\nfn last";
    for kind in 0..4 {
        let bytes = encoded(source, kind);
        let (exit, result) = invoke(&["search", "--stdin", "--regex",
            r"(?m)^(?:fn|struct)\b[^\r\n]*\r?$", "--json"], &bytes);
        assert_eq!(exit, EXIT_OK);
        assert_eq!(result.get("matches_seen").number(), 3);
        assert!(result.get("match_count_complete").flag());
        for (hit, spelling) in result.get("hits").array().iter()
            .zip(["fn run() {}\r", "struct X", "fn last"]) {
            let start = source.find(spelling).unwrap(); let end = start + spelling.len();
            assert_eq!(range(hit.get("original_range")),
                (original_offset(source, start, kind), original_offset(source, end, kind)));
            assert_eq!(range(hit.get("window_utf8_range")), (start as u64, end as u64));
        }
        let (exit, whole) = invoke(&["search", "--stdin", "--regex", r"(?s)\A😀.*\z", "--json"], &bytes);
        assert_eq!(exit, EXIT_OK);
        assert_eq!(whole.get("matches_seen").number(), 1);
        assert_eq!(range(whole.get("hits").array()[0].get("original_range")),
            (original_offset(source, 0, kind), bytes.len() as u64));
    }
}

#[test]
fn unsupported_patterns_fail_before_io_and_query_grammar_stays_separate() {
    for pattern in ["a*", "(?=a)a", "(", r"(a)\1", "(?i)a", "a{2,1}", "a+?", "(?m:a)", "a(?s)"] {
        let (exit, result) = invoke_args(&args(&["search", "--stdin", "--regex", pattern, "--json"]), &mut NeverRead);
        assert_eq!(exit, EXIT_ERROR, "{pattern}");
        assert!(result.get("error").get("code").text().starts_with("REGEX_"), "{pattern}");
        assert_eq!(result.get("error").get("subsystem").text(), "search");
    }
    for option in ["--ignore-case", "--whole-file"] {
        let (exit, result) = invoke_args(&args(&["search", "--stdin", "--regex", "a+", option, "--json"]), &mut NeverRead);
        assert_eq!(exit, EXIT_ERROR);
        assert_eq!(result.get("error").get("code").text(), "CLI_INCOMPATIBLE_OPTIONS");
    }
    let (exit, result) = invoke_args(&args(&["search", "unused-root", "--workspace", "--query", "regex:a+", "--json"]), &mut NeverRead);
    assert_eq!(exit, EXIT_ERROR);
    assert_eq!(result.get("error").get("code").text(), "QUERY_REGEX_UNQUALIFIED");
}

#[test]
fn malformed_input_and_cancellation_never_become_complete_negative_results() {
    for bytes in [&b"a\xffb"[..], &[0xff, 0xfe, 0x00, 0xd8], &[0xfe, 0xff, 0xd8, 0x00]] {
        let (exit, result) = invoke(&["search", "--stdin", "--regex", "absent", "--json"], bytes);
        assert_eq!(exit, EXIT_ERROR);
        assert!(!result.get("complete").flag());
    }
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    assert_eq!(run(&args(&["search", "--stdin", "--regex", "a+", "--json"]),
        &mut NeverRead, &mut stdout, &mut stderr, || true), EXIT_CANCELED);
    assert_eq!(parse(&stdout).unwrap().get("error").get("code").text(), "CLI_CANCELED");
    assert!(stderr.is_empty());
}

#[cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]
mod named {
    use super::*;
    use std::{fs, path::{Path, PathBuf}, sync::atomic::{AtomicU64, Ordering}};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    fn fixture() -> PathBuf {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("fcb-regex-{}-{stamp}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&root).unwrap(); root
    }
    fn search(path: &Path, options: &[&str]) -> (u8, Json) {
        let mut values = args(&["search"]); values.push(path.as_os_str().to_owned()); values.extend(args(options));
        invoke_args(&values, &mut NeverRead)
    }

    #[test]
    fn partial_window_anchors_preserve_absolute_ranges_and_a_leading_content_bom() {
        let root = fixture();
        let source = "prefix \u{feff}foo42 suffix";
        for (kind, encoding, start, width) in [(0, "utf8", 7, 8), (2, "utf16le", 16, 12)] {
            let bytes = encoded(source, kind);
            let path = root.join(format!("window-{kind}.rs")); fs::write(&path, &bytes).unwrap();
            let (exit, result) = search(&path, &["--regex", "^\u{feff}foo[0-9]+$", "--offset", &start.to_string(),
                "--bytes", &width.to_string(), "--encoding", encoding, "--json"]);
            assert_eq!(exit, EXIT_PARTIAL);
            assert!(result.get("scope_complete").flag());
            assert!(result.get("scope_match_count_complete").flag());
            assert!(!result.get("whole_file_complete").flag());
            assert!(!result.get("match_count_complete").flag());
            assert_eq!(result.get("anchor_scope").text(), "retained-text-window");
            assert_eq!(range(result.get("regex_input_range")), (start, start + width));
            assert_eq!(result.get("matches_seen").number(), 1);
            let hit = &result.get("hits").array()[0];
            assert_eq!(range(hit.get("original_range")), (start, start + width));
            assert_eq!(range(hit.get("window_utf8_range")), (0, 8));
            let (first, last) = range(result.get("captured_range"));
            assert_eq!(result.get("capture_sha256").text(), sha256(&bytes[first as usize..last as usize]));
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
    }

    #[test]
    fn workspace_direct_scan_keeps_mixed_encoding_digests_and_complete_counts_with_zero_rows() {
        let root = fixture();
        let source = "😀 foo42\nbar7";
        for kind in [0, 2, 3] { fs::write(root.join(format!("source-{kind}.rs")), encoded(source, kind)).unwrap(); }
        let (exit, result) = search(&root, &["--workspace", "--regex", "(foo|bar)[0-9]+", "--json"]);
        assert_eq!(exit, EXIT_OK);
        assert_eq!(result.get("strategy").text(), "exact-captured-regex-scan");
        assert_eq!(result.get("index_skipped_files").number(), 0);
        assert_eq!(result.get("matches_seen").number(), 6);
        assert!(result.get("workspace_complete").flag());
        assert!(result.get("match_count_complete").flag());
        assert!(result.get("unavailable_files").array().is_empty());
        assert!(result.get("incomplete_files").array().is_empty());
        for (position, hit) in result.get("hits").array().iter().enumerate() {
            assert_eq!(hit.get("scope_occurrence_id").number(), position as u64 + 1);
            let path = hit.get("path").get("display").text();
            let kind = [0, 2, 3].into_iter().find(|kind| path.ends_with(&format!("source-{kind}.rs"))).unwrap();
            let needle = if hit.get("occurrence_id").number() == 1 { "foo42" } else { "bar7" };
            let start = source.find(needle).unwrap(); let end = start + needle.len();
            assert_eq!(range(hit.get("original_range")), (original_offset(source, start, kind), original_offset(source, end, kind)));
            assert_eq!(range(hit.get("decoded_utf8_range")), (start as u64, end as u64));
            let bytes = encoded(source, kind);
            assert_eq!(hit.get("capture_sha256").text(), sha256(&bytes));
            assert_eq!(hit.get("capture_byte_length").number(), bytes.len() as u64);
        }
        let (exit, result) = search(&root, &["--workspace", "--regex", "(foo|bar)[0-9]+", "--limit", "3", "--json"]);
        assert_eq!(exit, EXIT_PARTIAL);
        assert!(result.get("workspace_complete").flag());
        assert_eq!(result.get("matches_seen").number(), 6);
        assert_eq!(result.get("stored_hits").number(), 3);
        let last = &result.get("hits").array()[2];
        assert_eq!(last.get("scope_occurrence_id").number(), 3);
        assert_eq!(last.get("occurrence_id").number(), 1, "source-local replay identity is unchanged");
        let (exit, result) = search(&root, &["--workspace", "--regex", "(foo|bar)[0-9]+", "--count-all", "--limit", "0", "--json"]);
        assert_eq!(exit, EXIT_PARTIAL);
        assert_eq!(result.get("matches_seen").number(), 6);
        assert_eq!(result.get("stored_hits").number(), 0);
        assert!(result.get("workspace_complete").flag());
        assert!(result.get("match_count_complete").flag());
        assert!(result.get("truncated").flag());
    }

    #[test]
    fn regex_continuations_cross_member_boundaries_without_renumbering_occurrences() {
        let root = fixture();
        fs::write(root.join("a.rs"), b"r0 r1 r2").unwrap();
        fs::write(root.join("b.rs"), encoded("😀r3 r4", 3)).unwrap();
        let (exit, middle) = search(&root, &["--workspace", "--regex", "r[0-9]", "--skip-matches", "2", "--limit", "2", "--json"]);
        assert_eq!(exit, EXIT_PARTIAL);
        assert_eq!(middle.get("matches_seen").number(), 5);
        assert_eq!(middle.get("next_match_offset").number(), 4);
        let hits = middle.get("hits").array();
        assert_eq!(hits.iter().map(|h| h.get("scope_occurrence_id").number()).collect::<Vec<_>>(), [3, 4]);
        assert_eq!(hits[1].get("occurrence_id").number(), 1);
        assert_eq!(range(hits[1].get("original_range")), (6, 10));
        let (_, last) = search(&root, &["--workspace", "--regex", "r[0-9]", "--skip-matches", "4", "--limit", "2", "--json"]);
        assert_eq!(last.get("hits").array()[0].get("scope_occurrence_id").number(), 5);
        assert_eq!(last.get("next_match_offset"), &Json::Null);
    }

    #[test]
    fn workspace_refused_captures_and_work_cutoffs_remain_explicitly_partial() {
        let root = fixture();
        fs::write(root.join("small.rs"), b"a1").unwrap();
        fs::write(root.join("large.rs"), b"a12345").unwrap();
        let (exit, result) = search(&root, &["--workspace", "--regex", "a[0-9]+", "--max-file-bytes", "4", "--json"]);
        assert_eq!(exit, EXIT_PARTIAL);
        assert_eq!(result.get("matches_seen").number(), 1);
        assert_eq!(result.get("unavailable_files").array().len(), 1);
        assert!(!result.get("workspace_complete").flag());
        assert!(!result.get("match_count_complete").flag());
        assert!(!result.get("truncated").flag());
        let (exit, result) = search(&root, &["--workspace", "--regex", "a[0-9]+", "--max-scan-bytes", "0", "--json"]);
        assert_eq!(exit, EXIT_PARTIAL);
        assert_eq!(result.get("matches_seen").number(), 0);
        assert_eq!(result.get("incomplete_files").array().len(), 2);
        assert!(!result.get("match_count_complete").flag());
        for file in result.get("incomplete_files").array() { assert_eq!(file.get("coverage").text(), "byte-limit"); }
        fs::write(root.join("broken.rs"), [0xff, 0xfe, 0x00, 0xd8]).unwrap();
        let (exit, result) = search(&root, &["--workspace", "--regex", "a[0-9]+", "--json"]);
        assert_eq!(exit, EXIT_PARTIAL);
        assert_eq!(result.get("matches_seen").number(), 2);
        assert_eq!(result.get("incomplete_files").array().len(), 1);
        assert_eq!(result.get("incomplete_files").array()[0].get("coverage").text(), "unsupported-text");
        assert!(!result.get("match_count_complete").flag());
    }
}

#[test]
fn stdin_regex_windows_skip_verified_ordinals_and_never_loop_on_empty_pages() {
    for kind in [0, 2, 3] {
        let bytes = encoded("😀x1 x22 x333", kind);
        let (exit, middle) = invoke(&["search", "--stdin", "--regex", "x[0-9]+", "--skip-matches", "1", "--limit", "1", "--json"], &bytes);
        assert_eq!(exit, EXIT_PARTIAL);
        assert_eq!(middle.get("hits").array()[0].get("occurrence_id").number(), 2);
        assert_eq!(middle.get("next_match_offset").number(), 2);
        assert_eq!(middle.get("skipped_matches").number(), 1);
        assert_eq!(middle.get("matches_seen").number(), 3);
        for (skip, limit, expected_skip) in [("18446744073709551615", "1", 3), ("0", "0", 0)] {
            let (_, empty) = invoke(&["search", "--stdin", "--regex", "x[0-9]+", "--skip-matches", skip,
                "--limit", limit, "--json"], &bytes);
            assert!(empty.get("hits").array().is_empty());
            assert_eq!(empty.get("skipped_matches").number(), expected_skip);
            assert_eq!(empty.get("next_match_offset"), &Json::Null);
        }
    }
}
