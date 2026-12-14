#![forbid(unsafe_code)]

//! Bounded, first-party regular-expression search over exact decoded source.
//!
//! The version-one repertoire is case-sensitive Unicode scalar matching. It supports
//! literals, `.`, classes/ranges/negation, groups (including `(?:...)`), alternation,
//! `*`, `+`, `?`, bounded counts `{m}`/`{m,n}`/`{m,}`, and
//! ASCII `\d`, `\w`, `\s` classes (including their uppercase complements).
//! By default `^`/`$` denote complete-input boundaries and dot excludes LF.
//! `(?m)` makes `^`/`$` also recognize LF line boundaries; `(?s)` lets dot
//! include LF. Flags combine as `(?ms)` and may repeat idempotently. They apply
//! to following syntax in the enclosing group; `(?-s)` disables a flag and
//! `(?m-s:...)` scopes changes. Group ends restore their parent's settings.
//! `\A`/`\z` always denote complete-input boundaries. `\b`/`\B` assert ASCII
//! word/nonword boundaries, using the same word repertoire as `\w`.
//! Escapes include `\n`, `\r`, `\t`, `\f`, `\v`, `\0` and literal punctuation.
//! Other flags, lookaround, backreferences, lazy repetitions and unknown escapes
//! are rejected rather than interpreted as a different expression.
//!
//! Matches are leftmost-longest and nonoverlapping. Nullable whole patterns and
//! repetitions of nullable operands are rejected. The latter keeps the NFA's
//! epsilon graph acyclic. Reverse dynamic programming visits each instruction
//! once per input scalar, records one endpoint per decoded byte, then enumerates
//! matches forward. Greedy alternatives never restart a scan or backtrack.
//! A byte, transition or cancellation cutoff exposes no tentative suffix hits.
//! Returned matches contain ranges only, so an unbounded-width expression cannot
//! allocate a string for every matched source range.
//! Checked state-cost admission includes every expanded repetition, split,
//! assertion and final accepting state before any repeated NFA predicates are
//! copied. Erased zero-count subtrees consume no compiled-state budget.
//!
//! Complete-capture scans admit the full repertoire within the source limit.
//! [`RegexStreamCursor`] also searches arbitrarily long continuous observations
//! for patterns with a proven finite consumed width. It preserves exact scalar
//! provenance, publishes only finalized prefix matches, and distinguishes true
//! EOF from read boundaries, pauses and incomplete work.

mod capture;
mod finite_capture;
mod collection;
mod engine;
mod manifest;
mod parser;
mod stream;

use fcb_core::{ByteRange, DecodedUtf8Range};
use std::sync::Arc;
pub use capture::{regex_workspace_bytes, scan_regex_capture};
pub use finite_capture::{regex_finite_workspace_bytes, scan_regex_finite_capture,
    MAX_REGEX_FINITE_CAPTURE_BYTES};
pub use collection::{RegexAccumulator, RegexCollectionStats, RegexMemberResult};
pub use engine::scan_regex_text;
pub use stream::{RegexStreamCursor, REGEX_STREAM_WORKSPACE_BYTES};
pub use manifest::{ManifestRegexQuery, RegexManifestReport, RegexQueryError,
    RegexQueryHit, RegexQueryPlan, RegexQueryState, RegexIncompleteFile,
    MAX_REGEX_QUERY_STEP_FILES};

