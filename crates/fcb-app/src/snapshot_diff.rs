#![forbid(unsafe_code)]

//! Read-only comparison of two explicitly selected saved observations. Uses the
//! public saved-membership merge, digest-verified pair loader and analysis diff.
//! Neither Git nor any original source root is accessed. All output is privately
//! encoded before delivery; cancellation never publishes a partial JSON object.

use std::{ffi::OsString, fs::File, io::Write, path::PathBuf};
use fcb::{ByteLength, ByteOffset, ByteRange, FileId, SourceRevision};
use fcb::analysis::comparison::MAX_DIFF_RANGE_BYTES;
use fcb::search::{CaptureRequest, RawPath, ResourceBudget};
use fcb::search::snapshot::SnapshotLimits;
use fcb::search::snapshot_scope::SnapshotScope;
use fcb::search::paged_snapshot::{PagedSnapshot, PagedSnapshotError, PagedMember, PagedMemberData};
use fcb::search::snapshot_comparison::{SnapshotComparison, SnapshotPair, SnapshotMemberPair, SnapshotChangeKind,
    SnapshotCompareError, SnapshotPairComparison, ComparisonLimits, ComparisonQuality, ComparisonRelation,
    CorrespondenceKind, ComparisonSide};
use crate::{AppError, SCHEMA, MANAGED_BYTES, EXIT_OK, EXIT_ERROR, EXIT_PARTIAL, EXIT_CANCELED,
    owner, generation, allocation, input};
use crate::args::{ArgumentError, decimal, hex_bytes, MAX_ARGUMENTS, MAX_ARGUMENT_BYTES, MAX_SINGLE_ARGUMENT};
use crate::output::{Output, OutputError, MAX_RESPONSE_BYTES};

