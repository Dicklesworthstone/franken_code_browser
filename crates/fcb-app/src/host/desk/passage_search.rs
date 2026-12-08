#![forbid(unsafe_code)]

//! Find within the user's saved passage selections, never the unselected
//! decoder context or unknown remainder of a source. Every passage remains a
//! separate annotated item, so overlapping saved selections count separately.
//! Frozen scopes pin existing observed backing without source copies or I/O.

use std::{mem::size_of, sync::Arc};
use fcb::BrowserSession;
use fcb_core::DecodedUtf8Range;
use fcb::search::{ExtentQuery, ExtentQueryOptions, ExtentQueryState,
    ExtentTextOptions, ExtentViewError};
use fcb::ui::reading_panes::desk::{DeskObservation, DeskObservedPassageKind,
    MAX_DESK_BOOKMARKS, MAX_BOOKMARK_LABEL_BYTES, MAX_ANNOTATION_BODY_BYTES};
use super::{AppError, ByteLength, ByteRange, DeskError, DeskSession, DeskSessionError,
    HostResponse, Output, OutputError, QueryGeneration, ResourceLease, check, optional,
    MAX_DESK_MATCHES, MAX_DESK_NEEDLE_BYTES, EXIT_OK, EXIT_PARTIAL};

pub const MAX_PASSAGE_SCAN_BYTES: u64 = 32 * 1024 * 1024;
pub const MAX_PASSAGE_MATCH_BYTES: usize = 12 * MAX_DESK_NEEDLE_BYTES;

struct FrozenPassage {
    observation: Arc<DeskObservation>,
    id: u64,
    sequence: u64,
    selection: ByteRange,
    kind: DeskObservedPassageKind,
    label: String,
    body: String,
}
struct PassageScope {
    generation: u64,
    model_revision: u64,
    needle: Vec<u8>,
    raw: bool,
    case_sensitive: bool,
    max_matches: usize,
    max_scan_bytes: u64,
    passages: Vec<FrozenPassage>,
    _lease: ResourceLease,
}
#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum MemberState { #[default] Unexamined, Complete, Excluded, Unsupported, ByteLimit }
impl MemberState {
    const fn code(self) -> &'static str {
        match self { Self::Unexamined => "unexamined", Self::Complete => "complete",
            Self::Excluded => "excluded-byte-passage", Self::Unsupported => "unsupported-text",
            Self::ByteLimit => "scan-byte-limit" }
    }
}
#[derive(Clone, Copy, Default)]
struct MemberStats { state: MemberState, matches_seen: u64, scanned: u64, skipped: u64 }
struct PassageHit {
    passage: usize,
    occurrence: u64,
    global_occurrence: u64,
    range: ByteRange,
    text_range: Option<DecodedUtf8Range>,
    text: Option<String>,
}
struct PassagePage {
    generation: u64,
    start_after: u64,
    scanned: u64,
    matches_seen: u64,
    members: Vec<MemberStats>,
    hits: Vec<PassageHit>,
    _lease: ResourceLease,
}
impl PassagePage {
    fn complete(&self) -> bool {
        self.members.iter().all(|m| matches!(m.state, MemberState::Complete | MemberState::Excluded))
    }
    fn has_more(&self, count: usize) -> bool { self.matches_seen.saturating_sub(self.start_after) > count as u64 }
    fn next_after(&self, count: usize) -> Option<u64> {
        if count == 0 || !self.has_more(count) { None } else { self.start_after.checked_add(count as u64) }
    }
}
pub(super) struct AcceptedPassageQuery { scope: Arc<PassageScope>, page: PassagePage }

impl DeskSession {
    pub fn accepted_passage_query(&self) -> Option<u64> { self.passage_query.as_ref().map(|q| q.page.generation) }

