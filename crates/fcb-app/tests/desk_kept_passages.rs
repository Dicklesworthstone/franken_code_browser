#![forbid(unsafe_code)]

//! Public core observations → checkpoint → host passage Find. Original paths
//! are deliberately unusable; no source lookup is permitted by this workflow.
//! Code-first regression source; executable verification is independent.
mod support;

use std::sync::atomic::{AtomicU64, Ordering};
use fcb::{ArenaOwnerId, ByteLength, ByteOffset, ByteRange, FileId, SourceRevision};
use fcb::search::{CaptureRequest, DetectedEncoding, ObservedExtent, ResourceBudget, ResourceAllocationId};
use fcb::ui::reading_panes::desk::{ReadingDesk, DeskObservedPassageKind};
use fcb_app::host::{HostResponse, desk::{DeskLimits, DeskSession, DeskSessionError}};
use support::{Json, parse};

fn owner() -> ArenaOwnerId {
    static NEXT: AtomicU64 = AtomicU64::new(277000);
    ArenaOwnerId::new(NEXT.fetch_add(1, Ordering::Relaxed)).unwrap()
}
fn allocation(n: u64) -> ResourceAllocationId { ResourceAllocationId::new(n).unwrap() }
fn range(start: u64, end: u64) -> ByteRange { ByteRange::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap() }
fn json(reply: &HostResponse) -> Json {
    let value = parse(reply.as_str().as_bytes()).unwrap();
    assert_eq!(value.get("schema").text(), "fcb.reading-desk/1");
    assert_eq!(value.get("additional_source_bytes_read").number(), 0);
    value
}
fn text(s: &mut DeskSession, generation: u64, needle: &str, count: usize, bytes: u64, skip: u64, exact: bool) -> Json {
    json(&s.search_kept_passages(s.model().revision(), generation, needle, count, bytes, skip, exact, || false).unwrap())
}
fn raw(s: &mut DeskSession, generation: u64, needle: &[u8], count: usize, bytes: u64, skip: u64) -> Json {
    json(&s.search_kept_passages_bytes(s.model().revision(), generation, needle, count, bytes, skip, || false).unwrap())
}
fn next(s: &mut DeskSession, accepted: u64, generation: u64) -> Json {
    json(&s.next_kept_passage_matches(s.model().revision(), accepted, generation, || false).unwrap())
}
fn read(s: &mut DeskSession, generation: u64, index: usize) -> Json {
    json(&s.read_kept_passage_hit(s.model().revision(), generation, index, || false).unwrap())
}
fn state(s: &mut DeskSession) -> Json { json(&s.state(|| false).unwrap()) }

struct Fixture { desk: ReadingDesk, budget: ResourceBudget, allocation: u64, source: u64 }
impl Fixture {
    fn new() -> Self {
        let owner = owner();
        let budget = ResourceBudget::new(owner, ByteLength::new(128 * 1024 * 1024)).unwrap();
        let desk = ReadingDesk::new(owner, DeskLimits::default(), &budget, allocation(1)).unwrap();
        Self { desk, budget, allocation: 2, source: 1 }
    }
    fn add(&mut self, bytes: &[u8], base: u64, encoding: DetectedEncoding,
        selected: ByteRange, kind: DeskObservedPassageKind) -> u64 {
        let owner = self.desk.owner();
        let extent_range = range(base, base + bytes.len() as u64);
        let request = CaptureRequest::new(FileId::new(owner, self.source).unwrap(),
            SourceRevision::new(owner, self.source).unwrap()).unwrap().with_range(extent_range).unwrap();
        let extent = ObservedExtent::from_bytes(request, ByteLength::new(extent_range.end().get()),
            bytes, &self.budget, allocation(self.allocation)).unwrap();
        self.allocation += 1; self.source += 1;
        let expected = self.desk.revision(); let attempt = self.desk.last_attempt() + 1;
        let first = self.desk.next_source_identity().unwrap();
        let changed = match kind {
            DeskObservedPassageKind::DecodedText => self.desk.import_observation(expected, attempt, &extent,
                b"unavailable/\0\xff/source", encoding, selected, first, allocation(self.allocation), || false),
            DeskObservedPassageKind::OriginalBytes => self.desk.import_observation_bytes(expected, attempt, &extent,
                b"unavailable/\0\xff/source", encoding, selected, first, allocation(self.allocation), || false),
        }.unwrap();
        self.allocation += 1; changed.passage
    }
    fn ordinary(&mut self, bytes: &[u8]) -> u64 {
        self.add(bytes, 0, DetectedEncoding::Utf8 { has_bom: false }, range(0, bytes.len() as u64),
            DeskObservedPassageKind::DecodedText)
    }
    fn checkpoint(&self) -> Vec<u8> {
        self.desk.checkpoint(self.desk.revision(), allocation(self.allocation), || false).unwrap().bytes().to_vec()
    }
    fn restore(&self) -> DeskSession {
        let mut desk = DeskSession::new(owner(), DeskLimits::default()).unwrap();
        desk.restore_checkpoint_bytes(0, 1, &self.checkpoint(), || false).unwrap(); desk
    }
}

