#![forbid(unsafe_code)]

//! Bounded inverted runs over immutable raw trigrams. A posting names a
//! document, never a match. Full runs are sorted as they fill; finalization
//! sorts at most one run. Candidate cursors merge exact posting ranges with
//! mandatory fallback members, preserving capture order without a file-sized
//! query allocation or a global sort.

use std::{cmp::Ordering, collections::{BinaryHeap, binary_heap::PeekMut}, mem::size_of};
use super::{IndexError, Segment, SegmentCoverage, any_gram_variant, ascii_variants,
    compatible_needle, utf16_gram_prefix};
use crate::{ParsedQuery, QueryOptions, SearchMode, UnicodeNormalization};
use fcb_source::DetectedEncoding;

const RUN_LEN: usize = 4096;
// Extra acceleration has an independent absolute bound. Files beyond it
// remain searchable through the ordinary segment probe and exact verifier.
const MAX_POSTINGS: usize = 2 * 1024 * 1024;
const NONE: u32 = u32::MAX;
// UTF-8 lists retain their prefix ordering. Validated UTF-16 members have two
// disjoint lists, with the unsafe-for-ASCII-lowercase class first.
const WIDE_START: usize = 4;
const FALLBACK_CLASSES: usize = WIDE_START + 2;
pub(crate) const MAX_CANDIDATE_ADVANCE_WORK: usize = RUN_LEN;

#[derive(Clone, Copy, Debug)]
struct Fallback { ordinal: u32, next: u32 }
#[derive(Clone, Copy, Debug)]
struct FallbackList { head: u32, tail: u32, count: usize }
impl Default for FallbackList {
    fn default() -> Self { Self { head: NONE, tail: NONE, count: 0 } }
}

