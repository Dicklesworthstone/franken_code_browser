#![forbid(unsafe_code)]

//! Resumable whole-file text or original-byte search over the SAME retained atlas catalog.
//! Hosts supply authorized open files; this module never resolves a pathname.
//! One step opens at most one file and drives at most one existing FileSearch
//! quantum. Source length is absent from retained-memory admission. Completed
//! files retain compact status/hit records, exact literal witnesses and optional
//! bounded same-scan context, never decoder buffers or complete captures.

mod context;
mod report;
mod source;
pub use context::AtlasStreamContext;
pub use source::AtlasStreamSource;
pub use report::{AtlasStreamFile, AtlasStreamFileState, AtlasStreamHit,
    AtlasStreamReport, AtlasStreamSelection, AtlasStreamStats};

use std::{fs::File, marker::PhantomData, mem::size_of};
use fcb_core::{ByteLength, QueryGeneration, ResourceAllocationId, ResourceBudget, SourceRevision};
use crate::search::{CaptureRequest, FileSearch, FileSearchError, FileSearchReport,
    StreamContextOptions, StreamReadError, StreamReadOptions, StreamReadState, StreamReadStats, StreamReadStep, StreamingMode, StreamingNeedle};
use crate::source::{SourceError, path::NormalizedPath};
use super::{WorkspaceAtlas, WorkspaceAtlasError};

pub const MAX_ATLAS_STREAM_MATCHES: usize = 4096;
pub const MAX_ATLAS_STREAM_NEEDLE_BYTES: usize = 1024;
pub const MAX_ATLAS_STREAM_BYTES: u64 = 1u64 << 40;
pub const MAX_ATLAS_STREAM_CALLS: u64 = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AtlasStreamLimits {
    /// Global retained occurrences. Default searches stop at one lookahead
    /// occurrence; counting searches keep scanning without retaining more rows.
    pub max_matches: usize,
    /// Actual source I/O, including bytes spent before a file failed.
    pub max_bytes: u64,
    /// Includes interrupted reads. Opening/metadata work is bounded by the
    /// already-admitted catalog and by one new file per nonzero step.
    pub max_read_calls: u64,
}
impl Default for AtlasStreamLimits {
    fn default() -> Self {
        Self { max_matches: 100, max_bytes: 256 * 1024 * 1024,
            max_read_calls: MAX_ATLAS_STREAM_CALLS }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AtlasStreamState { Pending, Finished, Canceled, Failed }
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AtlasStreamStop { MatchLimit, ByteLimit, ReadCallLimit, RegexWorkLimit, UserStopped }
impl AtlasStreamStop {
    pub const fn code(self) -> &'static str {
        match self { Self::MatchLimit => "match-limit", Self::ByteLimit => "byte-limit",
            Self::ReadCallLimit => "read-call-limit", Self::RegexWorkLimit => "regex-work-limit",
            Self::UserStopped => "user-stopped" }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum AtlasStreamError {
    Atlas(WorkspaceAtlasError), File(FileSearchError), InvalidLimits, InvalidScope,
    ResourceDenied, AllocationFailed, Canceled, StaleQuery, WrongAtlas, Pending, InvalidHit,
}
impl std::fmt::Display for AtlasStreamError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Atlas(e) => write!(f, "{e}"), Self::File(e) => write!(f, "{e}"),
            other => f.write_str(match other {
                Self::InvalidLimits => "ATLAS_STREAM_INVALID_LIMITS",
                Self::InvalidScope => "ATLAS_STREAM_INVALID_SCOPE",
                Self::ResourceDenied => "ATLAS_STREAM_RESOURCE_DENIED",
                Self::AllocationFailed => "ATLAS_STREAM_ALLOCATION_FAILED",
                Self::Canceled => "ATLAS_STREAM_CANCELED", Self::StaleQuery => "ATLAS_STREAM_STALE_QUERY",
                Self::WrongAtlas => "ATLAS_STREAM_WRONG_ATLAS", Self::Pending => "ATLAS_STREAM_PENDING",
                Self::InvalidHit => "ATLAS_STREAM_INVALID_HIT", _ => unreachable!(),
            }),
        }
    }
}
impl std::error::Error for AtlasStreamError {}
impl From<WorkspaceAtlasError> for AtlasStreamError { fn from(e: WorkspaceAtlasError) -> Self { Self::Atlas(e) } }
impl From<FileSearchError> for AtlasStreamError { fn from(e: FileSearchError) -> Self { Self::File(e) } }

