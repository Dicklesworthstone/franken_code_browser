//! Regex queries over the existing immutable, authorized capture manifest.
//!
//! No index is required and no literal-only prefilter is consulted. Each worker
//! step examines at most the requested number of whole captures, each subject
//! to the regex engine's source and transition caps. This is a per-member work
//! quantum, not a promise to yield after a smaller number of source bytes.

use std::mem::size_of;
use fcb_core::{ArenaOwnerId, ByteLength, ByteRange, DecodedUtf8Range, FileId,
    QueryGeneration, ResourceAllocationId, ResourceBudget, ResourceLease, SourceRevision};
use fcb_source::CompleteCapture;
use crate::{MembershipState, SearchManifest, SearchManifestId};
use super::{RegexAccumulator, RegexCollectionStats, RegexCoverage, RegexError,
    RegexMatch, RegexOptions, RegexPattern, REGEX_PATTERN_WORKSPACE_BYTES};

pub const MAX_REGEX_QUERY_STEP_FILES: usize = 256;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum RegexQueryError {
    Pattern(RegexError), OwnerMismatch, InvalidLimits, ResourceDenied,
    AllocationFailed, StaleQuery, InvalidHit,
}
impl RegexQueryError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Pattern(error) => error.code(),
            Self::OwnerMismatch => "REGEX_QUERY_OWNER_MISMATCH",
            Self::InvalidLimits => "REGEX_QUERY_INVALID_LIMITS",
            Self::ResourceDenied => "REGEX_QUERY_RESOURCE_DENIED",
            Self::AllocationFailed => "REGEX_QUERY_ALLOCATION_FAILED",
            Self::StaleQuery => "REGEX_QUERY_STALE",
            Self::InvalidHit => "REGEX_QUERY_INVALID_HIT",
        }
    }
}
impl std::fmt::Display for RegexQueryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(self.code()) }
}
impl std::error::Error for RegexQueryError {}
impl From<RegexError> for RegexQueryError {
    fn from(error: RegexError) -> Self { Self::Pattern(error) }
}

