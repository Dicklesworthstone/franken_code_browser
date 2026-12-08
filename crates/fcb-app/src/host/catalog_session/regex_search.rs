#![forbid(unsafe_code)]

//! Regex over progressively discovered, bounded complete captures. Discovery
//! does not stop at the atlas's retained file prefix. The shared matcher owns
//! regex syntax, work accounting, decoding and original-byte range mapping.
//! Only completely matched files publish hits; an incomplete member contributes
//! an explicit coverage diagnostic and never a successful no-match assertion.

mod wire;
#[cfg(all(test, unix))]
mod tests;

use std::{mem::size_of, path::Path, sync::Arc};
use fcb::{ArenaOwnerId, ByteLength, ByteOffset, ByteRange, FileId, QueryGeneration, SourceRevision};
use fcb::search::CompleteCapture;
use fcb::search::regex::{RegexCoverage, RegexError, RegexOptions, RegexPattern,
    DEFAULT_REGEX_TRANSITIONS, MAX_REGEX_PATTERN_BYTES, MAX_REGEX_SOURCE_BYTES,
    REGEX_PATTERN_WORKSPACE_BYTES, regex_workspace_bytes, scan_regex_capture};
use fcb::source::{CaptureEncodingMap, CaptureRequest, DetectedEncoding, NormalizedPath,
    RootGrant, SourceError, SpanKind, detect_encoding};
use fcb::store::{Sha256, Sha256Digest};
use fcb_core::{DecodedUtf8Range, ResourceLease};
use crate::{AppError, workspace};
use crate::output::OutputError;
use super::{CatalogDiscoveryPolicy, CatalogSession, CatalogSessionError};
use super::super::{HostResponse, atlas_search::{AtlasSearchError, AtlasSearchScope},
    reader::{ReaderSession, ReaderSessionError}};