pub const MAX_REGEX_SOURCE_BYTES: usize = 1024 * 1024;
pub const MAX_REGEX_PATTERN_BYTES: usize = 1024;
pub const MAX_REGEX_STATES: usize = 256;
pub const MAX_REGEX_MATCHES: usize = 4096;
pub const DEFAULT_REGEX_TRANSITIONS: u64 = 64 * 1024 * 1024;
/// Reserve before compiling: parser, instructions, class copies, DFS stacks and
/// transient vector-growth overlap are bounded independently of source length.
pub const REGEX_PATTERN_WORKSPACE_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum RegexError {
    EmptyPattern, PatternTooLong, Syntax, UnsupportedSyntax, StateLimit,
    NestingLimit, NullablePattern, NullableRepetition, InvalidOptions,
    AllocationFailed, InvalidRange, UnboundedMatch,
}
impl RegexError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::EmptyPattern => "REGEX_EMPTY",
            Self::PatternTooLong => "REGEX_PATTERN_TOO_LONG",
            Self::Syntax => "REGEX_SYNTAX",
            Self::UnsupportedSyntax => "REGEX_UNSUPPORTED_SYNTAX",
            Self::StateLimit => "REGEX_STATE_LIMIT",
            Self::NestingLimit => "REGEX_NESTING_LIMIT",
            Self::NullablePattern => "REGEX_NULLABLE_PATTERN",
            Self::NullableRepetition => "REGEX_NULLABLE_REPETITION",
            Self::InvalidOptions => "REGEX_INVALID_OPTIONS",
            Self::AllocationFailed => "REGEX_ALLOCATION_FAILED",
            Self::InvalidRange => "REGEX_INVALID_RANGE",
            Self::UnboundedMatch => "REGEX_UNBOUNDED_MATCH",
        }
    }
}
impl std::fmt::Display for RegexError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(self.code()) }
}
impl std::error::Error for RegexError {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RegexOptions {
    pub max_matches: usize,
    pub skip_matches: u64,
    /// Complete original input admission, not an artificial EOF for a prefix.
    pub max_bytes_scanned: u64,
    /// Instruction, character-class and three-byte literal comparison work.
    pub max_transitions: u64,
}
impl Default for RegexOptions {
    fn default() -> Self {
        Self { max_matches: MAX_REGEX_MATCHES, skip_matches: 0,
            max_bytes_scanned: MAX_REGEX_SOURCE_BYTES as u64,
            max_transitions: DEFAULT_REGEX_TRANSITIONS }
    }
}
impl RegexOptions {
    fn validate(self) -> Result<(), RegexError> {
        if self.max_matches > MAX_REGEX_MATCHES { return Err(RegexError::InvalidOptions); }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RegexCoverage { Complete, ByteLimit, DecodedLimit, WorkLimit, Canceled, UnsupportedText }
impl RegexCoverage {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::ByteLimit => "byte-limit",
            Self::DecodedLimit => "decoded-limit",
            Self::WorkLimit => "work-limit",
            Self::Canceled => "canceled",
            Self::UnsupportedText => "unsupported-text",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RegexMatch {
    /// One-based ordinal in the complete, nonoverlapping match sequence.
    pub occurrence_id: u64,
    pub original_byte_range: ByteRange,
    pub decoded_range: DecodedUtf8Range,
}

#[derive(Debug)]
pub struct RegexResult {
    pub matches: Vec<RegexMatch>,
    /// Exact only for Complete; incomplete attempts deliberately expose zero.
    pub matches_seen: u64,
    pub coverage: RegexCoverage,
    /// Original bytes inspected by decoding (UTF-8 bytes for scan_regex_text).
    pub scanned_bytes: u64,
    pub transitions: u64,
    page_start_after: u64,
}
impl RegexResult {
    fn empty(coverage: RegexCoverage, options: RegexOptions) -> Self {
        Self { matches: Vec::new(), matches_seen: 0, coverage, scanned_bytes: 0,
            transitions: 0, page_start_after: options.skip_matches }
    }
    pub const fn is_complete(&self) -> bool { matches!(self.coverage, RegexCoverage::Complete) }
    pub fn rows_truncated(&self) -> bool { self.matches_seen > self.matches.len() as u64 }
    pub fn has_more_matches(&self) -> bool {
        self.matches_seen.saturating_sub(self.page_start_after) > self.matches.len() as u64
    }
    pub fn skipped_matches(&self) -> u64 { self.page_start_after.min(self.matches_seen) }
}

#[derive(Clone, Copy, Debug)]
enum ClassItem { Range(char, char), Digit(bool), Word(bool), Space(bool) }
#[derive(Clone, Debug)]
enum Predicate { Literal(char), Dot(bool), Class { negated: bool, items: Vec<ClassItem> } }
#[derive(Clone, Copy, Debug)]
enum Anchor { Start, End, LineStart, LineEnd, WordBoundary(bool) }
#[derive(Debug)]
enum Instruction {
    Accept,
    Consume(Predicate, usize),
    Split(usize, usize),
    Assert(Anchor, usize),
}

/// An immutable compiled program. Cloning shares its bounded instructions and
/// literal proof, allowing capture and streaming adapters to use one compile.
#[derive(Clone, Debug)]
pub struct RegexPattern {
    program: Arc<RegexProgram>,
}
#[derive(Debug)]
struct RegexProgram {
    syntax: String,
    instructions: Vec<Instruction>,
    start: usize,
    /// Each same-position dependency precedes its consuming instruction.
    order: Vec<usize>,
    max_match_scalars: Option<usize>,
    literals: parser::LiteralPlan,
}
impl RegexPattern {
    pub fn compile(pattern: &str) -> Result<Self, RegexError> { parser::compile(pattern) }
    pub fn state_count(&self) -> usize { self.program.instructions.len() }
    /// Exact syntax used to compile this program, never a source-hit witness.
    pub fn syntax(&self) -> &str { &self.program.syntax }
    /// Maximum consumed Unicode scalars, or `None` for an unbounded repetition.
    /// Zero-count subtrees are erased just as they are in the compiled program.
    /// This is a conservative syntax bound, not a guessed limit on source data.
    pub fn max_match_scalars(&self) -> Option<usize> { self.program.max_match_scalars }

    /// Evaluate necessary conditions on the complete decoded search domain,
    /// or on a window containing every possible match for the admitted starts.
    /// The callback must return true whenever the exact literal could occur.
    /// Only Some(false) rules out a match. Neither None nor Some(true)
    /// supplies a hit, match count, offset or evidence of valid decoding.
    pub fn literal_filter(&self, present: impl FnMut(&str) -> bool) -> Option<bool> {
        self.program.literals.evaluate(present)
    }

    /// At most sixteen probes, each at least three UTF-8 bytes. Their total
    /// length never exceeds the original pattern length, even under repetition.
    pub fn literal_probe_count(&self) -> usize { self.program.literals.count() }

    /// Visit every exact literal in the compiled necessary-condition plan.
    /// This bounded iterator does not short-circuit Boolean branches. It is
    /// useful when preparing index candidates before evaluating the plan for
    /// each source. A literal is not independently required by every branch;
    /// only [`Self::literal_filter`] can combine the resulting evidence.
    pub fn literal_probes(&self) -> impl Iterator<Item = &str> + '_ {
        self.program.literals.probes()
    }
}

fn reserve<T>(items: &mut Vec<T>, count: usize) -> Result<(), RegexError> {
    items.try_reserve_exact(count).map_err(|_| RegexError::AllocationFailed)
}
