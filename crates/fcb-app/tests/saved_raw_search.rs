#![forbid(unsafe_code)]
#![cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]

//! Original-byte search through retained production hosts and real FCBS/FCBD
//! artifacts. Code-first; independent executable verification remains pending.
mod support;
#[path = "support/saved_desk.rs"] mod fixture;
use fixture::{entry, owner, Fixture};
use support::{Json, parse};
use std::{fs::{self, OpenOptions}, io::{Seek, SeekFrom, Write}};
use fcb::search::snapshot::{SnapshotData, SnapshotEntry};
use fcb_app::{EXIT_OK, EXIT_PARTIAL};
use fcb_app::host::{HostResponse, saved_repository::{SavedRepositorySession,
    SavedRepositoryError, SavedIndexBuildLimits, SnapshotScope, Sha256Digest,
    MAX_SAVED_NEEDLE_BYTES, MAX_SAVED_HITS}};

fn json(response: &HostResponse) -> Json { parse(response.as_str().as_bytes()).unwrap() }
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }
fn reads(saved: &mut SavedRepositorySession) -> u64 {
    json(&saved.info(|| false).unwrap()).get("member_bytes_read").number()
}
fn rows(page: &Json) -> Vec<(u64, u64, u64)> {
    page.get("hits").array().iter().map(|hit| (hit.get("member").number(),
        hit.get("original_range").get("start").number(),
        hit.get("original_range").get("end").number())).collect()
}
fn raw_policy(page: &Json, needle: &[u8], indexed: bool) {
    assert_eq!(page.get("needle"), &Json::Null);
    assert_eq!(page.get("needle_hex").text(), hex(needle));
    assert_eq!(page.get("needle_bytes").number(), needle.len() as u64);
    assert_eq!(page.get("mode").text(), "exact-raw-bytes");
    assert!(page.get("case_sensitive").flag());
    assert_eq!(page.get("index_used").flag(), indexed);
    assert_eq!(page.get("index_policy").text(), if indexed { "exact-compatible-postings" }
        else { "direct-verified-member-scan" });
    assert_eq!(page.get("unsupported_files").number(), 0);
    assert_eq!(page.get("retained_source_payload_bytes").number(), 0);
}
fn raw_selection(receipt: &Json, needle: &[u8], start: u64, end: u64) {
    let selected = receipt.get("selection");
    assert_eq!(selected.get("mode").text(), "exact-raw-bytes");
    assert!(selected.get("case_sensitive").flag());
    assert_eq!(selected.get("domain").text(), "original-source-bytes");
    assert_eq!(selected.get("text"), &Json::Null);
    assert_eq!(selected.get("needle_hex").text(), hex(needle));
    assert_eq!(selected.get("original_hex").text(), hex(needle));
    assert_eq!(selected.get("original_range").get("start").number(), start);
    assert_eq!(selected.get("original_range").get("end").number(), end);
    assert_eq!(end - start, needle.len() as u64);
    assert!(!receipt.get("live_source_reopened").flag());
    assert_eq!(receipt.get("window").get("selection"), &Json::Null);
}

