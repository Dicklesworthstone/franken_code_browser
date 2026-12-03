#![forbid(unsafe_code)]
#![cfg(all(feature = "map", feature = "search", unix))]

//! Original-byte streaming through the public retained-atlas engine. These
//! production-path regression sources await independent executable verification.
use std::{fs::{self, File}, path::PathBuf, sync::atomic::{AtomicU64, Ordering}};
use fcb::{ArenaOwnerId, ByteLength, FileId, SourceRevision, Size2D};
use fcb::map::{LayoutRevision, LayoutOptions, QueryGeneration, ResourceAllocationId, ResourceBudget, RootId};
use fcb::map::workspace::{WorkspaceAtlas, WorkspaceAtlasLimits};
use fcb::map::workspace::stream_search::{AtlasStreamError, AtlasStreamLimits, AtlasStreamSearch, AtlasStreamState};
use fcb::search::{RawPath, SearchManifestId, StreamContextOptions, StreamReadStep, StreamingMode, StreamingNeedle};
use fcb::search::workspace::{RootGrant, WorkspaceCatalog, WorkspaceLimits, WorkspaceStage};
use fcb::source::{CancelFlag, SourceError};

fn owner() -> ArenaOwnerId { ArenaOwnerId::new(7931).unwrap() }
fn allocation(n: u64) -> ResourceAllocationId { ResourceAllocationId::new(n).unwrap() }
fn generation(n: u64) -> QueryGeneration { QueryGeneration::new(owner(), n).unwrap() }
fn revision(n: u64) -> SourceRevision { SourceRevision::new(owner(), n).unwrap() }
fn fixture() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let root = std::env::temp_dir().join(format!("fcb-atlas-raw-{}-{}-{}", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
        NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&root).unwrap(); root
}
fn catalog(root: &PathBuf, budget: &ResourceBudget) -> WorkspaceCatalog {
    let grant = RootGrant::new(RootId::new(owner(), 1).unwrap(), RawPath::from_path(root));
    let mut catalog = WorkspaceCatalog::open(grant, SearchManifestId::new(owner(), 1).unwrap(),
        FileId::new(owner(), 100).unwrap(), WorkspaceLimits { max_files: 32, max_file_bytes: 0,
            max_source_bytes: 0, ..WorkspaceLimits::default() }, false, budget, allocation(1)).unwrap();
    let cancel = CancelFlag::new();
    for _ in 0..100 {
        if catalog.stage() != WorkspaceStage::Discovering { break; }
        catalog.step(&cancel).unwrap();
    }
    assert_eq!(catalog.stage(), WorkspaceStage::Ready); catalog
}

#[test]
fn raw_atlas_scan_matches_original_byte_oracle_and_retains_undecoded_evidence() {
    let root = fixture();
    let mut split = vec![b'x'; 16 * 1024 + 8]; split[16 * 1024 - 1..16 * 1024 + 2].copy_from_slice(b"\xff\0\x80");
    let corpus: Vec<(&str, Vec<u8>)> = vec![("a.bin", b"\0\0\0\xff\0\x80".to_vec()),
        ("b.txt", "\u{feff}aé𝄞".as_bytes().to_vec()), ("c.txt", b"\xff\xfe\x34\xd8\x1e\xdd".to_vec()),
        ("d.txt", b"\xfe\xff".to_vec()), ("e.bin", split)];
    for (path, bytes) in &corpus { fs::write(root.join(path), bytes).unwrap(); }
    let budget = ResourceBudget::new(owner(), ByteLength::new(64 * 1024 * 1024)).unwrap();
    let catalog = catalog(&root, &budget);
    let atlas = WorkspaceAtlas::build(&catalog, &fcb::map::workspace::AtlasScope::All,
        LayoutRevision::new(owner(), 1).unwrap(), Size2D::new(1024.0, 768.0).unwrap(),
        LayoutOptions::modest(), WorkspaceAtlasLimits::default(), &budget, allocation(2), || false).unwrap();
    let needles: &[&[u8]] = &[b"\0\0", b"\xff\0\x80", b"\xa9", b"\xf0\x9d", b"\xff\xfe", b"\xd8\x1e", b"\xfe\xff", b"\xef\xbb", b"absent"];
    for (number, &bytes) in needles.iter().enumerate() {
        let base = 10 + number as u64 * 10;
        let needle = StreamingNeedle::raw(owner(), bytes, &budget, allocation(base)).unwrap();
        assert_eq!(needle.raw_value(), Some(bytes)); assert_eq!(needle.text_value(), None);
        let mut job = AtlasStreamSearch::new_counting(&atlas, &needle, revision(base * 100), generation(base),
            AtlasStreamLimits { max_matches: 32, ..Default::default() }, &budget,
            [allocation(base + 1), allocation(base + 2)]).unwrap()
            .with_context(StreamContextOptions { before_bytes: 8, after_bytes: 8 },
                [allocation(base + 3), allocation(base + 4)]).unwrap();
        for _ in 0..10_000 {
            if job.state() != AtlasStreamState::Pending { break; }
            // These quanta split needles, UTF-8 scalars and UTF-16 code units.
            job.step(StreamReadStep { max_bytes: 7, max_calls: 2, max_hits: 2 }, generation(base), |_, path|
                File::open(root.join(path.raw().to_path_buf())).map_err(|_| SourceError::CaptureUnavailable), || false).unwrap();
        }
        assert_eq!(job.state(), AtlasStreamState::Finished);
        let report = job.finish().unwrap();
        drop(needle); // Query/report evidence owns its byte literal independently.
        assert!(report.is_complete()); assert!(report.case_sensitive());
        assert_eq!(report.mode(), StreamingMode::OriginalBytes);
        assert_eq!(report.raw_literal(), Some(bytes)); assert_eq!(report.literal(), "");
        assert!(report.files().iter().all(|file| file.encoding().is_none() && file.unsupported_at().is_none()));
        let expected: Vec<_> = corpus.iter().flat_map(|(path, source)| source.windows(bytes.len()).enumerate()
            .filter(move |(_, window)| *window == bytes).map(move |(offset, _)| (*path, offset as u64))).collect();
        assert_eq!(report.stats().matches_seen, expected.len() as u64);
        assert_eq!(report.hits().len(), expected.len());
        for (position, &(path, start)) in expected.iter().enumerate() {
            let selected = report.select_hit(position, &atlas, generation(base)).unwrap();
            assert_eq!(atlas.entry(selected.hit().node()).unwrap().path().as_str().unwrap(), path);
            assert_eq!(selected.hit().original_range().start().get(), start);
            assert_eq!(selected.original_bytes(), bytes); assert_eq!(selected.decoded_text(), None);
            assert_eq!(selected.mode(), StreamingMode::OriginalBytes);
            let context = selected.context().unwrap();
            let source = &corpus.iter().find(|(candidate, _)| *candidate == path).unwrap().1;
            let (a, b) = context.original_range().as_usize_bounds().unwrap();
            assert_eq!(context.bytes(), &source[a..b]);
        }
    }
}

