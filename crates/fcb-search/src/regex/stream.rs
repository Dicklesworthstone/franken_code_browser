//! Finite-width Regex over one continuous decoded observation.
//!
//! The caller supplies complete, contiguous source scalars and signals the real
//! end separately. A read boundary, pause or exhausted I/O allowance is not EOF.
//! At most 64 candidate starts plus the pattern's proven maximum width are
//! retained. The extra scalar beyond each candidate's maximum endpoint supplies
//! right-hand assertion context. Reverse DP therefore proves each published
//! match without retaining the source or restarting from every candidate.
//! A necessary literal missing from this entire decoded window can rule out
//! all its candidate starts before allocating any DP tables. Lookahead is
//! still retained for the next window and assertions still require exact DP.

use std::sync::Arc;
use fcb_core::{ByteOffset, DecodedUtf8Offset};
use crate::normalized::SourceScalar;
use super::*;

const STARTS_PER_WINDOW: usize = 64;

/// Conservative envelope for the cursor, scalar history, decoded window,
/// temporary DP tables and a 64-hit batch. Pattern compilation/sharing and
/// caller-retained witnesses are charged separately. Independent of source size.
pub const REGEX_STREAM_WORKSPACE_BYTES: usize = 128 * 1024;

/// A resumable leftmost-longest, nonoverlapping Regex matcher for patterns with
/// a finite maximum consumed width. `*`, `+` and open upper counts remain valid
/// in complete-capture search, but are refused here unless erased by `{0}`.
///
/// Drain [`Self::next_match`] before calling `push` or `finish` again. A returned
/// match's spelling remains accessible until the next such call. Only `finish`
/// supplies true EOF; repeat it after draining each batch until `is_finished`.
/// A work/cancellation cutoff discards the current tentative window, leaving
/// already published prefix matches valid and coverage explicitly incomplete.
#[derive(Debug)]
pub struct RegexStreamCursor {
    pattern: Arc<RegexPattern>,
    width: usize,
    scalars: Vec<SourceScalar>,
    text: String,
    previous: Option<char>,
    raw_end: Option<u64>,
    decoded_end: u64,
    next_start: u64,
    matches: Vec<RegexMatch>,
    next_match: usize,
    discard: usize,
    matches_seen: u64,
    filtered_windows: u64,
    transitions: u64,
    transition_limit: u64,
    ending: bool,
    coverage: Option<RegexCoverage>,
}

impl RegexStreamCursor {
    pub fn new(pattern: Arc<RegexPattern>, max_transitions: u64) -> Result<Self, RegexError> {
        let width = pattern.max_match_scalars().ok_or(RegexError::UnboundedMatch)?;
        if width == 0 || width >= MAX_REGEX_STATES { return Err(RegexError::InvalidOptions); }
        let capacity = width.checked_add(STARTS_PER_WINDOW).ok_or(RegexError::InvalidOptions)?;
        let mut scalars = Vec::new();
        reserve(&mut scalars, capacity)?;
        let mut text = String::new();
        text.try_reserve_exact(capacity * 4).map_err(|_| RegexError::AllocationFailed)?;
        Ok(Self { pattern, width, scalars, text, previous: None, raw_end: None,
            decoded_end: 0, next_start: 0, matches: Vec::new(), next_match: 0,
            discard: 0, matches_seen: 0, filtered_windows: 0, transitions: 0, transition_limit: max_transitions,
            ending: false, coverage: None })
    }

    pub const fn matches_seen(&self) -> u64 { self.matches_seen }
    /// Number of finalized negative windows proved without running the NFA.
    /// This lets a worker coalesce cheap skips while still yielding after
    /// each full DP pass. No additional input is read to compute this count.
    pub const fn filtered_windows(&self) -> u64 { self.filtered_windows }
    /// Includes one unit for each fixed three-byte literal comparison,
    /// including positive probes subsequently verified by the NFA.
    pub const fn transitions(&self) -> u64 { self.transitions }
    pub const fn is_finished(&self) -> bool { self.coverage.is_some() }
    /// `None` means more source or EOF batches remain; it never means complete.
    pub const fn coverage(&self) -> Option<RegexCoverage> { self.coverage }
    pub fn has_pending_matches(&self) -> bool { self.next_match < self.matches.len() }

    pub fn next_match(&mut self) -> Option<RegexMatch> {
        let matched = self.matches.get(self.next_match).copied()?;
        self.next_match += 1;
        Some(matched)
    }