#[test]
fn raw_direct_and_paged_index_match_a_byte_oracle_across_encodings_and_chunk_edges() {
    let le: Vec<_> = "\u{feff}a𝄞b".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let be: Vec<_> = "\u{feff}a𝄞b".encode_utf16().flat_map(u16::to_be_bytes).collect();
    let mut split = vec![b'x'; 65_540];
    split[65_534..65_538].copy_from_slice(&[0xff, 0, 0x80, 0x7f]);
    let corpus: Vec<(&[u8], Vec<u8>)> = vec![
        (b"a.bin", b"AA\0\0\0\xff\0\x80Z".to_vec()),
        (b"b.txt", "aé𝄞b".as_bytes().to_vec()),
        (b"c.txt", b"\xef\xbb\xbfz".to_vec()), (b"d.txt", le), (b"e.txt", be),
        (b"f.txt", b"\xff\xfea".to_vec()), (b"g.bin", split), (b"h.empty", vec![])];
    let entries: Vec<_> = corpus.iter().map(|(path, bytes)| entry(path, bytes)).collect();
    let f = Fixture::new(&entries, true); let (index, pin) = f.index();
    let mut direct = f.open(89101); let mut indexed = f.open(89102);
    indexed.attach_index(7, &index, pin, || false).unwrap();
    let patterns: &[&[u8]] = &[b"\0", b"\xff\0\x80", b"\0\0", b"\xa9", b"\xf0\x9d",
        b"\xff\xfe", b"\xfe\xff", b"\xef\xbb\xbf", b"\xd8\x1e", b"\0a", b"absent"];
    for (number, &needle) in patterns.iter().enumerate() {
        let mut expected = Vec::new();
        for (member, (_, source)) in corpus.iter().enumerate() {
            for (start, bytes) in source.windows(needle.len()).enumerate() {
                if bytes == needle { expected.push((member as u64, start as u64, (start + needle.len()) as u64)); }
            }
        }
        let generation = number as u64 + 1;
        let ordinary = direct.search_raw_page(generation, needle, 64, true, 0, || false).unwrap();
        let paged = indexed.search_raw_page(generation, needle, 64, true, 0, || false).unwrap();
        assert_eq!(ordinary.exit_code(), EXIT_OK); assert_eq!(paged.exit_code(), EXIT_OK);
        let ordinary = json(&ordinary); let paged = json(&paged);
        raw_policy(&ordinary, needle, false); raw_policy(&paged, needle, true);
        assert_eq!(rows(&ordinary), expected); assert_eq!(rows(&paged), expected);
        assert_eq!(ordinary.get("hits"), paged.get("hits"));
        assert_eq!(paged.get("matches_seen").number(), expected.len() as u64);
        assert!(paged.get("matches_seen_exact").flag()); assert!(paged.get("search_complete").flag());
        if needle.len() < 3 { assert!(paged.get("fallback_files").number() > 0); }
        if needle == b"\xff\0\x80" { assert!(paged.get("index_eliminated_files").number() > 0); }
    }
    // The new byte domain cannot make unsupported decoded-text coverage exact.
    let text = json(&direct.search_counted(100, "a", 64, || false).unwrap());
    assert_eq!(text.get("mode").text(), "exact-decoded-literal");
    assert_eq!(text.get("needle").text(), "a");
    assert!(text.get("unsupported_files").number() > 0);
    assert!(!text.get("search_complete").flag());
}

#[test]
fn raw_activation_preserves_boms_invalid_bytes_and_partial_source_units() {
    let cases: &[(&[u8], &[u8], u64, u64)] = &[
        (b"\xef\xbb\xbfA", b"\xef\xbb", 0, 2), (b"\xff\xfe", b"\xfe", 1, 2),
        (b"\xfe\xff\0A", b"\xfe\xff", 0, 2), ("é".as_bytes(), b"\xa9", 1, 2),
        (b"\xff\xfe\x34\xd8\x1e\xdd", b"\xd8\x1e", 3, 5),
        (b"\xff\0\x80", b"\xff\0\x80", 0, 3), (b"\xff\xfeA", b"A", 2, 3)];
    for (number, &(source, needle, start, end)) in cases.iter().enumerate() {
        let f = Fixture::new(&[entry(b"raw-\xff.bin", source)], true);
        let mut saved = f.open(89110 + number as u64);
        let page = json(&saved.search_raw_page(1, needle, 4, true, 0, || false).unwrap());
        assert_eq!(rows(&page), [(0, start, end)]);
        let (mut reader, receipt) = saved.open_hit_reader(owner(89120 + number as u64), 1, 1, || false).unwrap();
        let receipt = json(&receipt); raw_selection(&receipt, needle, start, end);
        assert_eq!(receipt.get("selection").get("index_generation"), &Json::Null);
        assert_eq!(receipt.get("selection").get("index_pin"), &Json::Null);
        assert_eq!(receipt.get("selection").get("index_policy").text(), "direct-verified-member-scan");
        assert_eq!(reader.capture().bytes(), source);
        drop(saved);
        assert_eq!(json(&reader.copy_range(start, end, || false).unwrap()).get("original_hex").text(), hex(needle));
    }
}

