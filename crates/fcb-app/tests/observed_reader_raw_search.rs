#![forbid(unsafe_code)]
#![cfg(unix)]

//! Raw Find keeps byte witnesses separate from Unicode projections. Fixtures
//! and direct byte-window comparisons supply independent occurrence oracles.
//! Execution belongs to the repository's strict-RCH verification lane.
mod support;

use std::{fs::{self, OpenOptions}, os::unix::fs::FileExt, path::PathBuf,
    sync::atomic::{AtomicU64, Ordering}, time::{SystemTime, UNIX_EPOCH}};
use fcb::{ArenaOwnerId, ByteOffset, ByteRange, store::Sha256};
use fcb_app::{EXIT_OK, EXIT_PARTIAL, host::{HostResponse, observed_reader::{
    ObservedReaderEncoding, ObservedReaderError, ObservedReaderSearchKind, ObservedReaderSession,
    MAX_OBSERVED_READER_RAW_NEEDLE_BYTES}}};
use support::{Json, parse};

struct Fixture(PathBuf);
impl Fixture {
    fn new(bytes: &[u8]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("fcb-observed-raw-search-{}-{now}-{}",
            std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&root).unwrap();
        fs::write(root.join("source"), bytes).unwrap();
        Self(root)
    }
    fn file(&self) -> fs::File {
        OpenOptions::new().read(true).write(true).open(self.0.join("source")).unwrap()
    }
    fn reader(&self) -> ObservedReaderSession {
        static NEXT: AtomicU64 = AtomicU64::new(98_300);
        ObservedReaderSession::open(ArenaOwnerId::new(NEXT.fetch_add(1, Ordering::Relaxed)).unwrap(),
            &self.0, b"source", || false).unwrap()
    }
}
impl Drop for Fixture { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }
fn json(response: &HostResponse) -> Json { parse(response.as_str().as_bytes()).unwrap() }
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }
fn bounds(value: &Json) -> (u64, u64) { (value.get("start").number(), value.get("end").number()) }
fn ids(info: &Json) -> Vec<u64> { info.get("retained_observations").array().iter().map(Json::number).collect() }
fn ranges(report: &Json) -> Vec<(u64, u64)> {
    report.get("hits").array().iter().map(|hit| bounds(hit.get("original_range"))).collect()
}
fn expected(bytes: &[u8], needle: &[u8]) -> Vec<(u64, u64)> {
    bytes.windows(needle.len()).enumerate().filter(|(_, bytes)| *bytes == needle)
        .map(|(start, _)| (start as u64, (start + needle.len()) as u64)).collect()
}
fn modes(value: &Json) {
    for key in ["mode", "requested_mode", "realized_mode"] {
        assert_eq!(value.get(key).text(), "raw-bytes");
    }
    assert!(value.get("case_sensitive").flag());
}
fn report(value: &Json, needle: &[u8], encoding: ObservedReaderEncoding) {
    modes(value);
    assert_eq!(value.get("literal_text"), &Json::Null);
    assert_eq!(value.get("needle"), &Json::Null);
    assert_eq!(value.get("needle_hex").text(), hex(needle));
    assert_eq!(value.get("encoding").text(), encoding.code());
    assert_eq!(value.get("encoding_basis").text(), "display-only-for-raw-search");
    assert_eq!(value.get("unsupported_at"), &Json::Null);
}
fn witness(value: &Json, needle: &[u8]) {
    modes(value);
    assert_eq!(value.get("text"), &Json::Null);
    assert_eq!(value.get("original_hex").text(), hex(needle));
    assert_eq!(value.get("witness_sha256").text(), Sha256::digest(needle).to_hex());
    assert_eq!(value.get("additional_source_bytes_read").number(), 0);
    let context = value.get("context");
    for key in ["text", "text_original_range", "match_decoded_range", "text_has_replacements"] {
        assert_eq!(context.get(key), &Json::Null);
    }
    assert_eq!(context.get("text_unavailable_reason").text(), "raw-bytes");
}
fn byte_page(value: &Json, bytes: &[u8]) {
    assert_eq!(value.get("text_kind").text(), "original-bytes");
    assert_eq!(value.get("text"), &Json::Null);
    assert_eq!(value.get("has_replacements"), &Json::Null);
    assert_eq!(value.get("first_physical_line"), &Json::Null);
    assert_eq!(value.get("text_unavailable_reason").text(), "raw-bytes");
    assert!(!value.get("boundaries_adjusted").flag());
    let window = value.get("byte_window");
    assert_eq!(value.get("visible_range"), window.get("original_range"));
    assert_eq!(value.get("original_hex"), window.get("original_hex"));
    assert_eq!(value.get("next_offset"), window.get("next_offset"));
    let (start, end) = bounds(value.get("visible_range"));
    assert_eq!(value.get("original_hex").text(), hex(&bytes[start as usize..end as usize]));
    let hit = value.get("find_hit");
    modes(hit);
    assert_eq!(hit.get("decoded_utf8_range"), &Json::Null);
    assert!(hit.get("witness_verified").flag());
    assert!(!hit.get("token_boundaries_verified").flag());
    let (hit_start, hit_end) = bounds(hit.get("original_range"));
    assert!(start <= hit_start && hit_end <= end);
}
fn find(reader: &mut ObservedReaderSession, generation: u64, needle: &[u8],
    encoding: ObservedReaderEncoding, count: bool, start_after: u64, rows: usize, bytes: u64) -> HostResponse {
    reader.find_bytes_page(generation, needle, encoding, count, start_after, rows, bytes, || false).unwrap()
}

