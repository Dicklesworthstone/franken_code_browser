#![forbid(unsafe_code)]
#![cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]

//! Public CLI oracles for both captured and continuous progressive Regex routes.
//! These tests never infer complete source coverage from a displayed prefix.
mod support;
use std::{cell::Cell, ffi::OsString, fs, io::{self, Read, Write}, path::{Path, PathBuf}, rc::Rc,
    sync::atomic::{AtomicU64, Ordering}};
use fcb_app::{run, EXIT_CANCELED, EXIT_ERROR, EXIT_NO_MATCH, EXIT_OK, EXIT_PARTIAL};
use support::{Json, parse};

struct Tree(PathBuf);
impl Tree {
    fn new(label: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let path = std::env::temp_dir().join(format!("fcb-progressive-regex-{label}-{}-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&path).unwrap(); Self(path)
    }
    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name); fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap(); path
    }
    // Preserve source fixtures for the independent qualification runner.
}
struct NoStdin;
impl Read for NoStdin { fn read(&mut self, _: &mut [u8]) -> io::Result<usize> { panic!("project regex read stdin") } }
fn arguments(root: &Path, flags: &[&str], output: &str) -> Vec<OsString> {
    let mut args = vec!["search".into(), root.as_os_str().to_owned(), "--workspace".into(),
        "--progressive".into(), "--respect-ignores".into()];
    args.extend(flags.iter().map(OsString::from)); args.push(output.into()); args
}
fn invoke(root: &Path, flags: &[&str]) -> (u8, Json) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(&arguments(root, flags, "--json"), &mut NoStdin, &mut out, &mut err, || false);
    assert!(err.is_empty(), "{}", String::from_utf8_lossy(&err));
    let json = parse(&out).unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&out)));
    assert_eq!(json.get("schema").text(), "fcb.progressive-search/1"); (code, json)
}
fn records(bytes: &[u8]) -> Vec<Json> {
    assert!(bytes.ends_with(b"\n"));
    let rows: Vec<_> = bytes.split(|byte| *byte == b'\n').filter(|row| !row.is_empty())
        .map(|row| parse(row).unwrap()).collect();
    for (sequence, row) in rows.iter().enumerate() {
        assert_eq!(row.get("schema").text(), "fcb.progressive-search-stream/1");
        assert_eq!(row.get("sequence").number(), sequence as u64);
    }
    assert_eq!(rows.iter().filter(|row| row.get("type").text() == "terminal").count(), 1);
    assert_eq!(rows.last().unwrap().get("type").text(), "terminal"); rows
}
fn stream(root: &Path, flags: &[&str]) -> (u8, Vec<Json>) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(&arguments(root, flags, "--stream"), &mut NoStdin, &mut out, &mut err, || false);
    assert!(err.is_empty(), "{}", String::from_utf8_lossy(&err)); (code, records(&out))
}
fn bounds(range: &Json) -> (u64, u64) { (range.get("start").number(), range.get("end").number()) }
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }

