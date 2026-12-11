#![forbid(unsafe_code)]

//! Process arguments belong to fcb-app, never library construction. Workspace
//! traversal and repository rule-file reads each require explicit switches.

use std::{ffi::OsString, path::PathBuf};
use crate::host::atlas_search::{AtlasSearchPathKind, MAX_SEARCH_SCOPE_PATH_BYTES};
use fcb::search::{ParsedQuery, QueryError, QueryGeneration, QueryOptions, SearchMode, UnicodeNormalization};

pub const MAX_ARGUMENTS: usize = 64;
pub const MAX_ARGUMENT_BYTES: usize = 65_536;
pub const MAX_SINGLE_ARGUMENT: usize = 16_384;
pub const MAX_WINDOW_BYTES: usize = 256 * 1024;
pub const MAX_RESULTS: usize = 4096;
pub const MAX_SCAN_BYTES: u64 = 1u64 << 40;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command { Help, Capabilities, Doctor, Inspect, Open, Read, Search, Launch }
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Encoding { Auto, Utf8, Utf16Le, Utf16Be }
impl Encoding {
    pub(crate) fn stream_override(self) -> Option<fcb::search::DetectedEncoding> {
        use fcb::search::DetectedEncoding;
        match self {
            Self::Auto => None,
            Self::Utf8 => Some(DetectedEncoding::Utf8 { has_bom: true }),
            Self::Utf16Le => Some(DetectedEncoding::Utf16Le),
            Self::Utf16Be => Some(DetectedEncoding::Utf16Be),
        }
    }

    pub(crate) fn name(self) -> &'static str {
        self.stream_override().map_or("auto", crate::services::encoding_name)
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Needle { Text(String), Raw(Vec<u8>), Path(String), Query(ParsedQuery), Identifier(String), Regex(String) }
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Arguments {
    pub command: Command, pub json: bool, pub file: Option<PathBuf>, pub stdin: bool,
    /// Explicit versioned NDJSON for continuous named-file/workspace search.
    pub stream: bool,
    /// Opt into bounded discovery interleaved with content search. This route
    /// has its own schema and explicit policy/options, not a frozen manifest.
    pub progressive: bool,
    /// UTF-8 project-relative target, retained for callers of the original parser.
    pub progressive_target: Option<(AtlasSearchPathKind, String)>,
    /// Only populated when the selected scope label cannot be expressed in UTF-8.
    pub progressive_raw_target: Option<(AtlasSearchPathKind, Vec<u8>)>,
    pub offset: u64, pub bytes: usize, pub limit: usize, pub encoding: Encoding,
    pub needle: Option<Needle>, pub workspace: bool, pub include_excluded: bool,
    pub respect_ignores: bool,
    pub max_files: usize, pub max_file_bytes: usize, pub max_total_bytes: usize,
    pub whole_file: bool, pub max_scan_bytes: u64, pub ignore_case: bool,
    /// One invocation-wide transition allowance for continuous regex scans.
    pub max_regex_work: u64,
    /// Continue the admitted literal/expression scan after retained rows fill.
    pub count_all: bool,
    /// Skip observed matches before retaining a bounded whole-file result window.
    pub skip_matches: u64,
}
impl Arguments {
    /// The one admitted directory/file target, regardless of its argument spelling.
    pub fn progressive_target_bytes(&self) -> Option<(AtlasSearchPathKind, &[u8])> {
        self.progressive_raw_target.as_ref().map(|(kind, path)| (*kind, path.as_slice()))
            .or_else(|| self.progressive_target.as_ref().map(|(kind, path)| (*kind, path.as_bytes())))
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArgumentError { Limit, UnknownCommand, UnknownOption, DuplicateOption, MissingValue,
    MissingSource, MultipleSources, InvalidNumber, InvalidEncoding, InvalidNeedle, IncompatibleOptions,
    Query(QueryError), InvalidScopeHex, InvalidScopePath, ProgressivePolicy, ProgressiveOptions, ProgressiveLimits }
impl ArgumentError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Limit => "CLI_ARGUMENT_LIMIT", Self::UnknownCommand => "CLI_UNKNOWN_COMMAND",
            Self::UnknownOption => "CLI_UNKNOWN_OPTION", Self::DuplicateOption => "CLI_DUPLICATE_OPTION",
            Self::MissingValue => "CLI_MISSING_VALUE", Self::MissingSource => "CLI_MISSING_SOURCE",
            Self::MultipleSources => "CLI_MULTIPLE_SOURCES", Self::InvalidNumber => "CLI_INVALID_NUMBER",
            Self::InvalidEncoding => "CLI_INVALID_ENCODING", Self::InvalidNeedle => "CLI_INVALID_NEEDLE",
            Self::IncompatibleOptions => "CLI_INCOMPATIBLE_OPTIONS", Self::Query(error) => error.code(),
            Self::InvalidScopeHex => "CLI_INVALID_SCOPE_HEX",
            Self::InvalidScopePath => "CLI_INVALID_WORKSPACE_SCOPE_PATH",
            Self::ProgressivePolicy => "CLI_PROGRESSIVE_REQUIRES_DISCOVERY_POLICY",
            Self::ProgressiveOptions => "CLI_PROGRESSIVE_UNSUPPORTED_OPTIONS",
            Self::ProgressiveLimits => "CLI_PROGRESSIVE_LIMITS",
        }
    }
}
impl std::fmt::Display for ArgumentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(self.code()) }
}
impl std::error::Error for ArgumentError {}

/// Option values and positional-only paths remain data, not output-mode flags.
pub fn json_requested(args: &[OsString]) -> bool { output_flag_requested(args, "--json") }
pub fn stream_requested(args: &[OsString]) -> bool { output_flag_requested(args, "--stream") }
pub fn progressive_requested(args: &[OsString]) -> bool { output_flag_requested(args, "--progressive") }
fn output_flag_requested(args: &[OsString], flag: &str) -> bool {
    let mut cursor = 0;
    let end = args.len().min(MAX_ARGUMENTS + 1);
    while cursor < end {
        let argument = &args[cursor]; cursor += 1;
        if argument == "--" { break; }
        if argument == flag { return true; }
        if matches!(argument.to_str(), Some("--offset" | "--bytes" | "--limit" | "--encoding" | "--text" | "--raw-hex"
            | "--query" | "--identifier" | "--regex" | "--directory" | "--file" | "--directory-hex" | "--file-hex" | "--skip-matches" | "--path" | "--max-files" | "--max-file-bytes" | "--max-total-bytes" | "--max-scan-bytes" | "--max-regex-work")) { cursor += 1; }
    }
    false
}

