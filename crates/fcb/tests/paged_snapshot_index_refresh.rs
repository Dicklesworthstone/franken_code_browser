#![forbid(unsafe_code)]
#![cfg(feature = "snapshot")]

use std::{cell::Cell, io::{self, Cursor, Read, Seek, SeekFrom}, rc::Rc};
use fcb::{ArenaOwnerId, ByteLength};
use fcb::search::{IndexLimits, ResourceAllocationId, ResourceBudget};
use fcb::search::snapshot::{SnapshotBytes, SnapshotData, SnapshotEntry, SnapshotLimits};
use fcb::search::snapshot_catalog::PinnedCatalog;
use fcb::search::paged_snapshot::{PagedMemberData, PagedSnapshot};
use fcb::search::snapshot_index::{IndexDecision, SnapshotIndex, SnapshotIndexError};
use fcb::search::snapshot_index::paged::{PagedPostings, PagedPostingError,
    MAX_PAGED_POSTINGS_BYTES, POSTING_PAGE_BYTES};
use fcb_store::{Sha256, Sha256Digest};

fn owner() -> ArenaOwnerId { ArenaOwnerId::new(4567).unwrap() }
fn id(n: u64) -> ResourceAllocationId { ResourceAllocationId::new(n).unwrap() }
fn budget() -> ResourceBudget { ResourceBudget::new(owner(), ByteLength::new(128 * 1024 * 1024)).unwrap() }
fn entry<'a>(path: &'a [u8], bytes: &'a [u8]) -> SnapshotEntry<'a> {
    SnapshotEntry { path, observed_bytes: bytes.len() as u64, data: SnapshotData::Captured(bytes) }
}
fn encoded(entries: &[SnapshotEntry<'_>]) -> Vec<u8> {
    SnapshotBytes::encode(owner(), true, "paged-refresh-tests", entries, SnapshotLimits::default(),
        &budget(), id(90), || false).unwrap().bytes().to_vec()
}
fn open(entries: &[SnapshotEntry<'_>], b: &ResourceBudget, allocation: u64) -> PagedSnapshot<Cursor<Vec<u8>>> {
    PagedSnapshot::open(Cursor::new(encoded(entries)), owner(), SnapshotLimits::default(),
        b, id(allocation), || false).unwrap()
}
fn build<R: Read + Seek>(source: &mut PagedSnapshot<R>, limits: IndexLimits, b: &ResourceBudget) -> SnapshotIndex {
    SnapshotIndex::build(source, limits, b, [id(2), id(3), id(4), id(5)], || false).unwrap()
}
fn utf16(text: &str, big: bool) -> Vec<u8> {
    let mut bytes = if big { vec![0xfe, 0xff] } else { vec![0xff, 0xfe] };
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&if big { unit.to_be_bytes() } else { unit.to_le_bytes() });
    }
    bytes
}
fn noise(length: usize) -> Vec<u8> {
    let mut state = 0x714821u64;
    (0..length).map(|_| { state ^= state << 13; state ^= state >> 7; state ^= state << 17; state as u8 }).collect()
}
fn body(bytes: &[u8]) -> usize { 32 + u64::from_le_bytes(bytes[8..16].try_into().unwrap()) as usize }
struct CountedPages { input: Cursor<Vec<u8>>, body: usize, payload_reads: Rc<Cell<u64>> }
impl Read for CountedPages {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let start = self.input.position() as usize;
        let n = self.input.read(out)?;
        let payload = (start + n).saturating_sub(start.max(self.body));
        self.payload_reads.set(self.payload_reads.get() + payload as u64);
        Ok(n)
    }
}
impl Seek for CountedPages {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> { self.input.seek(position) }
}
fn counted(bytes: &[u8]) -> (CountedPages, Rc<Cell<u64>>) {
    let reads = Rc::new(Cell::new(0));
    (CountedPages { input: Cursor::new(bytes.to_vec()), body: body(bytes), payload_reads: reads.clone() }, reads)
}

