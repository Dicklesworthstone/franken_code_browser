#![forbid(unsafe_code)]

//! Bounded later results from the exact captures of a counted live query.
//! A fresh query still observes current files progressively. Once finished,
//! its matching captures and coverage stay frozen while windows share those
//! bytes. No index, pathname read, or alternative matcher is introduced.

use super::*;
use super::progressive::{PendingCaptureScan, SearchExecution, MAX_ATLAS_VERIFICATION_STEP_BYTES};
use std::borrow::Cow;
use fcb::search::{ParsedQuery, QueryGeneration, QueryOptions, SearchMode, UnicodeNormalization};

pub(super) struct LiveResultWindow {
    // Always the initial finished snapshot, never the preceding window. This
    // bounds retained history and keeps one source/capture admission alive.
    origin: Option<Arc<Snapshot>>,
    pub(super) offset: u64,
    pub(super) verified_bytes: u64,
}
impl LiveResultWindow {
    pub(super) fn initial() -> Self { Self { origin: None, offset: 0, verified_bytes: 0 } }
    pub(super) fn is_replay(&self) -> bool { self.origin.is_some() }
    pub(super) fn source(&self) -> Option<&Arc<Snapshot>> { self.origin.as_ref() }
    pub(super) fn encode(&self, out: &mut Output, snapshot: &Snapshot) -> Result<(), AtlasSearchError> {
        let source = self.origin.as_deref().unwrap_or(snapshot);
        let end = self.offset.checked_add(snapshot.hits.len() as u64);
        let more = end.is_some_and(|end| source.matches_seen > end);
        out.literal(",\"result_source_generation\":")?; out.integer(source.generation)?;
        out.literal(",\"result_capture_policy\":\"all-counted-matching-captures\",\"result_captured_matches\":")?;
        out.integer(source.matches_seen)?;
        out.literal(",\"result_capture_bytes\":")?; out.integer(source.retained_bytes as u64)?;
        out.literal(",\"result_offset\":")?; out.integer(self.offset)?;
        out.literal(",\"skipped_matches\":")?; out.integer(source.matches_seen.min(self.offset))?;
        out.literal(",\"window_verification_bytes\":")?; out.integer(self.verified_bytes)?;
        out.literal(",\"has_more_matches\":")?; out.boolean(more)?;
        out.literal(",\"next_match_offset\":")?;
        if more && !snapshot.hits.is_empty() { out.integer(end.ok_or(AtlasSearchError::IdentityExhausted)?)?; }
        else { out.literal("null")?; }
        Ok(())
    }
}

pub(super) struct LiveWindowWork {
    origin: Arc<Snapshot>,
    parsed: ParsedQuery,
    cursor: usize,
    preceding_matches: u64,
    capacity: usize,
    scan_id: ResourceAllocationId,
    current: Option<PendingCaptureScan>,
}