#[test]
fn scopes_overlaps_counts_and_later_windows_share_raw_occurrence_identity() {
    let f = Fixture::new(&[entry(b"docs/a", b"\0\0"),
        SnapshotEntry { path: b"missing", observed_bytes: 99, data: SnapshotData::Unavailable("DENIED") },
        entry(b"src/a", b"\0\0\0\0\0"), entry(b"src/nested/\xff", b"\0\0\0"),
        entry(b"src-other/a", b"\0\0\0\0")], true);
    let (index, pin) = f.index(); let mut saved = f.open(89131);
    let direct = json(&saved.search_raw_scoped_page(1, b"\0\0", 2, true, 1,
        SnapshotScope::Directory(b"src"), || false).unwrap());
    assert_eq!(direct.get("scope").text(), "saved-directory");
    assert_eq!(direct.get("scope_path_hex").text(), "737263");
    assert_eq!(direct.get("scope_known_members").number(), 2);
    assert_eq!(direct.get("matches_seen").number(), 6);
    assert_eq!(direct.get("unavailable_files").number(), 0);
    assert_eq!(rows(&direct), [(3, 1, 3), (3, 2, 4)]);
    assert_eq!(direct.get("next_match_offset").number(), 3);
    saved.attach_index(1, &index, pin, || false).unwrap();
    let later = json(&saved.search_raw_scoped_page(2, b"\0\0", 2, true, 3,
        SnapshotScope::Directory(b"src"), || false).unwrap());
    raw_policy(&later, b"\0\0", true);
    assert_eq!(rows(&later), [(3, 3, 5), (4, 0, 2)]);
    assert_eq!(later.get("matches_seen").number(), 6);
    assert_eq!(later.get("next_match_offset").number(), 5);
    let before = reads(&mut saved);
    let metadata = json(&saved.results(2, 1, 1, || false).unwrap());
    assert_eq!(metadata.get("hits").array()[0].get("hit_id").number(), 2);
    raw_policy(&metadata, b"\0\0", true); assert_eq!(reads(&mut saved), before);
    let last = json(&saved.search_raw_scoped_page(3, b"\0\0", 2, false, 5,
        SnapshotScope::Directory(b"src"), || false).unwrap());
    assert_eq!(rows(&last), [(4, 1, 3)]); assert!(last.get("search_complete").flag());
    assert_eq!(last.get("next_match_offset"), &Json::Null);
    let count = json(&saved.search_raw_scoped_page(4, b"\0\0", 0, true, 0,
        SnapshotScope::Member(b"src/nested/\xff"), || false).unwrap());
    assert_eq!(count.get("matches_seen").number(), 2); assert!(count.get("matches_seen_exact").flag());
    assert!(count.get("hits").array().is_empty()); assert_eq!(count.get("next_match_offset"), &Json::Null);
    let beyond = json(&saved.search_raw_scoped_page(5, b"\0\0", 1, true, (1 << 53) + 7,
        SnapshotScope::Directory(b"src"), || false).unwrap());
    assert_eq!(beyond.get("result_offset").number(), (1 << 53) + 7);
    assert_eq!(beyond.get("skipped_matches").number(), 6); assert!(beyond.get("hits").array().is_empty());
    let incomplete = saved.search_raw_page(6, b"\0\0", 16, true, 0, || false).unwrap();
    assert_eq!(incomplete.exit_code(), EXIT_PARTIAL);
    let incomplete = json(&incomplete); assert_eq!(incomplete.get("matches_seen").number(), 10);
    assert_eq!(incomplete.get("unavailable_files").number(), 1);
    assert!(!incomplete.get("matches_seen_exact").flag());
}

