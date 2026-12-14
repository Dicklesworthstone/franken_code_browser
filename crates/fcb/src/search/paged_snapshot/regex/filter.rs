#![forbid(unsafe_code)]

//! Necessary-literal evidence bound to one compiled Regex, saved archive and
//! selected member interval. Existing substring cursors own encoding policy,
//! posting validation and page I/O. The Boolean plan alone combines their
//! evidence; an individual alternative's absent literal is not a Regex miss.

use std::{io::{Read, Seek}, mem::size_of};
use fcb_core::{ArenaOwnerId, ByteLength, ResourceAllocationId, ResourceBudget, ResourceLease};
use crate::search::paged_snapshot::{PagedMemberData, PagedSearchError, SnapshotDirectory, Sha256Digest};
use crate::search::snapshot_index::{IndexDecision, PostingProbeStats, PostingStep,
    SnapshotIndex, SnapshotIndexError, SnapshotPostings};
use crate::search::snapshot_index::paged::PagedPostings;
use crate::search::snapshot_scope::{SnapshotScope, SnapshotSelection};
use super::{MAX_REGEX_SOURCE_BYTES, RegexPattern};

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub struct SavedRegexIndexStats {
    /// Captured selected members within this pattern's input domain. Finite
    /// width accepts streamed members; unbounded width retains the 1 MiB cap.
    /// Classification precedes query byte/work admission, so candidate/fallback
    /// totals do not imply that the corresponding sources were read.
    pub eligible_files: usize,
    pub literal_probes: usize,
    pub excluded_files: usize,
    pub candidate_files: usize,
    pub fallback_files: usize,
    pub posting_list_lookups: usize,
    pub posting_entries_visited: usize,
    pub posting_membership_lookups: usize,
    pub page_bytes_read: u64,
    pub page_loads: u64,
    pub cache_hits: u64,
}

#[derive(Clone, Copy, Default)]
struct ProbeMask { possible: u16, fallback: u16, force_fallback: bool }

/// A bounded index proof for the exact pattern and frozen saved-source scope.
/// Only constructors consuming validated index types can create this value.
/// A completed filter owns its classifications independently of later index
/// attachment or page-cache changes. It contains no source payloads.
pub struct SavedRegexFilter<'pattern> {
    owner: ArenaOwnerId,
    archive: Sha256Digest,
    archive_members: usize,
    pub(super) selection: SnapshotSelection,
    pub(super) pattern: &'pattern RegexPattern,
    terms: Vec<&'pattern str>,
    masks: Vec<ProbeMask>,
    pub(super) stats: SavedRegexIndexStats,
    _lease: ResourceLease,
}

impl<'pattern> SavedRegexFilter<'pattern> {
    pub const POLICY: &'static str = "necessary-exact-literals-with-source-fallback";

    /// Prepare from trusted per-member FCBI segments without source I/O.
    #[allow(clippy::too_many_arguments)]
    pub fn indexed(index: &SnapshotIndex, directory: &SnapshotDirectory, scope: SnapshotScope<'_>,
        pattern: &'pattern RegexPattern, budget: &ResourceBudget, allocation: ResourceAllocationId,
        mut canceled: impl FnMut() -> bool) -> Result<Self, PagedSearchError> {
        index.validate_directory(directory)?;
        let decoded_limit = decoded_limit(pattern);
        let mut filter = Self::prepare(directory, scope, pattern, budget, allocation,
            |ordinal| index.regex_filterable(ordinal, decoded_limit), &mut canceled)?;
        for probe in 0..filter.terms.len() {
            let literal = filter.terms[probe];
            for ordinal in filter.selection.members.clone() {
                check(&mut canceled)?;
                if filter.masks[ordinal - filter.selection.members.start].force_fallback { continue; }
                let decision = index.text_decision(ordinal, Some(literal));
                filter.record(probe, ordinal, decision)?;
            }
        }
        filter.complete(directory, &mut canceled)?;
        Ok(filter)
    }

    /// Prepare from trusted global FCBO postings. Every literal cursor keeps
    /// unknown, malformed, unindexed and incompatible sources in fallback.
    #[allow(clippy::too_many_arguments)]
    pub fn postings(index: &SnapshotPostings, directory: &SnapshotDirectory, scope: SnapshotScope<'_>,
        pattern: &'pattern RegexPattern, budget: &ResourceBudget, allocation: ResourceAllocationId,
        mut canceled: impl FnMut() -> bool) -> Result<Self, PagedSearchError> {
        index.validate_directory(directory)?;
        let decoded_limit = decoded_limit(pattern);
        let mut filter = Self::prepare(directory, scope, pattern, budget, allocation,
            |ordinal| index.regex_filterable(ordinal, decoded_limit), &mut canceled)?;
        for probe in 0..filter.terms.len() {
            let mut cursor = index.text_candidates(filter.terms[probe]);
            loop {
                check(&mut canceled)?;
                match cursor.step() {
                    PostingStep::Candidate { ordinal, decision } => filter.record(probe, ordinal, decision)?,
                    PostingStep::Pending => {}
                    PostingStep::Finished => break,
                }
            }
            if !cursor.is_finished() { return Err(PagedSearchError::IncompleteInput); }
            filter.record_postings(cursor.stats())?;
        }
        filter.complete(directory, &mut canceled)?;
        Ok(filter)
    }