#[test]
fn binary_queries_match_boms_nul_malformed_utf8_and_partial_scalars_in_every_display_encoding() {
    let bytes = b"\xef\xbb\xbf\x00\xff\xf0\x9f\x98\x80\xed\xa0\x80\x00\xff";
    for encoding in [ObservedReaderEncoding::Utf8, ObservedReaderEncoding::Utf16Le, ObservedReaderEncoding::Utf16Be] {
        let fixture = Fixture::new(bytes);
        let mut reader = fixture.reader();
        for (index, needle) in [b"\xef\xbb\xbf".as_slice(), b"\xbb", b"\x00", b"\xff",
            b"\x9f\x98", b"\xed\xa0\x80"].into_iter().enumerate() {
            let generation = index as u64 + 1;
            let response = find(&mut reader, generation, needle, encoding, true, 0, 8, 64);
            assert_eq!(response.exit_code(), EXIT_OK);
            let found = json(&response);
            report(&found, needle, encoding);
            assert!(found.get("search_complete").flag());
            let oracle = expected(bytes, needle);
            assert_eq!(ranges(&found), oracle);
            assert_eq!(found.get("matches_seen").number(), oracle.len() as u64);
            let selected = json(&reader.search_hit(generation, 0, || false).unwrap());
            witness(&selected, needle);
            let page = json(&reader.open_search_excerpt(generation, 0, || false).unwrap());
            byte_page(&page, bytes);
            let copied = json(&reader.copy_range(page.get("observation").number(),
                oracle[0].0, oracle[0].1, || false).unwrap());
            assert_eq!(copied.get("original_hex").text(), hex(needle));
            assert_eq!(copied.get("additional_source_bytes_read").number(), 0);
        }
    }
}

#[test]
fn odd_utf16_offsets_and_part_of_a_surrogate_pair_remain_original_byte_hits() {
    for (encoding, little) in [(ObservedReaderEncoding::Utf16Le, true), (ObservedReaderEncoding::Utf16Be, false)] {
        let bytes: Vec<u8> = "\u{feff}A😀B😀".encode_utf16()
            .flat_map(|unit| if little { unit.to_le_bytes() } else { unit.to_be_bytes() }).collect();
        let needle = &bytes[5..8];
        let fixture = Fixture::new(&bytes);
        let mut reader = fixture.reader();
        let found = json(&find(&mut reader, 1, needle, encoding, true, 0, 8, 64));
        assert_eq!(ranges(&found), expected(&bytes, needle));
        assert_eq!(ranges(&found)[0], (5, 8));
        let page = json(&reader.observe_hit(1, 0, 0, 4, || false).unwrap());
        byte_page(&page, &bytes);
        assert_eq!(bounds(page.get("find_hit").get("original_range")), (5, 8));
        assert_eq!(bounds(page.get("visible_range")), (5, 9));
        let observation = page.get("observation").number();
        assert_eq!(reader.resolve_selection(observation, 0, 1, || false).err(),
            Some(ObservedReaderError::InvalidRange));
        let selected = ByteRange::new(ByteOffset::new(5), ByteOffset::new(8)).unwrap();
        assert_eq!(reader.retained_selection(observation, selected, || false).err(),
            Some(ObservedReaderError::InvalidRange));
    }
}