#[test]
fn accepted_raw_bytes_scope_and_index_provenance_survive_input_and_index_replacement() {
    let f = Fixture::new(&[entry(b"a.bin", b"\xff\0\x80 \xff\0\x80")], true);
    let (index, pin) = f.index(); let mut saved = f.open(89141);
    saved.attach_index(9, &index, pin, || false).unwrap();
    let mut needle = vec![0xff, 0, 0x80]; let mut path = b"a.bin".to_vec();
    saved.search_raw_scoped_page(1, &needle, 2, true, 0, SnapshotScope::Member(&path), || false).unwrap();
    needle.fill(b'x'); path.fill(b'y');
    saved.detach_index(10, || false).unwrap();
    let retained = saved.results(1, 0, 2, || false).unwrap(); let page = json(&retained);
    raw_policy(&page, b"\xff\0\x80", true);
    assert_eq!(page.get("index_generation").number(), 9);
    assert_eq!(page.get("index_pin").text(), pin.to_hex());
    assert_eq!(page.get("scope_path_hex").text(), hex(b"a.bin"));
    assert!(saved.search_raw_page(2, b"", 2, true, 0, || false).is_err());
    assert!(saved.search(3, "replacement", 2, || true).err().unwrap().is_canceled());
    assert_eq!(saved.results(1, 0, 2, || false).unwrap().as_str(), retained.as_str());
    let (mut reader, response) = saved.open_hit_reader(owner(89142), 1, 2, || false).unwrap();
    let response = json(&response); raw_selection(&response, b"\xff\0\x80", 4, 7);
    let selection = response.get("selection");
    assert_eq!(selection.get("index_generation").number(), 9);
    assert_eq!(selection.get("index_pin").text(), pin.to_hex());
    assert_eq!(selection.get("index_policy").text(), "exact-compatible-postings");
    saved.search(4, " ", 2, || false).unwrap();
    assert_eq!(saved.open_hit_reader(owner(89143), 1, 1, || false).err(), Some(SavedRepositoryError::StaleQuery));
    saved.clear_results(5, || false).unwrap(); drop(saved);
    assert_eq!(json(&reader.copy_range(4, 7, || false).unwrap()).get("original_hex").text(), "ff0080");
}

#[test]
fn raw_short_and_uncovered_index_rows_keep_verification_and_unknown_coverage() {
    let f = Fixture::new(&[entry(b"a", b"\xff\0\x80"), entry(b"b", b"\xff\0\x80xxxx"),
        SnapshotEntry { path: b"lost", observed_bytes: 10, data: SnapshotData::Unavailable("DENIED") }], false);
    let mut saved = f.open(89151); let destination = f.root.join("partial.fcbd");
    let limits = SavedIndexBuildLimits { max_file_bytes: 3, max_source_bytes: 3, ..Default::default() };
    let built = json(&saved.build_index(1, &destination, limits, || false).unwrap());
    assert_eq!(built.get("index_indexed_files").number(), 1);
    assert_eq!(built.get("index_uncovered_files").number(), 1);
    let pin = Sha256Digest::from_hex(built.get("index_pin").text()).unwrap();
    saved.attach_index(1, &destination, pin, || false).unwrap();
    let raw = saved.search_raw_page(1, b"\xff\0\x80", 8, true, 0, || false).unwrap();
    assert_eq!(raw.exit_code(), EXIT_PARTIAL); let raw = json(&raw);
    assert_eq!(raw.get("matches_seen").number(), 2); assert_eq!(raw.get("fallback_files").number(), 1);
    assert_eq!(raw.get("member_bytes_read").number(), 10); raw_policy(&raw, b"\xff\0\x80", true);
    assert_eq!(raw.get("unavailable_files").number(), 1);
    assert!(!raw.get("scope_membership_complete").flag()); assert!(!raw.get("matches_seen_exact").flag());
    let short = json(&saved.search_raw_page(2, b"\0", 8, true, 0, || false).unwrap());
    assert_eq!(short.get("fallback_files").number(), 2); assert_eq!(short.get("matches_seen").number(), 2);
    let member = saved.search_raw_scoped_page(3, b"\xff\0\x80", 4, true, 0,
        SnapshotScope::Member(b"b"), || false).unwrap();
    assert_eq!(member.exit_code(), EXIT_OK); assert!(json(&member).get("matches_seen_exact").flag());
}

#[test]
fn cancellation_at_every_observed_query_checkpoint_preserves_accepted_text_results() {
    let f = Fixture::new(&[entry(b"a.txt", b"before"), entry(b"b.bin", b"\xff\0\x80 \xff\0\x80")], true);
    let mut probe = f.open(89161); let mut polls = 0;
    probe.search_raw_page(2, b"\xff\0\x80", 2, true, 0, || { polls += 1; false }).unwrap();
    assert!(polls > 1);
    let mut saved = f.open(89162); saved.search(1, "before", 4, || false).unwrap();
    let original = saved.results(1, 0, 4, || false).unwrap();
    for stop in 1..=polls {
        let mut at = 0;
        let result = saved.search_raw_page(stop as u64 + 1, b"\xff\0\x80", 2, true, 0, || {
            at += 1; at == stop
        });
        assert!(result.err().unwrap().is_canceled(), "checkpoint {stop}/{polls}");
        assert_eq!(saved.accepted_generation(), Some(1));
        assert_eq!(saved.results(1, 0, 4, || false).unwrap().as_str(), original.as_str());
    }
    let (reader, receipt) = saved.open_hit_reader(owner(89163), 1, 1, || false).unwrap();
    assert_eq!(reader.capture().bytes(), b"before");
    assert_eq!(json(&receipt).get("selection").get("text").text(), "before");
}

