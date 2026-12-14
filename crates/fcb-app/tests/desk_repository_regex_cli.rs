#![forbid(unsafe_code)]
#![cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]

//! Stdio protocol -> live repository Regex -> frozen later result window ->
//! existing Desk import and exact original-byte copy, without a path reread.
mod support;
use support::{Json, parse};
use std::{ffi::OsString, fs, io::{self, Write}, path::PathBuf,
    sync::atomic::{AtomicU64, Ordering}};
use fcb_app::{run, EXIT_ERROR, EXIT_PARTIAL};

fn fixture() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("fcb-desk-regex-{}-{stamp}-{}",
        std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir_all(root.join("src")).unwrap(); root
}
fn args() -> Vec<OsString> { vec!["desk".into(), "--stdio".into()] }
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() }
fn records(bytes: &[u8]) -> Vec<Json> {
    bytes.split(|&b| b == b'\n').filter(|row| !row.is_empty()).map(|row| parse(row).unwrap()).collect()
}
fn invoke(script: &str) -> (u8, Vec<Json>) {
    let mut input = script.as_bytes(); let mut output = Vec::new(); let mut errors = Vec::new();
    let exit = run(&args(), &mut input, &mut output, &mut errors, || false);
    assert!(errors.is_empty(), "{}", String::from_utf8_lossy(&errors));
    (exit, records(&output))
}
#[derive(Default)]
struct Script { text: String, revision: u64, count: usize }
impl Script {
    fn push(&mut self, command: &str, mutation: bool) -> usize {
        let row = self.count; self.count += 1;
        self.text.push_str(&format!("{}\t{command}\n", self.revision));
        if mutation { self.revision = self.count as u64; } row
    }
}

#[test]
fn later_regex_windows_import_original_utf16_bytes_after_the_live_file_moves() {
    struct MoveAfterSearch { bytes: Vec<u8>, flushes: usize, source: PathBuf, destination: PathBuf }
    impl Write for MoveAfterSearch {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> { self.bytes.extend_from_slice(bytes); Ok(bytes.len()) }
        fn flush(&mut self) -> io::Result<()> {
            self.flushes += 1;
            if self.flushes == 3 { fs::rename(&self.source, &self.destination)?; }
            Ok(())
        }
    }
    let root = fixture(); let path = root.join("src/a.rs");
    let bytes: Vec<u8> = "\u{feff}head cat1\0 cat22".encode_utf16().flat_map(u16::to_le_bytes).collect();
    fs::write(&path, &bytes).unwrap();
    let mut s = Script::default(); s.push(&format!("repo-open\t{}", root.display()), false);
    let begin = s.push(&format!("repo-begin-regex-text-hex\t1\t1\t1\t1000\t67108864\tworkspace\t-\t{}",
        hex(br"cat\d+\0?")), false);
    let original = s.push("repo-step\t1\t1\t0", false);
    s.push("repo-begin-live-window\t1\t2\t1\t1\t1\t1", false);
    let later = s.push("repo-step\t1\t2\t0", false);
    let opened = s.push("repo-hit\t1\t2\t1", true);
    let copied = s.push("copy\t1", false);
    s.push("repo-close\t1", false);
    let detached = s.push("copy\t1", false); s.push("quit", false);
    let mut output = MoveAfterSearch { bytes: Vec::new(), flushes: 0,
        source: path.clone(), destination: root.join("moved.rs") };
    let mut errors = Vec::new(); let mut input = s.text.as_bytes();
    assert_eq!(run(&args(), &mut input, &mut output, &mut errors, || false), EXIT_PARTIAL);
    assert!(errors.is_empty()); assert!(!path.exists());
    let rows = records(&output.bytes);
    assert_eq!(rows[begin].get("result").get("source_bytes_read").number(), 0);
    let initial = rows[original].get("result");
    assert!(initial.get("search_complete").flag());
    assert_eq!(initial.get("matches_seen").number(), 2);
    assert_eq!(initial.get("hits").array()[0].get("matched_text").text(), "cat1\0");
    let result = rows[later].get("result");
    assert_eq!(result.get("source_bytes_read").number(), 0);
    assert_eq!(result.get("read_calls").number(), 0);
    assert_eq!(result.get("hits").array()[0].get("source_occurrence_id").number(), 2);
    assert_eq!(result.get("hits").array()[0].get("hit_id").number(), 1);
    assert_eq!(result.get("hits").array()[0].get("matched_text").text(), "cat22");
    assert!(!rows[opened].get("result").get("source_reopened").flag());
    let witness = hex(&"cat22".encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>());
    assert_eq!(rows[copied].get("result").get("original_hex").text(), witness);
    assert_eq!(rows[detached].get("result").get("original_hex").text(), witness);
}

