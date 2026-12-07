#![forbid(unsafe_code)]

//! Regex Find adapts the shared bounded matcher to retained reader authority.
//! Only a completely scanned capture can replace accepted hits. A budget,
//! decoding, syntax or witness failure leaves the previous query selectable.

use super::*;
use fcb::search::regex::{RegexCoverage, RegexOptions, RegexPattern,
    DEFAULT_REGEX_TRANSITIONS, MAX_REGEX_SOURCE_BYTES, REGEX_PATTERN_WORKSPACE_BYTES,
    regex_workspace_bytes, scan_regex_capture};
use fcb::source::{CaptureEncodingMap, SpanKind};

/// Native selection receipts independently bound decoded and original bytes.
/// Larger regex matches remain available through the range-only library API.
const MAX_MATCH_BYTES: usize = 16 * 1024;
// One bounded mapping is alive at a time; this envelope includes the decoder's
// span capacities, text, and temporary encoded witness before the output lease.
const WITNESS_SCRATCH_BYTES: usize = 8 * 1024 * 1024;

impl ReaderSession {
    /// Case-sensitive Unicode-scalar regular expressions over the same complete
    /// UTF-8/UTF-16 capture as the reader. The syntax and leftmost-longest,
    /// nonoverlapping policy are versioned separately from literal Find.
    /// Patterns accepting an empty match are refused by the shared compiler.
    ///
    /// A successful scan counts every match, retaining at most max_matches
    /// ranges after start_after. Each attempted page needs a fresh generation.
    /// The current implementation admits at most 1 MiB of original and decoded
    /// source, bounded compiled states and a fixed transition-work allowance.
    /// No source I/O, literal prefilter, or live-path verification occurs here.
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
        if self.length() > MAX_REGEX_SOURCE_BYTES as u64 {
            return Err(ReaderSessionError::RegexSourceLimit);
        }

        let [pattern_id, scratch_id, result_id, witness_id] = self.allocations()?;
        let _pattern_lease = self.budget.try_reserve_managed(self.owner(), pattern_id,
            ByteLength::new(REGEX_PATTERN_WORKSPACE_BYTES as u64)).map_err(|_| AppError::Admission)?;
        let compiled = RegexPattern::compile(pattern)?;
        let scratch = regex_workspace_bytes(self.capture.bytes().len(), max_matches)?;
        let _scratch_lease = self.budget.try_reserve_managed(self.owner(), scratch_id,
            ByteLength::new(scratch as u64)).map_err(|_| AppError::Admission)?;
        let retained = max_matches.checked_mul(size_of::<ByteRange>())
            .and_then(|n| n.checked_add(size_of::<AcceptedQuery>())).ok_or(AppError::Admission)?;
        let lease = self.budget.try_reserve_managed(self.owner(), result_id,
            ByteLength::new(retained as u64)).map_err(|_| AppError::Admission)?;
        let _witness_lease = self.budget.try_reserve_managed(self.owner(), witness_id,
            ByteLength::new(WITNESS_SCRATCH_BYTES as u64)).map_err(|_| AppError::Admission)?;
        let mut hits = reserve(max_matches)?;
        let options = RegexOptions { max_matches, skip_matches: start_after,
            max_bytes_scanned: max_scan_bytes, max_transitions: DEFAULT_REGEX_TRANSITIONS };
        let report = scan_regex_capture(self.capture.bytes(), &compiled, options, &mut canceled)?;
        check(&mut canceled)?;
        match report.coverage {
            RegexCoverage::Complete => {},
            RegexCoverage::ByteLimit => return Err(ReaderSessionError::RegexByteLimit),
            RegexCoverage::DecodedLimit => return Err(ReaderSessionError::RegexSourceLimit),
            RegexCoverage::WorkLimit => return Err(ReaderSessionError::RegexWorkLimit),
            RegexCoverage::Canceled => return Err(ReaderSessionError::Canceled),
            RegexCoverage::UnsupportedText => return Err(ReaderSessionError::RegexUnsupportedText),
        }
        if report.matches_seen > self.length() || report.matches.len() > max_matches
            || report.scanned_bytes != self.length() {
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
        out.literal(",\"skipped_matches\":")?; out.integer(start_after.min(report.matches_seen))?;
        out.literal(",\"scanned_bytes\":")?; out.integer(report.scanned_bytes)?;
        out.literal(",\"transitions\":")?; out.integer(report.transitions)?;
        out.literal(",\"transition_limit\":")?; out.integer(DEFAULT_REGEX_TRANSITIONS)?;
        out.literal(",\"matches_seen\":")?; out.integer(report.matches_seen)?;
        out.literal(",\"literal_original_hex\":null,\"unsupported_at\":null,\"hits\":[")?;

        let mut wire_bytes = 0usize;
        let mut retained_limit = max_matches;
        for hit in &report.matches {
            check(&mut canceled)?;
            let range = hit.original_byte_range;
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
            if text.is_empty() || text.len() as u64 != hit.decoded_range.len() {
                return Err(ReaderSessionError::InvalidRange);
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
            out.literal(",\"occurrence_id\":")?; out.integer(hit.occurrence_id)?;
            out.literal(",\"original_range\":")?; out.range(range)?;
            out.literal(",\"matched_text\":")?; out.quoted(text)?;
            out.literal(",\"original_hex\":")?; out.hex(original)?;
            out.literal("}")?;
            hits.push(range);
        }
        out.literal("],\"retained_limit\":")?; out.integer(retained_limit as u64)?;
        out.literal(",\"retained_hits\":")?; out.integer(hits.len() as u64)?;
        out.literal(",\"has_more_matches\":")?;
        out.boolean(report.matches_seen.saturating_sub(start_after) > hits.len() as u64)?;
        out.literal(",\"rows_truncated\":")?; out.boolean(report.matches_seen > hits.len() as u64)?;
        out.literal("}\n")?;
        let response = self.finish_output(out, EXIT_OK, &mut canceled)?;
        check(&mut canceled)?;
        self.query = Some(AcceptedQuery { generation, raw_bytes: false, hits, _lease: lease });
        Ok(response)
    }
}