#[test]
fn continuous_progressive_regex_reaches_large_files_with_distinct_variable_witnesses() {
    let tree = Tree::new("continuous-large");
    let source = format!("{} id1 id22 id333 ", "x".repeat(1024 * 1024 + 23));
    tree.file("src/large.rs", source.as_bytes());
    tree.file("src-old/decoy.rs", b"id99");
    let flags = ["--whole-file", "--regex", "id[0-9]{1,3}", "--directory", "src",
        "--count-all", "--skip-matches", "1", "--limit", "1", "--max-regex-work", "1073741824"];
    let (code, result) = invoke(&tree.0, &flags);
    assert_eq!(code, EXIT_PARTIAL, "omitted rows remain separate from complete input");
    assert!(!result.get("capture_limits_applied").flag());
    assert_eq!(result.get("scope").text(), "progressively-discovered-whole-files");
    assert_eq!(result.get("mode").text(), "decoded-text-regex");
    assert_eq!(result.get("capture_kind").text(), "match-witnesses-with-context");
    assert_eq!(result.get("regex_syntax").text(), "fcb-bounded-regex/1");
    assert_eq!(result.get("match_semantics").text(), "leftmost-longest-nonoverlapping");
    assert_eq!(result.get("anchor_scope").text(), "observed-stream");
    let summary = result.get("summary");
    assert!(summary.get("match_count_complete").flag());
    assert_eq!(summary.get("matches_seen").number(), 3);
    assert_eq!(summary.get("payload_bytes_read").number(), source.len() as u64);
    assert_eq!(summary.get("next_match_offset").number(), 2);
    let hits = result.get("hits").array();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].get("matched_text").text(), "id22");
    assert_eq!(hits[0].get("original_hex").text(), "69643232");
    let start = source.find("id22").unwrap() as u64;
    assert_eq!(bounds(hits[0].get("original_range")), (start, start + 4));
    assert_eq!(hits[0].get("context").get("match_range"), hits[0].get("original_range"));
    let (stream_code, rows) = stream(&tree.0, &flags);
    assert_eq!(stream_code, code);
    assert!(!rows[0].get("capture_limits_applied").flag());
    assert_eq!(rows[0].get("max_regex_work").number(), 1_073_741_824);
    let streamed: Vec<_> = rows.iter().filter(|row| row.get("type").text() == "match")
        .map(|row| row.get("match")).collect();
    assert_eq!(streamed, hits.iter().collect::<Vec<_>>());
    let terminal = rows.last().unwrap();
    assert_eq!(terminal.get("regex_transitions"), summary.get("regex_transitions"));
    assert!(terminal.get("match_count_complete").flag());
}

#[test]
fn continuous_project_regex_decodes_bomless_utf16_and_crosses_read_boundaries() {
    for little in [true, false] {
        let tree = Tree::new("continuous-utf16");
        let source = format!("{}😀id12! id345!", "x".repeat(8_191));
        let mut bytes = Vec::new();
        for unit in source.encode_utf16() {
            bytes.extend_from_slice(&if little { unit.to_le_bytes() } else { unit.to_be_bytes() });
        }
        tree.file("selected/read.rs", &bytes);
        tree.file("selected/ignored.rs", b"unread invalid UTF16");
        tree.file(".gitignore", b"selected/ignored.rs\n");
        tree.file("outside.rs", b"id99!");
        let flags = ["--whole-file", "--regex", "(?:😀)?id[0-9]{2,3}!", "--directory", "selected",
            "--encoding", if little { "utf16le" } else { "utf16be" }, "--count-all"];
        let (code, result) = invoke(&tree.0, &flags);
        assert_eq!(code, EXIT_OK);
        assert!(result.get("summary").get("scan_complete").flag());
        for (hit, expected) in result.get("hits").array().iter().zip(["😀id12!", "id345!"]) {
            let start = source.find(expected).unwrap();
            let original_start = source[..start].encode_utf16().count() * 2;
            let original_end = original_start + expected.encode_utf16().count() * 2;
            assert_eq!(bounds(hit.get("original_range")), (original_start as u64, original_end as u64));
            assert_eq!(hit.get("matched_text").text(), expected);
            assert_eq!(hit.get("original_hex").text(), hex(&bytes[original_start..original_end]));
            assert_eq!(hit.get("context").get("match_range"), hit.get("original_range"));
        }
        assert_eq!(result.get("hits").array().len(), 2);
        assert_eq!(result.get("summary").get("payload_bytes_read").number(), bytes.len() as u64);
        let (stream_code, rows) = stream(&tree.0, &flags);
        assert_eq!(stream_code, code);
        let streamed: Vec<_> = rows.iter().filter(|row| row.get("type").text() == "match")
            .map(|row| row.get("match")).collect();
        assert_eq!(streamed, result.get("hits").array().iter().collect::<Vec<_>>());
    }
}

