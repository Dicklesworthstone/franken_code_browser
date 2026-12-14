#![forbid(unsafe_code)]

//! Offline Regex search over exact saved members. Finite-width patterns use
//! bounded source windows; unbounded patterns retain one admitted member.
//! A match uses the same digest-qualified activation target as a literal hit.

use std::{io::{Read, Seek}, mem::size_of};
use fcb_core::{ByteLength, FileId, QueryGeneration, ResourceAllocationId, ResourceBudget,
    ResourceLease, SourceRevision};
use fcb_search::regex::{MAX_REGEX_MATCHES, MAX_REGEX_SOURCE_BYTES, RegexCoverage, RegexError,
    RegexMatch, RegexOptions, RegexPattern, regex_workspace_bytes, scan_regex_capture};
use super::{MemberSearch, PagedHit, PagedMemberData, PagedSearchError, PagedSnapshot};
use crate::search::{CaptureRequest, StreamingNeedle, StreamReadOptions, StreamReadState, StreamReadStep};
use crate::search::snapshot_scope::SnapshotScope;

mod filter;
pub use filter::{SavedRegexFilter, SavedRegexIndexStats};

#[derive(Clone, Copy, Debug)]
pub struct SavedRegexHit {
    pub target: PagedHit,
    /// One-based ordinal within all fully searched members of this scope.
    pub scope_occurrence: u64,
    /// Member-local ordinal and coordinates in the original and decoded source.
    pub matched: RegexMatch,
}

#[derive(Default, Debug)]
pub struct SavedRegexStats {
    pub members: usize,
    pub captured: usize,
    pub membership_complete: bool,
    pub files_searched: usize,
    pub byte_limited: usize,
    pub decoded_limited: usize,
    pub work_limited: usize,
    pub unsupported: usize,
    pub verified_bytes: u64,
    pub scanned_bytes: u64,
    /// Digest-verified members processed by the finite-width streaming route,
    /// including members that reached a decoding or matching work limit.
    pub streamed_files: usize,
    /// Maximum resident original payload bytes; decoder/matcher scratch is
    /// independently admitted and does not grow with member length.
    pub peak_source_bytes: usize,
    pub transitions: u64,
    pub matches_seen: u64,
    pub index: SavedRegexIndexStats,
}

pub struct SavedRegexReport {
    stats: SavedRegexStats,
    hits: Vec<SavedRegexHit>,
    offset: u64,
    max_match_scalars: Option<usize>,
    _lease: ResourceLease,
}
impl SavedRegexReport {
    pub fn stats(&self) -> &SavedRegexStats { &self.stats }
    pub fn hits(&self) -> &[SavedRegexHit] { &self.hits }
    pub const fn max_match_scalars(&self) -> Option<usize> { self.max_match_scalars }
    pub fn is_complete(&self) -> bool {
        self.stats.membership_complete
            && self.stats.files_searched + self.stats.index.excluded_files == self.stats.members
    }
    pub fn skipped_matches(&self) -> u64 { self.offset.min(self.stats.matches_seen) }
    pub fn has_more_matches(&self) -> bool {
        self.stats.matches_seen.saturating_sub(self.offset) > self.hits.len() as u64
    }
    pub fn next_match_offset(&self) -> Option<u64> {
        if self.hits.is_empty() || !self.has_more_matches() { return None; }
        self.offset.checked_add(self.hits.len() as u64)
    }
}

fn matcher_error(error: RegexError) -> PagedSearchError {
    match error {
        RegexError::AllocationFailed => PagedSearchError::ResourceDenied,
        RegexError::InvalidRange => PagedSearchError::InvalidHit,
        _ => PagedSearchError::InvalidLimits,
    }
}

/// Run on a worker. Compile the pattern once before opening the archive.
/// The byte limit applies to total verified input loaded by this scan. A member
/// outside that allowance is skipped whole, so anchors never match a prefix.
/// Finite-width expressions stream every admitted member through bounded
/// windows. Unbounded patterns retain the 1 MiB original/decoded size limits.
/// The transition budget spans every member. With an incomplete scope, ordinals
/// and pagination describe only positively verified occurrences.
/// Allocations are [result rows, streaming pattern, member source/drain, matcher].
pub fn search<R: Read + Seek>(archive: &mut PagedSnapshot<R>, scope: SnapshotScope<'_>,
    generation: QueryGeneration, pattern: &RegexPattern, options: RegexOptions,
    budget: &ResourceBudget, allocations: [ResourceAllocationId; 4],
    mut canceled: impl FnMut() -> bool) -> Result<SavedRegexReport, PagedSearchError> {
    if canceled() { return Err(PagedSearchError::Canceled); }
    let selection = scope.select(archive.directory())?;
    execute(archive, selection, generation, pattern, None, options, budget, allocations, &mut canceled)
}