    /// Search decoded-text passages only. Byte-kind passages are explicitly
    /// excluded even if their bytes happen to form valid Unicode. Literal
    /// matching includes overlaps and optional Unicode lowercase comparison.
    /// Counts are exhaustive only within admitted saved selections.
    pub fn search_kept_passages(&mut self, expected: u64, generation: u64, needle: &str,
        max_matches: usize, max_scan_bytes: u64, start_after: u64, case_sensitive: bool,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskSessionError> {
        self.begin_passage_query(expected, generation, needle.as_bytes(), false, case_sensitive,
            max_matches, max_scan_bytes, start_after, canceled)
    }

    /// Search exact original bytes in every saved selection. NUL, malformed
    /// text, BOMs and split code units are ordinary searchable bytes here.
    pub fn search_kept_passages_bytes(&mut self, expected: u64, generation: u64, needle: &[u8],
        max_matches: usize, max_scan_bytes: u64, start_after: u64,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskSessionError> {
        self.begin_passage_query(expected, generation, needle, true, true,
            max_matches, max_scan_bytes, start_after, canceled)
    }

    fn begin_passage_query(&mut self, expected: u64, generation: u64, needle: &[u8], raw: bool,
        case_sensitive: bool, max_matches: usize, max_scan_bytes: u64, start_after: u64,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskSessionError> {
        self.validate_passage_revision(expected)?;
        if needle.is_empty() || needle.len() > MAX_DESK_NEEDLE_BYTES || max_matches > MAX_DESK_MATCHES
            || max_scan_bytes > MAX_PASSAGE_SCAN_BYTES { return Err(DeskError::InvalidLimits.into()); }
        self.claim_passage_generation(generation)?;
        check(&mut canceled)?;
        let count = self.desk.observed_passages().len();
        if count > MAX_DESK_BOOKMARKS { return Err(DeskError::InvalidLimits.into()); }
        // Metadata can contain the maximum personal note for every record.
        // Existing source leases remain owned by the pinned Arc observations.
        let charge = size_of::<PassageScope>() + 128 + needle.len()
            + count * (size_of::<FrozenPassage>() + MAX_BOOKMARK_LABEL_BYTES + MAX_ANNOTATION_BODY_BYTES);
        let id = self.next_id()?;
        let lease = self.budget.try_reserve_managed(self.desk.owner(), id, ByteLength::new(charge as u64))
            .map_err(|_| AppError::Admission)?;
        let mut passages = reserve(count)?;
        for passage in self.desk.observed_passages() {
            check(&mut canceled)?;
            let observation = self.desk.retained_observation(expected, passage.observation())?;
            passages.push(FrozenPassage { observation, id: passage.id(), sequence: passage.update_sequence(),
                selection: passage.selection(), kind: passage.kind(), label: copy_text(passage.label())?,
                body: copy_text(passage.body())? });
        }
        let mut pattern = reserve(needle.len())?; pattern.extend_from_slice(needle);
        let scope = Arc::new(PassageScope { generation, model_revision: expected, needle: pattern,
            raw, case_sensitive, max_matches, max_scan_bytes, passages, _lease: lease });
        let page = self.scan_passages(&scope, generation, start_after, &mut canceled)?;
        self.accept_passage_page("find-passages", scope, page, &mut canceled)
    }

    /// Continue using the original passage order, extents, notes and selections.
    /// Adding, editing or forgetting a current record cannot rewrite this scope.
    pub fn next_kept_passage_matches(&mut self, expected: u64, accepted_generation: u64,
        generation: u64, mut canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskSessionError> {
        self.validate_passage_revision(expected)?;
        let accepted = self.passage_query.as_ref().ok_or(DeskSessionError::MissingQuery)?;
        if accepted.page.generation != accepted_generation { return Err(DeskSessionError::StaleQuery); }
        let start = accepted.page.next_after(accepted.page.hits.len()).ok_or(DeskSessionError::NoMoreMatches)?;
        let scope = Arc::clone(&accepted.scope);
        self.claim_passage_generation(generation)?;
        let page = self.scan_passages(&scope, generation, start, &mut canceled)?;
        self.accept_passage_page("find-passages-next", scope, page, &mut canceled)
    }

    /// Read one accepted hit's current saved passage with an exact highlight.
    /// This changes no selection, notes, history or model revision. A forgotten
    /// or edited record cannot silently receive an old hit or its note editor.
    pub fn read_kept_passage_hit(&mut self, expected: u64, generation: u64, index: usize,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskSessionError> {
        self.validate_passage_revision(expected)?;
        check(&mut canceled)?;
        let accepted = self.passage_query.as_ref().ok_or(DeskSessionError::MissingQuery)?;
        if accepted.page.generation != generation { return Err(DeskSessionError::StaleQuery); }
        let hit = accepted.page.hits.get(index).ok_or(DeskSessionError::MissingHit)?;
        let scope = Arc::clone(&accepted.scope);
        let source = &scope.passages[hit.passage];
        let current = self.desk.observed_passage(expected, source.id)?;
        let observation = self.desk.retained_observation(expected, current.observation())?;
        if current.update_sequence() != source.sequence || current.selection() != source.selection
            || current.kind() != source.kind || current.label() != source.label || current.body() != source.body
            || !Arc::ptr_eq(&observation, &source.observation) { return Err(DeskSessionError::StaleQuery); }
        // Only scalar coordinates are copied here; original witnesses continue
        // to borrow the retained source while the response is prepared.
        let hit_source = hit.passage;
        let hit_range = hit.range;
        let hit_text_range = hit.text_range;
        let allocation = self.next_id()?;
        let view = BrowserSession::new(self.desk.owner()).open_extent(observation.extent().clone())
            .map_err(ObservedError::from)?;
        let text = if source.kind == DeskObservedPassageKind::DecodedText {
            let qgen = QueryGeneration::new(self.desk.owner(), generation).map_err(|_| DeskError::IdentityExhausted)?;
            let text = view.decode(source.selection, observation.encoding(), qgen, &self.budget, allocation, &mut canceled)
                .map_err(ObservedError::from)?;
            if text.range() != source.selection { return Err(DeskError::SelectionMismatch.into()); }
            if let Some(range) = hit_text_range {
                let selected = text.text_selection(range).map_err(ObservedError::from)?;
                if selected.original_range != hit_range { return Err(DeskError::SelectionMismatch.into()); }
            }
            Some(text)
        } else { None };
        let mut out = self.output("read-passage-hit")?;
        out.literal(",\"query_generation\":")?; out.integer(generation)?;
        out.literal(",\"capture_kind\":\"observed-extent\",\"whole_file_immutable\":false,\"source_reopened\":false,\"observation\":")?;
        super::observations::encode_observation(&mut out, &observation)?;
        out.literal(",\"passage\":")?; encode_passage(&mut out, &scope.passages[hit_source])?;
        out.literal(",\"passage_kind\":")?; out.quoted(super::observations::passage_kind(source.kind))?;
        out.literal(",\"text\":")?;
        if let Some(text) = &text { out.quoted(text.text())?; } else { out.literal("null")?; }
        out.literal(",\"original_hex\":")?; out.hex(view.raw_selection(source.selection).map_err(ObservedError::from)?)?;
        out.literal(",\"contains_replacements\":")?;
        if let Some(text) = &text { out.boolean(text.has_replacements())?; } else { out.literal("null")?; }
        out.literal(",\"text_unavailable_reason\":")?;
        if text.is_some() { out.literal("null")?; } else { out.quoted("original-bytes")?; }
        out.literal(",\"match\":")?;
        let hit = &self.passage_query.as_ref().ok_or(DeskSessionError::MissingQuery)?.page.hits[index];
        encode_hit(&mut out, &scope, hit, index)?;
        out.literal("}\n")?;
        self.finish(out, EXIT_OK, &mut canceled)
    }

    pub fn clear_kept_passage_query(&mut self, expected: u64, generation: u64,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskSessionError> {
        self.validate_passage_revision(expected)?;
        if self.accepted_passage_query() != Some(generation) { return Err(DeskSessionError::StaleQuery); }
        let mut out = self.output("clear-passage-query")?;
        out.literal(",\"query_generation\":")?; out.integer(generation)?;
        out.literal(",\"accepted_passage_query_generation\":null}\n")?;
        let response = self.finish(out, EXIT_OK, &mut canceled)?;
        check(&mut canceled)?;
        self.passage_query = None;
        Ok(response)
    }

    fn validate_passage_revision(&self, expected: u64) -> Result<(), DeskSessionError> {
        if expected != self.desk.revision() { return Err(DeskError::StaleRevision.into()); }
        Ok(())
    }
    fn claim_passage_generation(&mut self, generation: u64) -> Result<(), DeskSessionError> {
        if generation == 0 || generation <= self.last_passage_query_attempt { return Err(DeskSessionError::StaleQuery); }
        self.last_passage_query_attempt = generation;
        Ok(())
    }
    fn scan_passages(&mut self, scope: &PassageScope, generation: u64, start_after: u64,
        canceled: &mut impl FnMut() -> bool) -> Result<PassagePage, DeskSessionError> {
        let charge = size_of::<PassagePage>() + 128 + scope.passages.len() * size_of::<MemberStats>()
            + scope.max_matches * (size_of::<PassageHit>() + if scope.raw { 0 } else { MAX_PASSAGE_MATCH_BYTES });
        let id = self.next_id()?;
        let lease = self.budget.try_reserve_managed(self.desk.owner(), id, ByteLength::new(charge as u64))
            .map_err(|_| AppError::Admission)?;
        let mut members = reserve(scope.passages.len())?;
        members.resize(scope.passages.len(), MemberStats::default());
        let mut page = PassagePage { generation, start_after, scanned: 0, matches_seen: 0,
            members, hits: reserve(scope.max_matches)?, _lease: lease };
        let qgen = QueryGeneration::new(self.desk.owner(), generation).map_err(|_| DeskError::IdentityExhausted)?;
        let mut limited = false;
        for (index, source) in scope.passages.iter().enumerate() {
            check(canceled)?;
            if !scope.raw && source.kind == DeskObservedPassageKind::OriginalBytes {
                page.members[index].state = MemberState::Excluded;
                continue;
            }
            if limited { continue; }
            let view = BrowserSession::new(self.desk.owner()).open_extent(source.observation.extent().clone())
                .map_err(ObservedError::from)?;
            let text = if scope.raw { None } else {
                let id = self.next_id()?;
                match view.decode(source.selection, source.observation.encoding(), qgen, &self.budget, id, &mut *canceled) {
                    Ok(text) if text.range() == source.selection && !text.has_replacements() => Some(text),
                    Ok(_) | Err(ExtentViewError::ContextUnavailable | ExtentViewError::UnsupportedEncoding
                        | ExtentViewError::InvalidRange | ExtentViewError::InvalidLimits) => {
                        page.members[index].state = MemberState::Unsupported;
                        continue;
                    }
                    Err(error) => return Err(ObservedError::from(error).into()),
                }
            };
            let input_len = text.as_ref().map_or(source.selection.len().get(), |text| text.text().len() as u64);
            if input_len > scope.max_scan_bytes.saturating_sub(page.scanned) {
                page.members[index].state = MemberState::ByteLimit;
                limited = true;
                continue;
            }
            let skip = start_after.saturating_sub(page.matches_seen);
            let options = ExtentQueryOptions { generation: qgen, max_matches: scope.max_matches - page.hits.len() };
            let id = self.next_id()?;
            let mut query = if let Some(text) = &text {
                let needle = std::str::from_utf8(&scope.needle).map_err(|_| AppError::InvalidRange)?;
                ExtentQuery::text_page(text, needle, options, skip,
                    ExtentTextOptions { case_sensitive: scope.case_sensitive, count_all_matches: true }, &self.budget, id)?
            } else {
                ExtentQuery::raw_page(&view, source.selection, &scope.needle, options, skip, true, &self.budget, id)?
            };
            while query.state() == ExtentQueryState::Pending { query.step(64 * 1024, qgen, &mut *canceled)?; }
            check(canceled)?;
            if !query.scope_complete() || query.scanned_input_bytes() != input_len {
                return Err(AppError::InvalidRange.into());
            }
            for hit in query.hits() {
                check(canceled)?;
                if hit.original_bytes()?.len() > MAX_PASSAGE_MATCH_BYTES { return Err(AppError::Admission.into()); }
                let spelling = match (text.as_ref(), hit.window_text_range()) {
                    (Some(text), Some(range)) => {
                        let selected = text.text_selection(range).map_err(ObservedError::from)?;
                        if selected.text.len() > MAX_PASSAGE_MATCH_BYTES { return Err(AppError::Admission.into()); }
                        Some(copy_text(selected.text)?)
                    }
                    (None, None) => None,
                    _ => return Err(AppError::InvalidRange.into()),
                };
                let global = page.matches_seen.checked_add(hit.occurrence_id()).ok_or(AppError::InvalidRange)?;
                if global != start_after.checked_add(page.hits.len() as u64 + 1).ok_or(AppError::InvalidRange)? {
                    return Err(AppError::InvalidRange.into());
                }
                page.hits.push(PassageHit { passage: index, occurrence: hit.occurrence_id(), global_occurrence: global,
                    range: hit.original_range(), text_range: hit.window_text_range(), text: spelling });
            }
            page.members[index] = MemberStats { state: MemberState::Complete, matches_seen: query.matches_seen(),
                scanned: input_len, skipped: query.skipped_matches() };
            page.matches_seen = page.matches_seen.checked_add(query.matches_seen()).ok_or(AppError::InvalidRange)?;
            page.scanned = page.scanned.checked_add(input_len).ok_or(AppError::InvalidRange)?;
        }
        Ok(page)
    }

    fn accept_passage_page(&mut self, command: &str, scope: Arc<PassageScope>, mut page: PassagePage,
        canceled: &mut impl FnMut() -> bool) -> Result<HostResponse, DeskSessionError> {
        let mut count = page.hits.len();
        let response = loop {
            match self.encode_passage_page(command, &scope, &page, count, canceled) {
                Err(DeskSessionError::Output(OutputError::Limit)) if count > 1 => count /= 2,
                result => break result?,
            }
        };
        check(canceled)?;
        page.hits.truncate(count);
        self.passage_query = Some(AcceptedPassageQuery { scope, page });
        Ok(response)
    }
    fn encode_passage_page(&mut self, command: &str, scope: &PassageScope, page: &PassagePage,
        count: usize, canceled: &mut impl FnMut() -> bool) -> Result<HostResponse, DeskSessionError> {
        let mut out = self.output(command)?;
        out.literal(",\"scope\":\"kept-passage-selections\",\"occurrence_basis\":\"passage-occurrences-in-frozen-order\",\"query_generation\":")?;
        out.integer(page.generation)?;
        out.literal(",\"scope_generation\":")?; out.integer(scope.generation)?;
        out.literal(",\"scope_model_revision\":")?; out.integer(scope.model_revision)?;
        out.literal(",\"mode\":")?;
        out.quoted(if scope.raw { "original-bytes" } else if scope.case_sensitive { "exact-decoded-literal" } else { "unicode-lowercase-literal" })?;
        out.literal(",\"needle\":")?;
        if scope.raw { out.literal("null")?; } else { out.quoted(std::str::from_utf8(&scope.needle).map_err(|_| AppError::InvalidRange)?)?; }
        out.literal(",\"needle_hex\":")?;
        if scope.raw { out.hex(&scope.needle)?; } else { out.literal("null")?; }
        out.literal(",\"case_sensitive\":")?; out.boolean(scope.case_sensitive)?;
        out.literal(",\"count_all_matches\":true,\"scan_input\":")?;
        out.quoted(if scope.raw { "original-bytes" } else { "decoded-utf8" })?;
        for (key, value) in [("retained_limit", scope.max_matches as u64), ("max_scan_bytes", scope.max_scan_bytes),
            ("page_start_after", page.start_after), ("skipped_matches", page.start_after.min(page.matches_seen)),
            ("scanned_bytes", page.scanned), ("matches_seen", page.matches_seen), ("retained_hits", count as u64),
            ("passage_count", scope.passages.len() as u64),
            ("complete_passages", page.members.iter().filter(|m| m.state == MemberState::Complete).count() as u64),
            ("excluded_passages", page.members.iter().filter(|m| m.state == MemberState::Excluded).count() as u64),
            ("unavailable_passages", page.members.iter().filter(|m| matches!(m.state, MemberState::Unsupported | MemberState::ByteLimit)).count() as u64),
            ("unexamined_passages", page.members.iter().filter(|m| m.state == MemberState::Unexamined).count() as u64)] {
            field(&mut out, key)?; out.integer(value)?;
        }
        out.literal(",\"next_start_after\":")?; optional(&mut out, page.next_after(count))?;
        out.literal(",\"has_more_matches\":")?; out.boolean(page.has_more(count))?;
        out.literal(",\"search_complete\":")?; out.boolean(page.complete())?;
        out.literal(",\"match_count_complete\":")?; out.boolean(page.complete())?;
        out.literal(",\"rows_truncated\":")?; out.boolean(page.matches_seen > count as u64)?;
        out.literal(",\"passages\":[")?;
        for (index, (source, stats)) in scope.passages.iter().zip(&page.members).enumerate() {
            check(canceled)?;
            if index > 0 { out.literal(",")?; }
            out.literal("{\"passage_index\":")?; out.integer(index as u64)?;
            out.literal(",\"observation\":")?; super::observations::encode_observation(&mut out, &source.observation)?;
            out.literal(",\"passage\":")?; encode_passage(&mut out, source)?;
            out.literal(",\"state\":")?; out.quoted(stats.state.code())?;
            out.literal(",\"search_complete\":")?; out.boolean(stats.state == MemberState::Complete)?;
            for (key, value) in [("matches_seen", stats.matches_seen), ("scanned_bytes", stats.scanned),
                ("skipped_matches", stats.skipped), ("retained_hits", page.hits[..count].iter().filter(|h| h.passage == index).count() as u64)] {
                field(&mut out, key)?; out.integer(value)?;
            }
            out.literal("}")?;
        }
        out.literal("],\"hits\":[")?;
        for (index, hit) in page.hits[..count].iter().enumerate() {
            check(canceled)?;
            if index > 0 { out.literal(",")?; }
            encode_hit(&mut out, scope, hit, index)?;
        }
        out.literal("]}\n")?;
        self.finish(out, if page.complete() && page.matches_seen == count as u64 { EXIT_OK } else { EXIT_PARTIAL }, canceled)
    }
}

type ObservedError = super::ObservedReaderError;
fn encode_passage(out: &mut Output, passage: &FrozenPassage) -> Result<(), OutputError> {
    out.literal("{\"passage\":")?; out.integer(passage.id)?;
    out.literal(",\"passage_kind\":")?; out.quoted(super::observations::passage_kind(passage.kind))?;
    out.literal(",\"observation\":")?; out.integer(passage.observation.id())?;
    out.literal(",\"update_sequence\":")?; out.integer(passage.sequence)?;
    out.literal(",\"label\":")?; out.quoted(&passage.label)?;
    out.literal(",\"body\":")?; out.quoted(&passage.body)?;
    out.literal(",\"selection\":")?; out.range(passage.selection)?;
    out.literal("}")
}
fn encode_hit(out: &mut Output, scope: &PassageScope, hit: &PassageHit, index: usize) -> Result<(), DeskSessionError> {
    out.literal("{\"hit\":")?; out.integer(index as u64)?;
    out.literal(",\"passage_index\":")?; out.integer(hit.passage as u64)?;
    out.literal(",\"scope_occurrence_id\":")?; out.integer(hit.global_occurrence)?;
    out.literal(",\"passage_occurrence_id\":")?; out.integer(hit.occurrence)?;
    out.literal(",\"original_range\":")?; out.range(hit.range)?;
    out.literal(",\"matched_text\":")?;
    if let Some(text) = &hit.text { out.quoted(text)?; } else { out.literal("null")?; }
    out.literal(",\"original_hex\":")?;
    out.hex(scope.passages[hit.passage].observation.extent().range_bytes(hit.range).map_err(ObservedError::from)?)?;
    out.literal(",\"text_range\":")?;
    if let Some(range) = hit.text_range {
        out.literal("{\"start\":")?; out.integer(range.start().get())?;
        out.literal(",\"end\":")?; out.integer(range.end().get())?; out.literal("}")?;
    } else { out.literal("null")?; }
    out.literal("}")?;
    Ok(())
}
fn field(out: &mut Output, name: &str) -> Result<(), OutputError> { out.literal(",")?; out.quoted(name)?; out.literal(":") }
fn reserve<T>(count: usize) -> Result<Vec<T>, DeskSessionError> {
    let mut result = Vec::new(); result.try_reserve_exact(count).map_err(|_| AppError::Admission)?;
    if result.capacity() > count { return Err(AppError::Admission.into()); }
    Ok(result)
}
fn copy_text(text: &str) -> Result<String, DeskSessionError> {
    let mut result = String::new(); result.try_reserve_exact(text.len()).map_err(|_| AppError::Admission)?;
    if result.capacity() > text.len() { return Err(AppError::Admission.into()); }
    result.push_str(text); Ok(result)
}