#[test]
fn materialization_preserves_all_coverage_and_exact_forward_wire_bytes() {
    let little = utf16("needle 😀", false); let big = utf16("needle 😀", true);
    let payload = noise(24_000);
    let entries = [entry(b"a", b"banana needle"), entry(b"b", "café needle".as_bytes()),
        entry(b"c", &little), entry(b"d", &big), entry(b"e", b"malformed\xff"),
        entry(b"f", b""), entry(b"g", &payload),
        SnapshotEntry { path: b"missing", observed_bytes: 11, data: SnapshotData::Unavailable("READ_DENIED") }];
    for limits in [IndexLimits::default(), IndexLimits { max_total_grams: 0, ..Default::default() }] {
        let b = budget(); let mut source = open(&entries, &b, 1);
        let forward = build(&mut source, limits, &b);
        let expected = forward.encode(&b, id(9), || false).unwrap();
        let inverse = forward.invert(&b, id(6), || false).unwrap();
        let encoded = inverse.encode_paged(&b, id(7), || false).unwrap();
        let payload_bytes = (encoded.bytes().len() - body(encoded.bytes())) as u64;
        let (input, reads) = counted(encoded.bytes());
        let mut paged = PagedPostings::open_pinned(input, encoded.digest(), source.directory(),
            1, &b, id(8), || false).unwrap();
        drop(source); drop(forward); drop(inverse);
        let restored = paged.materialize_segments(payload_bytes, &b, id(2), || false).unwrap();
        assert_eq!(reads.get(), payload_bytes);
        assert_eq!(paged.io_stats().page_bytes_read, payload_bytes);
        assert_eq!(restored.stats().build_source_bytes, 0);
        let actual = restored.encode(&b, id(10), || false).unwrap();
        assert_eq!(actual.bytes(), expected.bytes()); assert_eq!(actual.digest(), expected.digest());
        if limits.max_total_grams != 0 {
            assert!(paged.io_stats().page_loads > 2);
            assert_eq!(restored.text_decision(2, Some("needle")), IndexDecision::Verify);
            assert_eq!(restored.text_decision(3, Some("absent")), IndexDecision::Excluded);
            assert_eq!(restored.text_decision_matching(2, Some("NEEDLE"), false), IndexDecision::Fallback);
            assert_eq!(restored.text_decision(4, Some("absent")), IndexDecision::Fallback);
            assert_eq!(restored.raw_decision(2, &[b'n', 0, b'e']), IndexDecision::Verify);
        } else {
            assert_eq!(payload_bytes, 0);
            assert_eq!(paged.io_stats().page_loads, 0);
            assert_eq!(restored.text_decision(2, Some("needle")), IndexDecision::Fallback);
        }
    }
}

// This guard rejects actual unselected payload access independently of all
// production counters. The pinned catalog permits only archive boundaries
// and the one explicitly changed target member.
struct SourceGuard { input: Cursor<Vec<u8>>, permitted: Vec<(u64, u64)> }
impl Read for SourceGuard {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let start = self.input.position();
        let end = (start + out.len() as u64).min(self.input.get_ref().len() as u64);
        if start != end && !self.permitted.iter().any(|&(a, b)| start >= a && end <= b) {
            return Err(io::Error::other("unexpected source payload read"));
        }
        self.input.read(out)
    }
}
impl Seek for SourceGuard {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> { self.input.seek(position) }
}

