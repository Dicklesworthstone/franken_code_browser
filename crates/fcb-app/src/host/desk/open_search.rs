#![forbid(unsafe_code)]

//! Find across the exact captures displayed by the open reading panes.
//!
//! A scope pins at most eight immutable DeskViews, deduplicated by file/revision.
//! Later pages replay those bytes and the same compiled pattern, never today's
//! pane membership or a display label as a pathname. Pane Find is independent.
//! Every visited member counts its whole admitted input so unsupported text and
//! source-local ordinals cannot change merely because a different page is kept.
//! COUNT=false may stop between members after proving a later match exists.
//! Aggregate byte admission charges read-ahead as well as matched/scanned bytes.

use std::{mem::size_of, sync::Arc};
use fcb::search::{CaptureRequest, ParsedQuery, ReaderSearch, StreamReadOptions,
    StreamReadState, StreamReadStep, StreamingNeedle, MAX_QUERY_LEN, MAX_QUERY_TOKENS};
use fcb::search::regex::RegexCoverage;
use fcb::ui::reading_panes::desk::MAX_DESK_PANES;
use super::{AppError, ByteLength, ByteRange, DeskChange, DeskCommand, DeskError, DeskFindMode,
    DeskFindOptions, DeskPaneId, DeskSession, DeskSessionError, DeskView, HostResponse,
    Output, OutputError, QueryGeneration, ResourceLease, EXIT_OK,
    EXIT_PARTIAL, MAX_DESK_MATCHES, MAX_DESK_NEEDLE_BYTES, check, optional};

#[path = "open_regex.rs"]
mod regex;
pub use regex::{MAX_OPEN_REGEX_MATCH_BYTES, MAX_OPEN_REGEX_TRANSITIONS};

/// Shared Unicode-lowercase matching retains at most twelve original/decoded
/// UTF-8 bytes per query byte. Exact literal/identifier witnesses are smaller.
pub const MAX_OPEN_MATCH_BYTES: usize = 12 * MAX_DESK_NEEDLE_BYTES;

struct FrozenSource {
    preferred: DeskPaneId,
    panes: Vec<DeskPaneId>,
    view: DeskView,
}

enum OpenPattern {
    Streaming(StreamingNeedle),
    Regex(regex::AdmittedRegex),
}
impl OpenPattern {
    fn max_witness_bytes(&self) -> usize {
        match self { Self::Streaming(pattern) => pattern.max_witness_bytes(),
            Self::Regex(_) => MAX_OPEN_REGEX_MATCH_BYTES }
    }
    fn is_regex(&self) -> bool { matches!(self, Self::Regex(_)) }
}

struct OpenScope {
    generation: u64,
    model_revision: u64,
    needle: String,
    options: DeskFindOptions,
    max_matches: usize,
    max_scan_bytes: u64,
    pane_count: usize,
    sources: Vec<FrozenSource>,
    pattern: OpenPattern,
    _lease: ResourceLease,
}

#[derive(Clone, Copy)]
enum OpenMemberState {
    Streaming(StreamReadState),
    Regex(RegexCoverage),
    RegexSourceLimit,
}
impl OpenMemberState {
    fn complete(self) -> bool {
        matches!(self, Self::Streaming(StreamReadState::Complete) | Self::Regex(RegexCoverage::Complete))
    }
    fn code(self) -> &'static str {
        match self {
            Self::Streaming(state) => state.code(),
            Self::Regex(RegexCoverage::Complete) => "complete-observed-input",
            Self::Regex(state) => state.code(),
            Self::RegexSourceLimit => "regex-source-limit",
        }
    }
}

#[derive(Clone, Copy, Default)]
struct MemberStats {
    state: Option<OpenMemberState>,
    matches_seen: u64,
    scanned_bytes: u64,
    bytes_read: u64,
    skipped_matches: u64,
    unsupported_at: Option<u64>,
    expression_qualified: Option<bool>,
    transitions: u64,
}
impl MemberStats {
    fn complete(self) -> bool { self.state.is_some_and(OpenMemberState::complete) }
}

