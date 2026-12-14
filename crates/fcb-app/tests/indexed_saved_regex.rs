#![forbid(unsafe_code)]
#![cfg(unix)]

mod support;
#[path = "support/saved_desk.rs"] mod fixture;
use std::{fs::OpenOptions, io::{Seek, SeekFrom, Write}};
use fcb::search::snapshot::{SnapshotData, SnapshotEntry};
use fcb_app::host::{HostResponse, saved_repository::SnapshotScope};
use fixture::{entry, Fixture};
use support::{Json, parse};

fn json(response: &HostResponse) -> Json { parse(response.as_str().as_bytes()).unwrap() }
fn direct(page: &Json) {
    assert!(!page.get("index_used").flag());
    assert_eq!(page.get("strategy").text(), "direct-verified-member-scan");
    assert_eq!(page.get("index_policy").text(), "direct-verified-member-scan");
    assert_eq!(page.get("index_generation"), &Json::Null); assert_eq!(page.get("index_pin"), &Json::Null);
    for field in ["index_eligible_files", "index_literal_probes", "index_excluded_files",
        "index_candidate_files", "index_fallback_files", "index_posting_list_lookups",
        "index_posting_entries_visited", "index_posting_membership_lookups", "index_page_bytes_read",
        "index_page_loads", "index_cache_hits"] {
        assert_eq!(page.get(field).number(), 0, "{field}");
    }
}

#[test]
fn attached_regex_preserves_exact_windows_and_pins_its_negative_evidence() {
    let little: Vec<_> = [0xff, 0xfe].into_iter().chain(
        "😀alpha three delta\nbravo four charlie".encode_utf16().flat_map(u16::to_le_bytes)).collect();
    let ascii = b"alpha one charlie\nbravo two delta";
    let f = Fixture::new(&[entry(b"src/a", ascii), entry(b"src/b", b"filler only"),
        entry(b"src/c", &little), entry(b"src-other/a", b"alpha outside charlie")], true);
    let (path, pin) = f.index(); let mut saved = f.open(68111);
    let pattern = r"(?:alpha|bravo)[^\n]*(?:charlie|delta)";
    let expected = json(&saved.search_regex_scoped_page(1, pattern, 2, 10000, 1,
        SnapshotScope::Directory(b"src"), || false).unwrap());
    direct(&expected); assert_eq!(expected.get("matches_seen").number(), 4);
    saved.attach_index(5, &path, pin, || false).unwrap();
    let reads = json(&saved.info(|| false).unwrap()).get("member_read_calls").number();
    let actual = json(&saved.search_regex_scoped_page(2, pattern, 2, 10000, 1,
        SnapshotScope::Directory(b"src"), || false).unwrap());
    assert!(actual.get("index_used").flag());
    assert_eq!(actual.get("strategy").text(), "indexed-regex-literal-filter");
    assert_eq!(actual.get("index_policy").text(), "necessary-exact-literals-with-source-fallback");
    assert_eq!(actual.get("index_generation").number(), 5);
    assert_eq!(actual.get("index_pin").text(), pin.to_hex());
    assert_eq!(actual.get("index_eligible_files").number(), 3);
    assert_eq!(actual.get("index_literal_probes").number(), 4);
    assert_eq!(actual.get("index_excluded_files").number(), 1);
    assert_eq!(actual.get("index_candidate_files").number(), 2);
    assert_eq!(actual.get("index_fallback_files").number(), 0);
    assert_eq!(actual.get("files_searched").number(), 2);
    assert_eq!(actual.get("member_payload_bytes_loaded").number(), (ascii.len() + little.len()) as u64);
    assert_eq!(json(&saved.info(|| false).unwrap()).get("member_read_calls").number() - reads, 2);
    assert!(actual.get("index_posting_list_lookups").number() > 0);
    assert!(actual.get("index_page_bytes_read").number() > 0);
    assert!(actual.get("match_count_complete").flag());
    for field in ["hits", "matches_seen", "skipped_matches", "next_match_offset", "has_more_matches",
        "scope_known_members", "scope_captured_members", "scope_membership_complete"] {
        assert_eq!(actual.get(field), expected.get(field), "{field}");
    }
    let later = json(&saved.search_regex_scoped_page(3, pattern, 2, 10000, 3,
        SnapshotScope::Directory(b"src"), || false).unwrap());
    for field in ["index_generation", "index_pin", "index_eligible_files", "index_literal_probes",
        "index_excluded_files", "index_candidate_files", "index_fallback_files", "matches_seen"] {
        assert_eq!(later.get(field), actual.get(field), "{field}");
    }
    assert_eq!(later.get("hits").array()[0].get("scope_occurrence_id").number(), 4);
    assert_eq!(later.get("next_match_offset"), &Json::Null);
    saved.detach_index(6, || false).unwrap();
    let detached = json(&saved.search_regex_scoped_page(4, pattern, 2, 10000, 1,
        SnapshotScope::Directory(b"src"), || false).unwrap());
    direct(&detached); assert_eq!(detached.get("hits"), expected.get("hits"));
    assert_eq!(actual.get("index_generation").number(), 5, "completed receipt retains its query-time identity");
}