const HELP: &str = "fcb snapshot diff BEFORE.fcbs AFTER.fcbs [--json] [--limit N] [--hunks N]\n\
    [--max-work N] [--max-edits N] [--skip-changes N]\n\
    [--directory PATH | --directory-hex HEX | --member PATH | --member-hex HEX]\n\
Use --before-member PATH and --after-member PATH to compare two chosen members, including different paths.\n\
Each side also accepts --before-member-hex HEX or --after-member-hex HEX.\n\
Use either paired members or --member with --before-range START..END and --after-range START..END to refine at most 1 MiB per side.\n\
Compares saved native-path membership and original bytes, never live source or Git history.\n\
Defaults: 100 changed/unavailable paths, 64 spans per pair, 8388608 total diff work, 256 edits.\n\
Exit: 0 equal comparable snapshots; 1 differences; 3 partial evidence/detail/output; 2 error; 130 canceled.\n";
#[derive(Debug)]
struct Failure { code: String, canceled: bool }
impl Failure {
    fn new(code: &str) -> Self { Self { code: code.to_owned(), canceled: false } }
    fn canceled() -> Self { Self { code: "SNAPSHOT_DIFF_CANCELED".to_owned(), canceled: true } }
}
impl From<OutputError> for Failure { fn from(e: OutputError) -> Self { Self::new(e.code()) } }
impl From<AppError> for Failure { fn from(e: AppError) -> Self { Self { code: e.code(), canceled: e.is_canceled() } } }
impl From<PagedSnapshotError> for Failure {
    fn from(e: PagedSnapshotError) -> Self { Self { code: e.to_string(), canceled: e == PagedSnapshotError::Canceled } }
}
impl From<SnapshotCompareError> for Failure {
    fn from(e: SnapshotCompareError) -> Self {
        let canceled = matches!(e, SnapshotCompareError::Canceled | SnapshotCompareError::Archive(PagedSnapshotError::Canceled)
            | SnapshotCompareError::Analysis(fcb::search::snapshot_comparison::ComparisonError::Canceled));
        Self { code: e.to_string(), canceled }
    }
}
struct Options {
    paths: Vec<PathBuf>, json: bool, help: bool, limit: usize, hunks: usize, work: u64, edits: usize,
    skip: u64, member: Option<Vec<u8>>, directory: Option<Vec<u8>>,
    before_range: Option<ByteRange>, after_range: Option<ByteRange>,
    before_member: Option<Vec<u8>>, after_member: Option<Vec<u8>>,
}
impl Options {
    fn scope(&self) -> SnapshotScope<'_> {
        if let Some(raw) = &self.member { SnapshotScope::Member(raw) }
        else if let Some(raw) = &self.directory { SnapshotScope::Directory(raw) }
        else { SnapshotScope::Archive }
    }
}
fn takes_value(arg: &str) -> bool { matches!(arg, "--limit" | "--hunks" | "--max-work" | "--max-edits"
    | "--before-member" | "--before-member-hex" | "--after-member" | "--after-member-hex"
    | "--before-range" | "--after-range" | "--skip-changes" | "--directory" | "--directory-hex" | "--member" | "--member-hex") }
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
    let mut out = Options { paths: Vec::with_capacity(2), json: false, help: false,
        limit: 100, hunks: 64, work: 8 * 1024 * 1024, edits: 256, skip: 0, member: None, directory: None, before_range: None, after_range: None,
        before_member: None, after_member: None };
    let (mut i, mut seen, mut positional) = (0, 0u16, false);
    while i < args.len() {
        let arg = &args[i]; i += 1;
        if !positional && arg == "--" { positional = true; continue; }
        if !positional && matches!(arg.to_str(), Some("--help" | "help" | "-h")) {
            if out.help { return Err(Failure::new("CLI_DUPLICATE_OPTION")); } out.help = true; continue;
        }
        if !positional && arg == "--json" {
            if out.json { return Err(Failure::new("CLI_DUPLICATE_OPTION")); } out.json = true; continue;
        }
        if !positional && arg.to_str().is_some_and(|a| a.starts_with('-')) {
            let option = arg.to_str().ok_or_else(|| Failure::new("CLI_UNKNOWN_OPTION"))?;
            let bit = match option { "--limit" => 1, "--hunks" => 2, "--max-work" => 4, "--max-edits" => 8,
                "--directory" | "--directory-hex" | "--member" | "--member-hex" => 16, "--skip-changes" => 32,
                "--before-range" => 64, "--after-range" => 128,
                "--before-member" | "--before-member-hex" => 256, "--after-member" | "--after-member-hex" => 512,
                _ => return Err(Failure::new("CLI_UNKNOWN_OPTION")) };
            if seen & bit != 0 { return Err(Failure::new("CLI_DUPLICATE_OPTION")); } seen |= bit;
            let raw = args.get(i).ok_or_else(|| Failure::new("CLI_MISSING_VALUE"))?; i += 1;
            if matches!(bit, 16 | 256 | 512) {
                let path = if option.ends_with("-hex") {
                    hex_bytes(raw.to_str().ok_or_else(|| Failure::new("CLI_INVALID_SCOPE_HEX"))?,
                        ArgumentError::InvalidScopeHex).map_err(|e| Failure::new(e.code()))?
                } else { raw.as_encoded_bytes().to_vec() };
                SnapshotScope::Member(&path).validate().map_err(|_| Failure::new("SNAPSHOT_DIFF_INVALID_SCOPE"))?;
                match option {
                    "--directory" | "--directory-hex" => out.directory = Some(path),
                    "--member" | "--member-hex" => out.member = Some(path),
                    "--before-member" | "--before-member-hex" => out.before_member = Some(path),
                    _ => out.after_member = Some(path),
                }
                continue;
            }
            let value = raw.to_str().ok_or_else(|| Failure::new("CLI_INVALID_NUMBER"))?;
            if matches!(option, "--before-range" | "--after-range") {
                let selected = parse_range(value)?;
                if option == "--before-range" { out.before_range = Some(selected); }
                else { out.after_range = Some(selected); }
                continue;
            }
            let value = decimal(value).map_err(|e| Failure::new(e.code()))?;
            match option {
                "--skip-changes" => out.skip = value,
                "--limit" if value <= 4096 => out.limit = value as usize,
                "--hunks" if (1..=1024).contains(&value) => out.hunks = value as usize,
                "--max-work" if value <= 64 * 1024 * 1024 => out.work = value,
                "--max-edits" if value <= 512 => out.edits = value as usize,
                _ => return Err(Failure::new("CLI_ARGUMENT_LIMIT")),
            }
        } else {
            if out.paths.len() == 2 || arg.is_empty() { return Err(Failure::new("SNAPSHOT_DIFF_TWO_INPUTS_REQUIRED")); }
            out.paths.push(PathBuf::from(arg));
        }
    }
    if (out.help && (!out.paths.is_empty() || seen != 0)) || (!out.help && out.paths.len() != 2) {
        return Err(Failure::new("SNAPSHOT_DIFF_TWO_INPUTS_REQUIRED"));
    }
    let paired = out.before_member.is_some() || out.after_member.is_some();
    if paired && (out.before_member.is_none() || out.after_member.is_none()
        || out.directory.is_some() || out.member.is_some() || seen & 33 != 0) {
        return Err(Failure::new("SNAPSHOT_DIFF_PAIR_OPTIONS"));
    }
    if (out.before_range.is_some() || out.after_range.is_some()) &&
        (out.before_range.is_none() || out.after_range.is_none() || (!paired && out.member.is_none()) || seen & 33 != 0) {
        return Err(Failure::new("SNAPSHOT_DIFF_RANGE_OPTIONS"));
    }
    Ok(out)
}

