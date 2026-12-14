#![forbid(unsafe_code)]
#![cfg(feature = "search")]

use std::{io::{self, Read}, sync::Arc};
use fcb::{ArenaOwnerId, ByteLength, FileId, SourceRevision};
use fcb::search::{CaptureRequest, QueryGeneration, ReaderSearch, ResourceAllocationId,
    ResourceBudget, StreamContextOptions, StreamReadError, StreamReadOptions, StreamReadState,
    StreamReadStep, StreamingMode, StreamingNeedle};
use fcb::search::streaming::STREAM_BUFFER_BYTES;
use fcb_search::regex::RegexError;

fn owner() -> ArenaOwnerId { ArenaOwnerId::new(1815).unwrap() }
fn generation(id: u64) -> QueryGeneration { QueryGeneration::new(owner(), id).unwrap() }
fn allocation(id: u64) -> ResourceAllocationId { ResourceAllocationId::new(id).unwrap() }
fn request() -> CaptureRequest {
    CaptureRequest::new(FileId::new(owner(), 1).unwrap(), SourceRevision::new(owner(), 1).unwrap()).unwrap()
}
fn budget() -> ResourceBudget { ResourceBudget::new(owner(), ByteLength::new(128 * 1024 * 1024)).unwrap() }

struct Chunks<'a> { remaining: &'a [u8], chunk: usize }
impl Read for Chunks<'_> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        let count = output.len().min(self.chunk).min(self.remaining.len());
        output[..count].copy_from_slice(&self.remaining[..count]);
        self.remaining = &self.remaining[count..];
        Ok(count)
    }
}

fn finish<R: Read>(query: &mut ReaderSearch<'_, R>, step: StreamReadStep) {
    for _ in 0..100_000 {
        if query.state() != StreamReadState::Pending { return; }
        let before = query.matches_seen();
        query.step(step, query.generation(), || false).unwrap();
        assert!(query.stats().last_step_read <= step.max_bytes.min(STREAM_BUFFER_BYTES));
        assert!(query.stats().last_step_scanned <= step.max_bytes.min(STREAM_BUFFER_BYTES));
        assert!(query.stats().last_step_calls <= step.max_calls.min(32));
        assert!(query.matches_seen().saturating_sub(before) <= step.max_hits.min(64) as u64);
    }
    panic!("Regex reader did not terminate");
}

fn utf16(text: &str, little: bool) -> Vec<u8> {
    let mut bytes = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&if little { unit.to_le_bytes() } else { unit.to_be_bytes() });
    }
    bytes
}

#[test]
fn scalar_split_reads_preserve_variable_utf8_and_utf16_regex_witnesses() {
    let text = "pré 😀ref12\nref345 xref67 ref8\n";
    let mut bom = vec![0xef, 0xbb, 0xbf]; bom.extend_from_slice(text.as_bytes());
    let inputs = [
        (text.as_bytes().to_vec(), [(9, 14), (15, 21)]),
        (bom, [(12, 17), (18, 24)]),
        (utf16(text, true), [(14, 24), (26, 38)]),
        (utf16(text, false), [(14, 24), (26, 38)]),
    ];
    let budget = budget();
    let pattern = StreamingNeedle::regex(owner(), r"(?m:\bref[0-9]{2,3}\b)", &budget, allocation(1)).unwrap();
    for (bytes, ranges) in inputs {
        for chunk in [1, 3, STREAM_BUFFER_BYTES] {
            for quantum in [1, 7, STREAM_BUFFER_BYTES] {
                let input = Chunks { remaining: &bytes, chunk };
                let mut query = ReaderSearch::new(input, request(), ByteLength::new(bytes.len() as u64),
                    &pattern, StreamReadOptions::new(generation(1)), &budget, allocation(2)).unwrap();
                finish(&mut query, StreamReadStep { max_bytes: quantum, max_calls: 2, max_hits: 1 });
                let (_, report) = query.finish().unwrap();
                assert!(report.input_complete(), "chunk={chunk}, quantum={quantum}: {:?}", report.state());
                assert_eq!(report.mode(), StreamingMode::Regex);
                assert_eq!(report.text_literal(), None);
                assert_eq!(report.regex_pattern(), Some(r"(?m:\bref[0-9]{2,3}\b)"));
                assert_eq!(report.hits().len(), 2);
                for (index, ((start, end), spelling)) in ranges.into_iter().zip(["ref12", "ref345"]).enumerate() {
                    let hit = report.hits()[index];
                    assert_eq!((hit.original_range().start().get(), hit.original_range().end().get()), (start, end));
                    assert_eq!(hit.occurrence_id(), index as u64 + 1);
                    assert_eq!(report.matched_text(index).unwrap(), spelling);
                    assert_eq!(report.witness_bytes(index).unwrap(), &bytes[start as usize..end as usize]);
                }
            }
        }
    }
}

