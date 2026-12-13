#![forbid(unsafe_code)]

//! CLI composition for continuous whole-file scans. No full-source capture,
//! persistent index or spool file. The byte/call/result/regex-work budgets are
//! GLOBAL for a workspace, including work spent before a source failure.

pub(crate) mod ndjson;
pub(crate) mod progressive;

use std::{fs::File, path::Path};
use fcb::source::path::{NormalizedPath, RawPath};
use fcb::ByteLength;
use fcb::search::{CaptureRequest, DetectedEncoding, ExtentConsistency, FileSearch, FileSearchReport,
    ParsedQuery, ReferenceScanOracle, ResourceBudget, StreamContextOptions, StreamReadError, StreamReadOptions, StreamReadState, StreamReadStats, StreamReadStep,
    StreamingMode, StreamingNeedle};
use fcb::search::workspace::WorkspaceCatalog;
use crate::{AppError, SCHEMA, EXIT_OK, EXIT_NO_MATCH, EXIT_PARTIAL, allocation, owner, generation, revision, file_id};
use crate::args::{Arguments, Needle};
use crate::output::Output;
use crate::{input, stream_context, workspace};

// A second explicit bound even when a user admits a very large source size.
const MAX_READ_CALLS: u64 = 16 * 1024 * 1024;

fn needle(args: &Arguments, budget: &ResourceBudget) -> Result<StreamingNeedle, AppError> {
    match args.needle.as_ref() {
        Some(Needle::Text(text)) => Ok(StreamingNeedle::text_matching(owner(), text, !args.ignore_case, budget, allocation(40))?),
        Some(Needle::Raw(bytes)) => Ok(StreamingNeedle::raw(owner(), bytes, budget, allocation(40))?),
        Some(Needle::Identifier(name)) => Ok(StreamingNeedle::identifier_matching(owner(), name, !args.ignore_case, budget, allocation(40))?),
        Some(Needle::Query(query)) => Ok(StreamingNeedle::expression(owner(), query, !args.ignore_case, budget, allocation(40))?),
        Some(Needle::Regex(pattern)) => StreamingNeedle::regex_with_limit(owner(), pattern, args.max_regex_work,
            budget, allocation(40)).map_err(|error| match error {
                StreamReadError::Regex(error) => AppError::Regex(error),
                error => AppError::Stream(error),
            }),
        _ => Err(AppError::InvalidRange),
    }
}
fn expression(args: &Arguments) -> Option<&ParsedQuery> {
    match args.needle.as_ref() { Some(Needle::Query(query)) => Some(query), _ => None }
}
fn matches_metadata(args: &Arguments, path: &RawPath) -> bool {
    let Some(query) = expression(args) else { return true; };
    let test = |key: &str| ReferenceScanOracle::matches_path_filters(key, &query.path_filters)
        && ReferenceScanOracle::matches_lang_filters(key, &query.lang_filters);
    match std::str::from_utf8(path.as_bytes()) {
        Ok(key) => test(key),
        Err(_) => test(&path.display_escaped().to_string()),
    }
}
fn expression_fields(args: &Arguments, path_domain: &str, out: &mut Output) -> Result<(), AppError> {
    if let Some(query) = expression(args) {
        out.literal(",\"expression\":")?; out.quoted(&query.raw_query)?;
        out.literal(",\"predicate_scope\":\"same-observed-stream\",\"path_filter_domain\":")?;
        out.quoted(path_domain)?;
    }
    Ok(())
}
fn expression_human(args: &Arguments, out: &mut Output) -> Result<(), AppError> {
    if let Some(query) = expression(args) {
        out.literal("Expression: ")?; out.human_text(&query.raw_query)?; out.literal("\n")?;
        out.literal("Content predicates are qualified together at the end of each observed file.\n")?;
    }
    Ok(())
}
fn regex_fields(pattern: &str, out: &mut Output) -> Result<(), AppError> {
    out.literal(",\"regex_pattern\":")?; out.quoted(pattern)?;
    out.literal(",\"regex_syntax\":\"fcb-bounded-regex/1\",\"match_semantics\":\"leftmost-longest-nonoverlapping\",\"anchor_scope\":\"observed-stream\"")?;
    Ok(())
}
fn options(args: &Arguments, bytes: u64, calls: u64, matches: usize) -> StreamReadOptions {
    StreamReadOptions { generation: generation(), max_matches: matches, max_bytes: bytes, max_read_calls: calls,
        encoding: args.encoding.stream_override() }
}
#[allow(clippy::too_many_arguments)]
fn scan<'needle>(file: File, request: CaptureRequest, needle: &'needle StreamingNeedle,
    options: StreamReadOptions, skip_matches: u64, count_all: bool, regex_work: u64,
    budget: &ResourceBudget, canceled: &mut impl FnMut() -> bool)
    -> Result<FileSearchReport<'needle>, AppError> {
    scan_with_progress(file, request, needle, options, skip_matches, count_all, regex_work, budget, canceled, |_, _, _| Ok(()))
}

