#![forbid(unsafe_code)]

//! Explicit CLI publication/reuse of a saved substring index. Reuses the source
//! snapshot's no-overwrite writer and effect-aware receipt contract. The index
//! digest must come from the prior trusted build receipt, never the input file.

mod refresh;
mod inverted;
mod paging;

use std::{ffi::OsString, fs, io::{self, Read, Seek, Write}, path::{Path, PathBuf}};
use fcb::ByteLength;
use fcb::search::{IndexLimits, RawPath, ResourceBudget};
use fcb::search::snapshot_scope::SnapshotScope;
use fcb::search::expression::{ExpressionPlan, ExpressionOptions, ExpressionQuery};
use fcb::search::paged_snapshot::{PagedQuery, PagedQueryOptions,
    IndexedNeedle, SnapshotDirectory, PagedSnapshotError};
use fcb::search::paged_snapshot::regex::{search_indexed, SavedRegexFilter};
use fcb::search::regex::{RegexOptions, RegexPattern, MAX_REGEX_PATTERN_BYTES, REGEX_PATTERN_WORKSPACE_BYTES};
use fcb::search::snapshot::Sha256Digest;
use fcb::search::snapshot_index::{SnapshotIndex, SnapshotIndexError, SavedIndexStats, MAX_POSTINGS_BYTES, MAX_INDEX_GRAMS};
use fcb_core::ResourceLease;
use crate::{allocation, file_id, generation, owner, revision, input};
use crate::output::{Output, MAX_RESPONSE_BYTES};
use super::{Failure, Effect, begin, failure_output, write_new, hex, decimal, catalog, matching,
    MAX_ARGUMENTS, MAX_ARGUMENT_BYTES, MAX_SINGLE_ARGUMENT, MANAGED_BYTES, expression, regex,
    EXIT_OK, EXIT_NO_MATCH, EXIT_ERROR, EXIT_PARTIAL, EXIT_CANCELED};