#[test]
fn owned_paged_regex_drains_final_batches_without_losing_spellings_or_ordinals() {
    let bytes = b"a12 a3 a456 a7";
    let budget = budget();
    let pattern = Arc::new(StreamingNeedle::regex(owner(), r"a[0-9]{1,3}", &budget, allocation(1)).unwrap());
    let mut options = StreamReadOptions::new(generation(1)); options.max_matches = 2;
    let mut query = ReaderSearch::new_owned_page(bytes.as_slice(), request(), ByteLength::new(bytes.len() as u64),
        Arc::clone(&pattern), options, 1, true, &budget, allocation(2)).unwrap();
    drop(pattern);
    finish(&mut query, StreamReadStep { max_hits: 1, ..Default::default() });
    let (_, report) = query.finish().unwrap();
    assert!(report.input_complete());
    assert_eq!(report.matches_seen(), 4);
    assert_eq!(report.skipped_matches(), 1);
    assert!(report.has_more_matches());
    assert_eq!(report.hits().iter().map(|hit| hit.occurrence_id()).collect::<Vec<_>>(), [2, 3]);
    assert_eq!(report.matched_text(0).unwrap(), "a3");
    assert_eq!(report.matched_text(1).unwrap(), "a456");
    assert_eq!(report.witness_bytes(0).unwrap(), b"a3");
    assert_eq!(report.witness_bytes(1).unwrap(), b"a456");
    assert_eq!(report.retained_witness_bytes(), 6);
}

#[test]
fn byte_and_call_cutoffs_do_not_turn_a_regex_suffix_into_eof() {
    let budget = budget();
    let pattern = StreamingNeedle::regex(owner(), r"ref[0-9]{2}$", &budget, allocation(1)).unwrap();
    for byte_limited in [true, false] {
        let input = Chunks { remaining: b"ref12x", chunk: 5 };
        let mut options = StreamReadOptions::new(generation(1));
        if byte_limited { options.max_bytes = 5; } else { options.max_read_calls = 1; }
        let mut query = ReaderSearch::new(input, request(), ByteLength::new(6), &pattern,
            options, &budget, allocation(2)).unwrap();
        finish(&mut query, StreamReadStep::default());
        let (_, report) = query.finish().unwrap();
        assert_eq!(report.state(), if byte_limited { StreamReadState::ByteLimit } else { StreamReadState::CallLimit });
        assert!(!report.input_complete()); assert!(report.hits().is_empty());
    }
    // An actual EOF can establish the suffix even when the declared length was
    // longer; the report still exposes ShortRead rather than complete coverage.
    for length in [5, 6] {
        let mut query = ReaderSearch::new(b"ref12".as_slice(), request(), ByteLength::new(length), &pattern,
            StreamReadOptions::new(generation(1)), &budget, allocation(2)).unwrap();
        finish(&mut query, StreamReadStep::default());
        let (_, report) = query.finish().unwrap();
        assert_eq!(report.state(), if length == 5 { StreamReadState::Complete } else { StreamReadState::ShortRead });
        assert_eq!(report.hits().len(), 1);
        assert_eq!(report.witness_bytes(0).unwrap(), b"ref12");
    }
}

