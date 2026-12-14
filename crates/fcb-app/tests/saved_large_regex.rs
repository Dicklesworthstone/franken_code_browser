#![forbid(unsafe_code)]
#![cfg(unix)]

//! Real saved archives through the public host and CLI. Large-file rows must
//! retain original coordinates, full-member integrity and independent counts.

mod support;
#[path = "support/saved_desk.rs"] mod fixture;
use std::{ffi::OsString, fs::OpenOptions, io::{self, Read, Seek, SeekFrom, Write}};
use fcb::search::snapshot::SnapshotLimits;
use fcb_app::{run, EXIT_NO_MATCH, EXIT_OK, EXIT_PARTIAL};
use fcb_app::host::{HostResponse, saved_repository::{SavedRepositorySession, SnapshotScope}};
use fixture::{entry, owner, Fixture};
use support::{parse, Json};

const MIB: usize = 1024 * 1024;
fn json(response: &HostResponse) -> Json { parse(response.as_str().as_bytes()).unwrap() }
fn saved(bytes: &[u8]) -> Fixture {
    Fixture::with_limits(&[entry(b"src/large.rs", bytes)], true,
        SnapshotLimits { max_file_bytes: 4 * MIB, ..Default::default() })
}
fn open(fixture: &Fixture, identity: u64) -> SavedRepositorySession {
    SavedRepositorySession::open(owner(identity), &fixture.path, SnapshotLimits::paged(), || false).unwrap()
}
fn wide(text: &str, little: bool) -> Vec<u8> {
    let mut bytes = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&if little { unit.to_le_bytes() } else { unit.to_be_bytes() });
    }
    bytes
}
struct NoInput;
impl Read for NoInput {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> { panic!("saved search must not read stdin") }
}
fn invoke(args: &[OsString]) -> (u8, Json) {
    let mut out = Vec::new(); let mut err = Vec::new();
    let exit = run(args, &mut NoInput, &mut out, &mut err, || false);
    assert!(err.is_empty(), "{}", String::from_utf8_lossy(&err));
    (exit, parse(&out).unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&out))))
}
fn search(fixture: &Fixture, pattern: &str, extra: &[&str]) -> (u8, Json) {
    let mut args = vec!["snapshot".into(), "search".into(), fixture.path.clone().into_os_string(),
        "--json".into(), "--regex".into(), pattern.into()];
    args.extend(extra.iter().map(OsString::from));
    invoke(&args)
}
fn assert_streamed(page: &Json, length: usize) {
    assert!(page.get("match_count_complete").flag());
    assert_eq!(page.get("files_searched").number(), 1);
    assert_eq!(page.get("streamed_files").number(), 1);
    assert_eq!(page.get("member_payload_bytes_loaded").number(), length as u64);
    assert_eq!(page.get("scanned_input_bytes").number(), length as u64);
    assert!((1..=64 * 1024).contains(&page.get("peak_source_bytes").number()));
    assert_eq!(page.get("byte_limited_files").number(), 0);
}

#[test]
fn native_host_finds_late_utf16_and_opens_the_exact_saved_member() {
    let text = "x".repeat(MIB / 2 + 19) + "\nneedle42😀";
    for little in [true, false] {
        let bytes = wide(&text, little); let f = saved(&bytes);
        let mut archive = open(&f, if little { 78501 } else { 78502 });
        let pattern = r"needle[0-9]{2}😀\z";
        let page = json(&archive.search_regex_scoped_page(1, pattern, 1, bytes.len() as u64, 0,
            SnapshotScope::Directory(b"src"), || false).unwrap());
        assert_streamed(&page, bytes.len());
        assert_eq!(page.get("matches_seen").number(), 1);
        let hit = &page.get("hits").array()[0];
        let start = hit.get("original_range").get("start").number();
        let end = hit.get("original_range").get("end").number();
        assert_eq!(start, 2 + ((MIB / 2 + 20) * 2) as u64);
        assert_eq!(end, bytes.len() as u64);
        assert!(start > MIB as u64);
        let (mut reader, opened) = archive.open_member_reader(owner(78503),
            hit.get("member_ordinal").number() as usize, || false).unwrap();
        assert_eq!(reader.capture().bytes(), bytes);
        assert!(!json(&opened).get("live_source_reopened").flag());
        drop(archive);
        let copied = json(&reader.copy_range(start, end, || false).unwrap());
        let expected: String = bytes[start as usize..end as usize].iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(copied.get("original_hex").text(), expected);
    }
}

#[test]
fn cli_large_finite_regex_counts_and_paginates_beyond_a_read_boundary() {
    let mut bytes = vec![b'x'; 64 * 1024 - 3];
    let first = bytes.len(); bytes.extend_from_slice(b"needle11 ");
    bytes.resize(MIB + 31, b'x');
    let last = bytes.len(); bytes.extend_from_slice(b"needle22");
    let f = saved(&bytes);
    let (exit, page) = search(&f, r"needle[0-9]{2}",
        &["--count-all", "--limit", "1", "--skip-matches", "1"]);
    assert_eq!(exit, EXIT_OK); assert_streamed(&page, bytes.len());
    assert_eq!(page.get("matches_seen").number(), 2);
    assert_eq!(page.get("skipped_matches").number(), 1);
    assert_eq!(page.get("next_match_offset"), &Json::Null);
    assert_eq!(page.get("hits").array()[0].get("original_range").get("start").number(), last as u64);
    assert_eq!(page.get("hits").array()[0].get("decoded_utf8_range").get("start").number(), last as u64);
    let (exit, first_page) = search(&f, r"needle[0-9]{2}", &["--count-all", "--limit", "1"]);
    assert_eq!(exit, EXIT_OK);
    assert_eq!(first_page.get("next_match_offset").number(), 1);
    assert_eq!(first_page.get("hits").array()[0].get("original_range").get("start").number(), first as u64);
    let (exit, count) = search(&f, r"needle[0-9]{2}", &["--count-all", "--limit", "0"]);
    assert_eq!(exit, EXIT_OK); assert_streamed(&count, bytes.len());
    assert_eq!(count.get("matches_seen").number(), 2); assert!(count.get("hits").array().is_empty());
    assert_eq!(search(&f, r"needle[0-9]{2}\A", &["--count-all"]).0, EXIT_NO_MATCH);
}