#[derive(Debug, Default)]
pub(crate) struct CandidateIndex {
    postings: Vec<u64>,
    fallback: Vec<Fallback>,
    lists: [FallbackList; FALLBACK_CLASSES],
    documents: usize,
    source_bytes: u64,
    largest_capture: u64,
}
impl CandidateIndex {
    pub(super) fn allocation_bytes(documents: usize, grams: usize) -> Result<usize, IndexError> {
        if documents >= NONE as usize { return Err(IndexError::LimitExceeded); }
        grams.min(MAX_POSTINGS).checked_mul(size_of::<u64>())
            .and_then(|n| documents.checked_mul(size_of::<Fallback>()).and_then(|f| n.checked_add(f)))
            .ok_or(IndexError::LimitExceeded)
    }
    pub(super) fn new(documents: usize, grams: usize) -> Result<Self, IndexError> {
        Self::allocation_bytes(documents, grams)?;
        let mut value = Self::default();
        value.postings.try_reserve_exact(grams.min(MAX_POSTINGS)).map_err(|_| IndexError::AllocationFailed)?;
        value.fallback.try_reserve_exact(documents).map_err(|_| IndexError::AllocationFailed)?;
        if value.postings.capacity() > grams.min(MAX_POSTINGS) || value.fallback.capacity() > documents {
            return Err(IndexError::ResourceDenied);
        }
        Ok(value)
    }
    pub(super) fn append(&mut self, ordinal: usize, segment: &Segment, grams: &[u32],
        source_bytes: usize, canceled: &mut impl FnMut() -> bool) -> Result<(), IndexError> {
        if canceled() { return Err(IndexError::Canceled); }
        if ordinal != self.documents || ordinal >= NONE as usize {
            return Err(IndexError::InvalidManifest);
        }
        let covered = segment.coverage == SegmentCoverage::Indexed
            && grams.len() <= self.postings.capacity() - self.postings.len();
        if covered {
            for (i, &gram) in grams.iter().enumerate() {
                if i % RUN_LEN == 0 && canceled() { return Err(IndexError::Canceled); }
                self.postings.push((u64::from(gram) << 32) | ordinal as u64);
                if self.postings.len() % RUN_LEN == 0 {
                    let start = self.postings.len() - RUN_LEN;
                    self.postings[start..].sort_unstable();
                    if canceled() { return Err(IndexError::Canceled); }
                }
            }
        }
        // Disjoint classes keep fallback retention to one entry per document.
        let class = if !covered { Some(0) }
            else if segment.valid_utf16.is_some() {
                Some(WIDE_START + usize::from(segment.lowercase_ascii_from_ascii))
            } else if !segment.utf8 { Some(1) }
            else if !segment.lowercase_ascii_from_ascii { Some(2) }
            else if !segment.ascii { Some(3) } else { None };
        if let Some(class) = class {
            if self.fallback.len() == self.fallback.capacity() { return Err(IndexError::ResourceDenied); }
            let position = self.fallback.len() as u32;
            self.fallback.push(Fallback { ordinal: ordinal as u32, next: NONE });
            let list = &mut self.lists[class];
            if list.tail == NONE { list.head = position; }
            else { self.fallback[list.tail as usize].next = position; }
            list.tail = position;
            list.count += 1;
        }
        self.documents += 1;
        self.source_bytes = self.source_bytes.saturating_add(source_bytes as u64);
        self.largest_capture = self.largest_capture.max(source_bytes as u64);
        Ok(())
    }
    pub(super) fn finish(&mut self, canceled: &mut impl FnMut() -> bool) -> Result<(), IndexError> {
        if canceled() { return Err(IndexError::Canceled); }
        let tail = self.postings.len() / RUN_LEN * RUN_LEN;
        self.postings[tail..].sort_unstable();
        if canceled() { return Err(IndexError::Canceled); }
        Ok(())
    }
    pub(crate) fn source_bytes_bound(&self, documents: usize) -> u64 {
        (documents as u64).saturating_mul(self.largest_capture).min(self.source_bytes)
    }
    pub(crate) fn unsupported_capacity(&self, options: &QueryOptions) -> usize {
        match options.mode {
            SearchMode::RawBytes => 0,
            SearchMode::DecodedText { .. }
                if options.declared_encoding.is_none() => self.lists[0].count + self.lists[1].count,
            _ => self.documents,
        }
    }
    pub(crate) fn plan(&self, query: &ParsedQuery, options: &QueryOptions,
        canceled: &mut impl FnMut() -> bool) -> Result<Option<CandidatePlan>, IndexError> {
        // Metadata exclusions have their own public counter. Preserve its
        // ordering by visiting those documents through the ordinary route.
        if !query.path_filters.is_empty() || !query.lang_filters.is_empty() {
            return Ok(None);
        }
        let fallback_classes = match options.mode {
            SearchMode::RawBytes => 1,
            SearchMode::DecodedText { .. }
                if !matches!(options.declared_encoding, None | Some(DetectedEncoding::Utf8 { .. })) => return Ok(None),
            SearchMode::DecodedText { case_sensitive: true, normalization: UnicodeNormalization::Exact } => 2,
            SearchMode::DecodedText { case_sensitive: false, normalization: UnicodeNormalization::Exact } => 3,
            SearchMode::DecodedText { .. } => 4,
        };
        let mut best: Option<CandidatePlan> = None;
        for term in std::iter::once(query.primary_needle.as_str())
            .chain(query.conjunction_terms.iter().map(String::as_str)).take(crate::MAX_QUERY_TOKENS) {
            let bytes = term.as_bytes();
            if bytes.len() < 3 || !compatible_needle(bytes, options.mode) { continue; }
            // A missing UTF-8 spelling does not rule out an encoded match.
            // Probe one necessary gram in each byte order only when the BOM
            // and scalar proof agree with the query. One BMP unit has no such
            // trigram and must keep the UTF-16 member-by-member fallback.
            let mut wide_fallbacks = if options.mode == SearchMode::RawBytes { 0 } else { 2 };
            let mut wide_prefixes = None;
            if options.declared_encoding.is_none()
                && let SearchMode::DecodedText { case_sensitive, normalization: UnicodeNormalization::Exact } = options.mode
                && self.lists[WIDE_START..].iter().any(|list| list.count != 0)
            {
                let (little, len) = utf16_gram_prefix(term, DetectedEncoding::Utf16Le);
                if len >= 3 {
                    let (big, _) = utf16_gram_prefix(term, DetectedEncoding::Utf16Be);
                    wide_prefixes = Some((little, big, len));
                    wide_fallbacks = usize::from(!case_sensitive);
                }
            }
            let last = bytes.len() - 3;
            for (sample, offset) in [0, last / 2, last].into_iter().enumerate() {
                if canceled() { return Err(IndexError::Canceled); }
                let mut plan = CandidatePlan { keys: [0; 24], key_count: 0, ranges: 0,
                    posting_count: 0, fallback_classes, wide_fallbacks, documents: 0, source_bytes: 0 };
                let insensitive = ascii_variants(options.mode);
                plan.add_gram(&bytes[offset..offset + 3], insensitive);
                if let Some((little, big, len)) = &wide_prefixes {
                    let last = len - 3;
                    let offset = [0, last / 2, last][sample];
                    plan.add_gram(&little[offset..offset + 3], insensitive);
                    plan.add_gram(&big[offset..offset + 3], insensitive);
                }
                for run in self.postings.chunks(RUN_LEN) {
                    if canceled() { return Err(IndexError::Canceled); }
                    for &key in &plan.keys[..plan.key_count] {
                        let (start, end) = equal_range(run, key);
                        plan.ranges += usize::from(start < end);
                        plan.posting_count += end - start;
                    }
                }
                let fallback_count: usize = plan.fallbacks(self).map(|list| list.count).sum();
                plan.documents = plan.posting_count.saturating_add(fallback_count);
                if best.as_ref().is_none_or(|previous| plan.documents < previous.documents) {
                    best = Some(plan);
                }
                if plan.posting_count == 0 { break; }
            }
            if best.as_ref().is_some_and(|plan| plan.documents == 0) { break; }
        }
        if let Some(plan) = &mut best {
            plan.source_bytes = self.source_bytes_bound(plan.documents);
            plan.ranges += plan.fallbacks(self).filter(|list| list.head != NONE).count();
        }
        Ok(best)
    }
}
fn equal_range(run: &[u64], key: u32) -> (usize, usize) {
    let start = run.partition_point(|&posting| (posting >> 32) < u64::from(key));
    let end = start + run[start..].partition_point(|&posting| (posting >> 32) == u64::from(key));
    (start, end)
}
#[derive(Clone, Copy)]
pub(crate) struct CandidatePlan {
    // At most eight ASCII case variants for each of three encodings.
    keys: [u32; 24],
    key_count: usize,
    ranges: usize,
    posting_count: usize,
    fallback_classes: usize,
    wide_fallbacks: usize,
    documents: usize,
    source_bytes: u64,
}
impl CandidatePlan {
    fn fallbacks(self, index: &CandidateIndex) -> impl Iterator<Item = &FallbackList> {
        index.lists[..self.fallback_classes].iter()
            .chain(&index.lists[WIDE_START..WIDE_START + self.wide_fallbacks])
    }

