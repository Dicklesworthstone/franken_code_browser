#![forbid(unsafe_code)]
#![cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]

//! Public CLI regressions for interleaved discovery and whole-file search.
//! Oracles are original bytes/counts, not another catalog search implementation.
mod support;
use std::{cell::Cell, ffi::OsString, fs, io::{self, Read, Write}, path::{Path, PathBuf}, rc::Rc,
    sync::atomic::{AtomicU64, Ordering}};
use fcb_app::{run, EXIT_CANCELED, EXIT_ERROR, EXIT_NO_MATCH, EXIT_OK, EXIT_PARTIAL};
use support::{Json, parse};

struct Tree(PathBuf);
impl Tree {
    fn new(label: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let path = std::env::temp_dir().join(format!("fcb-progressive-cli-{label}-{}-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&path).unwrap(); Self(path)
    }
    fn file(&self, name: impl AsRef<Path>, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name); fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap(); path
    }
    // Preserve the fixture for the independent qualification runner.
}
struct NoStdin;
impl Read for NoStdin { fn read(&mut self, _: &mut [u8]) -> io::Result<usize> { panic!("workspace search consumed stdin") } }
fn arguments(root: &Path, flags: &[&str], output: Option<&str>) -> Vec<OsString> {
    arguments_with_policy(root, flags, output, Some("--respect-ignores"))
}
fn arguments_with_policy(root: &Path, flags: &[&str], output: Option<&str>, policy: Option<&str>) -> Vec<OsString> {
    let mut args = vec!["search".into(), root.as_os_str().to_owned(), "--workspace".into(),
        "--whole-file".into(), "--progressive".into()];
    if let Some(policy) = policy { args.push(policy.into()); }
    args.extend(flags.iter().map(OsString::from));
    if let Some(output) = output { args.push(output.into()); }
    args
}
fn invoke(root: &Path, flags: &[&str]) -> (u8, Json) {
    invoke_with_policy(root, flags, Some("--respect-ignores"))
}
fn invoke_with_policy(root: &Path, flags: &[&str], policy: Option<&str>) -> (u8, Json) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(&arguments_with_policy(root, flags, Some("--json"), policy), &mut NoStdin, &mut out, &mut err, || false);
    assert!(err.is_empty(), "{}", String::from_utf8_lossy(&err));
    let json = parse(&out).unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out)));
    assert_eq!(json.get("schema").text(), "fcb.progressive-search/1");
    (code, json)
}
fn records(bytes: &[u8]) -> Vec<Json> {
    assert!(bytes.ends_with(b"\n"), "incomplete record");
    let rows: Vec<_> = bytes.split(|b| *b == b'\n').filter(|row| !row.is_empty()).map(|row| parse(row).unwrap()).collect();
    for (sequence, row) in rows.iter().enumerate() {
        assert_eq!(row.get("schema").text(), "fcb.progressive-search-stream/1");
        assert_eq!(row.get("sequence").number(), sequence as u64);
        assert_eq!(row.get("owner").number(), 1); assert_eq!(row.get("query_generation").number(), 1);
    }
    assert_eq!(rows.iter().filter(|row| row.get("type").text() == "terminal").count(), 1);
    assert_eq!(rows.last().unwrap().get("type").text(), "terminal"); rows
}
fn stream(root: &Path, flags: &[&str]) -> (u8, Vec<Json>) {
    stream_with_policy(root, flags, Some("--respect-ignores"))
}
fn stream_with_policy(root: &Path, flags: &[&str], policy: Option<&str>) -> (u8, Vec<Json>) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(&arguments_with_policy(root, flags, Some("--stream"), policy), &mut NoStdin, &mut out, &mut err, || false);
    assert!(err.is_empty(), "{}", String::from_utf8_lossy(&err)); (code, records(&out))
}
fn bounds(hit: &Json) -> (u64, u64) {
    (hit.get("original_range").get("start").number(), hit.get("original_range").get("end").number())
}
fn utf16(text: &str, little: bool) -> Vec<u8> {
    format!("\u{feff}{text}").encode_utf16().flat_map(|unit|
        if little { unit.to_le_bytes() } else { unit.to_be_bytes() }).collect()
}

