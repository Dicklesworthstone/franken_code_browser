#![forbid(unsafe_code)]

//! Explicit offline search. Neither saved paths nor optional indexes supply
//! authority to read a live source. Compile before opening any archive.

use std::io::{Read, Seek};
use fcb::search::paged_snapshot::PagedSnapshot;
use fcb::search::paged_snapshot::regex::{search, SavedRegexFilter, SavedRegexReport};
use fcb::search::snapshot_scope::SnapshotScope;
use fcb::search::snapshot::MAX_PAGED_SNAPSHOT_FILE_BYTES;
use fcb::search::regex::{RegexOptions, RegexPattern, DEFAULT_REGEX_TRANSITIONS,
    MAX_REGEX_SOURCE_BYTES, REGEX_PATTERN_WORKSPACE_BYTES};
use super::{ByteLength, Failure, Output, RawPath, ResourceBudget, Settings, allocation,
    begin, catalog, matching, owner, paged, EXIT_NO_MATCH, EXIT_OK, EXIT_PARTIAL};
use crate::generation;

pub(super) fn execute(settings: &Settings, expression: &str, out: &mut Output, budget: &ResourceBudget,
    canceled: &mut impl FnMut() -> bool) -> Result<u8, Failure> {
    let _pattern = budget.try_reserve_managed(owner(), allocation(151),
        ByteLength::new(REGEX_PATTERN_WORKSPACE_BYTES as u64)).map_err(|_| Failure::new("SNAPSHOT_RESOURCE_DENIED"))?;
    let pattern = RegexPattern::compile(expression).map_err(|error| Failure::new(error.code()))?;
    let path = settings.source.as_deref().ok_or_else(|| Failure::new("CLI_MISSING_SOURCE"))?;
    let mut archive = catalog::open(path, settings.catalog.as_deref(), settings.catalog_pin,
        budget, [allocation(104), allocation(110)], canceled)?;
    let scope = settings.search_scope();
    let options = RegexOptions { max_matches: settings.limit, skip_matches: settings.skip_matches,
        max_bytes_scanned: settings.max_scan_bytes, ..Default::default() };
    let report = search(&mut archive, scope, generation(), &pattern, options, budget,
        [allocation(152), allocation(155), allocation(153), allocation(154)], &mut *canceled)?;
    render(Presentation { command: "snapshot-search", scope, max_scan_bytes: settings.max_scan_bytes,
        skip_matches: settings.skip_matches, count_all_matches: settings.count_all_matches,
        json: settings.json, index_available: false }, &archive, expression, &report, out, canceled, |_| Ok(()))
}

pub(super) struct Presentation<'a> {
    pub command: &'static str,
    pub scope: SnapshotScope<'a>,
    pub max_scan_bytes: u64,
    pub skip_matches: u64,
    pub count_all_matches: bool,
    pub json: bool,
    pub index_available: bool,
}