    /// Prepare from FCBD posting pages. Each cursor step loads at most one
    /// verified page. Failure or cancellation discards every tentative negative
    /// before a source-search report can use it. I/O counters are query deltas.
    #[allow(clippy::too_many_arguments)]
    pub fn paged<I: Read + Seek>(index: &mut PagedPostings<I>, directory: &SnapshotDirectory,
        scope: SnapshotScope<'_>, pattern: &'pattern RegexPattern, budget: &ResourceBudget,
        allocation: ResourceAllocationId, mut canceled: impl FnMut() -> bool)
        -> Result<Self, PagedSearchError> {
        index.validate_directory(directory)?;
        let decoded_limit = decoded_limit(pattern);
        let mut filter = Self::prepare(directory, scope, pattern, budget, allocation,
            |ordinal| index.regex_filterable(ordinal, decoded_limit), &mut canceled)?;
        let before = index.io_stats();
        for probe in 0..filter.terms.len() {
            let mut cursor = index.text_candidates(filter.terms[probe]);
            loop {
                check(&mut canceled)?;
                match cursor.step(&mut canceled)? {
                    PostingStep::Candidate { ordinal, decision } => filter.record(probe, ordinal, decision)?,
                    PostingStep::Pending => {}
                    PostingStep::Finished => break,
                }
            }
            if !cursor.is_finished() { return Err(PagedSearchError::IncompleteInput); }
            filter.record_postings(cursor.stats())?;
        }
        let after = index.io_stats();
        filter.stats.page_bytes_read = after.page_bytes_read.checked_sub(before.page_bytes_read)
            .ok_or(PagedSearchError::InvalidLimits)?;
        filter.stats.page_loads = after.page_loads.checked_sub(before.page_loads)
            .ok_or(PagedSearchError::InvalidLimits)?;
        filter.stats.cache_hits = after.cache_hits.checked_sub(before.cache_hits)
            .ok_or(PagedSearchError::InvalidLimits)?;
        filter.complete(directory, &mut canceled)?;
        Ok(filter)
    }

    pub const fn stats(&self) -> SavedRegexIndexStats { self.stats }

    fn prepare(directory: &SnapshotDirectory, scope: SnapshotScope<'_>, pattern: &'pattern RegexPattern,
        budget: &ResourceBudget, allocation: ResourceAllocationId, mut compatible: impl FnMut(usize) -> bool,
        canceled: &mut impl FnMut() -> bool) -> Result<Self, PagedSearchError> {
        check(canceled)?;
        let selection = scope.select(directory)?;
        let count = pattern.literal_probe_count();
        if count > u16::BITS as usize { return Err(PagedSearchError::InvalidLimits); }
        let charge = selection.members.len().checked_mul(size_of::<ProbeMask>())
            .and_then(|bytes| bytes.checked_add(count * size_of::<&str>()))
            .and_then(|bytes| bytes.checked_add(size_of::<Self>()))
            .ok_or(PagedSearchError::InvalidLimits)?;
        let lease = budget.try_reserve_managed(directory.owner(), allocation, ByteLength::new(charge as u64))
            .map_err(|_| PagedSearchError::ResourceDenied)?;
        let mut masks = Vec::new();
        masks.try_reserve_exact(selection.members.len()).map_err(|_| PagedSearchError::ResourceDenied)?;
        if masks.capacity() > selection.members.len() { return Err(PagedSearchError::ResourceDenied); }
        let mut eligible_files = 0;
        for ordinal in selection.members.clone() {
            check(canceled)?;
            let member = directory.member(ordinal).ok_or(PagedSearchError::InvalidHit)?;
            let eligible = matches!(member.data, PagedMemberData::Captured { byte_length, .. }
                if pattern.max_match_scalars().is_some() || byte_length <= MAX_REGEX_SOURCE_BYTES);
            eligible_files += usize::from(eligible);
            masks.push(ProbeMask { force_fallback: !eligible || !compatible(ordinal), ..Default::default() });
        }
        let mut terms = Vec::new();
        terms.try_reserve_exact(count).map_err(|_| PagedSearchError::ResourceDenied)?;
        if terms.capacity() > count { return Err(PagedSearchError::ResourceDenied); }
        if masks.iter().any(|mask| !mask.force_fallback) {
            // Unlike literal_filter(), this iterator visits every branch of
            // the compiled Boolean plan. Repeated equal terms share evidence.
            for literal in pattern.literal_probes() {
                check(canceled)?;
                if !terms.contains(&literal) { terms.push(literal); }
            }
        }
        let stats = SavedRegexIndexStats { eligible_files, literal_probes: terms.len(), ..Default::default() };
        Ok(Self { owner: directory.owner(), archive: directory.digest(), archive_members: directory.len(),
            selection, pattern, terms, masks, stats, _lease: lease })
    }