/// The ordinary response and explicit NDJSON driver share one scanner. The
/// observer receives only bounded work counters; candidate expression hits
/// cannot escape before finish establishes same-observation qualification.
#[allow(clippy::too_many_arguments)]
fn scan_with_progress<'needle, C: FnMut() -> bool, E: From<AppError>>(
    file: File, request: CaptureRequest, needle: &'needle StreamingNeedle,
    options: StreamReadOptions, skip_matches: u64, count_all: bool, regex_work: u64,
    budget: &ResourceBudget, canceled: &mut C,
    mut progress: impl FnMut(StreamReadStats, Option<u64>, &mut C) -> Result<(), E>)
    -> Result<FileSearchReport<'needle>, E> {
    let mut scan = FileSearch::new_page(file, request, needle, options, skip_matches,
        count_all, budget, allocation(41)).map_err(AppError::from)?;
    if needle.mode() == StreamingMode::Regex {
        scan = scan.with_regex_transition_limit(regex_work).map_err(AppError::from)?;
    }
    scan = scan.with_pooled_context(StreamContextOptions { before_bytes: stream_context::BEFORE_BYTES,
            after_bytes: stream_context::AFTER_BYTES }, budget, allocation(43)).map_err(AppError::from)?;
    while scan.state() == StreamReadState::Pending {
        // Read/decoder failures are retained terminal report states. No retry
        // restarts at byte zero and silently double-counts a partial observation.
        let _ = scan.step(StreamReadStep::default(), generation(), &mut *canceled);
        progress(scan.stats(), scan.regex_transitions(), canceled)?;
    }
    if canceled() || scan.state() == StreamReadState::Canceled { return Err(AppError::Canceled.into()); }
    Ok(scan.finish().map_err(AppError::from)?)
}

