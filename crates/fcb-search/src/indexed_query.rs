#![forbid(unsafe_code)]

//! Progressive exact verification over immutable prepared source universes.
//! Borrowed and independently movable queries share the same execution state
//! machine. A step admits bounded documents and original source bytes, yielding
//! inside large captures. This is worker work, not a fixed-duration UI callback.
//! No filesystem calls, runtime, or per-step candidate-universe allocation occurs.
//! Compatible inverted candidates can certify whole gaps of absent files;
//! examined-file counters include those proofs without per-file descriptor reads.

use std::{borrow::Cow, mem::size_of, sync::Arc};
use fcb_core::{ByteLength, FileId, QueryGeneration, ResourceAllocationId, ResourceBudget, ResourceLease};
use crate::index::{EphemeralIndex, IndexError, MembershipState, SearchManifestId};
use crate::index::candidates::{CandidateAdvance, CandidateCursor, CandidateIndex, MAX_CANDIDATE_ADVANCE_WORK};
use crate::index::export::OwnedEphemeralIndex;
use crate::{CaptureQueryScan, MAX_CAPTURE_QUERY_STEP_BYTES, LangFilterKind, ParsedQuery, PathFilterKind, QueryOptions, ReferenceScanOracle,
    SearchCoverage, SearchDocument, SearchMatch, SearchResult};

pub const MAX_QUERY_STEP_DOCUMENTS: usize = 256;
/// Includes retained AST vector/string capacities, not just their lengths.
pub const MAX_OWNED_QUERY_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IndexedQueryState { Running, Finished, Canceled, Failed }

/// Result storage owns its reservation. Borrowed queries borrow unavailable
/// membership; movable queries own a separately admitted copy of those IDs.
/// Source bytes are NOT owned by the report: exact activation still needs the
/// named retained capture. Moving a report never confers filesystem authority.
#[derive(Debug)]
pub struct IndexedSearchReport<'source> {
    manifest: SearchManifestId,
    generation: QueryGeneration,
    result_offset: u64,
    membership: MembershipState,
    unavailable: Cow<'source, [FileId]>,
    known_files: usize,
    examined_files: usize,
    skipped_by_index: usize,
    excluded_by_path: usize,
    scan_attempts: usize,
    fallback_attempts: usize,
    state: IndexedQueryState,
    failure: Option<IndexError>,
    results: SearchResult,
    output_bytes: u64,
    _lease: ResourceLease,
}
impl IndexedSearchReport<'_> {
    pub const fn manifest(&self) -> SearchManifestId { self.manifest }
    pub const fn generation(&self) -> QueryGeneration { self.generation }
    /// Requested zero-based occurrence ordinal; independent of row retention.
    pub const fn result_offset(&self) -> u64 { self.result_offset }
    pub fn skipped_matches(&self) -> u64 {
        self.result_offset.min(self.results.total_matches_counted as u64)
    }
    pub fn has_more_matches(&self) -> bool {
        (self.results.total_matches_counted as u64)
            > self.result_offset.saturating_add(self.results.matches.len() as u64)
    }
    pub fn next_match_offset(&self) -> Option<u64> {
        if !self.has_more_matches() || self.results.matches.is_empty() { return None; }
        self.result_offset.checked_add(self.results.matches.len() as u64)
    }
    pub const fn membership(&self) -> MembershipState { self.membership }
    pub fn unavailable_files(&self) -> &[FileId] { &self.unavailable }
    pub const fn known_files(&self) -> usize { self.known_files }
    pub const fn examined_files(&self) -> usize { self.examined_files }
    pub const fn skipped_by_index(&self) -> usize { self.skipped_by_index }
    pub const fn excluded_by_path(&self) -> usize { self.excluded_by_path }
    pub const fn scan_attempts(&self) -> usize { self.scan_attempts }
    pub const fn fallback_attempts(&self) -> usize { self.fallback_attempts }
    pub const fn state(&self) -> IndexedQueryState { self.state }
    pub const fn failure(&self) -> Option<IndexError> { self.failure }
    pub const fn capture_results(&self) -> &SearchResult { &self.results }
    pub fn is_complete(&self) -> bool {
        self.state == IndexedQueryState::Finished && self.membership == MembershipState::Closed
            && self.unavailable.is_empty() && self.examined_files == self.known_files
            && self.results.is_complete()
    }
    pub fn is_terminal(&self) -> bool { self.state != IndexedQueryState::Running }
    pub fn validate_delivery(&self, manifest: SearchManifestId, generation: QueryGeneration)
        -> Result<(), IndexError> {
        if manifest != self.manifest || generation != self.generation { return Err(IndexError::StaleQuery); }
        Ok(())
    }
    pub const fn reserved_output_bytes(&self) -> u64 { self.output_bytes }
    /// Temporary matcher/decoder reservation held only while a file is active.
    pub fn reserved_scan_bytes(&self) -> u64 {
        self._lease.info().bytes().get().saturating_sub(self.output_bytes)
    }
}

