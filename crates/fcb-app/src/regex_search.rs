#![forbid(unsafe_code)]

//! Explicit bounded regex composition. Pattern syntax and matching belong to
//! fcb-search; source acquisition and window decoding are the same services
//! used by literal search. No literal-only candidate index is consulted.

use std::io::Read;

use fcb::{BrowserSession, ByteLength, ByteRange, FileId};
use fcb::search::{ExtentQueryError, IndexError, ResourceBudget};
use fcb::search::regex::{RegexCoverage, RegexMatch, RegexOptions, RegexPattern, RegexResult,
    ManifestRegexQuery, RegexQueryError, RegexQueryPlan, RegexQueryState,
    DEFAULT_REGEX_TRANSITIONS, MAX_REGEX_SOURCE_BYTES,
    regex_workspace_bytes, scan_regex_text};
use fcb::search::workspace::{WorkspaceCaptures, WorkspaceCatalog, WorkspaceStage};
use fcb::source::CancelFlag;
use fcb::store::{Sha256, Sha256Digest};

use crate::{AppError, EXIT_NO_MATCH, EXIT_OK, EXIT_PARTIAL, allocation, generation, owner, revision};
use crate::args::{Arguments, Needle};
use crate::input::{self, Loaded};
use crate::output::Output;
use crate::{services, workspace};

pub(crate) fn execute(args: &Arguments, stdin: &mut impl Read, out: &mut Output,
    budget: &ResourceBudget, canceled: &mut impl FnMut() -> bool) -> Result<u8, AppError> {
    let Some(Needle::Regex(expression)) = args.needle.as_ref() else { return Err(AppError::InvalidRange); };
    // Reject unsupported patterns before source I/O, directory discovery or
    // stdin consumption. --text and --query retain their existing semantics.
    let plan = RegexQueryPlan::compile(owner(), expression, budget, allocation(81)).map_err(query_error)?;
    if canceled() { return Err(AppError::Canceled); }
    if args.workspace { return workspace_search(args, &plan, expression, out, budget, canceled); }
    let loaded = input::load(args, stdin, budget, canceled)?;
    window_search(args, &loaded, plan.pattern(), expression, out, budget, canceled)
}

fn window_search(args: &Arguments, loaded: &Loaded, pattern: &RegexPattern,
    expression: &str, out: &mut Output, budget: &ResourceBudget,
    canceled: &mut impl FnMut() -> bool) -> Result<u8, AppError> {
    let view = BrowserSession::new(owner()).open_extent(loaded.extent.clone())?;
    let (text, header, encoding) = services::decode_source(args, loaded, &view, budget, canceled)?;
    if text.has_replacements() { return Err(AppError::Query(ExtentQueryError::UnsupportedText)); }
    let charge = regex_workspace_bytes(text.text().len(), args.limit)?;
    let _scratch = budget.try_reserve_managed(owner(), allocation(82), ByteLength::new(charge as u64))
        .map_err(|_| AppError::Admission)?;
    let result = scan_regex_text(text.text(), pattern, RegexOptions {
        max_matches: args.limit, skip_matches: args.skip_matches, ..RegexOptions::default()
    }, &mut *canceled)?;
    if canceled() || result.coverage == RegexCoverage::Canceled { return Err(AppError::Canceled); }
    let scope_complete = result.is_complete();
    let whole = scope_complete && services::whole_scope(loaded, text.range(), header);
    let truncated = result.rows_truncated();
    if args.json {
        services::begin(out, "search")?;
        services::describe_source(loaded, out)?;
        matching_fields(out, expression, args.count_all, "retained-text-window")?;
        out.literal(",\"encoding\":")?; out.quoted(services::encoding_name(encoding))?;
        out.literal(",\"input_domain\":\"window-utf8\",\"regex_input_range\":")?; out.range(text.range())?;
        out.literal(",\"capture_digest_scope\":\"captured-range\",\"capture_sha256\":")?;
        out.quoted(&digest(loaded.extent.bytes(), canceled)?.to_hex())?;
        out.literal(",\"scope_complete\":")?; out.boolean(scope_complete)?;
        out.literal(",\"whole_file_complete\":")?; out.boolean(whole)?;
        out.literal(",\"scope_match_count_complete\":")?; out.boolean(scope_complete)?;
        out.literal(",\"match_count_complete\":")?; out.boolean(whole)?;
        result_fields(out, &result)?;
        window(out, true, args.skip_matches, result.matches_seen, result.matches.len())?;
        out.literal(",\"hits\":[")?;
        for (index, hit) in result.matches.iter().enumerate() {
            if canceled() { return Err(AppError::Canceled); }
            let selection = text.text_selection(hit.decoded_range)?;
            if selection.contains_replacements { return Err(AppError::Query(ExtentQueryError::UnsupportedText)); }
            if index > 0 { out.literal(",")?; }
            out.literal("{\"occurrence_id\":")?; out.integer(hit.occurrence_id)?;
            out.literal(",\"original_range\":")?; out.range(selection.original_range)?;
            out.literal(",\"window_utf8_range\":")?;
            decoded_range(out, hit)?;
            out.literal("}")?;
        }
        out.literal("]}\n")?;
    } else {
        out.literal(if whole { "Complete observed-file regex search\n" }
            else { "PARTIAL regex search; completion applies only to the retained text window\n" })?;
        out.literal("Case-sensitive, leftmost-longest nonoverlapping matches; anchors use the declared pattern flags within this text window.\n")?;
        for hit in &result.matches {
            if canceled() { return Err(AppError::Canceled); }
            human_range(out, text.text_selection(hit.decoded_range)?.original_range)?;
        }
        human_count(out, result.matches_seen, result.matches.len(), scope_complete)?;
        out.literal("Coverage: ")?; out.literal(coverage_name(result.coverage))?; out.literal("\n")?;
        window(out, false, args.skip_matches, result.matches_seen, result.matches.len())?;
        if truncated { out.literal("The retained window omits occurrences included in the count.\n")?; }
    }
    Ok(exit(whole, truncated, result.matches_seen))
}

