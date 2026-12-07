#![forbid(unsafe_code)]
#![cfg(feature = "snapshot")]

//! UTF-16 coverage is a necessary-condition certificate over ORIGINAL bytes.
//! Compare saved layouts with the production streaming decoder, including its
//! error/completeness behavior, original offsets and bounded read boundaries.

use std::io::Cursor;
use fcb::{ArenaOwnerId, ByteLength, FileId, SourceRevision};
use fcb::search::{IndexLimits, QueryGeneration, ResourceAllocationId, ResourceBudget,
    StreamingNeedle, StreamReadStep};
use fcb::search::snapshot::{SnapshotBytes, SnapshotData, SnapshotEntry, SnapshotLimits};
use fcb::search::snapshot_index::{IndexDecision, PostingStep, SnapshotIndex, SnapshotIndexError, SnapshotPostings};
use fcb::search::snapshot_index::paged::PagedPostings;
use fcb::search::paged_snapshot::{IndexedNeedle, PagedQuery, PagedQueryOptions,
    PagedQueryState, PagedQueryStats, PagedReport, PagedSnapshot};
use fcb_store::Sha256;

fn owner() -> ArenaOwnerId { ArenaOwnerId::new(4531).unwrap() }
fn id(n: u64) -> ResourceAllocationId { ResourceAllocationId::new(n).unwrap() }
fn budget() -> ResourceBudget { ResourceBudget::new(owner(), ByteLength::new(128 * 1024 * 1024)).unwrap() }
fn entry<'a>(path: &'a [u8], bytes: &'a [u8]) -> SnapshotEntry<'a> {
    SnapshotEntry { path, observed_bytes: bytes.len() as u64, data: SnapshotData::Captured(bytes) }
}
fn archive(entries: &[SnapshotEntry<'_>], budget: &ResourceBudget) -> PagedSnapshot<Cursor<Vec<u8>>> {
    let bytes = SnapshotBytes::encode(owner(), true, "utf16-index-tests", entries,
        SnapshotLimits::default(), budget, id(90), || false).unwrap();
    PagedSnapshot::open(Cursor::new(bytes.bytes().to_vec()), owner(), SnapshotLimits::default(),
        budget, id(1), || false).unwrap()
}
fn utf16(text: &str, big: bool) -> Vec<u8> {
    let mut bytes = if big { vec![0xfe, 0xff] } else { vec![0xff, 0xfe] };
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&if big { unit.to_be_bytes() } else { unit.to_le_bytes() });
    }
    bytes
}
fn build(source: &mut PagedSnapshot<Cursor<Vec<u8>>>, limits: IndexLimits, b: &ResourceBudget) -> SnapshotIndex {
    SnapshotIndex::build(source, limits, b, [id(2), id(3), id(4), id(5)], || false).unwrap()
}
#[derive(Debug, Eq, PartialEq)]
struct Signature {
    hits: Vec<(usize, u64, u64)>, seen: u64, matching_files: usize,
    complete: bool, truncated: bool, unsupported: usize, unavailable: usize,
    skipped: u64, next: Option<u64>,
}
fn signature(report: &PagedReport) -> Signature {
    Signature { hits: report.hits().iter().map(|hit| (hit.ordinal(),
        hit.original_range().start().get(), hit.original_range().end().get())).collect(),
        seen: report.matches_seen(), matching_files: report.matching_files(),
        complete: report.is_complete(), truncated: report.truncated(),
        unsupported: report.stats().unsupported_files, unavailable: report.unavailable_files(),
        skipped: report.skipped_matches(), next: report.next_match_offset() }
}
enum Route<'a> { Direct, Segments(&'a SnapshotIndex), Postings(&'a SnapshotPostings),
    Paged(&'a mut PagedPostings<Cursor<Vec<u8>>>) }
// text=None selects ORIGINAL bytes; text=Some(case_sensitive) selects the
// existing decoded-text matcher, without changing its normalization contract.
fn run(source: &mut PagedSnapshot<Cursor<Vec<u8>>>, route: Route<'_>, needle: &[u8],
    text: Option<bool>, limit: usize, skip: u64, count: bool, b: &ResourceBudget)
    -> (Signature, PagedQueryStats, u64) {
    let indexed = match text {
        Some(case) => IndexedNeedle::text_matching(owner(), std::str::from_utf8(needle).unwrap(), case, b, id(30)),
        None => IndexedNeedle::raw(owner(), needle, b, id(30)),
    }.unwrap();
    let plain = match text {
        Some(case) => StreamingNeedle::text_matching(owner(), std::str::from_utf8(needle).unwrap(), case, b, id(31)),
        None => StreamingNeedle::raw(owner(), needle, b, id(31)),
    }.unwrap();
    let generation = QueryGeneration::new(owner(), 1).unwrap();
    let options = PagedQueryOptions { generation, first_file: FileId::new(owner(), 10).unwrap(),
        first_revision: SourceRevision::new(owner(), 100).unwrap(), max_matches: limit };
    let ids = [id(32), id(33), id(34)];
    let before = source.load_stats().bytes_read;
    let mut query = match route {
        Route::Direct => PagedQuery::new_page(source, &plain, options, skip, count, b, ids),
        Route::Segments(index) => PagedQuery::new_indexed_page(source, &indexed, index, options, skip, count, b, ids),
        Route::Postings(index) => PagedQuery::new_postings_page(source, &indexed, index, options, skip, count, b, ids),
        Route::Paged(index) => PagedQuery::new_paged_page(source, &indexed, index, options, skip, count, b, ids),
    }.unwrap();
    for _ in 0..100_000 {
        if query.state() != PagedQueryState::Pending { break; }
        let visited = query.stats().posting_entries_visited;
        query.step(StreamReadStep { max_bytes: 7, max_calls: 4, max_hits: 2 },
            generation, b, || false).unwrap();
        assert!(query.stats().last_step_scanned_bytes <= 7);
        assert!(query.stats().posting_entries_visited - visited <= 1);
    }
    let report = query.finish().unwrap();
    (signature(&report), report.stats(), source.load_stats().bytes_read - before)
}

#[test]
fn saved_roundtrips_preserve_exact_raw_and_case_insensitive_results_across_encodings() {
    let text = "café😀 needle needle İ";
    let little = utf16(text, false); let big = utf16(text, true);
    let scalar = utf16("界", false);
    let entries = [entry(b"a", text.as_bytes()), entry(b"b", &little), entry(b"c", &big),
        entry(b"d", &scalar), entry(b"e", b""), entry(b"f", &[0xff, 0xfe, 0x00, 0xd8, 0x61, 0x00]),
        entry(b"g", &[0xfe, 0xff, 0x00]),
        SnapshotEntry { path: b"missing", observed_bytes: 7, data: SnapshotData::Unavailable("READ_DENIED") }];
    let b = budget(); let mut source = archive(&entries, &b);
    let built = build(&mut source, IndexLimits::default(), &b);
    let encoded = built.encode(&b, id(6), || false).unwrap(); drop(built);
    let forward = SnapshotIndex::decode_pinned(encoded.bytes(), encoded.digest(), source.directory(), &b, id(2), || false).unwrap();
    let inverted = forward.invert(&b, id(7), || false).unwrap();
    let encoded_inverse = inverted.encode(&b, id(8), || false).unwrap(); drop(inverted);
    assert_eq!(encoded_inverse.bytes()[125], 5); assert_eq!(encoded_inverse.bytes()[174], 6);
    let inverse = SnapshotPostings::decode_pinned(encoded_inverse.bytes(), encoded_inverse.digest(),
        source.directory(), &b, id(7), || false).unwrap();
    let encoded_pages = inverse.encode_paged(&b, id(9), || false).unwrap();
    let mut paged = PagedPostings::open_pinned(Cursor::new(encoded_pages.bytes().to_vec()), encoded_pages.digest(),
        source.directory(), 1, &b, id(10), || false).unwrap();
    assert_eq!(forward.text_decision(1, Some("needle")), IndexDecision::Verify);
    assert_eq!(forward.text_decision(2, Some("absent")), IndexDecision::Excluded);
    assert_eq!(forward.text_decision(3, Some("界")), IndexDecision::Fallback);
    for ordinal in [5, 6] { assert_eq!(forward.text_decision(ordinal, Some("absent")), IndexDecision::Fallback); }
    for needle in ["needle", "café😀", "😀", "界", "i\u{307}", "a", "ab", "absent"] {
        for case in [true, false] {
            for (limit, skip, count) in [(32, 0, true), (1, 1, true), (0, 0, true), (1, 1, false)] {
                let expected = run(&mut source, Route::Direct, needle.as_bytes(), Some(case), limit, skip, count, &b).0;
                for route in [Route::Segments(&forward), Route::Postings(&inverse), Route::Paged(&mut paged)] {
                    assert_eq!(run(&mut source, route, needle.as_bytes(), Some(case), limit, skip, count, &b).0,
                        expected, "needle={needle:?}, case={case}, limit={limit}, skip={skip}, count={count}");
                }
            }
        }
    }
    for needle in [b"needle".as_slice(), &[b'n', 0, b'e'], &[0xff, 0xfe, 0x00], &[0x3d, 0xd8, 0x00, 0xde]] {
        let expected = run(&mut source, Route::Direct, needle, None, 32, 0, true, &b).0;
        for route in [Route::Segments(&forward), Route::Postings(&inverse), Route::Paged(&mut paged)] {
            assert_eq!(run(&mut source, route, needle, None, 32, 0, true, &b).0, expected);
        }
    }
    // The FCBO-to-FCBI refresh bridge must retain the same UTF-16 certificate.
    let converted = SnapshotIndex::decode_pinned(encoded_inverse.bytes(), encoded_inverse.digest(),
        source.directory(), &b, id(11), || false).unwrap();
    assert_eq!(converted.text_decision(1, Some("needle")), IndexDecision::Verify);
    assert_eq!(converted.text_decision(2, Some("absent")), IndexDecision::Excluded);
}

#[test]
fn utf16_necessary_grams_eliminate_source_work_in_all_saved_layouts() {
    let names: Vec<_> = (0..256).map(|i| format!("file-{i:03}")).collect();
    let contents: Vec<_> = (0..256).map(|i| utf16(
        if i >= 254 { "needle 😀 needle" } else { "unrelated source payload" }, i % 2 == 1)).collect();
    let entries: Vec<_> = names.iter().zip(&contents).map(|(name, bytes)| entry(name.as_bytes(), bytes)).collect();
    let b = budget(); let mut source = archive(&entries, &b);
    let forward = build(&mut source, IndexLimits::default(), &b);
    let inverse = forward.invert(&b, id(6), || false).unwrap();
    let encoded = inverse.encode_paged(&b, id(7), || false).unwrap();
    let mut paged = PagedPostings::open_pinned(Cursor::new(encoded.bytes().to_vec()), encoded.digest(),
        source.directory(), 1, &b, id(8), || false).unwrap();
    let (expected, _, direct_bytes) = run(&mut source, Route::Direct, b"needle", Some(true), 32, 0, true, &b);
    assert_eq!(expected.seen, 4);
    for route in [Route::Segments(&forward), Route::Postings(&inverse), Route::Paged(&mut paged)] {
        let (actual, stats, bytes) = run(&mut source, route, b"needle", Some(true), 32, 0, true, &b);
        assert_eq!(actual, expected);
        assert_eq!(bytes, (contents[254].len() + contents[255].len()) as u64);
        assert!(bytes < direct_bytes);
        assert_eq!(stats.files_searched, 2); assert_eq!(stats.index_candidates, 2);
        assert_eq!(stats.index_eliminated_files, 254); assert_eq!(stats.index_fallback_files, 0);
        if stats.posting_list_lookups > 0 { assert_eq!(stats.members_visited, 2); assert!(stats.posting_cursor_complete); }
    }
}

#[test]
fn surrogate_matches_cross_source_and_decoder_chunks_without_offset_changes() {
    let text = format!("{}😀needle", "x".repeat(32_766));
    let little = utf16(&text, false); let big = utf16(&text, true);
    let b = budget(); let mut source = archive(&[entry(b"a", &little), entry(b"b", &big)], &b);
    let forward = build(&mut source, IndexLimits::default(), &b);
    let inverse = forward.invert(&b, id(6), || false).unwrap();
    let encoded = inverse.encode_paged(&b, id(7), || false).unwrap();
    let mut paged = PagedPostings::open_pinned(Cursor::new(encoded.bytes().to_vec()), encoded.digest(),
        source.directory(), 1, &b, id(8), || false).unwrap();
    for (needle, case, start) in [("😀needle", true, 65_534), ("NEEDLE", false, 65_538)] {
        let expected = run(&mut source, Route::Direct, needle.as_bytes(), Some(case), 10, 0, true, &b).0;
        assert_eq!(expected.hits, [(0, start, 65_550), (1, start, 65_550)]);
        for route in [Route::Segments(&forward), Route::Postings(&inverse), Route::Paged(&mut paged)] {
            assert_eq!(run(&mut source, route, needle.as_bytes(), Some(case), 10, 0, true, &b).0, expected);
        }
    }
}

#[test]
fn every_index_quota_preserves_utf16_fallback_in_all_layouts() {
    let little = utf16("needle 😀", false); let big = utf16("needle 😀", true);
    for limits in [IndexLimits { max_source_bytes_per_file: 0, ..Default::default() },
        IndexLimits { max_source_bytes_total: 0, ..Default::default() },
        IndexLimits { max_total_grams: 0, ..Default::default() },
        IndexLimits { max_grams_per_file: 0, ..Default::default() },
        IndexLimits { max_scratch_bytes: 0, ..Default::default() }] {
        let b = budget(); let mut source = archive(&[entry(b"a", &little), entry(b"b", &big)], &b);
        let forward = build(&mut source, limits, &b);
        let inverse = forward.invert(&b, id(6), || false).unwrap();
        let encoded = inverse.encode_paged(&b, id(7), || false).unwrap();
        let mut paged = PagedPostings::open_pinned(Cursor::new(encoded.bytes().to_vec()), encoded.digest(),
            source.directory(), 1, &b, id(8), || false).unwrap();
        let expected = run(&mut source, Route::Direct, b"needle", Some(true), 10, 0, true, &b).0;
        for route in [Route::Segments(&forward), Route::Postings(&inverse), Route::Paged(&mut paged)] {
            let (actual, stats, _) = run(&mut source, route, b"needle", Some(true), 10, 0, true, &b);
            assert_eq!(actual, expected); assert_eq!(stats.index_fallback_files, 2);
            assert_eq!(stats.index_eliminated_files, 0);
        }
    }
}

// Fixture-only downgrades preserve the trusted production raw grams; re-signing
// an arbitrary untrusted artifact is never a way to acquire production trust.
fn resign(bytes: &mut [u8]) -> fcb_store::Sha256Digest {
    let end = bytes.len() - 32;
    let sum = Sha256::digest(&bytes[..end]); bytes[end..].copy_from_slice(sum.as_bytes());
    Sha256::digest(bytes)
}
#[test]
fn old_semantics_keep_utf16_unqualified_through_reopen_and_digest_reuse() {
    let bytes = utf16("needle", false);
    let b = budget(); let mut source = archive(&[entry(b"a", &bytes)], &b);
    let fresh = build(&mut source, IndexLimits::default(), &b);
    let segment = fresh.encode(&b, id(6), || false).unwrap();
    let inverse = fresh.invert(&b, id(7), || false).unwrap();
    let global = inverse.encode(&b, id(8), || false).unwrap();
    let pages = inverse.encode_paged(&b, id(9), || false).unwrap();
    assert_eq!(&segment.bytes()[56..60], &3u32.to_le_bytes()); assert_eq!(segment.bytes()[76], 5);
    assert_eq!(global.bytes()[76], 5); assert_eq!(pages.bytes()[120], 5);
    for version in [1u32, 2] {
        for encoded in [segment.bytes(), global.bytes()] {
            let mut legacy = encoded.to_vec(); legacy[56..60].copy_from_slice(&version.to_le_bytes());
            // New certificates are illegal under legacy interpretation.
            let pin = resign(&mut legacy);
            assert!(matches!(SnapshotIndex::decode_pinned(&legacy, pin, source.directory(), &b, id(20), || false),
                Err(SnapshotIndexError::Format)));
            legacy[76] = 3; let pin = resign(&mut legacy);
            let old = SnapshotIndex::decode_pinned(&legacy, pin, source.directory(), &b, id(20), || false).unwrap();
            assert_eq!(old.text_decision(0, Some("absent")), IndexDecision::Fallback);
            assert_eq!(old.text_decision_matching(0, Some("absent"), false), IndexDecision::Fallback);
            assert_eq!(old.raw_decision(0, &[b'n', 0, b'e']), IndexDecision::Verify);
            let expected = run(&mut source, Route::Direct, b"NEEDLE", Some(false), 10, 0, true, &b).0;
            let (actual, stats, _) = run(&mut source, Route::Segments(&old), b"NEEDLE", Some(false), 10, 0, true, &b);
            assert_eq!(actual, expected); assert_eq!(stats.index_fallback_files, 1);
            if SnapshotPostings::is_encoded(&legacy) {
                let global = SnapshotPostings::decode_pinned(&legacy, pin, source.directory(), &b, id(26), || false).unwrap();
                let (actual, stats, _) = run(&mut source, Route::Postings(&global), b"NEEDLE", Some(false), 10, 0, true, &b);
                assert_eq!(actual, expected); assert_eq!(stats.index_fallback_files, 1);
            }
            let before = source.load_stats().bytes_read;
            let refreshed = old.refresh(&mut source,
                IndexLimits { max_source_bytes_total: 0, max_scratch_bytes: 0, ..Default::default() },
                &b, [id(21), id(22), id(23), id(24), id(25)], || false).unwrap();
            assert_eq!(refreshed.stats().reused_files, 1); assert_eq!(source.load_stats().bytes_read, before);
            assert_eq!(refreshed.index().text_decision(0, Some("absent")), IndexDecision::Fallback);
            assert_eq!(refreshed.index().text_decision_matching(0, Some("absent"), false), IndexDecision::Fallback);
        }
        let mut legacy = pages.bytes().to_vec(); legacy[88..92].copy_from_slice(&version.to_le_bytes());
        let end = 32 + pages.manifest_bytes();
        let pin = resign(&mut legacy[32..end]);
        assert!(PagedPostings::open_pinned(Cursor::new(legacy.clone()), pin, source.directory(),
            1, &b, id(20), || false).is_err());
        legacy[120] = 3; let pin = resign(&mut legacy[32..end]);
        let mut old = PagedPostings::open_pinned(Cursor::new(legacy), pin, source.directory(),
            1, &b, id(20), || false).unwrap();
        for case in [true, false] {
            let mut cursor = old.text_candidates_matching("absent", case); let mut found = Vec::new();
            for _ in 0..1000 { match cursor.step(|| false).unwrap() {
                PostingStep::Candidate { ordinal, decision } => found.push((ordinal, decision)),
                PostingStep::Finished => break, PostingStep::Pending => {},
            } }
            assert!(cursor.is_finished()); assert_eq!(found, [(0, IndexDecision::Fallback)]);
            assert_eq!(cursor.excluded_files(), Some(0));
        }
        let expected = run(&mut source, Route::Direct, b"NEEDLE", Some(false), 10, 0, true, &b).0;
        let (actual, stats, _) = run(&mut source, Route::Paged(&mut old), b"NEEDLE", Some(false), 10, 0, true, &b);
        assert_eq!(actual, expected); assert_eq!(stats.index_fallback_files, 1);
    }
}