fn parse_range(value: &str) -> Result<ByteRange, Failure> {
    let invalid = || Failure::new("SNAPSHOT_DIFF_RANGE");
    let (first, last) = value.split_once("..").ok_or_else(invalid)?;
    let first = decimal(first).map_err(|_| invalid())?;
    let last = decimal(last).map_err(|_| invalid())?;
    let range = ByteRange::new(ByteOffset::new(first), ByteOffset::new(last)).map_err(|_| invalid())?;
    if range.len().get() > MAX_DIFF_RANGE_BYTES as u64 { return Err(invalid()); }
    Ok(range)
}

pub(crate) fn run(args: &[OsString], stdout: &mut impl Write, stderr: &mut impl Write,
    mut canceled: impl FnMut() -> bool) -> u8 {
    let json = wants_json(args);
    let budget = match crate::managed_budget(owner(), ByteLength::new(MANAGED_BYTES)) {
        Ok(b) => b, Err(_) => { let _ = stderr.write(b"SNAPSHOT_DIFF_RESOURCE_DENIED\n"); return EXIT_ERROR; }
    };
    let mut out = match Output::new(owner(), MAX_RESPONSE_BYTES, &budget, allocation(200)) {
        Ok(out) => out, Err(_) => { let _ = stderr.write(b"SNAPSHOT_DIFF_OUTPUT_DENIED\n"); return EXIT_ERROR; }
    };
    let result = parse(args).and_then(|options| execute(&options, &mut out, &budget, &mut canceled));
    let result = if result.is_ok() && canceled() { Err(Failure::canceled()) } else { result };
    let exit = match result {
        Ok(code) => code,
        Err(error) => {
            out.clear();
            if error_output(&mut out, json, &error.code).is_err() { let _ = stderr.write(b"SNAPSHOT_DIFF_ERROR_ENCODING\n"); return EXIT_ERROR; }
            if error.canceled { EXIT_CANCELED } else { EXIT_ERROR }
        }
    };
    let mut stopped = false;
    let mut stop = || { let value = exit != EXIT_CANCELED && canceled(); stopped |= value; value };
    let delivered = if json || matches!(exit, 0 | 1 | 3) { out.deliver(stdout, 4096, &mut stop) }
        else { out.deliver(stderr, 4096, &mut stop) };
    if delivered.is_err() {
        let _ = stderr.write(b"SNAPSHOT_DIFF_RESPONSE_INCOMPLETE effect=none\n");
        return if stopped { EXIT_CANCELED } else { EXIT_ERROR };
    }
    exit
}
fn error_output(out: &mut Output, json: bool, code: &str) -> Result<(), OutputError> {
    if !json { out.literal(code)?; return out.literal("\nUse fcb snapshot diff --help. No input was modified.\n"); }
    out.literal("{\"schema\":")?; out.quoted(SCHEMA)?;
    out.literal(",\"status\":\"error\",\"complete\":false,\"effect\":\"none\",\"error\":{\"code\":")?;
    out.quoted(code)?; out.literal(",\"subsystem\":\"snapshot-comparison\",\"retryable\":false}}\n")
}
fn open(path: &PathBuf, budget: &ResourceBudget, id: u64, canceled: &mut impl FnMut() -> bool) -> Result<PagedSnapshot<File>, Failure> {
    if canceled() { return Err(Failure::canceled()); }
    let path = input::absolute(path)?;
    let (file, _) = input::open_regular(&path)?;
    Ok(PagedSnapshot::open(file, owner(), SnapshotLimits::paged(), budget, allocation(id), canceled)?)
}
fn execute(options: &Options, out: &mut Output, budget: &ResourceBudget,
    canceled: &mut impl FnMut() -> bool) -> Result<u8, Failure> {
    if canceled() { return Err(Failure::canceled()); }
    if options.help {
        if options.json { out.literal("{\"schema\":")?; out.quoted(SCHEMA)?; out.literal(",\"status\":\"ok\",\"text\":")?; out.quoted(HELP)?; out.literal("}\n")?; }
        else { out.literal(HELP)?; }
        return Ok(EXIT_OK);
    }
    let mut before = open(&options.paths[0], budget, 201, canceled)?;
    let mut after = open(&options.paths[1], budget, 202, canceled)?;
    if let (Some(a), Some(b)) = (&options.before_member, &options.after_member) {
        return compare_members(options, &mut before, &mut after, [a, b], out, budget, canceled);
    }
    if let Some(member) = options.member.as_deref().filter(|_| options.before_range.is_some()) {
        return compare_members(options, &mut before, &mut after, [member, member], out, budget, canceled);
    }
    let mut cursor = SnapshotComparison::in_scope(before.directory(), after.directory(), generation(), options.scope())?;
    let (mut shown, mut omitted, mut work, mut peak_pair) = (0usize, 0usize, 0u64, 0usize);
    let mut detail_complete = true;
    let mut skipped = 0u64;
    if options.json {
        out.literal("{\"schema\":")?; out.quoted(SCHEMA)?;
        out.literal(",\"status\":\"ok\",\"command\":\"snapshot-diff\",\"source_scope\":\"saved-observations-only\",\"live_roots_accessed\":false,\"history_inferred\":false,\"identity_scope\":\"response-local\",\"alignment\":\"native-path-pair-not-logical-file-continuity\",\"granularity\":\"original-bytes\",\"algorithm\":\"bounded-myers\",\"before_digest\":")?;
        out.quoted(&before.directory().digest().to_hex())?; out.literal(",\"after_digest\":")?; out.quoted(&after.directory().digest().to_hex())?;
        out.literal(",\"before_policy\":")?; out.quoted(before.directory().policy())?;
        out.literal(",\"after_policy\":")?; out.quoted(after.directory().policy())?;
        out.literal(",\"scope\":")?; out.quoted(options.scope().label())?;
        out.literal(",\"scope_path_hex\":")?; out.hex(options.scope().path())?;
        out.literal(",\"changes\":[")?;
    } else {
        out.literal("Saved-source byte comparison; no live root or Git history accessed.\n")?;
        if options.scope() != SnapshotScope::Archive {
            out.literal(options.scope().label())?; out.literal(" ")?;
            out.path(&RawPath::from_bytes(options.scope().path()).to_path_buf())?; out.literal("\n")?;
        }
    }
    while let Some(change) = cursor.next(before.directory(), after.directory(), generation(), &mut *canceled)? {
        if change.kind() == SnapshotChangeKind::Unchanged { continue; }
        if skipped < options.skip { skipped += 1; continue; }
        if shown == options.limit { omitted += 1; continue; }
        let path = RawPath::from_bytes(change.path(before.directory(), after.directory())?).to_path_buf();
        if options.json {
            if shown > 0 { out.literal(",")?; }
            out.literal("{\"path\":")?; out.path(&path)?; out.literal(",\"kind\":")?; out.quoted(change.kind().name())?;
            out.literal(",\"before\":")?; member(out, change.before_ordinal().and_then(|i| before.directory().member(i)))?;
            out.literal(",\"after\":")?; member(out, change.after_ordinal().and_then(|i| after.directory().member(i)))?;
        } else { out.literal(change.kind().name())?; out.literal(" ")?; out.path(&path)?; out.literal("\n")?; }
        shown += 1;
        if change.kind() == SnapshotChangeKind::Changed {
            if work == options.work {
                detail_complete = false;
                if options.json { out.literal(",\"refinement\":\"work-limit\",\"spans\":[{\"kind\":\"unresolved\",\"before\":")?;
                    full_range(out, change.before_ordinal().and_then(|i| before.directory().member(i)))?;
                    out.literal(",\"after\":")?; full_range(out, change.after_ordinal().and_then(|i| after.directory().member(i)))?;
                    out.literal("}],\"previews_omitted\":true")?;
                } else { out.literal("  Detail pending: global diff-work budget exhausted.\n")?; }
            } else {
                let old_ordinal = change.before_ordinal().ok_or_else(|| Failure::new("SNAPSHOT_DIFF_MEMBER"))?;
                let new_ordinal = change.after_ordinal().ok_or_else(|| Failure::new("SNAPSHOT_DIFF_MEMBER"))?;
                let requests = [request(old_ordinal as u64 + 1, 1)?, request(new_ordinal as u64 + 65_537, 2)?];
                let pair = SnapshotPair::load(&mut before, &mut after, change, requests, generation(), budget,
                    [allocation(203), allocation(204)], &mut *canceled)?;
                peak_pair = peak_pair.max(pair.bytes(ComparisonSide::Before).len() + pair.bytes(ComparisonSide::After).len());
                let diff = pair.compare(generation(), ComparisonLimits { max_work: options.work - work,
                    max_edit_distance: options.edits, ..Default::default() }, budget, allocation(205), &mut *canceled)?;
                work += diff.stats().work_units;
                detail_complete &= write_detail(options, &diff, requests, out, canceled)?;
            }
        }
        if options.json { out.literal("}")?; }
    }
    if canceled() { return Err(Failure::canceled()); }
    let stats = cursor.stats();
    let evidence_complete = cursor.membership_comparable() && stats.uncertain_paths() == 0;
    let all_details = detail_complete && skipped == 0 && omitted == 0;
    let complete = evidence_complete && all_details;
    if options.json {
        out.literal("],\"membership_comparable\":")?; out.boolean(cursor.membership_comparable())?;
        out.literal(",\"content_evidence_complete\":")?; out.boolean(evidence_complete)?;
        out.literal(",\"detail_complete\":")?; out.boolean(all_details)?;
        out.literal(",\"complete\":")?; out.boolean(complete)?;
        out.literal(",\"listing_truncated\":")?; out.boolean(skipped > 0 || omitted > 0)?;
        out.literal(",\"window_detail_complete\":")?; out.boolean(detail_complete)?;
        out.literal(",\"change_offset\":")?; out.integer(options.skip)?;
        out.literal(",\"skipped_changes\":")?; out.integer(skipped)?;
        out.literal(",\"shown_changes\":")?; out.integer(shown as u64)?;
        out.literal(",\"next_change_offset\":")?;
        if shown > 0 && omitted > 0 { out.integer(skipped + shown as u64)?; }
        else { out.literal("null")?; }
        for (key, number) in [("compared_paths", stats.compared_paths as u64), ("unchanged", stats.unchanged as u64),
            ("changed", stats.changed as u64), ("added", stats.added as u64), ("removed", stats.removed as u64),
            ("only_before", stats.only_before as u64), ("only_after", stats.only_after as u64), ("unavailable", stats.unavailable as u64),
            ("omitted_changes", skipped + omitted as u64), ("remaining_changes", omitted as u64), ("diff_work_units", work), ("peak_retained_pair_bytes", peak_pair as u64),
            ("archive_validation_bytes", before.directory().validation_stats().bytes_read + after.directory().validation_stats().bytes_read),
            ("member_payload_bytes_loaded", before.load_stats().bytes_read + after.load_stats().bytes_read)] {
            out.literal(",")?; out.quoted(key)?; out.literal(":")?; out.integer(number)?;
        }
        out.literal("}\n")?;
    } else {
        out.literal(if complete { "Comparison complete within saved scope.\n" } else { "PARTIAL comparison: consult evidence, detail and listing limits.\n" })?;
        if shown > 0 && omitted > 0 {
            out.literal("Continue with --skip-changes ")?; out.literal(&(skipped + shown as u64).to_string())?; out.literal("\n")?;
        }
        out.literal("Known differences: ")?; out.literal(&stats.known_differences().to_string())?;
        out.literal("; uncertain paths: ")?; out.literal(&stats.uncertain_paths().to_string())?; out.literal("\n")?;
    }
    Ok(if !complete { EXIT_PARTIAL } else if stats.known_differences() > 0 { 1 } else { EXIT_OK })
}
/// Paths are independently resolved in the two archives. Explicit range
/// selection can differ even when the complete member digests match.
fn compare_members(options: &Options, before: &mut PagedSnapshot<File>, after: &mut PagedSnapshot<File>,
    paths: [&[u8]; 2], out: &mut Output, budget: &ResourceBudget,
    canceled: &mut impl FnMut() -> bool) -> Result<u8, Failure> {
    let missing = || Failure::new("SNAPSHOT_DIFF_UNAVAILABLE_PAIR");
    let left = before.directory().find_path(paths[0]).and_then(|i| before.directory().member(i)).ok_or_else(missing)?;
    let right = after.directory().find_path(paths[1]).and_then(|i| after.directory().member(i)).ok_or_else(missing)?;
    let (PagedMemberData::Captured { byte_length: old_bytes, .. }, PagedMemberData::Captured { byte_length: new_bytes, .. })
        = (left.data, right.data) else { return Err(missing()); };
    let ranges = options.before_range.zip(options.after_range);
    if ranges.is_some_and(|(a, b)| a.end().get() > old_bytes as u64 || b.end().get() > new_bytes as u64) {
        return Err(Failure::new("SNAPSHOT_DIFF_RANGE"));
    }
    let requests = [request(left.ordinal as u64 + 1, 1)?, request(right.ordinal as u64 + 65_537, 2)?];
    if options.json {
        out.literal("{\"schema\":")?; out.quoted(SCHEMA)?;
        out.literal(",\"status\":\"ok\",\"command\":")?;
        out.quoted(if ranges.is_some() { "snapshot-diff-ranges" } else { "snapshot-diff-members" })?;
        out.literal(",\"comparison_scope\":")?;
        out.quoted(if ranges.is_some() { "explicit-original-ranges" } else { "explicit-member-pair" })?;
        out.literal(",\"history_inferred\":false,\"live_roots_accessed\":false,\"granularity\":\"original-bytes\",\"before_digest\":")?;
        out.quoted(&before.directory().digest().to_hex())?;
        out.literal(",\"after_digest\":")?; out.quoted(&after.directory().digest().to_hex())?;
        if paths[0] == paths[1] {
            out.literal(",\"path\":")?; out.path(&RawPath::from_bytes(left.path).to_path_buf())?;
        }
        out.literal(",\"before_path\":")?; out.path(&RawPath::from_bytes(left.path).to_path_buf())?;
        out.literal(",\"after_path\":")?; out.path(&RawPath::from_bytes(right.path).to_path_buf())?;
        out.literal(",\"before\":")?; member(out, Some(left))?;
        out.literal(",\"after\":")?; member(out, Some(right))?;
        if let Some((a, b)) = ranges {
            out.literal(",\"before_input_range\":")?; out.range(a)?;
            out.literal(",\"after_input_range\":")?; out.range(b)?;
        }
    } else {
        out.literal("Before member: ")?; out.path(&RawPath::from_bytes(left.path).to_path_buf())?;
        out.literal("\nAfter member: ")?; out.path(&RawPath::from_bytes(right.path).to_path_buf())?;
        out.literal("\n")?;
        if let Some((a, b)) = ranges {
            out.literal("  before ")?; out.range(a)?; out.literal(" after ")?; out.range(b)?; out.literal("\n")?;
        }
    }
    let pair = SnapshotMemberPair::load_paths(before, after, paths, requests, generation(), budget,
        [allocation(203), allocation(204)], &mut *canceled)?;
    let mut limits = ComparisonLimits { max_work: options.work, max_edit_distance: options.edits, ..Default::default() };
    let report = if let Some((a, b)) = ranges {
        limits.max_source_bytes = MAX_DIFF_RANGE_BYTES;
        pair.compare_ranges(a, b, generation(), limits, budget, allocation(205), &mut *canceled)?
    } else {
        pair.compare(generation(), limits, budget, allocation(205), &mut *canceled)?
    };
    let complete = write_detail(options, &report, requests, out, canceled)?;
    let relation = match report.relation() {
        ComparisonRelation::Identical => "identical", ComparisonRelation::Different => "different",
        ComparisonRelation::Undetermined => "undetermined",
    };
    if options.json {
        out.literal(",\"relation\":")?; out.quoted(relation)?;
        out.literal(",\"complete\":")?; out.boolean(complete)?;
        out.literal(",\"diff_work_units\":")?; out.integer(report.stats().work_units)?;
        out.literal(",\"member_payload_bytes_loaded\":")?;
        out.integer(before.load_stats().bytes_read + after.load_stats().bytes_read)?; out.literal("}\n")?;
    } else {
        out.literal(if ranges.is_some() { "Selected ranges: " } else { "Selected members: " })?; out.literal(relation)?;
        if !complete { out.literal(" (partial detail)")?; }
        out.literal("\n")?;
    }
    Ok(if !complete { EXIT_PARTIAL } else if report.relation() == ComparisonRelation::Different { 1 } else { EXIT_OK })
}

