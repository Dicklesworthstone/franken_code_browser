#![forbid(unsafe_code)]

//! Explicit Regex search over complete, granted source captures. Each worker
//! step visits at most one member of the frozen scope. Finite-width patterns
//! reuse the bounded streaming verifier across complete captures up to 32 MiB;
//! unbounded patterns keep the 1 MiB original/decoded admission limit. Both
//! consume a cumulative transition allowance. Retained indexes may exclude
//! files only using the compiled pattern's necessary literal conditions.

use super::*;
use super::progressive::SearchExecution;
use crate::workspace;
use fcb::search::CaptureRequest;
use fcb::search::regex::{RegexAccumulator, RegexCoverage, RegexOptions, RegexPattern,
    RegexResult, DEFAULT_REGEX_TRANSITIONS, MAX_REGEX_SOURCE_BYTES, MAX_REGEX_FINITE_CAPTURE_BYTES,
    REGEX_PATTERN_WORKSPACE_BYTES};
use fcb::source::{CaptureEncodingMap, SpanKind, detect_encoding};

#[path = "indexed_regex.rs"]
mod indexed;

/// Aggregate verifier work across the requested scope, not a per-file quota.
pub const MAX_ATLAS_REGEX_TRANSITIONS: u64 = 1024 * 1024 * 1024;
/// Native activation independently verifies both the decoded spelling and the
/// exact original bytes. A larger retained witness is an explicit refusal.
pub const MAX_ATLAS_REGEX_MATCH_BYTES: usize = 16 * 1024;
const WITNESS_SCRATCH_BYTES: usize = 8 * 1024 * 1024;

struct AdmittedRegex { pattern: RegexPattern, _lease: ResourceLease }
impl AdmittedRegex {
    fn source_limit(&self) -> usize {
        if self.pattern.max_match_scalars().is_some() { MAX_REGEX_FINITE_CAPTURE_BYTES }
        else { MAX_REGEX_SOURCE_BYTES }
    }
}

pub(super) struct RegexSummary {
    compiled: Arc<AdmittedRegex>,
    max_source_bytes: usize,
    max_transitions: u64,
    transitions: u64,
    scanned_input_bytes: u64,
    // Members rejected by the original-byte admission limit before decoding.
    // Indexed queries must not misclassify these as verified or index-pruned.
    source_limited_files: usize,
    work_limited: bool,
    // Stable one-based ordinals within each original source. Query hit IDs are
    // separate: later result windows restart their bounded retained hit table.
    source_occurrences: Vec<u64>,
}
impl RegexSummary {
    pub(super) fn literal_probes(&self) -> usize { self.compiled.pattern.literal_probe_count() }
    pub(super) fn encode(&self, out: &mut Output) -> Result<(), AtlasSearchError> {
        out.literal(",\"mode\":\"decoded-text-regex\",\"requested_mode\":\"regex\",\"realized_mode\":\"decoded-text-regex\"")?;
        out.literal(",\"query_syntax\":\"fcb-bounded-regex/1\",\"match_policy\":\"leftmost-longest-nonoverlapping\"")?;
        out.literal(",\"worker_step_policy\":\"one-complete-capture\",\"max_verification_step_bytes\":")?;
        out.integer(self.compiled.source_limit() as u64)?;
        out.literal(",\"max_regex_source_bytes\":")?; out.integer(self.compiled.source_limit() as u64)?;
        out.literal(",\"matcher_strategy\":")?;
        out.quoted(if self.compiled.pattern.max_match_scalars().is_some() {
            "streamed-complete-capture"
        } else { "bounded-complete-capture" })?;
        out.literal(",\"max_match_scalars\":")?;
        if let Some(width) = self.compiled.pattern.max_match_scalars() { out.integer(width as u64)?; }
        else { out.literal("null")?; }
        out.literal(",\"max_match_witness_bytes\":")?; out.integer(MAX_ATLAS_REGEX_MATCH_BYTES as u64)?;
        out.literal(",\"transition_limit\":")?; out.integer(self.max_transitions)?;
        out.literal(",\"max_member_transitions\":")?; out.integer(DEFAULT_REGEX_TRANSITIONS)?;
        out.literal(",\"transitions\":")?; out.integer(self.transitions)?;
        out.literal(",\"scanned_input_bytes\":")?; out.integer(self.scanned_input_bytes)?;
        out.literal(",\"source_limited_files\":")?; out.integer(self.source_limited_files as u64)?;
        out.literal(",\"work_limited\":")?; out.boolean(self.work_limited)?;
        Ok(())
    }

