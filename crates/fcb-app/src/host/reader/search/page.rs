#![forbid(unsafe_code)]

//! Bounded occurrence pages over one retained immutable capture. Every replay
//! starts at byte zero so decoding, overlapping matches and scalar expansions
//! keep their original occurrence identities. Skipped rows are never retained.

use super::*;
use fcb::search::{ParsedQuery, QueryError, MAX_QUERY_LEN, MAX_QUERY_TOKENS};

/// Keep byte queries typed through pattern admission and response encoding;
/// arbitrary input must never pass through UTF-8 decoding or text matching.
#[derive(Clone, Copy)]
enum PageNeedle<'a> {
    Text(&'a str),
    Expression(&'a str),
    Bytes(&'a [u8]),
}

/// The raw query and AST live under a reservation until both scanning and wire
/// encoding finish. Accepted hits need only ranges: the retained capture never
/// changes, and selecting one does not re-evaluate a live file or query.
struct RetainedExpression { parsed: ParsedQuery, _lease: ResourceLease }
impl RetainedExpression {
    fn admit(raw: &str, owner: ArenaOwnerId, budget: &ResourceBudget,
        id: ResourceAllocationId) -> Result<Self, ReaderSessionError> {
        if raw.len() > MAX_QUERY_LEN { return Err(QueryError::NeedleTooLong.into()); }
        let charge = size_of::<Self>() + MAX_QUERY_LEN * 32
            + MAX_QUERY_TOKENS * 8 * size_of::<String>();
        let lease = budget.try_reserve_managed(owner, id, ByteLength::new(charge as u64))
            .map_err(|_| AppError::Admission)?;
        let parsed = ParsedQuery::parse(raw)?;
        // These predicates require a workspace metadata scope. A reader has
        // exactly one immutable capture, with no admitted catalog query.
        if !parsed.path_filters.is_empty() || !parsed.lang_filters.is_empty() {
            return Err(ReaderSessionError::ExpressionScopeUnsupported);
        }
        Ok(Self { parsed, _lease: lease })
    }
}

impl ReaderSession {
    /// Return a bounded page after the first start_after occurrences. This is
    /// an ordinal, not a byte offset; two matches can name the same source unit.
    /// Every attempt needs a fresh generation. Only a fully encoded successful
    /// response replaces the accepted hit table, preserving old hits on failure.
    ///
    /// Replaying the immutable capture performs no source I/O. Its byte budget
    /// includes the skipped prefix; this is bounded replay, not an index seek.
    /// matches_seen is cumulative from source start. skipped_matches and
    /// has_more_matches distinguish omitted earlier rows from later matches.
    pub fn search_page(&mut self, generation: u64, needle: &str, start_after: u64,
        max_matches: usize, max_scan_bytes: u64, options: ReaderFindOptions,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, ReaderSessionError> {
        self.search_page_inner(generation, PageNeedle::Text(needle), start_after, max_matches,
            max_scan_bytes, options, canceled)
    }

    /// Find the primary term of a bounded expression only when every required
    /// term and exclusion is qualified against this entire immutable capture.
    /// Uses the shared expression parser and streaming search engine, including
    /// phrases, overlapping occurrences, lowercase comparison and byte maps.
    ///
    /// Raw queries are at most MAX_READER_EXPRESSION_BYTES (1024 UTF-8 bytes).
    /// Path/language/type filters are refused, not inferred from a display path.
    /// Qualification scans the whole capture within max_scan_bytes even without
    /// count_all_matches. An incomplete scan exposes no tentative hits/counts.
    /// Pages replay from byte zero; hit selection/copy uses this exact capture.
    /// Zero retained rows still require count_all_matches, as for literal pages.
    pub fn search_expression_page(&mut self, generation: u64, expression: &str,
        start_after: u64, max_matches: usize, max_scan_bytes: u64,
        options: ReaderFindOptions, canceled: impl FnMut() -> bool)
        -> Result<HostResponse, ReaderSessionError> {
        self.search_page_inner(generation, PageNeedle::Expression(expression), start_after, max_matches,
            max_scan_bytes, options, canceled)
    }

    /// Search exact original bytes, including NUL, BOMs, malformed encodings
    /// and partial source scalars. No decoding, case conversion or expression
    /// syntax applies. The same overlap, page, byte-work and count bounds as
    /// literal Find apply; zero retained rows require count_all_matches.
    ///
    /// The accepted mode stays with the hit table. hit_window returns a separate
    /// raw_selection witness with no invented decoded-text selection geometry.
    pub fn search_bytes_page(&mut self, generation: u64, needle: &[u8],
        start_after: u64, max_matches: usize, max_scan_bytes: u64,
        count_all_matches: bool, canceled: impl FnMut() -> bool)
        -> Result<HostResponse, ReaderSessionError> {
        let options = ReaderFindOptions { case_sensitive: true, count_all_matches };
        self.search_page_inner(generation, PageNeedle::Bytes(needle), start_after, max_matches,
            max_scan_bytes, options, canceled)
    }

    fn search_page_inner(&mut self, generation: u64, needle: PageNeedle<'_>, start_after: u64,
        max_matches: usize, max_scan_bytes: u64, options: ReaderFindOptions,
        mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, ReaderSessionError> {
        if generation == 0 || generation <= self.last_query_attempt {
            return Err(ReaderSessionError::StaleQuery);
        }
        let invalid_needle = match needle {
            PageNeedle::Text(text) => text.is_empty() || text.len() > MAX_READER_NEEDLE_BYTES,
            PageNeedle::Bytes(bytes) => bytes.is_empty() || bytes.len() > MAX_READER_NEEDLE_BYTES,
            PageNeedle::Expression(_) => false,
        };
        if invalid_needle || max_matches > MAX_READER_MATCHES || start_after > self.length()
            || (max_matches == 0 && !options.count_all_matches) {
            return Err(ReaderSessionError::InvalidLimits);
        }
        self.last_query_attempt = generation;
        check(&mut canceled)?;

        let [pattern_id, worker_id, result_id] = self.allocations()?;
        let raw_bytes = matches!(needle, PageNeedle::Bytes(_));
        let expression = if let PageNeedle::Expression(text) = needle {
            let [query_id] = self.allocations()?;
            Some(RetainedExpression::admit(text, self.owner(), &self.budget, query_id)?)
        } else { None };
        let pattern = if let Some(expression) = &expression {
            StreamingNeedle::expression(self.owner(), &expression.parsed,
                options.case_sensitive, &self.budget, pattern_id)?
        } else {
            match needle {
                PageNeedle::Text(text) => StreamingNeedle::text_matching(self.owner(), text,
                    options.case_sensitive, &self.budget, pattern_id)?,
                PageNeedle::Bytes(bytes) => StreamingNeedle::raw(self.owner(), bytes,
                    &self.budget, pattern_id)?,
                PageNeedle::Expression(_) => return Err(ReaderSessionError::InvalidLimits),
            }
        };
        // Bound wire escaping and hex independently of the scanner's retained
        // storage. A long query can reduce page size without losing occurrences.
        let witness_capacity = pattern.max_witness_bytes();
        // Raw hits share one literal witness and encode only ranges/IDs per
        // row; a long byte needle must not reduce their otherwise bounded page.
        let row_bytes = if raw_bytes { 256 } else {
            witness_capacity.checked_mul(8).and_then(|n| n.checked_add(256))
                .ok_or(AppError::Admission)?
        };
        let retained_limit = max_matches.min(ROW_WIRE_BYTES / row_bytes);
        if max_matches > 0 && retained_limit == 0 { return Err(AppError::Admission.into()); }
        let charge = retained_limit.checked_mul(size_of::<ByteRange>())
            .and_then(|n| n.checked_add(size_of::<AcceptedQuery>())).ok_or(AppError::Admission)?;
        let lease = self.budget.try_reserve_managed(self.owner(), result_id,
            ByteLength::new(charge as u64)).map_err(|_| AppError::Admission)?;
        let mut hits = reserve(retained_limit)?;
        let query_generation = QueryGeneration::new(self.owner(), generation)
            .map_err(|_| ReaderSessionError::IdentityExhausted)?;
        let mut scan_options = StreamReadOptions::new(query_generation);
        scan_options.max_matches = retained_limit;
        scan_options.max_bytes = max_scan_bytes;
        // A raw query explicitly bypasses the decoder, including its BOM and
        // scalar-boundary rules. The scanner rejects a text encoding for bytes.
        scan_options.encoding = if raw_bytes { None } else { Some(self.encoding) };
        let mut scan = ReaderSearch::new_page(self.capture.bytes(), *self.capture.request(),
            ByteLength::new(self.length()), &pattern, scan_options, start_after,
            options.count_all_matches, &self.budget, worker_id)?;
        while scan.state() == StreamReadState::Pending {
            scan.step(StreamReadStep::default(), query_generation, &mut canceled)?;
        }
        let (_, report) = scan.finish()?;
        check(&mut canceled)?;
        if report.state() == StreamReadState::Canceled { return Err(ReaderSessionError::Canceled); }
        if let StreamReadState::Failed(error) = report.state() { return Err(error.into()); }
        if report.matches_seen() > self.length() || report.hits().len() > retained_limit {
            return Err(AppError::Admission.into());
        }

        let mut out = self.output("find")?;
        out.literal(",\"query_generation\":")?; out.integer(generation)?;
        out.literal(",\"mode\":")?;
        out.quoted(match needle {
            PageNeedle::Bytes(_) => "raw-bytes",
            PageNeedle::Expression(_) => "decoded-text-expression",
            PageNeedle::Text(_) if options.case_sensitive => "exact-decoded-literal",
            PageNeedle::Text(_) => "unicode-lowercase-literal",
        })?;
        out.literal(",\"needle\":")?;
        match needle {
            PageNeedle::Text(text) | PageNeedle::Expression(text) => out.quoted(text)?,
            PageNeedle::Bytes(bytes) => {
                out.hex(bytes)?;
                out.literal(",\"needle_hex\":")?; out.hex(bytes)?;
            },
        }
        if let Some(expression) = &expression {
            out.literal(",\"requested_mode\":\"expression\",\"realized_mode\":\"decoded-text-expression\"")?;
            out.literal(",\"expression\":")?; out.quoted(&expression.parsed.raw_query)?;
            out.literal(",\"primary_needle\":")?; out.quoted(&expression.parsed.primary_needle)?;
            out.literal(",\"query_syntax\":\"fcb-bounded-expression/1\",\"predicate_scope\":\"retained-source-capture\"")?;
            out.literal(",\"expression_qualified\":")?;
            if let Some(qualified) = report.expression_qualified() { out.boolean(qualified)?; }
            else { out.literal("null")?; }
        }
        out.literal(",\"case_sensitive\":")?; out.boolean(options.case_sensitive)?;
        out.literal(",\"count_all_matches\":")?; out.boolean(options.count_all_matches)?;
        out.literal(",\"retained_limit\":")?; out.integer(retained_limit as u64)?;
        out.literal(",\"page_start_after\":")?; out.integer(report.page_start_after())?;
        out.literal(",\"skipped_matches\":")?; out.integer(report.skipped_matches())?;
        out.literal(",\"has_more_matches\":")?; out.boolean(report.has_more_matches())?;
        out.literal(",\"state\":")?; out.quoted(report.state().code())?;
        out.literal(",\"search_complete\":")?; out.boolean(report.input_complete())?;
        out.literal(",\"match_count_complete\":")?; out.boolean(report.input_complete())?;
        out.literal(",\"rows_truncated\":")?;
        out.boolean(report.matches_seen() > report.hits().len() as u64)?;
        out.literal(",\"scanned_bytes\":")?; out.integer(report.stats().scanned_bytes)?;
        out.literal(",\"matches_seen\":")?; out.integer(report.matches_seen())?;
        out.literal(",\"retained_hits\":")?; out.integer(report.hits().len() as u64)?;
        out.literal(",\"literal_original_hex\":")?;
        if options.case_sensitive && !report.hits().is_empty() {
            out.hex(report.witness_bytes(0)?)?;
        } else { out.literal("null")?; }
        out.literal(",\"unsupported_at\":")?;
        if let Some(offset) = report.unsupported_at() { out.integer(offset.get())?; }
        else { out.literal("null")?; }
        out.literal(",\"hits\":[")?;
        for (index, hit) in report.hits().iter().enumerate() {
            check(&mut canceled)?;
            let range = hit.original_range();
            let witness = report.witness_bytes(index)?;
            if range.end().get() > self.length() || witness.len() > witness_capacity {
                return Err(AppError::Admission.into());
            }
            if let PageNeedle::Bytes(bytes) = needle {
                let original = &self.capture.bytes()[range.start().get() as usize..range.end().get() as usize];
                if witness != bytes || original != bytes { return Err(ReaderSessionError::InvalidRange); }
            }
            hits.push(range);
            if index > 0 { out.literal(",")?; }
            out.literal("{\"hit_index\":")?; out.integer(index as u64)?;
            out.literal(",\"occurrence_id\":")?; out.integer(hit.occurrence_id())?;
            out.literal(",\"original_range\":")?; out.range(range)?;
            if !options.case_sensitive {
                let text = report.matched_text(index)?;
                if text.len() > witness_capacity { return Err(AppError::Admission.into()); }
                out.literal(",\"matched_text\":")?; out.quoted(text)?;
                out.literal(",\"original_hex\":")?; out.hex(witness)?;
            }
            out.literal("}")?;
        }
        out.literal("]}\n")?;
        let exit = if report.input_complete() { EXIT_OK } else { EXIT_PARTIAL };
        let response = self.finish_output(out, exit, &mut canceled)?;
        check(&mut canceled)?;
        self.query = Some(AcceptedQuery { generation, raw_bytes, hits, _lease: lease });
        Ok(response)
    }
}