fn write_detail(options: &Options, diff: &SnapshotPairComparison<'_>, requests: [CaptureRequest; 2],
    out: &mut Output, canceled: &mut impl FnMut() -> bool) -> Result<bool, Failure> {
    let truncated = diff.spans().len() > options.hunks;
    if options.json {
        out.literal(",\"refinement\":")?; out.quoted(match diff.quality() { ComparisonQuality::Exact => "exact", ComparisonQuality::WorkLimit => "work-limit", ComparisonQuality::EditLimit => "edit-limit" })?;
        out.literal(",\"before_file_id\":")?; out.integer(requests[0].file().get())?;
        out.literal(",\"after_file_id\":")?; out.integer(requests[1].file().get())?;
        out.literal(",\"edit_distance\":")?;
        if let Some(distance) = diff.stats().edit_distance { out.integer(distance as u64)?; } else { out.literal("null")?; }
        out.literal(",\"span_count\":")?; out.integer(diff.spans().len() as u64)?;
        out.literal(",\"spans_truncated\":")?; out.boolean(truncated)?;
        out.literal(",\"spans\":[")?;
    }
    for (i, span) in diff.spans().iter().take(options.hunks).enumerate() {
        if canceled() { return Err(Failure::canceled()); }
        let kind = match span.kind() { CorrespondenceKind::Equal => "equal", CorrespondenceKind::Changed => "changed", CorrespondenceKind::Unresolved => "unresolved" };
        if options.json {
            if i > 0 { out.literal(",")?; }
            out.literal("{\"kind\":")?; out.quoted(kind)?;
            out.literal(",\"before\":")?; out.range(span.before())?;
            out.literal(",\"after\":")?; out.range(span.after())?;
            if span.kind() != CorrespondenceKind::Equal {
                let old = diff.before_bytes(i).ok_or_else(|| Failure::new("SNAPSHOT_DIFF_RANGE"))?;
                let new = diff.after_bytes(i).ok_or_else(|| Failure::new("SNAPSHOT_DIFF_RANGE"))?;
                out.literal(",\"before_preview_hex\":")?; out.hex(&old[..old.len().min(64)])?;
                out.literal(",\"after_preview_hex\":")?; out.hex(&new[..new.len().min(64)])?;
                out.literal(",\"preview_truncated\":")?; out.boolean(old.len() > 64 || new.len() > 64)?;
            }
            out.literal("}")?;
        } else if span.kind() != CorrespondenceKind::Equal {
            out.literal("  ")?; out.literal(kind)?; out.literal(" before bytes ")?; out.range(span.before())?;
            out.literal(" after bytes ")?; out.range(span.after())?; out.literal("\n")?;
        }
    }
    if options.json { out.literal("]")?; }
    Ok(diff.quality() == ComparisonQuality::Exact && !truncated)
}

