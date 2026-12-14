//! Shared budgets and occurrence windows for successive complete captures.
//!
//! The accumulator owns no source buffers, result vectors, patterns or resource
//! leases. A host may acquire one capture at a time and retire each member's
//! scratch after consuming its result. Pattern, membership and capture identity
//! remain the caller's responsibility; `ManifestRegexQuery` supplies those pins
//! for an already captured source universe.

use super::{RegexCoverage, RegexError, RegexMatch, RegexOptions, RegexPattern,
    RegexResult, MAX_REGEX_SOURCE_BYTES, MAX_REGEX_FINITE_CAPTURE_BYTES,
    regex_workspace_bytes, regex_finite_workspace_bytes, scan_regex_capture, scan_regex_finite_capture};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RegexCollectionStats {
    pub members_examined: usize,
    pub complete_members: usize,
    pub incomplete_members: usize,
    /// Complete preceding members whose retained counts were reused on replay.
    /// They consume no new source-byte or transition work in this operation.
    pub reused_members: usize,
    /// Qualified occurrences seen in traversal order. This is a lower bound
    /// when membership or any member is incomplete.
    pub matches_seen: u64,
    pub stored_hits: usize,
    pub scanned_bytes: u64,
    pub transitions: u64,
}

/// One member's engine result. `result.matches[*].occurrence_id` is still the
/// one-based occurrence within that source, including skipped source matches.
/// It must not be replaced with the collection ordinal for exact hit replay.
#[derive(Debug)]
pub struct RegexMemberResult {
    pub result: RegexResult,
    pub matches_before: u64,
}
impl RegexMemberResult {
    pub fn global_occurrence_id(&self, hit: &RegexMatch) -> Result<u64, RegexError> {
        if hit.occurrence_id == 0 || hit.occurrence_id > self.result.matches_seen {
            return Err(RegexError::InvalidRange);
        }
        self.matches_before.checked_add(hit.occurrence_id).ok_or(RegexError::InvalidRange)
    }
}

/// Allocation-free accounting for a frozen pattern over ordered captures.
/// `max_bytes_scanned` and `max_transitions` are aggregate operation budgets;
/// the engine's independent per-member original/decoded limits still apply.
/// Row omission never stops counting a successfully admitted member.
#[derive(Debug)]
pub struct RegexAccumulator {
    options: RegexOptions,
    stats: RegexCollectionStats,
    canceled: bool,
    failure: Option<RegexError>,
}
impl RegexAccumulator {
    pub fn new(options: RegexOptions) -> Result<Self, RegexError> {
        options.validate()?;
        Ok(Self { options, stats: RegexCollectionStats::default(), canceled: false, failure: None })
    }
    pub const fn options(&self) -> RegexOptions { self.options }
    pub const fn stats(&self) -> RegexCollectionStats { self.stats }
    pub const fn was_canceled(&self) -> bool { self.canceled }

    /// The remaining global window and work allowance for the next member.
    /// Callers inspecting these options do not advance any counters.
    pub fn next_options(&self) -> RegexOptions {
        if self.canceled || self.failure.is_some() {
            return RegexOptions { max_matches: 0, skip_matches: 0,
                max_bytes_scanned: 0, max_transitions: 0 };
        }
        RegexOptions {
            max_matches: self.options.max_matches.saturating_sub(self.stats.stored_hits),
            skip_matches: self.options.skip_matches.saturating_sub(self.stats.matches_seen),
            max_bytes_scanned: self.options.max_bytes_scanned.saturating_sub(self.stats.scanned_bytes),
            max_transitions: self.options.max_transitions.saturating_sub(self.stats.transitions),
        }
    }

    /// Reserve this amount before `scan_capture`, and keep it until its returned
    /// result is consumed. Admission refusals allocate nothing and need no lease.
    /// Compilation and any longer-lived retained rows require separate leases.
    pub fn scratch_bytes(&self, source_bytes: usize) -> Result<usize, RegexError> {
        let options = self.next_options();
        if self.canceled || self.failure.is_some() || source_bytes > MAX_REGEX_SOURCE_BYTES
            || source_bytes as u64 > options.max_bytes_scanned {
            return Ok(0);
        }
        regex_workspace_bytes(source_bytes, options.max_matches)
    }

