#![forbid(unsafe_code)]

//! Headless consumer coverage for kept-passage Find. Checkpoint payloads come
//! from public core observation APIs; their source paths cannot be reopened.
//! Code-first regression source; executable verification is independent.
mod support;

use std::ffi::OsString;
use fcb_app::{run, EXIT_ERROR, EXIT_OK, EXIT_PARTIAL};
use support::{Json, parse};

fn args() -> Vec<OsString> { ["desk", "--stdio"].map(OsString::from).to_vec() }
fn invoke(script: &str) -> (u8, Vec<Json>) {
    let mut output = Vec::new(); let mut errors = Vec::new();
    let exit = run(&args(), &mut script.as_bytes(), &mut output, &mut errors, || false);
    assert!(errors.is_empty(), "{}", String::from_utf8_lossy(&errors));
    let rows = output.split(|byte| *byte == b'\n').filter(|line| !line.is_empty()).map(|line| {
        let row = parse(line).unwrap();
        assert_eq!(row.get("schema").text(), "fcb.desk-stdio/1"); row
    }).collect();
    (exit, rows)
}
fn result(row: &Json) -> &Json {
    let value = row.get("result");
    assert_eq!(value.get("schema").text(), "fcb.reading-desk/1");
    assert_eq!(value.get("additional_source_bytes_read").number(), 0);
    value
}

#[test]
fn invalid_command_domains_preserve_the_accepted_passage_query_and_model() {
    let cases = [
        ("0\tfind-passages\t2\tfold\t0\t2\t100\tcat\n", "DESK_FIND_CASE"),
        ("0\tfind-passages\t2\tsensitive\t01\t2\t100\tcat\n", "DESK_INVALID_NUMBER"),
        ("0\tfind-passages\t2\tsensitive\t18446744073709551616\t2\t100\tcat\n", "DESK_INVALID_NUMBER"),
        ("0\tfind-passages\t0\tsensitive\t0\t2\t100\tcat\n", "DESK_STALE_QUERY"),
        ("0\tfind-passages\t2\tsensitive\t0\t4097\t100\tcat\n", "DESK_INVALID_LIMITS"),
        ("0\tfind-passages\t2\tsensitive\t0\t2\t33554433\tcat\n", "DESK_INVALID_LIMITS"),
        ("0\tfind-passages\t2\tsensitive\t0\t2\t100\t\n", "DESK_INVALID_LIMITS"),
        ("0\tfind-passages-text-hex\t2\tsensitive\t0\t2\t100\tff\n", "DESK_INVALID_TEXT"),
        ("0\tfind-passages-text-hex\t2\tsensitive\t0\t2\t100\t0\n", "DESK_INVALID_HEX"),
        ("0\tfind-passages-bytes\t2\t0\t2\t100\txy\n", "DESK_INVALID_HEX"),
        ("0\tfind-passages-bytes\t2\t0\t2\t100\t\n", "DESK_INVALID_HEX"),
        ("0\tfind-passages\t2\tsensitive\t0\t2\t100\tcat\textra\n", "DESK_COMMAND_SYNTAX"),
        ("0\tfind-passages\t2\tsensitive\t0\t2\t100\tcat\ta\tb\tc\n", "DESK_FIELD_LIMIT"),
        ("0\tfind-passages-next\t1\t2\textra\n", "DESK_COMMAND_SYNTAX"),
        ("0\tfind-passages-next\t0\t2\n", "DESK_STALE_QUERY"),
        ("0\tfind-passages-next\t1\t2\n", "DESK_NO_MORE_MATCHES"),
        ("0\tpassage-hit\t1\t0\n", "DESK_MISSING_HIT"),
        ("0\tclear-passage-query\t2\n", "DESK_STALE_QUERY"),
        ("1\tfind-passages\t2\tsensitive\t0\t2\t100\tcat\n", "DESK_STALE_REVISION"),
    ];
    let mut script = String::from("0\tfind-passages\t1\tsensitive\t0\t0\t0\tcat\n");
    for (frame, _) in &cases { script.push_str(frame); }
    script.push_str("0\tstate\n0\tquit\n");
    let (exit, rows) = invoke(&script);
    assert_eq!(exit, EXIT_ERROR); assert_eq!(rows.len(), cases.len() + 3);
    for (row, (_, expected)) in rows[1..=cases.len()].iter().zip(cases) {
        assert_eq!(row.get("error").get("code").text(), expected);
        assert_eq!(row.get("accepted_revision").number(), 0);
        assert_eq!(row.get("last_attempt").number(), 0);
        assert_eq!(row.get("accepted_passage_query_generation").number(), 1);
    }
    let state = result(&rows[cases.len() + 1]);
    assert_eq!(state.get("last_passage_query_attempt").number(), 1);
    assert!(state.get("observed_passages").array().is_empty());
    assert!(state.get("panes").array().is_empty());
}