pub(crate) fn single(args: &Arguments, out: &mut Output, budget: &ResourceBudget,
    canceled: &mut impl FnMut() -> bool) -> Result<u8, AppError> {
    let pattern = needle(args, budget)?;
    // Admit the absolute native path plus its bounded escaped metadata key.
    let _paths = budget.try_reserve_managed(owner(), allocation(42), ByteLength::new(128 * 1024))
        .map_err(|_| AppError::Admission)?;
    if canceled() { return Err(AppError::Canceled); }
    let path = input::absolute(args.file.as_deref().ok_or(AppError::InvalidRange)?)?;
    if !matches_metadata(args, &RawPath::from_path(&path)) {
        return excluded_single(args, &path, out);
    }
    if canceled() { return Err(AppError::Canceled); }
    let (file, _) = input::open_regular(&path)?;
    let request = CaptureRequest::new(file_id(), revision()).map_err(|_| AppError::InvalidRange)?;
    let report = scan(file, request, &pattern, options(args, args.max_scan_bytes, MAX_READ_CALLS, args.limit),
        args.skip_matches, args.count_all, args.max_regex_work, budget, canceled)?;
    if args.json {
        out.literal("{\"schema\":")?; out.quoted(SCHEMA)?;
        out.literal(",\"status\":\"ok\",\"command\":\"search\",\"scope\":\"named-file\",\"identity_scope\":\"response-local\",\"path\":")?;
        out.path(&path)?;
        out.literal(",\"strategy\":\"streaming-whole-file\",\"max_scan_bytes\":")?; out.integer(args.max_scan_bytes)?;
        out.literal(",\"max_read_calls\":")?; out.integer(MAX_READ_CALLS)?;
        expression_fields(args, "absolute-named-path-utf8-or-escaped-search-key", out)?;
        if expression(args).is_some() {
            out.literal(",\"scope_files\":\"1\",\"metadata_excluded_files\":\"0\"")?;
        }
        fields(&report, out, budget, canceled)?;
        out.literal("}\n")?;
    } else {
        out.literal("Continuous observed-file search: ")?; out.path(&path)?; out.literal("\n")?;
        expression_human(args, out)?;
        human(&report, out, budget, canceled)?;
    }
    Ok(exit(&report))
}

/// A metadata predicate can exclude an explicitly named path without opening
/// it. Query absence is established, but there is no invented source observation.
fn excluded_single(args: &Arguments, path: &Path, out: &mut Output) -> Result<u8, AppError> {
    if args.json {
        out.literal("{\"schema\":")?; out.quoted(SCHEMA)?;
        out.literal(",\"status\":\"ok\",\"command\":\"search\",\"scope\":\"named-file\",\"identity_scope\":\"response-local\",\"path\":")?;
        out.path(path)?;
        out.literal(",\"strategy\":\"streaming-whole-file\",\"max_scan_bytes\":")?;
        out.integer(args.max_scan_bytes)?;
        out.literal(",\"max_read_calls\":")?; out.integer(MAX_READ_CALLS)?;
        matching_fields(if args.ignore_case { StreamingMode::LowercaseText } else { StreamingMode::ExactText }, true, out)?;
        expression_fields(args, "absolute-named-path-utf8-or-escaped-search-key", out)?;
        out.literal(",\"scope_files\":\"0\",\"metadata_excluded_files\":\"1\",\"state\":\"metadata-excluded\",\"query_complete\":true,\"expression_qualified\":null,\"input_complete\":false,\"whole_file_complete\":false")?;
        out.literal(",\"count_all_matches\":")?; out.boolean(args.count_all)?;
        out.literal(",\"match_count_complete\":true,\"truncated\":false,\"file_id\":null,\"revision\":null,\"query_generation\":")?;
        out.integer(generation().get())?;
        out.literal(",\"encoding\":null,\"observed_length\":null,\"final_length\":null,\"payload_bytes_read\":\"0\",\"scanned_input_bytes\":\"0\",\"read_calls\":\"0\",\"peak_input_buffer_bytes\":\"0\",\"matches_seen\":\"0\",\"stored_hits\":\"0\",\"retained_witness_bytes\":\"0\",\"unsupported_at\":null,\"error_code\":null,\"consistency\":null,\"retention\":\"literal-witnesses-only\",\"literal_text\":null,\"literal_original_hex\":null,\"hits\":[]")?;
        window_fields(args.skip_matches, 0, 0, true, out)?;
        out.literal("}\n")?;
    } else {
        out.literal("Excluded by expression path/language filters: ")?; out.path(path)?;
        out.literal("\nSource payload bytes read: 0; matches: 0\n")?;
    }
    Ok(EXIT_NO_MATCH)
}