/// Excludes argv[0]. Numeric arguments are canonical unsigned decimal.
pub fn parse(args: &[OsString]) -> Result<Arguments, ArgumentError> {
    if args.len() > MAX_ARGUMENTS { return Err(ArgumentError::Limit); }
    let mut total = 0usize;
    for arg in args {
        if arg.len() > MAX_SINGLE_ARGUMENT { return Err(ArgumentError::Limit); }
        total = total.checked_add(arg.len()).ok_or(ArgumentError::Limit)?;
        if total > MAX_ARGUMENT_BYTES { return Err(ArgumentError::Limit); }
    }
    let mut parsed = Arguments { command: Command::Launch, json: false, file: None,
        stdin: false, stream: false, progressive: false, progressive_target: None, progressive_raw_target: None, offset: 0, bytes: 64 * 1024, limit: 100, encoding: Encoding::Auto, needle: None,
        workspace: false, include_excluded: false, respect_ignores: false, max_files: 4096,
        max_file_bytes: 1024 * 1024, max_total_bytes: 32 * 1024 * 1024,
        whole_file: false, max_scan_bytes: 256 * 1024 * 1024, ignore_case: false,
        max_regex_work: fcb::search::regex::DEFAULT_REGEX_TRANSITIONS, count_all: false, skip_matches: 0 };
    if args.is_empty() { return Ok(parsed); }
    let mut start = 1;
    parsed.command = match args[0].to_str() {
        Some("--help" | "-h" | "help") => Command::Help,
        Some("capabilities") => Command::Capabilities,
        Some("doctor") => Command::Doctor,
        Some("inspect") => Command::Inspect,
        Some("open") => Command::Open,
        Some("read") => Command::Read,
        Some("search") => Command::Search,
        Some("--json") => { start = 0; Command::Capabilities },
        Some("index" | "cache" | "trail" | "bench") => return Err(ArgumentError::UnknownCommand),
        _ => { start = 0; Command::Launch },
    };
    let mut seen = 0u32;
    let mut positional_only = false;
    let mut cursor = start;
    while cursor < args.len() {
        let arg = &args[cursor]; cursor += 1;
        if !positional_only && arg == "--" { positional_only = true; continue; }
        let option = if positional_only { None } else { arg.to_str().filter(|s| s.starts_with('-')) };
        if let Some(option) = option {
            let bit = match option {
                "--json" => 1, "--stdin" => 2, "--offset" => 4, "--bytes" => 8,
                "--limit" => 16, "--encoding" => 32, "--text" => 64, "--raw-hex" => 128,
                "--workspace" => 256, "--include-excluded" => 512, "--max-files" => 1024,
                "--max-file-bytes" => 2048, "--max-total-bytes" => 4096, "--path" => 8192,
                "--whole-file" => 16384, "--max-scan-bytes" => 32768, "--respect-ignores" => 65536,
                "--query" => 131072, "--ignore-case" => 262144, "--count-all" => 524288,
                "--identifier" => 1048576, "--stream" => 2097152, "--skip-matches" => 4194304,
                "--progressive" => 8388608,
                "--directory" | "--file" | "--directory-hex" | "--file-hex" => 16777216,
                "--regex" => 33554432,
                "--max-regex-work" => 67108864,
                _ => return Err(ArgumentError::UnknownOption),
            };
            if seen & bit != 0 { return Err(ArgumentError::DuplicateOption); }
            seen |= bit;
            if option == "--json" { parsed.json = true; continue; }
            if option == "--stream" { parsed.stream = true; continue; }
            if option == "--progressive" { parsed.progressive = true; continue; }
            if option == "--stdin" { parsed.stdin = true; continue; }
            if option == "--workspace" { parsed.workspace = true; continue; }
            if option == "--include-excluded" { parsed.include_excluded = true; continue; }
            if option == "--respect-ignores" { parsed.respect_ignores = true; continue; }
            if option == "--whole-file" { parsed.whole_file = true; continue; }
            if option == "--ignore-case" { parsed.ignore_case = true; continue; }
            if option == "--count-all" { parsed.count_all = true; continue; }
            let value = args.get(cursor).ok_or(ArgumentError::MissingValue)?; cursor += 1;
            if matches!(option, "--directory" | "--file" | "--directory-hex" | "--file-hex") {
                let kind = if matches!(option, "--directory" | "--directory-hex") {
                    AtlasSearchPathKind::Directory
                } else { AtlasSearchPathKind::File };
                let path = if option.ends_with("-hex") {
                    if value.len() > 2 * MAX_SEARCH_SCOPE_PATH_BYTES { return Err(ArgumentError::Limit); }
                    hex_bytes(value.to_str().ok_or(ArgumentError::InvalidScopeHex)?, ArgumentError::InvalidScopeHex)?
                } else {
                    if value.len() > MAX_SEARCH_SCOPE_PATH_BYTES { return Err(ArgumentError::Limit); }
                    value.as_encoded_bytes().to_vec()
                };
                match String::from_utf8(path) {
                    Ok(text) => parsed.progressive_target = Some((kind, text)),
                    Err(error) => parsed.progressive_raw_target = Some((kind, error.into_bytes())),
                }
                continue;
            }
            let value = value.to_str().ok_or(ArgumentError::MissingValue)?;
            match option {
                "--offset" => parsed.offset = decimal(value)?,
                "--skip-matches" => parsed.skip_matches = decimal(value)?,
                "--max-regex-work" => parsed.max_regex_work = decimal(value)?,
                "--bytes" => {
                    let value = decimal(value)?;
                    if !(4..=MAX_WINDOW_BYTES as u64).contains(&value) { return Err(ArgumentError::Limit); }
                    parsed.bytes = value as usize;
                }
                "--limit" => {
                    let value = decimal(value)?; if value > MAX_RESULTS as u64 { return Err(ArgumentError::Limit); }
                    parsed.limit = value as usize;
                }
                "--max-files" => {
                    let value = decimal(value)?; if !(1..=65_536).contains(&value) { return Err(ArgumentError::Limit); }
                    parsed.max_files = value as usize;
                }
                "--max-file-bytes" => {
                    let value = decimal(value)?; if value > 1024 * 1024 { return Err(ArgumentError::Limit); }
                    parsed.max_file_bytes = value as usize;
                }
                "--max-total-bytes" => {
                    let value = decimal(value)?; if value > 64 * 1024 * 1024 { return Err(ArgumentError::Limit); }
                    parsed.max_total_bytes = value as usize;
                }
                "--max-scan-bytes" => {
                    let value = decimal(value)?; if value > MAX_SCAN_BYTES { return Err(ArgumentError::Limit); }
                    parsed.max_scan_bytes = value;
                }
                "--encoding" => parsed.encoding = match value {
                    "auto" => Encoding::Auto, "utf8" => Encoding::Utf8,
                    "utf16le" => Encoding::Utf16Le, "utf16be" => Encoding::Utf16Be,
                    _ => return Err(ArgumentError::InvalidEncoding),
                },
                "--text" | "--path" => {
                    if value.is_empty() || parsed.needle.is_some() { return Err(ArgumentError::InvalidNeedle); }
                    parsed.needle = Some(if option == "--path" { Needle::Path(value.to_owned()) } else { Needle::Text(value.to_owned()) });
                }
                "--query" => {
                    if parsed.needle.is_some() { return Err(ArgumentError::InvalidNeedle); }
                    parsed.needle = Some(Needle::Query(ParsedQuery::parse(value).map_err(ArgumentError::Query)?));
                }
                "--regex" => {
                    if value.is_empty() || value.len() > 1024 || parsed.needle.is_some() {
                        return Err(ArgumentError::InvalidNeedle);
                    }
                    parsed.needle = Some(Needle::Regex(value.to_owned()));
                }
                "--identifier" => {
                    if parsed.needle.is_some() { return Err(ArgumentError::InvalidNeedle); }
                    fcb::search::identifier::validate_identifier(value).map_err(|_| ArgumentError::InvalidNeedle)?;
                    parsed.needle = Some(Needle::Identifier(value.to_owned()));
                }
                "--raw-hex" => {
                    if parsed.needle.is_some() { return Err(ArgumentError::InvalidNeedle); }
                    parsed.needle = Some(Needle::Raw(hex_bytes(value, ArgumentError::InvalidNeedle)?));
                }
                _ => return Err(ArgumentError::UnknownOption),
            }
        } else {
            if parsed.file.is_some() { return Err(ArgumentError::MultipleSources); }
            if arg.is_empty() { return Err(ArgumentError::MissingSource); }
            parsed.file = Some(PathBuf::from(arg));
        }
    }
    if parsed.stdin && parsed.file.is_some() { return Err(ArgumentError::MultipleSources); }
    // Progressive Regex retains bounded complete members unless --whole-file
    // explicitly selects continuous matching over the same discovery route.
    let regex = matches!(parsed.needle.as_ref(), Some(Needle::Regex(_)));
    let progressive_regex = regex && parsed.progressive && parsed.workspace && !parsed.whole_file;
    if seen & 67108864 != 0 && (!regex || !parsed.whole_file) {
        return Err(ArgumentError::IncompatibleOptions);
    }
    if regex && (parsed.command != Command::Search || parsed.ignore_case
        || (parsed.progressive || parsed.stream) && !progressive_regex && !parsed.whole_file) {
        return Err(ArgumentError::IncompatibleOptions);
    }
    if parsed.stream && (parsed.json || parsed.command != Command::Search || !parsed.whole_file && !progressive_regex) {
        return Err(ArgumentError::IncompatibleOptions);
    }
    if seen & 4194304 != 0 && (parsed.command != Command::Search
        || !parsed.whole_file && !matches!(parsed.needle.as_ref(), Some(Needle::Regex(_)))) {
        return Err(ArgumentError::IncompatibleOptions);
    }
    // A window boundary is not a token boundary. Whole identifiers use the
    // continuous observation engine, which can establish both boundaries.
    if matches!(parsed.needle.as_ref(), Some(Needle::Identifier(_))) && !parsed.whole_file {
        return Err(ArgumentError::IncompatibleOptions);
    }
    if parsed.count_all && (parsed.command != Command::Search
        || (!parsed.whole_file && !(matches!(parsed.needle.as_ref(), Some(Needle::Text(_) | Needle::Raw(_) | Needle::Regex(_)))
            || (parsed.workspace && matches!(parsed.needle.as_ref(), Some(Needle::Query(_))))))) {
        return Err(ArgumentError::IncompatibleOptions);
    }
    if parsed.respect_ignores && (!parsed.workspace || parsed.include_excluded) { return Err(ArgumentError::IncompatibleOptions); }
    let allows_ignore_case = if parsed.whole_file {
        matches!(parsed.needle.as_ref(), Some(Needle::Text(_) | Needle::Query(_) | Needle::Identifier(_)))
    } else {
        matches!(parsed.needle.as_ref(), Some(Needle::Text(_)))
            || (parsed.workspace && matches!(parsed.needle.as_ref(), Some(Needle::Query(_))))
    };
    if parsed.ignore_case && (parsed.command != Command::Search || !allows_ignore_case) {
        return Err(ArgumentError::IncompatibleOptions);
    }
    if parsed.progressive_target_bytes().is_some() && !parsed.workspace {
        return Err(ArgumentError::ProgressiveOptions);
    }
    if parsed.progressive {
        if parsed.command != Command::Search || !parsed.workspace || !parsed.whole_file && !progressive_regex
            || parsed.stdin || seen & (4 | 8 | 1024 | 2048 | 4096) != 0
            || progressive_regex && seen & 32 != 0 {
            return Err(ArgumentError::ProgressiveOptions);
        }
        if !parsed.respect_ignores && !parsed.include_excluded { return Err(ArgumentError::ProgressivePolicy); }
        let query_bytes = match parsed.needle.as_ref() {
            Some(Needle::Text(text) | Needle::Identifier(text) | Needle::Regex(text)) => text.len(),
            Some(Needle::Query(query)) => query.raw_query.len(),
            Some(Needle::Raw(bytes)) => bytes.len(),
            _ => return Err(ArgumentError::ProgressiveOptions),
        };
        if query_bytes > 1024 || parsed.limit > 256 || (parsed.limit == 0 && !parsed.count_all && !progressive_regex)
            || !(1..=4u64 * 1024 * 1024 * 1024).contains(&parsed.max_scan_bytes)
            || regex && parsed.whole_file && parsed.max_regex_work > crate::host::atlas_stream_search::MAX_ATLAS_STREAM_REGEX_WORK
            || parsed.skip_matches.checked_add(parsed.limit as u64).and_then(|n| n.checked_add(1)).is_none() {
            return Err(ArgumentError::ProgressiveLimits);
        }
    }
    if parsed.whole_file {
        if parsed.command != Command::Search || parsed.stdin || seen & (4 | 8 | 2048 | 4096 | 8192) != 0 {
            return Err(ArgumentError::IncompatibleOptions);
        }
        if parsed.file.is_none() { return Err(ArgumentError::MissingSource); }
        if !matches!(parsed.needle.as_ref(), Some(Needle::Text(_) | Needle::Raw(_) | Needle::Identifier(_) | Needle::Query(_) | Needle::Regex(_))) { return Err(ArgumentError::InvalidNeedle); }
        if matches!(parsed.needle.as_ref(), Some(Needle::Raw(_))) && seen & 32 != 0 { return Err(ArgumentError::IncompatibleOptions); }
        if !parsed.workspace && seen & (512 | 1024) != 0 { return Err(ArgumentError::IncompatibleOptions); }
        return Ok(parsed);
    }
    if seen & 32768 != 0 && !(parsed.workspace && matches!(parsed.needle, Some(Needle::Text(_) | Needle::Query(_) | Needle::Regex(_)))) {
        return Err(ArgumentError::IncompatibleOptions);
    }
    if parsed.workspace {
        if parsed.file.is_none() { return Err(ArgumentError::MissingSource); }
        if !matches!(parsed.command, Command::Inspect | Command::Search)
            || seen & (2 | 4 | 8 | 32 | 128) != 0 { return Err(ArgumentError::IncompatibleOptions); }
        match (&parsed.command, &parsed.needle) {
            (Command::Inspect, None) => {},
            (Command::Search, Some(Needle::Text(text))) if text.len() <= 1024 => {},
            (Command::Search, Some(Needle::Path(path))) if path.len() <= 256 => {},
            (Command::Search, Some(Needle::Query(_))) => {},
            (Command::Search, Some(Needle::Regex(_))) => {},
            _ => return Err(ArgumentError::InvalidNeedle),
        }
        return Ok(parsed);
    }
    if seen & (256 | 512 | 1024 | 2048 | 4096 | 8192 | 65536 | 131072) != 0 { return Err(ArgumentError::IncompatibleOptions); }
    match parsed.command {
        Command::Help | Command::Capabilities | Command::Doctor => {
            if parsed.file.is_some() || seen & !1 != 0 { return Err(ArgumentError::IncompatibleOptions); }
        }
        Command::Launch => { if seen != 0 { return Err(ArgumentError::IncompatibleOptions); } }
        Command::Inspect => {
            if parsed.file.is_none() { return Err(ArgumentError::MissingSource); }
            if seen & !1 != 0 { return Err(ArgumentError::IncompatibleOptions); }
        }
        Command::Open | Command::Read | Command::Search => {
            if parsed.file.is_none() && !parsed.stdin { return Err(ArgumentError::MissingSource); }
            if parsed.command == Command::Search {
                if parsed.needle.is_none() { return Err(ArgumentError::InvalidNeedle); }
            } else if seen & (16 | 64 | 128) != 0 { return Err(ArgumentError::IncompatibleOptions); }
            if parsed.stdin && parsed.offset != 0 { return Err(ArgumentError::IncompatibleOptions); }
            if parsed.offset != 0 && parsed.encoding == Encoding::Auto && !matches!(parsed.needle.as_ref(), Some(Needle::Raw(_))) {
                return Err(ArgumentError::InvalidEncoding);
            }
            if matches!(parsed.needle.as_ref(), Some(Needle::Raw(_))) && seen & 32 != 0 { return Err(ArgumentError::IncompatibleOptions); }
        }
    }
    Ok(parsed)
}

