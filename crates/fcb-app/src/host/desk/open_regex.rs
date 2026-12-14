#![forbid(unsafe_code)]

//! Regex over the same frozen source collection as Desk literal Find. The
//! shared first-party verifier owns syntax, matching and original-byte maps.
//! A source is admitted whole: a prefix never becomes a fabricated regex EOF.

use super::*;
use fcb::search::regex::{RegexAccumulator, RegexOptions, RegexPattern,
    DEFAULT_REGEX_TRANSITIONS, MAX_REGEX_SOURCE_BYTES, MAX_REGEX_FINITE_CAPTURE_BYTES,
    REGEX_PATTERN_WORKSPACE_BYTES};
use fcb::source::{CaptureEncodingMap, SpanKind, detect_encoding};

/// Aggregate NFA work across one entire frozen-scope result window.
pub const MAX_OPEN_REGEX_TRANSITIONS: u64 = DEFAULT_REGEX_TRANSITIONS;
/// Each retained row verifies both exact decoded spelling and original bytes.
/// Count-only queries still count larger matches without materializing them.
pub const MAX_OPEN_REGEX_MATCH_BYTES: usize = 16 * 1024;
const WITNESS_SCRATCH_BYTES: usize = 8 * 1024 * 1024;

pub(super) struct AdmittedRegex {
    pattern: RegexPattern,
    _lease: ResourceLease,
}
impl AdmittedRegex {
    fn source_limit(&self) -> usize {
        if self.pattern.max_match_scalars().is_some() { MAX_REGEX_FINITE_CAPTURE_BYTES }
        else { MAX_REGEX_SOURCE_BYTES }
    }
    pub(super) fn encode(&self, out: &mut Output, transitions: u64) -> Result<(), OutputError> {
        out.literal(",\"requested_mode\":\"regex\",\"realized_mode\":\"decoded-text-regex\"")?;
        out.literal(",\"query_syntax\":\"fcb-bounded-regex/1\",\"match_policy\":\"leftmost-longest-nonoverlapping\"")?;
        for (key, value) in [("transition_limit", MAX_OPEN_REGEX_TRANSITIONS),
            ("transitions", transitions), ("max_regex_source_bytes", self.source_limit() as u64),
            ("max_match_witness_bytes", MAX_OPEN_REGEX_MATCH_BYTES as u64)] {
            field(out, key)?; out.integer(value)?;
        }
        out.literal(",\"regex_strategy\":")?;
        out.quoted(if self.pattern.max_match_scalars().is_some() { "finite-windowed" } else { "complete-capture" })?;
        out.literal(",\"max_match_scalars\":")?;
        match self.pattern.max_match_scalars() {
            Some(width) => out.integer(width as u64)?,
            None => out.literal("null")?,
        }
        Ok(())
    }
}