pub(crate) fn workspace(args: &Arguments, catalog: &WorkspaceCatalog, root: &Path,
    out: &mut Output, budget: &ResourceBudget, canceled: &mut impl FnMut() -> bool) -> Result<u8, AppError> {
    let pattern = needle(args, budget)?;
    let _paths = budget.try_reserve_managed(owner(), allocation(42), ByteLength::new(128 * 1024))
        .map_err(|_| AppError::Admission)?;
    // Freeze selected metadata membership before source I/O. Unknown discovery
    // still prevents a complete workspace claim, even if every known row filters out.
    let mut scope_files = 0usize;
    for entry in catalog.entries() {
        if canceled() { return Err(AppError::Canceled); }
        if matches_metadata(args, entry.path().raw()) { scope_files += 1; }
    }
    catalog.validate_active()?;
    let metadata_excluded = catalog.entries().len() - scope_files;
    let (mut bytes, mut calls, mut stored, mut seen, mut examined, mut failed) = (0u64, 0u64, 0usize, 0u64, 0usize, 0usize);
    let mut matching_files = 0usize;
    let mut regex_work = 0u64;
    let mut complete = catalog.discovery_complete();
    let mut truncated = false;
    let mut stopped = None;
    if args.json {
        workspace::common(out, "search", catalog, root)?;
        out.literal(",\"strategy\":\"streaming-whole-file\",\"capture_limits_applied\":false,\"max_scan_bytes\":")?;
        out.integer(args.max_scan_bytes)?;
        out.literal(",\"max_read_calls\":")?; out.integer(MAX_READ_CALLS)?;
        out.literal(",\"count_all_matches\":")?; out.boolean(args.count_all)?;
        matching_fields(pattern.mode(), expression(args).is_some(), out)?;
        if let Some(Needle::Regex(pattern)) = args.needle.as_ref() {
            regex_fields(pattern, out)?;
            out.literal(",\"max_regex_work\":")?; out.integer(args.max_regex_work)?;
        }
        expression_fields(args, "root-relative-utf8-or-escaped-search-key", out)?;
        out.literal(",\"scope_files\":")?; out.integer(scope_files as u64)?;
        out.literal(",\"metadata_excluded_files\":")?; out.integer(metadata_excluded as u64)?;
        out.literal(",\"files\":[")?;
    } else {
        out.literal("Streaming workspace search; exact match witnesses and bounded same-scan context are retained\n")?;
        expression_human(args, out)?;
    }
    for (ordinal, entry) in catalog.entries().iter().enumerate() {
        if canceled() { return Err(AppError::Canceled); }
        catalog.validate_active()?;
        if !matches_metadata(args, entry.path().raw()) { continue; }
        let file_id = catalog.file_id(ordinal).ok_or(AppError::InvalidRange)?;
        let request = CaptureRequest::new(file_id,
            fcb::SourceRevision::new(owner(), ordinal as u64 + 1).map_err(|_| AppError::InvalidRange)?)
            .map_err(|_| AppError::InvalidRange)?;
        let opened = open_workspace_source(root, entry.path());
        let result = match opened {
            Ok(file) => {
                let mut stop = || canceled() || catalog.validate_active().is_err();
                scan(file, request, &pattern, options(args, args.max_scan_bytes.saturating_sub(bytes),
                    MAX_READ_CALLS.saturating_sub(calls), args.limit.saturating_sub(stored)),
                    args.skip_matches.saturating_sub(seen), args.count_all,
                    args.max_regex_work.saturating_sub(regex_work), budget, &mut stop)
            }
            Err(error) => Err(error),
        };
        catalog.validate_active()?;
        if canceled() { return Err(AppError::Canceled); }
        if args.json {
            if examined != 0 { out.literal(",")?; }
            out.literal("{\"path\":")?; out.path(&entry.path().raw().to_path_buf())?;
        } else { out.path(&entry.path().raw().to_path_buf())?; out.literal("\n")?; }
        examined += 1;
        match result {
            Ok(report) => {
                let search = report.search();
                bytes += search.stats().bytes_read; calls += search.stats().read_calls;
                regex_work = regex_work.checked_add(search.regex_transitions().unwrap_or(0)).ok_or(AppError::InvalidRange)?;
                stored += search.hits().len(); seen += search.matches_seen();
                if search.matches_seen() > 0 { matching_files += 1; }
                truncated |= search.hits_truncated();
                complete &= report.is_complete();
                if !report.is_complete() { failed += 1; }
                if args.json { fields(&report, out, budget, canceled)?; } else { human(&report, out, budget, canceled)?; }
                match search.state() {
                    StreamReadState::Truncated => { truncated = true; stopped = Some("match-limit"); }
                    StreamReadState::ByteLimit => stopped = Some("byte-limit"),
                    StreamReadState::CallLimit => stopped = Some("read-call-limit"),
                    StreamReadState::WorkLimit => stopped = Some("work-limit"),
                    _ => {},
                }
            }
            Err(error) => {
                if error.is_canceled() { return Err(error); }
                complete = false; failed += 1;
                if args.json {
                    out.literal(",\"file_id\":")?; out.integer(file_id.get())?;
                    out.literal(",\"state\":\"unavailable\",\"whole_file_complete\":false,\"error_code\":")?;
                    out.quoted(&error.code())?; out.literal(",\"hits\":[]")?;
                } else { out.literal("Unavailable: ")?; out.literal(&error.code())?; out.literal("\n")?; }
            }
        }
        if args.json { out.literal("}")?; }
        if stopped.is_some() { break; }
    }
    complete &= examined == scope_files;
    catalog.validate_active()?;
    if args.json {
        out.literal("]")?;
        workspace::coverage(out, catalog, complete)?;
        out.literal(",\"match_count_complete\":")?; out.boolean(complete)?;
        out.literal(",\"truncated\":")?; out.boolean(truncated)?;
        out.literal(",\"files_examined\":")?; out.integer(examined as u64)?;
        out.literal(",\"unexamined_files\":")?; out.integer((scope_files - examined) as u64)?;
        out.literal(",\"incomplete_files\":")?; out.integer(failed as u64)?;
        out.literal(",\"payload_bytes_read\":")?; out.integer(bytes)?;
        out.literal(",\"read_calls\":")?; out.integer(calls)?;
        out.literal(",\"matches_seen\":")?; out.integer(seen)?;
        out.literal(",\"stored_hits\":")?; out.integer(stored as u64)?;
        out.literal(",\"matching_files\":")?; out.integer(matching_files as u64)?;
        if matches!(args.needle.as_ref(), Some(Needle::Regex(_))) {
            out.literal(",\"regex_transitions\":")?; out.integer(regex_work)?;
        }
        window_fields(args.skip_matches, seen, stored, true, out)?;
        out.literal(",\"stop_reason\":")?;
        if let Some(reason) = stopped { out.quoted(reason)?; } else { out.literal("null")?; }
        out.literal("}\n")?;
    } else {
        workspace::human_completion(out, catalog, complete,
            "Complete observed-workspace scan\n", "PARTIAL observed-workspace scan\n")?;
        out.literal("Files examined: ")?; out.literal(&examined.to_string())?;
        out.literal("; source bytes read: ")?; out.literal(&bytes.to_string())?;
        out.literal(if complete { "; total matches: " } else { "; matches seen: " })?;
        out.literal(&seen.to_string())?;
        out.literal("; skipped preceding matches: ")?; out.literal(&args.skip_matches.min(seen).to_string())?;
        out.literal("; retained hits: ")?; out.literal(&stored.to_string())?;
        if truncated { out.literal(" (additional matches omitted)")?; }
        if matches!(args.needle.as_ref(), Some(Needle::Regex(_))) {
            out.literal("; regex transitions: ")?; out.literal(&regex_work.to_string())?;
            out.literal("/")?; out.literal(&args.max_regex_work.to_string())?;
        }
        out.literal("\n")?;
    }
    Ok(if !complete || truncated { EXIT_PARTIAL } else if seen == 0 { EXIT_NO_MATCH } else { EXIT_OK })
}