/// The compiled literal and worker budget outlive this job, but not its finished
/// report. Allocate a fresh first_revision and query generation for each new
/// observation. A pathname/length match never reuses an old source observation.
pub struct AtlasStreamSearch<'atlas, 'catalog, 'worker, A: AtlasStreamSource = WorkspaceAtlas<'catalog>> {
    report: AtlasStreamReport<'atlas, 'catalog, A>,
    needle: &'worker StreamingNeedle,
    budget: &'worker ResourceBudget,
    worker_allocation: ResourceAllocationId,
    context_worker_allocation: Option<ResourceAllocationId>,
    first_revision: SourceRevision,
    active: Option<FileSearch<'worker>>,
}
impl<'atlas, 'catalog, 'worker, A: AtlasStreamSource> AtlasStreamSearch<'atlas, 'catalog, 'worker, A> {
    /// Allocations: [compact retained report, one reusable file-search worker].
    /// Build the StreamingNeedle separately; exact and Unicode lowercase text
    /// share the same bounded reader and original-byte witness contract.
    /// UTF-8 and BOM-marked UTF-16 reuse the shared engine's encoding contract.
    /// Both borrowed and retained atlases reuse their existing catalog/layout.
    /// A filtered display layout is not a whole-catalog search authority.
    pub fn new(atlas: &'atlas A, needle: &'worker StreamingNeedle,
        first_revision: SourceRevision, generation: QueryGeneration, limits: AtlasStreamLimits,
        budget: &'worker ResourceBudget, allocations: [ResourceAllocationId; 2]) -> Result<Self, AtlasStreamError> {
        Self::admit(atlas, needle, first_revision, generation, limits, None, false, 0, budget, allocations)
    }

    /// Count every occurrence within the admitted byte/read-call universe while
    /// retaining only the first `max_matches` rows and their exact witnesses.
    /// Reaching the row limit does not stop scanning or make coverage incomplete.
    pub fn new_counting(atlas: &'atlas A, needle: &'worker StreamingNeedle,
        first_revision: SourceRevision, generation: QueryGeneration, limits: AtlasStreamLimits,
        budget: &'worker ResourceBudget, allocations: [ResourceAllocationId; 2]) -> Result<Self, AtlasStreamError> {
        Self::admit(atlas, needle, first_revision, generation, limits, None, true, 0, budget, allocations)
    }