impl Arguments {
    /// Use one declared text mode for anchor, conjunction and exclusion scans.
    /// The existing index detects this mode and falls back when its exact-byte
    /// negative certificates cannot cover case-insensitive comparisons.
    pub(crate) fn text_query_options(&self, generation: QueryGeneration) -> QueryOptions {
        let retained = if self.count_all { self.limit } else { self.limit.max(1) };
        let mut options = QueryOptions::new(generation).with_max_matches(retained);
        options.mode = SearchMode::DecodedText { case_sensitive: !self.ignore_case,
            normalization: UnicodeNormalization::Exact };
        options.max_bytes_scanned = Some(self.max_scan_bytes);
        options
    }
}

pub fn decimal(text: &str) -> Result<u64, ArgumentError> {
    if text.is_empty() || (text.len() > 1 && text.starts_with('0')) { return Err(ArgumentError::InvalidNumber); }
    let mut result = 0u64;
    for byte in text.bytes() {
        if !byte.is_ascii_digit() { return Err(ArgumentError::InvalidNumber); }
        result = result.checked_mul(10).and_then(|n| n.checked_add(u64::from(byte - b'0'))).ok_or(ArgumentError::InvalidNumber)?;
    }
    Ok(result)
}
pub(crate) fn hex_bytes(text: &str, invalid: ArgumentError) -> Result<Vec<u8>, ArgumentError> {
    if text.is_empty() || text.len() % 2 != 0 { return Err(invalid); }
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(text.len() / 2).map_err(|_| ArgumentError::Limit)?;
    let digit = |c: u8| match c {
        b'0'..=b'9' => Ok(c - b'0'), b'a'..=b'f' => Ok(c - b'a' + 10),
        b'A'..=b'F' => Ok(c - b'A' + 10), _ => Err(invalid),
    };
    for pair in text.as_bytes().chunks_exact(2) { bytes.push((digit(pair[0])? << 4) | digit(pair[1])?); }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn args(values: &[&str]) -> Vec<OsString> { values.iter().map(OsString::from).collect() }
    #[test]
    fn regex_is_an_explicit_retained_query_mode_with_unambiguous_values() {
        for source in [vec!["search", "file", "--regex", "a(b|c)+", "--json"],
            vec!["search", "--stdin", "--regex", "a+", "--count-all", "--limit", "0"],
            vec!["search", "root", "--workspace", "--regex", "a+", "--max-scan-bytes", "16"],
            vec!["search", "--stdin", "--regex", "a+", "--skip-matches", "18446744073709551615"]] {
            assert!(matches!(parse(&args(&source)).unwrap().needle, Some(Needle::Regex(_))));
        }
        for suffix in [vec!["--ignore-case"], vec!["--progressive"],
            vec!["--stream"], vec!["--text", "x"],
            vec!["--query", "x"], vec!["--identifier", "x"], vec!["--raw-hex", "78"]] {
            let mut input = args(&["search", "file", "--regex", "a+"]);
            input.extend(args(&suffix));
            assert!(parse(&input).is_err(), "{suffix:?}");
        }
        for command in ["read", "open", "inspect", "capabilities", "doctor", "help"] {
            assert!(parse(&args(&[command, "file", "--regex", "a+"])).is_err(), "{command}");
        }
        assert!(parse(&args(&["search", "file", "--regex", ""])).is_err());
        for flag in ["--json", "--stream", "--progressive"] {
            let input = args(&["search", "file", "--regex", flag]);
            assert!(!json_requested(&input));
            assert!(!stream_requested(&input));
            assert!(!progressive_requested(&input));
            assert_eq!(parse(&input).unwrap().needle, Some(Needle::Regex(flag.to_owned())));
        }
    }
    #[test]
    fn whole_file_regex_uses_continuous_scan_options_without_implicit_capture_fallback() {
        for scope in [vec!["file"], vec!["root", "--workspace"]] {
            for output in ["--json", "--stream"] {
                let mut input = args(&["search"]);
                input.extend(args(&scope));
                input.extend(args(&["--whole-file", "--regex", r"\bid[0-9]{2,4}\b", "--count-all",
                    "--limit", "0", "--skip-matches", "9007199254740993", "--max-regex-work", "9007199254740993",
                    "--encoding", "utf16be", output]));
                let parsed = parse(&input).unwrap();
                assert!(parsed.whole_file && parsed.count_all);
                assert_eq!(parsed.stream, output == "--stream");
                assert_eq!(parsed.limit, 0);
                assert_eq!(parsed.skip_matches, 9_007_199_254_740_993);
                assert_eq!(parsed.max_regex_work, 9_007_199_254_740_993);
                assert!(matches!(parsed.needle, Some(Needle::Regex(_))));
            }
        }
        for suffix in [vec!["--ignore-case"], vec!["--offset", "0"], vec!["--bytes", "16"],
            vec!["--progressive", "--respect-ignores"]] {
            let mut input = args(&["search", "file", "--whole-file", "--regex", "id[0-9]{2}"]);
            input.extend(args(&suffix));
            assert!(parse(&input).is_err(), "{suffix:?}");
        }
        for input in [vec!["search", "file", "--regex", "a", "--max-regex-work", "1"],
            vec!["search", "file", "--whole-file", "--text", "a", "--max-regex-work", "1"],
            vec!["search", "file", "--whole-file", "--regex", "a", "--max-regex-work", "18446744073709551616"]] {
            assert!(parse(&args(&input)).is_err(), "{input:?}");
        }
        let zero = parse(&args(&["search", "file", "--whole-file", "--regex", "a", "--max-regex-work", "0"])).unwrap();
        assert_eq!(zero.max_regex_work, 0);
        let data = args(&["search", "file", "--whole-file", "--regex", "a", "--max-regex-work", "--stream"]);
        assert!(!stream_requested(&data));
        assert_eq!(parse(&data), Err(ArgumentError::InvalidNumber));
    }
    #[test]
    fn progressive_output_is_explicit_and_only_for_continuous_file_search() {
        for source in [vec!["search", "file.rs", "--whole-file", "--text", "x", "--stream"],
            vec!["search", "root", "--workspace", "--whole-file", "--raw-hex", "ff", "--stream"]] {
            let parsed = parse(&args(&source)).unwrap();
            assert!(parsed.stream && !parsed.json);
        }
        for source in [vec!["search", "file.rs", "--text", "x", "--stream"],
            vec!["search", "file.rs", "--whole-file", "--text", "x", "--stream", "--json"],
            vec!["search", "--stdin", "--whole-file", "--text", "x", "--stream"],
            vec!["read", "file.rs", "--stream"], vec!["capabilities", "--stream"],
            vec!["search", "file.rs", "--whole-file", "--text", "x", "--stream", "--stream"]] {
            assert!(parse(&args(&source)).is_err(), "{source:?}");
        }
        let literal = args(&["search", "file.rs", "--whole-file", "--text", "--stream"]);
        assert!(!stream_requested(&literal));
        assert!(!parse(&literal).unwrap().stream);
        let path = args(&["search", "--whole-file", "--text", "x", "--", "--stream"]);
        assert!(!stream_requested(&path));
        assert!(!parse(&path).unwrap().stream);
        assert!(!stream_requested(&args(&["search", "file.rs", "--identifier", "--stream"])));
    }

    #[test]
    fn progressive_catalog_search_requires_its_explicit_scope_and_policy() {
        for policy in ["--respect-ignores", "--include-excluded"] {
            let base = ["search", "root", "--workspace", "--whole-file", "--progressive", policy];
            for (mode, value) in [("--text", "needle"), ("--identifier", "needle"),
                ("--query", "needle required -forbidden path:src lang:rust"), ("--raw-hex", "00ff")] {
                let mut input = args(&base); input.extend(args(&[mode, value, "--count-all", "--limit", "256",
                    "--skip-matches", "9007199254740993", "--max-scan-bytes", "4294967296", "--stream"]));
                let parsed = parse(&input).unwrap();
                assert!(parsed.progressive && parsed.stream);
                assert_eq!(parsed.respect_ignores, policy == "--respect-ignores");
                assert_eq!(parsed.include_excluded, policy == "--include-excluded");
                assert_eq!(parsed.skip_matches, 9_007_199_254_740_993);
                assert_eq!(parsed.max_scan_bytes, 4u64 * 1024 * 1024 * 1024);
            }
        }
        assert_eq!(parse(&args(&["search", "root", "--workspace", "--whole-file", "--progressive", "--text", "x"])),
            Err(ArgumentError::ProgressivePolicy));
        assert_eq!(parse(&args(&["search", "root", "--workspace", "--whole-file", "--progressive", "--text", "x",
            "--respect-ignores", "--include-excluded"])), Err(ArgumentError::IncompatibleOptions));
        for input in [vec!["search", "root", "--whole-file", "--progressive", "--text", "x"],
            vec!["search", "root", "--workspace", "--progressive", "--text", "x"],
            vec!["inspect", "root", "--workspace", "--progressive"], vec!["--progressive", "root"]] {
            assert!(parse(&args(&input)).is_err(), "{input:?}");
        }
    }

    #[test]
    fn progressive_regex_uses_complete_member_limits_without_claiming_streaming_whole_files() {
        for policy in ["--respect-ignores", "--include-excluded"] {
            let base = ["search", "root", "--workspace", "--progressive", policy, "--regex", "a(b|c)+"];
            for output in ["--json", "--stream"] {
                let mut input = args(&base);
                input.extend(args(&["--directory", "src", "--limit", "0", "--skip-matches", "9007199254740993", output]));
                let parsed = parse(&input).unwrap();
                assert!(parsed.progressive && !parsed.whole_file);
                assert_eq!(parsed.stream, output == "--stream");
                assert_eq!(parsed.limit, 0, "regex always counts admitted members");
                assert_eq!(parsed.skip_matches, 9_007_199_254_740_993);
            }
            for suffix in [vec!["--ignore-case"], vec!["--max-files", "100"],
                vec!["--max-file-bytes", "1"], vec!["--max-total-bytes", "1"], vec!["--offset", "0"],
                vec!["--bytes", "4"], vec!["--encoding", "auto"], vec!["--stdin"],
                vec!["--json", "--stream"], vec!["--limit", "257"], vec!["--max-scan-bytes", "4294967297"]] {
                let mut input = args(&base); input.extend(args(&suffix));
                assert!(parse(&input).is_err(), "{suffix:?}");
            }
        }
        assert_eq!(parse(&args(&["search", "root", "--workspace", "--progressive", "--regex", "a+"])),
            Err(ArgumentError::ProgressivePolicy));
    }

    #[test]
    fn progressive_continuous_regex_is_explicit_and_preserves_work_encoding_and_window_options() {
        for policy in ["--respect-ignores", "--include-excluded"] {
            let base = ["search", "root", "--workspace", "--whole-file", "--progressive", policy,
                "--regex", "id[0-9]{1,8}"];
            for output in ["--json", "--stream"] {
                for encoding in ["auto", "utf8", "utf16le", "utf16be"] {
                    for work in ["0", "67108864", "1073741824"] {
                        let mut input = args(&base);
                        input.extend(args(&["--directory", "src", "--encoding", encoding, "--count-all",
                            "--limit", "0", "--skip-matches", "9007199254740993", "--max-regex-work", work, output]));
                        let parsed = parse(&input).unwrap();
                        assert!(parsed.progressive && parsed.whole_file && parsed.count_all);
                        assert_eq!(parsed.encoding.name(), encoding);
                        assert_eq!(parsed.max_regex_work.to_string(), work);
                        assert_eq!(parsed.skip_matches, 9_007_199_254_740_993);
                        assert_eq!(parsed.limit, 0);
                        assert_eq!(parsed.stream, output == "--stream");
                    }
                }
            }
            for suffix in [vec!["--ignore-case"], vec!["--max-regex-work", "1073741825"],
                vec!["--limit", "0"], vec!["--max-files", "1"], vec!["--max-file-bytes", "1"],
                vec!["--max-total-bytes", "1"], vec!["--offset", "0"], vec!["--bytes", "4"]] {
                let mut input = args(&base); input.extend(args(&suffix));
                assert!(parse(&input).is_err(), "{suffix:?}");
            }
        }
        assert!(parse(&args(&["search", "root", "--workspace", "--progressive", "--respect-ignores",
            "--regex", "a+", "--max-regex-work", "1"])).is_err());
    }

    #[test]
    fn progressive_mode_rejects_frozen_or_unsupported_semantics_instead_of_ignoring_them() {
        let base = ["search", "root", "--workspace", "--whole-file", "--progressive", "--respect-ignores", "--text", "x"];
        for option in [vec!["--max-files", "65536"],
            vec!["--include-excluded"], vec!["--max-file-bytes", "0"], vec!["--max-total-bytes", "0"],
            vec!["--offset", "0"], vec!["--bytes", "4"]] {
            let mut input = args(&base); input.extend(args(&option));
            assert!(parse(&input).is_err(), "{option:?}");
        }
        for option in [vec!["--limit", "0"], vec!["--limit", "257"], vec!["--max-scan-bytes", "0"],
            vec!["--max-scan-bytes", "4294967297"], vec!["--skip-matches", "18446744073709551615"]] {
            let mut input = args(&base); input.extend(args(&option));
            assert_eq!(parse(&input), Err(ArgumentError::ProgressiveLimits), "{option:?}");
        }
        let mut query = args(&base[..6]); query.extend(["--raw-hex".into(), "ff".repeat(1025).into()]);
        assert_eq!(parse(&query), Err(ArgumentError::ProgressiveLimits));
        let mut query = args(&base[..6]); query.extend(["--text".into(), "x".repeat(1025).into()]);
        assert_eq!(parse(&query), Err(ArgumentError::ProgressiveLimits));
        let literal = args(&["search", "file", "--whole-file", "--text", "--progressive"]);
        assert!(!progressive_requested(&literal) && !parse(&literal).unwrap().progressive);
        let path = args(&["search", "--whole-file", "--text", "x", "--", "--progressive"]);
        assert!(!progressive_requested(&path) && !parse(&path).unwrap().progressive);
    }

    #[test]
    fn progressive_raw_needles_count_original_bytes_and_keep_text_options_incompatible() {
        let base = ["search", "root", "--workspace", "--whole-file", "--progressive", "--respect-ignores"];
        let mut input = args(&base);
        input.extend(["--raw-hex".into(), "00Ff".repeat(512).into()]);
        assert_eq!(parse(&input).unwrap().needle, Some(Needle::Raw([0, 255].repeat(512))));
        for suffix in [vec!["--ignore-case"], vec!["--encoding", "utf16le"],
            vec!["--encoding", "auto"], vec!["--text", "ff"]] {
            let mut invalid = input.clone(); invalid.extend(args(&suffix));
            assert!(parse(&invalid).is_err(), "{suffix:?}");
        }
        for hex in ["", "f", "xz", "00 ff"] {
            let mut invalid = args(&base); invalid.extend(args(&["--raw-hex", hex]));
            assert_eq!(parse(&invalid), Err(ArgumentError::InvalidNeedle), "{hex:?}");
        }
    }

    #[test]
    fn no_machine_request_can_silently_open_the_gui() {
        assert_eq!(parse(&[]).unwrap().command, Command::Launch);
        assert_eq!(parse(&args(&["--json"])).unwrap().command, Command::Capabilities);
        assert_eq!(parse(&args(&["open", "file.rs", "--json"])).unwrap().command, Command::Open);
        assert!(parse(&args(&["index", "root", "--json"])).is_err());
    }
    #[test]
    fn delimiter_and_raw_paths_survive_parsing() {
        let parsed = parse(&args(&["read", "--json", "--", "--file with spaces.rs"])).unwrap();
        assert_eq!(parsed.file.unwrap(), PathBuf::from("--file with spaces.rs"));
        assert!(!json_requested(&args(&["read", "--", "--json"])));
        #[cfg(unix)] {
            use std::os::unix::ffi::OsStringExt;
            let native = OsString::from_vec(vec![b'a', 0xff, b'.', b'r', b's']);
            let parsed = parse(&[OsString::from("read"), native.clone()]).unwrap();
            assert_eq!(parsed.file.unwrap().into_os_string(), native);
        }
    }
    #[test]
    fn full_width_decimal_does_not_round_or_wrap() {
        for value in [0, 1, (1u64 << 53) - 1, (1u64 << 53) + 1, u64::MAX] { assert_eq!(decimal(&value.to_string()), Ok(value)); }
        for invalid in ["", "00", "01", "-1", "+1", "1e3", "1.0", " 1", "18446744073709551616"] {
            assert_eq!(decimal(invalid), Err(ArgumentError::InvalidNumber));
        }
    }
    #[test]
    fn duplicated_conflicting_and_excessive_options_fail_before_io() {
        for values in [vec!["read", "a", "--bytes", "4", "--bytes", "5"],
            vec!["search", "a", "--text", "x", "--raw-hex", "ff"], vec!["read", "a", "--stdin"],
            vec!["read", "a", "--bytes", "262145"], vec!["read", "a", "--offset", "100"],
            vec!["search", "a", "--text", ""], vec!["inspect", "a", "--offset", "0"], vec!["read", "a", "--encoding", "latin1"]] {
            assert!(parse(&args(&values)).is_err(), "{values:?}");
        }
        assert_eq!(parse(&vec![OsString::from("a"); 65]), Err(ArgumentError::Limit));
    }
    #[test]
    fn search_modes_are_explicit_and_hex_accepts_arbitrary_bytes() {
        let query = parse(&args(&["search", "--raw-hex", "00Ff", "--offset", "9007199254740993", "file"])).unwrap();
        assert_eq!(query.needle, Some(Needle::Raw(vec![0, 255]))); assert_eq!(query.offset, (1u64 << 53) + 1);
        let text = parse(&args(&["search", "--stdin", "--text", "héllo world", "--encoding", "utf16le"])).unwrap();
        assert_eq!(text.needle, Some(Needle::Text("héllo world".to_owned())));
        for invalid in ["f", "gg", ""] { assert!(hex_bytes(invalid, ArgumentError::InvalidNeedle).is_err()); }
    }
    #[test]
    fn literal_query_switches_cannot_change_output_mode() {
        let raw = args(&["search", "--stdin", "--text", "--json"]);
        assert!(!parse(&raw).unwrap().json); assert!(!json_requested(&raw));
        assert!(json_requested(&args(&["search", "--stdin", "--text", "--json", "--json"])));
        assert!(!json_requested(&args(&["read", "--encoding", "--json"])));
        assert!(json_requested(&args(&["read", "--encoding", "--json", "--json"])));
    }
    #[test]
    fn workspace_scope_is_explicit_and_cannot_mix_with_window_or_stdin_semantics() {
        let good = parse(&args(&["search", "root", "--workspace", "--path", "foo", "--max-files", "100", "--include-excluded"])).unwrap();
        assert!(good.workspace && good.include_excluded); assert_eq!(good.max_files, 100);
        for input in [vec!["search", "root", "--path", "foo"], vec!["read", "root", "--workspace"],
            vec!["search", "root", "--workspace", "--text", "x", "--bytes", "8"],
            vec!["search", "root", "--workspace", "--raw-hex", "ff"], vec!["inspect", "root", "--include-excluded"],
            vec!["search", "root", "--workspace", "--text", "x", "--path", "y"], vec!["inspect", "root", "--workspace", "--max-files", "0"]] {
            assert!(parse(&args(&input)).is_err(), "{input:?}");
        }
        assert!(!json_requested(&args(&["search", "root", "--workspace", "--path", "--json"])));
    }
    #[test]
    fn match_offsets_are_explicit_whole_file_options_and_preserve_u64_precision() {
        for (option, needle) in [("--text", "needle"), ("--raw-hex", "ff"),
            ("--identifier", "needle"), ("--query", "needle required -forbidden")] {
            for scope in [false, true] {
                let mut input = vec!["search", "source", "--whole-file", option, needle,
                    "--skip-matches", "9007199254740993", "--limit", "2"];
                if scope { input.push("--workspace"); }
                let parsed = parse(&args(&input)).unwrap();
                assert_eq!(parsed.skip_matches, 9_007_199_254_740_993);
                assert_eq!(parsed.limit, 2);
            }
        }
        let maximum = parse(&args(&["search", "source", "--whole-file", "--text", "x",
            "--skip-matches", "18446744073709551615", "--stream"])).unwrap();
        assert_eq!(maximum.skip_matches, u64::MAX);
        for input in [vec!["search", "source", "--text", "x", "--skip-matches", "0"],
            vec!["search", "root", "--workspace", "--text", "x", "--skip-matches", "1"],
            vec!["inspect", "source", "--skip-matches", "0"],
            vec!["search", "source", "--whole-file", "--text", "x", "--skip-matches", "1", "--skip-matches", "2"],
            vec!["search", "source", "--whole-file", "--text", "x", "--skip-matches", "-1"],
            vec!["search", "source", "--whole-file", "--text", "x", "--skip-matches", "18446744073709551616"]] {
            assert!(parse(&args(&input)).is_err(), "{input:?}");
        }
        let value = args(&["search", "source", "--whole-file", "--text", "x", "--skip-matches", "--stream"]);
        assert!(!stream_requested(&value));
        let value = args(&["search", "source", "--whole-file", "--text", "x", "--skip-matches", "--json"]);
        assert!(!json_requested(&value));
        let literal = parse(&args(&["search", "source", "--whole-file", "--text", "--skip-matches"])).unwrap();
        assert_eq!(literal.needle, Some(Needle::Text("--skip-matches".into())));
        assert_eq!(literal.skip_matches, 0);
    }

    #[test]
    fn whole_file_search_has_explicit_nonconflicting_io_admission() {
        let options = parse(&args(&["search", "file", "--whole-file", "--text", "needle", "--max-scan-bytes", "4294967297"])).unwrap();
        assert!(options.whole_file); assert_eq!(options.max_scan_bytes, 4_294_967_297);
        assert!(parse(&args(&["search", "root", "--workspace", "--whole-file", "--raw-hex", "ff"])).is_ok());
        for input in [vec!["search", "file", "--whole-file", "--text", "x", "--offset", "0"],
            vec!["search", "file", "--text", "x", "--max-scan-bytes", "10"], vec!["search", "--stdin", "--whole-file", "--text", "x"],
            vec!["search", "root", "--workspace", "--whole-file", "--path", "x"],
            vec!["search", "root", "--workspace", "--whole-file", "--text", "x", "--max-file-bytes", "10"],
            vec!["inspect", "root", "--whole-file"], vec!["search", "file", "--whole-file", "--raw-hex", "ff", "--encoding", "utf8"]] {
            assert!(parse(&args(&input)).is_err(), "{input:?}");
        }
        assert!(!json_requested(&args(&["search", "file", "--whole-file", "--text", "--json"])));
    }
    #[test]
    fn count_all_is_explicit_for_admitted_literal_and_expression_scopes() {
        let counted = parse(&args(&["search", "root", "--workspace", "--whole-file",
            "--text", "needle", "--count-all", "--limit", "0"])).unwrap();
        assert!(counted.count_all && counted.whole_file);
        assert_eq!(counted.limit, 0);
        let ordinary = parse(&args(&["search", "file", "--whole-file", "--text", "needle"])).unwrap();
        assert!(!ordinary.count_all);
        let literal = parse(&args(&["search", "file", "--whole-file", "--text", "--count-all"])).unwrap();
        assert!(!literal.count_all);
        assert_eq!(literal.needle, Some(Needle::Text("--count-all".to_owned())));
        for input in [vec!["search", "root", "--workspace", "--path", "x", "--count-all"],
            vec!["search", "file", "--whole-file", "--text", "x", "--count-all", "--count-all"],
            vec!["inspect", "file", "--count-all"],
            vec!["search", "file", "--whole-file", "--path", "x", "--count-all"],
            vec!["search", "file", "--whole-file", "--raw-hex", "78", "--count-all", "--ignore-case"]] {
            assert!(parse(&args(&input)).is_err(), "{input:?}");
        }
        for input in [vec!["search", "file", "--text", "x", "--count-all", "--limit", "0"],
            vec!["search", "--stdin", "--text", "x", "--count-all", "--limit", "0"],
            vec!["search", "file", "--raw-hex", "78", "--count-all", "--limit", "0"],
            vec!["search", "--stdin", "--raw-hex", "78", "--count-all", "--limit", "0"]] {
            let counted = parse(&args(&input)).unwrap();
            assert!(counted.count_all && !counted.whole_file && !counted.workspace);
            assert_eq!(counted.limit, 0);
        }
        for mode in ["--text", "--query"] {
            let counted = parse(&args(&["search", "root", "--workspace", mode,
                "needle", "--count-all", "--ignore-case", "--limit", "0"])).unwrap();
            assert!(counted.count_all && !counted.whole_file);
            assert_eq!(counted.text_query_options(crate::generation()).max_matches, 0);
        }
        let ordinary = parse(&args(&["search", "root", "--workspace", "--text", "needle", "--limit", "0"])).unwrap();
        assert_eq!(ordinary.text_query_options(crate::generation()).max_matches, 1);
    }
    #[test]
    fn repository_rule_permission_is_explicit_and_not_a_query_value() {
        assert!(parse(&args(&["inspect", "root", "--workspace", "--respect-ignores"])).unwrap().respect_ignores);
        assert!(parse(&args(&["search", "root", "--workspace", "--whole-file", "--text", "x", "--respect-ignores"])).unwrap().respect_ignores);
        let data = parse(&args(&["search", "root", "--workspace", "--text", "--respect-ignores"])).unwrap();
        assert!(!data.respect_ignores);
        for input in [vec!["inspect", "file", "--respect-ignores"],
            vec!["inspect", "root", "--workspace", "--respect-ignores", "--include-excluded"],
            vec!["inspect", "root", "--workspace", "--respect-ignores", "--respect-ignores"]] {
            assert!(parse(&args(&input)).is_err());
        }
    }
    #[test]
    fn expressions_are_explicit_and_retain_parser_error_codes() {
        let parsed = parse(&args(&["search", "root", "--workspace", "--query", "\"pub fn\" Result -unsafe lang:rust", "--max-scan-bytes", "100"])).unwrap();
        let Some(Needle::Query(query)) = parsed.needle else { panic!("expression expected") };
        assert_eq!(query.primary_needle, "pub fn"); assert_eq!(query.conjunction_terms, ["Result"]);
        assert_eq!(parse(&args(&["search", "root", "--workspace", "--query", "\"broken"])), Err(ArgumentError::Query(QueryError::SyntaxError)));
        assert_eq!(parse(&args(&["search", "root", "--workspace", "--query", "regex:.*"])), Err(ArgumentError::Query(QueryError::RegexUnqualified)));
        assert!(!json_requested(&args(&["search", "root", "--workspace", "--query", "--json"])));
    }
    #[test]
    fn expressions_do_not_change_literal_or_partial_file_semantics() {
        let parsed = parse(&args(&["search", "root", "--workspace", "--text", "needle -forbidden"])).unwrap();
        assert_eq!(parsed.needle, Some(Needle::Text("needle -forbidden".to_owned())));
        for input in [vec!["search", "root", "--workspace", "--query", "x", "--text", "y"],
            vec!["search", "root", "--workspace", "--text", "x", "--query", "y"],
            vec!["search", "file", "--query", "x"], vec!["search", "--stdin", "--query", "x"],
            vec!["inspect", "root", "--workspace", "--query", "x"]] {
            assert!(parse(&args(&input)).is_err(), "{input:?}");
        }
    }
    #[test]
    fn whole_file_expressions_keep_stream_budgets_and_literal_modes_distinct() {
        for input in [
            vec!["search", "file.rs", "--whole-file", "--query", "anchor required -forbidden"],
            vec!["search", "root", "--workspace", "--whole-file", "--query", "anchor required path:src lang:rust",
                "--ignore-case", "--count-all", "--limit", "0", "--max-scan-bytes", "4294967297"],
            vec!["search", "file", "--whole-file", "--query", "anchor", "--encoding", "utf16le"],
        ] {
            let parsed = parse(&args(&input)).unwrap();
            assert!(parsed.whole_file);
            assert!(matches!(parsed.needle, Some(Needle::Query(_))));
        }
        for input in [
            vec!["search", "--stdin", "--whole-file", "--query", "anchor"],
            vec!["search", "file", "--whole-file", "--query", "anchor", "--offset", "0"],
            vec!["search", "file", "--whole-file", "--query", "anchor", "--bytes", "16"],
            vec!["search", "root", "--workspace", "--whole-file", "--query", "anchor", "--max-total-bytes", "10"],
            vec!["search", "file", "--whole-file", "--query", "anchor", "--raw-hex", "61"],
            vec!["search", "file", "--whole-file", "--query", "anchor", "--identifier", "name"],
        ] {
            assert!(parse(&args(&input)).is_err(), "{input:?}");
        }
        assert_eq!(parse(&args(&["search", "file", "--whole-file", "--query", "regex:.*"])),
            Err(ArgumentError::Query(QueryError::RegexUnqualified)));
    }
    #[test]
    fn case_insensitive_search_is_explicit_for_text_in_each_admitted_scope() {
        for kind in ["--text", "--query"] {
            let options = parse(&args(&["search", "root", "--workspace", kind, "ÄPFEL", "--ignore-case",
                "--max-scan-bytes", "123"])).unwrap();
            assert!(options.ignore_case); assert_eq!(options.max_scan_bytes, 123);
        }
        for input in [vec!["search", "file", "--whole-file", "--text", "ÄPFEL", "--ignore-case"],
            vec!["search", "root", "--workspace", "--whole-file", "--text", "ÄPFEL", "--ignore-case"],
            vec!["search", "file", "--whole-file", "--text", "ÄPFEL", "--ignore-case", "--count-all", "--limit", "0"],
            vec!["search", "file", "--whole-file", "--text", "ÄPFEL", "--ignore-case", "--encoding", "utf16le"]] {
            let options = parse(&args(&input)).unwrap();
            assert!(options.ignore_case && options.whole_file);
        }
        let literal = parse(&args(&["search", "root", "--workspace", "--text", "--ignore-case"])).unwrap();
        assert!(!literal.ignore_case);
        assert_eq!(literal.needle, Some(Needle::Text("--ignore-case".to_owned())));
        for input in [vec!["search", "file", "--text", "x", "--ignore-case"],
            vec!["search", "--stdin", "--text", "x", "--ignore-case"],
            vec!["search", "file", "--text", "x", "--ignore-case", "--count-all", "--limit", "0"],
            vec!["search", "file", "--text", "x", "--ignore-case", "--offset", "10", "--encoding", "utf16be"]] {
            let options = parse(&args(&input)).unwrap();
            assert!(options.ignore_case && !options.whole_file && !options.workspace);
        }
        for input in [vec!["search", "file", "--raw-hex", "78", "--ignore-case"],
            vec!["search", "--stdin", "--raw-hex", "78", "--ignore-case"],
            vec!["search", "file", "--whole-file", "--raw-hex", "78", "--ignore-case"],
            vec!["search", "root", "--workspace", "--whole-file", "--raw-hex", "78", "--ignore-case"],
            vec!["search", "root", "--workspace", "--path", "x", "--ignore-case"],
            vec!["inspect", "root", "--workspace", "--ignore-case"],
            vec!["search", "root", "--workspace", "--text", "x", "--ignore-case", "--ignore-case"],
            vec!["search", "root", "--workspace", "--path", "x", "--max-scan-bytes", "8"]] {
            assert!(parse(&args(&input)).is_err(), "{input:?}");
        }
    }

}