pub const MAX_CATALOG_REGEX_HITS: usize = 256;
pub const MAX_CATALOG_REGEX_PAGE: usize = 32;
pub const MAX_CATALOG_REGEX_STEPS: usize = 16;
pub const MAX_CATALOG_REGEX_QUERY_BYTES: usize = MAX_REGEX_PATTERN_BYTES;
pub const MAX_CATALOG_REGEX_FILE_BYTES: usize = MAX_REGEX_SOURCE_BYTES;
pub const MAX_CATALOG_REGEX_SCAN_BYTES: u64 = 4 * 1024 * 1024 * 1024;
pub const MAX_CATALOG_REGEX_READ_CALLS: u64 = 1_048_576;
pub const MAX_CATALOG_REGEX_TRANSITIONS: u64 = 4 * 1024 * 1024 * 1024;
pub const DEFAULT_CATALOG_REGEX_SCAN_BYTES: u64 = 256 * 1024 * 1024;
pub const DEFAULT_CATALOG_REGEX_TRANSITIONS: u64 = 256 * 1024 * 1024;
pub const MAX_CATALOG_REGEX_FILE_TRANSITIONS: u64 = DEFAULT_REGEX_TRANSITIONS;
pub const MAX_CATALOG_REGEX_RETAINED_SOURCE_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_CATALOG_REGEX_WITNESS_BYTES: usize = 1024;
const MAX_DIAGNOSTICS: usize = 32;
// Retained complete captures <=32 MiB; bounded path/component and witness
// storage; one staged row batch, source-copy overlap and decoder maps. Matcher,
// pattern, capture-reader and response reservations are separate in this same
// catalog budget. File count never increases any of these capacities.
const STATE_BYTES: u64 = 48 * 1024 * 1024;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CatalogRegexSearchOptions {
    pub scope: AtlasSearchScope,
    pub max_matches: usize,
    pub start_after: u64,
    pub max_scan_bytes: u64,
    pub max_read_calls: u64,
    pub max_transitions: u64,
}
impl Default for CatalogRegexSearchOptions {
    fn default() -> Self {
        Self { scope: AtlasSearchScope::all(), max_matches: MAX_CATALOG_REGEX_HITS,
            start_after: 0, max_scan_bytes: DEFAULT_CATALOG_REGEX_SCAN_BYTES,
            max_read_calls: MAX_CATALOG_REGEX_READ_CALLS,
            max_transitions: DEFAULT_CATALOG_REGEX_TRANSITIONS }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CatalogRegexSearchError {
    Catalog(CatalogSessionError), App(AppError), Scope(AtlasSearchError), Reader(ReaderSessionError),
    Regex(RegexError), InvalidLimits, StaleQuery, StaleRevision, MissingHit,
    NoMoreResults, Canceled, IdentityExhausted,
}
impl CatalogRegexSearchError {
    pub fn is_canceled(self) -> bool {
        match self {
            Self::Canceled | Self::Scope(AtlasSearchError::Canceled) => true,
            Self::Catalog(error) => error.is_canceled(), Self::App(error) => error.is_canceled(),
            Self::Reader(error) => CatalogSessionError::Reader(error).is_canceled(), _ => false,
        }
    }
}
impl std::fmt::Display for CatalogRegexSearchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Catalog(error) => write!(f, "{error}"), Self::App(error) => write!(f, "{error}"),
            Self::Scope(error) => write!(f, "{error}"), Self::Reader(error) => write!(f, "{error}"),
            Self::Regex(error) => write!(f, "{error}"),
            other => f.write_str(match other {
                Self::InvalidLimits => "CATALOG_REGEX_INVALID_LIMITS",
                Self::StaleQuery => "CATALOG_REGEX_STALE_QUERY",
                Self::StaleRevision => "CATALOG_REGEX_STALE_REVISION",
                Self::MissingHit => "CATALOG_REGEX_MISSING_HIT",
                Self::NoMoreResults => "CATALOG_REGEX_NO_MORE_RESULTS",
                Self::Canceled => "CATALOG_REGEX_CANCELED",
                Self::IdentityExhausted => "CATALOG_REGEX_IDENTITY_EXHAUSTED",
                _ => unreachable!(),
            }),
        }
    }
}
impl std::error::Error for CatalogRegexSearchError {}
impl From<CatalogSessionError> for CatalogRegexSearchError { fn from(e: CatalogSessionError) -> Self { Self::Catalog(e) } }
impl From<AppError> for CatalogRegexSearchError { fn from(e: AppError) -> Self { Self::App(e) } }
impl From<AtlasSearchError> for CatalogRegexSearchError { fn from(e: AtlasSearchError) -> Self { Self::Scope(e) } }
impl From<ReaderSessionError> for CatalogRegexSearchError { fn from(e: ReaderSessionError) -> Self { Self::Reader(e) } }
impl From<RegexError> for CatalogRegexSearchError { fn from(e: RegexError) -> Self { Self::Regex(e) } }
impl From<OutputError> for CatalogRegexSearchError { fn from(e: OutputError) -> Self { Self::App(e.into()) } }

struct Candidate { file: FileId, path: NormalizedPath, observed_bytes: u64 }
struct RetainedSource { path: NormalizedPath, capture: CompleteCapture, digest: Sha256Digest, encoding: DetectedEncoding }
struct Row {
    occurrence: u64, file_occurrence: u64, original: ByteRange, decoded: DecodedUtf8Range,
    witness: ByteRange, text: String,
}
struct Hit { source: Arc<RetainedSource>, row: Row }
#[derive(Clone, Copy)]
struct Diagnostic { file: FileId, code: &'static str }
#[derive(Clone, Copy)]
enum Problem { Unsupported, Oversized, Unavailable, DecodedLimit, WorkLimit }
#[derive(Clone, Copy)]
enum Stop { ByteLimit, CallLimit, WorkLimit, UserStopped, DiscoveryUnavailable, WorkFailed }
impl Stop {
    const fn code(self) -> &'static str {
        match self { Self::ByteLimit => "source-byte-limit", Self::CallLimit => "read-call-limit",
            Self::WorkLimit => "transition-limit", Self::UserStopped => "user-stopped",
            Self::DiscoveryUnavailable => "discovery-unavailable", Self::WorkFailed => "work-failed" }
    }
}