/// A compiled pattern and its reservation. Compilation can happen before a
/// host performs source I/O. Multiple queries may borrow this immutable plan;
/// dropping one query does not release another query's pattern admission.
#[derive(Debug)]
pub struct RegexQueryPlan {
    owner: ArenaOwnerId,
    pattern: RegexPattern,
    _lease: ResourceLease,
}
impl RegexQueryPlan {
    pub fn compile(owner: ArenaOwnerId, pattern: &str, budget: &ResourceBudget,
        allocation: ResourceAllocationId) -> Result<Self, RegexQueryError> {
        let charge = REGEX_PATTERN_WORKSPACE_BYTES.checked_add(size_of::<Self>())
            .ok_or(RegexQueryError::InvalidLimits)?;
        let lease = budget.try_reserve_managed(owner, allocation, ByteLength::new(charge as u64))
            .map_err(|_| RegexQueryError::ResourceDenied)?;
        let pattern = RegexPattern::compile(pattern)?;
        Ok(Self { owner, pattern, _lease: lease })
    }
    pub const fn owner(&self) -> ArenaOwnerId { self.owner }
    pub fn pattern(&self) -> &RegexPattern { &self.pattern }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RegexQueryState { Running, Finished, Canceled, Failed }

/// An exact occurrence in one capture of this manifest and query generation.
/// All fields are private so a source range cannot be fabricated as a query hit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RegexQueryHit {
    manifest: SearchManifestId,
    generation: QueryGeneration,
    document: usize,
    row: usize,
    file: FileId,
    revision: SourceRevision,
    occurrence: u64,
    source: RegexMatch,
}
impl RegexQueryHit {
    pub const fn manifest(self) -> SearchManifestId { self.manifest }
    pub const fn generation(self) -> QueryGeneration { self.generation }
    pub const fn file_id(self) -> FileId { self.file }
    pub const fn revision(self) -> SourceRevision { self.revision }
    /// Ordinal among qualified occurrences observed across the manifest.
    /// An incomplete universe does not establish the final global rank.
    pub const fn occurrence_id(self) -> u64 { self.occurrence }
    /// Exact source-local ordinal needed to replay this member's match.
    pub const fn source_occurrence_id(self) -> u64 { self.source.occurrence_id }
    pub const fn original_byte_range(self) -> ByteRange { self.source.original_byte_range }
    pub const fn decoded_range(self) -> DecodedUtf8Range { self.source.decoded_range }
    pub const fn source_match(self) -> RegexMatch { self.source }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RegexIncompleteFile {
    pub file_id: FileId,
    pub revision: SourceRevision,
    pub coverage: RegexCoverage,
    pub scanned_bytes: u64,
    pub transitions: u64,
}

/// Retained rows and diagnostics own their lease. The manifest borrow pins the
/// exact captures, including no-match members, without acquiring source I/O.
/// Source bytes themselves remain charged to their original capture owner.
#[derive(Debug)]
pub struct RegexManifestReport<'source> {
    source: SearchManifest<'source>,
    generation: QueryGeneration,
    options: RegexOptions,
    stats: RegexCollectionStats,
    state: RegexQueryState,
    failure: Option<RegexQueryError>,
    hits: Vec<RegexQueryHit>,
    incomplete: Vec<RegexIncompleteFile>,
    _lease: ResourceLease,
}
impl<'source> RegexManifestReport<'source> {
    pub const fn manifest(&self) -> SearchManifestId { self.source.id() }
    pub const fn generation(&self) -> QueryGeneration { self.generation }
    pub const fn options(&self) -> RegexOptions { self.options }
    pub const fn membership(&self) -> MembershipState { self.source.membership() }
    pub fn known_files(&self) -> usize { self.source.documents().len() + self.source.unavailable().len() }
    pub fn captured_files(&self) -> usize { self.source.documents().len() }
    pub fn unavailable_files(&self) -> &'source [FileId] { self.source.unavailable() }
    pub const fn stats(&self) -> RegexCollectionStats { self.stats }
    pub const fn state(&self) -> RegexQueryState { self.state }
    pub const fn failure(&self) -> Option<RegexQueryError> { self.failure }
    pub fn hits(&self) -> &[RegexQueryHit] { &self.hits }
    pub fn incomplete_files(&self) -> &[RegexIncompleteFile] { &self.incomplete }
    pub const fn matches_seen(&self) -> u64 { self.stats.matches_seen }
    pub const fn result_offset(&self) -> u64 { self.options.skip_matches }
    pub fn skipped_matches(&self) -> u64 { self.options.skip_matches.min(self.stats.matches_seen) }
    pub fn rows_truncated(&self) -> bool { self.stats.matches_seen > self.hits.len() as u64 }
    pub fn has_more_matches(&self) -> bool {
        self.stats.matches_seen.saturating_sub(self.options.skip_matches) > self.hits.len() as u64
    }
    pub fn next_match_offset(&self) -> Option<u64> {
        if self.hits.is_empty() || !self.has_more_matches() { return None; }
        self.options.skip_matches.checked_add(self.hits.len() as u64)
    }
    pub fn is_terminal(&self) -> bool { self.state != RegexQueryState::Running }
    pub fn is_complete(&self) -> bool {
        self.state == RegexQueryState::Finished && self.source.membership() == MembershipState::Closed
            && self.source.unavailable().is_empty() && self.incomplete.is_empty()
            && self.stats.members_examined == self.source.documents().len()
    }
    pub fn validate_delivery(&self, manifest: SearchManifestId, generation: QueryGeneration)
        -> Result<(), RegexQueryError> {
        if manifest != self.manifest() || generation != self.generation { return Err(RegexQueryError::StaleQuery); }
        Ok(())
    }
    pub fn reserved_output_bytes(&self) -> u64 { self._lease.info().bytes().get() }

    /// Resolve only a retained row from this report, against its original
    /// capture. Equal file/revision labels in another manifest cannot substitute
    /// new source bytes. No provider or live pathname is consulted.
    pub fn capture_for_hit(&self, hit: &RegexQueryHit) -> Result<&'source CompleteCapture, RegexQueryError> {
        self.validate_delivery(hit.manifest, hit.generation)?;
        if self.hits.get(hit.row) != Some(hit) { return Err(RegexQueryError::InvalidHit); }
        let document = self.source.documents().get(hit.document).ok_or(RegexQueryError::InvalidHit)?;
        if document.file_id != hit.file || document.capture.request().revision() != hit.revision {
            return Err(RegexQueryError::InvalidHit);
        }
        document.capture.range_bytes(hit.source.original_byte_range).map_err(|_| RegexQueryError::InvalidHit)?;
        Ok(document.capture)
    }
    pub fn hit_bytes(&self, hit: &RegexQueryHit) -> Result<&'source [u8], RegexQueryError> {
        self.capture_for_hit(hit)?.range_bytes(hit.original_byte_range()).map_err(|_| RegexQueryError::InvalidHit)
    }
}