#[test]
fn refresh_from_paged_prior_reads_only_changed_members_and_matches_fresh_build() {
    let b = budget(); let large = vec![b'a'; 128 * 1024];
    let mut base = open(&[entry(b"old", &large)], &b, 1);
    let forward = build(&mut base, IndexLimits::default(), &b);
    let inverse = forward.invert(&b, id(6), || false).unwrap();
    let encoded_prior = inverse.encode_paged(&b, id(7), || false).unwrap();
    let mut paged = PagedPostings::open_pinned(Cursor::new(encoded_prior.bytes()), encoded_prior.digest(),
        base.directory(), 1, &b, id(8), || false).unwrap();
    drop(forward); drop(inverse);
    let old = paged.materialize_segments(MAX_PAGED_POSTINGS_BYTES as u64, &b, id(2), || false).unwrap();
    drop(paged); drop(base);
    let entries = [entry(b"copied", &large), entry(b"edited", b"needle"), entry(b"moved", &large)];
    let full = open(&entries, &b, 10);
    let PagedMemberData::Captured { archive_offset, byte_length, .. } =
        full.directory().member(1).unwrap().data else { panic!() };
    let PagedMemberData::Captured { archive_offset: copied_offset, .. } =
        full.directory().member(0).unwrap().data else { panic!() };
    let catalog = full.directory().encode_catalog(&b, id(11), || false).unwrap();
    let pin = PinnedCatalog::decode_pinned(catalog.bytes(), catalog.digest(), owner(),
        SnapshotLimits::default(), &b, id(12), || false).unwrap();
    let wire = encoded(&entries); let length = wire.len() as u64;
    let permitted = vec![(0, 24), (length - 32, length),
        (archive_offset, archive_offset + byte_length as u64)];
    let mut negative = SourceGuard { input: Cursor::new(wire.clone()), permitted: permitted.clone() };
    negative.seek(SeekFrom::Start(copied_offset)).unwrap();
    assert!(negative.read(&mut [0; 1]).is_err(), "guard must detect a reused-source read");
    drop(full);
    let mut target = PagedSnapshot::open_pinned(SourceGuard { input: Cursor::new(wire), permitted },
        pin, || false).unwrap();
    let refreshed = old.refresh(&mut target, IndexLimits::default(), &b,
        [id(20), id(21), id(22), id(23), id(24)], || false).unwrap();
    assert_eq!(refreshed.stats().reused_files, 2);
    assert_eq!(refreshed.stats().reused_source_bytes, 256 * 1024);
    assert_eq!(refreshed.stats().rebuilt_files, 1);
    assert_eq!(target.load_stats().bytes_read, 6); assert_eq!(target.load_stats().loaded_members, 1);
    let actual = refreshed.index().encode(&b, id(26), || false).unwrap();
    drop(old);
    let mut independent = open(&entries, &b, 30);
    let fresh = build(&mut independent, IndexLimits::default(), &b);
    let expected = fresh.encode(&b, id(27), || false).unwrap();
    assert_eq!(actual.bytes(), expected.bytes()); assert_eq!(actual.digest(), expected.digest());
}

#[test]
fn work_and_memory_admission_precede_page_io_even_when_payload_is_cached() {
    let b = budget(); let mut source = open(&[entry(b"a", b"banana needle")], &b, 1);
    let forward = build(&mut source, IndexLimits::default(), &b);
    let inverse = forward.invert(&b, id(6), || false).unwrap();
    let encoded = inverse.encode_paged(&b, id(7), || false).unwrap();
    let payload = (encoded.bytes().len() - body(encoded.bytes())) as u64;
    let (input, reads) = counted(encoded.bytes());
    let mut paged = PagedPostings::open_pinned(input, encoded.digest(), source.directory(),
        1, &b, id(8), || false).unwrap();
    let baseline = b.accounting().reserved().get();
    for allowance in [0, payload - 1, MAX_PAGED_POSTINGS_BYTES as u64 + 1] {
        assert!(matches!(paged.materialize_segments(allowance, &b, id(20), || false),
            Err(PagedPostingError::Index(SnapshotIndexError::Limits))));
        assert_eq!(reads.get(), 0); assert_eq!(b.accounting().reserved().get(), baseline);
    }
    let tiny = ResourceBudget::new(owner(), ByteLength::new(1)).unwrap();
    assert!(matches!(paged.materialize_segments(payload, &tiny, id(20), || false),
        Err(PagedPostingError::Index(SnapshotIndexError::ResourceDenied))));
    assert_eq!(reads.get(), 0); assert_eq!(tiny.accounting().reserved().get(), 0);
    let restored = paged.materialize_segments(payload, &b, id(20), || false).unwrap();
    assert_eq!(reads.get(), payload); drop(restored);
    assert_eq!(b.accounting().reserved().get(), baseline);
    assert!(matches!(paged.materialize_segments(payload - 1, &b, id(20), || false),
        Err(PagedPostingError::Index(SnapshotIndexError::Limits))));
    assert_eq!(reads.get(), payload, "cached evidence still consumes the complete work allowance");
    let restored = paged.materialize_segments(payload, &b, id(20), || false).unwrap();
    assert_eq!(reads.get(), payload, "a valid cached page needs no new disk read");
    assert_eq!(restored.raw_decision(0, b"needle"), IndexDecision::Verify);
}