fn open_workspace_source(root: &Path, relative: &NormalizedPath) -> Result<File, AppError> {
    input::open_scoped_regular(root, relative).map(|(file, _)| file).map_err(|error| {
        if workspace::checked_source_path(root, relative).is_err() { AppError::SourceChanged } else { error }
    })
}
fn exit(report: &FileSearchReport<'_>) -> u8 {
    if !report.is_complete() || report.search().hits_truncated() { EXIT_PARTIAL }
    else if report.search().matches_seen() == 0 { EXIT_NO_MATCH } else { EXIT_OK }
}
fn matching_fields(mode: StreamingMode, is_expression: bool, out: &mut Output) -> Result<(), AppError> {
    out.literal(",\"mode\":")?;
    out.quoted(if is_expression { "decoded-text-expression" } else { match mode {
        StreamingMode::OriginalBytes => "original-bytes",
        StreamingMode::ExactText => "exact-decoded-text",
        StreamingMode::LowercaseText => "unicode-lowercase-text",
        StreamingMode::Identifier | StreamingMode::LowercaseIdentifier => "whole-token-occurrences",
        StreamingMode::Regex => "decoded-text-regex",
    } })?;
    out.literal(",\"case_sensitive\":")?;
    if mode == StreamingMode::OriginalBytes { out.literal("null")?; }
    else { out.boolean(!matches!(mode, StreamingMode::LowercaseText | StreamingMode::LowercaseIdentifier))?; }
    out.literal(",\"normalization\":")?;
    if mode == StreamingMode::OriginalBytes { out.literal("null")?; }
    else { out.quoted("exact")?; }
    if matches!(mode, StreamingMode::Identifier | StreamingMode::LowercaseIdentifier) {
        out.literal(",\"evidence_level\":\"whole-token-text-candidate\",\"includes_comments_and_literals\":true,\"compiler_resolved\":false,\"semantic_complete\":false")?;
    }
    Ok(())
}
/// Offsets count observed matches in this result's scope, not source bytes.
/// A continuation is offered only after retaining at least one row: count-only
/// and existence-probe requests cannot advance by a zero-size result window.
/// A stream summary also withholds continuation if a retained file record was
/// not delivered, so resuming cannot silently skip unseen rows.
fn window_fields(skip_matches: u64, seen: u64, stored: usize, allow_continuation: bool,
    out: &mut Output) -> Result<(), AppError> {
    let skipped = skip_matches.min(seen);
    let more = seen.saturating_sub(skipped) > stored as u64;
    out.literal(",\"page_start_after\":")?; out.integer(skip_matches)?;
    out.literal(",\"skipped_matches\":")?; out.integer(skipped)?;
    out.literal(",\"has_more_matches\":")?; out.boolean(more)?;
    out.literal(",\"next_match_offset\":")?;
    if more && stored != 0 && allow_continuation { out.integer(skipped + stored as u64)?; }
    else { out.literal("null")?; }
    Ok(())
}