/// Internal access to two OWNERSHIP forms of the same prepared index. No
/// alternative matcher or segment format is selected by this trait.
pub(crate) trait QuerySource {
    fn id(&self) -> SearchManifestId;
    fn membership(&self) -> MembershipState;
    fn count(&self) -> usize;
    fn candidates(&self) -> &CandidateIndex;
    fn source_lease(&self) -> Option<ResourceLease> { None }
    fn document(&self, ordinal: usize) -> SearchDocument<'_>;
    fn may_match(&self, ordinal: usize, query: &ParsedQuery, options: &QueryOptions) -> Result<bool, IndexError>;
    fn fallback(&self, ordinal: usize, options: &QueryOptions, needle: &str) -> bool;
}
impl QuerySource for EphemeralIndex<'_> {
    fn id(&self) -> SearchManifestId { self.manifest().id() }
    fn membership(&self) -> MembershipState { self.manifest().membership() }
    fn count(&self) -> usize { self.manifest().documents().len() }
    fn candidates(&self) -> &CandidateIndex { self.candidate_index() }
    fn document(&self, ordinal: usize) -> SearchDocument<'_> { self.manifest().documents()[ordinal].clone() }
    fn may_match(&self, ordinal: usize, query: &ParsedQuery, options: &QueryOptions) -> Result<bool, IndexError> {
        EphemeralIndex::may_match(self, ordinal, query, options)
    }
    fn fallback(&self, ordinal: usize, options: &QueryOptions, needle: &str) -> bool {
        self.uses_fallback(ordinal, options, needle)
    }
}

/// Source-independent execution state. It is never rebound to a different
/// source universe by public code; the wrappers enforce borrow or instance pins.
struct Execution<'source> {
    options: QueryOptions,
    /// Optional admission-time projection of captured ordinals. Scope exclusion
    /// precedes gram selection, verification work, occurrence and byte quotas.
    selected_documents: Option<Vec<usize>>,
    candidate_cursor: Option<CandidateCursor>,
    next_document: usize,
    active: Option<CaptureQueryScan>,
    active_source_lease: Option<ResourceLease>,
    active_fallback: bool,
    scanner_bytes: u64,
    count_all_matches: bool,
    hit_capacity: usize,
    text_capacity_per_hit: usize,
    report: IndexedSearchReport<'source>,
}
impl<'source> Execution<'source> {
    fn new(index: &impl QuerySource, query: &ParsedQuery, options: QueryOptions,
        unavailable: Cow<'source, [FileId]>, selected_documents: Option<Vec<usize>>, budget: &ResourceBudget,
        allocation: ResourceAllocationId, canceled: impl FnMut() -> bool)
        -> Result<Self, IndexError> {
        Self::new_inner(index, query, options, unavailable, selected_documents, false, 0, budget, allocation, canceled)
    }

    fn new_counting(index: &impl QuerySource, query: &ParsedQuery, options: QueryOptions,
        unavailable: Cow<'source, [FileId]>, selected_documents: Option<Vec<usize>>, budget: &ResourceBudget,
        allocation: ResourceAllocationId, canceled: impl FnMut() -> bool)
        -> Result<Self, IndexError> {
        Self::new_inner(index, query, options, unavailable, selected_documents, true, 0, budget, allocation, canceled)
    }