const HELP: &str = "fcb snapshot index build SNAPSHOT --output NEW_INDEX [--inverted | --paged] [--json]\n\
fcb snapshot index refresh NEW_SNAPSHOT --base OLD_SNAPSHOT --index OLD_INDEX\n\
    --index-digest TRUSTED_OLD_SHA256 [--base-paged] --output NEW_INDEX [--inverted | --paged] [--json]\n\
fcb snapshot index inspect SNAPSHOT --index INDEX --index-digest TRUSTED_SHA256 [--paged] [--json]\n\
fcb snapshot index search SNAPSHOT --index INDEX --index-digest TRUSTED_SHA256\n\
    (--text LITERAL | --raw-hex HEX | --query EXPRESSION | --regex PATTERN) [--paged] [--limit N] [--json]\n\
Search options: --ignore-case (text or expression), --count-all, --skip-matches N.\n\
Expression/Regex work: --max-scan-bytes N, default 256 MiB of original source bytes.\n\
Expressions support the ordinary snapshot search grammar and all three index layouts.\n\
Mandatory positive literals prefilter candidates; every predicate uses the same verified member.\n\
Regex supports the ordinary case-sensitive snapshot syntax and all three index layouts.\n\
The compiled necessary-literal Boolean plan filters only qualified negatives; all candidates and fallback members are exactly verified.\n\
Regex keeps the 1 MiB original/decoded member caps and complete-scope counts, including count-only --limit 0.\n\
Search scope: whole archive by default, or --directory PATH | --directory-hex HEX | --member NAME | --member-hex HEX.\n\
Match offsets consume verified matches, not index candidates; all index layouts share result order.\n\
Repeat the same archive digest, query and options with next_match_offset for later rows.\n\
Earlier omitted rows keep ordinary exits partial (3); --count-all keeps total-based exits.\n\
Zero retained rows never propose a nonprogressing continuation.\n\
Complete --count-all exits 0 for a positive total or 1 for zero, even when rows are capped.\n\
Incomplete saved coverage exits 3; ordinary capped searches also exit 3.\n\
--ignore-case uses Unicode scalar lowercase, not full case folding or canonical normalization.\n\
Compatible ASCII index rows prune case variants; Unicode, legacy and uncovered members retain direct verification.\n\
--count-all completes the saved scope, retaining at most --limit N hits; --limit 0 counts only.\n\
Build/refresh options: --max-grams N --max-file-bytes N --max-source-bytes N\n\
--inverted persists resident global postings for rarest-list intersection.\n\
--paged builds/opens FCBD verified pages with a four-page 64 KiB cache.\n\
Its index_digest pins the metadata envelope and page hashes, not the full file.\n\
Use --paged explicitly on build, inspect and search, or to publish a paged refresh.\n\
Refresh --base-paged reads a prior FCBD index under its separately retained manifest pin.\n\
Refresh input and output formats are independent; --base-paged does not imply --paged.\n\
--max-index-page-bytes N bounds prior posting-page verification (default 24 MiB; requires --base-paged).\n\
Without --paged, search and inspect accept FCBI/FCBO under the full-artifact pin.\n\
Optional target cold-open: --catalog FILE --catalog-digest TRUSTED_CATALOG_SHA256\n\
Refresh base cold-open: --base-catalog FILE --base-catalog-digest TRUSTED_SHA256\n\
Refresh copies only digest-identical complete segments; changed files rebuild or\n\
remain uncovered for direct scanning. It creates a NEW index, never overwrites.\n\
A trusted catalog avoids the archive body scan, NOT member digest verification.\n\
Unread body integrity remains unchecked. Digests must be retained separately\n\
from original trusted builds, never inferred from untrusted input files.\n\
Ordinary snapshot search needs no index or pin and remains the full-scan fallback.\n";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Action { Help, Build, Refresh, Inspect, Search }
struct Options {
    action: Action, archive: Option<PathBuf>, output: Option<PathBuf>, index: Option<PathBuf>,
    pin: Option<Sha256Digest>, text: Option<String>, raw: Option<Vec<u8>>, expression: Option<String>, regex: Option<String>, json: bool,
    limit: usize, build: IndexLimits, catalog: Option<PathBuf>, catalog_pin: Option<Sha256Digest>,
    base: Option<PathBuf>, base_catalog: Option<PathBuf>, base_catalog_pin: Option<Sha256Digest>,
    inverted: bool, paged: bool, base_paged: bool, max_index_page_bytes: u64,
    ignore_case: bool, count_all_matches: bool, skip_matches: u64,
    member: Option<Vec<u8>>, directory: Option<Vec<u8>>, max_scan_bytes: u64,
}
impl Options {
    fn search_scope(&self) -> SnapshotScope<'_> {
        if let Some(member) = &self.member { SnapshotScope::Member(member) }
        else if let Some(directory) = &self.directory { SnapshotScope::Directory(directory) }
        else { SnapshotScope::Archive }
    }
}
impl From<SnapshotIndexError> for Failure {
    fn from(error: SnapshotIndexError) -> Self {
        Self { code: error.to_string(), canceled: matches!(error, SnapshotIndexError::Canceled
            | SnapshotIndexError::Archive(PagedSnapshotError::Canceled)
            | SnapshotIndexError::Build(fcb::search::IndexError::Canceled)) }
    }
}
fn takes_value(arg: &str) -> bool {
    matches!(arg, "--output" | "--index" | "--index-digest" | "--text" | "--raw-hex" | "--limit"
        | "--max-grams" | "--max-file-bytes" | "--max-source-bytes" | "--catalog" | "--catalog-digest"
        | "--base" | "--base-catalog" | "--base-catalog-digest" | "--skip-matches"
        | "--directory" | "--directory-hex" | "--member" | "--member-hex" | "--query" | "--regex" | "--max-scan-bytes"
        | "--max-index-page-bytes")
}
fn wants_json(args: &[OsString]) -> bool {
    let mut i = 0;
    while i < args.len().min(MAX_ARGUMENTS + 1) {
        let arg = &args[i]; i += 1;
        if arg == "--" { break; }
        if arg == "--json" { return true; }
        if arg.to_str().is_some_and(takes_value) { i += 1; }
    }
    false
}
fn parse(args: &[OsString]) -> Result<Options, Failure> {
    if args.len() > MAX_ARGUMENTS { return Err(Failure::new("CLI_ARGUMENT_LIMIT")); }
    let mut total = 0usize;
    for arg in args {
        total = total.checked_add(arg.len()).ok_or_else(|| Failure::new("CLI_ARGUMENT_LIMIT"))?;
        if arg.len() > MAX_SINGLE_ARGUMENT || total > MAX_ARGUMENT_BYTES { return Err(Failure::new("CLI_ARGUMENT_LIMIT")); }
    }
    let action = match args.first().and_then(|arg| arg.to_str()) {
        None | Some("help" | "--help" | "-h") => Action::Help,
        Some("build") => Action::Build, Some("refresh") => Action::Refresh,
        Some("inspect") => Action::Inspect, Some("search") => Action::Search,
        _ => return Err(Failure::new("SAVED_INDEX_UNKNOWN_COMMAND")),
    };
    let mut out = Options { action, archive: None, output: None, index: None, pin: None, text: None,
        raw: None, expression: None, regex: None, json: false, limit: 100, build: IndexLimits::default(), catalog: None, catalog_pin: None,
        base: None, base_catalog: None, base_catalog_pin: None, inverted: false, paged: false,
        base_paged: false, max_index_page_bytes: MAX_POSTINGS_BYTES as u64,
        ignore_case: false, count_all_matches: false, skip_matches: 0, member: None, directory: None, max_scan_bytes: 256 * 1024 * 1024 };
    let mut seen = 0u32;
    let mut cursor = usize::from(!args.is_empty());
    let mut positional = false;
    while cursor < args.len() {
        let arg = &args[cursor]; cursor += 1;
        if !positional && arg == "--" { positional = true; continue; }
        let option = if positional { None } else { arg.to_str().filter(|text| text.starts_with('-')) };
        let Some(option) = option else {
            if arg.is_empty() || out.archive.is_some() { return Err(Failure::new("CLI_MULTIPLE_SOURCES")); }
            out.archive = Some(PathBuf::from(arg)); continue;
        };
        let bit = match option { "--json" => 1, "--output" => 2, "--index" => 4, "--index-digest" => 8,
            "--text" => 16, "--raw-hex" => 32, "--limit" => 64, "--max-grams" => 128,
            "--max-file-bytes" => 256, "--max-source-bytes" => 512,
            "--catalog" => 1024, "--catalog-digest" => 2048,
            "--base" => 4096, "--base-catalog" => 8192, "--base-catalog-digest" => 16384,
            "--inverted" => 32768, "--paged" => 65536, "--ignore-case" => 131072, "--count-all" => 262144, "--skip-matches" => 524288,
            "--directory" | "--directory-hex" => 1048576, "--member" | "--member-hex" => 2097152,
            "--query" => 4194304, "--max-scan-bytes" => 8388608,
            "--base-paged" => 16777216, "--max-index-page-bytes" => 33554432,
            "--regex" => 67108864,
            _ => return Err(Failure::new("CLI_UNKNOWN_OPTION")),
        };
        if seen & bit != 0 { return Err(Failure::new("CLI_DUPLICATE_OPTION")); }
        seen |= bit;
        if option == "--json" { out.json = true; continue; }
        if option == "--inverted" { out.inverted = true; continue; }
        if option == "--paged" { out.paged = true; continue; }
        if option == "--base-paged" { out.base_paged = true; continue; }
        if option == "--ignore-case" { out.ignore_case = true; continue; }
        if option == "--count-all" { out.count_all_matches = true; continue; }
        let value = args.get(cursor).ok_or_else(|| Failure::new("CLI_MISSING_VALUE"))?; cursor += 1;
        if value.is_empty() { return Err(Failure::new("CLI_MISSING_VALUE")); }
        match option {
            "--output" => { out.output = Some(PathBuf::from(value)); continue; }
            "--index" => { out.index = Some(PathBuf::from(value)); continue; }
            "--catalog" => { out.catalog = Some(PathBuf::from(value)); continue; }
            "--base" => { out.base = Some(PathBuf::from(value)); continue; }
            "--base-catalog" => { out.base_catalog = Some(PathBuf::from(value)); continue; }
            "--directory" => { out.directory = Some(RawPath::from_path(Path::new(value)).as_bytes().to_vec()); continue; }
            "--member" => { out.member = Some(RawPath::from_path(Path::new(value)).as_bytes().to_vec()); continue; }
            _ => {},
        }
        let text = value.to_str().ok_or_else(|| Failure::new("CLI_INVALID_VALUE"))?;
        if option == "--catalog-digest" { out.catalog_pin = Some(catalog::parse_pin(text)?); continue; }
        if option == "--base-catalog-digest" { out.base_catalog_pin = Some(catalog::parse_pin(text)?); continue; }
        if option == "--index-digest" {
            if text.len() != 64 { return Err(Failure::new("SAVED_INDEX_INVALID_PIN")); }
            out.pin = Some(Sha256Digest::new(hex(text, 32)?.try_into().map_err(|_| Failure::new("SAVED_INDEX_INVALID_PIN"))?));
            continue;
        }
        if option == "--regex" {
            if text.len() > MAX_REGEX_PATTERN_BYTES { return Err(Failure::new("REGEX_PATTERN_TOO_LONG")); }
            out.regex = Some(text.to_owned()); continue;
        }
        if option == "--text" || option == "--query" {
            if text.len() > 1024 { return Err(Failure::new("CLI_INVALID_NEEDLE")); }
            if option == "--query" { out.expression = Some(text.to_owned()); }
            else { out.text = Some(text.to_owned()); }
            continue;
        }
        if option == "--raw-hex" { out.raw = Some(hex(text, 1024)?); continue; }
        if option == "--directory-hex" { out.directory = Some(hex(text, 16_384)?); continue; }
        if option == "--member-hex" { out.member = Some(hex(text, 16_384)?); continue; }
        let number = decimal(text).map_err(|error| Failure::new(error.code()))?;
        match option {
            "--limit" if number <= 4096 => out.limit = number as usize,
            "--skip-matches" => out.skip_matches = number,
            "--max-scan-bytes" if number <= crate::args::MAX_SCAN_BYTES => out.max_scan_bytes = number,
            "--max-grams" if number <= MAX_INDEX_GRAMS as u64 => out.build.max_total_grams = number as usize,
            "--max-file-bytes" if number <= 256 * 1024 => out.build.max_source_bytes_per_file = number as usize,
            "--max-source-bytes" if number <= 64 * 1024 * 1024 => out.build.max_source_bytes_total = number,
            "--max-index-page-bytes" if number <= MAX_POSTINGS_BYTES as u64 => out.max_index_page_bytes = number,
            _ => return Err(Failure::new("CLI_ARGUMENT_LIMIT")),
        }
    }
    if out.catalog.is_some() != out.catalog_pin.is_some() || out.base_catalog.is_some() != out.base_catalog_pin.is_some() {
        return Err(Failure::new("CATALOG_PATH_AND_PIN_REQUIRED"));
    }
    let catalog_options = 1024 | 2048;
    let valid = match action {
        Action::Help => out.archive.is_none() && seen & !1 == 0,
        Action::Build => out.archive.is_some() && out.output.is_some() && seen & !(1 | 2 | 128 | 256 | 512 | catalog_options | 32768 | 65536) == 0,
        Action::Refresh => out.archive.is_some() && out.base.is_some() && out.output.is_some() && out.index.is_some() && out.pin.is_some()
            && (seen & 33554432 == 0 || out.base_paged)
            && seen & !(1 | 2 | 4 | 8 | 128 | 256 | 512 | catalog_options | 4096 | 8192 | 16384 | 32768 | 65536 | 16777216 | 33554432) == 0,
        Action::Inspect => out.archive.is_some() && out.index.is_some() && out.pin.is_some() && seen & !(1 | 4 | 8 | catalog_options | 65536) == 0,
        Action::Search => out.archive.is_some() && out.index.is_some() && out.pin.is_some()
            && usize::from(out.text.is_some()) + usize::from(out.raw.is_some()) + usize::from(out.expression.is_some())
                + usize::from(out.regex.is_some()) == 1
            && (!out.ignore_case || out.text.is_some() || out.expression.is_some())
            && (seen & 8388608 == 0 || out.expression.is_some() || out.regex.is_some())
            && !(out.member.is_some() && out.directory.is_some())
            && seen & !(1 | 4 | 8 | 16 | 32 | 64 | catalog_options | 65536 | 131072 | 262144 | 524288 | 1048576 | 2097152 | 4194304 | 8388608 | 67108864) == 0,
    };
    if !valid || (out.inverted && out.paged) { return Err(Failure::new("CLI_INCOMPATIBLE_OPTIONS")); }
    if action == Action::Search { out.search_scope().validate()?; }
    Ok(out)
}