    /// Scratch for windowed finite-width verification, or the ordinary complete
    /// scanner for an unbounded pattern. Whole admission and counters are shared.
    pub fn windowed_scratch_bytes(&self, source_bytes: usize, pattern: &RegexPattern) -> Result<usize, RegexError> {
        if pattern.max_match_scalars().is_none() { return self.scratch_bytes(source_bytes); }
        let options = self.next_options();
        if self.canceled || self.failure.is_some() || source_bytes > MAX_REGEX_FINITE_CAPTURE_BYTES
            || source_bytes as u64 > options.max_bytes_scanned { return Ok(0); }
        regex_finite_workspace_bytes(options.max_matches)
    }

    /// Search one complete original-byte domain and charge the exact engine
    /// receipt. Incomplete members add their inspected bytes/work but no hits
    /// or occurrences. Later members can still use any remaining allowance.
    /// Cancellation is terminal; a failed scan cannot be retried with an
    /// unchanged work budget because its partial work receipt may be unavailable.
    pub fn scan_capture(&mut self, bytes: &[u8], pattern: &RegexPattern,
        canceled: impl FnMut() -> bool) -> Result<RegexMemberResult, RegexError> {
        self.scan_capture_with_transition_limit(bytes, pattern, u64::MAX, canceled)
    }

    /// Apply an additional per-member transition ceiling while charging all
    /// actual work to the same aggregate budget. A member hitting this ceiling
    /// remains incomplete; subsequent members may use the remaining global
    /// allowance. Hosts can align this ceiling with their exact activation API.
    pub fn scan_capture_with_transition_limit(&mut self, bytes: &[u8], pattern: &RegexPattern,
        max_member_transitions: u64, canceled: impl FnMut() -> bool)
        -> Result<RegexMemberResult, RegexError> {
        self.scan_capture_using(bytes, pattern, max_member_transitions, false, canceled)
    }

    /// Verify finite patterns using the shared streaming matcher, and unbounded
    /// patterns using the ordinary complete scanner with its 1 MiB ceiling.
    /// No row or count from an incomplete member is charged to the collection.
    /// This additive route admits finite members up to 32 MiB without growing
    /// decoder/matcher scratch with the source. Source ownership stays external.
    pub fn scan_capture_windowed_with_transition_limit(&mut self, bytes: &[u8], pattern: &RegexPattern,
        max_member_transitions: u64, canceled: impl FnMut() -> bool)
        -> Result<RegexMemberResult, RegexError> {
        self.scan_capture_using(bytes, pattern, max_member_transitions,
            pattern.max_match_scalars().is_some(), canceled)
    }

    fn scan_capture_using(&mut self, bytes: &[u8], pattern: &RegexPattern,
        max_member_transitions: u64, finite: bool, mut canceled: impl FnMut() -> bool)
        -> Result<RegexMemberResult, RegexError> {
        if let Some(error) = self.failure { return Err(error); }
        if self.canceled {
            return Ok(RegexMemberResult {
                result: RegexResult::empty(RegexCoverage::Canceled, self.next_options()),
                matches_before: self.stats.matches_seen,
            });
        }
        let mut options = self.next_options();
        options.max_transitions = options.max_transitions.min(max_member_transitions);
        let result = match if finite { scan_regex_finite_capture(bytes, pattern, options, &mut canceled) }
            else { scan_regex_capture(bytes, pattern, options, &mut canceled) } {
            Ok(result) => result,
            Err(error) => { self.failure = Some(error); return Err(error); }
        };
        let matches_before = self.stats.matches_seen;
        match self.record(&result, options) {
            Ok(stats) => self.stats = stats,
            Err(error) => { self.failure = Some(error); return Err(error); }
        }
        self.canceled = result.coverage == RegexCoverage::Canceled;
        Ok(RegexMemberResult { result, matches_before })
    }

