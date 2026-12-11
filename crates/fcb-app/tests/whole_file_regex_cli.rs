#![forbid(unsafe_code)]
#![cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]

mod support;

use std::{ffi::OsString, fs, io::{self, Read}, path::{Path, PathBuf}, sync::atomic::{AtomicU64, Ordering}};
use fcb_app::{run, EXIT_ERROR, EXIT_NO_MATCH, EXIT_OK, EXIT_PARTIAL};
use support::{Json, parse};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("fcb-stream-regex-{}-{stamp}-{}",
            std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn write(&self, name: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name); fs::write(&path, bytes).unwrap(); path
    }
}
impl Drop for Fixture {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}
struct NoStdin;
impl Read for NoStdin {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> { panic!("whole-file search must not read stdin") }
}
fn invoke(path: &Path, pattern: &str, options: &[&str], stream: bool) -> (u8, Vec<Json>) {
    let mut arguments = vec![OsString::from("search"), path.as_os_str().to_owned()];
    arguments.extend(["--whole-file", "--regex", pattern].into_iter().map(OsString::from));
    arguments.extend(options.iter().map(OsString::from));
    arguments.push(OsString::from(if stream { "--stream" } else { "--json" }));
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let exit = run(&arguments, &mut NoStdin, &mut stdout, &mut stderr, || false);
    assert!(stderr.is_empty(), "{}", String::from_utf8_lossy(&stderr));
    let documents = if stream {
        assert!(stdout.ends_with(b"\n"));
        stdout.split(|byte| *byte == b'\n').filter(|line| !line.is_empty())
            .map(|line| parse(line).unwrap()).collect::<Vec<_>>()
    } else { vec![parse(&stdout).unwrap()] };
    for (index, document) in documents.iter().enumerate() {
        assert_eq!(document.get("schema").text(), if stream { "fcb.search-stream/1" } else { "fcb.cli/1" });
        if stream { assert_eq!(document.get("sequence").number(), index as u64); }
    }
    (exit, documents)
}
fn search(path: &Path, pattern: &str, options: &[&str]) -> (u8, Json) {
    let (exit, mut documents) = invoke(path, pattern, options, false);
    (exit, documents.remove(0))
}
fn encoded(text: &str, kind: usize) -> Vec<u8> {
    match kind {
        0 => text.as_bytes().to_vec(),
        1 => { let mut bytes = vec![0xef, 0xbb, 0xbf]; bytes.extend_from_slice(text.as_bytes()); bytes }
        _ => {
            let mut bytes = if kind == 2 { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
            for unit in text.encode_utf16() {
                bytes.extend_from_slice(&if kind == 2 { unit.to_le_bytes() } else { unit.to_be_bytes() });
            }
            bytes
        }
    }
}
fn original_offset(text: &str, offset: usize, kind: usize) -> u64 {
    match kind {
        0 => offset as u64, 1 => offset as u64 + 3,
        _ => 2 + 2 * text[..offset].encode_utf16().count() as u64,
    }
}
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }
fn range(value: &Json) -> (u64, u64) { (value.get("start").number(), value.get("end").number()) }

#[test]
fn finite_regex_crosses_input_buffers_with_per_hit_encoded_witnesses() {
    let fixture = Fixture::new();
    for kind in 0..4 {
        // The first supplementary scalar crosses the 16 KiB input boundary,
        // including a UTF-16 surrogate pair split between reads.
        let prefix = match kind { 0 => 16_381, 1 => 16_378, _ => 8_190 };
        let text = format!("{}😀id12! id345!", "x".repeat(prefix));
        let bytes = encoded(&text, kind);
        let path = fixture.write(&format!("boundary-{kind}.rs"), &bytes);
        let pattern = "(?:😀)?id[0-9]{2,3}!";
        let (exit, result) = search(&path, pattern, &["--count-all"]);
        assert_eq!(exit, EXIT_OK);
        assert_eq!(result.get("strategy").text(), "streaming-whole-file");
        assert_eq!(result.get("mode").text(), "decoded-text-regex");
        assert_eq!(result.get("regex_pattern").text(), pattern);
        assert_eq!(result.get("regex_syntax").text(), "fcb-bounded-regex/1");
        assert_eq!(result.get("match_semantics").text(), "leftmost-longest-nonoverlapping");
        assert_eq!(result.get("anchor_scope").text(), "observed-stream");
        assert!(result.get("case_sensitive").flag());
        assert!(result.get("whole_file_complete").flag());
        assert!(result.get("match_count_complete").flag());
        assert_eq!(result.get("matches_seen").number(), 2);
        assert_eq!(result.get("literal_text"), &Json::Null);
        assert_eq!(result.get("literal_original_hex"), &Json::Null);
        assert_eq!(result.get("retention").text(), "match-witnesses-with-context");
        assert!(result.get("peak_input_buffer_bytes").number() <= 16_384);
        for (index, (hit, spelling)) in result.get("hits").array().iter().zip(["😀id12!", "id345!"]).enumerate() {
            let start = text.find(spelling).unwrap();
            let original = (original_offset(&text, start, kind), original_offset(&text, start + spelling.len(), kind));
            assert_eq!(hit.get("occurrence_id").number(), index as u64 + 1);
            assert_eq!(range(hit.get("original_range")), original);
            assert_eq!(hit.get("matched_text").text(), spelling);
            assert_eq!(hit.get("original_hex").text(), hex(&bytes[original.0 as usize..original.1 as usize]));
        }
    }
}