#[test]
fn searches_beyond_the_old_cumulative_path_quota_with_bounded_retention() {
    let tree = Tree::new("path-quota");
    let mut path_bytes = 0usize;
    for index in 0..3000 {
        let name = format!("file-{index:04}-{}.rs", "p".repeat(190));
        path_bytes += name.len(); tree.file(&name, b"x");
    }
    assert!(path_bytes > 512 * 1024);
    let (code, result) = invoke(&tree.0, &["--text", "x", "--count-all", "--limit", "4"]);
    assert_eq!(code, EXIT_PARTIAL); // Counts complete; the retained rows are intentionally bounded.
    let summary = result.get("summary");
    assert!(summary.get("scan_complete").flag() && summary.get("match_count_complete").flag());
    assert_eq!(summary.get("catalogued_files").number(), 3000);
    assert_eq!(summary.get("files_examined").number(), 3000);
    assert_eq!(summary.get("matches_seen").number(), 3000);
    assert!(summary.get("retained_catalog_pages").number() <= 4);
    assert!(summary.get("retained_catalog_files").number() <= 1024);
    assert!(summary.get("discovery_pages").number() > 4);
    assert_eq!(result.get("aggregate_file_limit"), &Json::Null);
    assert_eq!(result.get("aggregate_path_byte_limit"), &Json::Null);
    assert_eq!(result.get("discovery_limits").get("max_path_bytes").number(), 2048);
    for (position, hit) in result.get("hits").array().iter().enumerate() {
        assert_eq!(hit.get("file_id").number(), position as u64 + 1);
        assert_eq!(bounds(hit), (0, 1)); assert_eq!(hit.get("original_hex").text(), "78");
    }
    // A later occurrence window reaches entries beyond the old path budget,
    // without depending on lexical/insertion order of a directory iterator.
    let (_, last) = invoke(&tree.0, &["--text", "x", "--count-all", "--limit", "4", "--skip-matches", "2996"]);
    assert_eq!(last.get("hits").array().iter().map(|hit| hit.get("file_id").number()).collect::<Vec<_>>(),
        [2997, 2998, 2999, 3000]);
    assert!(last.get("summary").get("scan_complete").flag());
    assert_eq!(last.get("summary").get("next_match_offset"), &Json::Null);
    // The existing explicit frozen route keeps its schema and finite catalog.
    let mut args = arguments(&tree.0, &["--text", "x", "--count-all", "--limit", "4", "--max-files", "65536"], Some("--json"));
    args.retain(|arg| arg != "--progressive");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(run(&args, &mut NoStdin, &mut out, &mut err, || false), EXIT_PARTIAL);
    assert!(err.is_empty()); let old = parse(&out).unwrap();
    assert_eq!(old.get("schema").text(), "fcb.cli/1");
    assert!(!old.get("discovery_complete").flag());
    assert!(old.get("known_files").number() < 3000);
}

#[test]
fn utf16_lowercase_identifiers_and_raw_paths_keep_exact_witnesses() {
    use std::os::unix::ffi::OsStringExt;
    let tree = Tree::new("encoding");
    let raw_name = vec![b'a', 0xff, b'.', b'r', b's'];
    tree.file(OsString::from_vec(raw_name.clone()), &utf16("K K k", false));
    let (code, result) = invoke(&tree.0, &["--text", "k", "--ignore-case", "--count-all"]);
    assert_eq!(code, EXIT_OK);
    let hits = result.get("hits").array(); assert_eq!(hits.len(), 3);
    assert_eq!(result.get("capture_kind").text(), "literal-witnesses-with-context");
    assert_eq!(result.get("retained_context_bytes").number(), 36);
    for ((hit, range), witness) in hits.iter().zip([(2, 4), (6, 8), (10, 12)]).zip(["212a", "004b", "006b"]) {
        assert_eq!(bounds(hit), range); assert_eq!(hit.get("original_hex").text(), witness);
        assert_eq!(hit.get("encoding").text(), "utf16be");
        assert_eq!(hit.get("path").get("hex").text(), "61ff2e7273");
        let context = hit.get("context");
        assert_eq!(context.get("original_hex").text(), "feff212a0020004b0020006b");
        assert_eq!(context.get("text").text(), "K K k");
        assert!(context.get("complete").flag());
        assert_eq!(context.get("match_range"), hit.get("original_range"));
        let matched = context.get("match_decoded_range");
        let (start, end) = (matched.get("start").number() as usize, matched.get("end").number() as usize);
        assert_eq!(&context.get("text").text()[start..end], hit.get("matched_text").text());
    }
    assert_eq!(hits.iter().map(|hit| hit.get("matched_text").text()).collect::<Vec<_>>(), ["K", "K", "k"]);
    let (code, streamed) = stream(&tree.0, &["--text", "k", "--ignore-case", "--count-all"]);
    assert_eq!(code, EXIT_OK);
    let rows: Vec<_> = streamed.iter().filter(|row| row.get("type").text() == "match").map(|row| row.get("match")).collect();
    assert_eq!(rows, hits.iter().collect::<Vec<_>>());
    assert!(streamed.last().unwrap().get("results_complete").flag());

    let tokens = Tree::new("identifiers");
    tokens.file("source.rs", &utf16("foo foobar foo_ Foo foo", true));
    let (code, result) = invoke(&tokens.0, &["--identifier", "foo"]);
    assert_eq!(code, EXIT_OK);
    assert_eq!(result.get("hits").array().iter().map(bounds).collect::<Vec<_>>(), [(2, 8), (42, 48)]);
    assert!(!result.get("compiler_resolved").flag());
}

#[test]
fn progressive_budget_stops_keep_same_observation_partial_context_in_json_and_stream() {
    let tree = Tree::new("partial-context");
    tree.file("a.rs", b"before needle trailing source not observed");
    let flags = ["--text", "needle", "--max-scan-bytes", "13"];
    let (code, result) = invoke(&tree.0, &flags);
    assert_eq!(code, EXIT_PARTIAL);
    let context = result.get("hits").array()[0].get("context");
    assert!(!context.get("complete").flag());
    assert_eq!(context.get("original_hex").text(), "6265666f7265206e6565646c65");
    assert_eq!(context.get("text"), &Json::Null);
    assert_eq!(context.get("text_unavailable_reason").text(), "insufficient-scalar-context");
    let (code, records) = stream(&tree.0, &flags);
    assert_eq!(code, EXIT_PARTIAL);
    let row = records.iter().find(|row| row.get("type").text() == "match").unwrap();
    assert_eq!(row.get("match").get("context"), context);
    assert_eq!(records.last().unwrap().get("payload_bytes_read").number(), 13);
}

