#![forbid(unsafe_code)]
#![cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]

//! Continuous Regex is explicitly composed with progressive discovery. These
//! public CLI tests cover work exhaustion, retained result windows, partial
//! observations and cancellation beyond the existing discovery/encoding oracles.
mod support;
use std::{cell::Cell, ffi::OsString, fs, io::{self, Read, Write}, path::{Path, PathBuf}, rc::Rc,
    sync::atomic::{AtomicU64, Ordering}};
use fcb_app::{run, EXIT_CANCELED, EXIT_ERROR, EXIT_NO_MATCH, EXIT_OK, EXIT_PARTIAL};
use support::{Json, parse};

struct Tree(PathBuf);
impl Tree {
    fn new(label: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let path = std::env::temp_dir().join(format!("fcb-progressive-stream-regex-{label}-{}-{}-{}",
            std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&path).unwrap(); Self(path)
    }
    fn file(&self, name: &str, bytes: &[u8]) {
        let path = self.0.join(name); fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    // Retain fixtures for independent qualification; never delete shared data.
}
struct NoStdin;
impl Read for NoStdin { fn read(&mut self, _: &mut [u8]) -> io::Result<usize> { panic!("progressive Regex read stdin") } }
fn arguments(root: &Path, flags: &[&str], output: &str) -> Vec<OsString> {
    let mut args = vec!["search".into(), root.as_os_str().to_owned(), "--workspace".into(),
        "--whole-file".into(), "--progressive".into(), "--respect-ignores".into()];
    args.extend(flags.iter().map(OsString::from)); args.push(output.into()); args
}
fn invoke(root: &Path, flags: &[&str]) -> (u8, Json) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(&arguments(root, flags, "--json"), &mut NoStdin, &mut out, &mut err, || false);
    assert!(err.is_empty(), "{}", String::from_utf8_lossy(&err));
    let result = parse(&out).unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&out)));
    assert_eq!(result.get("schema").text(), "fcb.progressive-search/1");
    (code, result)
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
#[test]
fn zero_and_exact_work_allowances_can_complete_empty_source_observations() {
    let tree = Tree::new("empty-work"); tree.file("a.rs", b""); tree.file("b.rs", b"");
    let pattern = r"id[0-9]{2}\z";
    let zero_flags = ["--regex", pattern, "--count-all", "--max-regex-work", "0"];
    let (code, empty) = invoke(&tree.0, &zero_flags);
    assert_eq!(code, EXIT_NO_MATCH);
    assert_eq!(empty.get("stop_reason"), &Json::Null);
    let summary = empty.get("summary");
    assert!(summary.get("scan_complete").flag() && summary.get("match_count_complete").flag());
    assert_eq!(summary.get("files_examined").number(), 2);
    assert_eq!(summary.get("regex_transitions").number(), 0);
    assert_eq!(summary.get("payload_bytes_read").number(), 0);
    let (code, rows) = stream(&tree.0, &zero_flags);
    assert_eq!(code, EXIT_NO_MATCH);
    assert_eq!(rows.last().unwrap().get("regex_transitions").number(), 0);
    assert!(rows.last().unwrap().get("scan_complete").flag());

    // Reaching the allowance exactly does not turn a completed observation
    // or another empty member into an unsearched file.
    tree.file("a.rs", b"id12");
    let (code, single) = invoke(&tree.0, &["--regex", pattern, "--file", "a.rs", "--count-all"]);
    assert_eq!(code, EXIT_OK);
    let spent = single.get("summary").get("regex_transitions").number(); assert!(spent > 0);
    let allowance = spent.to_string();
    let flags = ["--regex", pattern, "--count-all", "--max-regex-work", allowance.as_str()];
    let (code, exact) = invoke(&tree.0, &flags);
    assert_eq!(code, EXIT_OK);
    assert_eq!(exact.get("stop_reason"), &Json::Null);
    let summary = exact.get("summary");
    assert_eq!(summary.get("files_examined").number(), 2);
    assert_eq!(summary.get("regex_transitions").number(), spent);
    assert_eq!(summary.get("matches_seen").number(), 1);
    assert!(summary.get("scan_complete").flag() && summary.get("match_count_complete").flag());
    let (code, rows) = stream(&tree.0, &flags);
    assert_eq!(code, EXIT_OK);
    let terminal = rows.last().unwrap();
    assert_eq!(terminal.get("stop_reason"), &Json::Null);
    assert_eq!(terminal.get("regex_transitions").number(), spent);
    assert!(terminal.get("scan_complete").flag() && terminal.get("match_count_complete").flag());
}