#[test]
fn a_no_match_step_coalesces_proved_negatives_and_still_yields_inside_a_read() {
    let bytes = vec![b'x'; 2 * STREAM_BUFFER_BYTES];
    let budget = budget();
    let pattern = StreamingNeedle::regex(owner(), "needle", &budget, allocation(1)).unwrap();
    let mut query = ReaderSearch::new(bytes.as_slice(), request(), ByteLength::new(bytes.len() as u64),
        &pattern, StreamReadOptions::new(generation(1)), &budget, allocation(2)).unwrap();
    for index in 0..3 {
        assert_eq!(query.step(StreamReadStep::default(), generation(1), || false).unwrap(), StreamReadState::Pending);
        assert!(query.stats().last_step_scanned > 512 && query.stats().last_step_scanned <= 32 * 64 + 6);
        assert!(query.stats().last_step_scanned < STREAM_BUFFER_BYTES);
        assert_eq!(query.stats().last_step_read, if index == 0 { STREAM_BUFFER_BYTES } else { 0 });
        assert!(query.hits().is_empty());
    }
    finish(&mut query, StreamReadStep::default());
    let (_, report) = query.finish().unwrap();
    assert!(report.input_complete()); assert_eq!(report.matches_seen(), 0);
}

#[test]
fn sparse_regex_reaches_late_cross_read_hits_under_one_bounded_work_allowance() {
    let budget = budget();
    let pattern = StreamingNeedle::regex(owner(), r"(?m)^ERROR[^\n]{0,80}", &budget, allocation(1)).unwrap();
    // In both encodings the first two letters of ERROR end a 16 KiB read.
    for little in [None, Some(true), Some(false)] {
        let offset = 8 * STREAM_BUFFER_BYTES - if little.is_some() { 4 } else { 2 };
        let prefix = if little.is_some() { (offset - 2) / 2 } else { offset };
        let text = format!("{}\nERROR: 😀\n{}", "x".repeat(prefix - 1), "q".repeat(16_384));
        let bytes = little.map_or_else(|| text.as_bytes().to_vec(), |le| utf16(&text, le));
        let spelling = "ERROR: 😀";
        let witness = little.map_or_else(|| spelling.as_bytes().to_vec(), |le| utf16(spelling, le)[2..].to_vec());
        let mut query = ReaderSearch::new_counting(bytes.as_slice(), request(), ByteLength::new(bytes.len() as u64),
            &pattern, StreamReadOptions::new(generation(1)), &budget, allocation(2)).unwrap()
            .with_regex_transition_limit(512 * 1024).unwrap()
            .with_context(StreamContextOptions { before_bytes: 8, after_bytes: 8 }, &budget, allocation(3)).unwrap();
        finish(&mut query, StreamReadStep::default());
        let (_, report) = query.finish().unwrap();
        assert!(report.input_complete());
        assert_eq!(report.matches_seen(), 1);
        assert_eq!(report.hits()[0].original_range().start().get(), offset as u64);
        assert_eq!(report.witness_bytes(0).unwrap(), witness);
        assert_eq!(report.matched_text(0).unwrap(), spelling);
        assert!(report.regex_transitions().unwrap() < 512 * 1024);
        let context = report.context(0).unwrap().unwrap();
        assert_eq!(context.bytes(), &bytes[offset - 8..offset + witness.len() + 8]);
    }
}

#[test]
fn work_limit_is_partial_and_preserves_only_proven_prefix_hits() {
    let bytes = vec![b'x'; 1024];
    let budget = budget();
    let pattern = StreamingNeedle::regex(owner(), "x", &budget, allocation(1)).unwrap();
    for limit in [0, 1000] {
        let mut options = StreamReadOptions::new(generation(1)); options.max_matches = 5;
        let mut query = ReaderSearch::new_counting(bytes.as_slice(), request(), ByteLength::new(bytes.len() as u64),
            &pattern, options, &budget, allocation(2)).unwrap().with_regex_transition_limit(limit).unwrap();
        finish(&mut query, StreamReadStep { max_hits: 1, ..Default::default() });
        assert_eq!(query.regex_transition_limit(), Some(limit));
        let spent = query.regex_transitions().unwrap();
        assert!(spent <= limit);
        let (_, report) = query.finish().unwrap();
        assert_eq!(report.state(), StreamReadState::WorkLimit);
        assert_eq!(report.state().code(), "work-limit");
        assert!(!report.input_complete());
        assert_eq!(report.regex_transitions(), Some(spent));
        assert_eq!(report.regex_transition_limit(), Some(limit));
        if limit == 0 { assert_eq!(report.matches_seen(), 0); }
        else { assert!(report.matches_seen() > 5 && report.matches_seen() < bytes.len() as u64); }
        for (index, hit) in report.hits().iter().enumerate() {
            assert_eq!(hit.original_range().start().get(), index as u64);
            assert_eq!(hit.occurrence_id(), index as u64 + 1);
            assert_eq!(report.witness_bytes(index).unwrap(), b"x");
        }
    }
}