#[test]
fn continuous_project_regex_has_one_work_allowance_across_files_and_terminal_records() {
    let tree = Tree::new("continuous-work");
    tree.file("a.rs", b"id12 "); tree.file("b.rs", b"id12 "); tree.file("c.rs", b"id12 ");
    let (_, one) = invoke(&tree.0, &["--whole-file", "--regex", "id[0-9]{2}", "--file", "a.rs", "--count-all"]);
    let spent = one.get("summary").get("regex_transitions").number();
    assert!(spent > 0);
    let allowance = spent.to_string();
    let flags = ["--whole-file", "--regex", "id[0-9]{2}", "--count-all", "--max-regex-work", allowance.as_str()];
    let (code, result) = invoke(&tree.0, &flags);
    assert_eq!(code, EXIT_PARTIAL);
    assert_eq!(result.get("summary").get("matches_seen").number(), 1);
    assert_eq!(result.get("summary").get("regex_transitions").number(), spent);
    assert!(!result.get("summary").get("match_count_complete").flag());
    let (code, rows) = stream(&tree.0, &flags);
    assert_eq!(code, EXIT_PARTIAL);
    let terminal = rows.last().unwrap();
    assert_eq!(terminal.get("stop_reason").text(), "regex-work-limit");
    assert_eq!(terminal.get("regex_transitions").number(), spent);
    assert_eq!(terminal.get("max_regex_work").number(), spent);
    assert!(!terminal.get("match_count_complete").flag());
    let (code, zero) = invoke(&tree.0, &["--whole-file", "--regex", "id", "--max-regex-work", "0"]);
    assert_eq!(code, EXIT_PARTIAL);
    assert_eq!(zero.get("summary").get("regex_transitions").number(), 0);
    assert!(!zero.get("summary").get("match_count_complete").flag());
}

#[test]
fn continuous_project_regex_keeps_refusal_and_true_eof_separate_from_capture_route() {
    let tree = Tree::new("continuous-refusal");
    let missing = tree.0.join("missing-root");
    for pattern in ["a+", "a.*b", "a{1,}"] {
        let (code, result) = invoke(&missing, &["--whole-file", "--regex", pattern]);
        assert_eq!(code, EXIT_ERROR);
        assert_eq!(result.get("error").get("code").text(), "REGEX_UNBOUNDED_MATCH");
    }
    tree.file("one.rs", b"fooX");
    for pattern in [r"foo\b", "foo$", r"foo\z"] {
        let (code, result) = invoke(&tree.0, &["--whole-file", "--regex", pattern,
            "--count-all", "--max-scan-bytes", "3"]);
        assert_eq!(code, EXIT_PARTIAL);
        assert_eq!(result.get("summary").get("matches_seen").number(), 0);
        assert!(!result.get("summary").get("match_count_complete").flag());
    }
    let (code, captured) = invoke(&tree.0, &["--regex", "foo.+"]);
    assert_eq!(code, EXIT_OK);
    assert!(captured.get("capture_limits_applied").flag());
    assert_eq!(captured.get("hits").array()[0].get("matched_text").text(), "fooX");
}

#[test]
fn continuous_project_regex_counts_past_catalog_retention_with_no_witness_rows() {
    let tree = Tree::new("continuous-discovery");
    for index in 0..1031 { tree.file(&format!("f{index:04}.rs"), b"id1 id22"); }
    let (code, result) = invoke(&tree.0, &["--whole-file", "--regex", "id[0-9]{1,2}",
        "--count-all", "--limit", "0"]);
    assert_eq!(code, EXIT_PARTIAL, "counted matches are intentionally omitted");
    assert!(result.get("hits").array().is_empty());
    let summary = result.get("summary");
    assert_eq!(summary.get("matches_seen").number(), 2062);
    assert!(summary.get("scan_complete").flag() && summary.get("match_count_complete").flag());
    assert!(summary.get("retained_catalog_files").number() <= 1024);
    assert!(summary.get("discovery_pages").number() > 4);
}

