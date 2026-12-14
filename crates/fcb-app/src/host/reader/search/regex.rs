#![forbid(unsafe_code)]

//! Regex Find adapts the shared bounded matcher to retained reader authority.
//! Only a completely scanned capture can replace accepted hits. A budget,
//! decoding, syntax or witness failure leaves the previous query selectable.

use super::*;
use fcb::search::regex::{RegexCoverage, RegexError, RegexOptions, RegexPattern, RegexResult,
    DEFAULT_REGEX_TRANSITIONS, MAX_REGEX_SOURCE_BYTES, REGEX_PATTERN_WORKSPACE_BYTES,
    regex_workspace_bytes, scan_regex_capture};
use fcb::search::StreamReadReport;
use fcb::source::{CaptureEncodingMap, SpanKind};

/// Native selection receipts independently bound decoded and original bytes.
/// Larger regex matches remain available through the range-only library API.
const MAX_MATCH_BYTES: usize = 16 * 1024;
// One bounded mapping is alive at a time; this envelope includes the decoder's
// span capacities, text, and temporary encoded witness before the output lease.
const WITNESS_SCRATCH_BYTES: usize = 8 * 1024 * 1024;

/// Both shared matchers retain the same exact range authority. The stream's
/// source is a borrowed immutable byte slice, never a file or a new observation.
/// Each variant keeps its own admission lease until the response is encoded.
enum ReaderRegexScan {
    Complete { report: RegexResult, _lease: ResourceLease },
    Streaming(StreamReadReport<'static>),
}
impl ReaderRegexScan {
    fn require_complete(&self) -> Result<(), ReaderSessionError> {
        match self {
            Self::Complete { report, .. } => match report.coverage {
                RegexCoverage::Complete => Ok(()),
                RegexCoverage::ByteLimit => Err(ReaderSessionError::RegexByteLimit),
                RegexCoverage::DecodedLimit => Err(ReaderSessionError::RegexSourceLimit),
                RegexCoverage::WorkLimit => Err(ReaderSessionError::RegexWorkLimit),
                RegexCoverage::Canceled => Err(ReaderSessionError::Canceled),
                RegexCoverage::UnsupportedText => Err(ReaderSessionError::RegexUnsupportedText),
            },
            Self::Streaming(report) => match report.state() {
                StreamReadState::Complete => Ok(()),
                StreamReadState::ByteLimit => Err(ReaderSessionError::RegexByteLimit),
                StreamReadState::WorkLimit => Err(ReaderSessionError::RegexWorkLimit),
                StreamReadState::Canceled => Err(ReaderSessionError::Canceled),
                StreamReadState::UnsupportedText => Err(ReaderSessionError::RegexUnsupportedText),
                StreamReadState::Failed(error) => Err(error.into()),
                // A bounded slice cannot short-read or fail the generous call
                // limit. Counting never stops at the retained-row allowance.
                _ => Err(ReaderSessionError::InvalidRange),
            },
        }
    }
    fn matches_seen(&self) -> u64 {
        match self { Self::Complete { report, .. } => report.matches_seen,
            Self::Streaming(report) => report.matches_seen() }
    }
    fn scanned_bytes(&self) -> u64 {
        match self { Self::Complete { report, .. } => report.scanned_bytes,
            Self::Streaming(report) => report.stats().scanned_bytes }
    }
    fn transitions(&self) -> Result<u64, ReaderSessionError> {
        match self { Self::Complete { report, .. } => Ok(report.transitions),
            Self::Streaming(report) => report.regex_transitions().ok_or(ReaderSessionError::InvalidRange) }
    }
    fn len(&self) -> usize {
        match self { Self::Complete { report, .. } => report.matches.len(),
            Self::Streaming(report) => report.hits().len() }
    }
    fn hit(&self, index: usize) -> Result<(u64, ByteRange, u64), ReaderSessionError> {
        match self {
            Self::Complete { report, .. } => {
                let hit = report.matches.get(index).ok_or(ReaderSessionError::InvalidRange)?;
                Ok((hit.occurrence_id, hit.original_byte_range, hit.decoded_range.len()))
            },
            Self::Streaming(report) => {
                let hit = report.hits().get(index).ok_or(ReaderSessionError::InvalidRange)?;
                Ok((hit.occurrence_id(), hit.original_range(), report.matched_text(index)?.len() as u64))
            },
        }
    }
}

impl ReaderSession {
    /// Case-sensitive Unicode-scalar regular expressions over the same complete
    /// UTF-8/UTF-16 capture as the reader. The syntax and leftmost-longest,
    /// nonoverlapping policy are versioned separately from literal Find.
    /// Patterns accepting an empty match are refused by the shared compiler.
    ///
    /// A successful scan counts every match, retaining at most max_matches
    /// ranges after start_after. Each attempted page needs a fresh generation.
    /// Finite-width patterns can scan the full retained capture through the
    /// shared bounded streaming matcher. Unbounded repetition uses the complete
    /// matcher within its 1 MiB original/decoded admission. Both retain bounded
    /// compiled states, the same transition allowance and exact original bytes.
    /// Neither route reopens a source or substitutes a prefix for complete input.
    pub fn search_regex_page(&mut self, generation: u64, pattern: &str,
        start_after: u64, max_matches: usize, max_scan_bytes: u64,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, ReaderSessionError> {
        if generation == 0 || generation <= self.last_query_attempt {
            return Err(ReaderSessionError::StaleQuery);
        }
        if max_matches > MAX_READER_MATCHES || start_after > self.length() {
            return Err(ReaderSessionError::InvalidLimits);
        }
        self.last_query_attempt = generation;
        check(&mut canceled)?;
        let report = self.scan_reader_regex(generation, pattern, start_after, max_matches,
            max_scan_bytes, &mut canceled)?;
        check(&mut canceled)?;
        report.require_complete()?;
        let [result_id, witness_id] = self.allocations()?;
        let retained = max_matches.checked_mul(size_of::<ByteRange>())
            .and_then(|n| n.checked_add(size_of::<AcceptedQuery>())).ok_or(AppError::Admission)?;
        let lease = self.budget.try_reserve_managed(self.owner(), result_id,
            ByteLength::new(retained as u64)).map_err(|_| AppError::Admission)?;
        let _witness_lease = self.budget.try_reserve_managed(self.owner(), witness_id,
            ByteLength::new(WITNESS_SCRATCH_BYTES as u64)).map_err(|_| AppError::Admission)?;
        let mut hits = reserve(max_matches)?;
        let matches_seen = report.matches_seen();
        if matches_seen > self.length() || report.len() > max_matches
            || report.scanned_bytes() != self.length() {
            return Err(AppError::Admission.into());
        }

        let mut out = self.output("find")?;
        out.literal(",\"query_generation\":")?; out.integer(generation)?;
        out.literal(",\"mode\":\"decoded-text-regex\",\"requested_mode\":\"regex\"")?;
        out.literal(",\"realized_mode\":\"decoded-text-regex\",\"query_syntax\":\"fcb-bounded-regex/1\"")?;
        out.literal(",\"match_policy\":\"leftmost-longest-nonoverlapping\",\"needle\":")?;
        out.quoted(pattern)?;
        out.literal(",\"case_sensitive\":true,\"count_all_matches\":true")?;
        out.literal(",\"state\":\"complete-observed-input\",\"search_complete\":true,\"match_count_complete\":true")?;
        out.literal(",\"page_start_after\":")?; out.integer(start_after)?;
        out.literal(",\"skipped_matches\":")?; out.integer(start_after.min(matches_seen))?;
        out.literal(",\"scanned_bytes\":")?; out.integer(report.scanned_bytes())?;
        out.literal(",\"transitions\":")?; out.integer(report.transitions()?)?;
        out.literal(",\"transition_limit\":")?; out.integer(DEFAULT_REGEX_TRANSITIONS)?;
        out.literal(",\"matches_seen\":")?; out.integer(matches_seen)?;
        out.literal(",\"literal_original_hex\":null,\"unsupported_at\":null,\"hits\":[")?;

        let mut wire_bytes = 0usize;
        let mut retained_limit = max_matches;
        for index in 0..report.len() {
            check(&mut canceled)?;
            let (occurrence, range, decoded_bytes) = report.hit(index)?;
            if range.is_empty() || range.end().get() > self.length() {
                return Err(ReaderSessionError::InvalidRange);
            }
            if range.len().get() > MAX_MATCH_BYTES as u64 {
                return Err(ReaderSessionError::RegexMatchLimit);
            }
            let original = &self.capture.bytes()[range.start().get() as usize..range.end().get() as usize];
            // Absolute raw offsets keep an interior U+FEFF as actual source;
            // decoding a selected slice as a new file would strip that scalar.
            let map = CaptureEncodingMap::build_with_base_offset(original, self.encoding,
                range.start().get(), 0, 0, 0).map_err(|_| ReaderSessionError::InvalidRange)?;
            if map.spans().iter().any(|span| matches!(span.kind,
                SpanKind::ReplacementMalformed | SpanKind::EscapedByte)) {
                return Err(ReaderSessionError::RegexUnsupportedText);
            }
            let text = map.decoded_text();
            if text.len() > MAX_MATCH_BYTES { return Err(ReaderSessionError::RegexMatchLimit); }
            if text.is_empty() || text.len() as u64 != decoded_bytes {
                return Err(ReaderSessionError::InvalidRange);
            }
            if let ReaderRegexScan::Streaming(streamed) = &report {
                if streamed.witness_bytes(index)? != original
                    || streamed.matched_text(index)?.as_bytes() != text.as_bytes() {
                    return Err(ReaderSessionError::InvalidRange);
                }
            }
            let row_bytes = text.len().checked_mul(6)
                .and_then(|n| n.checked_add(original.len() * 2 + 256)).ok_or(AppError::Admission)?;
            if wire_bytes.checked_add(row_bytes).ok_or(AppError::Admission)? > ROW_WIRE_BYTES {
                retained_limit = hits.len();
                break;
            }
            wire_bytes += row_bytes;
            if !hits.is_empty() { out.literal(",")?; }
            out.literal("{\"hit_index\":")?; out.integer(hits.len() as u64)?;
            out.literal(",\"occurrence_id\":")?; out.integer(occurrence)?;
            out.literal(",\"original_range\":")?; out.range(range)?;
            out.literal(",\"matched_text\":")?; out.quoted(text)?;
            out.literal(",\"original_hex\":")?; out.hex(original)?;
            out.literal("}")?;
            hits.push(range);
        }
        out.literal("],\"retained_limit\":")?; out.integer(retained_limit as u64)?;
        out.literal(",\"retained_hits\":")?; out.integer(hits.len() as u64)?;
        out.literal(",\"has_more_matches\":")?;
        out.boolean(matches_seen.saturating_sub(start_after) > hits.len() as u64)?;
        out.literal(",\"rows_truncated\":")?; out.boolean(matches_seen > hits.len() as u64)?;
        out.literal("}\n")?;
        let response = self.finish_output(out, EXIT_OK, &mut canceled)?;
        check(&mut canceled)?;
        self.query = Some(AcceptedQuery { generation, raw_bytes: false, hits, _lease: lease });
        Ok(response)
    }

    fn scan_reader_regex(&mut self, generation: u64, pattern: &str, start_after: u64,
        max_matches: usize, max_scan_bytes: u64, canceled: &mut impl FnMut() -> bool)
        -> Result<ReaderRegexScan, ReaderSessionError> {
        if self.length() > MAX_REGEX_SOURCE_BYTES as u64 {
            return self.scan_streamed_reader_regex(generation, pattern, start_after,
                max_matches, max_scan_bytes, canceled);
        }
        let [pattern_id, scratch_id] = self.allocations()?;
        let pattern_lease = self.budget.try_reserve_managed(self.owner(), pattern_id,
            ByteLength::new(REGEX_PATTERN_WORKSPACE_BYTES as u64)).map_err(|_| AppError::Admission)?;
        let compiled = RegexPattern::compile(pattern)?;
        let scratch = regex_workspace_bytes(self.capture.bytes().len(), max_matches)?;
        let lease = self.budget.try_reserve_managed(self.owner(), scratch_id,
            ByteLength::new(scratch as u64)).map_err(|_| AppError::Admission)?;
        let options = RegexOptions { max_matches, skip_matches: start_after,
            max_bytes_scanned: max_scan_bytes, max_transitions: DEFAULT_REGEX_TRANSITIONS };
        let report = scan_regex_capture(self.capture.bytes(), &compiled, options, &mut *canceled)?;
        // UTF-16 may expand beyond the complete matcher's decoded-text limit
        // while its original bytes fit. No matching work has started at this
        // decoder-only refusal. Release the complete scratch before streaming.
        if report.coverage == RegexCoverage::DecodedLimit && compiled.max_match_scalars().is_some() {
            if report.transitions != 0 { return Err(ReaderSessionError::InvalidRange); }
            drop(report); drop(lease); drop(compiled); drop(pattern_lease);
            return self.scan_streamed_reader_regex(generation, pattern, start_after,
                max_matches, max_scan_bytes, canceled);
        }
        Ok(ReaderRegexScan::Complete { report, _lease: lease })
    }

    fn scan_streamed_reader_regex(&mut self, generation: u64, pattern: &str, start_after: u64,
        max_matches: usize, max_scan_bytes: u64, canceled: &mut impl FnMut() -> bool)
        -> Result<ReaderRegexScan, ReaderSessionError> {
        if max_scan_bytes < self.length() { return Err(ReaderSessionError::RegexByteLimit); }
        if self.encoding == DetectedEncoding::Unsupported {
            return Err(ReaderSessionError::RegexUnsupportedText);
        }
        let [pattern_id, worker_id] = self.allocations()?;
        let pattern = Arc::new(StreamingNeedle::regex(self.owner(), pattern, &self.budget, pattern_id)
            .map_err(|error| match error {
                StreamReadError::Regex(RegexError::UnboundedMatch) => ReaderSessionError::RegexSourceLimit,
                StreamReadError::Regex(error) => ReaderSessionError::Regex(error),
                other => other.into(),
            })?);
        let query_generation = QueryGeneration::new(self.owner(), generation)
            .map_err(|_| ReaderSessionError::IdentityExhausted)?;
        let mut options = StreamReadOptions::new(query_generation);
        options.encoding = Some(self.encoding);
        options.max_matches = max_matches;
        options.max_bytes = max_scan_bytes;
        let mut scan = ReaderSearch::new_owned_page(self.capture.bytes(), *self.capture.request(),
            ByteLength::new(self.length()), pattern, options, start_after, true, &self.budget, worker_id)?;
        while scan.state() == StreamReadState::Pending {
            scan.step(StreamReadStep::default(), query_generation, &mut *canceled)?;
        }
        let (_, report) = scan.finish()?;
        Ok(ReaderRegexScan::Streaming(report))
    }
}