#[test]
fn large_file_matches_are_reachable_without_a_retained_capture() {
    let fixture = Fixture::new();
    let text = format!("{} id1 id22 id333", "x".repeat(1024 * 1024 + 37));
    let path = fixture.write("large.rs", text.as_bytes());
    let (exit, result) = search(&path, r"id[0-9]{1,3}", &["--count-all", "--skip-matches", "1", "--limit", "1"]);
    assert_eq!(exit, EXIT_PARTIAL, "omitted rows stay distinct from complete input");
    assert!(result.get("whole_file_complete").flag());
    assert!(result.get("match_count_complete").flag());
    assert_eq!(result.get("payload_bytes_read").number(), text.len() as u64);
    assert_eq!(result.get("matches_seen").number(), 3);
    assert_eq!(result.get("stored_hits").number(), 1);
    assert_eq!(result.get("next_match_offset").number(), 2);
    let hit = &result.get("hits").array()[0];
    let start = text.find("id22").unwrap() as u64;
    assert_eq!(range(hit.get("original_range")), (start, start + 4));
    assert_eq!(hit.get("occurrence_id").number(), 2);
    assert_eq!(hit.get("matched_text").text(), "id22");
    assert!(result.get("regex_transitions").number() <= result.get("max_regex_work").number());
}

#[test]
fn continuous_count_policy_keeps_zero_row_counts_and_early_stop_distinct() {
    let fixture = Fixture::new();
    let path = fixture.write("counts.rs", b"aaa aa a ");
    let (exit, counted) = search(&path, "a{1,3}", &["--count-all", "--limit", "0"]);
    assert_eq!(exit, EXIT_PARTIAL);
    assert_eq!(counted.get("matches_seen").number(), 3);
    assert_eq!(counted.get("stored_hits").number(), 0);
    assert!(counted.get("match_count_complete").flag());
    assert!(counted.get("count_all_matches").flag());
    assert_eq!(counted.get("next_match_offset"), &Json::Null);
    let (exit, stopped) = search(&path, "a{1,3}", &["--limit", "1"]);
    assert_eq!(exit, EXIT_PARTIAL);
    assert_eq!(stopped.get("state").text(), "match-limit");
    assert!(!stopped.get("match_count_complete").flag());
    assert!(!stopped.get("count_all_matches").flag());
    assert_eq!(stopped.get("stored_hits").number(), 1);
    assert_eq!(stopped.get("hits").array()[0].get("matched_text").text(), "aaa");
    assert_eq!(stopped.get("next_match_offset").number(), 1);
}

#[test]
fn unbounded_and_invalid_regex_is_refused_before_source_opening() {
    let fixture = Fixture::new();
    let missing = fixture.0.join("missing.rs");
    for pattern in ["a+", "a.*b", "a{1,}", "(?s:.{1,})x"] {
        let (exit, result) = search(&missing, pattern, &[]);
        assert_eq!(exit, EXIT_ERROR, "{pattern}");
        assert_eq!(result.get("error").get("code").text(), "REGEX_UNBOUNDED_MATCH");
        assert_eq!(result.get("error").get("subsystem").text(), "search");
    }
    let (exit, result) = search(&missing, "a{3,2}", &[]);
    assert_eq!(exit, EXIT_ERROR);
    assert_eq!(result.get("error").get("code").text(), "REGEX_SYNTAX");
    let (exit, documents) = invoke(&missing, "a+", &[], true);
    assert_eq!(exit, EXIT_ERROR);
    assert_eq!(documents.len(), 1, "no start or source-open record precedes admission");
    assert_eq!(documents[0].get("type").text(), "terminal");
    assert_eq!(documents[0].get("error").get("code").text(), "REGEX_UNBOUNDED_MATCH");
}