    fn new_inner(index: &impl QuerySource, query: &ParsedQuery, options: QueryOptions,
        unavailable: Cow<'source, [FileId]>, selected_documents: Option<Vec<usize>>, count_all_matches: bool, result_offset: u64,
        budget: &ResourceBudget, allocation: ResourceAllocationId, mut canceled: impl FnMut() -> bool)
        -> Result<Self, IndexError> {
        if options.generation.owner() != index.id().owner() { return Err(IndexError::OwnerMismatch); }
        ReferenceScanOracle::scan_collection(&[], query, &options)?;
        let document_count = selected_documents.as_ref().map_or(index.count(), Vec::len);
        let candidate_plan = if count_all_matches || options.max_matches > 0 {
            index.candidates().plan(query, &options, &mut canceled)?
        } else { None };
        let source_bytes = if let Some(ordinals) = &selected_documents {
            // Explicit predicates already require a membership projection.
            // Keep its exact source bound: an excluded large capture must not
            // inflate a small scope's retained-row admission.
            let mut bytes = 0u64;
            for &ordinal in ordinals {
                if canceled() { return Err(IndexError::Canceled); }
                bytes = bytes.saturating_add(index.document(ordinal).capture.bytes().len() as u64);
            }
            bytes
        } else { index.candidates().source_bytes_bound(document_count) };
        let hit_bytes = candidate_plan.map_or(source_bytes, |plan| plan.source_bytes().min(source_bytes));
        let hit_capacity = usize::try_from(hit_bytes).unwrap_or(usize::MAX).min(options.max_matches);
        let unsupported_capacity = index.candidates().unsupported_capacity(&options).min(document_count);
        // Charge only the possible original text of one occurrence, including
        // complete contributing scalars inside normalization expansions. A large
        // unrelated capture must not inflate every retained hit's reservation.
        let text_capacity_per_hit = crate::normalized::matched_text_capacity(
            &query.primary_needle, options.mode,
        )?;
        let candidate_bytes = candidate_plan.map(|plan| plan.allocation_bytes()).transpose()?.unwrap_or(0);
        let retained = output_bytes(hit_capacity, unsupported_capacity, text_capacity_per_hit)?
            .checked_add(u64::try_from(candidate_bytes).map_err(|_| IndexError::LimitExceeded)?)
            .ok_or(IndexError::LimitExceeded)?;
        let unavailable_bytes = match &unavailable {
            Cow::Owned(ids) => ids.capacity().checked_mul(size_of::<FileId>()).ok_or(IndexError::LimitExceeded)?,
            Cow::Borrowed(_) => 0,
        };
        let scanner_bytes = u64::try_from(CaptureQueryScan::scratch_bytes(query, &options)?)
            .map_err(|_| IndexError::LimitExceeded)?;
        let reserved = retained.checked_mul(3).and_then(|n| n.checked_add(unavailable_bytes as u64))
            .ok_or(IndexError::LimitExceeded)?;
        let lease = budget.try_reserve_managed(index.id().owner(), allocation, ByteLength::new(reserved))
            .map_err(|_| IndexError::ResourceDenied)?;
        let candidate_cursor = candidate_plan
            .map(|plan| CandidateCursor::new(index.candidates(), plan, &mut canceled)).transpose()?;
        let mut results = SearchResult::empty(SearchCoverage::Exhaustive);
        results.matches.try_reserve_exact(hit_capacity).map_err(|_| IndexError::AllocationFailed)?;
        results.unsupported_files.try_reserve_exact(unsupported_capacity).map_err(|_| IndexError::AllocationFailed)?;
        if results.matches.capacity() > hit_capacity || results.unsupported_files.capacity() > unsupported_capacity {
            return Err(IndexError::ResourceDenied);
        }
        if canceled() { return Err(IndexError::Canceled); }
        let known_files = document_count.checked_add(unavailable.len()).ok_or(IndexError::LimitExceeded)?;
        Ok(Self { options: options.clone(), selected_documents, candidate_cursor, next_document: 0, active: None, active_source_lease: None, active_fallback: false, scanner_bytes, count_all_matches,
            hit_capacity, text_capacity_per_hit,
            report: IndexedSearchReport { manifest: index.id(), generation: options.generation, result_offset,
                membership: index.membership(), unavailable, known_files, examined_files: 0,
                skipped_by_index: 0, excluded_by_path: 0, scan_attempts: 0, fallback_attempts: 0,
                state: IndexedQueryState::Running, failure: None, results, output_bytes: reserved, _lease: lease } })
    }
    fn cancel(&mut self) {
        if self.report.state == IndexedQueryState::Running {
            self.report.state = IndexedQueryState::Canceled;
            self.report.results.coverage = SearchCoverage::CanceledEarly;
            self.release_scan();
        }
    }
    fn release_scan(&mut self) {
        self.active = None;
        self.active_source_lease = None;
        // Shrinking a live reservation cannot require additional capacity.
        let released = self.report._lease.reconcile(ByteLength::new(self.report.output_bytes));
        debug_assert!(released.is_ok());
    }
    fn into_report(mut self) -> IndexedSearchReport<'source> {
        self.release_scan();
        self.report
    }
    fn document_count(&self, index: &impl QuerySource) -> usize {
        self.selected_documents.as_ref().map_or(index.count(), Vec::len)
    }
    fn step(&mut self, index: &impl QuerySource, query: &ParsedQuery, document_budget: usize,
        active_generation: QueryGeneration, canceled: impl FnMut() -> bool) -> Result<(), IndexError> {
        self.step_bounded(index, query, document_budget, MAX_CAPTURE_QUERY_STEP_BYTES,
            active_generation, canceled)
    }
    fn step_bounded(&mut self, index: &impl QuerySource, query: &ParsedQuery, document_budget: usize,
        byte_budget: usize, active_generation: QueryGeneration, mut canceled: impl FnMut() -> bool)
        -> Result<(), IndexError> {
        if active_generation != self.options.generation { self.cancel(); return Err(IndexError::StaleQuery); }
        if canceled() { self.cancel(); }
        if self.report.is_terminal() || document_budget == 0 || byte_budget == 0 { return Ok(()); }
        let mut remaining_bytes = byte_budget.min(MAX_CAPTURE_QUERY_STEP_BYTES);
        let mut candidate_work = MAX_CANDIDATE_ADVANCE_WORK;
        let document_count = self.document_count(index);
        for _ in 0..document_budget.min(MAX_QUERY_STEP_DOCUMENTS) {
            if self.next_document == document_count { break; }
            if canceled() { self.cancel(); break; }
            if self.active.is_none() && self.candidate_cursor.is_some() {
                let minimum = self.selected_documents.as_ref()
                    .map_or(self.next_document, |ordinals| ordinals[self.next_document]);
                // Cursor mutation is private candidate work too. A panicking
                // callback cannot leave partially advanced state resumable.
                self.report.state = IndexedQueryState::Failed;
                let advance = self.candidate_cursor.as_mut().unwrap()
                    .advance_to(minimum, index.candidates(), &mut candidate_work, &mut canceled);
                let candidate = match advance {
                    Ok(CandidateAdvance::Ready(ordinal)) => Some(ordinal),
                    Ok(CandidateAdvance::Exhausted) => None,
                    Ok(CandidateAdvance::Pending) => {
                        self.report.state = IndexedQueryState::Running;
                        break;
                    }
                    Err(IndexError::Canceled) => {
                        self.report.state = IndexedQueryState::Running;
                        self.cancel();
                        break;
                    }
                    Err(error) => { self.report.failure = Some(error); return Err(error); }
                };
                let position = candidate.map_or(document_count, |candidate| {
                    self.selected_documents.as_ref().map_or(candidate.min(document_count), |ordinals|
                        self.next_document + ordinals[self.next_document..]
                            .partition_point(|&ordinal| ordinal < candidate))
                });
                // These selected documents have a negative necessary-term
                // certificate. They count as examined without descriptor reads.
                let skipped = position - self.next_document;
                self.report.examined_files += skipped;
                self.report.skipped_by_index += skipped;
                self.next_document = position;
                self.report.state = IndexedQueryState::Running;
                if position == document_count { break; }
                // A negative gap is one metadata-work item. Preserve a yield
                // and cancellation boundary before the following verifier.
                if skipped > 0 { continue; }
                let ordinal = self.selected_documents.as_ref()
                    .map_or(position, |ordinals| ordinals[position]);
                if candidate != Some(ordinal) { continue; }
            }
            let ordinal = self.selected_documents.as_ref()
                .map_or(self.next_document, |ordinals| ordinals[self.next_document]);
            // A panicking verifier/cancellation callback cannot leave partially
            // consumed candidate state resumable.
            self.report.state = IndexedQueryState::Failed;
            let outcome = self.visit(index, query, ordinal, &mut remaining_bytes, &mut canceled);
            let finished = match outcome {
                Ok(finished) => finished,
                Err(error) => { self.report.failure = Some(error); return Err(error); }
            };
            if self.report.state == IndexedQueryState::Failed { self.report.state = IndexedQueryState::Running; }
            if finished {
                self.next_document += 1;
                self.report.examined_files += 1;
            }
            if !finished || self.report.is_terminal() || remaining_bytes == 0 { break; }
        }
        if canceled() { self.cancel(); }
        if self.report.state == IndexedQueryState::Running && self.next_document == document_count {
            self.report.state = IndexedQueryState::Finished;
        }
        Ok(())
    }
    fn visit(&mut self, index: &impl QuerySource, query: &ParsedQuery, ordinal: usize,
        byte_budget: &mut usize, canceled: &mut impl FnMut() -> bool) -> Result<bool, IndexError> {
        let retained = self.report.results.matches.len();
        let remaining = self.options.max_matches.saturating_sub(retained);
        let skip = self.report.result_offset.saturating_sub(self.report.results.total_matches_counted as u64);
        if self.active.is_none() {
            let doc = index.document(ordinal);
            if !ReferenceScanOracle::matches_path_filters(doc.path, &query.path_filters)
                || !ReferenceScanOracle::matches_lang_filters(doc.path, &query.lang_filters) {
                self.report.excluded_by_path += 1; return Ok(true);
            }
            if (self.count_all_matches || self.options.max_matches > 0)
                && !index.may_match(ordinal, query, &self.options)? {
                self.report.skipped_by_index += 1; return Ok(true);
            }
            self.active_fallback = index.fallback(ordinal, &self.options, &query.primary_needle);
            let mut options = self.options.clone();
            options.max_matches = if self.count_all_matches { remaining }
                else if self.options.max_matches == 0 { 0 } else { remaining.max(1) };
            options.max_bytes_scanned = self.options.max_bytes_scanned
                .map(|limit| limit.saturating_sub(self.report.results.scanned_bytes));
            // The output reservation remains small. Expand this same lease
            // before allocating a file's retained decoder/matcher state, then
            // release the scratch portion when that verifier retires.
            let bytes = self.report.output_bytes.checked_add(self.scanner_bytes).ok_or(IndexError::LimitExceeded)?;
            self.report._lease.reconcile(ByteLength::new(bytes)).map_err(|_| IndexError::ResourceDenied)?;
            self.active_source_lease = index.source_lease();
            match CaptureQueryScan::new(&doc, query, &options, skip, self.count_all_matches) {
                Ok(scan) => self.active = Some(scan),
                Err(error) => { self.release_scan(); return Err(error.into()); }
            }
        }
        let scan = self.active.as_mut().ok_or(IndexError::InvalidManifest)?;
        let consumed = scan.step(*byte_budget, canceled)?;
        *byte_budget = byte_budget.checked_sub(consumed).ok_or(IndexError::LimitExceeded)?;
        let scanned = self.report.results.scanned_bytes.checked_add(consumed as u64)
            .ok_or(IndexError::LimitExceeded)?;
        if self.options.max_bytes_scanned.is_some_and(|limit| scanned > limit) {
            return Err(IndexError::LimitExceeded);
        }
        self.report.results.scanned_bytes = scanned;
        if !scan.is_terminal() { return Ok(false); }
        let child = self.active.take().ok_or(IndexError::InvalidManifest)?.into_result()?;
        self.report.scan_attempts += 1;
        if self.active_fallback { self.report.fallback_attempts += 1; }
        self.release_scan();
        // Child counts include skipped qualified occurrences. A full window
        // from a prior file admits only one global lookahead even though the
        // child verifier needs a nonzero row allowance to inspect that file.
        let counted = if self.count_all_matches { child.total_matches_counted } else {
            let lookahead = skip.saturating_add(remaining as u64).saturating_add(1);
            child.total_matches_counted.min(usize::try_from(lookahead).unwrap_or(usize::MAX))
        };
        let total = self.report.results.total_matches_counted.checked_add(counted).ok_or(IndexError::LimitExceeded)?;
        let take = remaining.min(child.matches.len());
        if take > self.hit_capacity.saturating_sub(retained)
            || child.matches.iter().take(take).any(|hit| hit.matched_text.capacity() > self.text_capacity_per_hit)
            || child.unsupported_files.len() > self.report.results.unsupported_files.capacity()
                .saturating_sub(self.report.results.unsupported_files.len()) {
            return Err(IndexError::ResourceDenied);
        }
        self.report.results.scanned_bytes = scanned;
        self.report.results.total_matches_counted = total;
        self.report.results.matches.extend(child.matches.into_iter().take(take));
        self.report.results.unsupported_files.extend(child.unsupported_files);
        if child.coverage == SearchCoverage::CanceledEarly {
            self.report.state = IndexedQueryState::Canceled;
            self.report.results.coverage = SearchCoverage::CanceledEarly;
        } else if !self.count_all_matches
            && ((total as u64) > self.report.result_offset.saturating_add(self.options.max_matches as u64)
                || matches!(child.coverage, SearchCoverage::TruncatedAtLimit { .. })) {
            self.report.results.coverage = SearchCoverage::TruncatedAtLimit { max_matches: self.options.max_matches };
            self.report.state = IndexedQueryState::Finished;
        } else if self.count_all_matches && matches!(child.coverage, SearchCoverage::TruncatedAtLimit { .. }) {
            return Err(IndexError::LimitExceeded);
        } else if matches!(child.coverage, SearchCoverage::BudgetExhausted { .. }) {
            self.report.results.coverage = SearchCoverage::BudgetExhausted { bytes_scanned: scanned };
            self.report.state = IndexedQueryState::Finished;
        }
        Ok(true)
    }
}