    pub(super) fn source_occurrence(&self, hit: u64) -> Result<u64, AtlasSearchError> {
        let ordinal = hit.checked_sub(1).and_then(|n| usize::try_from(n).ok())
            .ok_or(AtlasSearchError::MissingHit)?;
        self.source_occurrences.get(ordinal).copied().filter(|&id| id != 0)
            .ok_or(AtlasSearchError::MissingHit)
    }

    pub(super) fn replay(&self, max_matches: usize) -> Result<Self, AtlasSearchError> {
        Ok(Self { compiled: Arc::clone(&self.compiled), max_source_bytes: self.max_source_bytes,
            max_transitions: self.max_transitions, transitions: 0, scanned_input_bytes: 0,
            source_limited_files: self.source_limited_files, work_limited: self.work_limited, source_occurrences: reserve(max_matches)? })
    }

    fn record_work(&mut self, accumulator: &RegexAccumulator) {
        let stats = accumulator.stats();
        self.transitions = stats.transitions;
        self.scanned_input_bytes = stats.scanned_bytes;
    }
}

pub(super) struct RegexWork {
    options: AtlasSearchOptions,
    scan_id: ResourceAllocationId,
    io: workspace::IoCounts,
    accumulator: RegexAccumulator,
}

/// A query over the accepted index's immutable source population. The shared
/// capture cursor is independent of failed/unavailable capture accounting.
pub(super) struct IndexedRegexWork {
    captures: super::indexed::IndexedStructureWork,
    scan_id: ResourceAllocationId,
    accumulator: RegexAccumulator,
}

pub(super) struct RegexWindowWork {
    origin: Arc<Snapshot>,
    cursor: usize,
    preceding_matches: u64,
    capacity: usize,
    scan_id: ResourceAllocationId,
    accumulator: RegexAccumulator,
}
impl RegexWindowWork {
    pub(super) fn new(origin: Arc<Snapshot>, capacity: usize, offset: u64,
        scan_id: ResourceAllocationId) -> Result<Self, AtlasSearchError> {
        let regex = origin.regex.as_ref().ok_or(AtlasSearchError::MissingQuery)?;
        let accumulator = RegexAccumulator::new(RegexOptions { max_matches: capacity,
            skip_matches: offset, max_bytes_scanned: regex.max_source_bytes as u64,
            max_transitions: regex.max_transitions })?;
        Ok(Self { origin, cursor: 0, preceding_matches: 0, capacity, scan_id, accumulator })
    }
}

