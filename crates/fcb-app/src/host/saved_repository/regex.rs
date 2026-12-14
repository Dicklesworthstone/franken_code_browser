#![forbid(unsafe_code)]

use fcb::search::paged_snapshot::regex::{search, search_indexed, SavedRegexFilter};
use fcb::search::regex::{RegexOptions, RegexPattern, DEFAULT_REGEX_TRANSITIONS,
    MAX_REGEX_PATTERN_BYTES, MAX_REGEX_SOURCE_BYTES, REGEX_PATTERN_WORKSPACE_BYTES};
use fcb::search::snapshot::MAX_PAGED_SNAPSHOT_FILE_BYTES;
use super::{check, query_attempt, scope_fields, window_fields, AppError, ByteLength, HostResponse,
    QueryGeneration, RawPath, SavedRepositoryError, SavedRepositorySession, SnapshotScope, MAX_SAVED_PAGE};

impl SavedRepositorySession {
    /// Reverify one bounded window of original-byte regex matches in the open
    /// archive. An attached index may exclude only encoding-qualified members
    /// rejected by the compiled necessary-literal plan. Every remaining member
    /// is digest-verified and matched with the same exact Regex engine.
    #[allow(clippy::too_many_arguments)]
    pub fn search_regex_scoped_page(&mut self, generation: u64, pattern: &str, max_matches: usize,
        max_scan_bytes: u64, skip_matches: u64, scope: SnapshotScope<'_>,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, SavedRepositoryError> {
        query_attempt(&mut self.last_regex_attempt, generation)?;
        check(&mut canceled)?;
        scope.validate()?;
        if max_matches > MAX_SAVED_PAGE || max_scan_bytes > 256 * 1024 * 1024 {
            return Err(SavedRepositoryError::InvalidLimits);
        }
        if pattern.len() > MAX_REGEX_PATTERN_BYTES {
            return Err(SavedRepositoryError::Regex(fcb::search::regex::RegexError::PatternTooLong));
        }
        let owner = self.owner();
        let query = QueryGeneration::new(owner, generation).map_err(|_| SavedRepositoryError::IdentityExhausted)?;
        let [pattern_id, rows_id, stream_id, source_id, scratch_id, filter_id] = self.allocations()?;
        let index_identity = self.index.as_ref().map(|index| (index.generation, index.pin));
        let options = RegexOptions { max_matches, skip_matches, max_bytes_scanned: max_scan_bytes,
            max_transitions: DEFAULT_REGEX_TRANSITIONS };
        let report = {
            let _pattern_lease = self.budget.try_reserve_managed(owner, pattern_id,
                ByteLength::new(REGEX_PATTERN_WORKSPACE_BYTES as u64)).map_err(|_| AppError::Admission)?;
            let compiled = RegexPattern::compile(pattern).map_err(SavedRepositoryError::Regex)?;
            if let Some(index) = &mut self.index {
                let filter = SavedRegexFilter::paged(&mut index.pages, self.archive.directory(), scope,
                    &compiled, &self.budget, filter_id, &mut canceled)?;
                search_indexed(&mut self.archive, query, &filter, options, &self.budget,
                    [rows_id, stream_id, source_id, scratch_id], &mut canceled)?
            } else {
                search(&mut self.archive, scope, query, &compiled, options, &self.budget,
                    [rows_id, stream_id, source_id, scratch_id], &mut canceled)?
            }
        };
        check(&mut canceled)?;
        let stats = report.stats();
        let complete = report.is_complete();
        let mut out = self.output("regex-search")?;
        out.literal(",\"mode\":\"decoded-text-regex\",\"case_sensitive\":true,\"index_used\":")?;
        out.boolean(index_identity.is_some())?;
        out.literal(",\"strategy\":")?;
        out.quoted(if index_identity.is_some() { "indexed-regex-literal-filter" } else { "direct-verified-member-scan" })?;
        out.literal(",\"index_generation\":")?;
        if let Some((generation, _)) = index_identity { out.integer(generation)?; } else { out.literal("null")?; }
        out.literal(",\"index_pin\":")?;
        if let Some((_, pin)) = index_identity { out.quoted(&pin.to_hex())?; } else { out.literal("null")?; }
        out.literal(",\"index_policy\":")?;
        out.quoted(if index_identity.is_some() { SavedRegexFilter::POLICY } else { "direct-verified-member-scan" })?;
        out.literal(",\"pattern\":")?;
        out.quoted(pattern)?;
        out.literal(",\"matcher_strategy\":")?;
        out.quoted(if report.max_match_scalars().is_some() { "streamed-verified-member" } else { "bounded-complete-member" })?;
        out.literal(",\"max_match_scalars\":")?;
        if let Some(width) = report.max_match_scalars() { out.integer(width as u64)?; } else { out.literal("null")?; }
        scope_fields(&mut out, scope.label(), scope.path(), stats.members, stats.captured,
            stats.membership_complete)?;
        out.literal(",\"match_count_complete\":")?; out.boolean(complete)?;
        for (key, value) in [
            ("query_generation", generation), ("max_matches", max_matches as u64),
            ("matches_seen", stats.matches_seen), ("retained_hits", report.hits().len() as u64),
            ("files_searched", stats.files_searched as u64), ("byte_limited_files", stats.byte_limited as u64),
            ("decoded_limited_files", stats.decoded_limited as u64), ("work_limited_files", stats.work_limited as u64),
            ("unsupported_text_files_count", stats.unsupported as u64), ("member_payload_bytes_loaded", stats.verified_bytes),
            ("scanned_input_bytes", stats.scanned_bytes), ("max_scan_bytes", max_scan_bytes),
            ("max_regex_source_bytes", if report.max_match_scalars().is_some() {
                MAX_PAGED_SNAPSHOT_FILE_BYTES as u64 } else { MAX_REGEX_SOURCE_BYTES as u64 }),
            ("streamed_files", stats.streamed_files as u64), ("peak_source_bytes", stats.peak_source_bytes as u64),
            ("transitions", stats.transitions), ("max_transitions", options.max_transitions),
            ("index_eligible_files", stats.index.eligible_files as u64),
            ("index_literal_probes", stats.index.literal_probes as u64),
            ("index_excluded_files", stats.index.excluded_files as u64),
            ("index_candidate_files", stats.index.candidate_files as u64),
            ("index_fallback_files", stats.index.fallback_files as u64),
            ("index_posting_list_lookups", stats.index.posting_list_lookups as u64),
            ("index_posting_entries_visited", stats.index.posting_entries_visited as u64),
            ("index_posting_membership_lookups", stats.index.posting_membership_lookups as u64),
            ("index_page_bytes_read", stats.index.page_bytes_read),
            ("index_page_loads", stats.index.page_loads),
            ("index_cache_hits", stats.index.cache_hits),
        ] {
            out.literal(",")?; out.quoted(key)?; out.literal(":")?; out.integer(value)?;
        }
        window_fields(&mut out, skip_matches, report.skipped_matches(), report.has_more_matches(),
            report.next_match_offset())?;
        out.literal(",\"hits\":[")?;
        for (index, hit) in report.hits().iter().enumerate() {
            check(&mut canceled)?;
            let target = hit.target;
            let member = self.archive.directory().member(target.ordinal()).ok_or(SavedRepositoryError::MissingHit)?;
            if index != 0 { out.literal(",")?; }
            out.literal("{\"member_ordinal\":")?; out.integer(target.ordinal() as u64)?;
            out.literal(",\"path\":")?; out.path(&RawPath::from_bytes(member.path).to_path_buf())?;
            out.literal(",\"observed_bytes\":")?; out.integer(member.observed_bytes)?;
            out.literal(",\"source_digest\":")?; out.quoted(&target.source_digest().to_hex())?;
            out.literal(",\"occurrence_id\":")?; out.integer(hit.matched.occurrence_id)?;
            out.literal(",\"scope_occurrence_id\":")?; out.integer(hit.scope_occurrence)?;
            out.literal(",\"original_range\":")?; out.range(target.original_range())?;
            out.literal("}")?;
        }
        out.literal("]}\n")?;
        self.finish(out, !complete, &mut canceled)
    }
}