#[test]
fn raw_find_crosses_input_chunks_and_the_complete_reader_limit_with_bounded_retention() {
    let fixture = Fixture::new(b"");
    let file = fixture.file();
    let needle = b"\xff\x00\xff";
    let across_chunk = 16 * 1024 - 1;
    let far = 32 * 1024 * 1024 + 17;
    let length = far + 512;
    file.set_len(length).unwrap();
    for offset in [across_chunk, far] { assert_eq!(file.write_at(needle, offset).unwrap(), needle.len()); }
    let mut reader = fixture.reader();
    assert_eq!(json(&reader.info(|| false).unwrap()).get("payload_bytes_read").number(), 0);
    let found = json(&find(&mut reader, 1, needle, ObservedReaderEncoding::Utf16Be, true, 0, 8, length));
    assert!(found.get("search_complete").flag());
    assert_eq!(ranges(&found), [(across_chunk, across_chunk + 3), (far, far + 3)]);
    assert_eq!(found.get("payload_bytes_read").number(), length);
    assert_eq!(found.get("scanned_input_bytes").number(), length);
    assert_eq!(found.get("retained_witness_bytes").number(), 3);
    assert!(found.get("retained_context_bytes").number() <= 2 * (3 + 320));
    let info = json(&reader.info(|| false).unwrap());
    assert!(ids(&info).is_empty(), "Find does not capture the complete file or publish a reader page");
    assert_eq!(info.get("retained_payload_bytes").number(), 0);
    let selected = json(&reader.search_hit(1, 1, || false).unwrap());
    witness(&selected, needle);
    assert_eq!(bounds(selected.get("original_range")), (far, far + 3));
    let page = json(&reader.observe_hit(1, 1, 0, 4, || false).unwrap());
    assert_eq!(bounds(page.get("visible_range")), (far, far + 4));
    assert_eq!(page.get("original_hex").text(), "ff00ff00");
    assert!(page.get("additional_source_bytes_read").number() <= 20);
}

#[test]
fn overlapping_counts_pages_and_zero_row_probes_keep_raw_needle_and_observation_identity() {
    let bytes = b"\xff\0\0\0\0\xff";
    let fixture = Fixture::new(bytes);
    let mut reader = fixture.reader();
    let encoding = ObservedReaderEncoding::Utf8;
    let first_response = find(&mut reader, 1, b"\0\0", encoding, true, 0, 1, 64);
    assert_eq!(first_response.exit_code(), EXIT_PARTIAL, "omitted rows remain explicit even after a complete count");
    let first = json(&first_response);
    report(&first, b"\0\0", encoding);
    assert_eq!(first.get("matches_seen").number(), 3);
    assert!(first.get("search_complete").flag());
    assert!(first.get("page_has_more_matches").flag());
    assert_eq!(ranges(&first), [(1, 3)]);
    let second = json(&find(&mut reader, 2, b"\0\0", encoding, true, 1, 1, 64));
    assert_ne!(second.get("search_observation"), first.get("search_observation"));
    assert_eq!(ranges(&second), [(2, 4)]);
    assert_eq!(second.get("hits").array()[0].get("occurrence_id").number(), 2);
    assert_eq!(second.get("hits").array()[0].get("hit_index").number(), 0);
    assert_eq!(reader.search_hit(1, 0, || false).err(), Some(ObservedReaderError::StaleQuery));

    let limited = json(&find(&mut reader, 3, b"\0\0", encoding, false, 0, 1, 64));
    assert_eq!(limited.get("state").text(), "match-limit");
    assert_eq!(limited.get("matches_seen").number(), 2);
    assert!(!limited.get("search_complete").flag());
    let counted = json(&find(&mut reader, 4, b"\0\0", encoding, true, 0, 0, 64));
    assert_eq!(counted.get("matches_seen").number(), 3);
    assert_eq!(counted.get("retained_hits").number(), 0);
    assert!(counted.get("search_complete").flag());
    assert_eq!(counted.get("literal_original_hex"), &Json::Null);
    assert_eq!(counted.get("literal_sha256"), &Json::Null);
    report(&counted, b"\0\0", encoding);
    let absent = json(&find(&mut reader, 5, b"\xde\xad", encoding, false, 0, 0, 64));
    report(&absent, b"\xde\xad", encoding);
    assert!(absent.get("search_complete").flag());
    assert_eq!(absent.get("matches_seen").number(), 0);
    let unscanned = json(&find(&mut reader, 6, b"\xff", encoding, true, 0, 8, 0));
    report(&unscanned, b"\xff", encoding);
    assert_eq!(unscanned.get("state").text(), "byte-limit");
    assert_eq!(unscanned.get("scanned_input_bytes").number(), 0);
}