/// Verify candidates admitted by a completed, pattern-bound saved index filter.
/// The filter freezes scope and encoding-qualified negatives before source I/O.
/// A zero byte/work allowance can therefore finish when every member is proved
/// impossible. All remaining members use the same exact capture verifier.
#[allow(clippy::too_many_arguments)]
pub fn search_indexed<R: Read + Seek>(archive: &mut PagedSnapshot<R>, generation: QueryGeneration,
    filter: &SavedRegexFilter<'_>, options: RegexOptions, budget: &ResourceBudget,
    allocations: [ResourceAllocationId; 4], mut canceled: impl FnMut() -> bool)
    -> Result<SavedRegexReport, PagedSearchError> {
    if canceled() { return Err(PagedSearchError::Canceled); }
    filter.validate(archive.directory())?;
    let selection = crate::search::snapshot_scope::SnapshotSelection {
        members: filter.selection.members.clone(), captured: filter.selection.captured,
        complete: filter.selection.complete,
    };
    execute(archive, selection, generation, filter.pattern, Some(filter), options, budget, allocations, &mut canceled)
}

#[allow(clippy::too_many_arguments)]
fn execute<R: Read + Seek>(archive: &mut PagedSnapshot<R>, selection: crate::search::snapshot_scope::SnapshotSelection,
    generation: QueryGeneration, pattern: &RegexPattern, filter: Option<&SavedRegexFilter<'_>>,
    options: RegexOptions, budget: &ResourceBudget, allocations: [ResourceAllocationId; 4],
    canceled: &mut dyn FnMut() -> bool) -> Result<SavedRegexReport, PagedSearchError> {
    let owner = archive.directory().owner();
    if generation.owner() != owner { return Err(PagedSearchError::OwnerMismatch); }
    let [rows_id, stream_id, source_id, scratch_id] = allocations;
    if options.max_matches > MAX_REGEX_MATCHES
        || allocations.iter().enumerate().any(|(i, id)| allocations[..i].contains(id)) {
        return Err(PagedSearchError::InvalidLimits);
    }
    if canceled() { return Err(PagedSearchError::Canceled); }
    let charge = size_of::<SavedRegexReport>() + options.max_matches * size_of::<SavedRegexHit>();
    let lease = budget.try_reserve_managed(owner, rows_id, ByteLength::new(charge as u64))
        .map_err(|_| PagedSearchError::ResourceDenied)?;
    let mut hits = Vec::new();
    hits.try_reserve_exact(options.max_matches).map_err(|_| PagedSearchError::ResourceDenied)?;
    if hits.capacity() > options.max_matches { return Err(PagedSearchError::ResourceDenied); }
    let mut stats = SavedRegexStats { members: selection.members.len(), captured: selection.captured,
        membership_complete: selection.complete, index: filter.map(SavedRegexFilter::stats).unwrap_or_default(),
        ..Default::default() };
    let mut streaming = None;
    for ordinal in selection.members {
        if canceled() { return Err(PagedSearchError::Canceled); }
        let member = archive.directory().member(ordinal).ok_or(PagedSearchError::InvalidHit)?;
        let PagedMemberData::Captured { byte_length, .. } = member.data else { continue; };
        if let Some(filter) = filter {
            if filter.decision(ordinal)? == crate::search::snapshot_index::IndexDecision::Excluded { continue; }
        }
        if pattern.max_match_scalars().is_none() && byte_length > MAX_REGEX_SOURCE_BYTES {
            stats.byte_limited += 1;
            continue;
        }
        if byte_length as u64 > options.max_bytes_scanned.saturating_sub(stats.verified_bytes) {
            stats.byte_limited += 1;
            continue;
        }
        let work = options.max_transitions.saturating_sub(stats.transitions);
        if work == 0 { stats.work_limited += 1; continue; }
        let local = RegexOptions { max_matches: options.max_matches - hits.len(),
            skip_matches: options.skip_matches.saturating_sub(stats.matches_seen),
            max_bytes_scanned: byte_length as u64, max_transitions: work };
        let serial = (ordinal as u64).checked_add(1).ok_or(PagedSearchError::IdentityExhausted)?;
        let file = FileId::new(owner, serial).map_err(|_| PagedSearchError::IdentityExhausted)?;
        let revision = SourceRevision::new(owner, serial).map_err(|_| PagedSearchError::IdentityExhausted)?;
        if pattern.max_match_scalars().is_some() {
            // Lazy admission preserves the zero-source-work route when an
            // index proves every member negative or byte/work limits refuse it.
            if streaming.is_none() {
                streaming = Some(StreamingNeedle::regex_compiled_with_limit(owner, pattern,
                    options.max_transitions, budget, stream_id)?);
            }
            let needle = streaming.as_ref().ok_or(PagedSearchError::InvalidLimits)?;
            let request = CaptureRequest::new(file, revision).map_err(|_| PagedSearchError::OwnerMismatch)?;
            let mut limits = StreamReadOptions::new(generation);
            limits.max_matches = local.max_matches;
            limits.max_bytes = byte_length as u64;
            limits.max_read_calls = fcb_store::paged_snapshot::MAX_SNAPSHOT_READ_CALLS;
            let mut scan = MemberSearch::new(archive.read_session(), ordinal, request, needle,
                limits, local.skip_matches, true, false, budget, [source_id, scratch_id])?
                .with_regex_transition_limit(work)?;
            while !scan.step(StreamReadStep::default(), generation, &mut *canceled)? {}
            let source_stats = scan.stats();
            let (session, identity, report) = scan.finish()?;
            drop(session);
            let report = report.ok_or(PagedSearchError::IncompleteInput)?;
            if identity.byte_length() != byte_length || source_stats.io.bytes_read != byte_length as u64 {
                return Err(PagedSearchError::InvalidHit);
            }
            stats.verified_bytes += source_stats.io.bytes_read;
            stats.scanned_bytes += report.stats().scanned_bytes;
            stats.transitions += report.regex_transitions().ok_or(PagedSearchError::InvalidHit)?;
            stats.streamed_files += 1;
            stats.peak_source_bytes = stats.peak_source_bytes.max(source_stats.peak_source_bytes);
            match report.state() {
                StreamReadState::Complete => stats.files_searched += 1,
                StreamReadState::ByteLimit => { stats.byte_limited += 1; continue; }
                StreamReadState::WorkLimit => { stats.work_limited += 1; continue; }
                StreamReadState::UnsupportedText => { stats.unsupported += 1; continue; }
                StreamReadState::Canceled => return Err(PagedSearchError::Canceled),
                _ => return Err(PagedSearchError::IncompleteInput),
            }
            // No tentative member contributes rows or ordinal offsets until
            // both matching and digest verification have completed.
            for hit in report.hits() {
                if canceled() { return Err(PagedSearchError::Canceled); }
                let matched = hit.regex_match().ok_or(PagedSearchError::InvalidHit)?;
                let scope_occurrence = stats.matches_seen.checked_add(matched.occurrence_id)
                    .ok_or(PagedSearchError::IdentityExhausted)?;
                let target = PagedHit { ordinal, file, revision, generation,
                    range: matched.original_byte_range,
                    archive: identity.archive_digest(), source: identity.source_digest() };
                hits.push(SavedRegexHit { target, scope_occurrence, matched });
            }
            stats.matches_seen = stats.matches_seen.checked_add(report.matches_seen())
                .ok_or(PagedSearchError::IdentityExhausted)?;
            continue;
        }
        let scratch = regex_workspace_bytes(byte_length, local.max_matches).map_err(matcher_error)?;
        let _scratch = budget.try_reserve_managed(owner, scratch_id, ByteLength::new(scratch as u64))
            .map_err(|_| PagedSearchError::ResourceDenied)?;
        let source = archive.load(ordinal, budget, source_id, &mut *canceled)?;
        stats.verified_bytes += byte_length as u64;
        stats.peak_source_bytes = stats.peak_source_bytes.max(byte_length);
        let result = scan_regex_capture(source.bytes(), pattern, local, &mut *canceled).map_err(matcher_error)?;
        stats.scanned_bytes += result.scanned_bytes;
        stats.transitions += result.transitions;
        match result.coverage {
            RegexCoverage::Complete => stats.files_searched += 1,
            RegexCoverage::ByteLimit => { stats.byte_limited += 1; continue; }
            RegexCoverage::DecodedLimit => { stats.decoded_limited += 1; continue; }
            RegexCoverage::WorkLimit => { stats.work_limited += 1; continue; }
            RegexCoverage::UnsupportedText => { stats.unsupported += 1; continue; }
            RegexCoverage::Canceled => return Err(PagedSearchError::Canceled),
        }
        for matched in result.matches {
            if canceled() { return Err(PagedSearchError::Canceled); }
            let scope_occurrence = stats.matches_seen.checked_add(matched.occurrence_id)
                .ok_or(PagedSearchError::IdentityExhausted)?;
            let target = PagedHit { ordinal, file, revision, generation, range: matched.original_byte_range,
                archive: source.archive_digest(), source: source.source_digest() };
            hits.push(SavedRegexHit { target, scope_occurrence, matched });
        }
        stats.matches_seen = stats.matches_seen.checked_add(result.matches_seen)
            .ok_or(PagedSearchError::IdentityExhausted)?;
    }
    if canceled() { return Err(PagedSearchError::Canceled); }
    Ok(SavedRegexReport { stats, hits, offset: options.skip_matches,
        max_match_scalars: pattern.max_match_scalars(), _lease: lease })
}
