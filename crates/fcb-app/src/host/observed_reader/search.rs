#![forbid(unsafe_code)]

//! Native-host composition of the public, bounded FileSearch engine. The last
//! accepted query owns a small occurrence table and exact original witnesses.
//! Exact/whole-token queries share a literal; lowercase and Regex queries
//! preserve each original spelling independently of their pattern text.
//! Bounded surrounding bytes come from the same scan, without source rereads.

use std::{fs::File, mem::size_of, sync::Arc};
use fcb::{ByteLength, ByteOffset, ByteRange, QueryGeneration, SourceRevision};
use fcb::search::{CaptureRequest, DetectedEncoding, ExtentConsistency, ExtentReadStats, ExtentWindowRequest, ObservedExtent, FileSearch,
    FileSearchReport, IndexError, ParsedQuery, QueryError, ResourceAllocationId, ResourceBudget, StreamContextOptions, StreamReadOptions,
    StreamReadState, StreamReadStats, StreamReadStep, StreamingHit, StreamingMode, StreamingNeedle};
use fcb::store::Sha256Digest;
use fcb::search::identifier::{MAX_IDENTIFIER_BYTES, token_scalar};
use fcb::search::regex::{DEFAULT_REGEX_TRANSITIONS, MAX_REGEX_PATTERN_BYTES, RegexError};
use fcb_core::ResourceLease;
use crate::{AppError, EXIT_OK, EXIT_PARTIAL, stream_context};
use crate::output::Output;
use super::{HostResponse, ObservedReaderEncoding, ObservedReaderError,
    ObservedReaderSession, Observation, MAX_OBSERVED_READER_WINDOW_BYTES, check, decode, extent_sha256};

pub const MAX_OBSERVED_READER_NEEDLE_BYTES: usize = 4096;
/// Explicit original-byte needles have their own bounded binary ABI.
pub const MAX_OBSERVED_READER_RAW_NEEDLE_BYTES: usize = 1024;
pub const MAX_OBSERVED_READER_MATCHES: usize = 256;
pub const MAX_OBSERVED_READER_SCAN_BYTES: u64 = 4 * 1024 * 1024 * 1024;
pub const MAX_OBSERVED_READER_SEARCH_CALLS: u64 = 1_048_576;
pub const MAX_OBSERVED_READER_OCCURRENCE_BYTES: usize = MAX_IDENTIFIER_BYTES;
pub const MAX_OBSERVED_READER_REGEX_WORK: u64 = 1024 * 1024 * 1024;
pub const MAX_OBSERVED_READER_REGEX_PATTERN_BYTES: usize = MAX_REGEX_PATTERN_BYTES;

/// Whole-token occurrences are exact text candidates, including comments and
/// literals, under the shared conservative token policy. They are not compiler
/// references. Text mode preserves the existing literal/lowercase semantics.
/// Expressions use the shared bounded parser and same-observation predicates;
/// their primary term supplies exact witnesses, without retaining the file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObservedReaderSearchKind { Text, Occurrences, Expression, RawBytes, Regex }
impl ObservedReaderSearchKind {
    pub const fn requested(self) -> &'static str {
        match self { Self::Text => "text", Self::Occurrences => "occurrences", Self::Expression => "expression", Self::RawBytes => "raw-bytes", Self::Regex => "regex" }
    }
    pub const fn realized(self, case_sensitive: bool) -> &'static str {
        match self {
            Self::RawBytes => "raw-bytes",
            Self::Occurrences => "whole-token-occurrences",
            Self::Expression => "decoded-text-expression",
            Self::Regex => "decoded-text-regex",
            Self::Text if case_sensitive => "exact-decoded-text",
            Self::Text => "unicode-lowercase-text",
        }
    }
}