#[test]
fn empty_scope_queries_and_clear_keep_independent_generation_authority() {
    let (exit, rows) = invoke(concat!(
        "0\tfind-captures\t1\tliteral\tsensitive\tcount-all\t0\t0\t0\tx\n",
        "0\tfind-passages\t1\tsensitive\t0\t0\t0\tx\n",
        "0\tclear-passage-query\t1\n",
        "0\tstate\n",
        "0\tfind-passages\t1\tsensitive\t0\t0\t0\tx\n",
        "0\tfind-passages\t2\tsensitive\t0\t0\t0\tx\n",
        "0\tclear-capture-query\t1\n",
        "0\tstate\n",
        "0\tquit\n",
    ));
    assert_eq!(exit, EXIT_ERROR); assert_eq!(rows.len(), 9);
    let first = result(&rows[1]);
    assert_eq!(first.get("scope").text(), "kept-passage-selections");
    assert_eq!(first.get("passage_count").number(), 0);
    assert_eq!(first.get("matches_seen").number(), 0);
    assert!(first.get("search_complete").flag());
    assert_eq!(first.get("next_start_after"), &Json::Null);
    assert_eq!(rows[2].get("exit_code").number(), EXIT_OK as u64);
    assert_eq!(result(&rows[2]).get("command").text(), "clear-passage-query");
    assert_eq!(rows[3].get("accepted_passage_query_generation"), &Json::Null);
    assert_eq!(rows[3].get("accepted_capture_query_generation").number(), 1);
    assert_eq!(result(&rows[3]).get("last_passage_query_attempt").number(), 1);
    assert_eq!(rows[4].get("error").get("code").text(), "DESK_STALE_QUERY");
    assert_eq!(rows[7].get("accepted_passage_query_generation").number(), 2);
    assert_eq!(rows[7].get("accepted_capture_query_generation"), &Json::Null);
    assert_eq!(rows[7].get("accepted_query_generation"), &Json::Null);
    assert_eq!(rows[7].get("accepted_revision").number(), 0);
    assert_eq!(result(&rows[7]).get("last_passage_query_attempt").number(), 2);
}

#[cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]
mod native {
    use super::*;
    use std::{fs, path::PathBuf, sync::atomic::{AtomicU64, Ordering}, time::{SystemTime, UNIX_EPOCH}};
    use fcb::{ArenaOwnerId, ByteLength, ByteOffset, ByteRange, FileId, SourceRevision};
    use fcb::search::{CaptureRequest, DetectedEncoding, ObservedExtent, ResourceAllocationId, ResourceBudget};
    use fcb::ui::reading_panes::desk::{DeskLimits, DeskObservedPassageKind, ReadingDesk};