#[test]
fn byte_limited_excerpt_opens_without_decoder_context_and_survives_query_and_path_replacement() {
    let bytes = b"prefix\x00\xff\xc3suffix";
    let needle = &bytes[6..9];
    let fixture = Fixture::new(bytes);
    let mut reader = fixture.reader();
    let found = json(&find(&mut reader, 1, needle, ObservedReaderEncoding::Utf16Le, true, 0, 8, 9));
    assert_eq!(found.get("state").text(), "byte-limit");
    assert!(!found.get("search_complete").flag());
    let before = json(&reader.info(|| false).unwrap());
    let selected = json(&reader.search_hit(1, 0, || false).unwrap());
    witness(&selected, needle);
    assert!(!selected.get("context").get("complete").flag());
    assert_eq!(bounds(selected.get("context").get("original_range")), (0, 9));
    fs::rename(fixture.0.join("source"), fixture.0.join("previous")).unwrap();
    fs::write(fixture.0.join("source"), b"unrelated current pathname").unwrap();
    let excerpt = json(&reader.open_search_excerpt(1, 0, || false).unwrap());
    byte_page(&excerpt, bytes);
    assert_eq!(bounds(excerpt.get("visible_range")), (0, 9));
    assert_eq!(excerpt.get("byte_window").get("next_offset").number(), 9);
    assert_eq!(excerpt.get("additional_source_bytes_read").number(), 0);
    assert_eq!(excerpt.get("find_hit").get("verification").text(), "retained-original-search-bytes");
    let after = json(&reader.info(|| false).unwrap());
    assert_eq!(after.get("payload_bytes_read"), before.get("payload_bytes_read"));
    assert_eq!(after.get("read_calls"), before.get("read_calls"));

    find(&mut reader, 2, b"suffix", ObservedReaderEncoding::Utf8, true, 0, 8, 64);
    let observation = excerpt.get("observation").number();
    let replay = json(&reader.retained_window(observation, || false).unwrap());
    for field in ["byte_window", "find_hit", "retained_search_context", "extent_sha256", "text_kind"] {
        assert_eq!(replay.get(field), excerpt.get(field));
    }
    let copied = json(&reader.copy_range(observation, 6, 9, || false).unwrap());
    assert_eq!(copied.get("original_hex").text(), hex(needle));
    assert_eq!(copied.get("additional_source_bytes_read").number(), 0);
}

#[test]
fn fresh_raw_context_rejects_changed_witness_and_byte_only_pages_have_no_unicode_selection_space() {
    let bytes = b"prefixneedleafter";
    let fixture = Fixture::new(bytes);
    let file = fixture.file();
    let mut reader = fixture.reader();
    find(&mut reader, 1, b"needle", ObservedReaderEncoding::Utf8, true, 0, 8, 64);
    let first = json(&reader.observe_hit(1, 0, 0, 8, || false).unwrap());
    byte_page(&first, bytes);
    let observation = first.get("observation").number();
    assert_eq!(reader.resolve_selection(observation, 0, 3, || false).err(), Some(ObservedReaderError::InvalidRange));
    let range = ByteRange::new(ByteOffset::new(6), ByteOffset::new(9)).unwrap();
    assert_eq!(reader.retained_selection(observation, range, || false).err(), Some(ObservedReaderError::InvalidRange));
    assert_eq!(file.write_at(b"NEEDLE", 6).unwrap(), 6);
    assert_eq!(reader.observe_hit(1, 0, 0, 8, || false).err(), Some(ObservedReaderError::SearchHitChanged));
    let info = json(&reader.info(|| false).unwrap());
    assert_eq!(ids(&info), [observation]);
    witness(&json(&reader.search_hit(1, 0, || false).unwrap()), b"needle");
    let replay = json(&reader.retained_window(observation, || false).unwrap());
    assert_eq!(replay.get("byte_window"), first.get("byte_window"));

    // A new ordinary text page remains decodable after the raw query.
    let text = json(&reader.read_window(6, 8, ObservedReaderEncoding::Utf8, || false).unwrap());
    assert_eq!(text.get("text_kind").text(), "logical-observed-text-not-shaped");
    assert!(text.get("text").text().starts_with("NEEDLE"));
    assert!(reader.resolve_selection(text.get("observation").number(), 0, 3, || false).is_ok());
}