    fn add_gram(&mut self, bytes: &[u8], insensitive: bool) {
        any_gram_variant(bytes, insensitive, |key| {
            if !self.keys[..self.key_count].contains(&key) {
                self.keys[self.key_count] = key;
                self.key_count += 1;
            }
            false
        });
    }

    pub(crate) fn allocation_bytes(self) -> Result<usize, IndexError> {
        self.ranges.checked_mul(size_of::<Head>()).ok_or(IndexError::LimitExceeded)
    }
    pub(crate) const fn source_bytes(self) -> u64 { self.source_bytes }
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct Head { ordinal: u32, position: usize, end: usize, fallback: bool }
impl Ord for Head {
    fn cmp(&self, other: &Self) -> Ordering {
        // BinaryHeap is a maximum heap; reverse the document-first ordering.
        (other.ordinal, other.fallback, other.position, other.end)
            .cmp(&(self.ordinal, self.fallback, self.position, self.end))
    }
}
impl PartialOrd for Head {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> { Some(self.cmp(other)) }
}
pub(crate) struct CandidateCursor { heads: BinaryHeap<Head> }
pub(crate) enum CandidateAdvance { Ready(usize), Exhausted, Pending }
impl CandidateCursor {
    pub(crate) fn new(index: &CandidateIndex, plan: CandidatePlan,
        canceled: &mut impl FnMut() -> bool) -> Result<Self, IndexError> {
        let mut heads = BinaryHeap::new();
        heads.try_reserve_exact(plan.ranges).map_err(|_| IndexError::AllocationFailed)?;
        if heads.capacity() > plan.ranges { return Err(IndexError::ResourceDenied); }
        for (number, run) in index.postings.chunks(RUN_LEN).enumerate() {
            if canceled() { return Err(IndexError::Canceled); }
            for &key in &plan.keys[..plan.key_count] {
                let (start, end) = equal_range(run, key);
                if start < end {
                    heads.push(Head { ordinal: run[start] as u32, position: number * RUN_LEN + start,
                        end: number * RUN_LEN + end, fallback: false });
                }
            }
        }
        for list in plan.fallbacks(index) {
            if list.head != NONE {
                heads.push(Head { ordinal: index.fallback[list.head as usize].ordinal,
                    position: list.head as usize, end: 0, fallback: true });
            }
        }
        if canceled() { return Err(IndexError::Canceled); }
        Ok(Self { heads })
    }
    pub(crate) fn advance_to(&mut self, minimum: usize, index: &CandidateIndex,
        remaining_work: &mut usize, canceled: &mut impl FnMut() -> bool) -> Result<CandidateAdvance, IndexError> {
        // A large explicit scope can exclude a long fallback chain. Bound that
        // metadata work too, retaining progress across calls instead of walking
        // the universe before the next cancellation/document quantum.
        while *remaining_work > 0 {
            if canceled() { return Err(IndexError::Canceled); }
            let Some(mut head) = self.heads.peek_mut() else { return Ok(CandidateAdvance::Exhausted); };
            if head.ordinal as usize >= minimum { return Ok(CandidateAdvance::Ready(head.ordinal as usize)); }
            *remaining_work -= 1;
            if head.fallback {
                let next = index.fallback[head.position].next;
                if next == NONE { PeekMut::pop(head); }
                else {
                    head.position = next as usize;
                    head.ordinal = index.fallback[next as usize].ordinal;
                }
            } else {
                let remaining = &index.postings[head.position..head.end];
                let skip = remaining.partition_point(|&posting| (posting as u32 as usize) < minimum);
                if skip == remaining.len() { PeekMut::pop(head); }
                else {
                    head.position += skip;
                    head.ordinal = index.postings[head.position] as u32;
                }
            }
        }
        Ok(CandidateAdvance::Pending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fcb_core::{ArenaOwnerId, QueryGeneration};

    fn options() -> QueryOptions {
        QueryOptions::new(QueryGeneration::new(ArenaOwnerId::new(812).unwrap(), 1).unwrap())
    }
    fn segment(coverage: SegmentCoverage) -> Segment {
        Segment { tail: [0; 2], tail_len: 0, start: 0, len: 0, utf8: true,
            ascii: true, lowercase_ascii_from_ascii: true, valid_utf16: None, coverage }
    }
    fn advance(cursor: &mut CandidateCursor, minimum: usize, index: &CandidateIndex) -> CandidateAdvance {
        let mut work = MAX_CANDIDATE_ADVANCE_WORK;
        cursor.advance_to(minimum, index, &mut work, &mut || false).unwrap()
    }

    #[test]
    fn optional_posting_capacity_refusal_retains_the_whole_document_as_fallback() {
        let mut index = CandidateIndex::new(2, 1).unwrap();
        let segment = segment(SegmentCoverage::Indexed);
        index.append(0, &segment, &[0x616263, 0x626364], 4, &mut || false).unwrap();
        index.append(1, &segment, &[0x616263], 3, &mut || false).unwrap();
        index.finish(&mut || false).unwrap();
        let plan = index.plan(&ParsedQuery::parse("abc").unwrap(), &options(), &mut || false).unwrap().unwrap();
        let mut cursor = CandidateCursor::new(&index, plan, &mut || false).unwrap();
        assert!(matches!(advance(&mut cursor, 0, &index), CandidateAdvance::Ready(0)));
        assert!(matches!(advance(&mut cursor, 1, &index), CandidateAdvance::Ready(1)));
        assert!(matches!(advance(&mut cursor, 2, &index), CandidateAdvance::Exhausted));
    }

    #[test]
    fn long_fallback_scope_skips_yield_and_resume_without_losing_a_member() {
        let mut index = CandidateIndex::new(MAX_CANDIDATE_ADVANCE_WORK + 2, 0).unwrap();
        let segment = segment(SegmentCoverage::Uncovered(super::super::UncoveredReason::BuildByteLimit));
        for ordinal in 0..MAX_CANDIDATE_ADVANCE_WORK + 2 {
            index.append(ordinal, &segment, &[], 1, &mut || false).unwrap();
        }
        index.finish(&mut || false).unwrap();
        let plan = index.plan(&ParsedQuery::parse("abc").unwrap(), &options(), &mut || false).unwrap().unwrap();
        let mut cursor = CandidateCursor::new(&index, plan, &mut || false).unwrap();
        assert!(matches!(advance(&mut cursor, MAX_CANDIDATE_ADVANCE_WORK + 1, &index), CandidateAdvance::Pending));
        assert!(matches!(advance(&mut cursor, MAX_CANDIDATE_ADVANCE_WORK + 1, &index),
            CandidateAdvance::Ready(ordinal) if ordinal == MAX_CANDIDATE_ADVANCE_WORK + 1));
    }
}