    fn allocation(value: u64) -> ResourceAllocationId { ResourceAllocationId::new(value).unwrap() }
    fn range(start: u64, end: u64) -> ByteRange { ByteRange::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap() }
    fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }
    struct Fixture { desk: ReadingDesk, budget: ResourceBudget, allocation: u64, source: u64 }
    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(279000);
            let owner = ArenaOwnerId::new(NEXT.fetch_add(1, Ordering::Relaxed)).unwrap();
            let budget = ResourceBudget::new(owner, ByteLength::new(128 * 1024 * 1024)).unwrap();
            let desk = ReadingDesk::new(owner, DeskLimits::default(), &budget, allocation(1)).unwrap();
            Self { desk, budget, allocation: 2, source: 1 }
        }
        fn keep(&mut self, bytes: &[u8], base: u64, encoding: DetectedEncoding,
            selection: ByteRange, kind: DeskObservedPassageKind) -> u64 {
            let owner = self.desk.owner(); let captured = range(base, base + bytes.len() as u64);
            let request = CaptureRequest::new(FileId::new(owner, self.source).unwrap(),
                SourceRevision::new(owner, self.source).unwrap()).unwrap().with_range(captured).unwrap();
            let extent = ObservedExtent::from_bytes(request, ByteLength::new(captured.end().get()),
                bytes, &self.budget, allocation(self.allocation)).unwrap();
            self.allocation += 1; self.source += 1;
            let revision = self.desk.revision(); let attempt = self.desk.last_attempt() + 1;
            let first = self.desk.next_source_identity().unwrap();
            let path = b"unavailable/\0\xff/kept-source";
            let saved = match kind {
                DeskObservedPassageKind::DecodedText => self.desk.import_observation(revision, attempt,
                    &extent, path, encoding, selection, first, allocation(self.allocation), || false),
                DeskObservedPassageKind::OriginalBytes => self.desk.import_observation_bytes(revision, attempt,
                    &extent, path, encoding, selection, first, allocation(self.allocation), || false),
            }.unwrap();
            self.allocation += 1; saved.passage
        }
        fn text(&mut self, bytes: &[u8]) -> u64 {
            self.keep(bytes, 0, DetectedEncoding::Utf8 { has_bom: false }, range(0, bytes.len() as u64),
                DeskObservedPassageKind::DecodedText)
        }
        fn checkpoint(&self) -> PathBuf {
            let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
            let root = std::env::temp_dir().join(format!("fcb-desk-passage-find-cli-{}-{stamp}-{}",
                std::process::id(), self.desk.owner().get()));
            fs::create_dir(&root).unwrap();
            let path = root.join("saved.fcbk");
            let payload = self.desk.checkpoint(self.desk.revision(), allocation(self.allocation), || false).unwrap();
            fs::write(&path, payload.bytes()).unwrap(); path
        }
    }

    #[test]
    fn restored_text_selections_count_and_page_utf8_utf16_without_searching_context() {
        let mut f = Fixture::new(); let text = "xxxxcat CATxxxxcat";
        f.keep(text.as_bytes(), 0, DetectedEncoding::Utf8 { has_bom: false }, range(4, 11), DeskObservedPassageKind::DecodedText);
        let utf16: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
        f.keep(&utf16, 0, DetectedEncoding::Utf16Be, range(8, 22), DeskObservedPassageKind::DecodedText);
        f.keep(b"cat", 0, DetectedEncoding::Unsupported, range(0, 3), DeskObservedPassageKind::OriginalBytes);
        let saved = f.checkpoint(); drop(f);
        let (exit, rows) = invoke(&format!(
            "0\trestore\t{}\n\
             1\tfind-passages\t1\tunicode-lowercase\t0\t2\t1000\tcat\n\
             1\tpassage-hit\t1\t1\n\
             1\tfind-passages-next\t1\t2\n\
             1\tpassage-hit\t2\t0\n\
             1\tfind-passages\t3\tsensitive\t0\t64\t1000\txxxx\n\
             1\tfind-passages\t4\tunicode-lowercase\t0\t0\t1000\tcat\n\
             1\tstate\n\
             1\tclear-passage-query\t4\n\
             1\tquit\n", saved.display()));
        assert_eq!(exit, EXIT_PARTIAL); assert_eq!(rows.len(), 10);
        for index in [1, 3, 6] {
            let query = result(&rows[index]);
            assert_eq!(query.get("matches_seen").number(), 4);
            assert_eq!(query.get("scanned_bytes").number(), 14);
            assert_eq!(query.get("complete_passages").number(), 2);
            assert_eq!(query.get("excluded_passages").number(), 1);
            assert!(query.get("match_count_complete").flag());
        }
        assert_eq!(result(&rows[1]).get("next_start_after").number(), 2);
        let first_read = result(&rows[2]);
        assert_eq!(first_read.get("command").text(), "read-passage-hit");
        assert_eq!(first_read.get("text").text(), "cat CAT");
        assert_eq!(first_read.get("match").get("matched_text").text(), "CAT");
        assert_eq!(first_read.get("match").get("original_range").get("start").number(), 8);
        let later = result(&rows[3]);
        assert_eq!(later.get("scope_generation").number(), 1);
        assert_eq!(later.get("hits").array()[0].get("scope_occurrence_id").number(), 3);
        assert_eq!(later.get("next_start_after"), &Json::Null);
        let second_read = result(&rows[4]);
        assert_eq!(second_read.get("match").get("original_hex").text(), "006300610074");
        assert_eq!(second_read.get("match").get("text_range").get("start").number(), 0);
        assert_eq!(second_read.get("match").get("original_range").get("start").number(), 8);
        assert!(!second_read.get("source_reopened").flag());
        assert_eq!(result(&rows[5]).get("matches_seen").number(), 0);
        let count_only = result(&rows[6]);
        assert!(count_only.get("hits").array().is_empty());
        assert!(count_only.get("rows_truncated").flag());
        assert!(count_only.get("has_more_matches").flag());
        assert_eq!(count_only.get("next_start_after"), &Json::Null);
        let state = result(&rows[7]);
        assert!(state.get("panes").array().is_empty());
        assert_eq!(state.get("observed_passages").array().len(), 3);
        assert_eq!(state.get("initial_source_bytes_read").number(), 0);
        assert_eq!(rows[7].get("accepted_revision").number(), 1);
        assert_eq!(rows[7].get("last_attempt").number(), 1);
    }

    #[test]
    fn multiline_text_hex_and_raw_bytes_keep_exact_full_width_hit_evidence() {
        let mut f = Fixture::new(); let needle = b"a\tb\nc\0d";
        f.keep(b"ctx a\tb\nc\0d ctx", 0, DetectedEncoding::Utf8 { has_bom: false },
            range(4, 11), DeskObservedPassageKind::DecodedText);
        let base = (1u64 << 54) + 5;
        f.keep(b"outside\0\xff\0\xffoutside", base, DetectedEncoding::Unsupported,
            range(base + 7, base + 11), DeskObservedPassageKind::OriginalBytes);
        let saved = f.checkpoint(); drop(f);
        let (exit, rows) = invoke(&format!(
            "0\trestore\t{}\n\
             1\tfind-passages-text-hex\t1\tsensitive\t0\t4\t4096\t{}\n\
             1\tpassage-hit\t1\t0\n\
             1\tfind-passages-bytes\t2\t0\t1\t4096\t00ff\n\
             1\tpassage-hit\t2\t0\n\
             1\tfind-passages-next\t2\t3\n\
             1\tpassage-hit\t3\t0\n\
             1\tfind-passages-bytes\t4\t0\t4\t4096\t6109\n\
             1\tpassage-hit\t4\t0\n\
             1\tfind-passages\t5\tsensitive\t0\t4\t4096\tctx\n\
             1\tquit\n", saved.display(), hex(needle)));
        assert_eq!(exit, EXIT_PARTIAL); assert_eq!(rows.len(), 11);
        assert_eq!(result(&rows[1]).get("matches_seen").number(), 1);
        assert_eq!(result(&rows[2]).get("text").text().as_bytes(), needle);
        assert_eq!(result(&rows[2]).get("match").get("original_hex").text(), hex(needle));
        let raw = result(&rows[3]);
        assert_eq!(raw.get("mode").text(), "original-bytes");
        assert_eq!(raw.get("matches_seen").number(), 2);
        assert_eq!(raw.get("needle"), &Json::Null);
        assert_eq!(raw.get("needle_hex").text(), "00ff");
        assert_eq!(raw.get("excluded_passages").number(), 0);
        for (index, start) in [(4, base + 7), (6, base + 9)] {
            let opened = result(&rows[index]);
            assert_eq!(opened.get("passage_kind").text(), "original-bytes");
            assert_eq!(opened.get("text"), &Json::Null);
            assert_eq!(opened.get("original_hex").text(), "00ff00ff");
            assert_eq!(opened.get("match").get("original_range").get("start").number(), start);
            assert_eq!(opened.get("match").get("matched_text"), &Json::Null);
            assert_eq!(opened.get("match").get("text_range"), &Json::Null);
            assert!(!opened.get("source_reopened").flag());
        }
        let text_bytes = result(&rows[8]);
        assert_eq!(text_bytes.get("passage_kind").text(), "decoded-text");
        assert_eq!(text_bytes.get("text").text().as_bytes(), needle);
        assert_eq!(text_bytes.get("match").get("original_hex").text(), "6109");
        assert_eq!(text_bytes.get("match").get("matched_text"), &Json::Null);
        assert_eq!(result(&rows[9]).get("matches_seen").number(), 0);
        assert_eq!(result(&rows[9]).get("excluded_passages").number(), 1);
    }

    #[test]
    fn frozen_pages_survive_edits_and_forgetting_but_activation_and_restore_remain_exact() {
        let mut f = Fixture::new(); f.text(b"cat cat"); let second = f.text(b"cat");
        f.desk.edit_observed_passage(f.desk.revision(), f.desk.last_attempt() + 1,
            second, 1, "Personal note", "noteonlytoken", || false).unwrap();
        let saved = f.checkpoint(); drop(f);
        let (exit, rows) = invoke(&format!(
            "0\trestore\t{}\n\
             1\tfind-passages\t1\tsensitive\t0\t1\t4096\tcat\n\
             1\tedit-observed-passage\t1\t1\tEdited note\tChanged personal text\n\
             3\tpassage-hit\t1\t0\n\
             3\tfind-passages-next\t1\t2\n\
             3\tpassage-hit\t2\t0\n\
             3\tforget-observed-passage\t1\t2\n\
             7\tfind-passages-next\t2\t3\n\
             7\tpassage-hit\t3\t0\n\
             7\tfind-passages\t4\tsensitive\t0\t64\t4096\tcat\n\
             7\trestore\t{}\n\
             11\tpassage-hit\t4\t0\n\
             11\tfind-passages\t4\tsensitive\t0\t64\t4096\tcat\n\
             11\tfind-passages\t5\tsensitive\t0\t64\t4096\tnoteonlytoken\n\
             11\tfind-passages\t6\tsensitive\t0\t64\t4096\tcat\n\
             11\tclear-passage-query\t6\n\
             11\tstate\n\
             11\tquit\n", saved.display(), saved.display()));
        assert_eq!(exit, EXIT_ERROR); assert_eq!(rows.len(), 18);
        for index in [3, 5] {
            assert_eq!(rows[index].get("error").get("code").text(), "DESK_STALE_QUERY");
            assert_eq!(rows[index].get("accepted_revision").number(), 3);
        }
        for index in [1, 4, 7] {
            let page = result(&rows[index]);
            assert_eq!(page.get("scope_generation").number(), 1);
            assert_eq!(page.get("scope_model_revision").number(), 1);
            assert_eq!(page.get("matches_seen").number(), 3);
            assert_eq!(page.get("passages").array()[0].get("passage").get("label").text(), "Retained passage");
        }
        assert_eq!(result(&rows[8]).get("passage").get("passage").number(), second);
        assert_eq!(result(&rows[8]).get("passage").get("body").text(), "noteonlytoken");
        assert_eq!(result(&rows[9]).get("matches_seen").number(), 1);
        assert_eq!(result(&rows[9]).get("passage_count").number(), 1);
        assert_eq!(rows[10].get("accepted_passage_query_generation"), &Json::Null);
        assert_eq!(result(&rows[10]).get("last_passage_query_attempt").number(), 4);
        assert_eq!(rows[11].get("error").get("code").text(), "DESK_NO_QUERY");
        assert_eq!(rows[12].get("error").get("code").text(), "DESK_STALE_QUERY");
        assert_eq!(result(&rows[13]).get("matches_seen").number(), 0);
        assert_eq!(result(&rows[14]).get("matches_seen").number(), 3);
        assert_eq!(rows[16].get("accepted_passage_query_generation"), &Json::Null);
        assert_eq!(result(&rows[16]).get("last_passage_query_attempt").number(), 6);
        assert_eq!(result(&rows[16]).get("observed_passages").array().len(), 2);
        assert_eq!(rows[16].get("accepted_revision").number(), 11);
    }

    #[test]
    fn count_only_budgets_and_extreme_offsets_preserve_honest_coverage() {
        let mut f = Fixture::new(); f.text(b"cat\xffcat"); f.text(b"cat"); f.text(b"cat");
        f.keep(b"cat", 0, DetectedEncoding::Unsupported, range(0, 3), DeskObservedPassageKind::OriginalBytes);
        let saved = f.checkpoint(); drop(f);
        let (exit, rows) = invoke(&format!(
            "0\trestore\t{}\n\
             1\tfind-passages\t1\tsensitive\t0\t0\t2\tcat\n\
             1\tfind-passages\t2\tsensitive\t0\t0\t6\tcat\n\
             1\tfind-passages-bytes\t3\t0\t0\t16\t636174\n\
             1\tfind-passages-bytes\t4\t18446744073709551615\t1\t16\t636174\n\
             1\tquit\n", saved.display()));
        assert_eq!(exit, EXIT_PARTIAL); assert_eq!(rows.len(), 6);
        let refused = result(&rows[1]);
        assert_eq!(refused.get("matches_seen").number(), 0);
        assert_eq!(refused.get("scanned_bytes").number(), 0);
        assert!(!refused.get("search_complete").flag());
        let states: Vec<_> = refused.get("passages").array().iter().map(|entry| entry.get("state").text()).collect();
        assert_eq!(states, ["unsupported-text", "scan-byte-limit", "unexamined", "excluded-byte-passage"]);
        let text = result(&rows[2]);
        assert_eq!(text.get("matches_seen").number(), 2);
        assert_eq!(text.get("scanned_bytes").number(), 6);
        assert!(!text.get("match_count_complete").flag());
        assert!(text.get("hits").array().is_empty());
        let raw = result(&rows[3]);
        assert_eq!(raw.get("matches_seen").number(), 5);
        assert_eq!(raw.get("scanned_bytes").number(), 16);
        assert!(raw.get("match_count_complete").flag());
        assert!(raw.get("hits").array().is_empty());
        assert!(raw.get("rows_truncated").flag());
        assert_eq!(raw.get("next_start_after"), &Json::Null);
        let exhausted = result(&rows[4]);
        assert_eq!(exhausted.get("page_start_after").number(), u64::MAX);
        assert_eq!(exhausted.get("skipped_matches").number(), 5);
        assert_eq!(exhausted.get("matches_seen").number(), 5);
        assert!(exhausted.get("hits").array().is_empty());
        assert!(!exhausted.get("has_more_matches").flag());
    }
}