#[test]
fn expression_scope_ignores_and_incomplete_sources_never_create_false_negatives() {
    let tree = Tree::new("expression");
    tree.file(".gitignore", b"ignored.rs\n");
    tree.file("src/good.rs", &utf16("needle required needle", true));
    tree.file("src/ignored.rs", b"needle required");
    tree.file("src/forbidden.rs", b"needle required forbidden");
    tree.file("src/other.txt", b"needle required");
    tree.file("src/malformed.rs", b"needle required\xff");
    let flags = ["--query", "needle required -forbidden path:src lang:rust", "--limit", "2"];
    let (code, result) = invoke(&tree.0, &flags);
    assert_eq!(code, EXIT_PARTIAL);
    assert_eq!(result.get("hits").array().len(), 2);
    assert!(result.get("hits").array().iter().all(|hit| hit.get("path").get("display").text() == "src/good.rs"));
    assert_eq!(result.get("unsupported_files").number(), 1);
    assert_eq!(result.get("summary").get("metadata_excluded_files").number(), 2);
    assert!(result.get("count_all_matches").flag());
    assert!(!result.get("summary").get("scan_complete").flag());
    assert!(result.get("discovery").get("excluded_entries").number() > 0);
    assert_eq!(result.get("diagnostics").array().len(), 1);
    assert_eq!(result.get("diagnostics").array()[0].get("file_state").text(), "unsupported-text");

    let partial = Tree::new("partial-expression");
    partial.file("large.rs", format!("{}required", "needle ".repeat(100)).as_bytes());
    let (code, result) = invoke(&partial.0, &["--query", "needle required", "--max-scan-bytes", "64"]);
    assert_eq!(code, EXIT_PARTIAL); assert!(result.get("hits").array().is_empty());
    assert_eq!(result.get("matches_seen").number(), 0);
    assert_eq!(result.get("payload_bytes_read").number(), 64);
    assert_eq!(result.get("stop_reason").text(), "byte-limit");

    let bad_rules = Tree::new("bad-rules");
    bad_rules.file("bad/.gitignore", b"[unsupported"); bad_rules.file("bad/hidden.rs", b"needle");
    bad_rules.file("safe.rs", b"other");
    let (code, rows) = stream(&bad_rules.0, &["--text", "needle"]);
    assert_eq!(code, EXIT_PARTIAL);
    let terminal = rows.last().unwrap();
    assert_eq!(terminal.get("matches_seen").number(), 0);
    assert_eq!(terminal.get("failed_rule_files").number(), 1);
    assert!(!terminal.get("rule_policy_complete").flag() && !terminal.get("discovery_complete").flag());
}

#[test]
fn explicit_override_searches_ignored_and_generated_files_in_every_content_mode() {
    let tree = Tree::new("include-excluded");
    tree.file(".gitignore", b"ignored.rs\n");
    tree.file("visible.rs", b"needle");
    tree.file("ignored.rs", b"needle");
    tree.file("target/generated.rs", b"needle");
    tree.file(".fcb-cache/internal.rs", b"needle");
    for flags in [vec!["--text", "needle", "--count-all"],
        vec!["--identifier", "needle", "--count-all"], vec!["--query", "needle lang:rust"]] {
        let (code, restricted) = invoke(&tree.0, &flags);
        assert_eq!(code, EXIT_OK);
        assert_eq!(restricted.get("discovery_policy").text(), "repository-rules-v1");
        assert!(restricted.get("rule_files_enabled").flag());
        assert_eq!(restricted.get("hits").array().len(), 1);
        assert_eq!(restricted.get("hits").array()[0].get("path").get("display").text(), "visible.rs");

        let (code, included) = invoke_with_policy(&tree.0, &flags, Some("--include-excluded"));
        assert_eq!(code, EXIT_OK);
        assert_eq!(included.get("discovery_policy").text(), "all-regular-files/no-rule-files-v1");
        assert!(!included.get("rule_files_enabled").flag());
        assert_eq!(included.get("rule_policy"), &Json::Null);
        let hits = included.get("hits").array();
        let mut paths: Vec<_> = hits.iter().map(|hit| hit.get("path").get("display").text()).collect();
        paths.sort_unstable();
        assert_eq!(paths, ["ignored.rs", "target/generated.rs", "visible.rs"]);
        assert!(hits.iter().all(|hit| bounds(hit) == (0, 6) && hit.get("original_hex").text() == "6e6565646c65"));
        assert_eq!(included.get("summary").get("matches_seen").number(), 3);
        assert!(included.get("summary").get("results_complete").flag());
        assert!(included.get("summary").get("rule_policy_complete").flag());
        // Internal product artifacts remain excluded independently of the override.
        assert_eq!(included.get("discovery").get("excluded_entries").number(), 1);
    }

    for (policy, expected) in [("--respect-ignores", 1), ("--include-excluded", 3)] {
        let (code, rows) = stream_with_policy(&tree.0, &["--text", "needle", "--count-all"], Some(policy));
        assert_eq!(code, EXIT_OK);
        let start = &rows[0];
        assert_eq!(start.get("type").text(), "start");
        assert_eq!(start.get("respect_ignores").flag(), policy == "--respect-ignores");
        assert_eq!(start.get("include_excluded").flag(), policy == "--include-excluded");
        for row in rows.iter().filter(|row| row.get("type").text() == "progress") {
            assert_eq!(row.get("search").get("discovery_policy"), start.get("discovery_policy"));
            assert_eq!(row.get("search").get("rule_files_enabled").flag(), policy == "--respect-ignores");
        }
        assert_eq!(rows.iter().filter(|row| row.get("type").text() == "match").count(), expected);
        assert_eq!(rows.last().unwrap().get("matches_seen").number(), expected as u64);
        assert!(rows.last().unwrap().get("results_complete").flag());
    }
}