#[test]
fn progressive_regex_crosses_frozen_catalog_prefix_and_retains_later_occurrences() {
    let tree = Tree::new("large");
    for index in 0..4105 { tree.file(&format!("file-{index:04}.rs"), b"hit7"); }
    let (code, result) = invoke(&tree.0, &["--regex", "hit[0-9]+", "--skip-matches", "4096", "--limit", "2"]);
    assert_eq!(code, EXIT_PARTIAL, "the full count is distinct from two retained occurrences");
    assert_eq!(result.get("scope").text(), "progressively-discovered-bounded-captures");
    assert_eq!(result.get("strategy").text(), "bounded-complete-capture-regex");
    assert!(result.get("capture_limits_applied").flag());
    assert_eq!(result.get("aggregate_file_limit"), &Json::Null);
    let summary = result.get("summary");
    assert!(summary.get("scan_complete").flag() && summary.get("match_count_complete").flag());
    assert_eq!(summary.get("catalogued_files").number(), 4105);
    assert_eq!(summary.get("matches_seen").number(), 4105);
    assert!(summary.get("retained_catalog_files").number() <= 1024);
    assert!(summary.get("discovery_pages").number() > 4);
    assert_eq!(summary.get("next_match_offset").number(), 4098);
    let hits = result.get("hits").array();
    assert_eq!(hits.iter().map(|hit| hit.get("occurrence_id").number()).collect::<Vec<_>>(), [4097, 4098]);
    for hit in hits {
        assert_eq!(bounds(hit.get("original_range")), (0, 4));
        assert_eq!(hit.get("original_hex").text(), "68697437");
        assert!(hit.get("capture_complete").flag());
    }
}

#[test]
fn scoped_utf16_hits_are_identical_in_json_and_stream_and_respect_ancestor_rules() {
    let source = "α foo12 foo3";
    for little in [true, false] {
        let tree = Tree::new("encoding");
        let mut bytes = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
        for unit in source.encode_utf16() { bytes.extend_from_slice(&if little { unit.to_le_bytes() } else { unit.to_be_bytes() }); }
        tree.file("src/read.rs", &bytes);
        tree.file("src/ignored.rs", b"foo99"); tree.file("outside.rs", b"foo88");
        tree.file(".gitignore", b"src/ignored.rs\n");
        let flags = ["--regex", "foo[0-9]+", "--directory", "src"];
        let (code, result) = invoke(&tree.0, &flags); assert_eq!(code, EXIT_OK);
        let hits = result.get("hits").array(); assert_eq!(hits.len(), 2);
        for (hit, expected) in hits.iter().zip(["foo12", "foo3"]) {
            let start = source.find(expected).unwrap(); let end = start + expected.len();
            let original_start = 2 + source[..start].encode_utf16().count() * 2;
            let original_end = 2 + source[..end].encode_utf16().count() * 2;
            assert_eq!(bounds(hit.get("decoded_range")), (start as u64, end as u64));
            assert_eq!(bounds(hit.get("original_range")), (original_start as u64, original_end as u64));
            assert_eq!(hit.get("original_hex").text(), hex(&bytes[original_start..original_end]));
            assert_eq!(hit.get("matched_text").text(), expected);
            assert_eq!(hit.get("encoding").text(), if little { "utf16le" } else { "utf16be" });
        }
        let (code, rows) = stream(&tree.0, &flags); assert_eq!(code, EXIT_OK);
        assert!(rows[0].get("capture_limits_applied").flag());
        assert_eq!(rows[0].get("requested_scope_path").text(), "src");
        let streamed: Vec<_> = rows.iter().filter(|row| row.get("type").text() == "match").map(|row| row.get("match")).collect();
        assert_eq!(streamed, hits.iter().collect::<Vec<_>>());
        assert!(rows.last().unwrap().get("results_complete").flag());
    }
}

#[test]
fn counted_groups_share_progressive_json_and_stream_occurrences() {
    let tree = Tree::new("counted");
    tree.file("src/a.rs", b"id1 id22 ref333 id4444");
    tree.file("outside.rs", b"ref99");
    let flags = ["--regex", r"(?:id|ref)[0-9]{2,3}", "--directory", "src",
        "--skip-matches", "1", "--limit", "2"];
    let (code, result) = invoke(&tree.0, &flags);
    assert_eq!(code, EXIT_PARTIAL);
    let summary = result.get("summary");
    assert_eq!(summary.get("matches_seen").number(), 3);
    assert!(summary.get("match_count_complete").flag());
    let hits = result.get("hits").array();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].get("matched_text").text(), "ref333");
    assert_eq!(hits[1].get("matched_text").text(), "id444");
    assert_eq!(bounds(hits[0].get("original_range")), (9, 15));
    assert_eq!(bounds(hits[1].get("original_range")), (16, 21));
    let (stream_code, rows) = stream(&tree.0, &flags);
    assert_eq!(stream_code, code);
    let streamed: Vec<_> = rows.iter().filter(|row| row.get("type").text() == "match")
        .map(|row| row.get("match")).collect();
    assert_eq!(streamed, hits.iter().collect::<Vec<_>>());
    assert_eq!(rows.last().unwrap().get("matches_seen").number(), 3);
}