#[derive(Clone, Copy)]
enum SearchNeedle<'a> { Text(&'a str), Bytes(&'a [u8]) }

pub(super) struct AcceptedSearch {
    request: CaptureRequest,
    generation: QueryGeneration,
    encoding: ObservedReaderEncoding,
    observed_length: ByteLength,
    final_length: Option<ByteLength>,
    consistency: ExtentConsistency,
    state: StreamReadState,
    io: StreamReadStats,
    matches_seen: u64,
    page_start_after: u64,
    count_all_matches: bool,
    kind: ObservedReaderSearchKind,
    case_sensitive: bool,
    expression: Option<Arc<FrozenExpression>>,
    regex: Option<Arc<FrozenRegex>>,
    regex_transitions: Option<u64>,
    expression_qualified: Option<bool>,
    unsupported_at: Option<ByteOffset>,
    max_matches: usize,
    max_scan_bytes: u64,
    literal_text: String,
    raw_needle: Vec<u8>,
    literal_bytes: Vec<u8>,
    sha256: Option<Sha256Digest>,
    witnesses: Vec<SearchWitness>,
    hits: Vec<StreamingHit>,
    hit_contexts: Vec<HitContext>,
    context_bytes: Vec<u8>,
    _lease: ResourceLease,
}

struct SearchWitness { text: String, bytes: Vec<u8>, sha256: Sha256Digest }
struct HitContext { requested: ByteRange, original: ByteRange, start: usize, len: usize }

/// A verified hit selection belongs to its accepted immutable page. Replacing
/// the current query cannot erase the provenance needed for history replay.
#[derive(Clone)]
pub(super) struct FindHit {
    expression: Option<Arc<FrozenExpression>>,
    regex: Option<Arc<FrozenRegex>>,
    kind: ObservedReaderSearchKind,
    case_sensitive: bool,
    generation: u64,
    search_observation: u64,
    page_start_after: u64,
    hit_index: usize,
    occurrence: u64,
    original_range: ByteRange,
    decoded: Option<(u64, u64)>,
    retained_context: Option<RetainedContextOrigin>,
}

#[derive(Clone, Copy)]
struct RetainedContextOrigin { requested: ByteRange, original: ByteRange }

/// Shared with accepted observed-history pages, without retaining source or the
/// entire hit table. The parser/AST and its lease outlive query replacement only
/// while an exact primary-witness observation still needs its provenance.
struct FrozenExpression { parsed: ParsedQuery, _lease: ResourceLease }

/// History retains the declared pattern separately from each exact spelling.
/// A fresh context read verifies those bytes only; it does not establish the
/// original pattern's assertions against a changed file.
struct FrozenRegex { pattern: String, maximum_work: u64, _lease: ResourceLease }
impl FrozenRegex {
    fn admit(pattern: &str, maximum_work: u64, owner: fcb::ArenaOwnerId,
        budget: &ResourceBudget, id: ResourceAllocationId) -> Result<Self, ObservedReaderError> {
        if pattern.len() > MAX_REGEX_PATTERN_BYTES {
            return Err(AppError::Regex(RegexError::PatternTooLong).into());
        }
        let charge = size_of::<Self>() + 2 * size_of::<usize>() + pattern.len();
        let lease = budget.try_reserve_managed(owner, id, ByteLength::new(charge as u64))
            .map_err(|_| AppError::Admission)?;
        let mut retained = String::new();
        retained.try_reserve_exact(pattern.len()).map_err(|_| AppError::Admission)?;
        if retained.capacity() > pattern.len() { return Err(AppError::Admission.into()); }
        retained.push_str(pattern);
        Ok(Self { pattern: retained, maximum_work, _lease: lease })
    }
    fn encode(&self, out: &mut Output, scope: &str) -> Result<(), ObservedReaderError> {
        out.literal(",\"regex_pattern\":")?; out.quoted(&self.pattern)?;
        out.literal(",\"regex_syntax\":\"fcb-bounded-regex/1\",\"match_semantics\":\"leftmost-longest-nonoverlapping\",\"anchor_scope\":")?;
        out.quoted(scope)?;
        Ok(())
    }
}
impl FrozenExpression {
    fn admit(raw: &str, owner: fcb::ArenaOwnerId, budget: &ResourceBudget, id: ResourceAllocationId)
        -> Result<Self, ObservedReaderError> {
        if raw.len() > fcb::search::MAX_QUERY_LEN {
            return Err(AppError::from(IndexError::from(QueryError::NeedleTooLong)).into());
        }
        let charge = size_of::<Self>() + 2 * size_of::<usize>() + fcb::search::MAX_QUERY_LEN * 32
            + fcb::search::MAX_QUERY_TOKENS * 8 * size_of::<String>();
        let lease = budget.try_reserve_managed(owner, id, ByteLength::new(charge as u64))
            .map_err(|_| AppError::Admission)?;
        let parsed = ParsedQuery::parse(raw).map_err(|error| AppError::from(IndexError::from(error)))?;
        // The reader has one already-opened file, not a metadata-filtered
        // workspace manifest. Refuse filters before any source payload read.
        if !parsed.path_filters.is_empty() || !parsed.lang_filters.is_empty() {
            return Err(ObservedReaderError::ExpressionScopeUnsupported);
        }
        Ok(Self { parsed, _lease: lease })
    }
    fn encode(&self, out: &mut Output, scope: &str, qualified: Option<bool>)
        -> Result<(), ObservedReaderError> {
        out.literal(",\"expression\":")?; out.quoted(&self.parsed.raw_query)?;
        out.literal(",\"primary_needle\":")?; out.quoted(&self.parsed.primary_needle)?;
        out.literal(",\"query_syntax\":\"fcb-bounded-expression/1\",\"predicate_scope\":")?;
        out.quoted(scope)?;
        out.literal(",\"expression_qualified\":")?;
        if let Some(qualified) = qualified { out.boolean(qualified)?; } else { out.literal("null")?; }
        Ok(())
    }
}

impl ObservedReaderSession {
    /// Native Find naming for the existing search capability. Both entry
    /// points share one accepted query, the same limits and zero-limit probes.
    pub fn find(&mut self, generation: u64, needle: &str, encoding: ObservedReaderEncoding,
        max_matches: usize, max_scan_bytes: u64, canceled: impl FnMut() -> bool)
        -> Result<HostResponse, ObservedReaderError> {
        self.search(generation, needle, encoding, max_matches, max_scan_bytes, canceled)
    }

    /// Search the same explicitly opened file from byte zero, under independent
    /// byte/call/result limits. Exact UTF-8/UTF-16 semantics and overlapping hits
    /// come from FileSearch. Whole-file completion is an observed sequence with
    /// matching metadata, never an atomic snapshot. Each retained hit also owns
    /// bounded context from this scan; unretained source is not rereadable.
    ///
    /// A newer attempt consumes its generation and a fresh source observation,
    /// including on cancellation/failure. The previous accepted query remains
    /// usable until a replacement receipt passes its final delivery gate.
    pub fn search(&mut self, generation: u64, needle: &str, encoding: ObservedReaderEncoding,
        max_matches: usize, max_scan_bytes: u64, canceled: impl FnMut() -> bool)
        -> Result<HostResponse, ObservedReaderError> {
        self.search_inner(generation, SearchNeedle::Text(needle), encoding, ObservedReaderSearchKind::Text,
            max_matches, max_scan_bytes, true, false, 0, canceled)
    }

    /// Count every exact occurrence within the same byte/read-call budgets while
    /// retaining at most max_matches rows and one literal witness.
    pub fn search_counted(&mut self, generation: u64, needle: &str, encoding: ObservedReaderEncoding,
        max_matches: usize, max_scan_bytes: u64, canceled: impl FnMut() -> bool)
        -> Result<HostResponse, ObservedReaderError> {
        self.search_inner(generation, SearchNeedle::Text(needle), encoding, ObservedReaderSearchKind::Text,
            max_matches, max_scan_bytes, true, true, 0, canceled)
    }

    /// Search with an explicit frozen matching/count policy. Lowercase matching
    /// uses the shared Unicode scalar engine and preserves each original witness.
    pub fn find_matching(&mut self, generation: u64, needle: &str, encoding: ObservedReaderEncoding,
        case_sensitive: bool, count_all_matches: bool, max_matches: usize, max_scan_bytes: u64,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, ObservedReaderError> {
        self.find_with_kind(generation, needle, encoding, ObservedReaderSearchKind::Text,
            case_sensitive, count_all_matches, max_matches, max_scan_bytes, canceled)
    }

    /// Search literal text, whole-token occurrences, or a bounded content
    /// expression with one frozen mode/count policy. Occurrences use the shared streaming token cursor,
    /// including UTF-16 and read-chunk boundaries, without retaining the file.
    /// Text and occurrences support exact case or Unicode lowercase matching;
    /// invalid token names fail before source I/O and preserve accepted results.
    /// Expressions admit phrases, conjunctions and exclusions; path/language
    /// filters are refused before I/O. Every expression qualifies the complete
    /// observed input under the same limits, even without count_all_matches.
    pub fn find_with_kind(&mut self, generation: u64, needle: &str, encoding: ObservedReaderEncoding,
        kind: ObservedReaderSearchKind, case_sensitive: bool, count_all_matches: bool,
        max_matches: usize, max_scan_bytes: u64, canceled: impl FnMut() -> bool)
        -> Result<HostResponse, ObservedReaderError> {
        self.search_inner(generation, SearchNeedle::Text(needle), encoding, kind, max_matches, max_scan_bytes,
            case_sensitive, count_all_matches, 0, canceled)
    }

    /// Rescan the current opened file and retain matches after `start_after`
    /// whole-input occurrences. Replaying from byte zero keeps decoding,
    /// overlapping matches and token boundaries exact under the same budgets.
    /// Every call consumes a fresh generation/observation; separate pages are
    /// not one immutable search and may differ after live source edits.
    pub fn find_page(&mut self, generation: u64, needle: &str, encoding: ObservedReaderEncoding,
        kind: ObservedReaderSearchKind, case_sensitive: bool, count_all_matches: bool,
        start_after: u64, max_matches: usize, max_scan_bytes: u64,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, ObservedReaderError> {
        self.search_inner(generation, SearchNeedle::Text(needle), encoding, kind, max_matches, max_scan_bytes,
            case_sensitive, count_all_matches, start_after, canceled)
    }

    /// Find exact original bytes in this opened file without decoding the
    /// pattern or input. Encoding is frozen only as a later display preference.
    /// Pages rescan from byte zero with fresh observation/generation identities.
    pub fn find_bytes_page(&mut self, generation: u64, needle: &[u8], encoding: ObservedReaderEncoding,
        count_all_matches: bool, start_after: u64, max_matches: usize, max_scan_bytes: u64,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, ObservedReaderError> {
        self.search_inner(generation, SearchNeedle::Bytes(needle), encoding, ObservedReaderSearchKind::RawBytes,
            max_matches, max_scan_bytes, true, count_all_matches, start_after, canceled)
    }

    /// Search finite-width Regex in one continuous observation of the opened
    /// file. The work allowance is separate from I/O and retained-row limits.
    /// Each later page is a fresh observation; accepted old evidence survives
    /// a refused pattern, failed source read or canceled replacement.
    pub fn find_regex_page(&mut self, generation: u64, pattern: &str, encoding: ObservedReaderEncoding,
        count_all_matches: bool, start_after: u64, max_matches: usize, max_scan_bytes: u64,
        max_transitions: u64, canceled: impl FnMut() -> bool)
        -> Result<HostResponse, ObservedReaderError> {
        self.search_with_work(generation, SearchNeedle::Text(pattern), encoding, ObservedReaderSearchKind::Regex,
            max_matches, max_scan_bytes, true, count_all_matches, start_after, max_transitions, canceled)
    }

    fn search_inner(&mut self, generation: u64, needle: SearchNeedle<'_>, encoding: ObservedReaderEncoding,
        kind: ObservedReaderSearchKind, max_matches: usize, max_scan_bytes: u64,
        case_sensitive: bool, count_all_matches: bool, start_after: u64,
        canceled: impl FnMut() -> bool)
        -> Result<HostResponse, ObservedReaderError> {
        self.search_with_work(generation, needle, encoding, kind, max_matches, max_scan_bytes,
            case_sensitive, count_all_matches, start_after, DEFAULT_REGEX_TRANSITIONS, canceled)
    }

    fn search_with_work(&mut self, generation: u64, needle: SearchNeedle<'_>, encoding: ObservedReaderEncoding,
        kind: ObservedReaderSearchKind, max_matches: usize, max_scan_bytes: u64,
        case_sensitive: bool, count_all_matches: bool, start_after: u64, max_transitions: u64,
        mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, ObservedReaderError> {
        if generation == 0 || generation <= self.last_query_attempt { return Err(ObservedReaderError::StaleQuery); }
        self.last_query_attempt = generation;
        self.last_observation = self.last_observation.checked_add(1).ok_or(ObservedReaderError::IdentityExhausted)?;
        let revision = SourceRevision::new(self.owner(), self.last_observation)
            .map_err(|_| ObservedReaderError::IdentityExhausted)?;
        let generation = QueryGeneration::new(self.owner(), generation)
            .map_err(|_| ObservedReaderError::IdentityExhausted)?;
        check(&mut canceled)?;
        let (text_needle, raw_needle) = match needle {
            SearchNeedle::Text(text) => (Some(text), None),
            SearchNeedle::Bytes(bytes) => (None, Some(bytes)),
        };
        let raw = kind == ObservedReaderSearchKind::RawBytes;
        let invalid_pattern = match needle {
            SearchNeedle::Text(text) => raw || (kind != ObservedReaderSearchKind::Expression
                && (text.is_empty() || text.len() > MAX_OBSERVED_READER_NEEDLE_BYTES)),
            SearchNeedle::Bytes(bytes) => !raw || !case_sensitive
                || bytes.is_empty() || bytes.len() > MAX_OBSERVED_READER_RAW_NEEDLE_BYTES,
        };
        if invalid_pattern || max_matches > MAX_OBSERVED_READER_MATCHES
            || kind == ObservedReaderSearchKind::Regex && (!case_sensitive || max_transitions > MAX_OBSERVED_READER_REGEX_WORK)
            || max_scan_bytes > MAX_OBSERVED_READER_SCAN_BYTES {
            return Err(ObservedReaderError::InvalidLimits);
        }
        let text_needle = text_needle.unwrap_or("");
        // Reserve representable cumulative accounting before any payload read.
        // A canceled/failed attempt still spends every actual native read call.
        self.source_bytes_read.checked_add(max_scan_bytes).ok_or(ObservedReaderError::IdentityExhausted)?;
        self.read_calls.checked_add(MAX_OBSERVED_READER_SEARCH_CALLS).ok_or(ObservedReaderError::IdentityExhausted)?;
        let [pattern_id, worker_id, result_id, expression_id, context_id] = self.allocations()?;
        let expression = if kind == ObservedReaderSearchKind::Expression {
            Some(Arc::new(FrozenExpression::admit(text_needle, self.owner(), &self.budget, expression_id)?))
        } else { None };
        let regex = if kind == ObservedReaderSearchKind::Regex {
            Some(Arc::new(FrozenRegex::admit(text_needle, max_transitions, self.owner(), &self.budget, expression_id)?))
        } else { None };
        let pattern = match kind {
            ObservedReaderSearchKind::RawBytes => StreamingNeedle::raw(self.owner(),
                raw_needle.ok_or(ObservedReaderError::InvalidRange)?, &self.budget, pattern_id),
            ObservedReaderSearchKind::Text =>
                StreamingNeedle::text_matching(self.owner(), text_needle, case_sensitive, &self.budget, pattern_id),
            ObservedReaderSearchKind::Occurrences =>
                StreamingNeedle::identifier_matching(self.owner(), text_needle, case_sensitive, &self.budget, pattern_id),
            ObservedReaderSearchKind::Expression => StreamingNeedle::expression(self.owner(),
                &expression.as_ref().ok_or(ObservedReaderError::InvalidRange)?.parsed,
                case_sensitive, &self.budget, pattern_id),
            ObservedReaderSearchKind::Regex => StreamingNeedle::regex_with_limit(self.owner(),
                text_needle, max_transitions, &self.budget, pattern_id),
        }.map_err(AppError::from)?;
        let request = CaptureRequest::new(self.reader.file_id(), revision)?;
        let options = StreamReadOptions { generation, max_matches, max_bytes: max_scan_bytes,
            max_read_calls: MAX_OBSERVED_READER_SEARCH_CALLS,
            encoding: if raw { None } else { Some(match encoding {
                ObservedReaderEncoding::Utf8 => DetectedEncoding::Utf8 { has_bom: true },
                ObservedReaderEncoding::Utf16Le => DetectedEncoding::Utf16Le,
                ObservedReaderEncoding::Utf16Be => DetectedEncoding::Utf16Be,
            }) } };
        check(&mut canceled)?;
        let file = self.search_file.try_clone().map_err(|_| AppError::Io)?;
        let (scanned, io) = scan(file, request, &pattern, options, &self.budget, [worker_id, context_id],
            start_after, count_all_matches, &mut canceled);
        self.source_bytes_read += io.bytes_read; // Headroom was admitted above.
        self.read_calls += io.read_calls;
        let report = scanned?;
        let candidate = Arc::new(AcceptedSearch::retain(&report, encoding, max_matches, max_scan_bytes,
            expression, regex, raw_needle, &self.budget, result_id, &mut canceled)?);
        // The temporary report/compiled query need not overlap output encoding.
        // The retained occurrence table and witness own their independent lease.
        drop(report);
        drop(pattern);
        let response = self.search_response(&candidate, &mut canceled)?;
        // No fallible operation/cancellation poll can publish a partial query.
        self.query = Some(candidate);
        Ok(response)
    }

    /// Resolve a retained hit and its bounded same-scan context without stat,
    /// path resolution or source I/O. Reading current surrounding source is a
    /// separate operation and receives a NEW revision.
    pub fn search_hit(&mut self, generation: u64, position: usize,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, ObservedReaderError> {
        check(&mut canceled)?;
        let query = self.query.as_ref().filter(|query| query.generation.get() == generation)
            .ok_or(ObservedReaderError::StaleQuery)?.clone();
        let hit = query.hits.get(position).ok_or(ObservedReaderError::MissingHit)?;
        let (text, bytes, digest) = query.witness(position)?;
        let mut out = self.output("search-hit")?;
        encode_query(&mut out, &query)?;
        out.literal(",\"index\":")?; out.integer(position as u64)?;
        out.literal(",\"occurrence_id\":")?; out.integer(hit.occurrence_id())?;
        out.literal(",\"original_range\":")?; out.range(hit.original_range())?;
        out.literal(",\"text\":")?;
        if let Some(text) = text { out.quoted(text)?; } else { out.literal("null")?; }
        out.literal(",\"original_hex\":")?; out.hex(bytes)?;
        out.literal(",\"witness_sha256\":")?;
        out.quoted(&digest.to_hex())?;
        if query.kind == ObservedReaderSearchKind::RawBytes {
            stream_context::encode_raw(&mut out, query.context(position)?, &mut canceled)?;
        } else {
            let context_ids = self.allocations()?;
            stream_context::encode(&mut out, query.context(position)?, &self.budget, context_ids, &mut canceled)?;
        }
        out.literal(",\"additional_source_bytes_read\":\"0\",\"additional_read_calls\":\"0\"}\n")?;
        self.finish_output(out, EXIT_OK, &mut canceled)
    }

    /// Open the accepted hit's original excerpt as an independently retained
    /// reader page. This copies captured bytes without stat or source I/O and
    /// preserves the search observation as explicit provenance. Later query
    /// replacement cannot revoke the page's bounded history or exact selection.
    pub fn open_search_excerpt(&mut self, generation: u64, hit_index: usize,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, ObservedReaderError> {
        let revision = self.next_revision()?;
        check(&mut canceled)?;
        let query = self.query.as_ref().filter(|query| query.generation.get() == generation)
            .ok_or(ObservedReaderError::StaleQuery)?.clone();
        let hit = *query.hits.get(hit_index).ok_or(ObservedReaderError::MissingHit)?;
        let context = query.context(hit_index)?;
        let raw = query.kind == ObservedReaderSearchKind::RawBytes;
        let visible = if raw { context.original }
            else { context.visible_range()?.ok_or(ObservedReaderError::SearchContextUnavailable)? };
        let requested_bytes = context.bytes.len().max(4);
        if requested_bytes > MAX_OBSERVED_READER_WINDOW_BYTES { return Err(ObservedReaderError::InvalidLimits); }
        let [extent_id, decode_id, clipped_decode_id] = self.allocations()?;
        let request = CaptureRequest::new(self.reader.file_id(), revision)?.with_range(context.original)?;
        let extent = ObservedExtent::from_bytes(request, context.observed_length, context.bytes, &self.budget, extent_id)?;
        let sha256 = extent_sha256(context.bytes, &mut canceled)?;
        let mut candidate = Observation { extent, plan: ExtentWindowRequest { visible, capture: context.original },
            requested_bytes, encoding: query.encoding, sha256, io: ExtentReadStats::default(),
            find_hit: None, line_navigation: None, position_navigation: None };
        if raw {
            let (_, witness, _) = query.witness(hit_index)?;
            if candidate.extent.range_bytes(hit.original_range()).ok() != Some(witness) {
                return Err(ObservedReaderError::SearchContextUnavailable);
            }
            candidate.find_hit = Some(FindHit { expression: None, regex: None, kind: query.kind,
                case_sensitive: true, generation, search_observation: query.request.revision().get(),
                page_start_after: query.page_start_after, hit_index, occurrence: hit.occurrence_id(),
                original_range: hit.original_range(), decoded: None,
                retained_context: Some(RetainedContextOrigin { requested: context.requested, original: context.original }) });
            let response = self.page_response("search-excerpt", &candidate, false, &mut canceled)?;
            self.accept_observation(candidate);
            return Ok(response);
        }
        let text = decode(&candidate, &self.budget, [decode_id, clipped_decode_id], &mut canceled)?;
        let matched = text.source_to_text(hit.original_range()).map_err(|_| ObservedReaderError::SearchContextUnavailable)?;
        let selection = text.text_selection(matched).map_err(|_| ObservedReaderError::SearchContextUnavailable)?;
        let (spelling, original, _) = query.witness(hit_index)?;
        if selection.original_range != hit.original_range() || selection.original_bytes != original
            || Some(selection.text) != spelling || selection.contains_replacements {
            return Err(ObservedReaderError::SearchContextUnavailable);
        }
        candidate.find_hit = Some(FindHit { expression: query.expression.clone(), regex: query.regex.clone(), kind: query.kind,
            case_sensitive: query.case_sensitive, generation, search_observation: query.request.revision().get(),
            page_start_after: query.page_start_after, hit_index, occurrence: hit.occurrence_id(),
            original_range: hit.original_range(), decoded: Some((matched.start().get(), matched.end().get())),
            retained_context: Some(RetainedContextOrigin { requested: context.requested, original: context.original }) });
        let response = self.page_response_decoded("search-excerpt", &candidate, &text, false, &mut canceled)?;
        self.accept_observation(candidate);
        Ok(response)
    }

    /// Read surrounding current bytes as a NEW observation and verify the
    /// retained literal against both original bytes and the shared decoder.
    /// Unlike search_hit, this operation performs bounded source I/O. A changed
    /// witness, invalid decoded selection or cancellation cannot evict history.
    pub fn observe_hit(&mut self, generation: u64, hit_index: usize, context_bytes: usize,
        window_bytes: usize, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, ObservedReaderError> {
        let revision = self.next_revision()?;
        check(&mut canceled)?;
        let query = self.query.as_ref().filter(|query| query.generation.get() == generation)
            .ok_or(ObservedReaderError::StaleQuery)?.clone();
        let hit = *query.hits.get(hit_index).ok_or(ObservedReaderError::MissingHit)?;
        let (witness_text, witness, _) = query.witness(hit_index)?;
        let witness_bytes = witness.len();
        // Scalar/CRLF floors can move both visible edges. Occurrences also
        // require both adjacent scalars (or a qualified input boundary); zero
        // requested context must not skip whole-token revalidation.
        let raw = query.kind == ObservedReaderSearchKind::RawBytes;
        let occurrences = query.kind == ObservedReaderSearchKind::Occurrences;
        let slack = if raw { 0 } else if occurrences { 24 } else { 8 };
        if !(4..=MAX_OBSERVED_READER_WINDOW_BYTES).contains(&window_bytes)
            || context_bytes > MAX_OBSERVED_READER_WINDOW_BYTES
            || witness_bytes.checked_add(slack).is_none_or(|need| need > window_bytes) {
            return Err(ObservedReaderError::InvalidLimits);
        }
        let prefix = if raw {
            context_bytes.min(window_bytes - witness_bytes)
        } else if occurrences {
            context_bytes.max(8).min(window_bytes - witness_bytes - 16)
        } else {
            context_bytes.min(window_bytes - witness_bytes - 8)
        } as u64;
        let offset = hit.original_range().start().get().saturating_sub(prefix);
        let mut candidate = self.capture_window(revision, super::WindowAnchor::Offset(offset), window_bytes, query.encoding, &mut canceled)?;
        let original = hit.original_range();
        if candidate.extent.range_bytes(original).ok() != Some(witness) {
            return Err(ObservedReaderError::SearchHitChanged);
        }
        if raw {
            if original.start() < candidate.plan.visible.start() || original.end() > candidate.plan.visible.end() {
                return Err(ObservedReaderError::SearchHitChanged);
            }
            candidate.find_hit = Some(FindHit { expression: None, regex: None, kind: query.kind, case_sensitive: true,
                generation, search_observation: query.request.revision().get(),
                page_start_after: query.page_start_after, hit_index, occurrence: hit.occurrence_id(),
                original_range: original, decoded: None, retained_context: None });
            let response = self.page_response("observe-hit", &candidate, true, &mut canceled)?;
            self.accept_observation(candidate);
            return Ok(response);
        }
        let [decode_id, clipped_decode_id] = self.allocations()?;
        let text = decode(&candidate, &self.budget, [decode_id, clipped_decode_id], &mut canceled)?;
        let decoded = text.source_to_text(original).map_err(|_| ObservedReaderError::SearchHitChanged)?;
        let selection = text.text_selection(decoded).map_err(|_| ObservedReaderError::SearchHitChanged)?;
        if selection.original_range != original || selection.original_bytes != witness
            || Some(selection.text) != witness_text || selection.contains_replacements {
            return Err(ObservedReaderError::SearchHitChanged);
        }
        if occurrences {
            let start = usize::try_from(decoded.start().get()).map_err(|_| ObservedReaderError::InvalidRange)?;
            let end = usize::try_from(decoded.end().get()).map_err(|_| ObservedReaderError::InvalidRange)?;
            verify_token_context(&candidate, &text, start, end)?;
        }
        if query.expression.is_some() && query.expression_qualified != Some(true) {
            return Err(ObservedReaderError::InvalidRange);
        }
        candidate.find_hit = Some(FindHit { expression: query.expression.clone(), regex: query.regex.clone(),
            kind: query.kind, case_sensitive: query.case_sensitive,
            generation, search_observation: query.request.revision().get(),
            page_start_after: query.page_start_after,
            hit_index, occurrence: hit.occurrence_id(), original_range: original,
            decoded: Some((decoded.start().get(), decoded.end().get())), retained_context: None });
        let response = self.page_response_decoded("observe-hit", &candidate, &text, true, &mut canceled)?;
        self.accept_observation(candidate);
        Ok(response)
    }

    fn search_response(&mut self, query: &AcceptedSearch, canceled: &mut impl FnMut() -> bool)
        -> Result<HostResponse, ObservedReaderError> {
        check(canceled)?;
        let mut out = self.output("find")?;
        encode_query(&mut out, query)?;
        out.literal(",\"literal_text\":")?;
        if matches!(query.kind, ObservedReaderSearchKind::RawBytes | ObservedReaderSearchKind::Regex) { out.literal("null")?; }
        else { out.quoted(&query.literal_text)?; }
        // Additive native aliases preserve every existing search receipt field.
        out.literal(",\"search_kind\":\"continuous-open-file-observation\",\"needle\":")?;
        if query.kind == ObservedReaderSearchKind::RawBytes { out.literal("null")?; }
        else if let Some(regex) = &query.regex { out.quoted(&regex.pattern)?; }
        else { out.quoted(query.expression.as_ref().map_or(query.literal_text.as_str(),
            |expression| expression.parsed.raw_query.as_str()))?; }
        out.literal(",\"literal_original_hex\":")?;
        if query.hits.is_empty() || !query.shares_literal() { out.literal("null")?; } else { out.hex(&query.literal_bytes)?; }
        out.literal(",\"literal_sha256\":")?;
        if let Some(digest) = query.sha256 { out.quoted(&digest.to_hex())?; } else { out.literal("null")?; }
        for (key, value) in [("max_matches", query.max_matches as u64), ("max_scan_bytes", query.max_scan_bytes),
            ("max_read_calls", MAX_OBSERVED_READER_SEARCH_CALLS), ("payload_bytes_read", query.io.bytes_read),
            ("scanned_input_bytes", query.io.scanned_bytes), ("read_calls", query.io.read_calls),
            ("source_bytes_read", query.io.bytes_read), ("scanned_bytes", query.io.scanned_bytes),
            ("peak_input_buffer_bytes", query.io.peak_buffer_bytes as u64), ("matches_seen", query.matches_seen),
            ("retained_hits", query.hits.len() as u64), ("retained_witness_bytes", query.witness_bytes() as u64),
            ("additional_source_bytes_read", query.io.bytes_read),
            ("additional_read_calls", query.io.read_calls)] {
            out.literal(",")?; out.quoted(key)?; out.literal(":")?; out.integer(value)?;
        }
        out.literal(",\"truncated\":")?; out.boolean(query.matches_seen > query.hits.len() as u64)?;
        out.literal(",\"unsupported_at\":")?;
        if let Some(offset) = query.unsupported_at { out.integer(offset.get())?; } else { out.literal("null")?; }
        out.literal(",\"hits\":[")?;
        for (index, hit) in query.hits.iter().enumerate() {
            check(canceled)?;
            if index > 0 { out.literal(",")?; }
            out.literal("{\"index\":")?; out.integer(index as u64)?;
            out.literal(",\"hit_index\":")?; out.integer(index as u64)?;
            out.literal(",\"occurrence_id\":")?; out.integer(hit.occurrence_id())?;
            out.literal(",\"original_range\":")?; out.range(hit.original_range())?;
            if !query.shares_literal() {
                out.literal(",\"witness_sha256\":")?; out.quoted(&query.witness(index)?.2.to_hex())?;
            }
            out.literal("}")?;
        }
        out.literal("]}\n")?;
        self.finish_output(out, if query.complete() && query.matches_seen == query.hits.len() as u64 {
            EXIT_OK
        } else { EXIT_PARTIAL }, canceled)
    }
}

/// Compare adjacent decoded scalars from this same new observation. A matching
/// witness can cease to be a whole token after a neighboring edit; a clipped
/// window or a byte limit cannot stand in for a delimiter or observed EOF.
fn verify_token_context(page: &Observation, text: &fcb::search::ExtentText, start: usize, end: usize)
    -> Result<(), ObservedReaderError> {
    let before = text.text().get(..start).ok_or(ObservedReaderError::SearchHitChanged)?;
    let after = text.text().get(end..).ok_or(ObservedReaderError::SearchHitChanged)?;
    match before.chars().next_back() {
        Some(scalar) if !token_scalar(scalar) => {}
        None if page.plan.visible.start().get() == 0 => {}
        _ => return Err(ObservedReaderError::SearchHitChanged),
    }
    match after.chars().next() {
        Some(scalar) if !token_scalar(scalar) => {}
        None if text.range().end().get() == page.extent.observed_length().get()
            && page.extent.request_filled()
            && page.extent.consistency() == ExtentConsistency::UnchangedMetadata => {}
        _ => return Err(ObservedReaderError::SearchHitChanged),
    }
    Ok(())
}

pub(super) fn encode_find_hit(out: &mut Output, hit: Option<&FindHit>) -> Result<(), ObservedReaderError> {
    out.literal(",\"find_hit\":")?;
    let Some(hit) = hit else { out.literal("null")?; return Ok(()); };
    out.literal("{\"query_generation\":")?; out.integer(hit.generation)?;
    out.literal(",\"search_observation\":")?; out.integer(hit.search_observation)?;
    out.literal(",\"page_start_after\":")?; out.integer(hit.page_start_after)?;
    out.literal(",\"hit_index\":")?; out.integer(hit.hit_index as u64)?;
    out.literal(",\"occurrence_id\":")?; out.integer(hit.occurrence)?;
    out.literal(",\"original_range\":")?; out.range(hit.original_range)?;
    out.literal(",\"decoded_utf8_range\":")?;
    if let Some((start, end)) = hit.decoded {
        out.literal("{\"start\":")?; out.integer(start)?;
        out.literal(",\"end\":")?; out.integer(end)?; out.literal("}")?;
    } else { out.literal("null")?; }
    out.literal(",\"witness_verified\":true,\"verification\":")?;
    out.quoted(if hit.retained_context.is_some() { "retained-original-search-bytes" }
        else { "equal-original-bytes-in-new-observation" })?;
    encode_mode(out, hit.kind, hit.case_sensitive)?;
    out.literal(",\"token_boundaries_verified\":")?;
    out.boolean(hit.kind == ObservedReaderSearchKind::Occurrences)?;
    if let Some(expression) = &hit.expression {
        expression.encode(out, "original-search-observation", Some(true))?;
        out.literal(",\"expression_revalidated\":false")?;
    }
    if let Some(regex) = &hit.regex {
        regex.encode(out, "original-search-observation")?;
        out.literal(",\"regex_revalidated\":false")?;
    }
    out.literal("}")?;
    Ok(())
}

pub(super) fn is_raw_hit(hit: Option<&FindHit>) -> bool {
    hit.is_some_and(|hit| hit.kind == ObservedReaderSearchKind::RawBytes)
}

pub(super) fn copied_context_bytes(hit: Option<&FindHit>) -> u64 {
    hit.and_then(|hit| hit.retained_context).map_or(0, |context| context.original.len().get())
}

pub(super) fn encode_context_origin(out: &mut Output, hit: Option<&FindHit>) -> Result<(), ObservedReaderError> {
    out.literal(",\"retained_search_context\":")?;
    let Some((hit, context)) = hit.and_then(|hit| hit.retained_context.map(|context| (hit, context))) else {
        out.literal("null")?; return Ok(());
    };
    out.literal("{\"query_generation\":")?; out.integer(hit.generation)?;
    out.literal(",\"search_observation\":")?; out.integer(hit.search_observation)?;
    out.literal(",\"page_start_after\":")?; out.integer(hit.page_start_after)?;
    out.literal(",\"hit_index\":")?; out.integer(hit.hit_index as u64)?;
    out.literal(",\"occurrence_id\":")?; out.integer(hit.occurrence)?;
    out.literal(",\"match_range\":")?; out.range(hit.original_range)?;
    out.literal(",\"requested_range\":")?; out.range(context.requested)?;
    out.literal(",\"original_range\":")?; out.range(context.original)?;
    out.literal(",\"complete\":")?; out.boolean(context.original == context.requested)?;
    out.literal("}")?;
    Ok(())
}

pub(super) fn encode_search_info(out: &mut Output, query: Option<&AcceptedSearch>)
    -> Result<(), ObservedReaderError> {
    // Accepted metadata stays unchanged across failed attempts and read-only
    // witness activation, preserving the existing info/no-I/O contract.
    out.literal(",\"accepted_search_generation\":")?;
    if let Some(query) = query { out.integer(query.generation.get())?; } else { out.literal("null")?; }
    out.literal(",\"accepted_search_observation\":")?;
    if let Some(query) = query { out.integer(query.request.revision().get())?; } else { out.literal("null")?; }
    out.literal(",\"retained_search_hits\":")?; out.integer(query.map_or(0, |query| query.hits.len() as u64))?;
    out.literal(",\"retained_search_witness_bytes\":")?; out.integer(query.map_or(0, |query| query.witness_bytes() as u64))?;
    out.literal(",\"retained_search_context_bytes\":")?; out.integer(query.map_or(0, |query| query.context_bytes.len() as u64))?;
    Ok(())
}

impl AcceptedSearch {
    fn retain(report: &FileSearchReport<'_>, encoding: ObservedReaderEncoding,
        max_matches: usize, max_scan_bytes: u64, expression: Option<Arc<FrozenExpression>>, regex: Option<Arc<FrozenRegex>>,
        raw_needle: Option<&[u8]>, budget: &ResourceBudget,
        allocation: ResourceAllocationId, canceled: &mut impl FnMut() -> bool)
        -> Result<Self, ObservedReaderError> {
        check(canceled)?;
        let search = report.search();
        let raw = search.mode() == StreamingMode::OriginalBytes;
        if raw != raw_needle.is_some() || (raw && (search.text_literal().is_some() || search.encoding().is_some())) {
            return Err(ObservedReaderError::InvalidRange);
        }
        if (search.mode() == StreamingMode::Regex) != regex.is_some()
            || regex.as_ref().is_some_and(|regex| search.regex_pattern() != Some(regex.pattern.as_str())
                || search.regex_transition_limit() != Some(regex.maximum_work)) {
            return Err(ObservedReaderError::InvalidRange);
        }
        let text = if raw || regex.is_some() { "" } else { search.text_literal().ok_or(ObservedReaderError::InvalidRange)? };
        let raw_needle = raw_needle.unwrap_or(&[]);
        if search.is_expression() != expression.is_some()
            || expression.as_ref().is_some_and(|expression| expression.parsed.primary_needle != text) {
            return Err(ObservedReaderError::InvalidRange);
        }
        let (kind, case_sensitive) = match search.mode() {
            StreamingMode::ExactText => (ObservedReaderSearchKind::Text, true),
            StreamingMode::LowercaseText => (ObservedReaderSearchKind::Text, false),
            StreamingMode::Identifier => (ObservedReaderSearchKind::Occurrences, true),
            StreamingMode::LowercaseIdentifier => (ObservedReaderSearchKind::Occurrences, false),
            StreamingMode::OriginalBytes => (ObservedReaderSearchKind::RawBytes, true),
            StreamingMode::Regex => (ObservedReaderSearchKind::Regex, true),
        };
        let kind = if expression.is_some() { ObservedReaderSearchKind::Expression } else { kind };
        let shared_literal = case_sensitive && kind != ObservedReaderSearchKind::Regex;
        let witness = if search.hits().is_empty() || !shared_literal { &[][..] }
            else { search.witness_bytes(0).map_err(AppError::from)? };
        if raw && !search.hits().is_empty() && witness != raw_needle {
            return Err(ObservedReaderError::InvalidRange);
        }
        let mut per_hit_charge = 0usize;
        if !shared_literal {
            for (ordinal, _) in search.hits().iter().enumerate() {
                per_hit_charge = per_hit_charge.checked_add(size_of::<SearchWitness>())
                    .and_then(|n| n.checked_add(search.witness_bytes(ordinal).ok()?.len()))
                    .and_then(|n| n.checked_add(search.matched_text(ordinal).ok()?.len())).ok_or(AppError::Admission)?;
            }
        }
        let charge = search.hits().len().checked_mul(size_of::<StreamingHit>() + size_of::<HitContext>())
            .and_then(|n| n.checked_add(text.len()))
            .and_then(|n| n.checked_add(raw_needle.len()))
            .and_then(|n| n.checked_add(witness.len()))
            .and_then(|n| n.checked_add(per_hit_charge))
            .and_then(|n| n.checked_add(search.retained_context_bytes()))
            .and_then(|n| n.checked_add(size_of::<Self>() + 2 * size_of::<usize>())).ok_or(AppError::Admission)?;
        let lease = budget.try_reserve_managed(search.request().file().owner(), allocation, ByteLength::new(charge as u64))
            .map_err(|_| AppError::Admission)?;
        let mut literal_text = String::new();
        literal_text.try_reserve_exact(text.len()).map_err(|_| AppError::Admission)?;
        if literal_text.capacity() > text.len() { return Err(AppError::Admission.into()); }
        literal_text.push_str(text);
        let mut retained_raw_needle = reserve(raw_needle.len())?;
        retained_raw_needle.extend_from_slice(raw_needle);
        let mut literal_bytes = reserve(witness.len())?;
        literal_bytes.extend_from_slice(witness);
        let mut hits = reserve(search.hits().len())?;
        hits.extend_from_slice(search.hits());
        let mut hit_contexts = reserve(hits.len())?;
        let mut context_bytes = reserve(search.retained_context_bytes())?;
        for (ordinal, _) in hits.iter().enumerate() {
            check(canceled)?;
            let context = search.context(ordinal).map_err(AppError::from)?.ok_or(ObservedReaderError::InvalidRange)?;
            let start = context_bytes.len();
            if context.bytes().len() > context_bytes.capacity() - start { return Err(AppError::Admission.into()); }
            context_bytes.extend_from_slice(context.bytes());
            hit_contexts.push(HitContext { requested: context.requested_range(), original: context.original_range(),
                start, len: context.bytes().len() });
        }
        let sha256 = if hits.is_empty() || !shared_literal { None } else { Some(extent_sha256(witness, canceled)?) };
        let mut witnesses = reserve(if shared_literal { 0 } else { hits.len() })?;
        if !shared_literal {
            for (ordinal, _) in hits.iter().enumerate() {
                check(canceled)?;
                let bytes = search.witness_bytes(ordinal).map_err(AppError::from)?;
                let spelling = search.matched_text(ordinal).map_err(AppError::from)?;
                let mut text = String::new();
                text.try_reserve_exact(spelling.len()).map_err(|_| AppError::Admission)?;
                if text.capacity() > spelling.len() { return Err(AppError::Admission.into()); }
                text.push_str(spelling);
                let mut retained = reserve(bytes.len())?;
                retained.extend_from_slice(bytes);
                witnesses.push(SearchWitness { text, bytes: retained, sha256: extent_sha256(bytes, canceled)? });
            }
        }
        check(canceled)?;
        Ok(Self { request: search.request(), generation: search.generation(), encoding,
            observed_length: search.observed_length(), final_length: report.final_length(),
            consistency: report.consistency(), state: search.state(), io: search.stats(),
            matches_seen: search.matches_seen(), count_all_matches: search.count_all_matches(), kind, case_sensitive,
            expression, expression_qualified: search.expression_qualified(), regex,
            regex_transitions: search.regex_transitions(),
            page_start_after: search.page_start_after(),
            unsupported_at: search.unsupported_at(), max_matches, max_scan_bytes,
            literal_text, raw_needle: retained_raw_needle, literal_bytes, sha256, witnesses, hits, hit_contexts, context_bytes, _lease: lease })
    }
    fn context(&self, ordinal: usize) -> Result<stream_context::Context<'_>, ObservedReaderError> {
        let hit = self.hits.get(ordinal).ok_or(ObservedReaderError::MissingHit)?;
        let context = self.hit_contexts.get(ordinal).ok_or(ObservedReaderError::MissingHit)?;
        let end = context.start.checked_add(context.len).ok_or(ObservedReaderError::InvalidRange)?;
        let bytes = self.context_bytes.get(context.start..end).ok_or(ObservedReaderError::InvalidRange)?;
        let encoding = match self.encoding {
            ObservedReaderEncoding::Utf8 => DetectedEncoding::Utf8 { has_bom: context.original.start().get() == 0
                && bytes.starts_with(&[0xef, 0xbb, 0xbf]) },
            ObservedReaderEncoding::Utf16Le => DetectedEncoding::Utf16Le,
            ObservedReaderEncoding::Utf16Be => DetectedEncoding::Utf16Be,
        };
        Ok(stream_context::Context { request: self.request, generation: self.generation,
            observed_length: self.observed_length,
            encoding: if self.kind == ObservedReaderSearchKind::RawBytes { None } else { Some(encoding) }, requested: context.requested,
            original: context.original, matched: hit.original_range(), bytes })
    }
    fn witness(&self, ordinal: usize) -> Result<(Option<&str>, &[u8], Sha256Digest), ObservedReaderError> {
        self.hits.get(ordinal).ok_or(ObservedReaderError::MissingHit)?;
        if self.shares_literal() {
            Ok(((self.kind != ObservedReaderSearchKind::RawBytes).then_some(self.literal_text.as_str()),
                &self.literal_bytes, self.sha256.ok_or(ObservedReaderError::MissingHit)?))
        } else {
            let witness = self.witnesses.get(ordinal).ok_or(ObservedReaderError::MissingHit)?;
            Ok((Some(witness.text.as_str()), &witness.bytes, witness.sha256))
        }
    }
    fn witness_bytes(&self) -> usize {
        if self.shares_literal() { self.literal_bytes.len() } else { self.witnesses.iter().map(|witness| witness.bytes.len()).sum() }
    }
    fn shares_literal(&self) -> bool { self.case_sensitive && self.kind != ObservedReaderSearchKind::Regex }
    fn complete(&self) -> bool {
        self.state == StreamReadState::Complete && self.consistency == ExtentConsistency::UnchangedMetadata
    }
}

fn scan<'needle>(file: File, request: CaptureRequest, needle: &'needle StreamingNeedle,
    options: StreamReadOptions, budget: &ResourceBudget, allocations: [ResourceAllocationId; 2],
    start_after: u64, count_all_matches: bool, canceled: &mut impl FnMut() -> bool)
    -> (Result<FileSearchReport<'needle>, ObservedReaderError>, StreamReadStats) {
    let mut io = StreamReadStats::default();
    let result = (|| {
        check(canceled)?;
        let mut scan = FileSearch::new_page(file, request, needle, options,
            start_after, count_all_matches, budget, allocations[0])
            .and_then(|scan| scan.with_context(StreamContextOptions {
                before_bytes: stream_context::BEFORE_BYTES, after_bytes: stream_context::AFTER_BYTES,
            }, budget, allocations[1])).map_err(AppError::from)?;
        while scan.state() == StreamReadState::Pending {
            let step = scan.step(StreamReadStep::default(), options.generation, &mut *canceled);
            io = scan.stats(); // Include attempted I/O even if this step fails.
            step.map_err(AppError::from)?;
        }
        if scan.state() == StreamReadState::Canceled { return Err(ObservedReaderError::Canceled); }
        check(canceled)?;
        if let StreamReadState::Failed(error) = scan.state() { return Err(AppError::from(error).into()); }
        Ok(scan.finish().map_err(AppError::from)?)
    })();
    (result, io)
}

fn encode_mode(out: &mut Output, kind: ObservedReaderSearchKind, case_sensitive: bool)
    -> Result<(), ObservedReaderError> {
    out.literal(",\"mode\":")?; out.quoted(kind.realized(case_sensitive))?;
    out.literal(",\"requested_mode\":")?; out.quoted(kind.requested())?;
    out.literal(",\"realized_mode\":")?; out.quoted(kind.realized(case_sensitive))?;
    out.literal(",\"case_sensitive\":")?; out.boolean(case_sensitive)?;
    if kind == ObservedReaderSearchKind::Occurrences {
        out.literal(",\"evidence_level\":\"whole-token-text-candidate\",\"includes_comments_and_literals\":true,\"compiler_resolved\":false,\"semantic_complete\":false")?;
    }
    Ok(())
}

fn encode_query(out: &mut Output, query: &AcceptedSearch) -> Result<(), ObservedReaderError> {
    encode_mode(out, query.kind, query.case_sensitive)?;
    if query.kind == ObservedReaderSearchKind::RawBytes {
        out.literal(",\"needle_hex\":")?; out.hex(&query.raw_needle)?;
    }
    if let Some(expression) = &query.expression {
        expression.encode(out, "same-observed-stream", query.expression_qualified)?;
    }
    if let Some(regex) = &query.regex {
        regex.encode(out, "observed-stream")?;
        out.literal(",\"max_regex_work\":")?; out.integer(regex.maximum_work)?;
        out.literal(",\"regex_transitions\":")?;
        out.integer(query.regex_transitions.ok_or(ObservedReaderError::InvalidRange)?)?;
    }
    out.literal(",\"query_generation\":")?; out.integer(query.generation.get())?;
    out.literal(",\"search_observation\":")?; out.integer(query.request.revision().get())?;
    out.literal(",\"page_start_after\":")?; out.integer(query.page_start_after)?;
    out.literal(",\"skipped_matches\":")?; out.integer(query.page_start_after.min(query.matches_seen))?;
    out.literal(",\"page_has_more_matches\":")?;
    out.boolean(query.matches_seen.saturating_sub(query.page_start_after) > query.hits.len() as u64)?;
    out.literal(",\"encoding\":")?; out.quoted(query.encoding.code())?;
    out.literal(",\"encoding_basis\":")?;
    out.quoted(if query.kind == ObservedReaderSearchKind::RawBytes { "display-only-for-raw-search" }
        else { "explicit-for-this-search" })?;
    out.literal(",\"retention\":")?;
    out.quoted(if query.kind == ObservedReaderSearchKind::Regex { "match-witnesses-and-bounded-context" }
        else { "literal-witnesses-and-bounded-context" })?;
    out.literal(",\"context_before_bytes\":")?;
    out.integer(stream_context::BEFORE_BYTES as u64)?;
    out.literal(",\"context_after_bytes\":")?; out.integer(stream_context::AFTER_BYTES as u64)?;
    out.literal(",\"retained_context_bytes\":")?; out.integer(query.context_bytes.len() as u64)?;
    out.literal(",\"observed_length\":")?;
    out.integer(query.observed_length.get())?;
    out.literal(",\"final_observed_length\":")?;
    if let Some(length) = query.final_length { out.integer(length.get())?; } else { out.literal("null")?; }
    out.literal(",\"consistency\":")?;
    out.quoted(match query.consistency {
        ExtentConsistency::UnchangedMetadata => "unchanged-metadata-not-atomic",
        ExtentConsistency::ChangedDuringRead => "changed-during-read",
        ExtentConsistency::ShortRead => "short-read",
        _ => "metadata-unavailable",
    })?;
    out.literal(",\"state\":")?; out.quoted(query.state.code())?;
    out.literal(",\"input_complete\":")?; out.boolean(query.state == StreamReadState::Complete)?;
    out.literal(",\"search_complete\":")?; out.boolean(query.complete())?;
    out.literal(",\"count_all_matches\":")?; out.boolean(query.count_all_matches)?;
    out.literal(",\"match_count_complete\":")?; out.boolean(query.complete())?;
    Ok(())
}

fn reserve<T>(capacity: usize) -> Result<Vec<T>, ObservedReaderError> {
    let mut values = Vec::new();
    values.try_reserve_exact(capacity).map_err(|_| AppError::Admission)?;
    if values.capacity() > capacity { return Err(AppError::Admission.into()); }
    Ok(values)
}