fn request(file: u64, revision: u64) -> Result<CaptureRequest, Failure> {
    let file = FileId::new(owner(), file).map_err(|_| Failure::new("SNAPSHOT_DIFF_IDENTITY"))?;
    let revision = SourceRevision::new(owner(), revision).map_err(|_| Failure::new("SNAPSHOT_DIFF_IDENTITY"))?;
    CaptureRequest::new(file, revision).map_err(|_| Failure::new("SNAPSHOT_DIFF_IDENTITY"))
}
fn full_range(out: &mut Output, member: Option<PagedMember<'_>>) -> Result<(), Failure> {
    let member = member.ok_or_else(|| Failure::new("SNAPSHOT_DIFF_MEMBER"))?;
    let range = ByteRange::new(ByteOffset::new(0), ByteOffset::new(member.observed_bytes))
        .map_err(|_| Failure::new("SNAPSHOT_DIFF_RANGE"))?;
    out.range(range)?; Ok(())
}
fn member(out: &mut Output, member: Option<PagedMember<'_>>) -> Result<(), OutputError> {
    let Some(member) = member else { return out.literal("null"); };
    out.literal("{\"ordinal\":")?; out.integer(member.ordinal as u64)?;
    out.literal(",\"observed_bytes\":")?; out.integer(member.observed_bytes)?;
    match member.data {
        PagedMemberData::Captured { digest, .. } => {
            out.literal(",\"captured\":true,\"source_digest\":")?; out.quoted(&digest.to_hex())?;
        }
        PagedMemberData::Unavailable(reason) => {
            out.literal(",\"captured\":false,\"unavailable_reason\":")?; out.quoted(reason)?;
        }
    }
    out.literal("}")
}