fn workspace_search(args: &Arguments, plan: &RegexQueryPlan, expression: &str,
    out: &mut Output, budget: &ResourceBudget, canceled: &mut impl FnMut() -> bool)
    -> Result<u8, AppError> {
    let (root, mut catalog) = workspace::open_catalog(args, budget)?;
    let cancel = CancelFlag::new();
    while catalog.stage() == WorkspaceStage::Discovering {
        if canceled() { return Err(AppError::Canceled); }
        catalog.step(&cancel)?;
    }
    let mut captures = WorkspaceCaptures::new(&catalog, revision(), budget, allocation(34))?;
    let mut io = workspace::IoCounts::default();
    while !captures.finished() {
        if canceled() { return Err(AppError::Canceled); }
        captures.step(&cancel, |request, path, limit| {
            workspace::read_capture(&root, request, path, limit, args.max_total_bytes as u64,
                &mut io, budget, canceled)
        })?;
    }
    let count = catalog.entries().len();
    let inputs = captures.search_inputs(budget, allocation(84))?;
    let manifest = inputs.manifest()?;
    let options = RegexOptions { max_matches: args.limit, skip_matches: args.skip_matches,
        max_bytes_scanned: args.max_scan_bytes, max_transitions: DEFAULT_REGEX_TRANSITIONS };
    let mut query = ManifestRegexQuery::new(manifest, plan, generation(), options,
        budget, allocation(83)).map_err(query_error)?;
    while !query.report().is_terminal() {
        catalog.validate_active()?;
        query.step(1, generation(), budget, allocation(82), &mut *canceled).map_err(query_error)?;
    }
    let report = query.into_report();
    if canceled() || report.state() == RegexQueryState::Canceled { return Err(AppError::Canceled); }
    report.validate_delivery(catalog.id(), generation()).map_err(query_error)?;
    catalog.validate_active()?;
    let stats = report.stats();
    let complete = report.is_complete();
    let truncated = report.rows_truncated();
    if args.json {
        workspace::common(out, "search", &catalog, &root)?;
        matching_fields(out, expression, args.count_all, "whole-captured-member")?;
        out.literal(",\"strategy\":\"exact-captured-regex-scan\",\"index_skipped_files\":\"0\"")?;
        workspace::coverage(out, &catalog, complete)?;
        out.literal(",\"match_count_complete\":")?; out.boolean(complete)?;
        out.literal(",\"truncated\":")?; out.boolean(truncated)?;
        out.literal(",\"matches_seen\":")?; out.integer(stats.matches_seen)?;
        out.literal(",\"stored_hits\":")?; out.integer(stats.stored_hits as u64)?;
        window(out, true, args.skip_matches, stats.matches_seen, stats.stored_hits)?;
        out.literal(",\"scanned_input_bytes\":")?; out.integer(stats.scanned_bytes)?;
        out.literal(",\"max_scan_bytes\":")?; out.integer(args.max_scan_bytes)?;
        out.literal(",\"transitions\":")?; out.integer(stats.transitions)?;
        out.literal(",\"max_transitions\":")?; out.integer(DEFAULT_REGEX_TRANSITIONS)?;
        out.literal(",\"payload_bytes_read\":")?; out.integer(io.bytes)?;
        out.literal(",\"read_calls\":")?; out.integer(io.calls)?;
        out.literal(",\"captured_bytes\":")?; out.integer(captures.captured_bytes() as u64)?;
        out.literal(",\"examined_files\":")?; out.integer(stats.members_examined as u64)?;
        out.literal(",\"hits\":[")?;
        let mut last_digest: Option<(FileId, Sha256Digest)> = None;
        for (position, hit) in report.hits().iter().enumerate() {
            if canceled() { return Err(AppError::Canceled); }
            let capture = report.capture_for_hit(hit).map_err(query_error)?;
            if last_digest.is_none_or(|(file, _)| file != hit.file_id()) {
                last_digest = Some((hit.file_id(), digest(capture.bytes(), canceled)?));
            }
            if position != 0 { out.literal(",")?; }
            file_record(out, &catalog, hit.file_id())?;
            out.literal(",\"revision\":")?; out.integer(hit.revision().get())?;
            // Keep the existing source-local wire ordinal for compatibility;
            // collection ordering is explicit and never replaces replay identity.
            out.literal(",\"occurrence_id\":")?; out.integer(hit.source_occurrence_id())?;
            out.literal(",\"scope_occurrence_id\":")?; out.integer(hit.occurrence_id())?;
            out.literal(",\"capture_sha256\":")?;
            out.quoted(&last_digest.ok_or(AppError::InvalidRange)?.1.to_hex())?;
            out.literal(",\"capture_byte_length\":")?; out.integer(capture.bytes().len() as u64)?;
            out.literal(",\"original_range\":")?; out.range(hit.original_byte_range())?;
            out.literal(",\"decoded_utf8_range\":")?; decoded_range(out, &hit.source_match())?;
            out.literal("}")?;
        }
        out.literal("],\"unavailable_files\":[")?;
        let mut first = true;
        for ordinal in 0..count {
            if canceled() { return Err(AppError::Canceled); }
            let Some(failure) = captures.failure(ordinal) else { continue; };
            if !first { out.literal(",")?; } first = false;
            file_record(out, &catalog, catalog.file_id(ordinal).ok_or(AppError::InvalidRange)?)?;
            out.literal(",\"reason\":")?; out.quoted(failure.code())?; out.literal("}")?;
        }
        out.literal("],\"incomplete_files\":[")?;
        let mut first = true;
        for file in report.incomplete_files() {
            if canceled() { return Err(AppError::Canceled); }
            if !first { out.literal(",")?; } first = false;
            file_record(out, &catalog, file.file_id)?;
            out.literal(",\"coverage\":")?; out.quoted(coverage_name(file.coverage))?;
            out.literal(",\"scanned_input_bytes\":")?; out.integer(file.scanned_bytes)?;
            out.literal(",\"transitions\":")?; out.integer(file.transitions)?;
            out.literal("}")?;
        }
        out.literal("]}\n")?;
    } else {
        workspace::human_scope(out, &catalog)?;
        workspace::human_completion(out, &catalog, complete,
            "Complete captured-workspace regex search\n", "PARTIAL captured-workspace regex search\n")?;
        out.literal("Case-sensitive, leftmost-longest nonoverlapping matches; anchors use the declared pattern flags within each complete captured member.\n")?;
        human_count(out, stats.matches_seen, stats.stored_hits, complete)?;
        for hit in report.hits() {
            if canceled() { return Err(AppError::Canceled); }
            out.path(&catalog.entry(hit.file_id()).ok_or(AppError::InvalidRange)?.path().raw().to_path_buf())?;
            out.literal(" ")?; human_range(out, hit.original_byte_range())?;
        }
        out.literal("Unavailable captures: ")?; out.literal(&report.unavailable_files().len().to_string())?;
        out.literal("; incomplete regex scans: ")?; out.literal(&report.incomplete_files().len().to_string())?; out.literal("\n")?;
        window(out, false, args.skip_matches, stats.matches_seen, stats.stored_hits)?;
        if truncated { out.literal("The retained window omits occurrences included in the count.\n")?; }
    }
    catalog.validate_active()?;
    Ok(exit(complete, truncated, stats.matches_seen))
}