#[test]
fn text_passages_search_only_saved_selection_and_map_utf8_utf16_lowercase_exactly() {
    let mut f = Fixture::new();
    for kind in 0..3 {
        let source = "xxxxcat CATxxxxcat";
        let (bytes, encoding, selection) = match kind {
            0 => (source.as_bytes().to_vec(), DetectedEncoding::Utf8 { has_bom: false }, range(4, 11)),
            _ => {
                let little = kind == 1;
                let bytes: Vec<u8> = source.encode_utf16().flat_map(|unit| if little { unit.to_le_bytes() } else { unit.to_be_bytes() }).collect();
                (bytes, if little { DetectedEncoding::Utf16Le } else { DetectedEncoding::Utf16Be }, range(8, 22))
            }
        };
        f.add(&bytes, 0, encoding, selection, DeskObservedPassageKind::DecodedText);
    }
    f.add(b"cat", 0, DetectedEncoding::Unsupported, range(0, 3), DeskObservedPassageKind::OriginalBytes);
    let mut s = f.restore();
    let first = text(&mut s, 1, "cat", 4, 1000, 0, false);
    assert_eq!(first.get("scope").text(), "kept-passage-selections");
    assert_eq!(first.get("matches_seen").number(), 6);
    assert_eq!(first.get("complete_passages").number(), 3);
    assert_eq!(first.get("excluded_passages").number(), 1);
    assert_eq!(first.get("scanned_bytes").number(), 21);
    assert!(first.get("search_complete").flag());
    let first_hit = &first.get("hits").array()[0];
    assert_eq!(first_hit.get("original_range").get("start").number(), 4);
    assert_eq!(first_hit.get("text_range").get("start").number(), 0);
    assert_eq!(first.get("hits").array()[1].get("matched_text").text(), "CAT");
    assert_eq!(first.get("hits").array()[2].get("original_hex").text(), "630061007400");
    let opened = read(&mut s, 1, 3);
    assert_eq!(opened.get("text").text(), "cat CAT");
    assert_eq!(opened.get("match").get("text_range").get("start").number(), 4);
    assert_eq!(opened.get("match").get("original_range").get("start").number(), 16);
    assert_eq!(s.model().revision(), 1, "reading does not mutate notes or selection");
    let last = next(&mut s, 1, 2);
    assert_eq!(last.get("scope_generation").number(), 1);
    assert_eq!(last.get("hits").array().len(), 2);
    assert_eq!(last.get("hits").array()[0].get("scope_occurrence_id").number(), 5);
    assert_eq!(last.get("hits").array()[0].get("original_hex").text(), "006300610074");
    assert_eq!(last.get("next_start_after"), &Json::Null);
    assert!(!last.get("has_more_matches").flag());
    assert_eq!(text(&mut s, 3, "xxxx", 64, 1000, 0, true).get("matches_seen").number(), 0,
        "captured decoder context is outside the saved search selection");
}