impl DeskSession {
    /// Case-sensitive Unicode-scalar Regex across the currently open captures.
    /// Uses the independent open-source query namespace; pane Find is unchanged.
    /// Every continuation reuses this scope's exact bytes, pattern and budgets.
    ///
    /// Proven finite-width patterns use bounded decoder/matcher windows over
    /// complete retained members up to 32 MiB. Unbounded repetition retains the
    /// 1 MiB original/decoded limit. Both share one 64 Mi-transition allowance
    /// for the collection and the caller's explicit whole-member byte budget.
    /// Unsupported text or exhausted work contributes no tentative rows/counts;
    /// every incomplete member remains explicit in the receipt.
    /// COUNT=false may stop between members after proving another row exists;
    /// COUNT=true visits every member allowed by the aggregate work budgets.
    ///
    /// Pattern, cancellation, allocation and retained-witness failures preserve
    /// the previously accepted query. No source path is reopened or inferred
    /// from a label. Regex eligibility never depends on a literal prefilter.
    #[allow(clippy::too_many_arguments)]
    pub fn search_open_captures_regex(&mut self, expected: u64, generation: u64,
        pattern: &str, max_matches: usize, max_scan_bytes: u64,
        count_all_matches: bool, start_after: u64, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, DeskSessionError> {
        self.validate_open_revision(expected)?;
        if max_matches > MAX_DESK_MATCHES { return Err(DeskError::InvalidLimits.into()); }
        self.claim_open_generation(generation)?;
        check(&mut canceled)?;
        let id = self.next_id()?;
        let lease = self.budget.try_reserve_managed(self.desk.owner(), id,
            ByteLength::new(REGEX_PATTERN_WORKSPACE_BYTES as u64)).map_err(|_| AppError::Admission)?;
        let compiled = AdmittedRegex { pattern: RegexPattern::compile(pattern)?, _lease: lease };
        let options = DeskFindOptions { count_all_matches, start_after, ..Default::default() };
        let scope = self.freeze_open_scope(expected, generation, pattern, max_matches,
            max_scan_bytes, options, OpenPattern::Regex(compiled), &mut canceled)?;
        let page = self.scan_open_scope(&scope, generation, start_after, &mut canceled)?;
        self.accept_open_page("find-captures", scope, page, &mut canceled)
    }

    pub(super) fn scan_open_regex(&mut self, scope: &OpenScope, compiled: &AdmittedRegex,
        page: &mut OpenPage, canceled: &mut impl FnMut() -> bool) -> Result<(), DeskSessionError> {
        let mut accumulator = RegexAccumulator::new(RegexOptions { max_matches: scope.max_matches,
            skip_matches: page.start_after, max_bytes_scanned: scope.max_scan_bytes,
            max_transitions: MAX_OPEN_REGEX_TRANSITIONS })?;
        for (source_index, source) in scope.sources.iter().enumerate() {
            check(canceled)?;
            let capture = source.view.source();
            if capture.bytes().len() > compiled.source_limit() {
                // An engine size exclusion is separate from this operation's
                // scan budget; later smaller captures remain searchable.
                page.members[source_index].state = Some(OpenMemberState::RegexSourceLimit);
                continue;
            }
            if accumulator.next_options().max_transitions == 0 { break; }
            let scratch = accumulator.windowed_scratch_bytes(capture.bytes().len(), &compiled.pattern)?;
            let _scratch_lease = if scratch == 0 { None } else {
                let charge = scratch.checked_add(if accumulator.next_options().max_matches == 0 {
                    0
                } else { WITNESS_SCRATCH_BYTES }).ok_or(AppError::Admission)?;
                let id = self.next_id()?;
                Some(self.budget.try_reserve_managed(self.desk.owner(), id,
                    ByteLength::new(charge as u64)).map_err(|_| AppError::Admission)?)
            };
            let member = accumulator.scan_capture_windowed_with_transition_limit(capture.bytes(),
                &compiled.pattern, MAX_OPEN_REGEX_TRANSITIONS, &mut *canceled)?;
            check(canceled)?;
            let report = &member.result;
            if report.coverage == RegexCoverage::Canceled { return Err(DeskError::Canceled.into()); }
            if member.matches_before != page.matches_seen
                || (report.is_complete() && report.scanned_bytes != capture.bytes().len() as u64) {
                return Err(AppError::InvalidRange.into());
            }
            page.members[source_index] = MemberStats {
                state: Some(OpenMemberState::Regex(report.coverage)),
                matches_seen: report.matches_seen, scanned_bytes: report.scanned_bytes,
                bytes_read: report.scanned_bytes, skipped_matches: report.skipped_matches(),
                transitions: report.transitions, ..Default::default()
            };
            let encoding = detect_encoding(capture.bytes());
            for hit in &report.matches {
                check(canceled)?;
                let range = hit.original_byte_range;
                if range.is_empty() || range.end().get() > capture.bytes().len() as u64 {
                    return Err(AppError::InvalidRange.into());
                }
                if range.len().get() > MAX_OPEN_REGEX_MATCH_BYTES as u64 {
                    return Err(DeskSessionError::RegexMatchLimit);
                }
                let (first, last) = range.as_usize_bounds().map_err(|_| AppError::InvalidRange)?;
                // Keeping the absolute offset prevents an interior U+FEFF
                // from being stripped as if it were a new file's BOM.
                let map = CaptureEncodingMap::build_with_base_offset(&capture.bytes()[first..last],
                    encoding, range.start().get(), 0, 0, 0).map_err(|_| AppError::InvalidRange)?;
                if map.spans().iter().any(|span| matches!(span.kind,
                    SpanKind::ReplacementMalformed | SpanKind::EscapedByte)) {
                    return Err(AppError::InvalidRange.into());
                }
                let text = map.decoded_text();
                if text.len() > MAX_OPEN_REGEX_MATCH_BYTES { return Err(DeskSessionError::RegexMatchLimit); }
                let global = member.global_occurrence_id(hit)?;
                if text.is_empty() || text.len() as u64 != hit.decoded_range.len()
                    || page.hits.len() == page.hits.capacity()
                    || global != page.start_after.checked_add(page.hits.len() as u64 + 1)
                        .ok_or(AppError::InvalidRange)? {
                    return Err(AppError::InvalidRange.into());
                }
                page.hits.push(OpenHit { source: source_index, global_occurrence: global,
                    source_occurrence: hit.occurrence_id, range, text: copy_text(text)? });
            }
            let stats = accumulator.stats();
            page.matches_seen = stats.matches_seen;
            page.scanned_bytes = stats.scanned_bytes;
            page.bytes_read = stats.scanned_bytes;
            page.transitions = stats.transitions;
            // Byte-limit refusal inspects no source prefix. Work-limit scans
            // exhaust the shared allowance, so following members stay pending.
            // Unsupported/decoded-limit members may leave room for healthy files.
            if report.coverage == RegexCoverage::ByteLimit
                || accumulator.next_options().max_transitions == 0
                || (!scope.options.count_all_matches && page.has_more(page.hits.len())) { break; }
        }
        check(canceled)
    }
}