#[test]
fn byte_and_work_limits_do_not_forge_eof_or_complete_negative_counts() {
    let fixture = Fixture::new();
    let path = fixture.write("clipped.rs", b"fooX");
    for pattern in [r"foo\b", "foo$", r"foo\z"] {
        let (exit, result) = search(&path, pattern, &["--count-all", "--max-scan-bytes", "3"]);
        assert_eq!(exit, EXIT_PARTIAL);
        assert_eq!(result.get("state").text(), "byte-limit");
        assert_eq!(result.get("matches_seen").number(), 0);
        assert!(!result.get("whole_file_complete").flag());
        assert!(!result.get("match_count_complete").flag());
    }
    let (exit, limited) = search(&path, "foo", &["--count-all", "--max-regex-work", "0"]);
    assert_eq!(exit, EXIT_PARTIAL);
    assert_eq!(limited.get("state").text(), "work-limit");
    assert_eq!(limited.get("regex_transitions").number(), 0);
    assert_eq!(limited.get("matches_seen").number(), 0);
    assert!(!limited.get("whole_file_complete").flag());
    assert!(!limited.get("match_count_complete").flag());
    let exact = fixture.write("exact.rs", b"foo");
    assert_eq!(search(&exact, r"\Afoo\z", &["--count-all"]).0, EXIT_OK);
    assert_eq!(search(&path, r"\Afoo\z", &["--count-all"]).0, EXIT_NO_MATCH);
}

#[test]
fn workspace_and_ndjson_charge_one_transition_budget_across_files() {
    let fixture = Fixture::new();
    let first = fixture.write("a.rs", b"id12 ");
    fixture.write("b.rs", b"id12 ");
    fixture.write("c.rs", b"id12 ");
    let (_, baseline) = search(&first, "id[0-9]{2}", &["--count-all"]);
    let admitted = baseline.get("regex_transitions").number();
    assert!(admitted > 0);
    let allowance = admitted.to_string();
    let options = ["--workspace", "--count-all", "--max-regex-work", allowance.as_str()];
    let (exit, result) = search(&fixture.0, "id[0-9]{2}", &options);
    assert_eq!(exit, EXIT_PARTIAL);
    assert_eq!(result.get("stop_reason").text(), "work-limit");
    assert_eq!(result.get("regex_transitions").number(), admitted);
    assert_eq!(result.get("max_regex_work").number(), admitted);
    assert_eq!(result.get("matches_seen").number(), 1);
    assert_eq!(result.get("files_examined").number(), 2);
    assert_eq!(result.get("unexamined_files").number(), 1);
    assert!(!result.get("match_count_complete").flag());
    let files = result.get("files").array();
    assert!(files[0].get("whole_file_complete").flag());
    assert_eq!(files[1].get("state").text(), "work-limit");
    assert_eq!(files[1].get("max_regex_work").number(), 0);
    let (exit, records) = invoke(&fixture.0, "id[0-9]{2}", &options, true);
    assert_eq!(exit, EXIT_PARTIAL);
    assert_eq!(records[0].get("type").text(), "start");
    assert_eq!(records[0].get("mode").text(), "decoded-text-regex");
    assert_eq!(records[0].get("query").get("regex").text(), "id[0-9]{2}");
    let terminal = records.last().unwrap();
    assert_eq!(terminal.get("type").text(), "terminal");
    assert_eq!(terminal.get("status").text(), "partial");
    assert_eq!(terminal.get("stop_reason").text(), "work-limit");
    assert_eq!(terminal.get("regex_transitions").number(), admitted);
    assert!(!terminal.get("match_count_complete").flag());
    let files: Vec<_> = records.iter().filter(|record| record.get("type").text() == "file")
        .map(|record| record.get("file")).collect();
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].get("hits").array()[0].get("matched_text").text(), "id12");
    assert_eq!(files[0].get("hits").array()[0].get("original_hex").text(), "69643132");
    assert_eq!(files[1].get("state").text(), "work-limit");
}

#[test]
fn malformed_tail_retains_only_finalized_prefix_matches() {
    let fixture = Fixture::new();
    // A complete valid read precedes the malformed read: decoder admission
    // validates an entire read window before feeding its first scalar.
    let mut bytes = b"id12 ".to_vec();
    bytes.extend_from_slice(&vec![b'x'; 16_384]); bytes.push(0xff);
    let path = fixture.write("malformed.rs", bytes);
    let (exit, result) = search(&path, "id[0-9]{2}", &["--count-all"]);
    assert_eq!(exit, EXIT_PARTIAL);
    assert_eq!(result.get("state").text(), "unsupported-text");
    assert!(!result.get("match_count_complete").flag());
    assert_eq!(result.get("matches_seen").number(), 1);
    assert_eq!(result.get("hits").array()[0].get("matched_text").text(), "id12");
    assert_eq!(range(result.get("hits").array()[0].get("original_range")), (0, 4));
}