#[test]
fn explicit_override_does_not_load_invalid_repository_rules() {
    let tree = Tree::new("override-invalid-rules");
    tree.file("bad/.gitignore", b"[unsupported");
    tree.file("bad/hidden.rs", b"needle");
    tree.file("safe.rs", b"other");
    let flags = ["--query", "needle lang:rust"];
    let (code, restricted) = invoke(&tree.0, &flags);
    assert_eq!(code, EXIT_PARTIAL);
    assert_eq!(restricted.get("summary").get("failed_rule_files").number(), 1);
    assert!(restricted.get("hits").array().is_empty());

    let (code, included) = invoke_with_policy(&tree.0, &flags, Some("--include-excluded"));
    assert_eq!(code, EXIT_OK);
    assert!(!included.get("rule_files_enabled").flag());
    assert_eq!(included.get("rule_policy"), &Json::Null);
    assert_eq!(included.get("hits").array().len(), 1);
    assert_eq!(included.get("hits").array()[0].get("path").get("display").text(), "bad/hidden.rs");
    // The language scope prevents the invalid configuration file from being
    // read as source payload, either. Only the two Rust sources are read.
    assert_eq!(included.get("summary").get("payload_bytes_read").number(), 11);
    assert_eq!(included.get("summary").get("failed_rule_files").number(), 0);
    assert_eq!(included.get("summary").get("unresolved_rule_paths").number(), 0);
    assert!(included.get("summary").get("rule_policy_complete").flag());
    assert!(included.get("summary").get("results_complete").flag());
    let (code, rows) = stream_with_policy(&tree.0, &flags, Some("--include-excluded"));
    assert_eq!(code, EXIT_OK);
    let terminal = rows.last().unwrap();
    assert_eq!(terminal.get("matches_seen").number(), 1);
    assert_eq!(terminal.get("failed_rule_files").number(), 0);
    assert!(terminal.get("rule_policy_complete").flag() && terminal.get("discovery_complete").flag());
}

#[test]
fn traversal_omissions_and_result_windows_remain_explicit() {
    let deep = Tree::new("depth");
    let nested = std::iter::repeat_n("d", 35).collect::<Vec<_>>().join("/");
    deep.file(format!("{nested}/hidden.rs"), b"needle");
    deep.file("safe.rs", b"other");
    let (code, result) = invoke(&deep.0, &["--text", "needle"]);
    assert_eq!(code, EXIT_PARTIAL); assert!(result.get("hits").array().is_empty());
    assert!(!result.get("summary").get("discovery_complete").flag());
    assert!(result.get("summary").get("discovery").get("depth_limited").number() > 0);
    let window = Tree::new("window"); window.file("source.rs", b"banana banana banana");
    let (code, result) = invoke(&window.0, &["--text", "ana", "--skip-matches", "3", "--limit", "2", "--count-all"]);
    assert_eq!(code, EXIT_PARTIAL);
    assert_eq!(result.get("hits").array().iter().map(bounds).collect::<Vec<_>>(), [(10, 13), (15, 18)]);
    assert_eq!(result.get("summary").get("matches_seen").number(), 6);
    assert_eq!(result.get("summary").get("next_match_offset").number(), 5);
    assert_eq!(result.get("retained_witness_bytes").number(), 3);
    assert!(result.get("summary").get("scan_complete").flag());
    let (code, absent) = invoke(&window.0, &["--text", "absent"]);
    assert_eq!(code, EXIT_NO_MATCH); assert!(absent.get("summary").get("results_complete").flag());
}

enum Action { CancelMatch, CancelActive, Rewrite(PathBuf), BreakMatch, FailFlush }
struct Observer {
    bytes: Vec<u8>, record_start: usize, acted: bool, poisoned: bool,
    canceled: Rc<Cell<bool>>, action: Action,
}
impl Write for Observer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        assert!(!self.poisoned, "continued delivery after the first transport failure");
        if matches!(self.action, Action::BreakMatch) && bytes.windows(b"\"type\":\"match\"".len()).any(|b| b == b"\"type\":\"match\"") {
            self.bytes.extend_from_slice(&bytes[..bytes.len().min(11)]);
            self.poisoned = true;
            // A writer can fail after an unknown partial transfer; no repair is valid.
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "closed consumer"));
        }
        self.bytes.extend_from_slice(bytes);
        if bytes.ends_with(b"\n") {
            let row = parse(&self.bytes[self.record_start..]).unwrap(); self.record_start = self.bytes.len();
            if !self.acted {
                let kind = row.get("type").text();
                match &self.action {
                    Action::CancelMatch if kind == "match" => { self.canceled.set(true); self.acted = true; }
                    Action::CancelActive if kind == "progress" && row.get("search").get("payload_bytes_read").number() > 0
                        && row.get("search").get("retained_hits").number() == 0 => { self.canceled.set(true); self.acted = true; }
                    Action::Rewrite(path) if kind == "match" => { fs::write(path, b"changed live bytes").unwrap(); self.acted = true; }
                    Action::FailFlush if kind == "match" => { self.acted = true; }
                    _ => {},
                }
            }
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        if matches!(self.action, Action::FailFlush) && self.acted {
            self.poisoned = true; return Err(io::Error::new(io::ErrorKind::BrokenPipe, "failed flush"));
        }
        Ok(())
    }
}
fn observed(root: &Path, flags: &[&str], action: Action) -> (u8, Observer, Vec<u8>) {
    let canceled = Rc::new(Cell::new(false));
    let mut out = Observer { bytes: Vec::new(), record_start: 0, acted: false, poisoned: false,
        canceled: Rc::clone(&canceled), action };
    let mut err = Vec::new();
    let code = run(&arguments(root, flags, Some("--stream")), &mut NoStdin, &mut out, &mut err, || canceled.get());
    (code, out, err)
}