/// Direct and indexed searches retain one exact occurrence/count/coverage
/// contract. Index metadata and verified page I/O supplement source witnesses.
pub(super) fn render<R: Read + Seek>(settings: Presentation<'_>, archive: &PagedSnapshot<R>,
    expression: &str, report: &SavedRegexReport, out: &mut Output, canceled: &mut impl FnMut() -> bool,
    index_fields: impl FnOnce(&mut Output) -> Result<(), Failure>) -> Result<u8, Failure> {
    if canceled() { return Err(Failure::canceled()); }
    let scope = settings.scope;
    let stats = report.stats();
    let complete = report.is_complete();
    let retained = report.hits().len();
    let truncated = stats.matches_seen > retained as u64;
    if settings.json {
        begin(out, settings.command)?;
        paged::summary(out, archive.directory())?;
        index_fields(out)?;
        out.literal(",\"mode\":\"decoded-text-regex\",\"pattern\":")?; out.quoted(expression)?;
        out.literal(",\"identity_scope\":\"response-local\",\"strategy\":")?;
        out.quoted(if settings.index_available { "indexed-regex-literal-filter" } else { "direct-verified-member-scan" })?;
        out.literal(",\"index_used\":")?; out.boolean(settings.index_available)?;
        out.literal(",\"index_policy\":")?;
        out.quoted(if settings.index_available { SavedRegexFilter::POLICY } else { "direct-verified-member-scan" })?;
        out.literal(",\"case_sensitive\":true,\"normalization\":\"exact\",\"anchor_scope\":\"whole-captured-member\"")?;
        out.literal(",\"match_semantics\":\"leftmost-longest-nonoverlapping\"")?;
        out.literal(",\"matcher_strategy\":")?;
        out.quoted(if report.max_match_scalars().is_some() { "streamed-verified-member" } else { "bounded-complete-member" })?;
        out.literal(",\"max_match_scalars\":")?;
        if let Some(width) = report.max_match_scalars() { out.integer(width as u64)?; } else { out.literal("null")?; }
        matching::scope_fields(out, scope, stats.members, stats.captured, stats.membership_complete, complete)?;
        out.literal(",\"match_count_complete\":")?; out.boolean(complete)?;
        out.literal(",\"count_all_matches\":")?; out.boolean(settings.count_all_matches)?;
        out.literal(",\"truncated\":")?; out.boolean(truncated)?;
        for (key, value) in [("matches_seen", stats.matches_seen), ("stored_hits", retained as u64),
            ("files_searched", stats.files_searched as u64), ("byte_limited_files", stats.byte_limited as u64),
            ("unsupported_text_files_count", stats.unsupported as u64), ("decoded_limited_files", stats.decoded_limited as u64),
            ("work_limited_files", stats.work_limited as u64), ("member_payload_bytes_loaded", stats.verified_bytes),
            ("member_read_calls", archive.load_stats().read_calls), ("scanned_input_bytes", stats.scanned_bytes),
            ("max_scan_bytes", settings.max_scan_bytes),
            ("max_regex_source_bytes", if report.max_match_scalars().is_some() {
                MAX_PAGED_SNAPSHOT_FILE_BYTES as u64 } else { MAX_REGEX_SOURCE_BYTES as u64 }),
            ("streamed_files", stats.streamed_files as u64), ("peak_source_bytes", stats.peak_source_bytes as u64),
            ("transitions", stats.transitions), ("max_transitions", DEFAULT_REGEX_TRANSITIONS),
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
            ("index_cache_hits", stats.index.cache_hits)] {
            out.literal(",")?; out.quoted(key)?; out.literal(":")?; out.integer(value)?;
        }
        matching::window_fields(out, settings.skip_matches, report.skipped_matches(), retained,
            report.has_more_matches(), report.next_match_offset())?;
        out.literal(",\"hits\":[")?;
    } else {
        matching::scope_human(out, scope, stats.members, stats.captured, stats.membership_complete)?;
        out.literal(if complete { "Exact saved regex occurrences: " } else { "Verified regex occurrences (partial scope): " })?;
        out.literal(&stats.matches_seen.to_string())?; out.literal("\n")?;
        matching::window_human(out, settings.skip_matches, report.skipped_matches(), retained,
            report.has_more_matches(), report.next_match_offset())?;
        if !complete {
            out.literal("Fully searched members: ")?; out.literal(&stats.files_searched.to_string())?;
            out.literal(" of ")?; out.literal(&stats.members.to_string())?; out.literal(" known.\n")?;
        }
        if settings.index_available {
            out.literal("Index-certified exclusions: ")?; out.literal(&stats.index.excluded_files.to_string())?;
            out.literal("; candidates: ")?; out.literal(&stats.index.candidate_files.to_string())?;
            out.literal("; fallback members: ")?; out.literal(&stats.index.fallback_files.to_string())?;
            out.literal(". Every admitted candidate and fallback member is digest-verified before matching.\n")?;
        }
    }
    for (i, hit) in report.hits().iter().enumerate() {
        if canceled() { return Err(Failure::canceled()); }
        let target = hit.target;
        let member = archive.directory().member(target.ordinal()).ok_or_else(|| Failure::new("SNAPSHOT_INVALID_HIT"))?;
        let path = RawPath::from_bytes(member.path).to_path_buf();
        let range = target.original_range();
        if settings.json {
            if i != 0 { out.literal(",")?; }
            out.literal("{\"path\":")?; out.path(&path)?;
            out.literal(",\"file_id\":")?; out.integer(target.file().get())?;
            out.literal(",\"revision\":")?; out.integer(target.revision().get())?;
            out.literal(",\"member_ordinal\":")?; out.integer(target.ordinal() as u64)?;
            out.literal(",\"source_digest\":")?; out.quoted(&target.source_digest().to_hex())?;
            out.literal(",\"occurrence_id\":")?; out.integer(hit.matched.occurrence_id)?;
            out.literal(",\"scope_occurrence_id\":")?; out.integer(hit.scope_occurrence)?;
            out.literal(",\"original_range\":")?; out.range(range)?;
            out.literal(",\"decoded_utf8_range\":{\"start\":")?; out.integer(hit.matched.decoded_range.start().get())?;
            out.literal(",\"end\":")?; out.integer(hit.matched.decoded_range.end().get())?;
            out.literal("}}")?;
        } else {
            out.path(&path)?; out.literal(" bytes ")?; out.literal(&range.start().get().to_string())?;
            out.literal("..")?; out.literal(&range.end().get().to_string())?; out.literal("\n")?;
        }
    }
    if settings.json { out.literal("]}\n")?; }
    Ok(if !complete || truncated && !settings.count_all_matches { EXIT_PARTIAL }
        else if stats.matches_seen == 0 { EXIT_NO_MATCH } else { EXIT_OK })
}