    fn record(&self, result: &RegexResult, options: RegexOptions)
        -> Result<RegexCollectionStats, RegexError> {
        if result.matches.len() > options.max_matches || result.scanned_bytes > options.max_bytes_scanned
            || result.transitions > options.max_transitions
            || (!result.is_complete() && (result.matches_seen != 0 || !result.matches.is_empty())) {
            return Err(RegexError::InvalidRange);
        }
        let mut stats = self.stats;
        stats.members_examined = stats.members_examined.checked_add(1).ok_or(RegexError::InvalidRange)?;
        if result.is_complete() {
            stats.complete_members = stats.complete_members.checked_add(1).ok_or(RegexError::InvalidRange)?;
        } else {
            stats.incomplete_members = stats.incomplete_members.checked_add(1).ok_or(RegexError::InvalidRange)?;
        }
        stats.matches_seen = stats.matches_seen.checked_add(result.matches_seen).ok_or(RegexError::InvalidRange)?;
        stats.stored_hits = stats.stored_hits.checked_add(result.matches.len()).ok_or(RegexError::InvalidRange)?;
        stats.scanned_bytes = stats.scanned_bytes.checked_add(result.scanned_bytes).ok_or(RegexError::InvalidRange)?;
        stats.transitions = stats.transitions.checked_add(result.transitions).ok_or(RegexError::InvalidRange)?;
        Ok(stats)
    }

    /// The manifest wrapper rechecks cancellation at its publication boundary.
    /// Retain work already performed, but retire this last member's provisional
    /// occurrences and rows before it can become part of the published report.
    pub(super) fn cancel_member(&mut self, member: &mut RegexMemberResult) -> Result<(), RegexError> {
        if self.stats.matches_seen != member.matches_before.checked_add(member.result.matches_seen)
                .ok_or(RegexError::InvalidRange)? {
            return Err(RegexError::InvalidRange);
        }
        let mut stats = self.stats;
        if member.result.is_complete() {
            stats.complete_members = stats.complete_members.checked_sub(1).ok_or(RegexError::InvalidRange)?;
            stats.incomplete_members = stats.incomplete_members.checked_add(1).ok_or(RegexError::InvalidRange)?;
        }
        stats.matches_seen = member.matches_before;
        stats.stored_hits = stats.stored_hits.checked_sub(member.result.matches.len()).ok_or(RegexError::InvalidRange)?;
        member.result.matches.clear();
        member.result.matches_seen = 0;
        member.result.coverage = RegexCoverage::Canceled;
        self.stats = stats;
        self.canceled = true;
        Ok(())
    }

    /// Reuse a previously proven complete member count during a later window
    /// of the SAME immutable captures, pattern and matching policy. This is not
    /// new verification: the caller must retain that proof and source identity.
    /// Only a member lying entirely before the requested window can be skipped;
    /// an intersecting member must use `scan_capture` to recover exact ranges.
    pub fn skip_verified_matches(&mut self, count: u64) -> Result<(), RegexError> {
        if self.canceled || self.failure.is_some()
            || count > self.options.skip_matches.saturating_sub(self.stats.matches_seen) {
            return Err(RegexError::InvalidOptions);
        }
        let mut stats = self.stats;
        stats.matches_seen = stats.matches_seen.checked_add(count).ok_or(RegexError::InvalidRange)?;
        stats.members_examined = stats.members_examined.checked_add(1).ok_or(RegexError::InvalidRange)?;
        stats.complete_members = stats.complete_members.checked_add(1).ok_or(RegexError::InvalidRange)?;
        stats.reused_members = stats.reused_members.checked_add(1).ok_or(RegexError::InvalidRange)?;
        self.stats = stats;
        Ok(())
    }

    pub fn skipped_matches(&self) -> u64 { self.options.skip_matches.min(self.stats.matches_seen) }
    pub fn rows_truncated(&self) -> bool { self.stats.matches_seen > self.stats.stored_hits as u64 }
    pub fn has_more_matches(&self) -> bool {
        self.stats.matches_seen.saturating_sub(self.options.skip_matches) > self.stats.stored_hits as u64
    }
    pub fn next_match_offset(&self) -> Option<u64> {
        if self.stats.stored_hits == 0 || !self.has_more_matches() { return None; }
        self.options.skip_matches.checked_add(self.stats.stored_hits as u64)
    }
}