#[test]
fn cancellation_preserves_only_finalized_counts_and_cleanly_delivered_witnesses() {
    let tree = Tree::new("cancel-finalized"); tree.file("source.rs", b"needle needle");
    let (code, out, err) = observed(&tree.0, &["--text", "needle"], Action::CancelMatch);
    assert_eq!(code, EXIT_CANCELED); assert!(out.acted && err.is_empty());
    let rows = records(&out.bytes); let terminal = rows.last().unwrap();
    assert_eq!(terminal.get("matches_seen").number(), 2);
    assert_eq!(terminal.get("retained_hits").number(), 2);
    assert_eq!(terminal.get("delivered_hits").number(), 1);
    assert!(!terminal.get("results_complete").flag());
    assert_eq!(terminal.get("stop_reason").text(), "canceled");

    let large = Tree::new("cancel-active");
    let mut bytes = b"needle ".to_vec(); bytes.extend(vec![b'x'; 6 * 1024 * 1024]); bytes.extend_from_slice(b" required");
    large.file("source.rs", &bytes);
    let (code, out, err) = observed(&large.0, &["--query", "needle required"], Action::CancelActive);
    assert_eq!(code, EXIT_CANCELED); assert!(out.acted && err.is_empty());
    let rows = records(&out.bytes); let terminal = rows.last().unwrap();
    assert!(terminal.get("payload_bytes_read").number() > 0);
    assert_eq!(terminal.get("matches_seen").number(), 0);
    assert_eq!(terminal.get("delivered_hits").number(), 0);
    assert_eq!(terminal.get("files_unexamined").number(), 1);
    assert!(!terminal.get("match_count_complete").flag());
}

#[test]
fn delivered_witnesses_survive_live_edit_and_poisoned_output_never_gets_a_terminal() {
    let tree = Tree::new("delivery"); let source = tree.file("source.rs", b"needle needle");
    let (code, out, err) = observed(&tree.0, &["--text", "needle"], Action::Rewrite(source.clone()));
    assert_eq!(code, EXIT_OK); assert!(out.acted && err.is_empty());
    let rows = records(&out.bytes);
    let hits: Vec<_> = rows.iter().filter(|row| row.get("type").text() == "match").map(|row| row.get("match")).collect();
    assert_eq!(hits.len(), 2);
    assert!(hits.iter().all(|hit| hit.get("original_hex").text() == "6e6565646c65"));
    assert_eq!(fs::read(&source).unwrap(), b"changed live bytes");
    for action in [Action::BreakMatch, Action::FailFlush] {
        fs::write(&source, b"needle needle").unwrap();
        let (code, out, err) = observed(&tree.0, &["--text", "needle"], action);
        assert_eq!(code, EXIT_ERROR); assert!(out.poisoned);
        assert!(String::from_utf8_lossy(&err).contains("CLI_OUTPUT_INTERRUPTED"));
        assert!(!String::from_utf8_lossy(&out.bytes).contains("\"type\":\"terminal\""));
    }
}

#[test]
fn explicit_encoding_searches_bomless_utf16_and_preserves_the_original_bytes() {
    for (little, encoding, hex) in [(true, "utf16le", "3dd800de"), (false, "utf16be", "d83dde00")] {
        let tree = Tree::new(encoding);
        let source = utf16("x😀 token", little);
        tree.file("source.rs", &source[2..]);
        let flags = ["--encoding", encoding, "--query", "😀 token", "--count-all"];
        let (code, doc) = invoke(&tree.0, &flags);
        assert_eq!(code, EXIT_OK, "{doc:?}");
        assert_eq!(doc.get("requested_encoding").text(), encoding);
        let hits = doc.get("hits").array();
        assert_eq!(hits.len(), 1);
        assert_eq!(bounds(&hits[0]), (2, 6));
        assert_eq!(hits[0].get("encoding").text(), encoding);
        assert_eq!(hits[0].get("original_hex").text(), hex);
        assert_eq!(hits[0].get("context").get("text").text(), "x😀 token");
        let (code, rows) = stream(&tree.0, &flags);
        assert_eq!(code, EXIT_OK);
        assert_eq!(rows[0].get("requested_encoding").text(), encoding);
        assert!(rows.last().unwrap().get("match_count_complete").flag());

        // A trailing half code unit makes this observation incomplete.
        let mut broken = source[2..].to_vec();
        broken.push(0);
        tree.file("source.rs", &broken);
        let (code, doc) = invoke(&tree.0, &flags);
        assert_eq!(code, EXIT_PARTIAL);
        assert!(!doc.get("summary").get("match_count_complete").flag());
        assert!(doc.get("hits").array().is_empty());
    }
}