pub struct CatalogRegexSearchSession {
    catalog: CatalogSession,
    generation: QueryGeneration,
    options: CatalogRegexSearchOptions,
    needle: String,
    pattern: RegexPattern,
    revision: u64,
    replay_after_revision: Option<u64>,
    next_entry: usize,
    candidate: Option<Candidate>,
    hits: Vec<Hit>,
    diagnostics: Vec<Diagnostic>,
    eligible: u64, excluded: u64, region_catalogued: u64,
    examined: u64, scanned: u64, incomplete: u64,
    unsupported: u64, oversized: u64, unavailable: u64, decoded_limited: u64, work_limited: u64,
    matches_seen: u64, matching_files: u64, retained_matching_files: u64,
    retained_source_bytes: usize, source_retention_omitted: u64,
    transitions: u64, scanned_bytes: u64,
    io: workspace::IoCounts,
    stop_reason: Option<Stop>,
    discovery_error: Option<CatalogSessionError>,
    work_error: Option<CatalogRegexSearchError>,
    canceled: bool,
    _lease: ResourceLease,
    _pattern_lease: ResourceLease,
}

impl CatalogRegexSearchSession {
    pub fn open(owner: ArenaOwnerId, root: &Path, generation: u64, pattern: &str,
        options: CatalogRegexSearchOptions, canceled: impl FnMut() -> bool)
        -> Result<Self, CatalogRegexSearchError> {
        Self::open_with_policy(owner, root, generation, pattern, options,
            CatalogDiscoveryPolicy::RepositoryRules, canceled)
    }
    /// Freeze scope and compile before scanning any member. Each advance admits
    /// metadata or scans one complete member; it never interprets a byte budget
    /// as a synthetic EOF. A new occurrence window starts a new observation.
    pub fn open_with_policy(owner: ArenaOwnerId, root: &Path, generation: u64, pattern: &str,
        options: CatalogRegexSearchOptions, policy: CatalogDiscoveryPolicy,
        mut canceled: impl FnMut() -> bool) -> Result<Self, CatalogRegexSearchError> {
        if pattern.len() > MAX_CATALOG_REGEX_QUERY_BYTES || pattern.as_bytes().contains(&0)
            || !options.scope.case_sensitive() || options.max_matches > MAX_CATALOG_REGEX_HITS
            || !(1..=MAX_CATALOG_REGEX_SCAN_BYTES).contains(&options.max_scan_bytes)
            || !(1..=MAX_CATALOG_REGEX_READ_CALLS).contains(&options.max_read_calls)
            || !(1..=MAX_CATALOG_REGEX_TRANSITIONS).contains(&options.max_transitions)
            || options.start_after.checked_add(options.max_matches as u64).and_then(|n| n.checked_add(1)).is_none() {
            return Err(CatalogRegexSearchError::InvalidLimits);
        }
        check(&mut canceled)?;
        let generation = QueryGeneration::new(owner, generation).map_err(|_| CatalogRegexSearchError::InvalidLimits)?;
        let mut catalog = CatalogSession::open_for_search(owner, root, policy, &options.scope, &mut canceled)?;
        let state_id = catalog.next_id()?;
        let pattern_id = catalog.next_id()?;
        let lease = catalog.budget.try_reserve_managed(owner, state_id,
            ByteLength::new(STATE_BYTES + size_of::<Self>() as u64)).map_err(|_| AppError::Admission)?;
        let pattern_lease = catalog.budget.try_reserve_managed(owner, pattern_id,
            ByteLength::new(REGEX_PATTERN_WORKSPACE_BYTES as u64)).map_err(|_| AppError::Admission)?;
        let needle = pattern.to_owned();
        let pattern = RegexPattern::compile(pattern)?;
        let hits = reserve(options.max_matches)?;
        let diagnostics = reserve(MAX_DIAGNOSTICS)?;
        check(&mut canceled)?; catalog.validate_active()?;
        Ok(Self { catalog, generation, options, needle, pattern, revision: 1, replay_after_revision: None,
            next_entry: 0, candidate: None, hits, diagnostics, eligible: 0, excluded: 0, region_catalogued: 0,
            examined: 0, scanned: 0, incomplete: 0, unsupported: 0, oversized: 0, unavailable: 0,
            decoded_limited: 0, work_limited: 0, matches_seen: 0, matching_files: 0, retained_matching_files: 0,
            retained_source_bytes: 0, source_retention_omitted: 0, transitions: 0, scanned_bytes: 0,
            io: workspace::IoCounts::default(), stop_reason: None, discovery_error: None,
            work_error: None, canceled: false, _lease: lease, _pattern_lease: pattern_lease })
    }
    pub fn owner(&self) -> ArenaOwnerId { self.catalog.owner() }
    pub fn grant(&self) -> &RootGrant { self.catalog.grant() }
    pub fn validate_active(&self) -> Result<(), CatalogRegexSearchError> { Ok(self.catalog.validate_active()?) }
    pub fn info(&mut self, canceled: impl FnMut() -> bool) -> Result<HostResponse, CatalogRegexSearchError> {
        self.snapshot("info", 0, MAX_CATALOG_REGEX_PAGE, canceled)
    }
    pub fn page(&mut self, generation: u64, revision: u64, start: usize, count: usize,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, CatalogRegexSearchError> {
        self.validate_revision(generation, revision)?; self.snapshot("page", start, count, canceled)
    }
    pub fn hit(&mut self, generation: u64, revision: u64, position: usize,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, CatalogRegexSearchError> {
        self.validate_revision(generation, revision)?; self.witness(position, canceled)
    }
    pub fn advance(&mut self, generation: u64, after_revision: u64, max_steps: usize,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, CatalogRegexSearchError> {
        self.advance_work(generation, after_revision, max_steps, &mut canceled)?;
        self.snapshot("advance", 0, MAX_CATALOG_REGEX_PAGE, canceled)
    }
    fn advance_work(&mut self, generation: u64, after_revision: u64, max_steps: usize,
        canceled: &mut impl FnMut() -> bool) -> Result<(), CatalogRegexSearchError> {
        self.validate_generation(generation)?;
        if !(1..=MAX_CATALOG_REGEX_STEPS).contains(&max_steps) { return Err(CatalogRegexSearchError::InvalidLimits); }
        if self.replay_after_revision == Some(after_revision) && after_revision < self.revision { return Ok(()); }
        if after_revision != self.revision { return Err(CatalogRegexSearchError::StaleRevision); }
        if !self.more() { return Err(CatalogRegexSearchError::NoMoreResults); }
        check(canceled)?; self.validate_active()?;
        self.revision = add(self.revision, 1)?;
        self.replay_after_revision = Some(after_revision);
        let result: Result<(), CatalogRegexSearchError> = (|| {
            for _ in 0..max_steps {
                check(canceled)?; self.validate_active()?;
                if !self.more() { break; }
                self.step(canceled)?;
            }
            Ok(())
        })();
        if let Err(error) = result {
            self.candidate = None;
            if error.is_canceled() { self.canceled = true; }
            else { self.stop_reason = Some(Stop::WorkFailed); self.work_error = Some(error); }
        }
        result
    }
    pub fn stop(&mut self, generation: u64, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, CatalogRegexSearchError> {
        self.stop_work(generation, &mut canceled)?;
        self.snapshot("stop", 0, MAX_CATALOG_REGEX_PAGE, canceled)
    }
    fn stop_work(&mut self, generation: u64, canceled: &mut impl FnMut() -> bool)
        -> Result<(), CatalogRegexSearchError> {
        self.validate_generation(generation)?; check(canceled)?; self.validate_active()?;
        if self.more() {
            self.revision = add(self.revision, 1)?; self.replay_after_revision = None;
            self.candidate = None; self.stop_reason = Some(Stop::UserStopped);
        }
        Ok(())
    }
    fn validate_generation(&self, generation: u64) -> Result<(), CatalogRegexSearchError> {
        if generation != self.generation.get() { Err(CatalogRegexSearchError::StaleQuery) } else { Ok(()) }
    }
    fn validate_revision(&self, generation: u64, revision: u64) -> Result<(), CatalogRegexSearchError> {
        self.validate_generation(generation)?;
        if revision != self.revision { Err(CatalogRegexSearchError::StaleRevision) } else { Ok(()) }
    }
    fn pending_entries(&self) -> bool {
        self.catalog.pages.back().is_some_and(|page| self.next_entry < page.files.len())
    }
    fn more(&self) -> bool {
        !self.canceled && self.stop_reason.is_none()
            && (self.candidate.is_some() || self.pending_entries() || self.catalog.discovery.is_some())
    }
    fn complete(&self) -> bool {
        !self.canceled && !self.more() && self.stop_reason.is_none() && self.catalog.complete
            && self.incomplete == 0 && self.examined == self.eligible
            && self.options.scope.region_files().is_none_or(|files| files as u64 == self.region_catalogued)
    }
    fn step(&mut self, canceled: &mut impl FnMut() -> bool) -> Result<(), CatalogRegexSearchError> {
        if self.candidate.is_some() { return self.examine(canceled); }
        if !self.pending_entries() {
            if self.catalog.discovery.is_some() {
                let consumed = self.catalog.consume_page(canceled); self.next_entry = 0;
                if let Err(error) = consumed {
                    if error.is_canceled() { return Err(error.into()); }
                    self.stop_reason = Some(Stop::DiscoveryUnavailable); self.discovery_error = Some(error);
                }
            }
            return Ok(());
        }
        let page = self.catalog.pages.back().ok_or(CatalogRegexSearchError::InvalidLimits)?;
        let file = page.files.get(self.next_entry).ok_or(CatalogRegexSearchError::InvalidLimits)?;
        let in_region = self.options.scope.region_includes_path(file.path.as_bytes());
        let admitted = self.options.scope.includes_path(file.path.as_bytes());
        let candidate = admitted.then(|| Candidate { file: file.id, path: file.path.clone(), observed_bytes: file.observed_bytes });
        if in_region { self.region_catalogued = add(self.region_catalogued, 1)?; }
        if admitted { self.eligible = add(self.eligible, 1)?; } else { self.excluded = add(self.excluded, 1)?; }
        self.next_entry += 1; self.candidate = candidate;
        Ok(())
    }
    fn examine(&mut self, canceled: &mut impl FnMut() -> bool) -> Result<(), CatalogRegexSearchError> {
        let candidate = self.candidate.take().ok_or(CatalogRegexSearchError::InvalidLimits)?;
        if candidate.observed_bytes > MAX_CATALOG_REGEX_FILE_BYTES as u64 {
            return self.problem(candidate.file, Problem::Oversized, "REGEX_FILE_BYTE_LIMIT");
        }
        if self.io.bytes >= self.options.max_scan_bytes { self.stop_reason = Some(Stop::ByteLimit); return Ok(()); }
        if self.io.calls >= self.options.max_read_calls { self.stop_reason = Some(Stop::CallLimit); return Ok(()); }
        if self.transitions >= self.options.max_transitions { self.stop_reason = Some(Stop::WorkLimit); return Ok(()); }
        let owner = self.owner();
        let revision = SourceRevision::new(owner, self.generation.get()).map_err(|_| CatalogRegexSearchError::IdentityExhausted)?;
        let request = CaptureRequest::new(candidate.file, revision).map_err(CatalogSessionError::from)?;
        let root = self.grant().root_path().to_path_buf();
        let allocation = self.catalog.next_id()?;
        let catalog = &self.catalog;
        let captured = workspace::read_capture_with_detailed_limits(&root, request, &candidate.path,
            MAX_CATALOG_REGEX_FILE_BYTES, self.options.max_scan_bytes, self.options.max_read_calls,
            &mut self.io, &catalog.budget, allocation,
            &mut || canceled() || catalog.validate_active().is_err());
        self.validate_active()?; check(canceled)?;
        let capture = match captured {
            Ok(capture) => capture,
            Err(workspace::CaptureReadError::Source(SourceError::Canceled)) => return Err(CatalogRegexSearchError::Canceled),
            Err(workspace::CaptureReadError::TotalByteLimit) => {
                self.stop_reason = Some(Stop::ByteLimit); return Ok(());
            }
            Err(workspace::CaptureReadError::FileByteLimit) => return self.problem(candidate.file, Problem::Oversized, "REGEX_FILE_BYTE_LIMIT"),
            Err(_) if self.io.calls >= self.options.max_read_calls => { self.stop_reason = Some(Stop::CallLimit); return Ok(()); }
            Err(workspace::CaptureReadError::Source(error)) => return self.problem(candidate.file, Problem::Unavailable, error.code()),
        };
        let can_retain = capture.bytes().len() <= MAX_CATALOG_REGEX_RETAINED_SOURCE_BYTES - self.retained_source_bytes;
        let remaining = if can_retain { self.options.max_matches - self.hits.len() } else { 0 };
        let skip = self.options.start_after.saturating_sub(self.matches_seen);
        let work = MAX_CATALOG_REGEX_FILE_TRANSITIONS.min(self.options.max_transitions - self.transitions);
        let scratch_id = self.catalog.next_id()?;
        let scratch_bytes = regex_workspace_bytes(capture.bytes().len(), remaining)?;
        let scratch = self.catalog.budget.try_reserve_managed(owner, scratch_id,
            ByteLength::new(scratch_bytes as u64)).map_err(|_| AppError::Admission)?;
        let catalog = &self.catalog;
        let report = scan_regex_capture(capture.bytes(), &self.pattern, RegexOptions {
            max_matches: remaining, skip_matches: skip,
            max_bytes_scanned: MAX_CATALOG_REGEX_FILE_BYTES as u64, max_transitions: work,
        }, || canceled() || catalog.validate_active().is_err())?;
        self.transitions = add(self.transitions, report.transitions)?;
        self.scanned_bytes = add(self.scanned_bytes, report.scanned_bytes)?;
        self.validate_active()?; check(canceled)?;
        match report.coverage {
            RegexCoverage::Complete => {},
            RegexCoverage::Canceled => return Err(CatalogRegexSearchError::Canceled),
            RegexCoverage::ByteLimit => return self.problem(candidate.file, Problem::Oversized, "REGEX_FILE_BYTE_LIMIT"),
            RegexCoverage::DecodedLimit => return self.problem(candidate.file, Problem::DecodedLimit, "REGEX_DECODED_LIMIT"),
            RegexCoverage::UnsupportedText => return self.problem(candidate.file, Problem::Unsupported, "REGEX_UNSUPPORTED_TEXT"),
            RegexCoverage::WorkLimit => return self.problem(candidate.file, Problem::WorkLimit, "REGEX_WORK_LIMIT"),
        }
        if report.scanned_bytes != capture.bytes().len() as u64 || report.matches.len() > remaining {
            return Err(CatalogRegexSearchError::InvalidLimits);
        }
        let encoding = detect_encoding(capture.bytes());
        let mut rows = reserve(report.matches.len())?;
        for hit in &report.matches {
            check(canceled)?;
            let (witness, text) = witness_text(capture.bytes(), encoding, hit.original_byte_range)?;
            rows.push(Row { occurrence: add(self.matches_seen, hit.occurrence_id)?,
                file_occurrence: hit.occurrence_id, original: hit.original_byte_range,
                decoded: hit.decoded_range, witness, text });
        }
        let matches = report.matches_seen;
        drop(report); drop(scratch);
        let source = if rows.is_empty() { None } else {
            let mut hash = Sha256::new();
            for chunk in capture.bytes().chunks(64 * 1024) { check(canceled)?; hash.update(chunk); }
            Some(Arc::new(RetainedSource { path: candidate.path, capture, digest: hash.finalize(), encoding }))
        };
        self.validate_active()?; check(canceled)?;
        // File counts and rows are accepted together. Incomplete or canceled
        // matcher suffixes cannot leak into either result counts or selection.
        self.examined = add(self.examined, 1)?; self.scanned = add(self.scanned, 1)?;
        self.matches_seen = add(self.matches_seen, matches)?;
        if matches != 0 { self.matching_files = add(self.matching_files, 1)?; }
        if !can_retain && matches > skip && self.hits.len() < self.options.max_matches {
            self.source_retention_omitted = add(self.source_retention_omitted, 1)?;
        }
        if let Some(source) = source {
            self.retained_matching_files = add(self.retained_matching_files, 1)?;
            self.retained_source_bytes += source.capture.bytes().len();
            for row in rows { self.hits.push(Hit { source: Arc::clone(&source), row }); }
        }
        Ok(())
    }
    fn problem(&mut self, file: FileId, problem: Problem, code: &'static str) -> Result<(), CatalogRegexSearchError> {
        self.examined = add(self.examined, 1)?; self.incomplete = add(self.incomplete, 1)?;
        let counter = match problem { Problem::Unsupported => &mut self.unsupported, Problem::Oversized => &mut self.oversized,
            Problem::Unavailable => &mut self.unavailable, Problem::DecodedLimit => &mut self.decoded_limited,
            Problem::WorkLimit => &mut self.work_limited };
        *counter = add(*counter, 1)?;
        if self.diagnostics.len() < MAX_DIAGNOSTICS { self.diagnostics.push(Diagnostic { file, code }); }
        Ok(())
    }
}

fn witness_text(bytes: &[u8], encoding: DetectedEncoding, selected: ByteRange)
    -> Result<(ByteRange, String), CatalogRegexSearchError> {
    let start = usize::try_from(selected.start().get()).map_err(|_| AppError::InvalidRange)?;
    let limit = usize::try_from(selected.end().get()).map_err(|_| AppError::InvalidRange)?;
    if start >= limit || limit > bytes.len() { return Err(AppError::InvalidRange.into()); }
    let mut end = limit.min(start + MAX_CATALOG_REGEX_WITNESS_BYTES);
    if encoding.is_utf8() {
        while end > start && std::str::from_utf8(&bytes[start..end]).is_err() { end -= 1; }
    } else if encoding.is_utf16() {
        end -= (end - start) % 2;
        if end > start && end < limit {
            let pair = [bytes[end - 2], bytes[end - 1]];
            let unit = if encoding == DetectedEncoding::Utf16Le { u16::from_le_bytes(pair) } else { u16::from_be_bytes(pair) };
            if (0xd800..=0xdbff).contains(&unit) { end -= 2; }
        }
    } else { return Err(AppError::InvalidRange.into()); }
    if end == start { return Err(AppError::InvalidRange.into()); }
    let map = CaptureEncodingMap::build_with_base_offset(&bytes[start..end], encoding,
        start as u64, 0, 0, 0).map_err(|_| AppError::InvalidRange)?;
    if map.spans().iter().any(|span| matches!(span.kind, SpanKind::ReplacementMalformed | SpanKind::EscapedByte)) {
        return Err(AppError::InvalidRange.into());
    }
    let range = ByteRange::new(ByteOffset::new(start as u64), ByteOffset::new(end as u64))
        .map_err(|_| AppError::InvalidRange)?;
    Ok((range, map.decoded_text().to_owned()))
}
fn add(left: u64, right: u64) -> Result<u64, CatalogRegexSearchError> {
    left.checked_add(right).ok_or(CatalogRegexSearchError::IdentityExhausted)
}
fn check(canceled: &mut impl FnMut() -> bool) -> Result<(), CatalogRegexSearchError> {
    if canceled() { Err(CatalogRegexSearchError::Canceled) } else { Ok(()) }
}
fn reserve<T>(count: usize) -> Result<Vec<T>, CatalogRegexSearchError> {
    let mut values = Vec::new(); values.try_reserve_exact(count).map_err(|_| AppError::Admission)?;
    if values.capacity() > count { return Err(AppError::Admission.into()); }
    Ok(values)
}
