#![forbid(unsafe_code)]

//! Bounded-residency saved-source search and reading. Uses the existing exact
//! streaming matcher/decoder, not a second search engine. Source members stream
//! through bounded buffers. Results retain digest-qualified original ranges;
//! opening a hit verifies its member again and never consults the live source root.
//!
//! Archive opening and explicit full-capture loads remain cancellable worker I/O.
//! A query step performs one bounded source/matcher or integrity-drain quantum;
//! results remain private until the entire observed member matches its saved digest.
//! Global posting queries inspect at most one driver posting/fallback per step.
//! Disk posting queries additionally load at most one verified 16 KiB index page.
//! It is not an interaction callback or a wall-clock latency guarantee.

use std::{io::{Read, Seek}, mem::size_of, sync::Arc};
use crate::{SourceCapture, FramePlan};
use fcb_core::{ArenaOwnerId, ByteLength, ByteRange, FileId, QueryGeneration, ResourceAllocationId,
    ResourceBudget, ResourceLease, SourceRevision};
use super::{CaptureRequest, StreamingNeedle, StreamingMode, StreamReadOptions, StreamReadState,
    StreamReadStep, StreamReadError, RawPath, SourceReader, ReaderLimits, ReaderError,
    ReaderIndexProgress, ReadingTarget, ReadingSeek, ReadingAnchor, ReadingWindow, ReadingWindowOptions};
use super::snapshot_scope::{SnapshotScope, SnapshotSelection};
use super::snapshot_index::{SnapshotIndex, SnapshotIndexError, IndexDecision,
    SnapshotPostings, PostingCandidates, PostingStep};
use super::snapshot_index::paged::{PagedPostings, PagedPostingCandidates, PagedPostingError};
pub use fcb_store::paged_snapshot::{PagedSnapshot, PagedSnapshotError, PagedMember, PagedMemberData,
    SnapshotDirectory, SnapshotIoStats, VerifiedMember, SnapshotReadSession,
    MemberReader, MemberReadState, VerifiedMemberIdentity};
pub use fcb_store::Sha256Digest;
pub mod regex;
mod member_search;
pub(crate) use member_search::MemberSearch;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PagedSearchError {
    Archive(PagedSnapshotError), Search(StreamReadError), OwnerMismatch, IdentityExhausted,
    InvalidLimits, InvalidScope, ResourceDenied, Pending, Canceled, StaleQuery, InvalidHit, IncompleteInput,
    Index(SnapshotIndexError), PagedIndex(PagedPostingError),
}
impl std::fmt::Display for PagedSearchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Archive(error) => write!(f, "{error}"), Self::Search(error) => write!(f, "{error}"),
            Self::Index(error) => write!(f, "{error}"), Self::PagedIndex(error) => write!(f, "{error}"),
            Self::OwnerMismatch => f.write_str("SNAPSHOT_OWNER_MISMATCH"),
            Self::IdentityExhausted => f.write_str("SNAPSHOT_IDENTITY_EXHAUSTED"),
            Self::InvalidLimits => f.write_str("SNAPSHOT_QUERY_INVALID_LIMITS"),
            Self::InvalidScope => f.write_str("SNAPSHOT_QUERY_INVALID_SCOPE"),
            Self::ResourceDenied => f.write_str("SNAPSHOT_RESOURCE_DENIED"),
            Self::Pending => f.write_str("SNAPSHOT_QUERY_PENDING"),
            Self::Canceled => f.write_str("SNAPSHOT_CANCELED"),
            Self::StaleQuery => f.write_str("SNAPSHOT_STALE_QUERY"),
            Self::InvalidHit => f.write_str("SNAPSHOT_INVALID_HIT"),
            Self::IncompleteInput => f.write_str("SNAPSHOT_SEARCH_INCOMPLETE_INPUT"),
        }
    }
}
impl std::error::Error for PagedSearchError {}
impl From<PagedSnapshotError> for PagedSearchError { fn from(e: PagedSnapshotError) -> Self { Self::Archive(e) } }
impl From<StreamReadError> for PagedSearchError { fn from(e: StreamReadError) -> Self { Self::Search(e) } }
impl From<SnapshotIndexError> for PagedSearchError { fn from(e: SnapshotIndexError) -> Self { Self::Index(e) } }
impl From<PagedPostingError> for PagedSearchError {
    fn from(e: PagedPostingError) -> Self {
        if e == PagedPostingError::Index(SnapshotIndexError::Canceled) { Self::Canceled } else { Self::PagedIndex(e) }
    }
}