#[test]
fn progressive_regex_work_is_one_budget_across_discovered_members() {
    let tree = Tree::new("work"); tree.file("a.rs", b"id12"); tree.file("b.rs", b"id12");
    let pattern = r"id[0-9]{2}\z";
    let (code, single) = invoke(&tree.0, &["--regex", pattern, "--file", "a.rs", "--count-all"]);
    assert_eq!(code, EXIT_OK);
    let per_file = single.get("summary").get("regex_transitions").number(); assert!(per_file > 1);
    let (code, full) = invoke(&tree.0, &["--regex", pattern, "--count-all"]);
    assert_eq!(code, EXIT_OK);
    assert_eq!(full.get("summary").get("regex_transitions").number(), 2 * per_file);
    assert_eq!(full.get("summary").get("matches_seen").number(), 2);
    let budget = (2 * per_file - 1).to_string();
    let (code, partial) = invoke(&tree.0, &["--regex", pattern, "--count-all", "--max-regex-work", &budget]);
    assert_eq!(code, EXIT_PARTIAL);
    assert_eq!(partial.get("stop_reason").text(), "regex-work-limit");
    let summary = partial.get("summary");
    assert_eq!(summary.get("regex_transitions").number(), 2 * per_file - 1);
    assert_eq!(summary.get("max_regex_work").number(), 2 * per_file - 1);
    assert_eq!(summary.get("matches_seen").number(), 1);
    assert!(!summary.get("scan_complete").flag() && !summary.get("match_count_complete").flag());
    let (code, zero) = invoke(&tree.0, &["--regex", pattern, "--count-all", "--max-regex-work", "0"]);
    assert_eq!(code, EXIT_PARTIAL);
    assert_eq!(zero.get("stop_reason").text(), "regex-work-limit");
    assert_eq!(zero.get("summary").get("regex_transitions").number(), 0);
    assert!(!zero.get("summary").get("match_count_complete").flag());
}

#[test]
fn progressive_regex_result_pages_and_count_only_scans_keep_full_occurrence_counts() {
    let tree = Tree::new("pages");
    let source: String = (0..300).map(|n| format!("id{n:03} ")).collect(); tree.file("page.rs", source.as_bytes());
    let pattern = "id[0-9]{3}";
    let (code, first) = invoke(&tree.0, &["--regex", pattern, "--limit", "2"]);
    assert_eq!(code, EXIT_PARTIAL);
    assert_eq!(first.get("stop_reason").text(), "match-limit");
    assert_eq!(first.get("summary").get("matches_seen").number(), 3);
    let (code, later) = invoke(&tree.0, &["--regex", pattern, "--count-all", "--skip-matches", "288", "--limit", "16"]);
    assert_eq!(code, EXIT_PARTIAL);
    let summary = later.get("summary");
    assert_eq!(summary.get("matches_seen").number(), 300);
    assert!(summary.get("match_count_complete").flag());
    let hits = later.get("hits").array(); assert_eq!(hits.len(), 12);
    assert_eq!(hits[0].get("occurrence_id").number(), 289);
    assert_eq!(hits[11].get("occurrence_id").number(), 300);
    assert_eq!(hits[11].get("matched_text").text(), "id299");
    let (code, count) = invoke(&tree.0, &["--regex", pattern, "--count-all", "--limit", "0"]);
    assert_eq!(code, EXIT_PARTIAL);
    assert!(count.get("hits").array().is_empty());
    assert_eq!(count.get("retained_witness_bytes").number(), 0);
    assert_eq!(count.get("summary").get("matches_seen").number(), 300);
    assert!(count.get("summary").get("match_count_complete").flag());
}

#[test]
fn malformed_suffixes_preserve_proven_prefixes_and_byte_limits_do_not_create_eof() {
    let tree = Tree::new("coverage");
    let mut source = b"ref12\n".to_vec(); source.extend(vec![b'x'; 20_000]); source.push(0xff);
    tree.file("bad.rs", &source); tree.file("end.rs", b"ref12x");
    let (code, malformed) = invoke(&tree.0, &["--regex", r"(?m)^ref[0-9]{2}$", "--file", "bad.rs", "--count-all"]);
    assert_eq!(code, EXIT_PARTIAL);
    assert_eq!(malformed.get("summary").get("matches_seen").number(), 1);
    assert_eq!(malformed.get("hits").array()[0].get("matched_text").text(), "ref12");
    assert_eq!(malformed.get("summary").get("unsupported_files").number(), 1);
    assert!(!malformed.get("summary").get("match_count_complete").flag());
    let (code, cut) = invoke(&tree.0, &["--regex", "ref12$", "--file", "end.rs", "--max-scan-bytes", "5"]);
    assert_eq!(code, EXIT_PARTIAL);
    assert_eq!(cut.get("summary").get("matches_seen").number(), 0);
    assert!(!cut.get("summary").get("match_count_complete").flag());
    let (code, complete) = invoke(&tree.0, &["--regex", "ref12$", "--file", "end.rs"]);
    assert_eq!(code, EXIT_NO_MATCH);
    assert!(complete.get("summary").get("match_count_complete").flag());
    tree.file("end.rs", b"ref12");
    let (code, eof) = invoke(&tree.0, &["--regex", "ref12$", "--file", "end.rs"]);
    assert_eq!(code, EXIT_OK); assert_eq!(eof.get("hits").array()[0].get("matched_text").text(), "ref12");
}