#[test]
fn raw_passages_keep_no_decoder_and_full_width_offsets_through_search_and_read() {
    let mut f = Fixture::new(); let base = (1u64 << 54) + 5;
    f.add(b"outside\0\xff\0\xffoutside", base, DetectedEncoding::Unsupported, range(base + 7, base + 11),
        DeskObservedPassageKind::OriginalBytes);
    let checkpoint = f.checkpoint(); assert_eq!(&checkpoint[10..12], &4u16.to_le_bytes());
    let mut s = f.restore();
    let ignored = text(&mut s, 1, "outside", 64, 1000, 0, true);
    assert_eq!(ignored.get("excluded_passages").number(), 1);
    assert!(ignored.get("search_complete").flag()); assert_eq!(ignored.get("matches_seen").number(), 0);
    let page = raw(&mut s, 2, b"\0\xff", 1, 1000, 1);
    assert_eq!(page.get("needle"), &Json::Null); assert_eq!(page.get("needle_hex").text(), "00ff");
    assert_eq!(page.get("matches_seen").number(), 2); assert_eq!(page.get("scanned_bytes").number(), 4);
    let hit = &page.get("hits").array()[0];
    assert_eq!(hit.get("original_range").get("start").number(), base + 9);
    assert_eq!(hit.get("passage_occurrence_id").number(), 2);
    assert_eq!(hit.get("matched_text"), &Json::Null); assert_eq!(hit.get("text_range"), &Json::Null);
    let opened = read(&mut s, 2, 0);
    assert_eq!(opened.get("original_hex").text(), "00ff00ff");
    assert_eq!(opened.get("observation").get("encoding").text(), "unselected");
    assert_eq!(opened.get("text"), &Json::Null); assert_eq!(opened.get("match").get("original_hex").text(), "00ff");
    assert_eq!(raw(&mut s, 3, b"outside", 64, 1000, 0).get("matches_seen").number(), 0);
}

#[test]
fn windows_pin_frozen_passages_but_edited_or_forgotten_notes_cannot_receive_old_hits() {
    let mut f = Fixture::new(); f.ordinary(b"cat cat"); f.ordinary(b"cat");
    let mut s = f.restore();
    let first = text(&mut s, 1, "cat", 1, 1000, 0, true);
    let first_id = first.get("passages").array()[0].get("passage").get("passage").number();
    let second_id = first.get("passages").array()[1].get("passage").get("passage").number();
    s.edit_observed_passage(1, 2, first_id, 1, "Edited note", "personal text must remain", || false).unwrap();
    assert!(matches!(s.read_kept_passage_hit(2, 1, 0, || false), Err(DeskSessionError::StaleQuery)));
    s.forget_observed_passage(2, 3, first_id, 2, || false).unwrap();
    let middle = next(&mut s, 1, 2);
    assert_eq!(middle.get("matches_seen").number(), 3);
    assert_eq!(middle.get("passages").array()[0].get("passage").get("label").text(), "Retained passage");
    assert!(s.read_kept_passage_hit(3, 2, 0, || false).is_err());
    let last = next(&mut s, 2, 3);
    assert_eq!(last.get("scope_model_revision").number(), 1);
    assert_eq!(read(&mut s, 3, 0).get("passage").get("passage").number(), second_id);
    let current = text(&mut s, 4, "cat", 64, 1000, 0, true);
    assert_eq!(current.get("matches_seen").number(), 1); assert_eq!(current.get("passage_count").number(), 1);
}

#[test]
fn incomplete_or_malformed_members_never_publish_prefix_counts_or_hide_later_healthy_passages() {
    let mut f = Fixture::new(); f.ordinary(b"cat\xffcat"); f.ordinary(b"cat"); f.ordinary(b"cat");
    f.add(b"cat", 0, DetectedEncoding::Unsupported, range(0, 3), DeskObservedPassageKind::OriginalBytes);
    let mut s = f.restore();
    let full = text(&mut s, 1, "cat", 64, 1000, 0, true);
    assert_eq!(full.get("matches_seen").number(), 2); assert!(!full.get("match_count_complete").flag());
    assert_eq!(full.get("unavailable_passages").number(), 1);
    let bounded = text(&mut s, 2, "cat", 64, 2, 0, true);
    assert_eq!(bounded.get("matches_seen").number(), 0); assert_eq!(bounded.get("scanned_bytes").number(), 0);
    assert_eq!(bounded.get("passages").array()[0].get("state").text(), "unsupported-text");
    assert_eq!(bounded.get("passages").array()[1].get("state").text(), "scan-byte-limit");
    assert_eq!(bounded.get("passages").array()[2].get("state").text(), "unexamined");
    assert_eq!(bounded.get("excluded_passages").number(), 1);
    let bytes = raw(&mut s, 3, b"cat", 64, 1000, 0);
    assert_eq!(bytes.get("matches_seen").number(), 5); assert!(bytes.get("search_complete").flag());
    assert_eq!(bytes.get("excluded_passages").number(), 0);
    let opened = read(&mut s, 3, 0);
    assert_eq!(opened.get("passage_kind").text(), "decoded-text");
    assert!(opened.get("contains_replacements").flag());
    assert_eq!(opened.get("match").get("matched_text"), &Json::Null);
}

