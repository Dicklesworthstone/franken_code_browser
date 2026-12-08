#![forbid(unsafe_code)]

//! Headless consumer coverage for the same frozen all-open-capture search used
//! by the native Desk. No external search process or source reread is involved.
mod support;
use std::ffi::OsString;
use fcb_app::{run, EXIT_ERROR, EXIT_OK, EXIT_PARTIAL};
use support::{Json, parse};

fn args() -> Vec<OsString> { ["desk", "--stdio"].map(OsString::from).to_vec() }
fn records(bytes: &[u8]) -> Vec<Json> {
    bytes.split(|byte| *byte == b'\n').filter(|line| !line.is_empty()).map(|line| {
        let row = parse(line).unwrap();
        assert_eq!(row.get("schema").text(), "fcb.desk-stdio/1"); row
    }).collect()
}
fn invoke(script: &str) -> (u8, Vec<Json>) {
    let mut output = Vec::new(); let mut errors = Vec::new();
    let exit = run(&args(), &mut script.as_bytes(), &mut output, &mut errors, || false);
    assert!(errors.is_empty(), "{}", String::from_utf8_lossy(&errors));
    (exit, records(&output))
}

#[test]
fn capture_find_command_domains_and_extra_fields_fail_without_destroying_the_session() {
    let script = concat!(
        "0\tfind-captures\t1\tunknown-mode\tsensitive\tbounded\t0\t2\t100\tfoo\n",
        "0\tfind-captures\t1\tliteral\tfold\tbounded\t0\t2\t100\tfoo\n",
        "0\tfind-captures\t1\tliteral\tsensitive\tall\t0\t2\t100\tfoo\n",
        "0\tfind-captures\t1\tliteral\tsensitive\tbounded\t01\t2\t100\tfoo\n",
        "0\tfind-captures\t1\tliteral\tsensitive\tbounded\t18446744073709551616\t2\t100\tfoo\n",
        "0\tfind-captures-text-hex\t1\tliteral\tsensitive\tbounded\t0\t2\t100\tff\n",
        "0\tfind-captures-text-hex\t1\tliteral\tsensitive\tbounded\t0\t2\t100\txy\n",
        "0\tfind-captures\t1\tliteral\tsensitive\tbounded\t0\t2\t100\tfoo\textra\n",
        "0\tfind-captures-next\t1\t2\textra\n",
        "0\tquit\n",
    );
    let (exit, rows) = invoke(script);
    assert_eq!(exit, EXIT_ERROR); assert_eq!(rows.len(), 10);
    for (row, expected) in rows.iter().zip(["DESK_FIND_MODE", "DESK_FIND_CASE", "DESK_FIND_COUNT",
        "DESK_INVALID_NUMBER", "DESK_INVALID_NUMBER", "DESK_INVALID_TEXT", "DESK_INVALID_HEX",
        "DESK_FIELD_LIMIT", "DESK_COMMAND_SYNTAX"]) {
        assert_eq!(row.get("error").get("code").text(), expected);
        assert_eq!(row.get("accepted_revision").number(), 0);
        assert_eq!(row.get("accepted_capture_query_generation"), &Json::Null);
    }
    assert!(rows[9].get("result").get("panes").array().is_empty());
}

#[test]
fn empty_scope_count_only_and_clear_have_a_separate_query_generation() {
    let (exit, rows) = invoke(concat!(
        "0\tfind-captures\t1\tliteral\tsensitive\tcount-all\t0\t0\t0\tx\n",
        "0\tfind-captures-next\t1\t2\n",
        "0\tclear-capture-query\t1\n",
        "0\tstate\n",
        "0\tquit\n",
    ));
    assert_eq!(exit, EXIT_ERROR);
    let query = rows[0].get("result");
    assert_eq!(query.get("scope").text(), "open-desk-captures");
    assert_eq!(query.get("source_count").number(), 0);
    assert_eq!(query.get("matches_seen").number(), 0);
    assert!(query.get("search_complete").flag());
    assert_eq!(query.get("next_start_after"), &Json::Null);
    assert_eq!(rows[0].get("accepted_query_generation"), &Json::Null);
    assert_eq!(rows[0].get("accepted_capture_query_generation").number(), 1);
    assert_eq!(rows[1].get("error").get("code").text(), "DESK_NO_MORE_MATCHES");
    assert_eq!(rows[2].get("result").get("command").text(), "clear-capture-query");
    assert_eq!(rows[3].get("accepted_capture_query_generation"), &Json::Null);
    assert_eq!(rows[3].get("accepted_revision").number(), 0);
}