    /// Exact decoded spelling from the window that established this occurrence.
    /// This is never reconstructed from the Regex pattern or a live reread.
    pub fn matched_text(&self, matched: &RegexMatch) -> Result<&str, RegexError> {
        if !self.matches.iter().any(|candidate| candidate == matched) {
            return Err(RegexError::InvalidRange);
        }
        let base = self.scalars.first().ok_or(RegexError::InvalidRange)?.decoded_start;
        let start = matched.decoded_range.start().get().checked_sub(base).ok_or(RegexError::InvalidRange)?;
        let end = matched.decoded_range.end().get().checked_sub(base).ok_or(RegexError::InvalidRange)?;
        let start = usize::try_from(start).map_err(|_| RegexError::InvalidRange)?;
        let end = usize::try_from(end).map_err(|_| RegexError::InvalidRange)?;
        self.text.get(start..end).ok_or(RegexError::InvalidRange)
    }

    pub fn push(&mut self, scalar: SourceScalar, mut canceled: impl FnMut() -> bool)
        -> Result<(), RegexError> {
        if self.ending || self.is_finished() || self.has_pending_matches() {
            return Err(RegexError::InvalidOptions);
        }
        if canceled() { self.stop(RegexCoverage::Canceled); return Ok(()); }
        // The original start may follow a BOM. After that, both coordinate
        // systems are continuous and each supplied scalar has exact endpoints.
        if scalar.decoded_start != self.decoded_end
            || scalar.decoded_start.checked_add(scalar.ch.len_utf8() as u64) != Some(scalar.decoded_end)
            || scalar.raw_end.checked_sub(scalar.raw_start).is_none_or(|len| len == 0 || len > 4)
            || self.raw_end.is_some_and(|end| scalar.raw_start != end) {
            return Err(RegexError::InvalidRange);
        }
        self.retire_window();
        if self.scalars.len() >= self.width + STARTS_PER_WINDOW { return Err(RegexError::InvalidOptions); }
        self.raw_end = Some(scalar.raw_end);
        self.decoded_end = scalar.decoded_end;
        self.scalars.push(scalar);
        if self.scalars.len() == self.width + STARTS_PER_WINDOW {
            self.process(false, &mut canceled)?;
        }
        Ok(())
    }

    /// Signal actual end of the decoded observation, then drain at most one
    /// 64-start batch. Never call this for a byte/call/work limit or UI pause.
    pub fn finish(&mut self, mut canceled: impl FnMut() -> bool) -> Result<(), RegexError> {
        if self.has_pending_matches() { return Err(RegexError::InvalidOptions); }
        if self.is_finished() { return Ok(()); }
        if canceled() { self.stop(RegexCoverage::Canceled); return Ok(()); }
        self.retire_window();
        self.ending = true;
        if self.scalars.is_empty() { self.coverage = Some(RegexCoverage::Complete); return Ok(()); }
        self.process(true, &mut canceled)
    }

    /// Explicit terminal cancellation does not reinterpret a suffix as EOF.
    pub fn cancel(&mut self) {
        if !self.is_finished() { self.stop(RegexCoverage::Canceled); }
    }

    fn stop(&mut self, coverage: RegexCoverage) {
        self.matches.clear();
        self.next_match = 0;
        self.coverage = Some(coverage);
    }

    fn retire_window(&mut self) {
        if self.discard != 0 {
            self.previous = self.scalars.get(self.discard - 1).map(|scalar| scalar.ch);
            drop(self.scalars.drain(..self.discard));
            self.discard = 0;
        }
        self.matches.clear();
        self.next_match = 0;
        self.text.clear();
    }

    /// Test the first UTF-8 trigram of each requested literal. A trigram hit
    /// permits false positives when later bytes differ. Only absence
    /// proves the full literal impossible. The decoded observation contains
    /// every possible endpoint for the starts being finalized, even when the
    /// literal is at the end of a match spanning several 64-start batches.
    fn filter_window(&mut self, canceled: &mut impl FnMut() -> bool) -> Result<bool, RegexCoverage> {
        let probes = self.pattern.literal_probe_count();
        if probes == 0 || self.scalars.len() < STARTS_PER_WINDOW { return Ok(false); }
        let bytes = self.text.as_bytes();
        let positions = bytes.len() - 2;
        // Keep even a positive window's maximum probe overhead within a
        // quarter of the instruction count. These products are bounded by
        // the 256-state, 319-scalar, 16-probe limits. Do not adapt the plan
        // to remaining work: replay with the exact observed cost must agree.
        if positions * probes * 4 > (self.scalars.len() + 1) * self.pattern.state_count() {
            return Ok(false);
        }
        let mut cutoff = None;
        let remaining = self.transition_limit - self.transitions;
        let mut spent = 0u64;
        let possible = self.pattern.literal_filter(|literal| {
            if cutoff.is_some() { return true; }
            if canceled() { cutoff = Some(RegexCoverage::Canceled); return true; }
            let Some(prefix) = literal.as_bytes().get(..3) else { return true; };
            let admitted = (remaining - spent).min(positions as u64) as usize;
            if let Some(index) = bytes.windows(3).take(admitted).position(|part| part == prefix) {
                spent += index as u64 + 1;
                return true;
            }
            spent += admitted as u64;
            if admitted < positions { cutoff = Some(RegexCoverage::WorkLimit); return true; }
            false
        });
        self.transitions += spent;
        if let Some(reason) = cutoff { return Err(reason); }
        if canceled() { return Err(RegexCoverage::Canceled); }
        Ok(possible == Some(false))
    }