#[test]
fn explicit_errors_and_human_output_use_the_new_route_without_source_side_effects() {
    let tree = Tree::new("arguments");
    let missing = tree.0.join("never-opened");
    let (code, result) = invoke(&missing, &["--text", "x", "--max-files", "128"]);
    assert_eq!(code, EXIT_ERROR);
    assert_eq!(result.get("error").get("code").text(), "CLI_PROGRESSIVE_UNSUPPORTED_OPTIONS");
    let (code, rows) = stream(&missing, &["--raw-hex", "f"]);
    assert_eq!(code, EXIT_ERROR); assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].get("payload_bytes_read").number(), 0);
    for (flags, policy, error) in [
        (vec!["--text", "x"], None, "CLI_PROGRESSIVE_REQUIRES_DISCOVERY_POLICY"),
        (vec!["--text", "x", "--include-excluded"], Some("--respect-ignores"), "CLI_INCOMPATIBLE_OPTIONS"),
    ] {
        let (code, result) = invoke_with_policy(&missing, &flags, policy);
        assert_eq!(code, EXIT_ERROR);
        assert_eq!(result.get("error").get("code").text(), error);
        assert_eq!(result.get("summary").get("payload_bytes_read").number(), 0);
        let (code, rows) = stream_with_policy(&missing, &flags, policy);
        assert_eq!(code, EXIT_ERROR); assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].get("error").get("code").text(), error);
        assert_eq!(rows[0].get("payload_bytes_read").number(), 0);
    }
    tree.file("control\u{1b}.rs", b"needle");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(run(&arguments(&tree.0, &["--text", "needle"], None), &mut NoStdin, &mut out, &mut err, || false), EXIT_OK);
    assert!(err.is_empty() && !out.contains(&0x1b));
    let text = std::str::from_utf8(&out).unwrap();
    assert!(text.contains("bytes 0..6") && text.contains("1 files examined from 1 discovered files"));
    assert!(text.contains("repository-rules-v1"));
    out.clear();
    assert_eq!(run(&arguments_with_policy(&tree.0, &["--text", "needle"], None, Some("--include-excluded")),
        &mut NoStdin, &mut out, &mut err, || false), EXIT_OK);
    assert!(err.is_empty() && !out.contains(&0x1b));
    assert!(std::str::from_utf8(&out).unwrap().contains("all-regular-files/no-rule-files-v1"));
}

#[test]
fn file_and_folder_targets_retain_project_paths_and_visit_only_selected_members() {
    let tree = Tree::new("scoped");
    tree.file("src/a.rs", b"token");
    tree.file("src/nested/b.rs", b"token");
    tree.file("src/ignore.rs", b"token");
    tree.file(".gitignore", b"src/ignore.rs\n");
    tree.file("src-other/c.rs", b"token");
    let (code, page) = invoke(&tree.0, &["--text", "token", "--directory", "src"]);
    assert_eq!(code, EXIT_OK);
    assert_eq!(page.get("discovery_scope").text(), "directory");
    assert_eq!(page.get("scope_path").text(), "src");
    assert_eq!(page.get("summary").get("catalogued_files").number(), 2);
    assert_eq!(page.get("summary").get("matches_seen").number(), 2);
    let (code, records) = stream(&tree.0, &["--identifier", "token", "--file", "src/nested/b.rs"]);
    assert_eq!(code, EXIT_OK);
    assert_eq!(records[0].get("requested_scope_kind").text(), "file");
    assert_eq!(records[0].get("requested_scope_path").text(), "src/nested/b.rs");
    assert_eq!(records.last().unwrap().get("catalogued_files").number(), 1);
    assert_eq!(records.last().unwrap().get("payload_bytes_read").number(), 5);
    for flags in [
        vec!["--directory", "../src"], vec!["--file", "missing.rs"],
        vec!["--file", "src/a.rs", "--directory", "src"],
    ] {
        let mut args = vec!["--text", "token"]; args.extend(flags);
        assert_eq!(invoke(&tree.0, &args).0, EXIT_ERROR);
    }
}

#[test]
fn raw_scope_paths_survive_argv_discovery_match_witnesses_and_stream_framing() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let tree = Tree::new("raw-scope");
    let directory = b"src-\xff";
    let file = b"src-\xff/\xfe.rs";
    let spell = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let bytes = utf16("needle done", true);
    tree.file(OsStr::from_bytes(file), &bytes);
    tree.file(OsStr::from_bytes(b"src-\xff-copy/\xfe.rs"), b"needle");
    tree.file("src-\u{fffd}/\u{fffd}.rs", b"needle");
    tree.file("outside/other", b"needle");
    let (code, directory_page) = invoke(&tree.0, &["--directory-hex", &spell(directory), "--text", "needle"]);
    assert_eq!(code, EXIT_OK);
    assert_eq!(directory_page.get("scope_path"), &Json::Null);
    assert_eq!(directory_page.get("scope_path_hex").text(), spell(directory));
    assert_eq!(directory_page.get("discovery_directory").get("hex").text(), spell(directory));
    assert_eq!(directory_page.get("summary").get("catalogued_files").number(), 1);
    assert_eq!(directory_page.get("hits").array()[0].get("path").get("hex").text(), spell(file));
    assert_eq!(bounds(&directory_page.get("hits").array()[0]), (2, 14));
    let mut argv = arguments(&tree.0, &["--text", "needle", "--directory"], None);
    argv.push(OsStr::from_bytes(directory).to_owned()); argv.push("--json".into());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(run(&argv, &mut NoStdin, &mut out, &mut err, || false), EXIT_OK);
    let native = parse(&out).unwrap();
    assert_eq!(native.get("scope_path_hex"), directory_page.get("scope_path_hex"));
    assert_eq!(native.get("hits"), directory_page.get("hits")); assert!(err.is_empty());
    let (code, rows) = stream(&tree.0, &["--file-hex", &spell(file), "--identifier", "needle"]);
    assert_eq!(code, EXIT_OK);
    assert_eq!(rows[0].get("requested_scope_path"), &Json::Null);
    assert_eq!(rows[0].get("requested_scope_path_hex").text(), spell(file));
    let progress = rows.iter().find(|r| r.get("type").text() == "progress").unwrap().get("search");
    assert_eq!(progress.get("discovery_file").get("hex").text(), spell(file));
    assert_eq!(progress.get("scope_path_hex").text(), spell(file));
    let hit = rows.iter().find(|r| r.get("type").text() == "match").unwrap().get("match");
    assert_eq!(hit.get("path").get("hex").text(), spell(file));
    assert_eq!(bounds(hit), (2, 14));
    let terminal = rows.last().unwrap();
    assert_eq!(terminal.get("files_examined").number(), 1);
    assert_eq!(terminal.get("matches_seen").number(), 1);
    assert_eq!(terminal.get("payload_bytes_read").number(), bytes.len() as u64);
    assert!(terminal.get("scan_complete").flag());
}

