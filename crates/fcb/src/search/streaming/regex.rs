//! Adapter between validated source windows and the finite-width Regex cursor.

use super::*;
use fcb_search::regex::{RegexCoverage, RegexMatch, RegexPattern, RegexStreamCursor,
    DEFAULT_REGEX_TRANSITIONS, MAX_REGEX_STATES, REGEX_PATTERN_WORKSPACE_BYTES};

pub(super) struct RegexNeedle {
    pattern: Arc<RegexPattern>,
    transition_limit: u64,
}

pub(super) struct RegexWork {
    pub(super) cursor: RegexStreamCursor,
    pub(super) window: Option<CaptureEncodingMap>,
    pub(super) decoded_base: u64,
    pub(super) position: usize,
    transition_limit: u64,
}

impl RegexWork {
    pub(super) fn new(needle: &RegexNeedle) -> Result<Self, StreamReadError> {
        Ok(Self { cursor: RegexStreamCursor::new(Arc::clone(&needle.pattern), needle.transition_limit)?,
            window: None, decoded_base: 0, position: 0, transition_limit: needle.transition_limit })
    }
}

impl StreamingNeedle {
    /// Compile case-sensitive Regex for one continuous decoded observation.
    /// Only patterns with a finite maximum consumed width are admitted; the
    /// complete-capture engine remains available for unbounded repetition.
    /// Results are leftmost-longest and nonoverlapping, with exact per-hit
    /// spelling and original bytes retained independently of the pattern text.
    pub fn regex(owner: ArenaOwnerId, pattern: &str, budget: &ResourceBudget,
        allocation: ResourceAllocationId) -> Result<Self, StreamReadError> {
        Self::regex_with_limit(owner, pattern, DEFAULT_REGEX_TRANSITIONS, budget, allocation)
    }

    /// Set the default instruction/comparison work allowance for each scan.
    /// Hosts sharing an invocation allowance can lower it per worker through
    /// [`ReaderSearch::with_regex_transition_limit`] before reading begins.
    pub fn regex_with_limit(owner: ArenaOwnerId, pattern: &str, max_transitions: u64,
        budget: &ResourceBudget, allocation: ResourceAllocationId) -> Result<Self, StreamReadError> {
        let charge = REGEX_PATTERN_WORKSPACE_BYTES.checked_add(size_of::<Self>())
            .and_then(|bytes| bytes.checked_add(pattern.len())).ok_or(StreamReadError::InvalidLimits)?;
        let lease = budget.try_reserve_managed(owner, allocation, ByteLength::new(charge as u64))
            .map_err(|_| StreamReadError::ResourceDenied)?;
        let compiled = RegexPattern::compile(pattern)?;
        Self::from_compiled_regex(owner, compiled, max_transitions, lease)
    }

    /// Share an already compiled immutable program. The adapter retains its
    /// own admission for the shared program's lifetime; no member recompiles
    /// the query or substitutes a different necessary-literal proof.
    pub fn regex_compiled_with_limit(owner: ArenaOwnerId, pattern: &RegexPattern, max_transitions: u64,
        budget: &ResourceBudget, allocation: ResourceAllocationId) -> Result<Self, StreamReadError> {
        let charge = REGEX_PATTERN_WORKSPACE_BYTES.checked_add(size_of::<Self>())
            .and_then(|bytes| bytes.checked_add(pattern.syntax().len())).ok_or(StreamReadError::InvalidLimits)?;
        let lease = budget.try_reserve_managed(owner, allocation, ByteLength::new(charge as u64))
            .map_err(|_| StreamReadError::ResourceDenied)?;
        Self::from_compiled_regex(owner, pattern.clone(), max_transitions, lease)
    }