pub struct IndexedQuery<'index, 'source, 'query> {
    index: &'index EphemeralIndex<'source>,
    query: &'query ParsedQuery,
    execution: Execution<'source>,
}
impl<'index, 'source, 'query> IndexedQuery<'index, 'source, 'query> {
    pub fn new(index: &'index EphemeralIndex<'source>, query: &'query ParsedQuery,
        options: QueryOptions, budget: &ResourceBudget, allocation: ResourceAllocationId)
        -> Result<Self, IndexError> {
        let execution = Execution::new(index, query, options, Cow::Borrowed(index.manifest().unavailable()),
            None, budget, allocation, || false)?;
        Ok(Self { index, query, execution })
    }
    pub fn new_counting(index: &'index EphemeralIndex<'source>, query: &'query ParsedQuery,
        options: QueryOptions, budget: &ResourceBudget, allocation: ResourceAllocationId)
        -> Result<Self, IndexError> {
        let execution = Execution::new_counting(index, query, options, Cow::Borrowed(index.manifest().unavailable()),
            None, budget, allocation, || false)?;
        Ok(Self { index, query, execution })
    }
    /// Restart the same immutable universe at an occurrence ordinal, retaining
    /// only max_matches rows. Every preceding occurrence is verified under the
    /// same scan budget. A later window is not a new source observation.
    pub fn new_window(index: &'index EphemeralIndex<'source>, query: &'query ParsedQuery,
        options: QueryOptions, result_offset: u64, count_all_matches: bool,
        budget: &ResourceBudget, allocation: ResourceAllocationId) -> Result<Self, IndexError> {
        let execution = Execution::new_inner(index, query, options, Cow::Borrowed(index.manifest().unavailable()),
            None, count_all_matches, result_offset, budget, allocation, || false)?;
        Ok(Self { index, query, execution })
    }
    pub fn report(&self) -> &IndexedSearchReport<'source> { &self.execution.report }
    pub fn cancel(&mut self) { self.execution.cancel(); }
    pub fn step(&mut self, document_budget: usize, active_generation: QueryGeneration,
        canceled: impl FnMut() -> bool) -> Result<&IndexedSearchReport<'source>, IndexError> {
        self.execution.step(self.index, self.query, document_budget, active_generation, canceled)?;
        Ok(self.report())
    }
    /// Advance an explicit source-byte quantum shared across all visited files.
    /// Matcher state survives pauses within a file; the hard 64 KiB cap still applies.
    pub fn step_with_budget(&mut self, document_budget: usize, byte_budget: usize,
        active_generation: QueryGeneration, canceled: impl FnMut() -> bool)
        -> Result<&IndexedSearchReport<'source>, IndexError> {
        self.execution.step_bounded(self.index, self.query, document_budget, byte_budget,
            active_generation, canceled)?;
        Ok(self.report())
    }
    pub fn run_to_completion(&mut self, mut canceled: impl FnMut() -> bool)
        -> Result<&IndexedSearchReport<'source>, IndexError> {
        while !self.report().is_terminal() {
            self.step(MAX_QUERY_STEP_DOCUMENTS, self.execution.options.generation, &mut canceled)?;
        }
        Ok(self.report())
    }
    pub fn into_report(self) -> IndexedSearchReport<'source> { self.execution.into_report() }
}