#[test]
fn malformed_raw_scope_cannot_widen_discovery_or_consume_other_content() {
    let tree = Tree::new("bad-raw-target"); tree.file("decoy", b"needle");
    for flags in [vec!["--directory-hex", "ff2f2e2e"], vec!["--file-hex", "610062"],
        vec!["--file-hex", "xyz"], vec!["--file-hex", "f"], vec!["--directory-hex", ""],
        vec!["--directory-hex", "2f61"], vec!["--directory-hex", "61", "--file", "decoy"]] {
        let mut query = vec!["--text", "needle"]; query.extend(flags);
        let (code, page) = invoke(&tree.0, &query);
        assert_eq!(code, EXIT_ERROR);
        assert!(page.get("hits").array().is_empty());
        assert_eq!(page.get("summary").get("payload_bytes_read").number(), 0);
    }
}


#[test]
fn progressive_raw_json_stream_and_human_output_keep_exact_binary_evidence() {
    let tree = Tree::new("raw-output");
    tree.file("data.bin", &[255, 0, 255, 0, 255]);
    let flags = ["--raw-hex", "ff00", "--count-all"];
    let (code, result) = invoke(&tree.0, &flags);
    assert_eq!(code, EXIT_OK);
    assert_eq!(result.get("mode").text(), "exact-raw-bytes");
    assert_eq!(result.get("needle"), &Json::Null);
    assert_eq!(result.get("needle_hex").text(), "ff00");
    assert_eq!(result.get("needle_bytes").number(), 2);
    assert!(result.get("case_sensitive").flag());
    assert_eq!(result.get("unsupported_files").number(), 0);
    let hits = result.get("hits").array();
    assert_eq!(hits.iter().map(bounds).collect::<Vec<_>>(), [(0, 2), (2, 4)]);
    for hit in hits {
        assert_eq!(hit.get("original_hex").text(), "ff00");
        assert_eq!(hit.get("encoding").text(), "raw-bytes");
        assert_eq!(hit.get("matched_text"), &Json::Null);
        assert_eq!(hit.get("context").get("text"), &Json::Null);
        assert_eq!(hit.get("context").get("text_unavailable_reason").text(), "encoding-unavailable");
    }
    let (code, rows) = stream(&tree.0, &flags);
    assert_eq!(code, EXIT_OK);
    let streamed: Vec<_> = rows.iter().filter(|r| r.get("type").text() == "match")
        .map(|r| r.get("match")).collect();
    assert_eq!(streamed, hits.iter().collect::<Vec<_>>());
    assert!(rows.last().unwrap().get("results_complete").flag());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(run(&arguments(&tree.0, &flags, None), &mut NoStdin, &mut out, &mut err, || false), EXIT_OK);
    assert!(err.is_empty());
    assert!(std::str::from_utf8(&out).unwrap().contains("original bytes ff00"));
}

#[test]
fn progressive_raw_boms_partial_code_units_and_cross_chunk_patterns_keep_absolute_ranges() {
    let tree = Tree::new("raw-encodings");
    tree.file("bom.bin", &[0xef, 0xbb, 0xbf]);
    tree.file("utf16.bin", &[0xff, 0xfe, b'A', 0, b'B', 0]);
    let mut large = vec![b'x'; 600 * 1024];
    large[16_383..16_387].copy_from_slice(&[0, 255, 0, 255]);
    tree.file("large.bin", &large);
    for (path, query, range) in [("bom.bin", "efbbbf", (0, 3)),
        ("utf16.bin", "0042", (3, 5)), ("large.bin", "00ff00ff", (16_383, 16_387))] {
        let (code, result) = invoke(&tree.0, &["--raw-hex", query, "--file", path, "--count-all"]);
        assert_eq!(code, EXIT_OK);
        assert_eq!(result.get("hits").array().len(), 1);
        assert_eq!(bounds(&result.get("hits").array()[0]), range);
        assert_eq!(result.get("hits").array()[0].get("original_hex").text(), query);
        assert_eq!(result.get("summary").get("catalogued_files").number(), 1);
        assert!(result.get("summary").get("scan_complete").flag());
    }
}