#[test]
fn dotall_and_strict_anchors_apply_to_each_complete_progressive_member() {
    let tree = Tree::new("assertions");
    let sources = ["BEGIN\nfirst\nEND", "BEGIN\nsecond\nEND"];
    tree.file("a.rs", sources[0].as_bytes());
    tree.file("b.rs", sources[1].as_bytes());
    tree.file("c.rs", b"BEGIN\nunfinished");
    let flags = ["--regex", r"(?s)\ABEGIN\b.*\bEND\z"];
    let (code, result) = invoke(&tree.0, &flags);
    assert_eq!(code, EXIT_OK);
    assert_eq!(result.get("summary").get("matches_seen").number(), 2);
    assert!(result.get("summary").get("match_count_complete").flag());
    let hits = result.get("hits").array();
    for (hit, source) in hits.iter().zip(sources) {
        assert_eq!(hit.get("matched_text").text(), source);
        assert_eq!(bounds(hit.get("original_range")), (0, source.len() as u64));
        assert_eq!(hit.get("original_hex").text(), hex(source.as_bytes()));
    }
    let (stream_code, rows) = stream(&tree.0, &flags);
    assert_eq!(stream_code, code);
    let streamed: Vec<_> = rows.iter().filter(|row| row.get("type").text() == "match")
        .map(|row| row.get("match")).collect();
    assert_eq!(streamed, hits.iter().collect::<Vec<_>>());
}

#[test]
fn oversized_malformed_and_io_limited_members_never_turn_into_complete_no_match() {
    let tree = Tree::new("coverage");
    tree.file("valid.rs", b"foo12");
    tree.file("malformed.rs", b"foo12\xff");
    tree.file("oversized.rs", &vec![b'x'; 1024 * 1024 + 1]);
    let (code, result) = invoke(&tree.0, &["--regex", "foo[0-9]+"]);
    assert_eq!(code, EXIT_PARTIAL);
    assert_eq!(result.get("hits").array().len(), 1);
    assert_eq!(result.get("oversized_files").number(), 1);
    assert_eq!(result.get("unsupported_files").number(), 1);
    assert!(!result.get("summary").get("match_count_complete").flag());
    let (code, absent) = invoke(&tree.0, &["--regex", "absent"]);
    assert_eq!(code, EXIT_PARTIAL); assert_eq!(absent.get("summary").get("matches_seen").number(), 0);
    let (code, limited) = invoke(&tree.0, &["--regex", "foo[0-9]+", "--file", "valid.rs", "--max-scan-bytes", "3"]);
    assert_eq!(code, EXIT_PARTIAL); assert!(limited.get("hits").array().is_empty());
    assert!(!limited.get("summary").get("scan_complete").flag());
    assert!(limited.get("summary").get("payload_bytes_read").number() <= 3);
    let (code, complete) = invoke(&tree.0, &["--regex", "absent", "--file", "valid.rs"]);
    assert_eq!(code, EXIT_NO_MATCH); assert!(complete.get("summary").get("results_complete").flag());
}