#[test]
fn raw_pattern_limits_are_independent_of_text_and_invalid_attempts_preserve_accepted_find() {
    assert_eq!(MAX_OBSERVED_READER_RAW_NEEDLE_BYTES, 1024);
    let needle = vec![0xff; MAX_OBSERVED_READER_RAW_NEEDLE_BYTES];
    let bytes = vec![0xff; MAX_OBSERVED_READER_RAW_NEEDLE_BYTES + 1];
    let fixture = Fixture::new(&bytes);
    let mut reader = fixture.reader();
    let found = json(&find(&mut reader, 1, &needle, ObservedReaderEncoding::Utf8, true, 0, 8, 2048));
    assert_eq!(ranges(&found), [(0, 1024), (1, 1025)]);
    let before = json(&reader.info(|| false).unwrap());
    for (generation, invalid) in [(2, b"".as_slice()), (3, bytes.as_slice())] {
        assert_eq!(reader.find_bytes_page(generation, invalid, ObservedReaderEncoding::Utf8,
            true, 0, 8, 2048, || false).err(), Some(ObservedReaderError::InvalidLimits));
    }
    assert_eq!(reader.find_page(4, "ff", ObservedReaderEncoding::Utf8, ObservedReaderSearchKind::RawBytes,
        true, true, 0, 8, 2048, || false).err(), Some(ObservedReaderError::InvalidLimits),
        "the text API cannot reinterpret a string as a binary needle");
    assert_eq!(json(&reader.info(|| false).unwrap()), before);
    witness(&json(&reader.search_hit(1, 0, || false).unwrap()), &needle);
}

#[test]
fn cancellation_at_final_search_or_excerpt_delivery_keeps_previous_accepted_state() {
    let bytes = b"prefix\x00\xffsuffix";
    let fixture = Fixture::new(bytes);
    let mut reader = fixture.reader();
    let mut gates = 0;
    reader.find_bytes_page(1, b"\0\xff", ObservedReaderEncoding::Utf8, true, 0, 8, 64,
        || { gates += 1; false }).unwrap();
    let before = json(&reader.info(|| false).unwrap());
    let mut polls = 0;
    assert!(reader.find_bytes_page(2, b"\0\xff", ObservedReaderEncoding::Utf8, true, 0, 8, 64,
        || { polls += 1; polls == gates }).err().unwrap().is_canceled());
    let after = json(&reader.info(|| false).unwrap());
    assert_eq!(after.get("accepted_search_generation"), before.get("accepted_search_generation"));
    assert_eq!(after.get("payload_bytes_read").number(), 2 * before.get("payload_bytes_read").number());
    witness(&json(&reader.search_hit(1, 0, || false).unwrap()), b"\0\xff");

    let mut gates = 0;
    let page = json(&reader.open_search_excerpt(1, 0, || { gates += 1; false }).unwrap());
    let before = json(&reader.info(|| false).unwrap());
    let mut polls = 0;
    assert!(reader.open_search_excerpt(1, 0, || { polls += 1; polls == gates }).err().unwrap().is_canceled());
    assert_eq!(json(&reader.info(|| false).unwrap()), before);
    let replay = json(&reader.retained_window(page.get("observation").number(), || false).unwrap());
    assert_eq!(replay.get("byte_window"), page.get("byte_window"));
}

#[test]
fn fresh_raw_hit_can_survive_a_short_context_capture_without_inventing_missing_bytes() {
    let bytes = b"prefix\x00\xffmore surrounding context";
    let fixture = Fixture::new(bytes);
    let file = fixture.file();
    let mut reader = fixture.reader();
    find(&mut reader, 1, b"\0\xff", ObservedReaderEncoding::Utf8, true, 0, 8, 64);
    let mut polls = 0;
    let page = json(&reader.observe_hit(1, 0, 6, bytes.len(), || {
        polls += 1;
        // observe_hit, capture_window and capture each poll once before the
        // positioned reader's initial stat. Its first step then polls here.
        if polls == 4 { file.set_len(10).unwrap(); }
        false
    }).unwrap());
    byte_page(&page, bytes);
    assert_eq!(page.get("consistency").text(), "short-read");
    assert_eq!(page.get("observed_length").number(), bytes.len() as u64);
    assert_eq!(page.get("final_observed_length").number(), 10);
    assert!(!page.get("requested_capture_filled").flag());
    assert_eq!(bounds(page.get("requested_visible_range")), (0, bytes.len() as u64));
    assert_eq!(bounds(page.get("visible_range")), (0, 10));
    assert_eq!(page.get("byte_window").get("next_offset").number(), 10);
    assert_eq!(bounds(page.get("find_hit").get("original_range")), (6, 8));
    let copy = json(&reader.copy_range(page.get("observation").number(), 6, 8, || false).unwrap());
    assert_eq!(copy.get("original_hex").text(), "00ff");
}