#[test]
fn progressive_raw_windows_discovery_policy_and_budget_stops_keep_separate_coverage() {
    let tree = Tree::new("raw-windows");
    tree.file(".gitignore", b"ignored.bin\n");
    tree.file("src/data.bin", &[255, 0, 255, 0, 255, 0]);
    tree.file("src/ignored.bin", &[255, 0]);
    tree.file("src-old/decoy.bin", &[255, 0]);
    let flags = ["--raw-hex", "ff00", "--directory", "src", "--count-all", "--limit", "1", "--skip-matches", "1"];
    let (code, result) = invoke(&tree.0, &flags);
    assert_eq!(code, EXIT_PARTIAL);
    assert_eq!(result.get("matches_seen").number(), 3);
    assert_eq!(result.get("summary").get("skipped_matches").number(), 1);
    assert!(result.get("summary").get("scan_complete").flag());
    assert!(result.get("summary").get("match_count_complete").flag());
    assert_eq!(bounds(&result.get("hits").array()[0]), (2, 4));
    let (code, included) = invoke_with_policy(&tree.0, &["--raw-hex", "ff00", "--directory", "src", "--count-all"],
        Some("--include-excluded"));
    assert_eq!(code, EXIT_OK); assert_eq!(included.get("matches_seen").number(), 4);
    let (code, partial) = invoke(&tree.0, &["--raw-hex", "ff00", "--file", "src/data.bin", "--max-scan-bytes", "1"]);
    assert_eq!(code, EXIT_PARTIAL); assert_eq!(partial.get("summary").get("payload_bytes_read").number(), 1);
    assert_eq!(partial.get("matches_seen").number(), 0);
    assert!(!partial.get("summary").get("scan_complete").flag());
    assert!(!partial.get("summary").get("match_count_complete").flag());
    assert_eq!(partial.get("stop_reason").text(), "byte-limit");
}

#[test]
fn progressive_raw_cancellation_mutation_and_output_failure_use_the_shared_delivery_contract() {
    let tree = Tree::new("raw-delivery"); let source = tree.file("data.bin", &[255, 0, 255, 0]);
    let flags = ["--raw-hex", "ff00"];
    let (code, out, err) = observed(&tree.0, &flags, Action::CancelMatch);
    assert_eq!(code, EXIT_CANCELED); assert!(out.acted && err.is_empty());
    let rows = records(&out.bytes); let terminal = rows.last().unwrap();
    assert_eq!(terminal.get("matches_seen").number(), 2);
    assert_eq!(terminal.get("delivered_hits").number(), 1);
    assert!(!terminal.get("results_complete").flag());
    let (code, out, err) = observed(&tree.0, &flags, Action::Rewrite(source.clone()));
    assert_eq!(code, EXIT_OK); assert!(out.acted && err.is_empty());
    let rows = records(&out.bytes);
    let hits: Vec<_> = rows.iter().filter(|r| r.get("type").text() == "match").map(|r| r.get("match")).collect();
    assert_eq!(hits.len(), 2);
    assert!(hits.iter().all(|hit| hit.get("original_hex").text() == "ff00"));
    for action in [Action::BreakMatch, Action::FailFlush] {
        fs::write(&source, [255, 0, 255, 0]).unwrap();
        let (code, out, err) = observed(&tree.0, &flags, action);
        assert_eq!(code, EXIT_ERROR); assert!(out.poisoned);
        assert!(String::from_utf8_lossy(&err).contains("CLI_OUTPUT_INTERRUPTED"));
        assert!(!String::from_utf8_lossy(&out.bytes).contains("\"type\":\"terminal\""));
    }
}

#[test]
fn count_only_searches_all_files_without_retaining_source_witnesses() {
    let tree = Tree::new("count-only");
    tree.file("first.rs", b"needle needle");
    tree.file("second.rs", &utf16("needle", false));
    for (mode, value, expected) in [
        ("--text", "needle", 3), ("--identifier", "needle", 3),
        ("--query", "needle lang:rust", 3), ("--raw-hex", "6e6565646c65", 2),
    ] {
        let flags = [mode, value, "--count-all", "--limit", "0"];
        let (code, result) = invoke(&tree.0, &flags);
        assert_eq!(code, EXIT_PARTIAL); // Exact count, intentionally omitted rows.
        assert!(result.get("hits").array().is_empty());
        assert_eq!(result.get("retained_context_bytes").number(), 0);
        assert_eq!(result.get("retained_witness_bytes").number(), 0);
        let (stream_code, records) = stream(&tree.0, &flags);
        assert_eq!(stream_code, code);
        assert!(records.iter().all(|r| r.get("type").text() != "match"));
        for summary in [result.get("summary"), records.last().unwrap()] {
            assert_eq!(summary.get("matches_seen").number(), expected);
            assert!(summary.get("match_count_complete").flag());
            assert_eq!(summary.get("files_examined").number(), 2);
            assert_eq!(summary.get("next_match_offset"), &Json::Null);
        }
    }
    let (code, absent) = invoke(&tree.0, &["--text", "absent", "--count-all", "--limit", "0"]);
    assert_eq!(code, EXIT_NO_MATCH);
    assert!(absent.get("summary").get("results_complete").flag());
    let (code, limited) = invoke(&tree.0,
        &["--text", "absent", "--count-all", "--limit", "0", "--max-scan-bytes", "1"]);
    assert_eq!(code, EXIT_PARTIAL);
    assert!(!limited.get("summary").get("match_count_complete").flag());
}