#[test]
fn cancellation_discards_unpublished_regex_batch_but_keeps_accepted_witness() {
    let bytes = vec![b'x'; 1024];
    let budget = budget();
    let pattern = StreamingNeedle::regex(owner(), "x", &budget, allocation(1)).unwrap();
    let mut query = ReaderSearch::new(bytes.as_slice(), request(), ByteLength::new(bytes.len() as u64),
        &pattern, StreamReadOptions::new(generation(1)), &budget, allocation(2)).unwrap();
    query.step(StreamReadStep { max_hits: 1, ..Default::default() }, generation(1), || false).unwrap();
    assert_eq!(query.matches_seen(), 1);
    let spent = query.regex_transitions();
    assert_eq!(query.step(StreamReadStep::default(), generation(2), || false), Err(StreamReadError::StaleGeneration));
    let (_, report) = query.finish().unwrap();
    assert_eq!(report.state(), StreamReadState::Canceled);
    assert_eq!(report.matches_seen(), 1);
    assert_eq!(report.regex_transitions(), spent);
    assert_eq!(report.witness_bytes(0).unwrap(), b"x");
}

#[test]
fn delayed_regex_context_survives_a_full_read_after_skipped_four_byte_scalars() {
    let bytes = "😀".repeat(8192).into_bytes();
    let budget = budget();
    let pattern = StreamingNeedle::regex(owner(), "😀", &budget, allocation(1)).unwrap();
    let mut options = StreamReadOptions::new(generation(1)); options.max_matches = 1;
    let mut query = ReaderSearch::new_page(bytes.as_slice(), request(), ByteLength::new(bytes.len() as u64),
        &pattern, options, 4032, false, &budget, allocation(2)).unwrap()
        .with_context(StreamContextOptions { before_bytes: 8, after_bytes: 8 }, &budget, allocation(3)).unwrap();
    finish(&mut query, StreamReadStep::default());
    let (_, report) = query.finish().unwrap();
    assert_eq!(report.state(), StreamReadState::Truncated);
    assert_eq!(report.hits()[0].occurrence_id(), 4033);
    assert_eq!(report.hits()[0].original_range().start().get(), 16_128);
    assert_eq!(report.witness_bytes(0).unwrap(), "😀".as_bytes());
    let context = report.context(0).unwrap().unwrap();
    assert_eq!((context.original_range().start().get(), context.original_range().end().get()), (16_120, 16_140));
    assert_eq!(context.bytes(), &bytes[16_120..16_140]);
}

#[test]
fn malformed_window_refuses_its_candidates_and_keeps_only_previously_proven_regex_hits() {
    let budget = budget();
    let pattern = StreamingNeedle::regex(owner(), r"ref[0-9]{2}", &budget, allocation(1)).unwrap();
    for later_window in [false, true] {
        let mut bytes = if later_window { vec![b'x'; STREAM_BUFFER_BYTES] } else { Vec::new() };
        if later_window { bytes[..5].copy_from_slice(b"ref12"); }
        bytes.extend_from_slice(b"ref34\xff");
        let mut query = ReaderSearch::new(bytes.as_slice(), request(), ByteLength::new(bytes.len() as u64),
            &pattern, StreamReadOptions::new(generation(1)), &budget, allocation(2)).unwrap();
        finish(&mut query, StreamReadStep::default());
        let (_, report) = query.finish().unwrap();
        assert_eq!(report.state(), StreamReadState::UnsupportedText);
        assert!(!report.input_complete());
        assert_eq!(report.unsupported_at().unwrap().get(), bytes.len() as u64 - 1);
        if later_window {
            assert_eq!(report.matches_seen(), 1);
            assert_eq!(report.hits().len(), 1);
            assert_eq!(report.witness_bytes(0).unwrap(), b"ref12");
            assert_eq!(report.stats().scanned_bytes, STREAM_BUFFER_BYTES as u64);
        } else {
            assert_eq!(report.matches_seen(), 0);
            assert!(report.hits().is_empty());
            assert_eq!(report.stats().scanned_bytes, 0);
        }
    }
}