    /// Search an immutable, strictly increasing projection of ORIGINAL catalog
    /// ordinals. Empty means no eligible files. Membership is copied under the
    /// report lease before work starts; caller mutations cannot widen it. No
    /// source callback, byte quota or read-call quota is spent on excluded files.
    /// File IDs, node IDs and source revision offsets remain those of the base
    /// catalog, so a display scope never becomes a replacement source authority.
    pub fn new_scoped(atlas: &'atlas A, needle: &'worker StreamingNeedle,
        first_revision: SourceRevision, generation: QueryGeneration, limits: AtlasStreamLimits,
        ordinals: &[usize], budget: &'worker ResourceBudget, allocations: [ResourceAllocationId; 2])
        -> Result<Self, AtlasStreamError> {
        Self::admit(atlas, needle, first_revision, generation, limits, Some(ordinals), false, 0, budget, allocations)
    }

    /// Counting variant of `new_scoped`; excluded catalog entries never consume
    /// source I/O and files beyond the retained-row limit still contribute counts.
    pub fn new_scoped_counting(atlas: &'atlas A, needle: &'worker StreamingNeedle,
        first_revision: SourceRevision, generation: QueryGeneration, limits: AtlasStreamLimits,
        ordinals: &[usize], budget: &'worker ResourceBudget, allocations: [ResourceAllocationId; 2])
        -> Result<Self, AtlasStreamError> {
        Self::admit(atlas, needle, first_revision, generation, limits, Some(ordinals), true, 0, budget, allocations)
    }

    /// Observe the catalog again and retain a bounded match window after
    /// `start_after` occurrences across eligible files in catalog order.
    /// Skipping still scans and charges every byte/call. This is a NEW live
    /// observation, not a continuation of an immutable workspace capture;
    /// callers must allocate fresh query and source revision identities.
    pub fn new_page(atlas: &'atlas A, needle: &'worker StreamingNeedle,
        first_revision: SourceRevision, generation: QueryGeneration, limits: AtlasStreamLimits,
        start_after: u64, count_all_matches: bool, budget: &'worker ResourceBudget,
        allocations: [ResourceAllocationId; 2]) -> Result<Self, AtlasStreamError> {
        Self::admit(atlas, needle, first_revision, generation, limits, None,
            count_all_matches, start_after, budget, allocations)
    }

    /// Match-window observation within a frozen projection of original
    /// catalog ordinals. Excluded files neither consume skips nor source I/O.
    pub fn new_scoped_page(atlas: &'atlas A, needle: &'worker StreamingNeedle,
        first_revision: SourceRevision, generation: QueryGeneration, limits: AtlasStreamLimits,
        ordinals: &[usize], start_after: u64, count_all_matches: bool,
        budget: &'worker ResourceBudget, allocations: [ResourceAllocationId; 2])
        -> Result<Self, AtlasStreamError> {
        Self::admit(atlas, needle, first_revision, generation, limits, Some(ordinals),
            count_all_matches, start_after, budget, allocations)
    }

    fn admit(atlas: &'atlas A, needle: &'worker StreamingNeedle,
        first_revision: SourceRevision, generation: QueryGeneration, limits: AtlasStreamLimits,
        ordinals: Option<&[usize]>, count_all_matches: bool, start_after: u64,
        budget: &'worker ResourceBudget, allocations: [ResourceAllocationId; 2])
        -> Result<Self, AtlasStreamError> {
        atlas.validate_active()?;
        let text = needle.regex_pattern().or_else(|| needle.text_value()).unwrap_or("");
        let raw = needle.raw_value().unwrap_or(&[]);
        let needle_bytes = text.len().checked_add(raw.len()).ok_or(AtlasStreamError::InvalidLimits)?;
        let catalogued = atlas.catalog().entries().len();
        if catalogued != atlas.file_count() || needle_bytes == 0 || needle_bytes > MAX_ATLAS_STREAM_NEEDLE_BYTES
            || limits.max_matches > MAX_ATLAS_STREAM_MATCHES || limits.max_bytes > MAX_ATLAS_STREAM_BYTES
            || limits.max_read_calls > MAX_ATLAS_STREAM_CALLS || allocations[0] == allocations[1]
            || start_after.checked_add(limits.max_matches as u64).and_then(|n| n.checked_add(1)).is_none()
            || generation.owner() != atlas.layout().owner() || first_revision.owner() != atlas.layout().owner()
            || first_revision.get().checked_add(catalogued.saturating_sub(1) as u64).is_none() {
            return Err(AtlasStreamError::InvalidLimits);
        }
        if ordinals.is_some_and(|values| values.last().is_some_and(|&last| last >= catalogued)
            || values.windows(2).any(|pair| pair[0] >= pair[1])) {
            return Err(AtlasStreamError::InvalidScope);
        }
        let count = ordinals.map_or(catalogued, <[usize]>::len);
        let projection_bytes = ordinals.map_or(0, <[usize]>::len).checked_mul(size_of::<usize>())
            .ok_or(AtlasStreamError::InvalidLimits)?;
        let witness_files = count.min(limits.max_matches);
        let shares_literal = matches!(needle.mode(), StreamingMode::OriginalBytes | StreamingMode::ExactText | StreamingMode::Identifier);
        let case_sensitive = shares_literal || needle.mode() == StreamingMode::Regex;
        // Exact hits share one encoded literal per file. Lowercase hits retain
        // their own spelling and byte witness, bounded by transformed query size.
        let witness_count = if shares_literal { witness_files } else { limits.max_matches };
        let witness_bytes = witness_count.checked_mul(needle.max_witness_bytes())
            .ok_or(AtlasStreamError::InvalidLimits)?;
        let text_bytes = if shares_literal { 0 } else { witness_bytes };
        let charge = count.checked_mul(size_of::<AtlasStreamFile>())
            .and_then(|n| limits.max_matches.checked_mul(size_of::<AtlasStreamHit>()).and_then(|h| n.checked_add(h)))
            .and_then(|n| witness_files.checked_mul(size_of::<usize>()).and_then(|h| n.checked_add(h)))
            .and_then(|n| n.checked_add(witness_bytes))
            .and_then(|n| n.checked_add(text_bytes))
            .and_then(|n| n.checked_add(projection_bytes))
            .and_then(|n| n.checked_add(needle_bytes + size_of::<Self>() + size_of::<AtlasStreamReport<'_, '_, A>>()))
            .ok_or(AtlasStreamError::InvalidLimits)?;
        let lease = budget.try_reserve_managed(atlas.layout().owner(), allocations[0], ByteLength::new(charge as u64))
            .map_err(|_| AtlasStreamError::ResourceDenied)?;
        let mut literal = String::new();
        literal.try_reserve_exact(text.len()).map_err(|_| AtlasStreamError::AllocationFailed)?;
        if literal.capacity() > text.len() { return Err(AtlasStreamError::ResourceDenied); }
        literal.push_str(text);
        let mut raw_literal = reserve(raw.len())?;
        raw_literal.extend_from_slice(raw);
        let mut matched_text = String::new();
        matched_text.try_reserve_exact(text_bytes).map_err(|_| AtlasStreamError::AllocationFailed)?;
        if matched_text.capacity() > text_bytes { return Err(AtlasStreamError::ResourceDenied); }
        let selected_ordinals = ordinals.map(|values| {
            let mut selected = reserve(values.len())?;
            selected.extend_from_slice(values);
            Ok::<_, AtlasStreamError>(selected)
        }).transpose()?;
        let report = AtlasStreamReport { atlas, generation, limits, count_all_matches, page_start_after: start_after, case_sensitive, mode: needle.mode(), files: reserve(count)?,
            hits: reserve(limits.max_matches)?, matched_files: reserve(witness_files)?,
            witnesses: reserve(witness_bytes)?, matched_text, contexts: None, selected_ordinals, literal, raw_literal,
            regex_transition_limit: needle.regex_transition_limit(), stats: AtlasStreamStats::default(),
            state: if count == 0 { AtlasStreamState::Finished } else { AtlasStreamState::Pending },
            stop: None, _lease: lease, _catalog: PhantomData };
        Ok(Self { report, needle, budget, worker_allocation: allocations[1], context_worker_allocation: None,
            first_revision, active: None })
    }

    /// Retain bounded neighbors from each file's same read observation. Admit
    /// before the first step; allocations identify the retained context pool and
    /// one reusable per-file context worker. No extra source reads are performed.
    /// Default construction continues to retain literal witnesses alone.
    pub fn with_context(mut self, options: StreamContextOptions, allocations: [ResourceAllocationId; 2])
        -> Result<Self, AtlasStreamError> {
        if self.active.is_some() || !self.report.files.is_empty() || self.report.stats.read_calls != 0
            || self.report.contexts.is_some() || allocations[0] == allocations[1]
            || allocations.contains(&self.worker_allocation) {
            return Err(AtlasStreamError::InvalidLimits);
        }
        let contexts = context::Contexts::new(self.report.generation.owner(), self.report.limits.max_matches,
            self.needle.max_witness_bytes(), options, self.budget, allocations[0])?;
        self.report.contexts = Some(contexts);
        self.context_worker_allocation = Some(allocations[1]);
        Ok(self)
    }
    pub fn state(&self) -> AtlasStreamState { self.report.state }
    /// Only finalized files contribute hit rows. Active-file I/O is already
    /// included in stats, so cancellation/failure cannot hide spent I/O.
    pub fn report(&self) -> &AtlasStreamReport<'atlas, 'catalog, A> { &self.report }
    pub fn cancel(&mut self) { self.active = None; self.report.state = AtlasStreamState::Canceled; }

    /// Stop a pending observation while preserving finalized files and the
    /// active file's proved prefix. No input is read or finalized as EOF. The
    /// active file receives its normal final metadata check and an explicit
    /// partial receipt; unqualified expression candidates remain unpublished.
    /// Active I/O and Regex work are already charged and are not added again.
    /// Cancellation remains separate and cannot publish a replacement result.
    pub fn stop_and_keep(&mut self) -> Result<AtlasStreamState, AtlasStreamError> {
        if let Err(error) = self.report.atlas.validate_active() {
            self.cancel(); return Err(error.into());
        }
        match self.state() {
            AtlasStreamState::Pending => {
                let mut reason = AtlasStreamStop::UserStopped;
                if let Some(mut search) = self.active.take() {
                    let state = search.stop_and_keep();
                    if state == StreamReadState::Canceled {
                        self.cancel(); return Err(AtlasStreamError::Canceled);
                    }
                    reason = match state {
                        StreamReadState::Truncated => AtlasStreamStop::MatchLimit,
                        StreamReadState::ByteLimit => AtlasStreamStop::ByteLimit,
                        StreamReadState::CallLimit => AtlasStreamStop::ReadCallLimit,
                        StreamReadState::WorkLimit => AtlasStreamStop::RegexWorkLimit,
                        _ => AtlasStreamStop::UserStopped,
                    };
                    let report = match search.finish() {
                        Ok(report) => report,
                        Err(error) => { self.report.state = AtlasStreamState::Failed; return Err(error.into()); }
                    };
                    if let Err(error) = self.report.atlas.validate_active() {
                        self.cancel(); return Err(error.into());
                    }
                    if let Err(error) = self.record(&report) {
                        self.report.state = AtlasStreamState::Failed; return Err(error);
                    }
                }
                self.stop(reason);
                Ok(self.state())
            }
            AtlasStreamState::Finished => Ok(self.state()),
            AtlasStreamState::Canceled => Err(AtlasStreamError::Canceled),
            AtlasStreamState::Failed => Err(AtlasStreamError::Pending),
        }
    }

    /// Supply files using the given exact catalog path/request; callback paths
    /// are data, never permission to widen scope. The host remains responsible
    /// for grant-aware opening and native confinement. No callback is retried.
    /// A zero byte/call/hit quantum performs no open, read, or matching work.
    pub fn step(&mut self, quantum: StreamReadStep, generation: QueryGeneration,
        mut open: impl FnMut(CaptureRequest, &NormalizedPath) -> Result<File, SourceError>,
        mut canceled: impl FnMut() -> bool) -> Result<AtlasStreamState, AtlasStreamError> {
        if generation != self.report.generation { self.cancel(); return Err(AtlasStreamError::StaleQuery); }
        if let Err(e) = self.report.atlas.validate_active() { self.cancel(); return Err(e.into()); }
        if canceled() { self.cancel(); return Err(AtlasStreamError::Canceled); }
        if self.state() != AtlasStreamState::Pending { return Ok(self.state()); }
        if quantum.max_bytes == 0 || quantum.max_calls == 0 || quantum.max_hits == 0 { return Ok(self.state()); }
        let result = self.advance(quantum, &mut open, &mut canceled);
        if result.is_err() && self.state() == AtlasStreamState::Pending {
            self.active = None; self.report.state = AtlasStreamState::Failed;
        }
        result
    }
    fn advance(&mut self, quantum: StreamReadStep,
        open: &mut impl FnMut(CaptureRequest, &NormalizedPath) -> Result<File, SourceError>,
        canceled: &mut impl FnMut() -> bool) -> Result<AtlasStreamState, AtlasStreamError> {
        let position = self.report.files.len();
        if self.active.is_none() {
            if position == self.report.eligible_files() { self.report.state = AtlasStreamState::Finished; return Ok(self.state()); }
            let stop = if self.report.stats.bytes_read >= self.report.limits.max_bytes { Some(AtlasStreamStop::ByteLimit) }
                else if self.report.stats.read_calls >= self.report.limits.max_read_calls { Some(AtlasStreamStop::ReadCallLimit) }
                else { None };
            if let Some(stop) = stop { self.stop(stop); return Ok(self.state()); }
            let ordinal = self.report.selected_ordinals.as_ref().map_or(position, |values| values[position]);
            let catalog = self.report.atlas.catalog();
            let file = catalog.file_id(ordinal).ok_or(AtlasStreamError::InvalidLimits)?;
            let revision = SourceRevision::new(file.owner(), self.first_revision.get() + ordinal as u64)
                .map_err(|_| AtlasStreamError::InvalidLimits)?;
            let request = CaptureRequest::new(file, revision).map_err(|e| AtlasStreamError::File(e.into()))?;
            let opened = open(request, catalog.entries()[ordinal].path());
            if let Err(e) = self.report.atlas.validate_active() { self.cancel(); return Err(e.into()); }
            if canceled() { self.cancel(); return Err(AtlasStreamError::Canceled); }
            let options = StreamReadOptions { generation: self.report.generation, encoding: None,
                max_matches: self.report.limits.max_matches - self.report.hits.len(),
                max_bytes: self.report.limits.max_bytes - self.report.stats.bytes_read,
                max_read_calls: self.report.limits.max_read_calls - self.report.stats.read_calls };
            let started = match opened {
                Ok(file) => match FileSearch::new_page(file, request, self.needle, options,
                    self.report.page_start_after.saturating_sub(self.report.stats.matches_seen),
                    self.report.count_all_matches, self.budget, self.worker_allocation) {
                    Ok(search) => {
                        let search = if let Some(limit) = self.report.regex_transition_limit {
                            // Empty sources can finish at zero remaining work.
                            // Only an actual worker cutoff makes this query
                            // partial; spending the exact allowance does not.
                            search.with_regex_transition_limit(limit.checked_sub(self.report.stats.regex_transitions)
                                .ok_or(AtlasStreamError::InvalidLimits)?)?
                        } else { search };
                        Ok(if let Some(allocation) = self.context_worker_allocation {
                            let context = self.report.contexts.as_ref().ok_or(AtlasStreamError::InvalidLimits)?;
                            search.with_context(context.options(), self.budget, allocation)?
                        } else { search })
                    },
                    Err(error) => Err(error),
                },
                Err(e) => Err(FileSearchError::Source(e)),
            };
            match started {
                Ok(search) => self.active = Some(search),
                Err(FileSearchError::Source(SourceError::Canceled)) => { self.cancel(); return Err(AtlasStreamError::Canceled); }
                Err(e @ FileSearchError::Stream(StreamReadError::OwnerMismatch)) => return Err(e.into()),
                Err(error) => {
                    self.record_unavailable(request, StreamReadStats::default(), error)?;
                    self.finish_if_done(); return Ok(self.state());
                }
            }
        }
        let atlas = self.report.atlas;
        let search = self.active.as_mut().ok_or(AtlasStreamError::InvalidLimits)?;
        let before = search.stats();
        let regex_before = search.regex_transitions().unwrap_or(0);
        let mut stop = || canceled() || atlas.validate_active().is_err();
        let result = search.step(quantum, self.report.generation, &mut stop);
        let after = search.stats();
        let state = search.state();
        self.report.stats.add_step(before, after)?;
        // Charge tentative and canceled work before any terminal delivery gate.
        let regex_delta = search.regex_transitions().unwrap_or(0).checked_sub(regex_before)
            .ok_or(AtlasStreamError::InvalidLimits)?;
        self.report.stats.regex_transitions = self.report.stats.regex_transitions.checked_add(regex_delta)
            .ok_or(AtlasStreamError::InvalidLimits)?;
        if let Err(e) = atlas.validate_active() { self.cancel(); return Err(e.into()); }
        if canceled() || state == StreamReadState::Canceled { self.cancel(); return Err(AtlasStreamError::Canceled); }
        if state == StreamReadState::Pending {
            // Never loop forever if an engine error failed to terminalize.
            result?; return Ok(self.state());
        }
        let search = self.active.take().ok_or(AtlasStreamError::InvalidLimits)?;
        // FileSearch retains I/O/decoder failure as a terminal report, so earlier
        // exact witnesses and spent bytes survive a failed source observation.
        let report = search.finish()?;
        self.record(&report)?;
        match state {
            StreamReadState::Truncated => self.stop(AtlasStreamStop::MatchLimit),
            StreamReadState::ByteLimit => self.stop(AtlasStreamStop::ByteLimit),
            StreamReadState::CallLimit => self.stop(AtlasStreamStop::ReadCallLimit),
            StreamReadState::WorkLimit => self.stop(AtlasStreamStop::RegexWorkLimit),
            _ => self.finish_if_done(),
        }
        Ok(self.state())
    }
    fn stop(&mut self, reason: AtlasStreamStop) { self.report.stop = Some(reason); self.report.state = AtlasStreamState::Finished; }
    fn finish_if_done(&mut self) {
        if self.report.files.len() == self.report.eligible_files() { self.report.state = AtlasStreamState::Finished; }
    }
    fn record_unavailable(&mut self, request: CaptureRequest, stats: StreamReadStats,
        error: FileSearchError) -> Result<(), AtlasStreamError> {
        let node = self.report.atlas.node_for_file(request.file())?;
        let matching_files_through = self.report.matching_files_seen();
        self.report.files.push(AtlasStreamFile { request, node,
            state: AtlasStreamFileState::Unavailable(error), encoding: None, observed_length: None,
            final_length: None, consistency: None, unsupported_at: None, stats,
            matches_seen: 0, matches_through: self.report.stats.matches_seen, matching_files_through,
            first_hit: self.report.hits.len(), hit_count: 0 });
        self.report.stats.incomplete_files += 1;
        Ok(())
    }
    fn record(&mut self, file_report: &FileSearchReport<'_>) -> Result<(), AtlasStreamError> {
        let scan = file_report.search();
        let count = scan.hits().len();
        if count > self.report.limits.max_matches - self.report.hits.len() { return Err(AtlasStreamError::InvalidLimits); }
        let matches_through = self.report.stats.matches_seen.checked_add(scan.matches_seen())
            .ok_or(AtlasStreamError::InvalidLimits)?;
        let matching_files_through = self.report.matching_files_seen().checked_add(usize::from(scan.matches_seen() > 0))
            .ok_or(AtlasStreamError::InvalidLimits)?;
        let node = self.report.atlas.node_for_file(scan.request().file())?;
        let file_witness_start = self.report.witnesses.len();
        let file_record = self.report.files.len();
        let first_hit = self.report.hits.len();
        for (ordinal, hit) in scan.hits().iter().enumerate() {
            let bytes = scan.witness_bytes(ordinal).map_err(FileSearchError::from)?;
            let text = if self.report.mode == StreamingMode::OriginalBytes { "" }
                else { scan.matched_text(ordinal).map_err(FileSearchError::from)? };
            if hit.original_range().len().get() != bytes.len() as u64 { return Err(AtlasStreamError::InvalidHit); }
            let witness_start = if self.report.shares_literal() { file_witness_start } else { self.report.witnesses.len() };
            if ordinal == 0 || !self.report.shares_literal() {
                if bytes.len() > self.report.witnesses.capacity() - self.report.witnesses.len() {
                    return Err(AtlasStreamError::ResourceDenied);
                }
                self.report.witnesses.extend_from_slice(bytes);
            }
            let text_start = self.report.matched_text.len();
            if !self.report.shares_literal() {
                if text.len() > self.report.matched_text.capacity() - text_start { return Err(AtlasStreamError::ResourceDenied); }
                self.report.matched_text.push_str(text);
            }
            if let Some(contexts) = &mut self.report.contexts {
                let context = scan.context(ordinal).map_err(FileSearchError::from)?
                    .ok_or(AtlasStreamError::InvalidHit)?;
                contexts.push(context, hit.original_range())?;
            }
            self.report.hits.push(AtlasStreamHit { node, request: scan.request(), file_record,
                occurrence_id: hit.occurrence_id(), original_range: hit.original_range(),
                witness_start, witness_len: bytes.len(), text_start, text_len: text.len() });
        }
        if count > 0 { self.report.matched_files.push(file_record); }
        self.report.files.push(AtlasStreamFile { request: scan.request(), node,
            state: AtlasStreamFileState::Scanned(scan.state()), encoding: scan.encoding(),
            observed_length: Some(scan.observed_length()), final_length: file_report.final_length(),
            consistency: Some(file_report.consistency()), unsupported_at: scan.unsupported_at(), stats: scan.stats(),
            matches_seen: scan.matches_seen(), matches_through, matching_files_through,
            first_hit, hit_count: count });
        self.report.stats.matches_seen = matches_through;
        if !file_report.is_complete() { self.report.stats.incomplete_files += 1; }
        Ok(())
    }
    /// Only a terminal, noncanceled operation may publish a standalone report.
    /// Partial coverage is still terminal and remains explicit in is_complete().
    pub fn finish(self) -> Result<AtlasStreamReport<'atlas, 'catalog, A>, AtlasStreamError> {
        match self.report.state {
            AtlasStreamState::Finished => { self.report.atlas.validate_active()?; Ok(self.report) }
            AtlasStreamState::Canceled => Err(AtlasStreamError::Canceled),
            _ => Err(AtlasStreamError::Pending),
        }
    }
}
fn reserve<T>(capacity: usize) -> Result<Vec<T>, AtlasStreamError> {
    let mut values = Vec::new();
    values.try_reserve_exact(capacity).map_err(|_| AtlasStreamError::AllocationFailed)?;
    if values.capacity() > capacity { return Err(AtlasStreamError::ResourceDenied); }
    Ok(values)
}