impl RetainedAtlasSearch {
    /// Materialize another occurrence window from a finished counted literal,
    /// expression or Regex query. The source generation identifies the initial query;
    /// every window uses a fresh query generation and the unchanged scopes,
    /// decoder, matching options, captured bytes, and original coverage.
    /// accepted_generation identifies the snapshot actually displayed by the
    /// caller. One such snapshot stays pinned across suppressed replay results;
    /// it does not form a history chain. Invalid/canceled admission preserves
    /// accepted work, pending work and this display pin.
    pub fn begin_live_result_window(&mut self, atlas: &AtlasSession, generation: u64,
        source_generation: u64, accepted_generation: u64, result_offset: u64, max_matches: usize,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, AtlasSearchError> {
        self.validate(atlas)?;
        if !(1..=MAX_ATLAS_SEARCH_HITS).contains(&max_matches) { return Err(AtlasSearchError::InvalidLimits); }
        let accepted = self.accepted.as_ref().ok_or(AtlasSearchError::MissingQuery)?;
        let window = accepted.live_window.as_ref().ok_or(AtlasSearchError::MissingQuery)?;
        let origin = window.origin.as_ref().unwrap_or(accepted).clone();
        if source_generation == 0 || source_generation != origin.generation {
            return Err(AtlasSearchError::StaleQuery);
        }
        if generation == 0 || generation <= self.last_attempt { return Err(AtlasSearchError::StaleQuery); }
        if origin.stop_reason.is_none() || !origin.count_all_matches || origin.structure.is_some()
            || origin.index_usage.is_some() || origin.live_window.as_ref().is_none_or(LiveResultWindow::is_replay) {
            return Err(AtlasSearchError::MissingQuery);
        }
        let display = if accepted.generation == accepted_generation {
            Arc::clone(accepted)
        } else if let Some(display) = self.live_window_display.as_ref()
            .filter(|display| display.generation == accepted_generation) {
            Arc::clone(display)
        } else if origin.generation == accepted_generation {
            Arc::clone(&origin)
        } else {
            return Err(AtlasSearchError::StaleQuery);
        };
        let display_window = display.live_window.as_ref().ok_or(AtlasSearchError::StaleQuery)?;
        let display_source = display_window.origin.as_ref().unwrap_or(&display);
        if display.stop_reason.is_none() || !Arc::ptr_eq(display_source, &origin) {
            return Err(AtlasSearchError::StaleQuery);
        }
        // A counted occurrence is navigable only if its exact capture survived.
        // The invariant is checked before a fresh generation can replace work.
        let retained_matches = origin.files.iter().try_fold(0u64, |sum, file| {
            check(&mut canceled)?;
            if file.matches_seen == 0 || file.verification_bytes > file.capture.bytes().len() as u64 {
                return Err(AtlasSearchError::WrongAtlas);
            }
            sum.checked_add(file.matches_seen).ok_or(AtlasSearchError::IdentityExhausted)
        })?;
        if retained_matches != origin.matches_seen { return Err(AtlasSearchError::MissingHit); }
        check(&mut canceled)?;
        let [state_id, scan_id] = [self.next_id()?, self.next_id()?];
        let metadata = max_matches.checked_mul(size_of::<AtlasSearchHit>() + size_of::<RetainedFile>() + 64)
            .and_then(|n| n.checked_add(MAX_DIAGNOSTICS * size_of::<Unavailable>()
                + 64 * 1024 + size_of::<SearchWork>()))
            .and_then(|n| n.checked_add(retained_text_bytes(max_matches, origin.matched_text_capacity).ok()?))
            .and_then(|n| n.checked_add(if origin.regex.is_some() { max_matches * size_of::<u64>() } else { 0 }))
            .ok_or(AppError::Admission)?;
        let lease = self.budget.try_reserve_managed(self.manifest.owner(), state_id,
            ByteLength::new(metadata as u64)).map_err(|_| AppError::Admission)?;
        let parsed = if origin.regex.is_some() { None }
        else if let Some(expression) = &origin.expression {
            Some(ParsedQuery::parse(&expression.raw).map_err(IndexError::from)?)
        } else {
            Some(ParsedQuery { primary_needle: copy_text(&origin.needle)?, is_phrase: true,
                conjunction_terms: Vec::new(), exclusion_terms: Vec::new(),
                path_filters: Vec::new(), lang_filters: Vec::new(), raw_query: copy_text(&origin.needle)? })
        };
        let snapshot = Snapshot { generation, needle: copy_text(&origin.needle)?,
            expression: origin.expression.clone(),
            regex: origin.regex.as_ref().map(|regex| regex.replay(max_matches)).transpose()?,
            structure: None, structure_rows: Vec::new(),
            scope: origin.scope.clone(), scope_files: None, scope_region: origin.scope_region,
            eligible_files: origin.eligible_files, files: reserve(max_matches)?, hits: reserve(max_matches)?,
            matched_texts: reserve(if origin.regex.is_some() || !origin.scope.case_sensitive() { max_matches } else { 0 })?,
            matched_text_capacity: origin.matched_text_capacity,
            diagnostics: origin.diagnostics.clone(), examined: origin.examined, scanned: origin.scanned,
            unavailable: origin.unavailable, pending: origin.pending, matches_seen: origin.matches_seen,
            matching_files: origin.matching_files, source_bytes_read: 0, read_calls: 0,
            retained_bytes: origin.retained_bytes,
            count_all_matches: true, truncated: origin.matches_seen != 0, complete: false, stop_reason: None,
            step_count: 0, last_step_files: 0, last_step_bytes: 0, last_step_calls: 0, index_usage: None,
            live_window: Some(LiveResultWindow { origin: Some(Arc::clone(&origin)), offset: result_offset,
                verified_bytes: 0 }), _lease: lease };
        let execution = if origin.regex.is_some() {
            SearchExecution::RegexWindow(super::regex::RegexWindowWork::new(origin,
                max_matches, result_offset, scan_id)?)
        } else {
            SearchExecution::LiveWindow(LiveWindowWork { origin,
                parsed: parsed.ok_or(AtlasSearchError::MissingQuery)?, cursor: 0,
                preceding_matches: 0, capacity: max_matches, scan_id, current: None })
        };
        let work = SearchWork { snapshot, execution };
        let response = self.work_response(atlas, &work, "begin-live-window", &mut canceled)?;
        self.validate(atlas)?; check(&mut canceled)?;
        self.record_attempt(generation)?;
        self.live_window_display = Some(display);
        self.pending = Some(work);
        Ok(response)
    }

    pub(super) fn advance_live_window(&self, atlas: &AtlasSession, snapshot: &mut Snapshot,
        work: &mut LiveWindowWork, canceled: &mut impl FnMut() -> bool) -> Result<(), AtlasSearchError> {
        let window = snapshot.live_window.as_ref().ok_or(AtlasSearchError::MissingQuery)?;
        if snapshot.hits.len() == work.capacity || work.cursor == work.origin.files.len()
            || window.offset >= work.origin.matches_seen {
            finish_window(snapshot, &work.origin);
            return Ok(());
        }
        let source = &work.origin.files[work.cursor];
        let next_matches = work.preceding_matches.checked_add(source.matches_seen)
            .ok_or(AtlasSearchError::IdentityExhausted)?;
        if next_matches <= window.offset {
            // Exact per-capture counts skip whole earlier files without decoding.
            work.preceding_matches = next_matches;
            work.cursor += 1;
            return Ok(());
        }
        if work.current.is_none() {
            let generation = QueryGeneration::new(self.manifest.owner(), snapshot.generation)
                .map_err(|_| AtlasSearchError::IdentityExhausted)?;
            let mut options = QueryOptions::new(generation).with_mode(SearchMode::DecodedText {
                case_sensitive: snapshot.scope.case_sensitive(), normalization: UnicodeNormalization::Exact,
            });
            options.max_matches = work.capacity - snapshot.hits.len();
            options.max_bytes_scanned = Some(source.verification_bytes);
            let entry = atlas.atlas().catalog().entry(source.capture.request().file())
                .ok_or(AtlasSearchError::WrongAtlas)?;
            let path = match entry.path().as_str() {
                Ok(path) => Cow::Borrowed(path),
                Err(_) => Cow::Owned(entry.path().display_escaped().to_string()),
            };
            work.current = Some(self.prepare_capture_scan(source.capture.clone(), source.node,
                &path, &work.parsed, &options, false, window.offset.saturating_sub(work.preceding_matches),
                snapshot.matched_text_capacity.max(snapshot.needle.len()), work.scan_id)?);
        }
        let scan = work.current.as_mut().ok_or(AtlasSearchError::MissingQuery)?;
        let consumed = scan.scan.step(MAX_ATLAS_VERIFICATION_STEP_BYTES,
            || canceled() || atlas.validate_active().is_err()).map_err(IndexError::from)?;
        let window = snapshot.live_window.as_mut().ok_or(AtlasSearchError::MissingQuery)?;
        window.verified_bytes = window.verified_bytes.checked_add(consumed as u64)
            .ok_or(AtlasSearchError::IdentityExhausted)?;
        self.validate(atlas)?; check(canceled)?;
        if !scan.scan.is_terminal() { return Ok(()); }
        let current = work.current.take().ok_or(AtlasSearchError::MissingQuery)?;
        let report = current.scan.into_result().map_err(IndexError::from)?;
        if report.coverage == fcb::search::SearchCoverage::CanceledEarly {
            return Err(AtlasSearchError::Canceled);
        }
        let expected = source.matches_seen.saturating_sub(window.offset.saturating_sub(work.preceding_matches))
            .min((work.capacity - snapshot.hits.len()) as u64);
        if report.matches.len() as u64 != expected || !report.unsupported_files.is_empty() {
            return Err(AtlasSearchError::MissingHit);
        }
        let source_slot = snapshot.files.len();
        for hit in report.matches {
            check(canceled)?;
            if hit.file_id != source.capture.request().file() || hit.revision != source.capture.request().revision()
                || hit.original_byte_range.is_empty() || hit.original_byte_range.end().get() > source.capture.bytes().len() as u64
                || hit.matched_text.is_empty()
                || hit.matched_text.capacity() > snapshot.matched_text_capacity.max(snapshot.needle.len()) {
                return Err(AtlasSearchError::WrongAtlas);
            }
            if snapshot.scope.case_sensitive() {
                if hit.matched_text.as_bytes() != snapshot.needle.as_bytes() { return Err(AtlasSearchError::WrongAtlas); }
            } else { snapshot.matched_texts.push(hit.matched_text); }
            snapshot.hits.push(AtlasSearchHit { id: snapshot.hits.len() as u64 + 1,
                node: source.node, file: hit.file_id, revision: hit.revision,
                original_range: hit.original_byte_range, source_slot });
        }
        if expected != 0 {
            snapshot.files.push(RetainedFile { capture: source.capture.clone(), node: source.node,
                hits: expected as usize, witness: source.witness,
                matches_seen: source.matches_seen, verification_bytes: source.verification_bytes });
        }
        work.preceding_matches = next_matches; work.cursor += 1;
        if snapshot.hits.len() == work.capacity || work.cursor == work.origin.files.len() {
            finish_window(snapshot, &work.origin);
        }
        Ok(())
    }
}

pub(super) fn finish_window(snapshot: &mut Snapshot, source: &Snapshot) {
    snapshot.stop_reason = source.stop_reason;
    snapshot.complete = source.complete;
    snapshot.truncated = source.matches_seen > snapshot.hits.len() as u64;
}
