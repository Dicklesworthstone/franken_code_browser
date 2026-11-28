#![forbid(unsafe_code)]
#![cfg(feature = "snapshot")]

use std::{cell::Cell, io::{self, Cursor, Read, Seek, SeekFrom}, rc::Rc};
use fcb::{ArenaOwnerId, ByteLength, FileId, SourceRevision};
use fcb::search::{IndexLimits, QueryGeneration, ResourceAllocationId, ResourceBudget, StreamReadStep};
use fcb::search::expression::{ExpressionError, ExpressionHit, ExpressionOptions, ExpressionPlan,
    ExpressionQuery, ExpressionReport, ExpressionState};
use fcb::search::paged_snapshot::PagedSnapshot;
use fcb::search::snapshot::{SnapshotBytes, SnapshotData, SnapshotEntry, SnapshotLimits};
use fcb::search::snapshot_index::SnapshotIndex;
use fcb::search::snapshot_index::paged::{PagedPostings, POSTING_PAGE_BYTES};
use fcb::search::snapshot_scope::SnapshotScope;

fn owner() -> ArenaOwnerId { ArenaOwnerId::new(8614).unwrap() }
fn id(n: u64) -> ResourceAllocationId { ResourceAllocationId::new(n).unwrap() }
fn generation() -> QueryGeneration { QueryGeneration::new(owner(), 1).unwrap() }
fn budget() -> ResourceBudget { ResourceBudget::new(owner(), ByteLength::new(128 * 1024 * 1024)).unwrap() }
fn entry<'a>(path: &'a [u8], bytes: &'a [u8]) -> SnapshotEntry<'a> {
    SnapshotEntry { path, observed_bytes: bytes.len() as u64, data: SnapshotData::Captured(bytes) }
}
fn archive(entries: &[SnapshotEntry<'_>], complete: bool, b: &ResourceBudget) -> PagedSnapshot<Cursor<Vec<u8>>> {
    let saved = SnapshotBytes::encode(owner(), complete, "conjunction-index-tests", entries,
        SnapshotLimits::default(), b, id(1), || false).unwrap();
    PagedSnapshot::open(Cursor::new(saved.bytes().to_vec()), owner(), SnapshotLimits::default(),
        b, id(2), || false).unwrap()
}
fn options(limit: usize, work: u64) -> ExpressionOptions {
    ExpressionOptions { generation: generation(), first_file: FileId::new(owner(), 100).unwrap(),
        first_revision: SourceRevision::new(owner(), 200).unwrap(), max_matches: limit, max_scan_bytes: work }
}
fn quantum() -> StreamReadStep { StreamReadStep { max_bytes: 7, max_calls: 4, max_hits: 2 } }
fn finish<R: Read + Seek>(mut query: ExpressionQuery<'_, '_, R>, b: &ResourceBudget) -> ExpressionReport {
    for _ in 0..100_000 {
        if query.state() != ExpressionState::Pending { return query.finish().unwrap(); }
        query.step(quantum(), generation(), b, || false).unwrap();
        assert!(query.stats().last_step_loaded_bytes <= 7);
        assert!(query.stats().last_step_scanned_bytes <= 7);
    }
    panic!("conjunction query did not finish within the fixture work bound");
}
fn utf16(text: &str, big: bool) -> Vec<u8> {
    let mut bytes = if big { vec![0xfe, 0xff] } else { vec![0xff, 0xfe] };
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&if big { unit.to_be_bytes() } else { unit.to_le_bytes() });
    }
    bytes
}

#[derive(Debug, Eq, PartialEq)]
struct Answer {
    hits: Vec<ExpressionHit>, state: ExpressionState, complete: bool,
    counts: (u64, usize), window: (u64, u64, bool, Option<u64>, bool),
    coverage: (usize, usize, usize, usize, usize),
}
fn answer(report: &ExpressionReport) -> Answer {
    let stats = report.stats();
    Answer { hits: report.hits().to_vec(), state: report.state(), complete: report.is_complete(),
        counts: (report.matches_seen(), report.matching_files()),
        window: (report.skip_matches(), report.skipped_matches(), report.has_more_matches(),
            report.next_match_offset(), report.hits_truncated()),
        coverage: (stats.scope_files, stats.metadata_excluded, stats.unavailable_files,
            stats.unsupported_files, report.captured_members()) }
}
fn accounted(report: &ExpressionReport) {
    let stats = report.stats();
    assert_eq!(stats.index_candidates + stats.index_fallbacks + stats.index_eliminated,
        stats.scope_files - stats.unavailable_files);
    assert_eq!(stats.members_loaded, stats.index_candidates + stats.index_fallbacks);
}