    fn process(&mut self, eof: bool, canceled: &mut impl FnMut() -> bool) -> Result<(), RegexError> {
        let starts = if eof { self.scalars.len().min(STARTS_PER_WINDOW) }
            else { self.scalars.len().saturating_sub(self.width).min(STARTS_PER_WINDOW) };
        if starts == 0 { return Ok(()); }
        let base = self.scalars.first().ok_or(RegexError::InvalidRange)?.decoded_start;
        self.text.clear();
        for scalar in &self.scalars { self.text.push(scalar.ch); }
        match self.filter_window(canceled) {
            Err(reason) => { self.stop(reason); return Ok(()); }
            Ok(true) => {
                // Do not reset next_start. An earlier match may extend past
                // this whole batch. retire_window preserves its left context.
                self.filtered_windows += 1;
                self.discard = starts;
                if eof && starts == self.scalars.len() { self.coverage = Some(RegexCoverage::Complete); }
                return Ok(());
            }
            Ok(false) => {}
        }
        let starts_before = if starts == self.scalars.len() { self.text.len() }
            else { usize::try_from(self.scalars[starts].decoded_start - base).map_err(|_| RegexError::InvalidRange)? };
        let start_at = self.next_start.saturating_sub(base).min(self.text.len() as u64) as usize;
        let options = RegexOptions { max_matches: STARTS_PER_WINDOW, skip_matches: 0,
            max_bytes_scanned: self.text.len() as u64,
            max_transitions: self.transition_limit.saturating_sub(self.transitions) };
        let mut result = engine::scan_window(&self.text, &self.pattern, options, engine::WindowContext {
            at_start: base == 0, at_end: eof, previous: self.previous, start_at, starts_before,
        }, canceled)?;
        self.transitions = self.transitions.checked_add(result.transitions).ok_or(RegexError::InvalidRange)?;
        if !result.is_complete() { self.stop(result.coverage); return Ok(()); }
        let count = self.matches_seen.checked_add(result.matches_seen).ok_or(RegexError::InvalidRange)?;
        // All endpoints are scalar boundaries in this same retained window.
        // u32 local DP endpoints never narrow the u64 stream/source coordinates.
        for matched in &mut result.matches {
            let start = base.checked_add(matched.decoded_range.start().get()).ok_or(RegexError::InvalidRange)?;
            let end = base.checked_add(matched.decoded_range.end().get()).ok_or(RegexError::InvalidRange)?;
            let first = self.scalars.binary_search_by_key(&start, |scalar| scalar.decoded_start)
                .map_err(|_| RegexError::InvalidRange)?;
            let last = self.scalars.binary_search_by_key(&end, |scalar| scalar.decoded_end)
                .map_err(|_| RegexError::InvalidRange)?;
            matched.original_byte_range = ByteRange::new(ByteOffset::new(self.scalars[first].raw_start),
                ByteOffset::new(self.scalars[last].raw_end)).map_err(|_| RegexError::InvalidRange)?;
            matched.decoded_range = DecodedUtf8Range::new(DecodedUtf8Offset::new(start), DecodedUtf8Offset::new(end))
                .map_err(|_| RegexError::InvalidRange)?;
            matched.occurrence_id = self.matches_seen.checked_add(matched.occurrence_id).ok_or(RegexError::InvalidRange)?;
        }
        if canceled() { self.stop(RegexCoverage::Canceled); return Ok(()); }
        if let Some(last) = result.matches.last() { self.next_start = last.decoded_range.end().get(); }
        self.matches_seen = count;
        self.matches = result.matches;
        self.next_match = 0;
        self.discard = starts;
        if eof && starts == self.scalars.len() { self.coverage = Some(RegexCoverage::Complete); }
        Ok(())
    }
}