impl RetainedAtlasSearch {
    /// Compile and admit a case-sensitive Regex query without reading source.
    /// Complete members count all nonoverlapping leftmost-longest occurrences,
    /// even after max_matches rows fill (zero is a valid count-only request).
    /// Unsupported/incomplete members never contribute tentative matches.
    /// The existing step/page/overlay/activation APIs retain exact captures.
    #[allow(clippy::too_many_arguments)]
    pub fn begin_regex_scoped(&mut self, atlas: &AtlasSession, generation: u64,
        pattern: &str, scope: AtlasSearchScope, mut options: AtlasSearchOptions,
        max_transitions: u64, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, AtlasSearchError> {
        self.validate(atlas)?; self.attempt(generation)?;
        options.validate_counted_captures()?;
        if max_transitions > MAX_ATLAS_REGEX_TRANSITIONS { return Err(AtlasSearchError::InvalidLimits); }
        if !scope.case_sensitive() { return Err(AtlasSearchError::RegexCaseUnsupported); }
        check(&mut canceled)?;
        let pattern_id = self.next_id()?;
        let pattern_lease = self.budget.try_reserve_managed(self.manifest.owner(), pattern_id,
            ByteLength::new(REGEX_PATTERN_WORKSPACE_BYTES as u64)).map_err(|_| AppError::Admission)?;
        let compiled = Arc::new(AdmittedRegex { pattern: RegexPattern::compile(pattern)?, _lease: pattern_lease });
        // Do not read a large file only to discover that this pattern requires
        // the bounded whole-capture verifier. Preserve a smaller caller quota.
        options.max_file_bytes = options.max_file_bytes.min(compiled.source_limit());
        let (eligible_files, scope_region) = scope.admission_counts(atlas, &mut canceled)?;
        let scope_bytes = if scope.is_all() { 0 } else {
            eligible_files.checked_mul(size_of::<FileId>()).ok_or(AppError::Admission)?
        };
        let keep_captures = options.max_matches != 0;
        let capacity = if keep_captures { options.max_files } else { 0 };
        let [state_id, scan_id] = [self.next_id()?, self.next_id()?];
        let charge = (2 * options.max_source_bytes)
            .checked_add(capacity * (size_of::<RetainedFile>() + 64))
            .and_then(|n| n.checked_add(options.max_matches * (size_of::<AtlasSearchHit>() + size_of::<u64>())))
            .and_then(|n| n.checked_add(MAX_DIAGNOSTICS * size_of::<Unavailable>()
                + pattern.len() + size_of::<SearchWork>() + scope_bytes))
            .and_then(|n| n.checked_add(retained_text_bytes(options.max_matches, MAX_ATLAS_REGEX_MATCH_BYTES).ok()?))
            .ok_or(AppError::Admission)?;
        let lease = self.budget.try_reserve_managed(self.manifest.owner(), state_id,
            ByteLength::new(charge as u64)).map_err(|_| AppError::Admission)?;
        let scope_files = scope.freeze(atlas, eligible_files, &mut canceled)?;
        let regex = RegexSummary { compiled, max_source_bytes: options.max_source_bytes,
            max_transitions, transitions: 0, scanned_input_bytes: 0, source_limited_files: 0, work_limited: false,
            source_occurrences: reserve(options.max_matches)? };
        let accumulator = RegexAccumulator::new(RegexOptions { max_matches: options.max_matches,
            skip_matches: 0, max_bytes_scanned: options.max_source_bytes as u64, max_transitions })?;
        let snapshot = Snapshot { generation, needle: copy_text(pattern)?, expression: None, regex: Some(regex),
            structure: None, structure_rows: Vec::new(), scope, scope_files, scope_region, eligible_files,
            files: reserve(capacity)?, hits: reserve(options.max_matches)?,
            matched_texts: reserve(options.max_matches)?, matched_text_capacity: MAX_ATLAS_REGEX_MATCH_BYTES,
            diagnostics: reserve(MAX_DIAGNOSTICS)?, examined: 0, scanned: 0, unavailable: 0, pending: eligible_files,
            matches_seen: 0, matching_files: 0, source_bytes_read: 0, read_calls: 0, retained_bytes: 0,
            count_all_matches: true, truncated: false, complete: false, stop_reason: None, step_count: 0,
            last_step_files: 0, last_step_bytes: 0, last_step_calls: 0, index_usage: None,
            live_window: keep_captures.then(LiveResultWindow::initial), _lease: lease };
        let work = SearchWork { snapshot, execution: SearchExecution::Regex(RegexWork {
            options, scan_id, io: workspace::IoCounts::default(), accumulator }) };
        let response = self.work_response(atlas, &work, "begin-regex", &mut canceled)?;
        self.validate(atlas)?; check(&mut canceled)?;
        self.pending = Some(work);
        Ok(response)
    }

    pub(super) fn advance_regex_work(&self, atlas: &AtlasSession, snapshot: &mut Snapshot,
        work: &mut RegexWork, canceled: &mut impl FnMut() -> bool) -> Result<(), AtlasSearchError> {
        update_coverage(atlas, snapshot, work)?;
        if snapshot.stop_reason.is_none() { self.regex_one_file(atlas, snapshot, work, canceled)?; }
        update_coverage(atlas, snapshot, work)
    }

    fn regex_one_file(&self, atlas: &AtlasSession, snapshot: &mut Snapshot,
        work: &mut RegexWork, canceled: &mut impl FnMut() -> bool) -> Result<(), AtlasSearchError> {
        let catalog = atlas.atlas().catalog();
        let file = match &snapshot.scope_files {
            Some(files) => files.get(snapshot.examined).copied(),
            None => catalog.file_id(snapshot.examined),
        }.ok_or(AtlasSearchError::WrongAtlas)?;
        let entry = catalog.entry(file).ok_or(AtlasSearchError::WrongAtlas)?;
        if entry.observed_bytes() > work.options.max_file_bytes as u64 {
            snapshot.examined += 1;
            snapshot.regex.as_mut().ok_or(AtlasSearchError::WrongAtlas)?.source_limited_files += 1;
            snapshot.unavailable(file, "FILE_BYTE_LIMIT"); return Ok(());
        }
        let revision = SourceRevision::new(self.manifest.owner(), snapshot.generation)
            .map_err(|_| AtlasSearchError::IdentityExhausted)?;
        let request = CaptureRequest::new(file, revision).map_err(|_| AtlasSearchError::WrongAtlas)?;
        let root = catalog.grant().root_path().to_path_buf();
        let captured = workspace::read_capture(&root, request, entry.path(), work.options.max_file_bytes,
            work.options.max_source_bytes as u64, &mut work.io, &self.budget,
            &mut || canceled() || atlas.validate_active().is_err());
        self.validate(atlas)?; check(canceled)?;
        let capture = match captured {
            Ok(capture) => capture,
            Err(fcb::source::SourceError::Canceled) => return Err(AtlasSearchError::Canceled),
            Err(error) => {
                snapshot.examined += 1; snapshot.unavailable(file, error.code()); return Ok(());
            }
        };
        let regex = snapshot.regex.as_ref().ok_or(AtlasSearchError::WrongAtlas)?;
        let scratch = work.accumulator.windowed_scratch_bytes(capture.bytes().len(), &regex.compiled.pattern)?
            .checked_add(WITNESS_SCRATCH_BYTES).ok_or(AppError::Admission)?;
        let _lease = self.budget.try_reserve_managed(self.manifest.owner(), work.scan_id,
            ByteLength::new(scratch as u64)).map_err(|_| AppError::Admission)?;
        let member = work.accumulator.scan_capture_windowed_with_transition_limit(capture.bytes(), &regex.compiled.pattern,
            DEFAULT_REGEX_TRANSITIONS,
            &mut || canceled() || atlas.validate_active().is_err())?;
        self.validate(atlas)?; check(canceled)?;
        let report = member.result;
        if report.coverage == RegexCoverage::Canceled { return Err(AtlasSearchError::Canceled); }
        snapshot.examined += 1; snapshot.scanned += 1;
        snapshot.regex.as_mut().ok_or(AtlasSearchError::WrongAtlas)?.record_work(&work.accumulator);
        if report.coverage != RegexCoverage::Complete {
            snapshot.unavailable(file, report.coverage.code());
            if report.coverage == RegexCoverage::WorkLimit {
                snapshot.regex.as_mut().ok_or(AtlasSearchError::WrongAtlas)?.work_limited = true;
            }
            return Ok(());
        }
        if report.scanned_bytes != capture.bytes().len() as u64 {
            return Err(AtlasSearchError::WrongAtlas);
        }
        let node = atlas.atlas().node_for_file(file).map_err(AtlasSessionError::from)?;
        let hits = self.publish_regex_hits(snapshot, &capture, node, &report, canceled)?;
        snapshot.matches_seen = work.accumulator.stats().matches_seen;
        snapshot.truncated = snapshot.matches_seen > snapshot.hits.len() as u64;
        if report.matches_seen != 0 && snapshot.live_window.is_some() {
            if snapshot.files.len() == snapshot.files.capacity() { return Err(AppError::Admission.into()); }
            snapshot.retained_bytes = snapshot.retained_bytes.checked_add(capture.bytes().len()).ok_or(AppError::Admission)?;
            let witness = CaptureWitness::new(capture.bytes(),
                &mut || canceled() || atlas.validate_active().is_err())?;
            snapshot.files.push(RetainedFile { capture, node, hits, witness,
                matches_seen: report.matches_seen, verification_bytes: report.scanned_bytes });
        }
        Ok(())
    }

    fn publish_regex_hits(&self, snapshot: &mut Snapshot, capture: &CompleteCapture,
        node: AtlasNodeId, report: &RegexResult, canceled: &mut impl FnMut() -> bool)
        -> Result<usize, AtlasSearchError> {
        let before = snapshot.hits.len();
        let encoding = detect_encoding(capture.bytes());
        for hit in &report.matches {
            check(canceled)?;
            let range = hit.original_byte_range;
            if range.is_empty() || range.end().get() > capture.bytes().len() as u64
                || hit.occurrence_id == 0 || hit.occurrence_id > report.matches_seen {
                return Err(AtlasSearchError::WrongAtlas);
            }
            if range.len().get() > MAX_ATLAS_REGEX_MATCH_BYTES as u64 {
                return Err(AtlasSearchError::RegexMatchLimit);
            }
            let (first, last) = range.as_usize_bounds().map_err(|_| AtlasSearchError::WrongAtlas)?;
            let map = CaptureEncodingMap::build_with_base_offset(&capture.bytes()[first..last], encoding,
                range.start().get(), 0, 0, 0).map_err(|_| AtlasSearchError::WrongAtlas)?;
            if map.spans().iter().any(|span| matches!(span.kind,
                SpanKind::ReplacementMalformed | SpanKind::EscapedByte)) {
                return Err(AtlasSearchError::WrongAtlas);
            }
            let text = map.decoded_text();
            if text.len() > MAX_ATLAS_REGEX_MATCH_BYTES { return Err(AtlasSearchError::RegexMatchLimit); }
            if text.is_empty() || text.len() as u64 != hit.decoded_range.len()
                || snapshot.hits.len() == snapshot.hits.capacity()
                || snapshot.matched_texts.len() == snapshot.matched_texts.capacity() {
                return Err(AtlasSearchError::WrongAtlas);
            }
            let regex = snapshot.regex.as_mut().ok_or(AtlasSearchError::WrongAtlas)?;
            if regex.source_occurrences.len() != snapshot.hits.len()
                || regex.source_occurrences.len() == regex.source_occurrences.capacity() {
                return Err(AtlasSearchError::WrongAtlas);
            }
            snapshot.matched_texts.push(copy_text(text)?);
            regex.source_occurrences.push(hit.occurrence_id);
            snapshot.hits.push(AtlasSearchHit { id: snapshot.hits.len() as u64 + 1, node,
                file: capture.request().file(), revision: capture.request().revision(),
                original_range: range, source_slot: snapshot.files.len() });
        }
        Ok(snapshot.hits.len() - before)
    }

    pub(super) fn advance_regex_window(&self, atlas: &AtlasSession, snapshot: &mut Snapshot,
        work: &mut RegexWindowWork, canceled: &mut impl FnMut() -> bool) -> Result<(), AtlasSearchError> {
        let window = snapshot.live_window.as_ref().ok_or(AtlasSearchError::MissingQuery)?;
        if snapshot.hits.len() == work.capacity || work.cursor == work.origin.files.len()
            || window.offset >= work.origin.matches_seen {
            super::live_windows::finish_window(snapshot, &work.origin); return Ok(());
        }
        let source = &work.origin.files[work.cursor];
        let next_matches = work.preceding_matches.checked_add(source.matches_seen)
            .ok_or(AtlasSearchError::IdentityExhausted)?;
        if next_matches <= window.offset {
            work.accumulator.skip_verified_matches(source.matches_seen)?;
            work.preceding_matches = next_matches; work.cursor += 1; return Ok(());
        }
        let options = work.accumulator.next_options();
        let regex = snapshot.regex.as_ref().ok_or(AtlasSearchError::WrongAtlas)?;
        let scratch = work.accumulator.windowed_scratch_bytes(source.capture.bytes().len(), &regex.compiled.pattern)?
            .checked_add(WITNESS_SCRATCH_BYTES).ok_or(AppError::Admission)?;
        let _lease = self.budget.try_reserve_managed(self.manifest.owner(), work.scan_id,
            ByteLength::new(scratch as u64)).map_err(|_| AppError::Admission)?;
        let member = work.accumulator.scan_capture_windowed_with_transition_limit(source.capture.bytes(), &regex.compiled.pattern,
            DEFAULT_REGEX_TRANSITIONS,
            &mut || canceled() || atlas.validate_active().is_err())?;
        self.validate(atlas)?; check(canceled)?;
        let report = member.result;
        if report.coverage == RegexCoverage::Canceled { return Err(AtlasSearchError::Canceled); }
        let expected = source.matches_seen.saturating_sub(options.skip_matches).min(options.max_matches as u64);
        if report.coverage != RegexCoverage::Complete || report.matches_seen != source.matches_seen
            || report.matches.len() as u64 != expected
            || report.scanned_bytes != source.capture.bytes().len() as u64 {
            return Err(AtlasSearchError::RegexReplayIncomplete);
        }
        let hits = self.publish_regex_hits(snapshot, &source.capture, source.node, &report, canceled)?;
        if hits != 0 {
            snapshot.files.push(RetainedFile { capture: source.capture.clone(), node: source.node,
                hits, witness: source.witness, matches_seen: source.matches_seen,
                verification_bytes: source.verification_bytes });
        }
        snapshot.regex.as_mut().ok_or(AtlasSearchError::WrongAtlas)?.record_work(&work.accumulator);
        let window = snapshot.live_window.as_mut().ok_or(AtlasSearchError::MissingQuery)?;
        window.verified_bytes = window.verified_bytes.checked_add(report.scanned_bytes)
            .ok_or(AtlasSearchError::IdentityExhausted)?;
        work.preceding_matches = next_matches; work.cursor += 1;
        if snapshot.hits.len() == work.capacity || work.cursor == work.origin.files.len() {
            super::live_windows::finish_window(snapshot, &work.origin);
        }
        Ok(())
    }
}

fn update_coverage(atlas: &AtlasSession, snapshot: &mut Snapshot, work: &RegexWork)
    -> Result<(), AtlasSearchError> {
    snapshot.pending = snapshot.eligible_files.checked_sub(snapshot.examined).ok_or(AtlasSearchError::WrongAtlas)?;
    snapshot.source_bytes_read = work.io.bytes; snapshot.read_calls = work.io.calls;
    let regex = snapshot.regex.as_mut().ok_or(AtlasSearchError::WrongAtlas)?;
    let aggregate_exhausted = (snapshot.pending != 0 || regex.work_limited)
        && regex.transitions >= regex.max_transitions;
    if aggregate_exhausted { regex.work_limited = true; }
    snapshot.stop_reason = if aggregate_exhausted { Some(AtlasSearchStop::VerificationWorkLimit) }
        else if snapshot.pending == 0 { Some(AtlasSearchStop::AllFilesExamined) }
        else if snapshot.examined == work.options.max_files { Some(AtlasSearchStop::FileLimit) }
        else if work.io.bytes >= work.options.max_source_bytes as u64 { Some(AtlasSearchStop::SourceByteLimit) }
        else { None };
    snapshot.complete = snapshot.stop_reason.is_some() && atlas.atlas().discovery_complete()
        && snapshot.scope_region.is_none_or(|region| region.missing == 0)
        && snapshot.pending == 0 && snapshot.unavailable == 0 && !regex.work_limited;
    Ok(())
}