#[test]
fn required_term_prunes_a_short_primary_in_every_saved_layout() {
    let b = budget();
    let records: Vec<_> = (0..96).map(|i| {
        let source = if i == 77 { b"x x x required".to_vec() } else { b"x common filler".to_vec() };
        (format!("src/{i:03}.rs").into_bytes(), source)
    }).collect();
    let entries: Vec<_> = records.iter().map(|(path, bytes)| entry(path, bytes)).collect();
    let mut source = archive(&entries, true, &b);
    let forward = SnapshotIndex::build(&mut source, IndexLimits::default(), &b,
        [id(3), id(4), id(5), id(6)], || false).unwrap();
    let global = forward.invert(&b, id(7), || false).unwrap();
    let artifact = global.encode_paged(&b, id(8), || false).unwrap();
    let mut paged = PagedPostings::open_pinned(Cursor::new(artifact.bytes()), artifact.digest(),
        source.directory(), 1, &b, id(9), || false).unwrap();
    let plan = ExpressionPlan::parse(owner(), "x required", &b, id(10), id(1000)).unwrap();
    let work = records[77].1.len() as u64;
    let direct = finish(ExpressionQuery::new_counting(&mut source, &plan, options(10, 100_000),
        &b, [id(11), id(12), id(13)]).unwrap(), &b);
    let expected = answer(&direct); drop(direct);
    // Negative control: the original primary-only fallback exhausts this same
    // source budget before it reaches the qualifying file.
    let limited = finish(ExpressionQuery::new_counting(&mut source, &plan, options(10, work),
        &b, [id(11), id(12), id(13)]).unwrap(), &b);
    assert_eq!(limited.state(), ExpressionState::WorkLimit);
    assert!(limited.hits().is_empty()); drop(limited);
    for route in 0..3 {
        let before = source.load_stats().bytes_read;
        let query = match route {
            0 => ExpressionQuery::new_indexed_counting(&mut source, &plan, &forward, options(10, work),
                &b, [id(11), id(12), id(13)]),
            1 => ExpressionQuery::new_postings_counting(&mut source, &plan, &global, options(10, work),
                &b, [id(11), id(12), id(13)]),
            _ => ExpressionQuery::new_paged_counting(&mut source, &plan, &mut paged, options(10, work),
                &b, [id(11), id(12), id(13)]),
        }.unwrap();
        let report = finish(query, &b);
        assert_eq!(answer(&report), expected, "layout {route}");
        assert_eq!(report.stats().members_loaded, 1);
        assert_eq!(report.stats().index_eliminated, 95);
        assert_eq!(report.stats().scanned_bytes, work);
        assert_eq!(report.stats().loaded_bytes, work);
        assert_eq!(source.load_stats().bytes_read - before, work);
        assert_eq!(report.hits().iter().map(|hit| hit.original_range().start().get()).collect::<Vec<_>>(),
            [0, 2, 4], "the required term must not replace the primary witness");
        if route != 0 {
            assert!(report.stats().posting_list_lookups > 3, "planning lookups must be accounted");
            assert!(report.stats().posting_cursor_complete);
        }
        accounted(&report);
    }
}

#[test]
fn per_member_segments_check_every_positive_and_never_probe_an_exclusion() {
    let b = budget();
    let accepted = b"needle required another";
    let mut source = archive(&[entry(b"a.rs", accepted), entry(b"b.rs", b"needle another"),
        entry(b"c.rs", b"needle required")], true, &b);
    let index = SnapshotIndex::build(&mut source, IndexLimits::default(), &b,
        [id(3), id(4), id(5), id(6)], || false).unwrap();
    let plan = ExpressionPlan::parse(owner(), "needle required another -absent", &b, id(10), id(1000)).unwrap();
    let report = finish(ExpressionQuery::new_indexed_counting(&mut source, &plan, &index,
        options(10, accepted.len() as u64), &b, [id(11), id(12), id(13)]).unwrap(), &b);
    assert!(report.is_complete()); assert_eq!(report.matches_seen(), 1);
    assert_eq!(report.stats().members_loaded, 1); assert_eq!(report.stats().index_eliminated, 2);
    assert_eq!(report.stats().predicate_scans, 3);
    accounted(&report);
}