    fn from_compiled_regex(owner: ArenaOwnerId, compiled: RegexPattern, max_transitions: u64,
        lease: ResourceLease) -> Result<Self, StreamReadError> {
        let width = compiled.max_match_scalars().ok_or(RegexError::UnboundedMatch)?;
        if width == 0 || width >= MAX_REGEX_STATES { return Err(RegexError::InvalidOptions.into()); }
        let pattern = compiled.syntax();
        let mut utf8 = reserve(pattern.len())?;
        utf8.extend_from_slice(pattern.as_bytes());
        Ok(Self { owner, mode: StreamingMode::Regex, utf8, little: Vec::new(), big: Vec::new(),
            max_witness_bytes: width * 4, expression: None,
            regex: Some(RegexNeedle { pattern: Arc::new(compiled), transition_limit: max_transitions }),
            _lease: lease })
    }

    /// Declared Regex syntax, never a literal witness for an occurrence.
    pub fn regex_pattern(&self) -> Option<&str> {
        (self.mode == StreamingMode::Regex).then(|| std::str::from_utf8(&self.utf8).ok()).flatten()
    }

    /// Default matching-work allowance carried by this compiled pattern.
    /// Multi-file hosts deduct actual work from this one query allowance before
    /// admitting the next worker; it is independent of source I/O limits.
    pub fn regex_transition_limit(&self) -> Option<u64> {
        self.regex.as_ref().map(|regex| regex.transition_limit)
    }
}

impl<'needle, R: Read> ReaderSearch<'needle, R> {
    /// Override this worker's Regex allowance before any input or matching work.
    /// The immutable compiled pattern may be shared across files while the host
    /// deducts `regex_transitions()` from one invocation-wide work allowance.
    pub fn with_regex_transition_limit(mut self, max_transitions: u64) -> Result<Self, StreamReadError> {
        if self.stats.read_calls != 0 || self.stats.bytes_read != 0 || self.stats.scanned_bytes != 0
            || self.matches_seen != 0 || self.state != StreamReadState::Pending {
            return Err(StreamReadError::InvalidLimits);
        }
        let needle = self.needle.regex.as_ref().ok_or(StreamReadError::InvalidLimits)?;
        let work = self.regex.as_mut().ok_or(StreamReadError::InvalidLimits)?;
        work.cursor = RegexStreamCursor::new(Arc::clone(&needle.pattern), max_transitions)?;
        work.transition_limit = max_transitions;
        Ok(self)
    }

    /// Regex instructions, class comparisons and literal probes spent so far,
    /// including a tentative window discarded at a work limit or cancellation.
    pub fn regex_transitions(&self) -> Option<u64> {
        self.regex.as_ref().map(|work| work.cursor.transitions())
    }
    pub fn regex_transition_limit(&self) -> Option<u64> {
        self.regex.as_ref().map(|work| work.transition_limit)
    }