#[test]
fn negative_and_fallback_accounting_respects_scope_limits_and_missing_members() {
    let f = Fixture::new(&[entry(b"src/a", b"needle1"), entry(b"src/b", b"filler"),
        entry(b"src/c", b"\xffbroken"),
        SnapshotEntry { path: b"unavailable", observed_bytes: 8, data: SnapshotData::Unavailable("SOURCE_UNAVAILABLE") }], false);
    let (path, pin) = f.index(); let mut saved = f.open(68121);
    saved.attach_index(1, &path, pin, || false).unwrap();
    let reads = json(&saved.info(|| false).unwrap()).get("member_read_calls").number();
    let negative = json(&saved.search_regex_scoped_page(1, "needle[0-9]+", 0, 0, 0,
        SnapshotScope::Member(b"src/b"), || false).unwrap());
    assert!(negative.get("match_count_complete").flag());
    assert_eq!(negative.get("index_excluded_files").number(), 1);
    assert_eq!(negative.get("files_searched").number(), 0);
    assert_eq!(negative.get("member_payload_bytes_loaded").number(), 0);
    assert_eq!(json(&saved.info(|| false).unwrap()).get("member_read_calls").number(), reads);
    let limited = json(&saved.search_regex_scoped_page(2, "needle[0-9]+", 10, 0, 0,
        SnapshotScope::Directory(b"src"), || false).unwrap());
    assert_eq!(limited.get("index_eligible_files").number(), 3);
    assert_eq!(limited.get("index_candidate_files").number(), 1);
    assert_eq!(limited.get("index_fallback_files").number(), 1);
    assert_eq!(limited.get("index_excluded_files").number(), 1);
    assert_eq!(limited.get("byte_limited_files").number(), 2);
    assert!(!limited.get("match_count_complete").flag());
    let malformed = json(&saved.search_regex_scoped_page(3, "absent", 10, 1000, 0,
        SnapshotScope::Member(b"src/c"), || false).unwrap());
    assert_eq!(malformed.get("index_fallback_files").number(), 1);
    assert_eq!(malformed.get("unsupported_text_files_count").number(), 1);
    assert!(!malformed.get("match_count_complete").flag());
    let unknown = json(&saved.search_regex_scoped_page(4, "absent", 10, 1000, 0,
        SnapshotScope::Member(b"unavailable"), || false).unwrap());
    assert_eq!(unknown.get("index_eligible_files").number(), 0);
    assert_eq!(unknown.get("index_excluded_files").number(), 0);
    assert!(!unknown.get("match_count_complete").flag());
    let no_probe = json(&saved.search_regex_scoped_page(5, r"[a-z]+", 10, 1000, 0,
        SnapshotScope::Member(b"src/a"), || false).unwrap());
    assert_eq!(no_probe.get("index_literal_probes").number(), 0);
    assert_eq!(no_probe.get("index_fallback_files").number(), 1);
    assert_eq!(no_probe.get("matches_seen").number(), 1);
    assert!(no_probe.get("match_count_complete").flag());
}

#[test]
fn certified_negative_does_no_payload_read_but_a_candidate_is_always_digest_verified() {
    let positive = b"needle1 needle22"; let negative = b"unique filler bytes";
    let f = Fixture::new(&[entry(b"a", positive), entry(b"b", negative)], true);
    let (path, pin) = f.index(); let mut saved = f.open(68131);
    saved.attach_index(1, &path, pin, || false).unwrap();
    let at = f.bytes.windows(negative.len()).position(|bytes| bytes == negative).unwrap();
    let mut changed = OpenOptions::new().write(true).open(&f.path).unwrap();
    changed.seek(SeekFrom::Start(at as u64)).unwrap(); changed.write_all(b"X").unwrap(); changed.flush().unwrap();
    let found = json(&saved.search_regex_scoped_page(1, "needle[0-9]+", 10, 10000, 0,
        SnapshotScope::Archive, || false).unwrap());
    assert!(found.get("match_count_complete").flag());
    assert_eq!(found.get("matches_seen").number(), 2);
    assert_eq!(found.get("index_excluded_files").number(), 1);
    assert_eq!(found.get("member_payload_bytes_loaded").number(), positive.len() as u64);
    let at = f.bytes.windows(positive.len()).position(|bytes| bytes == positive).unwrap();
    changed.seek(SeekFrom::Start(at as u64)).unwrap(); changed.write_all(b"X").unwrap(); changed.flush().unwrap();
    assert!(saved.search_regex_scoped_page(2, "needle[0-9]+", 10, 10000, 0,
        SnapshotScope::Archive, || false).is_err());
    assert_eq!(saved.index_generation(), Some(1));
    assert!(matches!(saved.search_regex_scoped_page(3, "needle", 10, 10000, 0,
        SnapshotScope::Archive, || true), Err(error) if error.is_canceled()));
}