#[test]
fn alternative_drivers_preserve_scopes_windows_case_modes_and_uncovered_members() {
    let le = utf16("x required x", false); let be = utf16("X REQUIRED X", true);
    let entries = [entry(b"outside.rs", b"x required"), entry(b"src/a.rs", b"x x required"),
        entry(b"src/b.rs", b"x without predicate"), entry(b"src/c.rs", b"x required blocked"),
        entry(b"src/d.rs", &le), entry(b"src/e.rs", &be), entry(b"src/f.rs", "x required K".as_bytes()),
        entry(b"src/g.rs", b"x required\xff"), entry(b"src/h.py", b"x required"),
        SnapshotEntry { path: b"src/lost.rs", observed_bytes: 99, data: SnapshotData::Unavailable("MISSING") },
        entry(b"src/\xff.rs", b"x required"), entry(b"src2/a.rs", b"x required")];
    for grams in [0, 100_000] {
        let b = budget(); let mut source = archive(&entries, false, &b);
        let forward = SnapshotIndex::build(&mut source, IndexLimits { max_total_grams: grams, ..Default::default() },
            &b, [id(3), id(4), id(5), id(6)], || false).unwrap();
        let global = forward.invert(&b, id(7), || false).unwrap();
        let artifact = global.encode_paged(&b, id(8), || false).unwrap();
        let mut paged = PagedPostings::open_pinned(Cursor::new(artifact.bytes()), artifact.digest(),
            source.directory(), 1, &b, id(9), || false).unwrap();
        for sensitive in [false, true] {
            for (text, scope, skip, limit) in [
                ("x required -blocked lang:rust", SnapshotScope::Directory(b"src"), 2, 2),
                ("x required -blocked lang:rust", SnapshotScope::Directory(b"src"), 0, 0),
                ("x required", SnapshotScope::Member(b"src/\xff.rs"), 0, 10),
                ("x -absent", SnapshotScope::Directory(b"src"), 0, 20),
            ] {
                let plan = ExpressionPlan::parse_with_matching(owner(), text, sensitive, &b, id(10), id(1000)).unwrap();
                let direct = finish(ExpressionQuery::new_scoped_page(&mut source, &plan, options(limit, 100_000),
                    scope, skip, true, &b, [id(11), id(12), id(13)]).unwrap(), &b);
                let expected = answer(&direct); drop(direct);
                for route in 0..3 {
                    let query = match route {
                        0 => ExpressionQuery::new_indexed_scoped_page(&mut source, &plan, &forward, options(limit, 100_000),
                            scope, skip, true, &b, [id(11), id(12), id(13)]),
                        1 => ExpressionQuery::new_postings_scoped_page(&mut source, &plan, &global, options(limit, 100_000),
                            scope, skip, true, &b, [id(11), id(12), id(13)]),
                        _ => ExpressionQuery::new_paged_scoped_page(&mut source, &plan, &mut paged, options(limit, 100_000),
                            scope, skip, true, &b, [id(11), id(12), id(13)]),
                    }.unwrap();
                    let report = finish(query, &b);
                    assert_eq!(answer(&report), expected, "route={route} grams={grams} sensitive={sensitive} {text}");
                    accounted(&report);
                }
            }
        }
    }
}

struct ReadCounter { input: Cursor<Vec<u8>>, bytes: Rc<Cell<usize>> }
impl Read for ReadCounter {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let n = self.input.read(out)?; self.bytes.set(self.bytes.get() + n); Ok(n)
    }
}
impl Seek for ReadCounter {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> { self.input.seek(from) }
}

#[test]
fn paged_driver_planning_and_cancellation_do_not_read_posting_pages_or_source() {
    let b = budget(); let mut source = archive(&[entry(b"a.rs", b"x required"),
        entry(b"b.rs", b"x unrelated")], true, &b);
    let index = SnapshotIndex::build(&mut source, IndexLimits::default(), &b,
        [id(3), id(4), id(5), id(6)], || false).unwrap();
    let global = index.invert(&b, id(7), || false).unwrap();
    let artifact = global.encode_paged(&b, id(8), || false).unwrap();
    let reads = Rc::new(Cell::new(0));
    let input = ReadCounter { input: Cursor::new(artifact.bytes().to_vec()), bytes: reads.clone() };
    let mut paged = PagedPostings::open_pinned(input, artifact.digest(), source.directory(), 1,
        &b, id(9), || false).unwrap();
    let plan = ExpressionPlan::parse(owner(), "x required another -blocked", &b, id(10), id(1000)).unwrap();
    let before = reads.get(); let source_before = source.load_stats().bytes_read;
    let mut query = ExpressionQuery::new_paged_counting(&mut source, &plan, &mut paged, options(10, 1000),
        &b, [id(11), id(12), id(13)]).unwrap();
    assert_eq!(reads.get(), before, "metadata planning must not perform index I/O");
    assert_eq!(query.step(quantum(), generation(), &b, || true), Err(ExpressionError::Canceled));
    assert!(matches!(query.finish(), Err(ExpressionError::Canceled)));
    assert_eq!(reads.get(), before); assert_eq!(source.load_stats().bytes_read, source_before);

    let plan = ExpressionPlan::parse(owner(), "x required", &b, id(20), id(2000)).unwrap();
    let mut query = ExpressionQuery::new_paged_counting(&mut source, &plan, &mut paged, options(10, 1000),
        &b, [id(21), id(22), id(23)]).unwrap();
    for _ in 0..100_000 {
        if query.state() != ExpressionState::Pending { break; }
        let before = reads.get(); query.step(quantum(), generation(), &b, || false).unwrap();
        assert!(reads.get() - before <= POSTING_PAGE_BYTES, "the selected driver keeps one page per step");
    }
    let report = query.finish().unwrap();
    assert!(report.is_complete()); assert_eq!(report.matches_seen(), 1);
    assert_eq!(report.stats().members_loaded, 1); accounted(&report);
}