/// A movable query cursor bound to one actual owned-index instance, not merely
/// a reusable manifest number or source digest. It owns query/result state, not
/// source bytes. Supply the same index to each step; moving that index is fine.
/// Multiple cursors can independently search it. Dropping a cursor releases only
/// its own state. Step performs no descriptor-universe allocation or gram rebuild.
pub struct OwnedIndexedQuery {
    identity: Arc<()>,
    query: ParsedQuery,
    execution: Execution<'static>,
    _query_lease: ResourceLease,
}
impl OwnedIndexedQuery {
    /// Allocations are [retained AST/unavailable-ID preparation, result state].
    /// The caller transfers an already constructed AST; capacity, not length,
    /// determines retention admission. No source scan occurs during admission.
    pub fn new(index: &OwnedEphemeralIndex, query: ParsedQuery, options: QueryOptions,
        budget: &ResourceBudget, allocations: [ResourceAllocationId; 2],
        canceled: impl FnMut() -> bool) -> Result<Self, IndexError> {
        Self::new_filtered(index, query, options, None, false, 0, budget, allocations, canceled)
    }

    /// Freeze explicit file eligibility before candidate or occurrence limits.
    /// The caller's metadata-only predicate is used during admission and is not
    /// retained or invoked by steps. Empty selection is a valid zero-source
    /// query. Captured ordinals and unavailable IDs share the same selection.
    /// This does not discover or admit files missing from the supplied index;
    /// its original membership state remains authoritative for completeness.
    pub fn new_scoped(index: &OwnedEphemeralIndex, query: ParsedQuery, options: QueryOptions,
        mut includes_file: impl FnMut(FileId) -> bool, budget: &ResourceBudget,
        allocations: [ResourceAllocationId; 2], canceled: impl FnMut() -> bool) -> Result<Self, IndexError> {
        Self::new_filtered(index, query, options, Some(&mut includes_file), false, 0, budget, allocations, canceled)
    }