    pub(super) fn advance_regex(&mut self, step: StreamReadStep, canceled: &mut impl FnMut() -> bool)
        -> Result<(), StreamReadError> {
        let before = self.consumed;
        let end = self.ready.min(self.consumed + step.max_bytes.min(STREAM_BUFFER_BYTES));
        let mut emitted = 0;
        let mut processed_batch = false;
        let mut filtered_batches = 0;
        let mut probe_work = 0;
        while emitted < step.max_hits.min(MAX_STREAM_STEP_HITS) {
            if canceled() { self.cancel(); return Ok(()); }
            let work = self.regex.as_mut().ok_or(StreamReadError::InvalidRange)?;
            if let Some(hit) = work.cursor.next_match() {
                emitted += 1;
                self.retain_regex(hit)?;
                if self.state != StreamReadState::Pending { break; }
                continue;
            }
            match work.cursor.coverage() {
                Some(RegexCoverage::WorkLimit) => { self.state = StreamReadState::WorkLimit; break; }
                Some(RegexCoverage::Canceled) => { self.cancel(); break; }
                Some(RegexCoverage::Complete) => break,
                Some(_) => return Err(StreamReadError::InvalidLimits),
                None => {}
            }
            // One step performs at most one new DP window. Coalesce up to
            // 32 proved-negative windows to avoid a host round trip for every
            // 64 ASCII bytes. Yield at the first window boundary after 4096
            // probe comparisons as well for wide or highly branched patterns.
            if processed_batch { break; }
            let next = work.window.as_ref().and_then(|map| map.decoded_text()[work.position..].chars().next());
            let Some(ch) = next else {
                self.consumed = end;
                // Finish only after every decoded window has been consumed and
                // retired. A partial scalar, byte limit or call limit is not EOF.
                if self.ready == 0 && self.filled == 0
                    && (self.eof || self.stats.bytes_read == self.length.get()) {
                    work.cursor.finish(&mut *canceled)?;
                    processed_batch = true;
                    continue;
                }
                break;
            };
            let map = work.window.as_ref().ok_or(StreamReadError::InvalidRange)?;
            let decoded_start = work.decoded_base + work.position as u64;
            let decoded_end = decoded_start + ch.len_utf8() as u64;
            let raw_start = map.decoded_utf8_to_byte_offset(DecodedUtf8Offset::new(decoded_start))
                .map_err(StreamReadError::Decoder)?.get();
            let raw_end = map.decoded_utf8_to_byte_offset(DecodedUtf8Offset::new(decoded_end))
                .map_err(StreamReadError::Decoder)?.get();
            let local_end = usize::try_from(raw_end.checked_sub(self.base).ok_or(StreamReadError::InvalidRange)?)
                .map_err(|_| StreamReadError::InvalidRange)?;
            if local_end > end { self.consumed = end; break; }
            self.consumed = local_end;
            work.position += ch.len_utf8();
            self.stats.last_step_scanned = self.consumed - before;
            self.stats.scanned_bytes = self.base + self.consumed as u64;
            let transitions = work.cursor.transitions();
            let filtered = work.cursor.filtered_windows();
            work.cursor.push(SourceScalar { ch, raw_start, raw_end, decoded_start, decoded_end }, &mut *canceled)?;
            if work.cursor.filtered_windows() != filtered {
                filtered_batches += 1;
                probe_work += work.cursor.transitions() - transitions;
                processed_batch = filtered_batches >= 32 || probe_work >= 4096;
            } else {
                processed_batch = work.cursor.transitions() != transitions || work.cursor.is_finished();
            }
        }
        self.stats.last_step_scanned = self.consumed - before;
        self.stats.scanned_bytes = self.base + self.consumed as u64;
        Ok(())
    }

    fn retain_regex(&mut self, hit: RegexMatch) -> Result<(), StreamReadError> {
        let occurrence = hit.occurrence_id;
        if occurrence <= self.skip_matches { self.matches_seen = occurrence; return Ok(()); }
        if self.hits.len() == self.options.max_matches {
            self.matches_seen = occurrence;
            if !self.count_all_matches { self.state = StreamReadState::Truncated; }
            return Ok(());
        }
        let spelling = self.regex.as_ref().ok_or(StreamReadError::InvalidRange)?.cursor.matched_text(&hit)?;
        if spelling.len() > self.needle.max_witness_bytes { return Err(StreamReadError::ResourceDenied); }
        let mut text = String::new();
        text.try_reserve_exact(spelling.len()).map_err(|_| StreamReadError::AllocationFailed)?;
        if text.capacity() > self.needle.max_witness_bytes { return Err(StreamReadError::ResourceDenied); }
        text.push_str(spelling);
        let bytes = encode_witness(&text, self.encoding.ok_or(StreamReadError::InvalidRange)?, self.needle.max_witness_bytes)?;
        let range = hit.original_byte_range;
        if range.len().get() != bytes.len() as u64 { return Err(StreamReadError::InvalidRange); }
        if let Some(context) = &mut self.context { context.retain(range, self.length)?; }
        self.witnesses.push(RetainedWitness { text, bytes });
        self.hits.push(StreamingHit { occurrence, range, regex_decoded: Some(hit.decoded_range) });
        self.matches_seen = occurrence;
        Ok(())
    }
}