#[test]
fn cancellation_after_verified_pages_releases_candidate_and_allows_retry() {
    let b = budget(); let payload = noise(24_000);
    let mut source = open(&[entry(b"a", &payload)], &b, 1);
    let forward = build(&mut source, IndexLimits::default(), &b);
    let inverse = forward.invert(&b, id(6), || false).unwrap();
    let encoded = inverse.encode_paged(&b, id(7), || false).unwrap();
    let (input, reads) = counted(encoded.bytes());
    let mut paged = PagedPostings::open_pinned(input, encoded.digest(), source.directory(),
        1, &b, id(8), || false).unwrap();
    let baseline = b.accounting().reserved().get();
    assert!(matches!(paged.materialize_segments(MAX_PAGED_POSTINGS_BYTES as u64, &b, id(20),
        || reads.get() >= (2 * POSTING_PAGE_BYTES) as u64),
        Err(PagedPostingError::Index(SnapshotIndexError::Canceled))));
    assert!(paged.io_stats().page_loads >= 1);
    assert_eq!(b.accounting().reserved().get(), baseline);
    let restored = paged.materialize_segments(MAX_PAGED_POSTINGS_BYTES as u64, &b, id(20), || false).unwrap();
    let expected = forward.encode(&b, id(21), || false).unwrap();
    let actual = restored.encode(&b, id(22), || false).unwrap();
    assert_eq!(actual.bytes(), expected.bytes());
}

#[test]
fn wrong_pin_or_late_corrupt_page_never_publishes_partial_segments() {
    let b = budget(); let payload = noise(24_000);
    let mut source = open(&[entry(b"a", &payload)], &b, 1);
    let forward = build(&mut source, IndexLimits::default(), &b);
    let inverse = forward.invert(&b, id(6), || false).unwrap();
    let encoded = inverse.encode_paged(&b, id(7), || false).unwrap();
    let (input, reads) = counted(encoded.bytes());
    assert!(matches!(PagedPostings::open_pinned(input, Sha256Digest::new([0; 32]),
        source.directory(), 1, &b, id(8), || false),
        Err(PagedPostingError::Index(SnapshotIndexError::PinMismatch))));
    assert_eq!(reads.get(), 0);
    let mut changed = encoded.bytes().to_vec();
    *changed.last_mut().unwrap() ^= 1;
    let (input, reads) = counted(&changed);
    let mut paged = PagedPostings::open_pinned(input, encoded.digest(), source.directory(),
        1, &b, id(8), || false).unwrap();
    let baseline = b.accounting().reserved().get();
    assert!(matches!(paged.materialize_segments(MAX_PAGED_POSTINGS_BYTES as u64, &b, id(20), || false),
        Err(PagedPostingError::ChangedPage)));
    assert!(paged.io_stats().page_loads > 1);
    assert_eq!(b.accounting().reserved().get(), baseline);
    let before = reads.get();
    assert!(matches!(paged.materialize_segments(MAX_PAGED_POSTINGS_BYTES as u64, &b, id(20), || false),
        Err(PagedPostingError::ChangedPage)));
    assert_eq!(reads.get(), before);
    assert_eq!(forward.raw_decision(0, &payload[100..112]), IndexDecision::Verify);
}