#[test]
fn raw_scoped_windows_keep_overlaps_counts_owner_and_cancel_boundaries() {
    let root = fixture(); fs::write(root.join("a.bin"), b"\0\0\0\0\0").unwrap();
    fs::write(root.join("b.bin"), b"\0\0\0").unwrap();
    let budget = ResourceBudget::new(owner(), ByteLength::new(16 * 1024 * 1024)).unwrap();
    let catalog = catalog(&root, &budget);
    let atlas = WorkspaceAtlas::build(&catalog, &fcb::map::workspace::AtlasScope::All,
        LayoutRevision::new(owner(), 1).unwrap(), Size2D::new(1024.0, 768.0).unwrap(),
        LayoutOptions::modest(), WorkspaceAtlasLimits::default(), &budget, allocation(2), || false).unwrap();
    let needle = StreamingNeedle::raw(owner(), b"\0\0", &budget, allocation(10)).unwrap();
    let mut job = AtlasStreamSearch::new_scoped_page(&atlas, &needle, revision(10), generation(10),
        AtlasStreamLimits { max_matches: 1, ..Default::default() }, &[0], 2, true,
        &budget, [allocation(11), allocation(12)]).unwrap();
    for _ in 0..100 {
        if job.state() != AtlasStreamState::Pending { break; }
        job.step(StreamReadStep::default(), generation(10), |_, path| {
            assert_eq!(path.as_str().unwrap(), "a.bin");
            File::open(root.join(path.raw().to_path_buf())).map_err(|_| SourceError::CaptureUnavailable)
        }, || false).unwrap();
    }
    assert_eq!(job.state(), AtlasStreamState::Finished);
    let report = job.finish().unwrap(); assert!(report.is_complete()); assert_eq!(report.excluded_files(), 1);
    assert_eq!(report.stats().matches_seen, 4); assert_eq!(report.skipped_matches(), 2);
    assert!(report.page_has_more_matches()); assert_eq!(report.hits()[0].occurrence_id(), 3);
    assert_eq!(report.hits()[0].original_range().start().get(), 2);
    assert_eq!(report.retained_witness_bytes(), 2); assert_eq!(report.retained_matched_text_bytes(), 0);
    assert!(matches!(report.select_hit(0, &atlas, generation(11)), Err(AtlasStreamError::StaleQuery)));
    let mut canceled = AtlasStreamSearch::new(&atlas, &needle, revision(20), generation(20),
        AtlasStreamLimits::default(), &budget, [allocation(21), allocation(22)]).unwrap();
    assert_eq!(canceled.step(StreamReadStep::default(), generation(20), |_, _| panic!("canceled before open"),
        || true), Err(AtlasStreamError::Canceled));
    assert_eq!(canceled.report().stats().bytes_read, 0);
}