#[test]
fn raw_hits_reverify_the_member_but_already_open_readers_keep_their_bytes() {
    let source = b"unique-prefix \xff\0\x80 unique-suffix";
    let f = Fixture::new(&[entry(b"source.bin", source)], true);
    let mut saved = f.open(89171);
    saved.search_raw_page(1, b"\xff\0\x80", 4, true, 0, || false).unwrap();
    let old = saved.results(1, 0, 4, || false).unwrap();
    let (mut reader, _) = saved.open_hit_reader(owner(89172), 1, 1, || false).unwrap();
    let position = f.bytes.windows(source.len()).position(|bytes| bytes == source).unwrap();
    let mut disk = OpenOptions::new().write(true).open(&f.path).unwrap();
    disk.seek(SeekFrom::Start(position as u64 + 14)).unwrap(); disk.write_all(b"X").unwrap(); drop(disk);
    assert!(saved.open_hit_reader(owner(89173), 1, 1, || false).is_err());
    assert!(saved.search_raw_page(2, b"\xff\0\x80", 4, true, 0, || false).is_err());
    assert_eq!(saved.results(1, 0, 4, || false).unwrap().as_str(), old.as_str());
    drop(saved);
    assert_eq!(json(&reader.copy_range(14, 17, || false).unwrap()).get("original_hex").text(), "ff0080");
}

#[test]
fn raw_query_limits_and_large_result_windows_do_not_reopen_the_archive_path() {
    let source = b"\xff\0\x80".repeat(4_101);
    let f = Fixture::new(&[entry(b"source.bin", &source)], true);
    let other = Fixture::new(&[entry(b"source.bin", b"different")], true);
    let mut saved = f.open(89181);
    let first = json(&saved.search_raw_page(1, b"\xff\0\x80", MAX_SAVED_HITS, false, 0, || false).unwrap());
    assert_eq!(first.get("retained_hits").number(), 4096);
    assert_eq!(first.get("matches_seen").number(), 4097);
    assert_eq!(first.get("next_match_offset").number(), 4096);
    let before = reads(&mut saved); saved.results(1, 4095, 1, || false).unwrap();
    assert_eq!(reads(&mut saved), before);
    fs::rename(&f.path, f.root.join("retained.fcbs")).unwrap(); fs::write(&f.path, &other.bytes).unwrap();
    let last = json(&saved.search_raw_page(2, b"\xff\0\x80", 5, true, 4096, || false).unwrap());
    assert_eq!(last.get("archive_digest"), first.get("archive_digest"));
    assert_eq!(last.get("matches_seen").number(), 4101);
    assert_eq!(rows(&last), [(0, 12288, 12291), (0, 12291, 12294), (0, 12294, 12297),
        (0, 12297, 12300), (0, 12300, 12303)]);
    let accepted = saved.results(2, 0, 5, || false).unwrap();
    let oversized = vec![0; MAX_SAVED_NEEDLE_BYTES + 1];
    for (generation, needle, maximum, count) in [(3, b"".as_slice(), 1, true),
        (4, oversized.as_slice(), 1, true), (5, b"x".as_slice(), MAX_SAVED_HITS + 1, true),
        (6, b"x".as_slice(), 0, false)] {
        assert_eq!(saved.search_raw_page(generation, needle, maximum, count, 0, || false).err(),
            Some(SavedRepositoryError::InvalidLimits));
        assert_eq!(saved.results(2, 0, 5, || false).unwrap().as_str(), accepted.as_str());
    }
    let maximum_needle = vec![0xff; MAX_SAVED_NEEDLE_BYTES];
    let absent = json(&saved.search_raw_page(7, &maximum_needle, 0, true, 0, || false).unwrap());
    raw_policy(&absent, &maximum_needle, false); assert_eq!(absent.get("matches_seen").number(), 0);
}