struct OpenHit {
    source: usize,
    global_occurrence: u64,
    source_occurrence: u64,
    range: ByteRange,
    text: String,
}

struct OpenPage {
    generation: u64,
    start_after: u64,
    matches_seen: u64,
    bytes_read: u64,
    scanned_bytes: u64,
    transitions: u64,
    members: Vec<MemberStats>,
    hits: Vec<OpenHit>,
    _lease: ResourceLease,
}
impl OpenPage {
    fn complete(&self) -> bool { self.members.iter().all(|member| member.complete()) }
    fn has_more(&self, retained: usize) -> bool {
        self.matches_seen.saturating_sub(self.start_after) > retained as u64
    }
    fn next_after(&self, retained: usize) -> Option<u64> {
        if retained == 0 || !self.has_more(retained) { return None; }
        self.start_after.checked_add(retained as u64)
    }
}

pub(super) struct AcceptedOpenQuery {
    scope: Arc<OpenScope>,
    page: OpenPage,
}

impl DeskSession {
    /// Separate from pane-local Find; its attempt counter and retained rows do
    /// not replace or invalidate the pane query's accepted generation.
    pub fn accepted_open_query(&self) -> Option<u64> {
        self.open_query.as_ref().map(|query| query.page.generation)
    }

    /// Freeze the currently open panes, deduplicating only equal exact source
    /// identities. History/bookmark-only sources and observed excerpts are not
    /// part of this scope. Query compilation precedes source pinning/scanning.
    ///
    /// Complete source counts, coverage and retained rows are separate facts.
    /// Scope occurrence IDs are dense observed matches in frozen source order;
    /// an unavailable source makes the total incomplete, not a proven no-match.
    /// Failed/canceled replacements leave the previous scope/page activatable.
    pub fn search_open_captures(&mut self, expected: u64, generation: u64,
        needle: &str, max_matches: usize, max_scan_bytes: u64, options: DeskFindOptions,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskSessionError> {
        self.validate_open_revision(expected)?;
        if needle.is_empty() || needle.len() > MAX_DESK_NEEDLE_BYTES
            || max_matches > MAX_DESK_MATCHES {
            return Err(DeskError::InvalidLimits.into());
        }
        self.claim_open_generation(generation)?;
        check(&mut canceled)?;
        let [pattern_id, expression_id] = self.ids()?;
        let pattern = match options.mode {
            DeskFindMode::Literal => StreamingNeedle::text_matching(self.desk.owner(),
                needle, options.case_sensitive, &self.budget, pattern_id)?,
            DeskFindMode::Identifier => StreamingNeedle::identifier_matching(self.desk.owner(),
                needle, options.case_sensitive, &self.budget, pattern_id)?,
            DeskFindMode::Expression => {
                let charge = size_of::<ParsedQuery>() + MAX_QUERY_LEN * 32
                    + MAX_QUERY_TOKENS * 8 * size_of::<String>();
                let _parse_lease = self.budget.try_reserve_managed(self.desk.owner(), expression_id,
                    ByteLength::new(charge as u64)).map_err(|_| AppError::Admission)?;
                let parsed = ParsedQuery::parse(needle)?;
                if !parsed.path_filters.is_empty() || !parsed.lang_filters.is_empty() {
                    return Err(DeskSessionError::ExpressionScopeUnsupported);
                }
                StreamingNeedle::expression(self.desk.owner(), &parsed,
                    options.case_sensitive, &self.budget, pattern_id)?
            }
        };
        if pattern.max_witness_bytes() > MAX_OPEN_MATCH_BYTES {
            return Err(DeskError::InvalidLimits.into());
        }
        let scope = self.freeze_open_scope(expected, generation, needle, max_matches,
            max_scan_bytes, options, OpenPattern::Streaming(pattern), &mut canceled)?;
        let page = self.scan_open_scope(&scope, generation, options.start_after, &mut canceled)?;
        self.accept_open_page("find-captures", scope, page, &mut canceled)
    }

    #[allow(clippy::too_many_arguments)]
    fn freeze_open_scope(&mut self, expected: u64, generation: u64, needle: &str,
        max_matches: usize, max_scan_bytes: u64, options: DeskFindOptions,
        pattern: OpenPattern, canceled: &mut impl FnMut() -> bool)
        -> Result<Arc<OpenScope>, DeskSessionError> {
        // Includes the Arc header, query string, source/alias vectors and their
        // bounded metadata before any of those allocations or view clones.
        let charge = size_of::<OpenScope>() + 128 + needle.len()
            + MAX_DESK_PANES * (size_of::<FrozenSource>()
                + MAX_DESK_PANES * size_of::<DeskPaneId>());
        let id = self.next_id()?;
        let lease = self.budget.try_reserve_managed(self.desk.owner(), id,
            ByteLength::new(charge as u64)).map_err(|_| AppError::Admission)?;
        let mut pane_ids = [None; MAX_DESK_PANES];
        let pane_count = self.desk.panes().len();
        if pane_count > MAX_DESK_PANES { return Err(DeskError::PaneLimit.into()); }
        for (index, pane) in self.desk.panes().iter().enumerate() {
            pane_ids[index] = Some(self.desk.pane_id(pane.id)?);
        }
        let mut sources: Vec<FrozenSource> = reserve(MAX_DESK_PANES)?;
        for pane in pane_ids.into_iter().flatten() {
            check(canceled)?;
            let source = self.desk.source(pane, expected)?;
            if let Some(existing) = sources.iter_mut().find(|candidate| {
                candidate.view.source().file() == source.file()
                    && candidate.view.source().revision() == source.revision()
            }) {
                // Identity equality never licenses substituting another byte
                // allocation. The desk normally enforces this at adoption.
                if !std::ptr::eq(existing.view.source().bytes(), source.bytes()) {
                    return Err(DeskError::IdentityConflict.into());
                }
                existing.panes.push(pane);
            } else {
                let id = self.next_id()?;
                let view = self.desk.view(pane, expected, id)?;
                let mut panes = reserve(MAX_DESK_PANES)?;
                panes.push(pane);
                sources.push(FrozenSource { preferred: pane, panes, view });
            }
        }
        Ok(Arc::new(OpenScope { generation, model_revision: expected,
            needle: copy_text(needle)?, options, max_matches, max_scan_bytes,
            pane_count, sources, pattern, _lease: lease }))
    }

    /// Continue after the actual emitted row prefix of the current page. This
    /// never freezes today's open panes or changes any matching/budget option.
    /// Skipped matches and source prefixes consume the same scan allowance.
    pub fn next_open_capture_matches(&mut self, expected: u64, accepted_generation: u64,
        generation: u64, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, DeskSessionError> {
        self.validate_open_revision(expected)?;
        let accepted = self.open_query.as_ref().ok_or(DeskSessionError::MissingQuery)?;
        if accepted.page.generation != accepted_generation { return Err(DeskSessionError::StaleQuery); }
        let start = accepted.page.next_after(accepted.page.hits.len())
            .ok_or(DeskSessionError::NoMoreMatches)?;
        let scope = Arc::clone(&accepted.scope);
        self.claim_open_generation(generation)?;
        check(&mut canceled)?;
        let page = self.scan_open_scope(&scope, generation, start, &mut canceled)?;
        self.accept_open_page("find-captures-next", scope, page, &mut canceled)
    }

    /// Select the captured range in the preferred pane if it still displays
    /// that capture; otherwise use the first current exact alias. Closing all
    /// aliases leaves the frozen query readable but its hit cannot be activated.
    /// No source is reopened and no changed pane is silently retargeted.
    pub fn activate_open_capture_hit(&mut self, expected: u64, attempt: u64,
        generation: u64, hit: usize, mut canceled: impl FnMut() -> bool)
        -> Result<DeskChange, DeskSessionError> {
        self.validate_mutation(expected, attempt)?;
        check(&mut canceled)?;
        let query = self.open_query.as_ref().ok_or(DeskSessionError::MissingQuery)?;
        if query.page.generation != generation { return Err(DeskSessionError::StaleQuery); }
        let hit = query.page.hits.get(hit).ok_or(DeskSessionError::MissingHit)?;
        let source = &query.scope.sources[hit.source];
        let capture = source.view.source();
        let matches = |pane| self.desk.source(pane, expected).is_ok_and(|current| {
            current.file() == capture.file() && current.revision() == capture.revision()
                && std::ptr::eq(current.bytes(), capture.bytes())
        });
        let pane = if matches(source.preferred) { Some(source.preferred) } else {
            self.desk.panes().iter().filter_map(|pane| self.desk.pane_id(pane.id).ok())
                .find(|pane| matches(*pane))
        }.ok_or(DeskSessionError::StaleQuery)?;
        let range = hit.range;
        self.apply(expected, attempt, DeskCommand::Navigate { pane,
            offset: range.start().get(), selection: Some(range) }, canceled)
    }

    /// Clear only this collection query after its response is prepared. Pane
    /// Find and query-attempt high-water remain independent and unchanged.
    pub fn clear_open_capture_query(&mut self, expected: u64, generation: u64,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskSessionError> {
        self.validate_open_revision(expected)?;
        if self.accepted_open_query() != Some(generation) { return Err(DeskSessionError::StaleQuery); }
        check(&mut canceled)?;
        let mut out = self.output("clear-capture-query")?;
        out.literal(",\"query_generation\":")?; out.integer(generation)?;
        out.literal(",\"accepted_capture_query_generation\":null}\n")?;
        let response = self.finish(out, EXIT_OK, &mut canceled)?;
        check(&mut canceled)?;
        self.open_query = None;
        Ok(response)
    }

    fn validate_open_revision(&self, expected: u64) -> Result<(), DeskSessionError> {
        if expected != self.desk.revision() { return Err(DeskError::StaleRevision.into()); }
        Ok(())
    }
    fn claim_open_generation(&mut self, generation: u64) -> Result<(), DeskSessionError> {
        if generation == 0 || generation <= self.last_open_query_attempt {
            return Err(DeskSessionError::StaleQuery);
        }
        self.last_open_query_attempt = generation;
        Ok(())
    }

    fn scan_open_scope(&mut self, scope: &OpenScope, generation: u64, start_after: u64,
        canceled: &mut impl FnMut() -> bool) -> Result<OpenPage, DeskSessionError> {
        let charge = scope.max_matches.checked_mul(size_of::<OpenHit>() + scope.pattern.max_witness_bytes())
            .and_then(|n| n.checked_add(size_of::<OpenPage>() + 128
                + scope.sources.len() * size_of::<MemberStats>()))
            .ok_or(AppError::Admission)?;
        let id = self.next_id()?;
        let lease = self.budget.try_reserve_managed(self.desk.owner(), id,
            ByteLength::new(charge as u64)).map_err(|_| AppError::Admission)?;
        let mut members = reserve(scope.sources.len())?;
        members.resize(scope.sources.len(), MemberStats::default());
        let mut page = OpenPage { generation, start_after, matches_seen: 0, bytes_read: 0,
            scanned_bytes: 0, transitions: 0, members, hits: reserve(scope.max_matches)?, _lease: lease };
        let pattern = match &scope.pattern {
            OpenPattern::Streaming(pattern) => pattern,
            OpenPattern::Regex(compiled) => {
                self.scan_open_regex(scope, compiled, &mut page, canceled)?;
                return Ok(page);
            }
        };
        let qgen = QueryGeneration::new(self.desk.owner(), generation)
            .map_err(|_| DeskError::IdentityExhausted)?;
        for (source_index, source) in scope.sources.iter().enumerate() {
            check(canceled)?;
            let remaining = scope.max_scan_bytes.checked_sub(page.bytes_read).ok_or(AppError::InvalidRange)?;
            let capture = source.view.source();
            if remaining == 0 && !capture.bytes().is_empty() { break; }
            let request = CaptureRequest::new(capture.file(), capture.revision())
                .map_err(|_| DeskError::OwnerMismatch)?;
            let mut options = StreamReadOptions::new(qgen);
            options.max_matches = scope.max_matches - page.hits.len();
            options.max_bytes = remaining;
            let worker = self.next_id()?;
            let skip = start_after.saturating_sub(page.matches_seen);
            // Full per-member counting is intentional even for bounded scope
            // queries: a later malformed chunk must not retroactively change
            // that member's contribution when another result page is requested.
            let mut scan = ReaderSearch::new_page(capture.bytes(), request,
                ByteLength::new(capture.bytes().len() as u64), pattern, options,
                skip, true, &self.budget, worker)?;
            while scan.state() == StreamReadState::Pending {
                scan.step(StreamReadStep::default(), qgen, &mut *canceled)?;
            }
            let (_, report) = scan.finish()?;
            check(canceled)?;
            if report.state() == StreamReadState::Canceled { return Err(DeskError::Canceled.into()); }
            if let StreamReadState::Failed(error) = report.state() { return Err(error.into()); }
            let stats = report.stats();
            if stats.bytes_read > remaining || report.hits().len() > options.max_matches {
                return Err(AppError::InvalidRange.into());
            }
            page.members[source_index] = MemberStats { state: Some(OpenMemberState::Streaming(report.state())),
                matches_seen: report.matches_seen(), scanned_bytes: stats.scanned_bytes,
                bytes_read: stats.bytes_read, skipped_matches: report.skipped_matches(),
                unsupported_at: report.unsupported_at().map(|offset| offset.get()),
                expression_qualified: report.expression_qualified(), transitions: 0 };
            for (ordinal, hit) in report.hits().iter().enumerate() {
                check(canceled)?;
                let range = hit.original_range();
                let (start, end) = range.as_usize_bounds().map_err(|_| AppError::InvalidRange)?;
                let bytes = capture.bytes().get(start..end).ok_or(AppError::InvalidRange)?;
                let text = report.matched_text(ordinal)?;
                if bytes != report.witness_bytes(ordinal)? || bytes.len() > MAX_OPEN_MATCH_BYTES
                    || text.len() > pattern.max_witness_bytes() {
                    return Err(AppError::InvalidRange.into());
                }
                let global = page.matches_seen.checked_add(hit.occurrence_id()).ok_or(AppError::InvalidRange)?;
                // Rows are a dense observed-match window, including lowercase
                // expansion hits that can share an original source range.
                if global != start_after.checked_add(page.hits.len() as u64 + 1).ok_or(AppError::InvalidRange)? {
                    return Err(AppError::InvalidRange.into());
                }
                page.hits.push(OpenHit { source: source_index, global_occurrence: global,
                    source_occurrence: hit.occurrence_id(), range, text: copy_text(text)? });
            }
            page.matches_seen = page.matches_seen.checked_add(report.matches_seen()).ok_or(AppError::InvalidRange)?;
            page.bytes_read = page.bytes_read.checked_add(stats.bytes_read).ok_or(AppError::InvalidRange)?;
            page.scanned_bytes = page.scanned_bytes.checked_add(stats.scanned_bytes).ok_or(AppError::InvalidRange)?;
            let state = report.state();
            drop(report);
            // Unsupported source text is an explicit unavailable member, not a
            // reason to hide every later healthy capture in this frozen scope.
            if !matches!(state, StreamReadState::Complete | StreamReadState::UnsupportedText)
                || (!scope.options.count_all_matches && page.has_more(page.hits.len())) { break; }
        }
        check(canceled)?;
        Ok(page)
    }

    fn accept_open_page(&mut self, command: &str, scope: Arc<OpenScope>, mut page: OpenPage,
        canceled: &mut impl FnMut() -> bool) -> Result<HostResponse, DeskSessionError> {
        let mut count = page.hits.len();
        let response = loop {
            match self.encode_open_page(command, &scope, &page, count, canceled) {
                // Retain a complete JSON prefix of rows, never a clipped field.
                // Its actual count determines the next cursor and activation.
                Err(DeskSessionError::Output(OutputError::Limit)) if count > 1 => count /= 2,
                result => break result?,
            }
        };
        check(canceled)?;
        page.hits.truncate(count);
        self.open_query = Some(AcceptedOpenQuery { scope, page });
        Ok(response)
    }

    fn encode_open_page(&mut self, command: &str, scope: &OpenScope, page: &OpenPage,
        count: usize, canceled: &mut impl FnMut() -> bool) -> Result<HostResponse, DeskSessionError> {
        check(canceled)?;
        let mut out = self.output(command)?;
        let complete = page.complete();
        out.literal(",\"scope\":\"open-desk-captures\",\"occurrence_basis\":\"observed-matches-in-frozen-source-order\",\"query_generation\":")?;
        out.integer(page.generation)?;
        out.literal(",\"scope_generation\":")?; out.integer(scope.generation)?;
        out.literal(",\"scope_model_revision\":")?; out.integer(scope.model_revision)?;
        let mode = match &scope.pattern {
            OpenPattern::Regex(_) => "decoded-text-regex",
            OpenPattern::Streaming(_) => match scope.options.mode {
                DeskFindMode::Literal if scope.options.case_sensitive => "exact-decoded-literal",
                DeskFindMode::Literal => "unicode-lowercase-literal",
                DeskFindMode::Expression => "decoded-text-expression",
                DeskFindMode::Identifier => "whole-token-text-candidate",
            },
        };
        out.literal(",\"mode\":")?; out.quoted(mode)?;
        out.literal(",\"needle\":")?; out.quoted(&scope.needle)?;
        out.literal(",\"case_sensitive\":")?; out.boolean(scope.options.case_sensitive)?;
        out.literal(",\"count_all_matches\":")?; out.boolean(scope.options.count_all_matches)?;
        for (key, value) in [ ("retained_limit", scope.max_matches as u64), ("max_scan_bytes", scope.max_scan_bytes),
            ("page_start_after", page.start_after), ("skipped_matches", page.start_after.min(page.matches_seen)),
            ("scan_bytes_read", page.bytes_read), ("scanned_bytes", page.scanned_bytes),
            ("matches_seen", page.matches_seen), ("retained_hits", count as u64),
            ("pane_count", scope.pane_count as u64), ("source_count", scope.sources.len() as u64),
            ("duplicate_panes", (scope.pane_count - scope.sources.len()) as u64),
            ("complete_sources", page.members.iter().filter(|member| member.complete()).count() as u64),
            ("unavailable_sources", page.members.iter().filter(|member| member.state.is_some() && !member.complete()).count() as u64),
            ("unexamined_sources", page.members.iter().filter(|member| member.state.is_none()).count() as u64) ] {
            field(&mut out, key)?; out.integer(value)?;
        }
        out.literal(",\"next_start_after\":")?; optional(&mut out, page.next_after(count))?;
        out.literal(",\"has_more_matches\":")?; out.boolean(page.has_more(count))?;
        out.literal(",\"search_complete\":")?; out.boolean(complete)?;
        out.literal(",\"match_count_complete\":")?; out.boolean(complete)?;
        out.literal(",\"rows_truncated\":")?; out.boolean(page.matches_seen > count as u64)?;
        if let OpenPattern::Regex(compiled) = &scope.pattern {
            compiled.encode(&mut out, page.transitions)?;
        } else if scope.options.mode == DeskFindMode::Expression {
            out.literal(",\"query_syntax\":\"fcb-bounded-expression/1\",\"predicate_scope\":\"one-retained-capture\",\"primary_needle\":")?;
            let OpenPattern::Streaming(pattern) = &scope.pattern else { return Err(AppError::InvalidRange.into()); };
            out.quoted(pattern.text_value().ok_or(AppError::InvalidRange)?)?;
        }
        out.literal(",\"sources\":[")?;
        for (index, (source, member)) in scope.sources.iter().zip(&page.members).enumerate() {
            check(canceled)?;
            if index > 0 { out.literal(",")?; }
            let capture = source.view.source();
            out.literal("{\"source_index\":")?; out.integer(index as u64)?;
            out.literal(",\"preferred_pane\":")?; out.integer(source.preferred.get())?;
            out.literal(",\"panes\":[")?;
            for (i, pane) in source.panes.iter().enumerate() {
                if i > 0 { out.literal(",")?; } out.integer(pane.get())?;
            }
            out.literal("],\"file_id\":")?; out.integer(capture.file().get())?;
            out.literal(",\"source_revision\":")?; out.integer(capture.revision().get())?;
            out.literal(",\"label\":")?; out.quoted(capture.logical_path())?;
            out.literal(",\"source_bytes\":")?; out.integer(capture.bytes().len() as u64)?;
            out.literal(",\"state\":")?; out.quoted(member.state.map_or("unexamined", OpenMemberState::code))?;
            out.literal(",\"search_complete\":")?; out.boolean(member.complete())?;
            out.literal(",\"match_count_complete\":")?; out.boolean(member.complete())?;
            for (key, value) in [("matches_seen", member.matches_seen), ("scanned_bytes", member.scanned_bytes),
                ("scan_bytes_read", member.bytes_read), ("skipped_matches", member.skipped_matches),
                ("retained_hits", page.hits[..count].iter().filter(|hit| hit.source == index).count() as u64)] {
                field(&mut out, key)?; out.integer(value)?;
            }
            out.literal(",\"unsupported_at\":")?; optional(&mut out, member.unsupported_at)?;
            out.literal(",\"expression_qualified\":")?;
            match member.expression_qualified { Some(value) => out.boolean(value)?, None => out.literal("null")? }
            if scope.pattern.is_regex() { out.literal(",\"transitions\":")?; out.integer(member.transitions)?; }
            out.literal("}")?;
        }
        out.literal("],\"hits\":[")?;
        for (index, hit) in page.hits[..count].iter().enumerate() {
            check(canceled)?;
            if index > 0 { out.literal(",")?; }
            let source = &scope.sources[hit.source];
            let capture = source.view.source();
            out.literal("{\"hit\":")?; out.integer(index as u64)?;
            out.literal(",\"source_index\":")?; out.integer(hit.source as u64)?;
            out.literal(",\"scope_occurrence_id\":")?; out.integer(hit.global_occurrence)?;
            out.literal(",\"source_occurrence_id\":")?; out.integer(hit.source_occurrence)?;
            out.literal(",\"file_id\":")?; out.integer(capture.file().get())?;
            out.literal(",\"source_revision\":")?; out.integer(capture.revision().get())?;
            out.literal(",\"preferred_pane\":")?; out.integer(source.preferred.get())?;
            out.literal(",\"original_range\":")?; out.range(hit.range)?;
            out.literal(",\"matched_text\":")?; out.quoted(&hit.text)?;
            out.literal(",\"original_hex\":")?;
            let (start, end) = hit.range.as_usize_bounds().map_err(|_| AppError::InvalidRange)?;
            out.hex(capture.bytes().get(start..end).ok_or(AppError::InvalidRange)?)?;
            out.literal("}")?;
        }
        out.literal("]}\n")?;
        self.finish(out, if complete && page.matches_seen == count as u64 { EXIT_OK } else { EXIT_PARTIAL }, canceled)
    }
}

fn field(out: &mut Output, name: &str) -> Result<(), OutputError> {
    out.literal(",")?; out.quoted(name)?; out.literal(":")
}
fn reserve<T>(count: usize) -> Result<Vec<T>, DeskSessionError> {
    let mut values = Vec::new();
    values.try_reserve_exact(count).map_err(|_| AppError::Admission)?;
    if values.capacity() > count { return Err(AppError::Admission.into()); }
    Ok(values)
}
fn copy_text(text: &str) -> Result<String, DeskSessionError> {
    let mut copy = String::new();
    copy.try_reserve_exact(text.len()).map_err(|_| AppError::Admission)?;
    if copy.capacity() > text.len() { return Err(AppError::Admission.into()); }
    copy.push_str(text);
    Ok(copy)
}