fn query_error(error: RegexQueryError) -> AppError {
    match error {
        RegexQueryError::Pattern(error) => error.into(),
        RegexQueryError::OwnerMismatch => IndexError::OwnerMismatch.into(),
        RegexQueryError::StaleQuery => IndexError::StaleQuery.into(),
        RegexQueryError::ResourceDenied | RegexQueryError::AllocationFailed => AppError::Admission,
        _ => AppError::InvalidRange,
    }
}

fn matching_fields(out: &mut Output, expression: &str, count_requested: bool, scope: &str)
    -> Result<(), AppError> {
    out.literal(",\"mode\":\"decoded-text-regex\",\"pattern\":")?; out.quoted(expression)?;
    out.literal(",\"case_sensitive\":true,\"normalization\":\"exact\",\"match_semantics\":\"leftmost-longest-nonoverlapping\",\"anchor_scope\":")?;
    out.quoted(scope)?;
    out.literal(",\"count_all_matches\":true,\"count_all_matches_requested\":")?; out.boolean(count_requested)?;
    out.literal(",\"max_regex_source_bytes\":")?; out.integer(MAX_REGEX_SOURCE_BYTES as u64)?;
    Ok(())
}

fn result_fields(out: &mut Output, result: &RegexResult) -> Result<(), AppError> {
    out.literal(",\"coverage\":")?; out.quoted(coverage_name(result.coverage))?;
    out.literal(",\"truncated\":")?; out.boolean(result.rows_truncated())?;
    out.literal(",\"matches_seen\":")?; out.integer(result.matches_seen)?;
    out.literal(",\"stored_hits\":")?; out.integer(result.matches.len() as u64)?;
    out.literal(",\"scanned_input_bytes\":")?; out.integer(result.scanned_bytes)?;
    out.literal(",\"transitions\":")?; out.integer(result.transitions)?;
    out.literal(",\"max_transitions\":")?; out.integer(DEFAULT_REGEX_TRANSITIONS)?;
    Ok(())
}