pub(super) fn run(args: &[OsString], stdout: &mut impl Write, stderr: &mut impl Write,
    mut canceled: impl FnMut() -> bool) -> u8 {
    let json = wants_json(args);
    let budget = match crate::managed_budget(owner(), ByteLength::new(MANAGED_BYTES)) {
        Ok(budget) => budget, Err(_) => { let _ = stderr.write(b"SAVED_INDEX_RESOURCE_DENIED\n"); return EXIT_ERROR; }
    };
    let mut out = match Output::new(owner(), MAX_RESPONSE_BYTES, &budget, allocation(150)) {
        Ok(out) => out, Err(_) => { let _ = stderr.write(b"SAVED_INDEX_OUTPUT_DENIED\n"); return EXIT_ERROR; }
    };
    let mut effect = Effect::None;
    let result = parse(args).and_then(|options| execute(&options, &mut out, &budget, &mut effect, &mut canceled));
    let result = if result.is_ok() && effect == Effect::None && canceled() { Err(Failure::canceled()) } else { result };
    let exit = match result {
        Ok(exit) => exit,
        Err(error) => {
            out.clear();
            if failure_output(&mut out, json, &error, effect).is_err() {
                let _ = stderr.write(b"SAVED_INDEX_ERROR_ENCODING_FAILED\n"); return EXIT_ERROR;
            }
            if error.canceled { EXIT_CANCELED } else { EXIT_ERROR }
        }
    };
    let mut interrupted = false;
    let mut stop = || {
        let stop = effect == Effect::None && exit != EXIT_CANCELED && canceled();
        interrupted |= stop; stop
    };
    let result = if json || matches!(exit, EXIT_OK | EXIT_NO_MATCH | EXIT_PARTIAL) {
        out.deliver(stdout, 4096, &mut stop)
    } else { out.deliver(stderr, 4096, &mut stop) };
    if result.is_err() {
        let _ = writeln!(stderr, "SAVED_INDEX_RESPONSE_INCOMPLETE effect={}", effect.name());
        return if interrupted { EXIT_CANCELED } else { EXIT_ERROR };
    }
    exit
}
fn execute(options: &Options, out: &mut Output, budget: &ResourceBudget, effect: &mut Effect,
    canceled: &mut impl FnMut() -> bool) -> Result<u8, Failure> {
    if canceled() { return Err(Failure::canceled()); }
    if options.action == Action::Help {
        if options.json { begin(out, "snapshot-index-help")?; out.literal(",\"text\":")?; out.quoted(HELP)?; out.literal("}\n")?; }
        else { out.literal(HELP)?; }
        return Ok(EXIT_OK);
    }
    // Reject invalid syntax and admit all patterns before opening any source or index.
    let expression_plan = options.expression.as_deref().map(|raw|
        ExpressionPlan::parse_with_matching(owner(), raw, !options.ignore_case,
            budget, allocation(157), allocation(1000))).transpose()?;
    // Keep this reservation alive through both filter preparation and exact
    // source verification. Syntax errors take precedence over all input I/O.
    let regex_plan = options.regex.as_deref().map(|raw| -> Result<_, Failure> {
        let lease = budget.try_reserve_managed(owner(), allocation(170),
            ByteLength::new(REGEX_PATTERN_WORKSPACE_BYTES as u64))
            .map_err(|_| Failure::new("SNAPSHOT_RESOURCE_DENIED"))?;
        let pattern = RegexPattern::compile(raw).map_err(|error| Failure::new(error.code()))?;
        Ok((pattern, lease))
    }).transpose()?;
    let source = input::absolute(options.archive.as_deref().ok_or_else(|| Failure::new("CLI_MISSING_SOURCE"))?)?;
    // Refuse an existing output before paying source/index build work.
    let destination = options.output.as_ref().map(|path| input::absolute(path)).transpose()?;
    if let Some(path) = &destination {
        match fs::symlink_metadata(path) {
            Ok(_) => return Err(Failure::new("SNAPSHOT_DESTINATION_EXISTS")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {},
            Err(_) => return Err(Failure::new("SNAPSHOT_DESTINATION_UNAVAILABLE")),
        }
    }
    if options.action == Action::Refresh { return refresh::execute(options, out, budget, effect, canceled); }
    if options.paged { return paging::execute(options, expression_plan.as_ref(),
        regex_plan.as_ref().map(|(pattern, _)| pattern), out, budget, effect, canceled); }
    let mut archive = catalog::open(&source, options.catalog.as_deref(), options.catalog_pin,
        budget, [allocation(151), allocation(161)], canceled)?;
    if !options.json && !archive.directory().fully_verified_on_open() {
        out.literal("Trusted catalog; archive boundaries checked. Unread body integrity is unchecked; loaded members are digest-verified.\n")?;
    }
    if options.action == Action::Build {
        let index = SnapshotIndex::build(&mut archive, options.build, budget,
            [allocation(152), allocation(153), allocation(154), allocation(155)], &mut *canceled)?;
        let artifact = inverted::encode(&index, options.inverted, budget, canceled)?;
        let destination = destination.ok_or_else(|| Failure::new("SNAPSHOT_OUTPUT_REQUIRED"))?;
        write_new(&destination, artifact.bytes(), effect, canceled)?;
        if options.json {
            begin(out, "snapshot-index-build")?; summary(out, archive.directory(), index.stats(), artifact.digest())?;
            inverted::fields(out, options.inverted)?;
            out.literal(",\"effect\":")?; out.quoted(effect.name())?;
            out.literal(",\"destination\":")?; out.path(&destination)?;
            out.literal(",\"index_bytes\":")?; out.integer(artifact.bytes().len() as u64)?;
            out.literal(",\"member_payload_bytes_loaded\":")?; out.integer(archive.load_stats().bytes_read)?;
            out.literal(",\"source_derived_sensitive\":true,\"power_loss_qualified\":false}\n")?;
        } else {
            out.literal("Saved substring index. Retain this trusted index digest separately:\n")?;
            out.literal(&artifact.digest().to_hex())?; out.literal("\n")?;
            out.literal("Source-derived data may expose source fragments. Existing destinations are never overwritten.\n")?;
            out.literal(if index.stats().uncovered_files > 0 { "Some files remain uncovered and will be scanned directly.\n" } else { "All captured members have segments.\n" })?;
        }
        return Ok(if !archive.directory().discovery_complete() || index.stats().unavailable_files > 0
            || index.stats().uncovered_files > 0 { EXIT_PARTIAL } else { EXIT_OK });
    }
    let pin = options.pin.ok_or_else(|| Failure::new("SAVED_INDEX_PIN_REQUIRED"))?;
    let loaded = load_index(options.index.as_deref().ok_or_else(|| Failure::new("SAVED_INDEX_REQUIRED"))?, budget, canceled)?;
    let index = inverted::QueryIndex::decode(&loaded.bytes, pin, archive.directory(), budget, canceled)?;
    let index_bytes = loaded.bytes.len();
    drop(loaded);
    if options.action == Action::Inspect {
        if options.json {
            begin(out, "snapshot-index-inspect")?; summary(out, archive.directory(), index.stats(), pin)?;
            inverted::fields(out, index.inverted())?;
            out.literal(",\"index_bytes\":")?; out.integer(index_bytes as u64)?;
            out.literal(",\"member_payload_bytes_loaded\":\"0\"}\n")?;
        } else { out.literal("Pinned index matches the selected saved scope.\n")?;
            out.literal(if index.inverted() { "Layout: global posting lists.\n" } else { "Layout: per-member grams.\n" })?;
            out.literal("Indexed files: ")?; out.literal(&index.stats().indexed_files.to_string())?;
            out.literal("; uncovered files: ")?; out.literal(&index.stats().uncovered_files.to_string())?; out.literal("\n")?; }
        return Ok(if index.stats().uncovered_files > 0 || index.stats().unavailable_files > 0
            || !archive.directory().discovery_complete() { EXIT_PARTIAL } else { EXIT_OK });
    }
    if let Some(plan) = &expression_plan {
        let opts = ExpressionOptions { generation: generation(), first_file: file_id(),
            first_revision: revision(), max_matches: options.limit, max_scan_bytes: options.max_scan_bytes };
        let query = index.expression_query(&mut archive, plan, opts, options.search_scope(),
            options.skip_matches, options.count_all_matches, budget)?;
        let report = expression::finish(query, budget, canceled)?;
        return expression::render(expression_presentation(options), &archive, plan, &report, out, canceled, |out| {
            expression_index_fields(out, index.stats(), pin)?;
            inverted::search_fields(out, index.inverted(), options.ignore_case)?;
            out.literal(",\"index_bytes\":")?; out.integer(index_bytes as u64)?;
            Ok(())
        });
    }
    if let Some((pattern, _)) = &regex_plan {
        let filter = index.regex_filter(archive.directory(), options.search_scope(), pattern, budget, canceled)?;
        let report = search_indexed(&mut archive, generation(), &filter, regex_options(options), budget,
            [allocation(172), allocation(175), allocation(173), allocation(174)], &mut *canceled)?;
        return regex::render(regex_presentation(options), &archive,
            options.regex.as_deref().ok_or_else(|| Failure::new("CLI_INVALID_NEEDLE"))?, &report, out, canceled, |out| {
                expression_index_fields(out, index.stats(), pin)?;
                inverted::regex_fields(out, index.inverted())?;
                out.literal(",\"index_bytes\":")?; out.integer(index_bytes as u64)?;
                out.literal(",\"index_pin_scope\":\"full-artifact-sha256\",\"index_body_verified_on_open\":true")?;
                Ok(())
            });
    }
    let report = {
        let needle = match (&options.text, &options.raw) {
            (Some(text), None) => IndexedNeedle::text_matching(owner(), text, !options.ignore_case, budget, allocation(157)),
            (None, Some(bytes)) if !options.ignore_case => IndexedNeedle::raw(owner(), bytes, budget, allocation(157)),
            _ => return Err(Failure::new("CLI_INVALID_NEEDLE")),
        }.map_err(|error| Failure::new(&error.to_string()))?;
        let opts = PagedQueryOptions { generation: generation(), first_file: file_id(), first_revision: revision(), max_matches: options.limit };
        let query = index.query(&mut archive, &needle, opts, options.search_scope(), options.skip_matches, options.count_all_matches, budget)?;
        matching::finish(query, budget, canceled)?
    };
    if options.json {
        begin(out, "snapshot-index-search")?; summary(out, archive.directory(), index.stats(), pin)?;
        inverted::search_fields(out, index.inverted(), options.ignore_case)?;
        out.literal(",\"identity_scope\":\"response-local\"")?;
        matching::fields(out, &report, options.raw.is_some(), options.ignore_case, true, options.search_scope())?;
        out.literal(",\"unsupported_text_files_count\":")?; out.integer(report.stats().unsupported_files as u64)?;
        out.literal(",\"index_eliminated_files\":")?; out.integer(report.stats().index_eliminated_files as u64)?;
        out.literal(",\"index_candidates\":")?; out.integer(report.stats().index_candidates as u64)?;
        out.literal(",\"index_fallback_files\":")?; out.integer(report.stats().index_fallback_files as u64)?;
        out.literal(",\"metadata_members_visited\":")?; out.integer(report.stats().members_visited as u64)?;
        out.literal(",\"posting_list_lookups\":")?; out.integer(report.stats().posting_list_lookups as u64)?;
        out.literal(",\"posting_entries_visited\":")?; out.integer(report.stats().posting_entries_visited as u64)?;
        out.literal(",\"posting_membership_lookups\":")?; out.integer(report.stats().posting_membership_lookups as u64)?;
        out.literal(",\"posting_cursor_complete\":")?; out.boolean(report.stats().posting_cursor_complete)?;
        out.literal(",\"index_bytes\":")?; out.integer(index_bytes as u64)?;
        out.literal(",\"member_payload_bytes_loaded\":")?; out.integer(archive.load_stats().bytes_read)?;
        out.literal(",\"loaded_members\":")?; out.integer(archive.load_stats().loaded_members)?;
        out.literal(",\"scanned_bytes\":")?; out.integer(report.stats().scanned_bytes)?;
        out.literal(",\"peak_retained_source_bytes\":")?; out.integer(report.stats().peak_source_bytes as u64)?;
    } else {
        out.literal(if report.is_complete() { "Complete saved-scope search.\n" } else { "PARTIAL saved-scope search.\n" })?;
        matching::human(out, &report, options.ignore_case, true, options.search_scope())?;
    }
    matching::hits(&mut archive, &report, options.raw.is_some(), options.json, out, budget, canceled)?;
    if options.json { out.literal("}\n")?; }
    Ok(matching::exit(&report))
}
fn expression_presentation(options: &Options) -> expression::Presentation<'_> {
    expression::Presentation { command: "snapshot-index-search", scope: options.search_scope(),
        max_matches: options.limit, max_scan_bytes: options.max_scan_bytes,
        json: options.json, index_available: true }
}
fn regex_presentation(options: &Options) -> regex::Presentation<'_> {
    regex::Presentation { command: "snapshot-index-search", scope: options.search_scope(),
        max_scan_bytes: options.max_scan_bytes, skip_matches: options.skip_matches,
        count_all_matches: options.count_all_matches, json: options.json, index_available: true }
}
fn regex_options(options: &Options) -> RegexOptions {
    RegexOptions { max_matches: options.limit, skip_matches: options.skip_matches,
        max_bytes_scanned: options.max_scan_bytes, ..Default::default() }
}
/// These counts describe the whole pinned index, while expression/Regex result
/// counters describe only the selected raw scope and admitted query work.
fn expression_index_fields(out: &mut Output, stats: SavedIndexStats, pin: Sha256Digest) -> Result<(), Failure> {
    out.literal(",\"index_digest\":")?; out.quoted(&pin.to_hex())?;
    out.literal(",\"pin_policy\":\"separately-retained-trusted-build-digest\"")?;
    for (name, count) in [
        ("indexed_files", stats.indexed_files as u64), ("uncovered_files", stats.uncovered_files as u64),
        ("index_unavailable_files_count", stats.unavailable_files as u64), ("unique_grams", stats.unique_grams as u64),
        ("index_build_source_bytes", stats.build_source_bytes),
    ] {
        out.literal(",")?; out.quoted(name)?; out.literal(":")?; out.integer(count)?;
    }
    Ok(())
}
fn summary(out: &mut Output, directory: &SnapshotDirectory, stats: SavedIndexStats, pin: Sha256Digest) -> Result<(), Failure> {
    out.literal(",\"source_scope\":\"saved-observations-only\",\"live_roots_accessed\":false,\"snapshot_digest\":")?;
    out.quoted(&directory.digest().to_hex())?;
    out.literal(",\"index_digest\":")?; out.quoted(&pin.to_hex())?;
    out.literal(",\"pin_policy\":\"separately-retained-trusted-build-digest\",\"discovery_complete\":")?;
    out.boolean(directory.discovery_complete())?;
    out.literal(",\"known_files\":")?; out.integer(stats.members as u64)?;
    out.literal(",\"indexed_files\":")?; out.integer(stats.indexed_files as u64)?;
    out.literal(",\"uncovered_files\":")?; out.integer(stats.uncovered_files as u64)?;
    out.literal(",\"unavailable_files_count\":")?; out.integer(stats.unavailable_files as u64)?;
    out.literal(",\"unique_grams\":")?; out.integer(stats.unique_grams as u64)?;
    out.literal(",\"index_build_source_bytes\":")?; out.integer(stats.build_source_bytes)?;
    out.literal(",\"archive_validation_bytes\":")?; out.integer(directory.validation_stats().bytes_read)?;
    catalog::validation_fields(out, directory)?;
    Ok(())
}
struct LoadedIndex { bytes: Vec<u8>, _lease: ResourceLease }
fn load_index(path: &Path, budget: &ResourceBudget, canceled: &mut impl FnMut() -> bool) -> Result<LoadedIndex, Failure> {
    if canceled() { return Err(Failure::canceled()); }
    let path = input::absolute(path)?;
    let (mut file, metadata) = input::open_regular(&path)?;
    let length = usize::try_from(metadata.len()).map_err(|_| Failure::new("SAVED_INDEX_LIMIT"))?;
    if length > MAX_POSTINGS_BYTES { return Err(Failure::new("SAVED_INDEX_LIMIT")); }
    let lease = budget.try_reserve_managed(owner(), allocation(156), ByteLength::new(length as u64 + 256))
        .map_err(|_| Failure::new("SAVED_INDEX_RESOURCE_DENIED"))?;
    let mut bytes = Vec::new(); bytes.try_reserve_exact(length).map_err(|_| Failure::new("SAVED_INDEX_RESOURCE_DENIED"))?;
    if bytes.capacity() > length { return Err(Failure::new("SAVED_INDEX_RESOURCE_DENIED")); }
    bytes.resize(length, 0);
    let mut offset = 0;
    for _ in 0..131_072 {
        if canceled() { return Err(Failure::canceled()); }
        let mut extra = [0u8; 1];
        let end = length.min(offset + 64 * 1024);
        let target = if offset == length { &mut extra[..] } else { &mut bytes[offset..end] };
        match file.read(target) {
            Ok(0) if offset == length => return Ok(LoadedIndex { bytes, _lease: lease }),
            Ok(n) if offset < length && n > 0 && n <= end - offset => offset += n,
            Ok(_) => return Err(Failure::new("SAVED_INDEX_FILE_CHANGED")),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {},
            Err(_) => return Err(Failure::new("SAVED_INDEX_READ_FAILED")),
        }
    }
    Err(Failure::new("SAVED_INDEX_READ_CALL_LIMIT"))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn args(values: &[&str]) -> Vec<OsString> { values.iter().map(OsString::from).collect() }
    #[test]
    fn pins_are_required_and_never_inferred_from_untrusted_files() {
        assert!(parse(&args(&["search", "saved", "--index", "index", "--text", "needle"])).is_err());
        assert!(parse(&args(&["inspect", "saved", "--index", "index"])).is_err());
        assert!(parse(&args(&["build", "saved"])).is_err());
    }
    #[test]
    fn query_values_and_native_names_do_not_enable_json() {
        assert!(!wants_json(&args(&["build", "saved", "--output", "--json"])));
        assert!(!wants_json(&args(&["search", "saved", "--text", "--json"])));
        assert!(!wants_json(&args(&["search", "saved", "--query", "--json"])));
        assert!(!wants_json(&args(&["search", "saved", "--regex", "--json"])));
        assert!(!wants_json(&args(&["search", "saved", "--max-scan-bytes", "--json"])));
        assert!(wants_json(&args(&["search", "saved", "--text", "--json", "--json"])));
        assert!(!wants_json(&args(&["inspect", "--", "--json"])));
    }
    #[test]
    fn duplicate_incompatible_and_excessive_options_are_refused() {
        for values in [vec!["build", "saved", "--output", "new", "--max-grams", "2097153"],
            vec!["build", "saved", "--output", "new", "--text", "x"],
            vec!["build", "saved", "--output", "new", "--output", "other"]] {
            assert!(parse(&args(&values)).is_err());
        }
        assert_eq!(parse(&args(&["build", "saved", "--output", "new", "--max-grams", "0"])).unwrap().build.max_total_grams, 0);
    }
    #[test]
    fn optional_catalog_pin_is_paired_and_independent_of_required_index_pin() {
        let pin = "ab".repeat(32);
        assert!(parse(&args(&["inspect", "saved", "--index", "index", "--index-digest", &pin, "--catalog", "meta"])).is_err());
        assert!(parse(&args(&["inspect", "saved", "--index", "index", "--catalog", "meta", "--catalog-digest", &pin])).is_err());
        assert!(parse(&args(&["inspect", "saved", "--index", "index", "--index-digest", &pin,
            "--catalog", "meta", "--catalog-digest", &pin])).is_ok());
        assert!(!wants_json(&args(&["inspect", "saved", "--catalog", "--json"])));
        assert!(!wants_json(&args(&["inspect", "saved", "--catalog-digest", "--json"])));
    }
    #[test]
    fn refresh_requires_separate_base_target_output_and_trusted_index_pin() {
        let pin = "ab".repeat(32);
        let valid = args(&["refresh", "new", "--base", "old", "--index", "prior", "--index-digest", &pin, "--output", "fresh"]);
        assert_eq!(parse(&valid).unwrap().action, Action::Refresh);
        for range in [2..4, 4..6, 6..8, 8..10] {
            let mut missing = valid.clone(); missing.drain(range); assert!(parse(&missing).is_err());
        }
        let mut invalid = valid.clone(); invalid.extend(args(&["--text", "needle"])); assert!(parse(&invalid).is_err());
        let mut unpaired = valid.clone(); unpaired.extend(args(&["--base-catalog", "base.fcbc"])); assert!(parse(&unpaired).is_err());
    }
    #[test]
    fn base_paths_and_pins_cannot_enable_json_or_leak_into_other_commands() {
        for option in ["--base", "--base-catalog", "--base-catalog-digest"] {
            assert!(!wants_json(&args(&["refresh", "new", option, "--json"])));
            assert!(parse(&args(&["build", "new", "--output", "fresh", option, "old"])).is_err());
        }
    }
    #[test]
    fn inverted_layout_is_explicit_for_publication_and_never_changes_a_query_value() {
        let parsed = parse(&args(&["build", "saved", "--output", "new", "--inverted"])).unwrap();
        assert!(parsed.inverted);
        assert!(parse(&args(&["build", "saved", "--output", "new", "--inverted", "--inverted"])).is_err());
        assert!(!parse(&args(&["build", "saved", "--output", "--inverted"])).unwrap().inverted);
        let pin = "ab".repeat(32);
        let parsed = parse(&args(&["search", "saved", "--index", "i", "--index-digest", &pin, "--text", "--inverted"])).unwrap();
        assert_eq!(parsed.text.as_deref(), Some("--inverted"));
        assert!(!parsed.inverted);
        assert!(parse(&args(&["inspect", "saved", "--index", "i", "--index-digest", &pin, "--inverted"])).is_err());
    }
    #[test]
    fn paging_requires_explicit_mode_and_does_not_reinterpret_literal_values() {
        let pin = "ab".repeat(32);
        assert!(parse(&args(&["build", "saved", "--output", "new", "--paged"])).unwrap().paged);
        assert!(parse(&args(&["build", "saved", "--output", "new", "--paged", "--inverted"])).is_err());
        assert!(parse(&args(&["build", "saved", "--output", "new", "--paged", "--paged"])).is_err());
        let parsed = parse(&args(&["search", "saved", "--index", "i", "--index-digest", &pin, "--text", "--paged"])).unwrap();
        assert_eq!(parsed.text.as_deref(), Some("--paged")); assert!(!parsed.paged);
        let parsed = parse(&args(&["refresh", "new", "--base", "old", "--index", "i", "--index-digest", &pin, "--output", "next", "--paged"])).unwrap();
        assert!(parsed.paged); assert!(!parsed.base_paged);
    }
    #[test]
    fn paged_refresh_separates_input_pin_policy_output_layout_and_page_work() {
        let pin = "ab".repeat(32);
        let base = args(&["refresh", "new", "--base", "old", "--index", "prior", "--index-digest", &pin, "--output", "fresh"]);
        for output in [None, Some("--inverted"), Some("--paged")] {
            let mut values = base.clone(); values.extend(args(&["--base-paged", "--max-index-page-bytes", "0"]));
            if let Some(flag) = output { values.push(flag.into()); }
            let parsed = parse(&values).unwrap();
            assert!(parsed.base_paged); assert_eq!(parsed.max_index_page_bytes, 0);
            assert_eq!(parsed.paged, output == Some("--paged"));
            assert_eq!(parsed.inverted, output == Some("--inverted"));
        }
        for suffix in [vec!["--max-index-page-bytes", "1"],
            vec!["--base-paged", "--base-paged"],
            vec!["--base-paged", "--max-index-page-bytes", "25165825"],
            vec!["--base-paged", "--paged", "--inverted"]] {
            let mut values = base.clone(); values.extend(args(&suffix));
            assert!(parse(&values).is_err());
        }
        assert!(parse(&args(&["build", "saved", "--output", "new", "--base-paged"])).is_err());
        assert!(parse(&args(&["inspect", "saved", "--index", "i", "--index-digest", &pin, "--base-paged"])).is_err());
        assert!(!wants_json(&args(&["refresh", "new", "--max-index-page-bytes", "--json"])));
    }
    #[test]
    fn indexed_match_windows_are_search_only_and_do_not_change_json_detection() {
        let pin = "ab".repeat(32);
        let parsed = parse(&args(&["search", "saved", "--index", "index", "--index-digest", &pin,
            "--text", "needle", "--skip-matches", "18446744073709551615"])).unwrap();
        assert_eq!(parsed.skip_matches, u64::MAX);
        for mut values in [
            vec!["build", "saved", "--output", "new"],
            vec!["inspect", "saved", "--index", "index", "--index-digest", &pin],
            vec!["refresh", "saved", "--base", "old", "--index", "index",
                "--index-digest", &pin, "--output", "new"],
        ] {
            values.extend(["--skip-matches", "0"]);
            assert!(parse(&args(&values)).is_err());
        }
        assert!(parse(&args(&["search", "saved", "--index", "index", "--index-digest", &pin,
            "--text", "needle", "--skip-matches", "1", "--skip-matches", "2"])).is_err());
        assert!(!wants_json(&args(&["search", "saved", "--skip-matches", "--json"])));
        assert!(wants_json(&args(&["search", "saved", "--skip-matches", "--json", "--json"])));
    }

}