#[test]
fn counted_windows_and_failed_queries_preserve_exact_authority_and_monotonic_generations() {
    let mut f = Fixture::new(); f.ordinary(&vec![b'a'; 9000]); let mut s = f.restore();
    let count = text(&mut s, 1, "aa", 0, 10000, 0, true);
    assert_eq!(count.get("matches_seen").number(), 8999); assert!(count.get("search_complete").flag());
    assert_eq!(count.get("retained_hits").number(), 0); assert_eq!(count.get("next_start_after"), &Json::Null);
    let after = text(&mut s, 2, "aa", 1, 10000, u64::MAX, true);
    assert_eq!(after.get("matches_seen").number(), 8999); assert!(!after.get("has_more_matches").flag());
    assert_eq!(after.get("skipped_matches").number(), 8999);
    let accepted = text(&mut s, 3, "aa", 1, 10000, 8000, true);
    assert_eq!(accepted.get("hits").array()[0].get("original_range").get("start").number(), 8000);
    for (needle, count, bytes) in [("", 1, 100), ("aa", 4097, 100), ("aa", 1, 32 * 1024 * 1024 + 1)] {
        assert!(s.search_kept_passages(1, 4, needle, count, bytes, 0, true, || false).is_err());
        assert_eq!(s.accepted_passage_query(), Some(3));
    }
    assert!(s.search_kept_passages(1, 4, "aa", 1, 10000, 0, true, || true).is_err_and(|e| e.is_canceled()));
    assert_eq!(s.accepted_passage_query(), Some(3));
    assert_eq!(read(&mut s, 3, 0).get("match").get("original_range").get("start").number(), 8000);
    assert!(s.search_kept_passages(1, 4, "aa", 1, 10000, 0, true, || false).is_err());
    let receipt = json(&s.clear_kept_passage_query(1, 3, || false).unwrap());
    assert_eq!(receipt.get("accepted_passage_query_generation"), &Json::Null);
    assert_eq!(state(&mut s).get("last_passage_query_attempt").number(), 4);
}

#[test]
fn empty_scopes_and_checkpoint_replacement_keep_search_independent_of_personal_state() {
    let mut s = DeskSession::new(owner(), DeskLimits::default()).unwrap();
    let empty = text(&mut s, 1, "cat", 64, 0, 0, false);
    assert!(empty.get("search_complete").flag()); assert_eq!(empty.get("passage_count").number(), 0);
    let mut f = Fixture::new(); let id = f.ordinary(b"cat");
    f.desk.edit_observed_passage(f.desk.revision(), f.desk.last_attempt() + 1, id, 1,
        "not a source match", "secret only in personal note", || false).unwrap();
    s.restore_checkpoint_bytes(0, 1, &f.checkpoint(), || false).unwrap();
    assert_eq!(s.accepted_passage_query(), None);
    assert_eq!(state(&mut s).get("last_passage_query_attempt").number(), 1);
    assert_eq!(text(&mut s, 2, "secret", 64, 1000, 0, true).get("matches_seen").number(), 0);
    let found = text(&mut s, 3, "cat", 64, 1000, 0, true);
    assert_eq!(found.get("passages").array()[0].get("passage").get("body").text(), "secret only in personal note");
    let before = state(&mut s).get("observed_passages").clone();
    assert_eq!(read(&mut s, 3, 0).get("text").text(), "cat");
    assert_eq!(state(&mut s).get("observed_passages"), &before);
}