#[test]
fn explicit_scope_and_zero_rows_count_all_while_bad_patterns_preserve_accepted_work() {
    let root = fixture(); fs::write(root.join("src/a.rs"), b"id1 id22").unwrap();
    fs::write(root.join("src/b.rs"), b"id333 id444").unwrap();
    let mut s = Script::default(); s.push(&format!("repo-open\t{}", root.display()), false);
    s.push(&format!("repo-begin-regex\t1\t1\t0\t8\t67108864\tfile\t{}\tid[0-9]+",
        hex(b"src/a.rs")), false);
    let counted = s.push("repo-step\t1\t1\t0", false);
    let bad = s.push("repo-begin-regex\t1\t2\t4\t1000\t67108864\tworkspace\t-\ta*", false);
    let accepted = s.push("repo-page\t1\t1\t0\t8", false);
    s.push("quit", false);
    let (exit, rows) = invoke(&s.text); assert_eq!(exit, EXIT_ERROR);
    let count = rows[counted].get("result");
    assert!(count.get("match_count_complete").flag());
    assert_eq!(count.get("matches_seen").number(), 2);
    assert_eq!(count.get("matching_files").number(), 1);
    assert_eq!(count.get("retained_matching_files").number(), 0);
    assert_eq!(count.get("retained_source_bytes").number(), 0);
    assert_eq!(count.get("eligible_files").number(), 1);
    assert_eq!(count.get("excluded_files").number(), 1);
    assert_eq!(rows[bad].get("error").get("code").text(), "REGEX_NULLABLE_PATTERN");
    assert_eq!(rows[bad].get("repository_query_generation").number(), 1);
    assert_eq!(rows[accepted].get("result").get("matches_seen").number(), 2);
}

#[test]
fn zero_global_work_allowance_finishes_with_pending_coverage_and_no_source_io() {
    let root = fixture(); fs::write(root.join("src/a.rs"), b"id1").unwrap();
    let mut s = Script::default(); s.push(&format!("repo-open\t{}", root.display()), false);
    s.push("repo-begin-regex\t1\t1\t4\t1000\t0\tworkspace\t-\tid[0-9]+", false);
    let terminal = s.push("repo-step\t1\t1\t0", false); s.push("quit", false);
    let (exit, rows) = invoke(&s.text); assert_eq!(exit, EXIT_PARTIAL);
    let result = rows[terminal].get("result");
    assert_eq!(result.get("stop_reason").text(), "verification-work-limit");
    assert!(!result.get("search_in_progress").flag());
    assert!(!result.get("search_complete").flag()); assert!(result.get("work_limited").flag());
    assert_eq!(result.get("pending_files").number(), 1);
    assert_eq!(result.get("source_bytes_read").number(), 0);
    assert_eq!(result.get("matches_seen").number(), 0);
    assert!(!rows[terminal].get("repository_work_pending").flag());
}


#[test]
fn stdio_admits_large_finite_regex_and_index_captures_and_copies_the_late_match() {
    let root = fixture();
    let mut bytes = vec![b'x'; 2 * 1024 * 1024];
    bytes[17..25].copy_from_slice(b"needle12");
    let late = bytes.len() - 8; bytes[late..].copy_from_slice(b"needle34");
    fs::write(root.join("src/a.rs"), &bytes).unwrap();
    let mut s = Script::default();
    s.push(&format!("repo-open\t{}", root.display()), false);
    let begun = s.push("repo-begin-regex\t1\t1\t1\t4194304\t67108864\tworkspace\t-\tneedle[0-9]{2}", false);
    let first = s.push("repo-step\t1\t1\t0", false);
    s.push("repo-begin-live-window\t1\t2\t1\t1\t1\t1", false);
    let later = s.push("repo-step\t1\t2\t0", false);
    let opened = s.push("repo-hit\t1\t2\t1", true);
    let copied = s.push("copy\t1", false);
    s.push("repo-index-begin\t1\t3\t1\t4194304\t4096", false);
    let indexed = s.push("repo-index-step\t1\t3\t0", false);
    s.push("quit", false);
    let (exit, rows) = invoke(&s.text); assert_eq!(exit, EXIT_PARTIAL);
    assert_eq!(rows[begun].get("result").get("matcher_strategy").text(), "streamed-complete-capture");
    let result = rows[first].get("result");
    assert!(result.get("match_count_complete").flag());
    assert_eq!(result.get("matches_seen").number(), 2);
    assert_eq!(result.get("source_bytes_read").number(), bytes.len() as u64);
    let replay = rows[later].get("result");
    assert_eq!(replay.get("source_bytes_read").number(), 0);
    assert_eq!(replay.get("read_calls").number(), 0);
    assert_eq!(replay.get("hits").array()[0].get("matched_text").text(), "needle34");
    assert_eq!(replay.get("hits").array()[0].get("original_range").get("start").number(), late as u64);
    assert!(!rows[opened].get("result").get("source_reopened").flag());
    assert_eq!(rows[copied].get("result").get("original_hex").text(), hex(b"needle34"));
    let captures = rows[indexed].get("result");
    assert!(captures.get("capture_complete").flag());
    assert_eq!(captures.get("captured_files").number(), 1);
    assert_eq!(captures.get("unavailable_files").number(), 0);
    assert_eq!(captures.get("indexed_files").number(), 0);
    assert_eq!(captures.get("uncovered_files").number(), 1);
}
