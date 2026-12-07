#![forbid(unsafe_code)]

//! Explicit bounded regex composition. Pattern syntax and matching belong to
//! fcb-search; source acquisition and window decoding are the same services
//! used by literal search. No literal-only candidate index is consulted.

use std::{io::Read, mem::size_of};

use fcb::{BrowserSession, ByteLength, ByteRange, FileId};
use fcb::search::{ExtentQueryError, ResourceBudget};
use fcb::search::regex::{RegexCoverage, RegexMatch, RegexOptions, RegexPattern, RegexResult,
    DEFAULT_REGEX_TRANSITIONS, MAX_REGEX_SOURCE_BYTES, REGEX_PATTERN_WORKSPACE_BYTES,
    regex_workspace_bytes, scan_regex_capture, scan_regex_text};
use fcb::search::workspace::{WorkspaceCaptures, WorkspaceCatalog, WorkspaceStage};
use fcb::source::CancelFlag;
use fcb::store::{Sha256, Sha256Digest};

use crate::{AppError, EXIT_NO_MATCH, EXIT_OK, EXIT_PARTIAL, allocation, owner, revision};
use crate::args::{Arguments, Needle};
use crate::input::{self, Loaded};
use crate::output::Output;
use crate::{services, workspace};

pub(crate) fn execute(args: &Arguments, stdin: &mut impl Read, out: &mut Output,
    budget: &ResourceBudget, canceled: &mut impl FnMut() -> bool) -> Result<u8, AppError> {
    let Some(Needle::Regex(expression)) = args.needle.as_ref() else { return Err(AppError::InvalidRange); };
    let _pattern_lease = budget.try_reserve_managed(owner(), allocation(81),
        ByteLength::new(REGEX_PATTERN_WORKSPACE_BYTES as u64)).map_err(|_| AppError::Admission)?;
    // Reject unsupported patterns before source I/O, directory discovery or
    // stdin consumption. --text and --query retain their existing semantics.
    let pattern = RegexPattern::compile(expression)?;
    if canceled() { return Err(AppError::Canceled); }
    if args.workspace { return workspace_search(args, &pattern, expression, out, budget, canceled); }
    let loaded = input::load(args, stdin, budget, canceled)?;
    window_search(args, &loaded, &pattern, expression, out, budget, canceled)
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
        out.literal("Case-sensitive, leftmost-longest nonoverlapping matches; ^ and $ anchor this text window.\n")?;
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

struct WorkspaceResult {
    file: FileId,
    result: RegexResult,
    preceding_matches: u64,
    digest: Option<Sha256Digest>,
}

fn workspace_search(args: &Arguments, pattern: &RegexPattern, expression: &str,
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
    let charge = count.checked_mul(size_of::<WorkspaceResult>())
        .and_then(|n| args.limit.checked_mul(size_of::<RegexMatch>()).and_then(|rows| n.checked_add(rows)))
        .and_then(|n| n.checked_add(size_of::<Vec<WorkspaceResult>>())).ok_or(AppError::Admission)?;
    // This lease owns every retained result vector after per-file decoder/NFA
    // scratch is released. Total stored rows never exceed the user's one limit.
    let _results_lease = budget.try_reserve_managed(owner(), allocation(83), ByteLength::new(charge as u64))
        .map_err(|_| AppError::Admission)?;
    let mut results = Vec::new();
    results.try_reserve_exact(count).map_err(|_| AppError::Admission)?;
    if results.capacity() > count { return Err(AppError::Admission); }
    let mut scanned_bytes = 0u64;
    let mut transitions = 0u64;
    let mut matches_seen = 0u64;
    let mut stored = 0usize;
    let mut unavailable = 0usize;
    let mut incomplete = 0usize;
    for ordinal in 0..count {
        if canceled() { return Err(AppError::Canceled); }
        let file = catalog.file_id(ordinal).ok_or(AppError::InvalidRange)?;
        let Some(capture) = captures.capture(file) else {
            unavailable += 1;
            continue;
        };
        let row_limit = args.limit.saturating_sub(stored);
        let charge = regex_workspace_bytes(capture.bytes().len(), row_limit)?;
        let _scratch = budget.try_reserve_managed(owner(), allocation(82), ByteLength::new(charge as u64))
            .map_err(|_| AppError::Admission)?;
        let mut result = scan_regex_capture(capture.bytes(), pattern, RegexOptions {
            max_matches: row_limit, skip_matches: args.skip_matches.saturating_sub(matches_seen),
            max_bytes_scanned: args.max_scan_bytes.saturating_sub(scanned_bytes).min(MAX_REGEX_SOURCE_BYTES as u64),
            max_transitions: DEFAULT_REGEX_TRANSITIONS.saturating_sub(transitions),
            ..RegexOptions::default()
        }, &mut *canceled)?;
        if canceled() || result.coverage == RegexCoverage::Canceled { return Err(AppError::Canceled); }
        scanned_bytes = scanned_bytes.checked_add(result.scanned_bytes).ok_or(AppError::InvalidRange)?;
        transitions = transitions.checked_add(result.transitions).ok_or(AppError::InvalidRange)?;
        let preceding_matches = matches_seen;
        matches_seen = matches_seen.checked_add(result.matches_seen).ok_or(AppError::InvalidRange)?;
        stored = stored.checked_add(result.matches.len()).ok_or(AppError::InvalidRange)?;
        if stored > args.limit { return Err(AppError::InvalidRange); }
        if !result.is_complete() { incomplete += 1; }
        // The engine reserves a bounded page even for a no-match input. Retain
        // only populated rows across files, rather than one full page per file.
        // Both vectors are covered by the current file's scratch reservation.
        let mut rows = Vec::new();
        rows.try_reserve_exact(result.matches.len()).map_err(|_| AppError::Admission)?;
        if rows.capacity() > result.matches.len() { return Err(AppError::Admission); }
        rows.extend_from_slice(&result.matches);
        result.matches = rows;
        let digest = if result.matches.is_empty() { None } else { Some(digest(capture.bytes(), canceled)?) };
        results.push(WorkspaceResult { file, result, preceding_matches, digest });
    }
    catalog.validate_active()?;
    let complete = catalog.discovery_complete() && unavailable == 0 && incomplete == 0;
    let truncated = matches_seen > stored as u64;
    if args.json {
        workspace::common(out, "search", &catalog, &root)?;
        matching_fields(out, expression, args.count_all, "whole-captured-member")?;
        out.literal(",\"strategy\":\"exact-captured-regex-scan\",\"index_skipped_files\":\"0\",\"workspace_complete\":")?;
        out.boolean(complete)?;
        out.literal(",\"match_count_complete\":")?; out.boolean(complete)?;
        out.literal(",\"truncated\":")?; out.boolean(truncated)?;
        out.literal(",\"matches_seen\":")?; out.integer(matches_seen)?;
        out.literal(",\"stored_hits\":")?; out.integer(stored as u64)?;
        window(out, true, args.skip_matches, matches_seen, stored)?;
        out.literal(",\"scanned_input_bytes\":")?; out.integer(scanned_bytes)?;
        out.literal(",\"max_scan_bytes\":")?; out.integer(args.max_scan_bytes)?;
        out.literal(",\"transitions\":")?; out.integer(transitions)?;
        out.literal(",\"max_transitions\":")?; out.integer(DEFAULT_REGEX_TRANSITIONS)?;
        out.literal(",\"payload_bytes_read\":")?; out.integer(io.bytes)?;
        out.literal(",\"read_calls\":")?; out.integer(io.calls)?;
        out.literal(",\"captured_bytes\":")?; out.integer(captures.captured_bytes() as u64)?;
        out.literal(",\"examined_files\":")?; out.integer(results.len() as u64)?;
        out.literal(",\"hits\":[")?;
        let mut first = true;
        for file in &results {
            let capture = captures.capture(file.file).ok_or(AppError::InvalidRange)?;
            for hit in &file.result.matches {
                if canceled() { return Err(AppError::Canceled); }
                if !first { out.literal(",")?; } first = false;
                file_record(out, &catalog, file.file)?;
                out.literal(",\"revision\":")?; out.integer(capture.request().revision().get())?;
                out.literal(",\"occurrence_id\":")?; out.integer(hit.occurrence_id)?;
                out.literal(",\"scope_occurrence_id\":")?;
                out.integer(file.preceding_matches.checked_add(hit.occurrence_id).ok_or(AppError::InvalidRange)?)?;
                out.literal(",\"capture_sha256\":")?;
                out.quoted(&file.digest.ok_or(AppError::InvalidRange)?.to_hex())?;
                out.literal(",\"capture_byte_length\":")?; out.integer(capture.bytes().len() as u64)?;
                out.literal(",\"original_range\":")?; out.range(hit.original_byte_range)?;
                out.literal(",\"decoded_utf8_range\":")?; decoded_range(out, hit)?;
                out.literal("}")?;
            }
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
        for file in &results {
            if canceled() { return Err(AppError::Canceled); }
            if file.result.is_complete() { continue; }
            if !first { out.literal(",")?; } first = false;
            file_record(out, &catalog, file.file)?;
            out.literal(",\"coverage\":")?; out.quoted(coverage_name(file.result.coverage))?;
            out.literal(",\"scanned_input_bytes\":")?; out.integer(file.result.scanned_bytes)?;
            out.literal(",\"transitions\":")?; out.integer(file.result.transitions)?;
            out.literal("}")?;
        }
        out.literal("]}\n")?;
    } else {
        workspace::rule_output::human(out, &catalog)?;
        out.literal(if complete { "Complete captured-workspace regex search\n" } else { "PARTIAL captured-workspace regex search\n" })?;
        out.literal("Case-sensitive, leftmost-longest nonoverlapping matches; ^ and $ anchor each complete captured member.\n")?;
        human_count(out, matches_seen, stored, complete)?;
        for file in &results {
            for hit in &file.result.matches {
                if canceled() { return Err(AppError::Canceled); }
                out.path(&catalog.entry(file.file).ok_or(AppError::InvalidRange)?.path().raw().to_path_buf())?;
                out.literal(" ")?; human_range(out, hit.original_byte_range)?;
            }
        }
        out.literal("Unavailable captures: ")?; out.literal(&unavailable.to_string())?;
        out.literal("; incomplete regex scans: ")?; out.literal(&incomplete.to_string())?; out.literal("\n")?;
        window(out, false, args.skip_matches, matches_seen, stored)?;
        if truncated { out.literal("The retained window omits occurrences included in the count.\n")?; }
    }
    catalog.validate_active()?;
    Ok(exit(complete, truncated, matches_seen))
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