    fn record(&mut self, probe: usize, ordinal: usize, decision: IndexDecision) -> Result<(), PagedSearchError> {
        if !self.selection.members.contains(&ordinal) { return Ok(()); }
        let mask = &mut self.masks[ordinal - self.selection.members.start];
        let bit = 1u16.checked_shl(probe as u32).ok_or(PagedSearchError::InvalidLimits)?;
        if decision != IndexDecision::Excluded { mask.possible |= bit; }
        if decision == IndexDecision::Fallback { mask.fallback |= bit; }
        Ok(())
    }

    fn record_postings(&mut self, stats: PostingProbeStats) -> Result<(), PagedSearchError> {
        self.stats.posting_list_lookups = self.stats.posting_list_lookups.checked_add(stats.list_lookups)
            .ok_or(PagedSearchError::InvalidLimits)?;
        self.stats.posting_entries_visited = self.stats.posting_entries_visited.checked_add(stats.posting_entries_visited)
            .ok_or(PagedSearchError::InvalidLimits)?;
        self.stats.posting_membership_lookups = self.stats.posting_membership_lookups.checked_add(stats.membership_lookups)
            .ok_or(PagedSearchError::InvalidLimits)?;
        Ok(())
    }

    fn complete(&mut self, directory: &SnapshotDirectory, canceled: &mut impl FnMut() -> bool)
        -> Result<(), PagedSearchError> {
        for ordinal in self.selection.members.clone() {
            check(canceled)?;
            let member = directory.member(ordinal).ok_or(PagedSearchError::InvalidHit)?;
            if !matches!(member.data, PagedMemberData::Captured { byte_length, .. }
                if self.pattern.max_match_scalars().is_some() || byte_length <= MAX_REGEX_SOURCE_BYTES) { continue; }
            match self.decision(ordinal)? {
                IndexDecision::Excluded => self.stats.excluded_files += 1,
                IndexDecision::Verify => self.stats.candidate_files += 1,
                IndexDecision::Fallback => self.stats.fallback_files += 1,
            }
        }
        check(canceled)
    }

    pub(super) fn validate(&self, directory: &SnapshotDirectory) -> Result<(), PagedSearchError> {
        if self.owner != directory.owner() { return Err(PagedSearchError::OwnerMismatch); }
        if self.archive != directory.digest() || self.archive_members != directory.len() {
            return Err(SnapshotIndexError::SourceMismatch.into());
        }
        Ok(())
    }

    pub(super) fn decision(&self, ordinal: usize) -> Result<IndexDecision, PagedSearchError> {
        let offset = ordinal.checked_sub(self.selection.members.start).ok_or(PagedSearchError::InvalidHit)?;
        let mask = self.masks.get(offset).ok_or(PagedSearchError::InvalidHit)?;
        if mask.force_fallback { return Ok(IndexDecision::Fallback); }
        let mut fallback = false;
        let possible = self.pattern.literal_filter(|literal| {
            let Some(probe) = self.terms.iter().position(|term| *term == literal) else {
                fallback = true;
                return true;
            };
            let bit = 1u16 << probe;
            fallback |= mask.fallback & bit != 0;
            mask.possible & bit != 0
        });
        Ok(match possible {
            Some(false) => IndexDecision::Excluded,
            Some(true) if !fallback => IndexDecision::Verify,
            _ => IndexDecision::Fallback,
        })
    }
}

fn check(canceled: &mut impl FnMut() -> bool) -> Result<(), PagedSearchError> {
    if canceled() { Err(PagedSearchError::Canceled) } else { Ok(()) }
}

/// Streaming has no decoded materialization proportional to member length.
/// Unbounded patterns must still prove the complete scanner's decoded cap;
/// a negative literal cannot conceal its UTF-16 expansion refusal.
fn decoded_limit(pattern: &RegexPattern) -> usize {
    if pattern.max_match_scalars().is_some() { usize::MAX } else { MAX_REGEX_SOURCE_BYTES }
}