pub struct ManifestRegexQuery<'source, 'plan> {
    plan: &'plan RegexQueryPlan,
    accumulator: RegexAccumulator,
    next: usize,
    report: RegexManifestReport<'source>,
}
impl<'source, 'plan> ManifestRegexQuery<'source, 'plan> {
    pub fn new(source: SearchManifest<'source>, plan: &'plan RegexQueryPlan,
        generation: QueryGeneration, options: RegexOptions, budget: &ResourceBudget,
        allocation: ResourceAllocationId) -> Result<Self, RegexQueryError> {
        if source.id().owner() != plan.owner() || generation.owner() != source.id().owner() {
            return Err(RegexQueryError::OwnerMismatch);
        }
        let accumulator = RegexAccumulator::new(options)?;
        let charge = options.max_matches.checked_mul(size_of::<RegexQueryHit>())
            .and_then(|n| source.documents().len().checked_mul(size_of::<RegexIncompleteFile>())
                .and_then(|m| n.checked_add(m)))
            .and_then(|n| n.checked_add(size_of::<Self>() + size_of::<RegexManifestReport<'_>>()))
            .ok_or(RegexQueryError::InvalidLimits)?;
        let lease = budget.try_reserve_managed(source.id().owner(), allocation, ByteLength::new(charge as u64))
            .map_err(|_| RegexQueryError::ResourceDenied)?;
        let mut hits = Vec::new();
        hits.try_reserve_exact(options.max_matches).map_err(|_| RegexQueryError::AllocationFailed)?;
        let mut incomplete = Vec::new();
        incomplete.try_reserve_exact(source.documents().len()).map_err(|_| RegexQueryError::AllocationFailed)?;
        if hits.capacity() > options.max_matches || incomplete.capacity() > source.documents().len() {
            return Err(RegexQueryError::ResourceDenied);
        }
        let state = if source.documents().is_empty() { RegexQueryState::Finished } else { RegexQueryState::Running };
        Ok(Self { plan, accumulator, next: 0, report: RegexManifestReport {
            source, generation, options, stats: RegexCollectionStats::default(), state,
            failure: None, hits, incomplete, _lease: lease,
        } })
    }
    pub fn report(&self) -> &RegexManifestReport<'source> { &self.report }
    pub fn into_report(self) -> RegexManifestReport<'source> { self.report }
    pub fn cancel(&mut self) {
        if self.report.state == RegexQueryState::Running { self.report.state = RegexQueryState::Canceled; }
    }

    /// Search at most `max_files` complete members on a worker. Zero performs
    /// no scan. A member is at most 1 MiB original/decoded input and consumes
    /// only the remaining global transition allowance. `scratch_allocation`
    /// must not collide with live plan/report/source leases in this budget.
    pub fn step(&mut self, max_files: usize, generation: QueryGeneration,
        budget: &ResourceBudget, scratch_allocation: ResourceAllocationId,
        mut canceled: impl FnMut() -> bool) -> Result<RegexQueryState, RegexQueryError> {
        self.report.validate_delivery(self.report.manifest(), generation)?;
        if max_files > MAX_REGEX_QUERY_STEP_FILES { return Err(RegexQueryError::InvalidLimits); }
        if self.report.is_terminal() { return Ok(self.report.state); }
        if canceled() { self.cancel(); return Ok(self.report.state); }
        for _ in 0..max_files {
            if canceled() { self.cancel(); break; }
            if let Err(error) = self.scan_next(budget, scratch_allocation, &mut canceled) {
                self.report.state = RegexQueryState::Failed;
                self.report.failure = Some(error);
                return Err(error);
            }
            if self.report.is_terminal() { break; }
        }
        Ok(self.report.state)
    }

    fn scan_next(&mut self, budget: &ResourceBudget, scratch_allocation: ResourceAllocationId,
        canceled: &mut impl FnMut() -> bool) -> Result<(), RegexQueryError> {
        let document = &self.report.source.documents()[self.next];
        let charge = self.accumulator.scratch_bytes(document.capture.bytes().len())?;
        let _scratch = if charge == 0 { None } else {
            Some(budget.try_reserve_managed(self.report.source.id().owner(), scratch_allocation,
                ByteLength::new(charge as u64)).map_err(|_| RegexQueryError::ResourceDenied)?)
        };
        let mut member = self.accumulator.scan_capture(document.capture.bytes(), self.plan.pattern(), &mut *canceled)?;
        if canceled() { self.accumulator.cancel_member(&mut member)?; }
        self.report.stats = self.accumulator.stats();
        self.next += 1;
        if member.result.coverage == RegexCoverage::Canceled {
            // Charge the canceled attempt's real work without publishing its
            // rows, count or file diagnostics. Earlier completed output survives.
            self.cancel();
            return Ok(());
        }
        for &source in &member.result.matches {
            self.report.hits.push(RegexQueryHit {
                manifest: self.report.manifest(), generation: self.report.generation,
                document: self.next - 1, row: self.report.hits.len(), file: document.file_id,
                revision: document.capture.request().revision(),
                occurrence: member.global_occurrence_id(&source)?, source,
            });
        }
        if !member.result.is_complete() {
            self.report.incomplete.push(RegexIncompleteFile { file_id: document.file_id,
                revision: document.capture.request().revision(), coverage: member.result.coverage,
                scanned_bytes: member.result.scanned_bytes, transitions: member.result.transitions });
        }
        if self.next == self.report.source.documents().len() { self.report.state = RegexQueryState::Finished; }
        Ok(())
    }
}
