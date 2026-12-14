#![forbid(unsafe_code)]

//! Bounded Regex verification of an accepted immutable capture index. Probe
//! only necessary conditions from the compiled pattern. Every positive or
//! uncertified segment still enters the exact shared Regex verifier.
//! No pathname is reopened, even when later result windows are requested.

use super::*;
use fcb::search::index::export::LiteralCandidate;

impl RetainedAtlasSearch {
    /// Admit a case-sensitive Regex result window over the explicitly named
    /// retained index. The ordinary search step/page/overlay/reader operations
    /// consume this query. Each step scans at most one whole admitted capture;
    /// source reads and read calls remain zero. Row limits do not stop counting.
    ///
    /// Finite-width patterns verify complete captures up to 32 MiB through
    /// bounded windows. Unbounded patterns retain the 1 MiB original/decoded
    /// cap. Aggregate source-byte and transition limits apply. Missing captures,
    /// unsupported text and incomplete verification remain explicit coverage
    /// gaps. The pattern is never sent to the literal candidate prefilter.
    #[allow(clippy::too_many_arguments)]
    pub fn begin_indexed_regex_scoped(&mut self, atlas: &AtlasSession, generation: u64,
        index_generation: u64, pattern: &str, scope: AtlasSearchScope, result_offset: u64,
        max_matches: usize, max_scan_bytes: u64, max_transitions: u64,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, AtlasSearchError> {
        self.validate(atlas)?;
        self.record_attempt(generation)?;
        if max_matches > MAX_ATLAS_SEARCH_HITS || max_scan_bytes > MAX_ATLAS_SEARCH_SOURCE_BYTES as u64
            || max_transitions > MAX_ATLAS_REGEX_TRANSITIONS {
            return Err(AtlasSearchError::InvalidLimits);
        }
        if !scope.case_sensitive() { return Err(AtlasSearchError::RegexCaseUnsupported); }
        match self.index_generation() {
            None => return Err(AtlasSearchError::MissingIndex),
            Some(current) if current != index_generation => return Err(AtlasSearchError::StaleIndex),
            Some(_) => {}
        }
        check(&mut canceled)?;
        let pattern_id = self.next_id()?;
        let pattern_lease = self.budget.try_reserve_managed(self.manifest.owner(), pattern_id,
            ByteLength::new(REGEX_PATTERN_WORKSPACE_BYTES as u64)).map_err(|_| AppError::Admission)?;
        let compiled = Arc::new(AdmittedRegex { pattern: RegexPattern::compile(pattern)?, _lease: pattern_lease });
        let (eligible_files, scope_region) = scope.admission_counts(atlas, &mut canceled)?;
        let scope_bytes = if scope.is_all() { 0 } else {
            eligible_files.checked_mul(size_of::<FileId>()).ok_or(AppError::Admission)?
        }.checked_add(MAX_ATLAS_SEARCH_FILES * size_of::<FileId>()).ok_or(AppError::Admission)?;
        let capacity = max_matches.min(MAX_ATLAS_SEARCH_FILES);
        // Accepted results pin only files owning retained rows. Charge those
        // shared bytes here too: clearing/replacing the index cannot release
        // the accepted result's resource admission before its capture retires.
        let source_charge = if capacity == 0 { 0 } else {
            usize::try_from(self.indexed_source_bytes()).map_err(|_| AppError::Admission)?
        };
        let charge = source_charge
            .checked_add(capacity * (size_of::<RetainedFile>() + 64))
            .and_then(|n| n.checked_add(max_matches * (size_of::<AtlasSearchHit>() + size_of::<u64>())))
            .and_then(|n| n.checked_add(MAX_DIAGNOSTICS * size_of::<Unavailable>()
                + pattern.len() + size_of::<SearchWork>() + scope_bytes))
            .and_then(|n| n.checked_add(retained_text_bytes(max_matches, MAX_ATLAS_REGEX_MATCH_BYTES).ok()?))
            .ok_or(AppError::Admission)?;
        // Validation failures preserve the accepted query and index. Retire a
        // superseded provisional query before admitting the replacement state.
        self.pending = None;
        let [state_id, scan_id] = [self.next_id()?, self.next_id()?];
        let lease = self.budget.try_reserve_managed(self.manifest.owner(), state_id,
            ByteLength::new(charge as u64)).map_err(|_| AppError::Admission)?;
        let scope_files = scope.freeze(atlas, eligible_files, &mut canceled)?;
        let (captures, mut usage, diagnostics) = self.prepare_structure_sources(atlas, index_generation,
            &scope, &scope_files, max_scan_bytes, &mut canceled)?;
        usage.set_result_offset(result_offset);
        let unavailable = usage.capture_unavailable();
        let pending = eligible_files.checked_sub(unavailable).ok_or(AtlasSearchError::WrongAtlas)?;
        let regex = RegexSummary { compiled, max_source_bytes: max_scan_bytes as usize,
            max_transitions, transitions: 0, scanned_input_bytes: 0, source_limited_files: 0, work_limited: false,
            source_occurrences: reserve(max_matches)? };
        let accumulator = RegexAccumulator::new(RegexOptions { max_matches, skip_matches: result_offset,
            max_bytes_scanned: max_scan_bytes, max_transitions })?;
        let snapshot = Snapshot { generation, needle: copy_text(pattern)?, expression: None, regex: Some(regex),
            structure: None, structure_rows: Vec::new(), scope, scope_files, scope_region, eligible_files,
            files: reserve(capacity)?, hits: reserve(max_matches)?,
            matched_texts: reserve(max_matches)?, matched_text_capacity: MAX_ATLAS_REGEX_MATCH_BYTES,
            diagnostics, examined: unavailable, scanned: 0, unavailable, pending,
            matches_seen: 0, matching_files: 0, source_bytes_read: 0, read_calls: 0, retained_bytes: 0,
            count_all_matches: true, truncated: false, complete: false, stop_reason: None, step_count: 0,
            last_step_files: 0, last_step_bytes: 0, last_step_calls: 0, index_usage: Some(usage),
            live_window: None, _lease: lease };
        let work = SearchWork { snapshot, execution: SearchExecution::IndexedRegex(IndexedRegexWork {
            captures, scan_id, accumulator }) };
        let response = self.work_response(atlas, &work, "begin-indexed-regex", &mut canceled)?;
        self.validate(atlas)?; check(&mut canceled)?;
        self.pending = Some(work);
        Ok(response)
    }

    pub(in crate::host::atlas_search) fn advance_indexed_regex_work(&self, atlas: &AtlasSession,
        snapshot: &mut Snapshot, work: &mut IndexedRegexWork, canceled: &mut impl FnMut() -> bool)
        -> Result<(), AtlasSearchError> {
        // Index publication also retires pending index queries. Recheck here
        // before resolving a cursor so it can never borrow replacement bytes.
        let _ = self.structure_index(work.captures.generation)?;
        update_coverage(atlas, snapshot, work)?;
        if snapshot.stop_reason.is_none() { self.indexed_regex_one_file(atlas, snapshot, work, canceled)?; }
        update_coverage(atlas, snapshot, work)
    }

    fn indexed_regex_one_file(&self, atlas: &AtlasSession, snapshot: &mut Snapshot,
        work: &mut IndexedRegexWork, canceled: &mut impl FnMut() -> bool) -> Result<(), AtlasSearchError> {
        let file = work.captures.files.get(work.captures.cursor).copied().ok_or(AtlasSearchError::WrongAtlas)?;
        let index = self.structure_index(work.captures.generation)?;
        let capture = index.capture(file).ok_or(AtlasSearchError::WrongAtlas)?;
        let regex = snapshot.regex.as_ref().ok_or(AtlasSearchError::WrongAtlas)?;
        if capture.bytes().len() > regex.compiled.source_limit() {
            work.captures.cursor += 1; snapshot.examined += 1;
            snapshot.regex.as_mut().ok_or(AtlasSearchError::WrongAtlas)?.source_limited_files += 1;
            snapshot.unavailable(file, "FILE_BYTE_LIMIT"); return Ok(());
        }
        // Resolve negatives before charging a complete verification. This also
        // permits a zero-byte scan to finish when every member is excluded.
        let generation = fcb::QueryGeneration::new(file.owner(), snapshot.generation)
            .map_err(|_| AtlasSearchError::IdentityExhausted)?;
        let probe = index.regex_candidate(file, generation, &regex.compiled.pattern)?;
        if probe == LiteralCandidate::Absent {
            self.validate(atlas)?;
            check(canceled)?;
            work.captures.cursor += 1;
            snapshot.examined += 1;
            snapshot.index_usage.as_mut().ok_or(AtlasSearchError::WrongAtlas)?.record_structure_skip();
            return Ok(());
        }
        let next_bytes = work.captures.scanned_bytes.checked_add(capture.bytes().len() as u64)
            .ok_or(AppError::Admission)?;
        if next_bytes > work.captures.max_scan_bytes {
            // Do not turn the end of an admitted prefix into a fake Regex EOF.
            // Leave this entire member pending and retain previously proven hits.
            snapshot.stop_reason = Some(AtlasSearchStop::VerificationByteLimit);
            return Ok(());
        }
        let scratch = work.accumulator.windowed_scratch_bytes(capture.bytes().len(), &regex.compiled.pattern)?
            .checked_add(WITNESS_SCRATCH_BYTES).ok_or(AppError::Admission)?;
        let _lease = self.budget.try_reserve_managed(self.manifest.owner(), work.scan_id,
            ByteLength::new(scratch as u64)).map_err(|_| AppError::Admission)?;
        let member = work.accumulator.scan_capture_windowed_with_transition_limit(capture.bytes(), &regex.compiled.pattern,
            DEFAULT_REGEX_TRANSITIONS, &mut || canceled() || atlas.validate_active().is_err())?;
        self.validate(atlas)?; check(canceled)?;
        let report = member.result;
        if report.coverage == RegexCoverage::Canceled { return Err(AtlasSearchError::Canceled); }
        work.captures.cursor += 1;
        work.captures.scanned_bytes = next_bytes;
        snapshot.examined += 1; snapshot.scanned += 1;
        if probe == LiteralCandidate::Fallback {
            snapshot.index_usage.as_mut().ok_or(AtlasSearchError::WrongAtlas)?.record_structure_fallback();
        }
        snapshot.regex.as_mut().ok_or(AtlasSearchError::WrongAtlas)?.record_work(&work.accumulator);
        if report.coverage != RegexCoverage::Complete {
            snapshot.unavailable(file, report.coverage.code());
            if report.coverage == RegexCoverage::WorkLimit {
                snapshot.regex.as_mut().ok_or(AtlasSearchError::WrongAtlas)?.work_limited = true;
            }
            return Ok(());
        }
        if report.scanned_bytes != capture.bytes().len() as u64 { return Err(AtlasSearchError::WrongAtlas); }
        let node = atlas.atlas().node_for_file(file).map_err(AtlasSessionError::from)?;
        let hits = self.publish_regex_hits(snapshot, capture, node, &report, canceled)?;
        snapshot.matches_seen = work.accumulator.stats().matches_seen;
        snapshot.truncated = snapshot.matches_seen > snapshot.hits.len() as u64;
        if hits != 0 {
            if snapshot.files.len() == snapshot.files.capacity() { return Err(AppError::Admission.into()); }
            snapshot.retained_bytes = snapshot.retained_bytes.checked_add(capture.bytes().len()).ok_or(AppError::Admission)?;
            let witness = CaptureWitness::new(capture.bytes(),
                &mut || canceled() || atlas.validate_active().is_err())?;
            snapshot.files.push(RetainedFile { capture: capture.clone(), node, hits, witness,
                matches_seen: report.matches_seen, verification_bytes: report.scanned_bytes });
        }
        Ok(())
    }
}

fn update_coverage(atlas: &AtlasSession, snapshot: &mut Snapshot, work: &IndexedRegexWork)
    -> Result<(), AtlasSearchError> {
    snapshot.pending = snapshot.eligible_files.checked_sub(snapshot.examined).ok_or(AtlasSearchError::WrongAtlas)?;
    snapshot.index_usage.as_mut().ok_or(AtlasSearchError::WrongAtlas)?
        .record_structure_work(snapshot.scanned, work.captures.scanned_bytes);
    let regex = snapshot.regex.as_mut().ok_or(AtlasSearchError::WrongAtlas)?;
    let remaining_captures = work.captures.cursor < work.captures.files.len();
    let aggregate_exhausted = (remaining_captures || regex.work_limited)
        && regex.transitions >= regex.max_transitions;
    if aggregate_exhausted { regex.work_limited = true; }
    snapshot.stop_reason = if snapshot.stop_reason == Some(AtlasSearchStop::VerificationByteLimit) {
        snapshot.stop_reason
    } else if aggregate_exhausted { Some(AtlasSearchStop::VerificationWorkLimit) }
    else if !remaining_captures {
        Some(if snapshot.pending == 0 { AtlasSearchStop::AllFilesExamined }
            else if snapshot.pending == work.captures.outside_capture_scope { AtlasSearchStop::CaptureScope }
            else { work.captures.capture_stop })
    } else { None };
    snapshot.complete = snapshot.stop_reason.is_some() && atlas.atlas().discovery_complete()
        && snapshot.scope_region.is_none_or(|region| region.missing == 0)
        && snapshot.pending == 0 && snapshot.unavailable == 0 && !regex.work_limited;
    Ok(())
}