#[test]
fn help_names_the_frozen_scope_and_honest_activation_and_count_boundaries() {
    let mut output = Vec::new(); let mut errors = Vec::new();
    let help: Vec<OsString> = ["desk", "--help"].map(OsString::from).to_vec();
    assert_eq!(run(&help, &mut b"".as_slice(), &mut output, &mut errors, || false), EXIT_OK);
    let text = String::from_utf8(output).unwrap();
    for expected in ["find-captures-text-hex", "find-captures-next", "capture-hit",
        "clear-capture-query", "CURRENT OPEN", "once per file/revision", "No source path is reopened",
        "next_start_after", "all its panes makes activation stale"] {
        assert!(text.contains(expected), "missing {expected}");
    }
}

#[cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]
mod native {
    use super::*;
    use std::{fs, io::{self, Write}, path::PathBuf, sync::atomic::{AtomicU64, Ordering},
        time::{SystemTime, UNIX_EPOCH}};

    fn fixture() -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("fcb-desk-capture-find-cli-{}-{stamp}-{}",
            std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&path).unwrap(); path
    }
    fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }

    #[test]
    fn frozen_pages_deduplicate_aliases_exclude_later_sources_and_activate_an_exact_surviving_alias() {
        let root = fixture(); let a = root.join("a.txt"); let b = root.join("b.txt"); let c = root.join("c.txt");
        fs::write(&a, b"alpha alpha").unwrap();
        let utf16: Vec<u8> = "\u{feff}alpha".encode_utf16().flat_map(u16::to_le_bytes).collect();
        fs::write(&b, &utf16).unwrap(); fs::write(&c, b"alpha alpha alpha").unwrap();
        struct ReplacedOutput { bytes: Vec<u8>, a: PathBuf, b: PathBuf, flushes: usize }
        impl Write for ReplacedOutput {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> { self.bytes.extend_from_slice(bytes); Ok(bytes.len()) }
            fn flush(&mut self) -> io::Result<()> {
                self.flushes += 1;
                if self.flushes == 3 { fs::write(&self.a, b"changed a")?; fs::write(&self.b, b"changed b")?; }
                Ok(())
            }
        }
        let script = format!(
            "0\topen\t{}\n\
             1\tpin\t1\n\
             2\topen\t{}\n\
             3\tduplicate\t2\n\
             4\tfind-captures\t1\tliteral\tsensitive\tcount-all\t0\t1\t4096\talpha\n\
             4\topen\t{}\n\
             6\tfind-captures-next\t1\t2\n\
             6\tcapture-hit\t2\t0\n\
             8\tcopy\t1\n\
             8\tfind-captures-next\t2\t3\n\
             8\tcapture-hit\t3\t0\n\
             11\tcopy\t3\n\
             11\tclose\t3\n\
             13\tcapture-hit\t3\t0\n\
             13\tfind-captures\t4\tliteral\tsensitive\tcount-all\t0\t16\t4096\talpha\n\
             13\tquit\n", a.display(), b.display(), c.display());
        let mut output = ReplacedOutput { bytes: Vec::new(), a, b, flushes: 0 };
        let mut errors = Vec::new();
        assert_eq!(run(&args(), &mut script.as_bytes(), &mut output, &mut errors, || false), EXIT_ERROR);
        assert!(errors.is_empty()); let rows = records(&output.bytes); assert_eq!(rows.len(), 16);
        let first = rows[4].get("result");
        assert_eq!(first.get("pane_count").number(), 3);
        assert_eq!(first.get("source_count").number(), 2);
        assert_eq!(first.get("duplicate_panes").number(), 1);
        assert_eq!(first.get("scope_model_revision").number(), 4);
        for index in [4, 6, 9] {
            let page = rows[index].get("result");
            assert_eq!(page.get("scope_generation").number(), 1);
            assert_eq!(page.get("source_count").number(), 2);
            assert_eq!(page.get("matches_seen").number(), 3);
            assert!(page.get("match_count_complete").flag());
            assert_eq!(page.get("additional_source_bytes_read").number(), 0);
        }
        assert_eq!(rows[6].get("result").get("hits").array()[0].get("source_occurrence_id").number(), 2);
        assert_eq!(rows[8].get("result").get("original_hex").text(), hex(b"alpha"));
        let third = &rows[9].get("result").get("hits").array()[0];
        assert_eq!(third.get("scope_occurrence_id").number(), 3);
        assert_eq!(third.get("source_occurrence_id").number(), 1);
        assert_eq!(third.get("original_hex").text(), "61006c00700068006100");
        assert_eq!(rows[10].get("result").get("active_pane").number(), 3);
        assert_eq!(rows[11].get("result").get("original_hex").text(), "61006c00700068006100");
        assert_eq!(rows[13].get("error").get("code").text(), "DESK_STALE_QUERY");
        assert_eq!(rows[13].get("accepted_revision").number(), 13);
        assert_eq!(rows[14].get("result").get("matches_seen").number(), 5);
        assert_eq!(rows[14].get("result").get("source_count").number(), 2);
    }

    #[test]
    fn modes_do_not_cross_expression_predicates_between_sources_and_preserve_pane_find() {
        let root = fixture(); let a = root.join("a.txt"); let b = root.join("b.txt");
        fs::write(&a, b"Alpha alpha alphabet a\tb\nc\0d").unwrap();
        fs::write(&b, b"required alpha").unwrap();
        let expression = hex(b"alpha required");
        let multiline = hex(b"a\tb\nc\0d");
        let script = format!(
            "0\topen\t{}\n\
             1\tpin\t1\n\
             2\topen\t{}\n\
             3\tfind\t1\t1\t4\t4096\tAlpha\n\
             3\tfind-captures\t1\tidentifier\tunicode-lowercase\tcount-all\t0\t16\t4096\talpha\n\
             3\tfind-captures-text-hex\t2\texpression\tunicode-lowercase\tcount-all\t0\t16\t4096\t{expression}\n\
             3\tfind-captures\t3\texpression\tsensitive\tcount-all\t0\t16\t4096\talpha path:a.txt\n\
             3\tfind-captures-text-hex\t4\tliteral\tsensitive\tcount-all\t0\t4\t4096\t{multiline}\n\
             3\tcapture-hit\t4\t0\n\
             9\tcopy\t1\n\
             9\thit\t1\t1\t0\n\
             11\tcopy\t1\n\
             11\tclear-capture-query\t4\n\
             11\tstate\n\
             11\tquit\n", a.display(), b.display());
        let (exit, rows) = invoke(&script); assert_eq!(exit, EXIT_ERROR); assert_eq!(rows.len(), 15);
        assert_eq!(rows[4].get("result").get("matches_seen").number(), 3);
        let expression = rows[5].get("result");
        assert_eq!(expression.get("matches_seen").number(), 1);
        assert_eq!(expression.get("hits").array()[0].get("source_index").number(), 1);
        assert_eq!(expression.get("predicate_scope").text(), "one-retained-capture");
        assert_eq!(rows[6].get("error").get("code").text(), "DESK_EXPRESSION_SCOPE_UNSUPPORTED");
        assert_eq!(rows[6].get("accepted_capture_query_generation").number(), 2);
        assert_eq!(rows[9].get("result").get("original_hex").text(), multiline);
        assert_eq!(rows[11].get("result").get("original_hex").text(), hex(b"Alpha"));
        assert_eq!(rows[13].get("accepted_query_generation").number(), 1);
        assert_eq!(rows[13].get("accepted_capture_query_generation"), &Json::Null);
    }

    #[test]
    fn aggregate_byte_budget_and_count_only_rows_remain_distinct() {
        let root = fixture(); let a = root.join("a.txt"); let b = root.join("b.txt");
        fs::write(&a, b"x x").unwrap(); fs::write(&b, b"x x").unwrap();
        let (exit, rows) = invoke(&format!(
            "0\topen\t{}\n\
             1\tpin\t1\n\
             2\topen\t{}\n\
             3\tfind-captures\t1\tliteral\tsensitive\tcount-all\t0\t0\t3\tx\n\
             3\tfind-captures\t2\tliteral\tsensitive\tcount-all\t0\t0\t6\tx\n\
             3\tquit\n", a.display(), b.display()));
        assert_eq!(exit, EXIT_PARTIAL);
        let partial = rows[3].get("result");
        assert_eq!(partial.get("matches_seen").number(), 2);
        assert_eq!(partial.get("scan_bytes_read").number(), 3);
        assert!(!partial.get("match_count_complete").flag());
        assert!(partial.get("hits").array().is_empty());
        let full = rows[4].get("result");
        assert_eq!(full.get("matches_seen").number(), 4);
        assert_eq!(full.get("scan_bytes_read").number(), 6);
        assert!(full.get("match_count_complete").flag());
        assert!(full.get("rows_truncated").flag());
        assert_eq!(full.get("next_start_after"), &Json::Null);
    }

    #[test]
    fn regex_scope_supports_exact_utf16_activation_later_windows_and_failed_replacements() {
        let root = fixture(); let a = root.join("a.txt"); let b = root.join("b.txt");
        fs::write(&a, b"a1 a22").unwrap();
        let utf16: Vec<u8> = "\u{feff}a333".encode_utf16().flat_map(u16::to_le_bytes).collect();
        fs::write(&b, &utf16).unwrap();
        let pattern = hex(b"a[0-9]+");
        let (exit, rows) = invoke(&format!(
            "0\topen\t{}\n\
             1\tpin\t1\n\
             2\topen\t{}\n\
             3\tfind-captures-text-hex\t1\tregex\tsensitive\tcount-all\t0\t1\t4096\t{pattern}\n\
             3\tfind-captures\t2\tregex\tunicode-lowercase\tcount-all\t0\t1\t4096\ta[0-9]+\n\
             3\tfind-captures\t3\tregex\tsensitive\tcount-all\t0\t1\t4096\t(?=a)\n\
             3\tfind-captures-next\t1\t4\n\
             3\tfind-captures-next\t4\t5\n\
             3\tcapture-hit\t5\t0\n\
             9\tcopy\t2\n\
             9\tfind-captures\t6\tregex\tsensitive\tcount-all\t0\t0\t4096\ta[0-9]+\n\
             9\tquit\n", a.display(), b.display()));
        assert_eq!(exit, EXIT_ERROR); assert_eq!(rows.len(), 12);
        let first = rows[3].get("result");
        assert_eq!(first.get("mode").text(), "decoded-text-regex");
        assert_eq!(first.get("matches_seen").number(), 3);
        assert_eq!(first.get("hits").array()[0].get("matched_text").text(), "a1");
        assert_eq!(rows[4].get("error").get("code").text(), "DESK_REGEX_CASE_UNSUPPORTED");
        assert_eq!(rows[5].get("error").get("code").text(), "REGEX_UNSUPPORTED_SYNTAX");
        assert_eq!(rows[5].get("accepted_capture_query_generation").number(), 1);
        assert_eq!(rows[6].get("result").get("hits").array()[0].get("matched_text").text(), "a22");
        let last = rows[7].get("result");
        assert_eq!(last.get("scope_generation").number(), 1);
        assert_eq!(last.get("hits").array()[0].get("original_hex").text(), "6100330033003300");
        assert_eq!(last.get("next_start_after"), &Json::Null);
        assert_eq!(rows[9].get("result").get("original_hex").text(), "6100330033003300");
        assert!(rows[10].get("result").get("hits").array().is_empty());
        assert_eq!(rows[10].get("result").get("matches_seen").number(), 3);
        assert!(rows[10].get("result").get("match_count_complete").flag());
    }
}