#[test]
fn unbounded_or_invalid_streaming_regex_never_silently_selects_the_capture_route() {
    let tree = Tree::new("admission"); tree.file("source.rs", b"aaaa");
    for (pattern, code) in [("a+", "REGEX_UNBOUNDED_MATCH"), ("a?", "REGEX_NULLABLE_PATTERN"),
        ("(?i:a)", "REGEX_UNSUPPORTED_SYNTAX"), ("a{3,2}", "REGEX_SYNTAX")] {
        let (exit, result) = invoke(&tree.0, &["--regex", pattern]);
        assert_eq!(exit, EXIT_ERROR);
        assert!(!result.get("capture_limits_applied").flag());
        assert_eq!(result.get("error").get("code").text(), code);
        assert_eq!(result.get("summary").get("payload_bytes_read").number(), 0);
    }
}

struct InterruptOnProgress { bytes: Vec<u8>, canceled: Rc<Cell<bool>>, work: Rc<Cell<u64>>, fail_flush: bool }
impl Write for InterruptOnProgress {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        assert!(!self.fail_flush || self.work.get() == 0, "continued output after a failed flush");
        self.bytes.extend_from_slice(bytes); Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        if self.work.get() == 0 {
            if let Some(line) = self.bytes.rsplit(|byte| *byte == b'\n').find(|line| !line.is_empty()) {
                if let Ok(row) = parse(line) {
                    if row.get("type").text() == "progress" {
                        let work = row.get("search").get("regex_transitions").number();
                        if work > 0 {
                            self.work.set(work);
                            if self.fail_flush { return Err(io::Error::other("progress flush failed")); }
                            self.canceled.set(true);
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

#[test]
fn cancellation_discards_active_hits_but_retains_spent_regex_work() {
    let tree = Tree::new("cancel");
    let mut source = b"id12 ".to_vec(); source.resize(1024 * 1024 + 1, b'x'); tree.file("large.rs", &source);
    let (canceled, work) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(0)));
    let mut out = InterruptOnProgress { bytes: Vec::new(), canceled: Rc::clone(&canceled),
        work: Rc::clone(&work), fail_flush: false };
    let mut err = Vec::new();
    let code = run(&arguments(&tree.0, &["--regex", "id[0-9]{2}", "--count-all"], "--stream"),
        &mut NoStdin, &mut out, &mut err, || canceled.get());
    assert_eq!(code, EXIT_CANCELED); assert!(err.is_empty()); assert!(work.get() > 0);
    let rows = records(&out.bytes); let terminal = rows.last().unwrap();
    assert_eq!(terminal.get("stop_reason").text(), "canceled");
    assert_eq!(terminal.get("regex_transitions").number(), work.get());
    assert_eq!(terminal.get("max_regex_work").number(), 67_108_864);
    assert!(!terminal.get("scan_complete").flag() && !terminal.get("match_count_complete").flag());
    assert_eq!(terminal.get("matches_seen").number(), 0);
    assert_eq!(terminal.get("retained_hits").number(), 0);
    assert_eq!(terminal.get("delivered_hits").number(), 0);
    assert_eq!(terminal.get("files_examined").number(), 0);
    assert!(terminal.get("payload_bytes_read").number() > 0);
    assert!(terminal.get("payload_bytes_read").number() < source.len() as u64);
    assert!(rows.iter().all(|row| row.get("type").text() != "match"));
}

#[test]
fn failed_progress_flush_cannot_publish_active_hits_or_repair_the_stream() {
    let tree = Tree::new("output-failure");
    let mut source = b"id12 ".to_vec(); source.resize(1024 * 1024 + 1, b'x'); tree.file("large.rs", &source);
    let (canceled, work) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(0)));
    let mut out = InterruptOnProgress { bytes: Vec::new(), canceled: Rc::clone(&canceled),
        work: Rc::clone(&work), fail_flush: true };
    let mut err = Vec::new();
    let code = run(&arguments(&tree.0, &["--regex", "id[0-9]{2}", "--count-all"], "--stream"),
        &mut NoStdin, &mut out, &mut err, || canceled.get());
    assert_eq!(code, EXIT_ERROR); assert!(!canceled.get()); assert!(work.get() > 0);
    assert!(String::from_utf8_lossy(&err).contains("CLI_OUTPUT_INTERRUPTED"));
    let rows: Vec<_> = out.bytes.split(|byte| *byte == b'\n').filter(|line| !line.is_empty())
        .map(|line| parse(line).unwrap()).collect();
    assert!(rows.iter().all(|row| !["match", "terminal"].contains(&row.get("type").text())));
    let progress = rows.last().unwrap(); assert_eq!(progress.get("type").text(), "progress");
    let search = progress.get("search");
    assert_eq!(search.get("regex_transitions").number(), work.get());
    assert_eq!(search.get("matches_seen").number(), 0);
    assert_eq!(search.get("retained_hits").number(), 0);
    assert_eq!(search.get("files_examined").number(), 0);
    assert!(search.get("payload_bytes_read").number() > 0);
    assert!(search.get("payload_bytes_read").number() < source.len() as u64);
}