// Fixture-only re-signing exercises structural checks behind the trust boundary;
// production callers must retain the independent original build/publication pin.
fn resign_manifest(bytes: &mut [u8]) -> Sha256Digest {
    let end = body(bytes);
    let checksum = Sha256::digest(&bytes[32..end - 32]);
    bytes[end - 32..end].copy_from_slice(checksum.as_bytes());
    Sha256::digest(&bytes[32..end])
}
#[test]
fn complete_materialization_checks_per_member_cardinality_and_latches_malformed_input() {
    let b = budget(); let mut source = open(&[entry(b"a", b"abababab"), entry(b"b", b"cdcdcdcd")], &b, 1);
    let forward = build(&mut source, IndexLimits::default(), &b);
    let inverse = forward.invert(&b, id(6), || false).unwrap();
    let encoded = inverse.encode_paged(&b, id(7), || false).unwrap();
    let mut changed = encoded.bytes().to_vec();
    // Two independent grams per row. Keep the total, lengths, page digest and
    // every payload byte unchanged, but falsely redistribute cardinality 3/1.
    assert_eq!(u64::from_le_bytes(changed[161..169].try_into().unwrap()), 2);
    assert_eq!(u64::from_le_bytes(changed[210..218].try_into().unwrap()), 2);
    changed[161..169].copy_from_slice(&3u64.to_le_bytes());
    changed[210..218].copy_from_slice(&1u64.to_le_bytes());
    let pin = resign_manifest(&mut changed);
    let mut paged = PagedPostings::open_pinned(Cursor::new(changed), pin, source.directory(),
        1, &b, id(8), || false).unwrap();
    let baseline = b.accounting().reserved().get();
    assert!(matches!(paged.materialize_segments(MAX_PAGED_POSTINGS_BYTES as u64, &b, id(20), || false),
        Err(PagedPostingError::Index(SnapshotIndexError::Format))));
    assert_eq!(b.accounting().reserved().get(), baseline);
    for needle in [b"aba".as_slice(), b"ZZZ", b"a"] {
        let mut cursor = paged.raw_candidates(needle);
        assert_eq!(cursor.step(|| false), Err(PagedPostingError::Index(SnapshotIndexError::Format)));
        assert_eq!(cursor.excluded_files(), None);
    }
}

#[test]
fn legacy_utf16_coverage_is_preserved_without_promotion() {
    let bytes = utf16("needle", false);
    let b = budget(); let mut source = open(&[entry(b"a", &bytes)], &b, 1);
    let forward = build(&mut source, IndexLimits::default(), &b);
    let inverse = forward.invert(&b, id(6), || false).unwrap();
    let encoded = inverse.encode_paged(&b, id(7), || false).unwrap();
    for semantics in [1u32, 2] {
        let mut legacy = encoded.bytes().to_vec();
        legacy[88..92].copy_from_slice(&semantics.to_le_bytes());
        legacy[120] = 3; // Legacy original-byte coverage, with no UTF-16 certificate.
        let pin = resign_manifest(&mut legacy);
        let mut paged = PagedPostings::open_pinned(Cursor::new(legacy), pin, source.directory(),
            1, &b, id(8), || false).unwrap();
        let restored = paged.materialize_segments(MAX_PAGED_POSTINGS_BYTES as u64, &b, id(20), || false).unwrap();
        assert_eq!(restored.text_decision(0, Some("absent")), IndexDecision::Fallback);
        assert_eq!(restored.raw_decision(0, &[b'n', 0, b'e']), IndexDecision::Verify);
        let refreshed = restored.refresh(&mut source,
            IndexLimits { max_source_bytes_total: 0, max_scratch_bytes: 0, ..Default::default() },
            &b, [id(21), id(22), id(23), id(24), id(25)], || false).unwrap();
        assert_eq!(refreshed.stats().reused_files, 1);
        assert_eq!(refreshed.stats().loaded_source_bytes, 0);
        assert_eq!(refreshed.index().text_decision(0, Some("absent")), IndexDecision::Fallback);
    }
}