fn fields(report: &FileSearchReport<'_>, out: &mut Output, budget: &ResourceBudget,
    canceled: &mut impl FnMut() -> bool) -> Result<(), AppError> {
    let search = report.search();
    out.literal(",\"file_id\":")?; out.integer(search.request().file().get())?;
    out.literal(",\"revision\":")?; out.integer(search.request().revision().get())?;
    out.literal(",\"query_generation\":")?; out.integer(search.generation().get())?;
    matching_fields(search.mode(), search.is_expression(), out)?;
    if let Some(pattern) = search.regex_pattern() {
        regex_fields(pattern, out)?;
        out.literal(",\"regex_transitions\":")?; out.integer(search.regex_transitions().ok_or(AppError::InvalidRange)?)?;
        out.literal(",\"max_regex_work\":")?; out.integer(search.regex_transition_limit().ok_or(AppError::InvalidRange)?)?;
    }
    if search.is_expression() {
        out.literal(",\"expression_qualified\":")?;
        if let Some(qualified) = search.expression_qualified() { out.boolean(qualified)?; }
        else { out.literal("null")?; }
        out.literal(",\"query_complete\":")?; out.boolean(report.is_complete())?;
    }
    out.literal(",\"encoding\":")?;
    out.quoted(match search.encoding() { Some(DetectedEncoding::Utf16Le) => "utf16le",
        Some(DetectedEncoding::Utf16Be) => "utf16be", Some(DetectedEncoding::Utf8 { .. }) => "utf8", _ => "not-selected" })?;
    out.literal(",\"state\":")?; out.quoted(search.state().code())?;
    out.literal(",\"input_complete\":")?; out.boolean(search.input_complete())?;
    out.literal(",\"whole_file_complete\":")?; out.boolean(report.is_complete())?;
    out.literal(",\"count_all_matches\":")?; out.boolean(search.count_all_matches())?;
    out.literal(",\"match_count_complete\":")?; out.boolean(report.is_complete())?;
    out.literal(",\"truncated\":")?; out.boolean(search.hits_truncated())?;
    out.literal(",\"observed_length\":")?; out.integer(search.observed_length().get())?;
    out.literal(",\"final_length\":")?;
    if let Some(length) = report.final_length() { out.integer(length.get())?; } else { out.literal("null")?; }
    out.literal(",\"payload_bytes_read\":")?; out.integer(search.stats().bytes_read)?;
    out.literal(",\"scanned_input_bytes\":")?; out.integer(search.stats().scanned_bytes)?;
    out.literal(",\"read_calls\":")?; out.integer(search.stats().read_calls)?;
    out.literal(",\"peak_input_buffer_bytes\":")?; out.integer(search.stats().peak_buffer_bytes as u64)?;
    out.literal(",\"matches_seen\":")?; out.integer(search.matches_seen())?;
    out.literal(",\"stored_hits\":")?; out.integer(search.hits().len() as u64)?;
    window_fields(search.page_start_after(), search.matches_seen(), search.hits().len(), true, out)?;
    out.literal(",\"retained_witness_bytes\":")?; out.integer(search.retained_witness_bytes() as u64)?;
    out.literal(",\"retained_context_bytes\":")?; out.integer(search.retained_context_bytes() as u64)?;
    out.literal(",\"context_before_bytes\":")?; out.integer(stream_context::BEFORE_BYTES as u64)?;
    out.literal(",\"context_after_bytes\":")?; out.integer(stream_context::AFTER_BYTES as u64)?;
    out.literal(",\"unsupported_at\":")?;
    if let Some(offset) = search.unsupported_at() { out.integer(offset.get())?; } else { out.literal("null")?; }
    out.literal(",\"error_code\":")?;
    if let StreamReadState::Failed(error) = search.state() { out.quoted(&error.to_string())?; } else { out.literal("null")?; }
    out.literal(",\"consistency\":")?;
    out.quoted(match report.consistency() { ExtentConsistency::UnchangedMetadata => "unchanged-metadata-not-atomic",
        ExtentConsistency::ChangedDuringRead => "changed-during-read", ExtentConsistency::ShortRead => "short-read",
        _ => "metadata-unavailable" })?;
    out.literal(",\"retention\":")?;
    out.quoted(if search.mode() == StreamingMode::Regex { "match-witnesses-with-context" } else { "literal-witnesses-with-context" })?;
    out.literal(",\"literal_text\":")?;
    if let Some(text) = search.text_literal() { out.quoted(text)?; } else { out.literal("null")?; }
    out.literal(",\"literal_original_hex\":")?;
    if search.hits().is_empty() || matches!(search.mode(), StreamingMode::LowercaseText | StreamingMode::LowercaseIdentifier | StreamingMode::Regex) {
        out.literal("null")?;
    } else { out.hex(search.witness_bytes(0)?)?; }
    out.literal(",\"hits\":[")?;
    for (index, hit) in search.hits().iter().enumerate() {
        if canceled() { return Err(AppError::Canceled); }
        if index > 0 { out.literal(",")?; }
        out.literal("{\"occurrence_id\":")?; out.integer(hit.occurrence_id())?;
        out.literal(",\"original_range\":")?; out.range(hit.original_range())?;
        out.literal(",\"decoded_range\":null")?;
        if matches!(search.mode(), StreamingMode::LowercaseText | StreamingMode::LowercaseIdentifier | StreamingMode::Regex) {
            out.literal(",\"matched_text\":")?; out.quoted(search.matched_text(index)?)?;
            out.literal(",\"original_hex\":")?; out.hex(search.witness_bytes(index)?)?;
        }
        stream_context::encode(out, retained_context(report, index)?, budget,
            [allocation(44), allocation(45)], canceled)?;
        out.literal("}")?;
    }
    out.literal("]")?;
    Ok(())
}
fn human(report: &FileSearchReport<'_>, out: &mut Output, budget: &ResourceBudget,
    canceled: &mut impl FnMut() -> bool) -> Result<(), AppError> {
    let search = report.search();
    out.literal("  Matching: ")?;
    out.literal(match search.mode() {
        StreamingMode::OriginalBytes => "original bytes",
        StreamingMode::ExactText => "exact case-sensitive text",
        StreamingMode::LowercaseText => "Unicode lowercase text; exact normalization",
        StreamingMode::Identifier => "exact whole-token occurrences, including comments and strings; not compiler references",
        StreamingMode::LowercaseIdentifier => "Unicode lowercase whole-token occurrences, including comments and strings; not compiler references",
        StreamingMode::Regex => "finite-width case-sensitive regex; leftmost-longest nonoverlapping matches",
    })?;
    out.literal("\n")?;
    if let Some(pattern) = search.regex_pattern() {
        out.literal("  Pattern: ")?; out.human_text(pattern)?;
        out.literal("; transitions ")?; out.literal(&search.regex_transitions().ok_or(AppError::InvalidRange)?.to_string())?;
        out.literal("/")?; out.literal(&search.regex_transition_limit().ok_or(AppError::InvalidRange)?.to_string())?;
        out.literal("\n")?;
    }
    if search.is_expression() {
        out.literal("  Expression: ")?;
        out.literal(match search.expression_qualified() {
            Some(true) => "content predicates satisfied\n",
            Some(false) => "file excluded by content predicates\n",
            None => "qualification incomplete; candidate matches withheld\n",
        })?;
    }
    for (index, hit) in search.hits().iter().enumerate() {
        out.literal("  bytes ")?; out.literal(&hit.original_range().start().get().to_string())?;
        out.literal("..")?; out.literal(&hit.original_range().end().get().to_string())?; out.literal("\n")?;
        stream_context::human(out, retained_context(report, index)?, budget,
            [allocation(44), allocation(45)], canceled)?;
    }
    out.literal(if report.is_complete() { "  Complete observed sequence; " } else { "  PARTIAL: " })?;
    out.literal(search.state().code())?;
    out.literal(if report.is_complete() { "; total matches " } else { "; matches seen " })?;
    out.literal(&search.matches_seen().to_string())?;
    out.literal("; skipped preceding matches ")?; out.literal(&search.skipped_matches().to_string())?;
    out.literal("; retained hits ")?; out.literal(&search.hits().len().to_string())?;
    if search.hits_truncated() { out.literal(" (additional matches omitted)")?; }
    out.literal("; bytes read ")?; out.literal(&search.stats().bytes_read.to_string())?; out.literal("\n")?;
    Ok(())
}
fn retained_context<'a>(report: &'a FileSearchReport<'_>, index: usize) -> Result<stream_context::Context<'a>, AppError> {
    let search = report.search();
    let context = search.context(index)?.ok_or(AppError::InvalidRange)?;
    Ok(stream_context::Context { request: search.request(), generation: search.generation(),
        observed_length: search.observed_length(), encoding: search.encoding(),
        requested: context.requested_range(), original: context.original_range(),
        matched: context.match_range(), bytes: context.bytes() })
}