#[test]
fn long_match_witnesses_and_count_only_search_do_not_change_match_ranges_or_counts() {
    let tree = Tree::new("witness"); tree.file("source.rs", &vec![b'x'; 2048]);
    let (code, result) = invoke(&tree.0, &["--regex", "x+"]);
    assert_eq!(code, EXIT_OK);
    let hit = &result.get("hits").array()[0];
    assert_eq!(bounds(hit.get("original_range")), (0, 2048));
    assert_eq!(bounds(hit.get("witness_range")), (0, 1024));
    assert!(!hit.get("witness_complete").flag());
    assert_eq!(hit.get("matched_text").text().len(), 1024);
    let (code, count) = invoke(&tree.0, &["--regex", "x+", "--limit", "0"]);
    assert_eq!(code, EXIT_PARTIAL); assert!(count.get("hits").array().is_empty());
    assert_eq!(count.get("summary").get("matches_seen").number(), 1);
    assert!(count.get("summary").get("match_count_complete").flag());
}

enum Action { Cancel, BreakWrite, FailFlush }
struct Observer { bytes: Vec<u8>, canceled: Rc<Cell<bool>>, action: Action, matched: bool, poisoned: bool }
impl Write for Observer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        assert!(!self.poisoned, "no further writes after delivery became uncertain");
        let matched = bytes.windows(b"\"type\":\"match\"".len()).any(|part| part == b"\"type\":\"match\"");
        if matched && matches!(self.action, Action::BreakWrite) {
            self.bytes.extend_from_slice(&bytes[..bytes.len().min(11)]); self.poisoned = true;
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "consumer closed"));
        }
        self.bytes.extend_from_slice(bytes);
        self.matched |= matched;
        if matched && matches!(self.action, Action::Cancel) { self.canceled.set(true); }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        if self.matched && matches!(self.action, Action::FailFlush) {
            self.poisoned = true; return Err(io::Error::new(io::ErrorKind::BrokenPipe, "flush failed"));
        }
        Ok(())
    }
}

#[test]
fn cancellation_keeps_finalized_counts_and_poisoned_transport_stops_without_recovery_records() {
    let tree = Tree::new("delivery"); tree.file("source.rs", b"foo12 foo3");
    for action in [Action::Cancel, Action::BreakWrite, Action::FailFlush] {
        let canceled = Rc::new(Cell::new(false));
        let mut out = Observer { bytes: Vec::new(), canceled: Rc::clone(&canceled), action, matched: false, poisoned: false };
        let mut err = Vec::new();
        let code = run(&arguments(&tree.0, &["--regex", "foo[0-9]+"], "--stream"),
            &mut NoStdin, &mut out, &mut err, || canceled.get());
        if canceled.get() {
            assert_eq!(code, EXIT_CANCELED); assert!(err.is_empty());
            let rows = records(&out.bytes); let terminal = rows.last().unwrap();
            assert_eq!(terminal.get("matches_seen").number(), 2);
            assert_eq!(terminal.get("retained_hits").number(), 2);
            assert_eq!(terminal.get("delivered_hits").number(), 1);
            assert!(!terminal.get("results_complete").flag());
            assert_eq!(terminal.get("stop_reason").text(), "canceled");
        } else {
            assert_eq!(code, EXIT_ERROR); assert!(out.poisoned);
            assert!(String::from_utf8_lossy(&err).contains("CLI_OUTPUT_INTERRUPTED"));
            assert!(!String::from_utf8_lossy(&out.bytes).contains("\"type\":\"terminal\""));
        }
    }
}

#[test]
fn unsupported_patterns_and_scope_options_fail_explicitly_before_member_matching() {
    let tree = Tree::new("errors"); tree.file("source.rs", b"a");
    for pattern in ["a*", "(?=a)a", r"(a)\1", "a{2,1}"] {
        let (code, result) = invoke(&tree.0, &["--regex", pattern]);
        assert_eq!(code, EXIT_ERROR);
        assert!(result.get("error").get("code").text().starts_with("REGEX_"));
        assert_eq!(result.get("summary").get("payload_bytes_read").number(), 0);
    }
    for flags in [vec!["--max-regex-work", "1"], vec!["--ignore-case"], vec!["--max-files", "10"], vec!["--encoding", "auto"]] {
        let mut query = vec!["--regex", "a+"]; query.extend(flags);
        let (code, result) = invoke(&tree.0.join("unused-root"), &query);
        assert_eq!(code, EXIT_ERROR);
        assert_eq!(result.get("summary").get("payload_bytes_read").number(), 0);
    }
}