fn coverage_name(coverage: RegexCoverage) -> &'static str {
    coverage.code()
}

fn digest(bytes: &[u8], canceled: &mut impl FnMut() -> bool) -> Result<Sha256Digest, AppError> {
    let mut hash = Sha256::new();
    for chunk in bytes.chunks(64 * 1024) {
        if canceled() { return Err(AppError::Canceled); }
        hash.update(chunk);
    }
    Ok(hash.finalize())
}

fn file_record(out: &mut Output, catalog: &WorkspaceCatalog, file: FileId) -> Result<(), AppError> {
    out.literal("{\"file_id\":")?; out.integer(file.get())?;
    out.literal(",\"path\":")?;
    out.path(&catalog.entry(file).ok_or(AppError::InvalidRange)?.path().raw().to_path_buf())?;
    Ok(())
}

fn decoded_range(out: &mut Output, hit: &RegexMatch) -> Result<(), AppError> {
    out.literal("{\"start\":")?; out.integer(hit.decoded_range.start().get())?;
    out.literal(",\"end\":")?; out.integer(hit.decoded_range.end().get())?; out.literal("}")?;
    Ok(())
}

fn human_range(out: &mut Output, range: ByteRange) -> Result<(), AppError> {
    out.literal("bytes ")?; out.literal(&range.start().get().to_string())?;
    out.literal("..")?; out.literal(&range.end().get().to_string())?; out.literal("\n")?;
    Ok(())
}

/// Ordinals span completely verified members in catalog order. Each live
/// invocation captures its inputs again; saved archives provide a fixed source.
fn window(out: &mut Output, json: bool, offset: u64, seen: u64, stored: usize) -> Result<(), AppError> {
    let more = seen.saturating_sub(offset) > stored as u64;
    let next = if more && stored > 0 { offset.checked_add(stored as u64) } else { None };
    if json {
        out.literal(",\"result_offset\":")?; out.integer(offset)?;
        out.literal(",\"skipped_matches\":")?; out.integer(offset.min(seen))?;
        out.literal(",\"has_more_matches\":")?; out.boolean(more)?;
        out.literal(",\"next_match_offset\":")?;
        if let Some(next) = next { out.integer(next)?; } else { out.literal("null")?; }
    } else if let Some(next) = next {
        out.literal("Continue with --skip-matches ")?; out.literal(&next.to_string())?;
        out.literal(" on the same input and query.\n")?;
    }
    Ok(())
}

fn human_count(out: &mut Output, seen: u64, stored: usize, complete: bool) -> Result<(), AppError> {
    out.literal(if complete { "Exact occurrences: " } else { "Occurrences seen (partial count): " })?;
    out.literal(&seen.to_string())?; out.literal("; retained rows: ")?;
    out.literal(&stored.to_string())?; out.literal("\n")?;
    Ok(())
}

fn exit(complete: bool, truncated: bool, matches: u64) -> u8 {
    if !complete || truncated { EXIT_PARTIAL } else if matches == 0 { EXIT_NO_MATCH } else { EXIT_OK }
}