    /// Counting variants preserve the same bounded result allocation while
    /// verifying all admitted candidates within the shared byte budget.
    pub fn new_counting(index: &OwnedEphemeralIndex, query: ParsedQuery, options: QueryOptions,
        budget: &ResourceBudget, allocations: [ResourceAllocationId; 2],
        canceled: impl FnMut() -> bool) -> Result<Self, IndexError> {
        Self::new_filtered(index, query, options, None, true, 0, budget, allocations, canceled)
    }

    pub fn new_scoped_counting(index: &OwnedEphemeralIndex, query: ParsedQuery, options: QueryOptions,
        mut includes_file: impl FnMut(FileId) -> bool, budget: &ResourceBudget,
        allocations: [ResourceAllocationId; 2], canceled: impl FnMut() -> bool) -> Result<Self, IndexError> {
        Self::new_filtered(index, query, options, Some(&mut includes_file), true, 0, budget, allocations, canceled)
    }

    /// A fresh bounded window over this exact owned index. Skipped matches do
    /// not expand retained output or source ownership. Instances remain pinned.
    pub fn new_window(index: &OwnedEphemeralIndex, query: ParsedQuery, options: QueryOptions,
        result_offset: u64, count_all_matches: bool, budget: &ResourceBudget,
        allocations: [ResourceAllocationId; 2], canceled: impl FnMut() -> bool) -> Result<Self, IndexError> {
        Self::new_filtered(index, query, options, None, count_all_matches, result_offset, budget, allocations, canceled)
    }