#[test]
fn unbounded_patterns_are_refused_before_a_reader_can_be_admitted() {
    let budget = budget();
    for expression in ["a+", "a{2,}", "a.*z"] {
        assert_eq!(StreamingNeedle::regex(owner(), expression, &budget, allocation(1)).err(),
            Some(StreamReadError::Regex(RegexError::UnboundedMatch)));
    }
    assert_eq!(StreamingNeedle::regex(owner(), "(?i:a)", &budget, allocation(1)).err(),
        Some(StreamReadError::Regex(RegexError::UnsupportedSyntax)));
}

#[cfg(unix)]
mod files {
    use super::*;
    use std::{fs::{self, File}, path::PathBuf, sync::atomic::{AtomicU64, Ordering}};
    use fcb::BrowserSession;
    use fcb::search::FileSearch;

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(1);
            let path = std::env::temp_dir().join(format!("fcb-stream-regex-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            fs::create_dir(&path).unwrap(); Self(path)
        }
        fn file(&self) -> PathBuf { self.0.join("source") }
    }
    impl Drop for Temp { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }

    #[test]
    fn large_file_regex_crosses_reads_and_retains_original_evidence_after_replacement() {
        let temp = Temp::new();
        let mut bytes = vec![b'x'; 2 * 1024 * 1024];
        let late = bytes.len() - 10;
        bytes[16_382..16_387].copy_from_slice(b"ref12");
        bytes[late..late + 6].copy_from_slice(b"ref345");
        fs::write(temp.file(), &bytes).unwrap();
        let budget = budget();
        let pattern = StreamingNeedle::regex(owner(), r"ref[0-9]{2,3}", &budget, allocation(1)).unwrap();
        let mut query = FileSearch::new_counting(File::open(temp.file()).unwrap(), request(), &pattern,
            StreamReadOptions::new(generation(1)), &budget, allocation(2)).unwrap()
            .with_context(StreamContextOptions { before_bytes: 7, after_bytes: 9 }, &budget, allocation(3)).unwrap();
        let charge = budget.accounting().reserved().get();
        for _ in 0..100_000 {
            if query.state() != StreamReadState::Pending { break; }
            query.step(StreamReadStep::default(), generation(1), || false).unwrap();
            assert_eq!(budget.accounting().reserved().get(), charge);
        }
        let spent = query.regex_transitions();
        let report = query.finish().unwrap();
        assert!(report.is_complete());
        assert_eq!(report.search().regex_transitions(), spent);
        assert_eq!(report.search().matches_seen(), 2);
        assert_eq!(report.search().hits()[0].original_range().start().get(), 16_382);
        assert_eq!(report.search().hits()[1].original_range().start().get(), late as u64);
        assert_eq!(report.search().matched_text(0).unwrap(), "ref12");
        assert_eq!(report.search().matched_text(1).unwrap(), "ref345");
        assert_eq!(report.search().stats().bytes_read, bytes.len() as u64);
        assert!(report.search().stats().peak_buffer_bytes <= STREAM_BUFFER_BYTES);
        fs::write(temp.file(), b"the live file now contains different bytes").unwrap();
        let evidence = report.retain_hit(1, &budget, allocation(4)).unwrap();
        let view = BrowserSession::new(owner()).open_extent(evidence.clone()).unwrap();
        assert_eq!(view.raw_selection(evidence.range()).unwrap(), b"ref345");
        let context = report.retain_context(1, &budget, allocation(5)).unwrap().unwrap();
        let view = BrowserSession::new(owner()).open_extent(context.clone()).unwrap();
        assert_eq!(view.raw_selection(context.range()).unwrap(), &bytes[late - 7..]);
    }
}