/// Binds prefilter bytes to the EXACT literal passed to the production matcher.
/// The pattern is borrowed and cannot be changed during a query. This prevents a
/// caller from filtering for one literal and verifying a different one. Its
/// StreamingNeedle backing retains the existing explicit resource reservation.
pub struct IndexedNeedle<'pattern> {
    owner: ArenaOwnerId,
    pattern: &'pattern [u8],
    inner: StreamingNeedle,
}
impl<'pattern> IndexedNeedle<'pattern> {
    pub fn text(owner: ArenaOwnerId, text: &'pattern str, budget: &ResourceBudget,
        allocation: ResourceAllocationId) -> Result<Self, StreamReadError> {
        Self::text_matching(owner, text, true, budget, allocation)
    }
    /// Bind the original literal to the production scalar-lowercase verifier.
    /// ASCII-qualified segments can prune case variants; every incompatible
    /// source and query keeps the ordinary digest-verified fallback route.
    pub fn text_matching(owner: ArenaOwnerId, text: &'pattern str, case_sensitive: bool,
        budget: &ResourceBudget, allocation: ResourceAllocationId) -> Result<Self, StreamReadError> {
        Ok(Self { owner, pattern: text.as_bytes(),
            inner: StreamingNeedle::text_matching(owner, text, case_sensitive, budget, allocation)? })
    }
    pub fn raw(owner: ArenaOwnerId, bytes: &'pattern [u8], budget: &ResourceBudget,
        allocation: ResourceAllocationId) -> Result<Self, StreamReadError> {
        Ok(Self { owner, pattern: bytes, inner: StreamingNeedle::raw(owner, bytes, budget, allocation)? })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PagedQueryOptions {
    pub generation: QueryGeneration,
    pub first_file: FileId,
    pub first_revision: SourceRevision,
    pub max_matches: usize,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PagedQueryState { Pending, Complete, Truncated, Canceled, Failed(PagedSearchError) }
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PagedQueryStats {
    /// Source-directory records actually visited, not the size of known scope.
    pub members_visited: usize,
    pub files_searched: usize,
    pub unsupported_files: usize,
    pub scanned_bytes: u64,
    /// Actual archive source I/O, including integrity drains after early limits.
    pub loaded_bytes: u64,
    pub read_calls: u64,
    /// Peak occupied original-byte buffer length, independent of member length.
    /// The resource lease separately admits the buffers' allocated capacities.
    pub peak_source_bytes: usize,
    /// Actual source bytes/read calls in the most recent query step.
    pub last_step_loaded_bytes: usize,
    pub last_step_read_calls: usize,
    pub last_step_scanned_bytes: usize,
    pub index_candidates: usize,
    /// Posting queries publish this total only once their candidate cursor is
    /// exhausted; before then zero is a conservative lower bound, not a total.
    pub index_eliminated_files: usize,
    pub index_fallback_files: usize,
    pub posting_list_lookups: usize,
    pub posting_entries_visited: usize,
    pub posting_membership_lookups: usize,
    pub posting_cursor_complete: bool,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PagedHit {
    ordinal: usize, file: FileId, revision: SourceRevision, generation: QueryGeneration,
    range: ByteRange, archive: Sha256Digest, source: Sha256Digest,
}
impl PagedHit {
    pub const fn ordinal(self) -> usize { self.ordinal }
    pub const fn file(self) -> FileId { self.file }
    pub const fn revision(self) -> SourceRevision { self.revision }
    pub const fn generation(self) -> QueryGeneration { self.generation }
    pub const fn original_range(self) -> ByteRange { self.range }
    pub const fn archive_digest(self) -> Sha256Digest { self.archive }
    pub const fn source_digest(self) -> Sha256Digest { self.source }
}

pub struct PagedQuery<'archive, 'needle, R: Read + Seek> {
    directory: &'archive SnapshotDirectory,
    source: Option<SnapshotReadSession<'archive, R>>,
    needle: &'needle StreamingNeedle,
    index: Option<(&'needle SnapshotIndex, &'needle [u8])>,
    postings: Option<PostingCandidates<'needle>>,
    paged_postings: Option<PagedPostingCandidates<'needle>>,
    options: PagedQueryOptions,
    selection: SnapshotSelection,
    allocations: [ResourceAllocationId; 3],
    next: usize,
    active: Option<MemberSearch<'archive, 'needle, R>>,
    hits: Vec<PagedHit>,
    matches_seen: u64,
    matching_files: usize,
    count_all_matches: bool,
    skip_matches: u64,
    state: PagedQueryState,
    stats: PagedQueryStats,
    _lease: ResourceLease,
}
impl<'archive, 'needle, R: Read + Seek> PagedQuery<'archive, 'needle, R> {
    /// Allocate fresh host identity intervals; archive ordinals are not trusted
    /// FileIds. allocations = [result table, bounded member scratch, one matcher]. They must
    /// be distinct and must not collide with the retained archive/needle leases.
    pub fn new(archive: &'archive mut PagedSnapshot<R>, needle: &'needle StreamingNeedle,
        options: PagedQueryOptions, budget: &ResourceBudget, allocations: [ResourceAllocationId; 3])
        -> Result<Self, PagedSearchError> {
        Self::new_page(archive, needle, options, 0, false, budget, allocations)
    }
    /// Reverify the fixed archive, skipping qualified occurrences before retaining
    /// a bounded result window. Skipped occurrences consume the same scan work
    /// and contribute to counts; unavailable/unsupported members do not consume
    /// the offset. Use a fresh query generation for each accepted window.
    /// The legacy noncounting zero-cap no-scan policy is preserved.
    pub fn new_page(archive: &'archive mut PagedSnapshot<R>, needle: &'needle StreamingNeedle,
        options: PagedQueryOptions, skip_matches: u64, count_all_matches: bool,
        budget: &ResourceBudget, allocations: [ResourceAllocationId; 3])
        -> Result<Self, PagedSearchError> {
        Self::new_scoped_page(archive, needle, options, SnapshotScope::Archive, skip_matches,
            count_all_matches, budget, allocations)
    }
    /// Freeze raw member membership before source admission, hit offsets or
    /// byte work. Exact witnesses retain the archive's original ordinals.
    #[allow(clippy::too_many_arguments)]
    pub fn new_scoped_page(archive: &'archive mut PagedSnapshot<R>, needle: &'needle StreamingNeedle,
        options: PagedQueryOptions, scope: SnapshotScope<'_>, skip_matches: u64, count_all_matches: bool,
        budget: &ResourceBudget, allocations: [ResourceAllocationId; 3])
        -> Result<Self, PagedSearchError> {
        let selection = scope.select(archive.directory())?;
        let owner = archive.directory().owner();
        if options.generation.owner() != owner || options.first_file.owner() != owner || options.first_revision.owner() != owner {
            return Err(PagedSearchError::OwnerMismatch);
        }
        if options.max_matches > super::streaming::MAX_STREAM_RESULTS
            || allocations[0] == allocations[1] || allocations[0] == allocations[2] || allocations[1] == allocations[2] {
            return Err(PagedSearchError::InvalidLimits);
        }
        if !selection.members.is_empty() {
            let last = (selection.members.end - 1) as u64;
            options.first_file.get().checked_add(last).ok_or(PagedSearchError::IdentityExhausted)?;
            options.first_revision.get().checked_add(last).ok_or(PagedSearchError::IdentityExhausted)?;
        }
        let charge = options.max_matches.checked_mul(size_of::<PagedHit>()).and_then(|n| n.checked_add(size_of::<Self>()))
            .ok_or(PagedSearchError::ResourceDenied)?;
        let lease = budget.try_reserve_managed(owner, allocations[0], ByteLength::new(charge as u64))
            .map_err(|_| PagedSearchError::ResourceDenied)?;
        let mut hits = Vec::new(); hits.try_reserve_exact(options.max_matches).map_err(|_| PagedSearchError::ResourceDenied)?;
        if hits.capacity() > options.max_matches { return Err(PagedSearchError::ResourceDenied); }
        let source = archive.read_session();
        let directory = source.directory();
        let next = selection.members.start;
        Ok(Self { directory, source: Some(source), needle, index: None, postings: None, paged_postings: None,
            options, selection, allocations, next,
            active: None, hits, matches_seen: 0, matching_files: 0, count_all_matches, skip_matches,
            state: PagedQueryState::Pending, stats: PagedQueryStats::default(), _lease: lease })
    }
    /// Count every occurrence in the fixed archive while retaining at most
    /// max_matches witnesses. Zero requests a count-only query. Member and
    /// matcher work remains bounded by the same step and cancellation budgets.
    pub fn new_counting(archive: &'archive mut PagedSnapshot<R>, needle: &'needle StreamingNeedle,
        options: PagedQueryOptions, budget: &ResourceBudget, allocations: [ResourceAllocationId; 3])
        -> Result<Self, PagedSearchError> {
        let mut query = Self::new(archive, needle, options, budget, allocations)?;
        query.count_all_matches = true; Ok(query)
    }
    /// Same exact query, with complete compatible persisted segments allowed to
    /// eliminate files BEFORE loading them. No unchecked caller candidate list.
    /// Missing members, short needles, UTF-16 text and uncovered files retain the
    /// ordinary route. Every candidate still receives digest and match verification.
    pub fn new_indexed(archive: &'archive mut PagedSnapshot<R>, needle: &'needle IndexedNeedle<'_>,
        index: &'needle SnapshotIndex, options: PagedQueryOptions, budget: &ResourceBudget,
        allocations: [ResourceAllocationId; 3]) -> Result<Self, PagedSearchError> {
        Self::new_indexed_scoped_page(archive, needle, index, options, SnapshotScope::Archive,
            0, false, budget, allocations)
    }
    pub fn new_indexed_counting(archive: &'archive mut PagedSnapshot<R>, needle: &'needle IndexedNeedle<'_>,
        index: &'needle SnapshotIndex, options: PagedQueryOptions, budget: &ResourceBudget,
        allocations: [ResourceAllocationId; 3]) -> Result<Self, PagedSearchError> {
        let mut query = Self::new_indexed(archive, needle, index, options, budget, allocations)?;
        query.count_all_matches = true; Ok(query)
    }
    /// Select from a global posting intersection rather than probing all files.
    /// The fallback merge is in the same original member order and uses exactly
    /// this IndexedNeedle's mode/bytes. No candidate-universe allocation occurs.
    pub fn new_postings(archive: &'archive mut PagedSnapshot<R>, needle: &'needle IndexedNeedle<'_>,
        index: &'needle SnapshotPostings, options: PagedQueryOptions, budget: &ResourceBudget,
        allocations: [ResourceAllocationId; 3]) -> Result<Self, PagedSearchError> {
        Self::new_postings_scoped_page(archive, needle, index, options, SnapshotScope::Archive,
            0, false, budget, allocations)
    }
    pub fn new_postings_counting(archive: &'archive mut PagedSnapshot<R>, needle: &'needle IndexedNeedle<'_>,
        index: &'needle SnapshotPostings, options: PagedQueryOptions, budget: &ResourceBudget,
        allocations: [ResourceAllocationId; 3]) -> Result<Self, PagedSearchError> {
        let mut query = Self::new_postings(archive, needle, index, options, budget, allocations)?;
        query.count_all_matches = true; Ok(query)
    }
    /// On-demand index-page variant of the SAME source verification pipeline.
    /// Constructor does no page I/O. Each nonzero step can load one index page
    /// in addition to the existing separately bounded source-member work.
    pub fn new_paged<I: Read + Seek>(archive: &'archive mut PagedSnapshot<R>, needle: &'needle IndexedNeedle<'_>,
        index: &'needle mut PagedPostings<I>, options: PagedQueryOptions, budget: &ResourceBudget,
        allocations: [ResourceAllocationId; 3]) -> Result<Self, PagedSearchError> {
        Self::new_paged_scoped_page(archive, needle, index, options, SnapshotScope::Archive,
            0, false, budget, allocations)
    }
    pub fn new_paged_counting<I: Read + Seek>(archive: &'archive mut PagedSnapshot<R>, needle: &'needle IndexedNeedle<'_>,
        index: &'needle mut PagedPostings<I>, options: PagedQueryOptions, budget: &ResourceBudget,
        allocations: [ResourceAllocationId; 3]) -> Result<Self, PagedSearchError> {
        let mut query = Self::new_paged(archive, needle, index, options, budget, allocations)?;
        query.count_all_matches = true; Ok(query)
    }
    /// In-memory per-member index variant of the same bounded result window.
    pub fn new_indexed_page(archive: &'archive mut PagedSnapshot<R>, needle: &'needle IndexedNeedle<'_>,
        index: &'needle SnapshotIndex, options: PagedQueryOptions, skip_matches: u64,
        count_all_matches: bool, budget: &ResourceBudget, allocations: [ResourceAllocationId; 3])
        -> Result<Self, PagedSearchError> {
        Self::new_indexed_scoped_page(archive, needle, index, options, SnapshotScope::Archive,
            skip_matches, count_all_matches, budget, allocations)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn new_indexed_scoped_page(archive: &'archive mut PagedSnapshot<R>, needle: &'needle IndexedNeedle<'_>,
        index: &'needle SnapshotIndex, options: PagedQueryOptions, scope: SnapshotScope<'_>,
        skip_matches: u64, count_all_matches: bool, budget: &ResourceBudget,
        allocations: [ResourceAllocationId; 3]) -> Result<Self, PagedSearchError> {
        index.validate_directory(archive.directory())?;
        if needle.owner != archive.directory().owner() { return Err(PagedSearchError::OwnerMismatch); }
        let mut query = Self::new_scoped_page(archive, &needle.inner, options, scope,
            skip_matches, count_all_matches, budget, allocations)?;
        query.index = Some((index, needle.pattern));
        Ok(query)
    }
    /// Global postings retain the original member order; only verified matches
    /// consume the result offset, never posting candidates or negative proofs.
    pub fn new_postings_page(archive: &'archive mut PagedSnapshot<R>, needle: &'needle IndexedNeedle<'_>,
        index: &'needle SnapshotPostings, options: PagedQueryOptions, skip_matches: u64,
        count_all_matches: bool, budget: &ResourceBudget, allocations: [ResourceAllocationId; 3])
        -> Result<Self, PagedSearchError> {
        Self::new_postings_scoped_page(archive, needle, index, options, SnapshotScope::Archive,
            skip_matches, count_all_matches, budget, allocations)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn new_postings_scoped_page(archive: &'archive mut PagedSnapshot<R>, needle: &'needle IndexedNeedle<'_>,
        index: &'needle SnapshotPostings, options: PagedQueryOptions, scope: SnapshotScope<'_>,
        skip_matches: u64, count_all_matches: bool, budget: &ResourceBudget,
        allocations: [ResourceAllocationId; 3]) -> Result<Self, PagedSearchError> {
        index.validate_directory(archive.directory())?;
        if needle.owner != archive.directory().owner() { return Err(PagedSearchError::OwnerMismatch); }
        let mut query = Self::new_scoped_page(archive, &needle.inner, options, scope,
            skip_matches, count_all_matches, budget, allocations)?;
        if !matches!(needle.inner.mode(), StreamingMode::OriginalBytes | StreamingMode::ExactText | StreamingMode::LowercaseText) {
            return Ok(query);
        }
        let candidates = index.candidates_matching(needle.pattern, needle.inner.mode() != StreamingMode::OriginalBytes,
            needle.inner.mode() != StreamingMode::LowercaseText);
        query.stats.posting_list_lookups = candidates.stats().list_lookups;
        query.postings = Some(candidates);
        Ok(query)
    }
    /// Demand-paged postings use the same match-offset and coverage semantics.
    pub fn new_paged_page<I: Read + Seek>(archive: &'archive mut PagedSnapshot<R>,
        needle: &'needle IndexedNeedle<'_>, index: &'needle mut PagedPostings<I>,
        options: PagedQueryOptions, skip_matches: u64, count_all_matches: bool,
        budget: &ResourceBudget, allocations: [ResourceAllocationId; 3]) -> Result<Self, PagedSearchError> {
        Self::new_paged_scoped_page(archive, needle, index, options, SnapshotScope::Archive,
            skip_matches, count_all_matches, budget, allocations)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn new_paged_scoped_page<I: Read + Seek>(archive: &'archive mut PagedSnapshot<R>,
        needle: &'needle IndexedNeedle<'_>, index: &'needle mut PagedPostings<I>,
        options: PagedQueryOptions, scope: SnapshotScope<'_>, skip_matches: u64, count_all_matches: bool,
        budget: &ResourceBudget, allocations: [ResourceAllocationId; 3]) -> Result<Self, PagedSearchError> {
        index.validate_directory(archive.directory())?;
        if needle.owner != archive.directory().owner() { return Err(PagedSearchError::OwnerMismatch); }
        let mut query = Self::new_scoped_page(archive, &needle.inner, options, scope,
            skip_matches, count_all_matches, budget, allocations)?;
        if !matches!(needle.inner.mode(), StreamingMode::OriginalBytes | StreamingMode::ExactText | StreamingMode::LowercaseText) {
            return Ok(query);
        }
        let candidates = index.candidates_matching(needle.pattern, needle.inner.mode() != StreamingMode::OriginalBytes,
            needle.inner.mode() != StreamingMode::LowercaseText);
        query.stats.posting_list_lookups = candidates.stats().list_lookups;
        query.paged_postings = Some(candidates);
        Ok(query)
    }
    pub const fn state(&self) -> PagedQueryState { self.state }
    pub const fn generation(&self) -> QueryGeneration { self.options.generation }
    pub const fn stats(&self) -> PagedQueryStats { self.stats }
    pub fn cancel(&mut self) {
        self.state = PagedQueryState::Canceled; self.active = None; self.source = None;
    }
    pub fn step(&mut self, step: StreamReadStep, active_generation: QueryGeneration,
        budget: &ResourceBudget, mut canceled: impl FnMut() -> bool) -> Result<PagedQueryState, PagedSearchError> {
        self.stats.last_step_loaded_bytes = 0; self.stats.last_step_read_calls = 0;
        self.stats.last_step_scanned_bytes = 0;
        if active_generation != self.options.generation { self.cancel(); return Err(PagedSearchError::StaleQuery); }
        if canceled() { self.cancel(); return Err(PagedSearchError::Canceled); }
        if self.state != PagedQueryState::Pending { return Ok(self.state); }
        if step.max_bytes == 0 || step.max_calls == 0 || step.max_hits == 0 { return Ok(self.state); }
        let result = self.advance(step, budget, &mut canceled);
        if let Err(error) = result {
            self.active = None; self.source = None;
            self.state = if matches!(error, PagedSearchError::Canceled | PagedSearchError::Archive(PagedSnapshotError::Canceled)) {
                PagedQueryState::Canceled
            } else { PagedQueryState::Failed(error) };
            return Err(error);
        }
        if canceled() { self.cancel(); return Err(PagedSearchError::Canceled); }
        Ok(self.state)
    }
    fn advance(&mut self, step: StreamReadStep, budget: &ResourceBudget,
        canceled: &mut impl FnMut() -> bool) -> Result<(), PagedSearchError> {
        if self.active.is_none() {
            if self.selection.members.is_empty() { self.state = PagedQueryState::Complete; return Ok(()); }
            let selected = if let Some(cursor) = self.paged_postings.as_mut() {
                let result = cursor.step(&mut *canceled)?;
                Some((result, cursor.stats(), cursor.is_finished()))
            } else if let Some(cursor) = self.postings.as_mut() {
                let result = cursor.step();
                Some((result, cursor.stats(), cursor.is_finished()))
            } else { None };
            let (ordinal, posting_decision) = if let Some((result, stats, finished)) = selected {
                self.stats.posting_entries_visited = stats.posting_entries_visited;
                self.stats.posting_membership_lookups = stats.membership_lookups;
                self.stats.posting_cursor_complete = finished;
                match result {
                    PostingStep::Pending => { self.finish_posting_counts()?; return Ok(()); }
                    PostingStep::Finished => {
                        self.finish_posting_counts()?;
                        self.state = PagedQueryState::Complete; return Ok(());
                    }
                    PostingStep::Candidate { ordinal, decision } => (ordinal, Some(decision)),
                }
            } else {
                if self.next == self.selection.members.end { self.state = PagedQueryState::Complete; return Ok(()); }
                let ordinal = self.next; self.next += 1;
                (ordinal, None)
            };
            // Global cursors may inspect candidates outside this selection.
            // Such candidates consume no source admission, hit offset or count.
            if !self.selection.members.contains(&ordinal) {
                self.finish_posting_counts()?;
                return Ok(());
            }
            self.stats.members_visited += 1;
            let member = self.directory.member(ordinal).ok_or(PagedSearchError::InvalidHit)?;
            if matches!(member.data, PagedMemberData::Unavailable(_)) { return Ok(()); }
            let decision = match (posting_decision, self.index) {
                (Some(decision), _) => Some(decision),
                (None, Some((index, pattern))) => Some(if self.needle.mode() == StreamingMode::OriginalBytes {
                    index.raw_decision(ordinal, pattern)
                } else if self.needle.mode() == StreamingMode::ExactText {
                    index.text_decision(ordinal, std::str::from_utf8(pattern).ok())
                } else if self.needle.mode() == StreamingMode::LowercaseText {
                    index.text_decision_matching(ordinal, std::str::from_utf8(pattern).ok(), false)
                } else { IndexDecision::Fallback }),
                _ => None,
            };
            if let Some(decision) = decision {
                match decision {
                    IndexDecision::Excluded => { self.stats.index_eliminated_files += 1; return Ok(()); }
                    IndexDecision::Verify => self.stats.index_candidates += 1,
                    IndexDecision::Fallback => self.stats.index_fallback_files += 1,
                }
            }
            self.finish_posting_counts()?;
            let file = FileId::new(self.options.first_file.owner(), self.options.first_file.get() + ordinal as u64)
                .map_err(|_| PagedSearchError::IdentityExhausted)?;
            let revision = SourceRevision::new(file.owner(), self.options.first_revision.get() + ordinal as u64)
                .map_err(|_| PagedSearchError::IdentityExhausted)?;
            let PagedMemberData::Captured { byte_length: length, .. } = member.data else {
                return Err(PagedSearchError::InvalidHit);
            };
            // Preserve the legacy noncounting zero cap: verify the member in
            // bounded steps, but do not run the primary matcher or publish hits.
            let verify_only = !self.count_all_matches && self.options.max_matches == 0 && length > 0;
            let request = CaptureRequest::new(file, revision).map_err(|_| PagedSearchError::OwnerMismatch)?;
            let mut options = StreamReadOptions::new(self.options.generation);
            let remaining = self.options.max_matches.saturating_sub(self.hits.len());
            // A full result table is not proof of another occurrence. Keep one
            // bounded lookahead slot in later members; never append it to hits.
            // Preserve the explicit zero-limit API's no-scan behavior.
            options.max_matches = if self.count_all_matches || self.options.max_matches == 0 { remaining }
                else { remaining.max(1) };
            options.max_bytes = length as u64;
            options.max_read_calls = fcb_store::paged_snapshot::MAX_SNAPSHOT_READ_CALLS;
            let file_skip = self.skip_matches.saturating_sub(self.matches_seen);
            let session = self.source.take().ok_or(PagedSearchError::Pending)?;
            self.active = Some(MemberSearch::new(session, ordinal, request, self.needle, options,
                file_skip, self.count_all_matches, verify_only, budget,
                [self.allocations[1], self.allocations[2]])?);
        }
        let query = self.active.as_mut().ok_or(PagedSearchError::Pending)?;
        let before = query.stats();
        let result = query.step(step, self.options.generation, &mut *canceled);
        let after = query.stats();
        self.stats.scanned_bytes += after.scanned_bytes - before.scanned_bytes;
        self.stats.loaded_bytes += after.io.bytes_read - before.io.bytes_read;
        self.stats.read_calls += after.io.read_calls - before.io.read_calls;
        self.stats.peak_source_bytes = self.stats.peak_source_bytes.max(after.peak_source_bytes);
        self.stats.last_step_loaded_bytes = after.last_step_loaded_bytes;
        self.stats.last_step_read_calls = after.last_step_read_calls;
        self.stats.last_step_scanned_bytes = after.last_step_scanned_bytes as usize;
        if !result? { return Ok(()); }
        let (session, verified, report) = self.active.take().ok_or(PagedSearchError::Pending)?.finish()?;
        self.source = Some(session);
        let Some(report) = report else { self.state = PagedQueryState::Truncated; return Ok(()); };
        match report.state() {
            StreamReadState::Complete | StreamReadState::Truncated => {
                if self.count_all_matches && report.state() != StreamReadState::Complete {
                    return Err(PagedSearchError::IncompleteInput);
                }
                self.stats.files_searched += 1;
                let remaining = self.options.max_matches.saturating_sub(self.hits.len());
                if report.matches_seen() > 0 { self.matching_files += 1; }
                let file_skip = self.skip_matches.saturating_sub(self.matches_seen);
                self.matches_seen += if self.count_all_matches { report.matches_seen() }
                    else { report.matches_seen().min(file_skip.saturating_add(remaining as u64).saturating_add(1)) };
                for hit in report.hits().iter().take(remaining) {
                    self.hits.push(PagedHit { ordinal: verified.ordinal(), file: report.request().file(),
                        revision: report.request().revision(), generation: self.options.generation,
                        range: hit.original_range(), archive: verified.archive_digest(), source: verified.source_digest() });
                }
                if !self.count_all_matches && (report.state() == StreamReadState::Truncated
                    || report.matches_seen().saturating_sub(file_skip) > remaining as u64) {
                    self.state = PagedQueryState::Truncated;
                }
            }
            StreamReadState::UnsupportedText => {
                // All text results from an unsupported member are discarded,
                // matching whole-capture semantics. Raw-byte search remains valid.
                self.stats.unsupported_files += 1;
            }
            StreamReadState::Canceled => return Err(PagedSearchError::Canceled),
            StreamReadState::Failed(error) => return Err(error.into()),
            _ => return Err(PagedSearchError::IncompleteInput),
        }
        Ok(())
    }
    /// A global posting cursor proves negatives only when exhausted. Its own
    /// totals describe the whole archive; derive selected negatives from the
    /// selected captured denominator and selected emitted candidates instead.
    fn finish_posting_counts(&mut self) -> Result<(), PagedSearchError> {
        if self.stats.posting_cursor_complete {
            self.stats.index_eliminated_files = self.selection.captured
                .checked_sub(self.stats.index_candidates)
                .and_then(|n| n.checked_sub(self.stats.index_fallback_files))
                .ok_or(PagedSearchError::InvalidHit)?;
        }
        Ok(())
    }
    /// Only terminal nonfailed output is publishable. A failed digest check or
    /// stale request cannot become an apparently complete partial result table.
    pub fn finish(self) -> Result<PagedReport, PagedSearchError> {
        match self.state {
            PagedQueryState::Pending => return Err(PagedSearchError::Pending),
            PagedQueryState::Canceled => return Err(PagedSearchError::Canceled),
            PagedQueryState::Failed(error) => return Err(error),
            _ => {},
        }
        let directory = self.directory;
        Ok(PagedReport { archive: directory.digest(), generation: self.options.generation,
            discovery_complete: self.selection.complete,
            selected_members: self.selection.members.len(), captured_members: self.selection.captured,
            unavailable: self.selection.unavailable(),
            truncated: self.state == PagedQueryState::Truncated || self.matches_seen > self.hits.len() as u64,
            input_complete: self.state == PagedQueryState::Complete, count_all_matches: self.count_all_matches,
            max_matches: self.options.max_matches, skip_matches: self.skip_matches,
            matching_files: self.matching_files, hits: self.hits,
            matches_seen: self.matches_seen, stats: self.stats, _lease: self._lease })
    }
}

pub struct PagedReport {
    archive: Sha256Digest, generation: QueryGeneration, discovery_complete: bool,
    selected_members: usize, captured_members: usize,
    unavailable: usize, truncated: bool, input_complete: bool, count_all_matches: bool,
    max_matches: usize, skip_matches: u64, matching_files: usize, hits: Vec<PagedHit>, matches_seen: u64,
    stats: PagedQueryStats, _lease: ResourceLease,
}
impl PagedReport {
    pub fn hits(&self) -> &[PagedHit] { &self.hits }
    pub const fn matches_seen(&self) -> u64 { self.matches_seen }
    /// Requested offset and actually observed preceding matches are distinct
    /// when a window begins beyond the available or fully verified input.
    pub const fn skip_matches(&self) -> u64 { self.skip_matches }
    pub fn skipped_matches(&self) -> u64 { self.skip_matches.min(self.matches_seen) }
    /// At least one verified match after this window was omitted. Count-only
    /// queries can know this without retaining any navigable result rows.
    /// False does not establish complete coverage; consult `is_complete`.
    pub fn has_more_matches(&self) -> bool {
        self.matches_seen.saturating_sub(self.skipped_matches()) > self.hits.len() as u64
    }
    /// Continue only after retaining rows that advance the requested offset.
    /// A zero-row count/probe may report omitted matches, but repeating it at
    /// the same offset is not a continuation; request a positive row limit.
    pub fn next_match_offset(&self) -> Option<u64> {
        if !self.has_more_matches() || self.hits.is_empty() { return None; }
        self.skipped_matches().checked_add(self.hits.len() as u64)
            .filter(|next| *next > self.skip_matches)
    }
    pub const fn selected_members(&self) -> usize { self.selected_members }
    pub const fn captured_members(&self) -> usize { self.captured_members }
    pub const fn membership_complete(&self) -> bool { self.discovery_complete }
    pub const fn unavailable_files(&self) -> usize { self.unavailable }
    pub const fn truncated(&self) -> bool { self.truncated }
    pub const fn count_all_matches(&self) -> bool { self.count_all_matches }
    pub const fn max_matches(&self) -> usize { self.max_matches }
    pub const fn matching_files(&self) -> usize { self.matching_files }
    pub fn retained_matching_files(&self) -> usize {
        self.hits.iter().enumerate().filter(|(position, hit)|
            *position == 0 || self.hits[*position - 1].ordinal != hit.ordinal).count()
    }
    pub const fn stats(&self) -> PagedQueryStats { self.stats }
    pub const fn archive_digest(&self) -> Sha256Digest { self.archive }
    pub const fn is_complete(&self) -> bool {
        self.discovery_complete && self.unavailable == 0 && self.input_complete && self.stats.unsupported_files == 0
    }
    pub fn validate_delivery(&self, archive: Sha256Digest, generation: QueryGeneration) -> Result<(), PagedSearchError> {
        if self.archive != archive || self.generation != generation { return Err(PagedSearchError::StaleQuery); }
        Ok(())
    }
}

/// A selected member's exact bytes and their independent lease. It remains
/// readable after the archive and its directory have been released. The facade
/// intentionally does not expose a cloneable uncharged SourceCapture.
pub struct PagedCapture {
    source: SourceCapture, ordinal: usize, archive: Sha256Digest, digest: Sha256Digest, _lease: ResourceLease,
}
impl PagedCapture {
    pub fn load<R: Read + Seek>(archive: &mut PagedSnapshot<R>, ordinal: usize,
        file: FileId, revision: SourceRevision, budget: &ResourceBudget,
        allocations: [ResourceAllocationId; 2], mut canceled: impl FnMut() -> bool) -> Result<Self, PagedSearchError> {
        if file.owner() != archive.directory().owner() || revision.owner() != file.owner() { return Err(PagedSearchError::OwnerMismatch); }
        if allocations[0] == allocations[1] { return Err(PagedSearchError::InvalidLimits); }
        let verified = archive.load(ordinal, budget, allocations[0], &mut canceled)?;
        let entry = archive.directory().member(ordinal).ok_or(PagedSearchError::InvalidHit)?;
        let charge = verified.bytes().len().checked_add(entry.path.len().checked_mul(16).ok_or(PagedSearchError::ResourceDenied)?)
            .and_then(|n| n.checked_add(size_of::<Self>() + 256)).ok_or(PagedSearchError::ResourceDenied)?;
        let lease = budget.try_reserve_managed(file.owner(), allocations[1], ByteLength::new(charge as u64))
            .map_err(|_| PagedSearchError::ResourceDenied)?;
        let path = RawPath::from_bytes(entry.path);
        let source = SourceCapture { owner: file.owner(), file, revision,
            logical_path: path.display_escaped().to_string(), bytes: Arc::from(verified.bytes()) };
        if canceled() { return Err(PagedSearchError::Canceled); }
        Ok(Self { source, ordinal, archive: verified.archive_digest(), digest: verified.source_digest(), _lease: lease })
    }
    pub fn open_hit<R: Read + Seek>(archive: &mut PagedSnapshot<R>, hit: PagedHit,
        generation: QueryGeneration, budget: &ResourceBudget, allocations: [ResourceAllocationId; 2],
        canceled: impl FnMut() -> bool) -> Result<Self, PagedSearchError> {
        if hit.generation != generation || hit.archive != archive.directory().digest() { return Err(PagedSearchError::StaleQuery); }
        let capture = Self::load(archive, hit.ordinal, hit.file, hit.revision, budget, allocations, canceled)?;
        capture.hit_bytes(hit)?;
        Ok(capture)
    }
    pub fn bytes(&self) -> &[u8] { &self.source.bytes() }
    pub const fn file(&self) -> FileId { self.source.file() }
    pub const fn revision(&self) -> SourceRevision { self.source.revision() }
    pub const fn source_digest(&self) -> Sha256Digest { self.digest }
    pub fn hit_bytes(&self, hit: PagedHit) -> Result<&[u8], PagedSearchError> {
        if hit.ordinal != self.ordinal || hit.file != self.file() || hit.revision != self.revision()
            || hit.archive != self.archive || hit.source != self.digest { return Err(PagedSearchError::InvalidHit); }
        let (start, end) = hit.range.as_usize_bounds().map_err(|_| PagedSearchError::InvalidHit)?;
        self.bytes().get(start..end).ok_or(PagedSearchError::InvalidHit)
    }
    pub fn frame_plan(&self) -> Result<FramePlan, PagedSearchError> {
        Ok(FramePlan::new(self.source.owner(), self.file(), self.revision(),
            self.source.byte_range().map_err(|_| PagedSearchError::InvalidHit)?))
    }
    pub fn reader(&self, limits: ReaderLimits, budget: &ResourceBudget,
        allocation: ResourceAllocationId) -> Result<PagedReader<'_>, ReaderError> {
        Ok(PagedReader { inner: SourceReader::new(&self.source, limits, budget, allocation)? })
    }
}
/// Restricts the ordinary reader to borrowed outputs, keeping the selected
/// capture's lease alive. There is no SourceCapture getter or Deref escape.
pub struct PagedReader<'a> { inner: SourceReader<'a> }
impl<'a> PagedReader<'a> {
    pub fn progress(&self) -> ReaderIndexProgress { self.inner.progress() }
    pub fn index_step(&mut self, max_bytes: usize, canceled: impl FnMut() -> bool) -> Result<ReaderIndexProgress, ReaderError> {
        self.inner.index_step(max_bytes, canceled)
    }
    pub fn seek(&self, target: ReadingTarget, generation: QueryGeneration) -> Result<ReadingSeek<'a>, ReaderError> {
        self.inner.seek(target, generation)
    }
    pub fn window(&self, anchor: ReadingAnchor, generation: QueryGeneration, options: ReadingWindowOptions,
        budget: &ResourceBudget, allocation: ResourceAllocationId, canceled: impl FnMut() -> bool) -> Result<ReadingWindow<'a>, ReaderError> {
        self.inner.window(anchor, generation, options, budget, allocation, canceled)
    }
}