#[test]
fn all_saved_index_layouts_keep_large_utf16_finite_regex_and_decoded_offsets() {
    let text = "二".repeat(MIB / 2 + 7) + "needle42";
    let bytes = wide(&text, false); let f = saved(&bytes);
    let (exit, direct) = search(&f, r"needle\d{2}\z", &["--count-all"]);
    assert_eq!(exit, EXIT_OK); assert_streamed(&direct, bytes.len());
    assert_eq!(direct.get("hits").array()[0].get("decoded_utf8_range").get("start").number(),
        ((MIB / 2 + 7) * 3) as u64);
    for layout in ["segments", "postings", "paged"] {
        let index = f.root.join(format!("large-regex-{layout}.index"));
        let mut args = vec!["snapshot".into(), "index".into(), "build".into(), f.path.clone().into_os_string(),
            "--output".into(), index.clone().into_os_string(), "--json".into()];
        if layout == "postings" { args.push("--inverted".into()); }
        if layout == "paged" { args.push("--paged".into()); }
        let (exit, built) = invoke(&args); assert!(matches!(exit, EXIT_OK | EXIT_PARTIAL));
        let pin = built.get("index_digest").text();
        let mut args = vec!["snapshot".into(), "index".into(), "search".into(), f.path.clone().into_os_string(),
            "--index".into(), index.into_os_string(), "--index-digest".into(), pin.into(),
            "--regex".into(), r"needle\d{2}\z".into(), "--count-all".into(), "--json".into()];
        if layout == "paged" { args.push("--paged".into()); }
        let (exit, indexed) = invoke(&args);
        assert_eq!(exit, EXIT_OK); assert_streamed(&indexed, bytes.len());
        assert_eq!(indexed.get("hits"), direct.get("hits"));
        assert!(indexed.get("index_used").flag());
        assert_eq!(indexed.get("index_eligible_files").number(), 1);
        assert_eq!(indexed.get("index_excluded_files").number(), 0);
        assert_eq!(indexed.get("matches_seen").number(), 1);
    }
}

#[test]
fn source_limits_and_unbounded_width_never_turn_a_large_member_into_a_miss() {
    let mut bytes = vec![b'x'; MIB + 3]; bytes.extend_from_slice(b"needle42"); let f = saved(&bytes);
    for (pattern, options) in [(r"needle[0-9]+", vec!["--count-all"]),
        (r"needle[0-9]{2}", vec!["--count-all", "--max-scan-bytes", "1048576"])] {
        let (exit, page) = search(&f, pattern, &options);
        assert_eq!(exit, EXIT_PARTIAL); assert!(!page.get("match_count_complete").flag());
        assert_eq!(page.get("byte_limited_files").number(), 1);
        assert_eq!(page.get("matches_seen").number(), 0);
        assert_eq!(page.get("member_payload_bytes_loaded").number(), 0);
        assert!(page.get("hits").array().is_empty());
    }
}

#[test]
fn native_work_limit_hashes_the_suffix_without_publishing_partial_member_matches() {
    let bytes = vec![b'x'; MIB + 7]; let f = saved(&bytes); let mut archive = open(&f, 78511);
    let page = json(&archive.search_regex_scoped_page(1, "[a-z]{100}", 1, bytes.len() as u64, 0,
        SnapshotScope::Archive, || false).unwrap());
    assert!(!page.get("match_count_complete").flag());
    assert_eq!(page.get("work_limited_files").number(), 1);
    assert_eq!(page.get("member_payload_bytes_loaded").number(), bytes.len() as u64);
    assert!(page.get("scanned_input_bytes").number() < bytes.len() as u64);
    assert_eq!(page.get("matches_seen").number(), 0);
    assert!(page.get("hits").array().is_empty());
}

#[test]
fn corrupt_suffix_rejects_a_candidate_even_when_the_selected_row_is_at_the_start() {
    let mut bytes = b"needle42\n".to_vec(); bytes.resize(MIB + 17, b'x');
    let f = saved(&bytes); let mut archive = open(&f, 78521);
    let accepted = json(&archive.search_regex_scoped_page(1, r"needle\d{2}", 1, bytes.len() as u64, 0,
        SnapshotScope::Archive, || false).unwrap());
    assert_eq!(accepted.get("matches_seen").number(), 1);
    let start = f.bytes.windows(bytes.len()).position(|slice| slice == bytes).unwrap();
    let mut changed = OpenOptions::new().write(true).open(&f.path).unwrap();
    changed.seek(SeekFrom::Start((start + bytes.len() - 1) as u64)).unwrap();
    changed.write_all(b"!").unwrap(); changed.flush().unwrap();
    assert!(archive.search_regex_scoped_page(2, r"needle\d{2}", 1, bytes.len() as u64, 0,
        SnapshotScope::Archive, || false).is_err());
    assert!(matches!(archive.search_regex_scoped_page(3, r"needle\d{2}", 1, bytes.len() as u64, 0,
        SnapshotScope::Archive, || true), Err(error) if error.is_canceled()));
}