    pub fn new_scoped_window(index: &OwnedEphemeralIndex, query: ParsedQuery, options: QueryOptions,
        mut includes_file: impl FnMut(FileId) -> bool, result_offset: u64, count_all_matches: bool,
        budget: &ResourceBudget, allocations: [ResourceAllocationId; 2],
        canceled: impl FnMut() -> bool) -> Result<Self, IndexError> {
        Self::new_filtered(index, query, options, Some(&mut includes_file), count_all_matches,
            result_offset, budget, allocations, canceled)
    }

    fn new_filtered(index: &OwnedEphemeralIndex, query: ParsedQuery, options: QueryOptions,
        mut includes_file: Option<&mut dyn FnMut(FileId) -> bool>, count_all_matches: bool, result_offset: u64,
        budget: &ResourceBudget,
        allocations: [ResourceAllocationId; 2], mut canceled: impl FnMut() -> bool) -> Result<Self, IndexError> {
        if allocations[0] == allocations[1] { return Err(IndexError::InvalidManifest); }
        if canceled() { return Err(IndexError::Canceled); }
        if options.generation.owner() != index.id().owner() { return Err(IndexError::OwnerMismatch); }
        ReferenceScanOracle::scan_collection(&[], &query, &options)?;
        let ast = query_bytes(&query)?;
        if ast > MAX_OWNED_QUERY_BYTES { return Err(IndexError::LimitExceeded); }
        let selection_capacity = if includes_file.is_some() { index.count() } else { 0 };
        let selection_bytes = selection_capacity.checked_mul(size_of::<usize>()).ok_or(IndexError::LimitExceeded)?;
        let bytes = index.unavailable_files().len().checked_mul(size_of::<FileId>())
            .and_then(|n| n.checked_add(selection_bytes))
            .and_then(|n| n.checked_add(ast + size_of::<Self>() + 64)).ok_or(IndexError::LimitExceeded)?;
        let lease = budget.try_reserve_managed(index.id().owner(), allocations[0], ByteLength::new(bytes as u64))
            .map_err(|_| IndexError::ResourceDenied)?;
        let mut unavailable = Vec::new();
        unavailable.try_reserve_exact(index.unavailable_files().len()).map_err(|_| IndexError::AllocationFailed)?;
        if unavailable.capacity() > index.unavailable_files().len() { return Err(IndexError::ResourceDenied); }
        for &file in index.unavailable_files() {
            if canceled() { return Err(IndexError::Canceled); }
            if includes_file.as_mut().is_none_or(|include| include(file)) { unavailable.push(file); }
        }
        let selected_documents = if let Some(include) = includes_file {
            let mut ordinals = Vec::new();
            ordinals.try_reserve_exact(selection_capacity).map_err(|_| IndexError::AllocationFailed)?;
            if ordinals.capacity() > selection_capacity { return Err(IndexError::ResourceDenied); }
            for ordinal in 0..index.count() {
                if canceled() { return Err(IndexError::Canceled); }
                if include(index.document(ordinal).file_id) { ordinals.push(ordinal); }
            }
            Some(ordinals)
        } else { None };
        let execution = Execution::new_inner(index, &query, options, Cow::Owned(unavailable), selected_documents,
            count_all_matches, result_offset, budget, allocations[1], &mut canceled)?;
        Ok(Self { identity: Arc::clone(index.query_identity()), query, execution, _query_lease: lease })
    }
    pub fn report(&self) -> &IndexedSearchReport<'static> { &self.execution.report }
    pub fn cancel(&mut self) { self.execution.cancel(); }
    pub fn step(&mut self, index: &OwnedEphemeralIndex, document_budget: usize,
        generation: QueryGeneration, canceled: impl FnMut() -> bool)
        -> Result<&IndexedSearchReport<'static>, IndexError> {
        // Wrong instances cannot poison or resume a correctly bound cursor.
        if !Arc::ptr_eq(&self.identity, index.query_identity()) { return Err(IndexError::InvalidManifest); }
        self.execution.step(index, &self.query, document_budget, generation, canceled)?;
        Ok(self.report())
    }
    pub fn step_with_budget(&mut self, index: &OwnedEphemeralIndex, document_budget: usize,
        byte_budget: usize, generation: QueryGeneration, canceled: impl FnMut() -> bool)
        -> Result<&IndexedSearchReport<'static>, IndexError> {
        if !Arc::ptr_eq(&self.identity, index.query_identity()) { return Err(IndexError::InvalidManifest); }
        self.execution.step_bounded(index, &self.query, document_budget, byte_budget, generation, canceled)?;
        Ok(self.report())
    }
    pub fn into_report(self) -> IndexedSearchReport<'static> { self.execution.into_report() }
}
impl<'source> EphemeralIndex<'source> {
    pub fn search(&self, query: &ParsedQuery, options: QueryOptions, budget: &ResourceBudget,
        allocation: ResourceAllocationId, canceled: impl FnMut() -> bool)
        -> Result<IndexedSearchReport<'source>, IndexError> {
        let mut session = IndexedQuery::new(self, query, options, budget, allocation)?;
        session.run_to_completion(canceled)?;
        Ok(session.into_report())
    }

    /// Count every qualified occurrence within the verification budget while
    /// retaining at most `options.max_matches` rows (including zero). A complete
    /// report certifies the count over this manifest, independently of how many
    /// rows were retained. Callers must report omitted rows separately.
    pub fn search_counting(&self, query: &ParsedQuery, options: QueryOptions, budget: &ResourceBudget,
        allocation: ResourceAllocationId, canceled: impl FnMut() -> bool)
        -> Result<IndexedSearchReport<'source>, IndexError> {
        let mut session = IndexedQuery::new_counting(self, query, options, budget, allocation)?;
        session.run_to_completion(canceled)?;
        Ok(session.into_report())
    }
}
fn query_bytes(query: &ParsedQuery) -> Result<usize, IndexError> {
    let mut bytes = query.raw_query.capacity().checked_add(query.primary_needle.capacity()).ok_or(IndexError::LimitExceeded)?;
    for (capacity, size) in [(query.conjunction_terms.capacity(), size_of::<String>()),
        (query.exclusion_terms.capacity(), size_of::<String>()),
        (query.path_filters.capacity(), size_of::<PathFilterKind>()),
        (query.lang_filters.capacity(), size_of::<LangFilterKind>())] {
        bytes = capacity.checked_mul(size).and_then(|n| bytes.checked_add(n)).ok_or(IndexError::LimitExceeded)?;
    }
    for text in query.conjunction_terms.iter().chain(&query.exclusion_terms)
        .chain(query.path_filters.iter().map(|filter| match filter { PathFilterKind::Include(s) | PathFilterKind::Exclude(s) => s }))
        .chain(query.lang_filters.iter().map(|filter| match filter { LangFilterKind::Include(s) | LangFilterKind::Exclude(s) => s })) {
        bytes = bytes.checked_add(text.capacity()).ok_or(IndexError::LimitExceeded)?;
    }
    Ok(bytes)
}
fn output_bytes(hits: usize, files: usize, text: usize) -> Result<u64, IndexError> {
    let bytes = size_of::<SearchMatch>().checked_add(text).and_then(|per_hit| per_hit.checked_mul(hits))
        .and_then(|n| files.checked_mul(size_of::<FileId>()).and_then(|f| n.checked_add(f)))
        .and_then(|n| n.checked_add(size_of::<IndexedSearchReport<'_>>() + size_of::<Execution<'_>>()))
        .ok_or(IndexError::LimitExceeded)?;
    u64::try_from(bytes).map_err(|_| IndexError::LimitExceeded)
}
