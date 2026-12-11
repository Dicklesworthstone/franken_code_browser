#![forbid(unsafe_code)]

//! Compare two retained desk panes without reopening either source. The existing
//! analysis engine owns bounded Myers refinement and byte correspondence. This
//! adapter retains only its bounded descriptors and the two source-accounting
//! pins. Paging never reruns comparison. Before/after are caller-selected roles,
//! not a claim about file continuity, rename detection or an atomic snapshot.
//! Preparation, response encoding and final destruction belong on a worker.

use std::mem::size_of;
use fcb::BrowserSession;
use fcb::search::{CaptureRequest, DetectedEncoding, ExtentError, ExtentText, ExtentViewError, ObservedExtent};
use fcb::ui::reading_panes::desk::DeskObservedPassageKind;
use fcb::analysis::comparison::{CaptureComparison, ComparisonError, ComparisonQuality,
    ComparisonRelation, ComparisonStats, Correspondence, CorrespondenceKind,
    MAX_DIFF_EDITS, MAX_DIFF_SOURCE_BYTES, MAX_DIFF_WORK};
pub use fcb::analysis::comparison::ComparisonLimits as DeskComparisonLimits;
use super::{DeskSession, DeskSessionError, DeskPaneId, DeskView, DeskError, DeskChange,
    DeskCommand, ByteLength, ByteOffset, ByteRange, QueryGeneration, ResourceLease,
    Output, OutputError, HostResponse, EXIT_OK, EXIT_PARTIAL, check};

pub const MAX_COMPARISON_PAGE: usize = 128;
pub const MAX_COMPARISON_WINDOW_BYTES: usize = 64 * 1024;
pub const REATTACHMENT_PREVIEW_BYTES: usize = 4096;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeskComparisonError {
    Desk(DeskSessionError), Analysis(ComparisonError), SamePane, MissingSpan,
}
impl std::fmt::Display for DeskComparisonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Desk(e) => write!(f, "{e}"), Self::Analysis(e) => write!(f, "{e}"),
            Self::SamePane => f.write_str("DESK_COMPARISON_SAME_PANE"),
            Self::MissingSpan => f.write_str("DESK_COMPARISON_NO_SPAN"),
        }
    }
}
impl std::error::Error for DeskComparisonError {}
impl From<DeskSessionError> for DeskComparisonError { fn from(e: DeskSessionError) -> Self { Self::Desk(e) } }
impl From<DeskError> for DeskComparisonError { fn from(e: DeskError) -> Self { Self::Desk(e.into()) } }
impl From<ComparisonError> for DeskComparisonError { fn from(e: ComparisonError) -> Self { Self::Analysis(e) } }
impl From<OutputError> for DeskComparisonError { fn from(e: OutputError) -> Self { Self::Desk(e.into()) } }
impl DeskComparisonError {
    pub fn is_canceled(self) -> bool {
        match self { Self::Desk(e) => e.is_canceled(), Self::Analysis(ComparisonError::Canceled) => true, _ => false }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ComparisonSide { Before, After }

/// One immutable alignment. Hosts supply fresh, non-reused generations and keep
/// the previous object until replacement and its response are accepted. The CLI
/// supplies that publication lifecycle. Comparisons are derived state, not part
/// of a checkpoint; source selections made through them ARE ordinary desk state.
pub struct DeskComparison {
    panes: [DeskPaneId; 2],
    sources: [DeskView; 2],
    generation: u64,
    limits: DeskComparisonLimits,
    spans: Vec<Correspondence>,
    quality: ComparisonQuality,
    relation: ComparisonRelation,
    stats: ComparisonStats,
    _lease: ResourceLease,
}
impl DeskComparison {
    pub fn prepare(desk: &mut DeskSession, expected: u64, before: DeskPaneId, after: DeskPaneId,
        generation: u64, limits: DeskComparisonLimits, mut canceled: impl FnMut() -> bool)
        -> Result<Self, DeskComparisonError> {
        let a = desk.model().source(before, expected)?;
        let b = desk.model().source(after, expected)?;
        if before == after { return Err(DeskComparisonError::SamePane); }
        if generation == 0 { return Err(ComparisonError::Stale.into()); }
        if limits.max_edit_distance > MAX_DIFF_EDITS || limits.max_source_bytes > MAX_DIFF_SOURCE_BYTES
            || limits.max_work > MAX_DIFF_WORK || a.bytes().len() > limits.max_source_bytes
            || b.bytes().len() > limits.max_source_bytes { return Err(ComparisonError::Limits.into()); }
        let labels = a.logical_path().len() + b.logical_path().len();
        check(&mut canceled)?;
        let [before_id, after_id, metadata_id, engine_id] = desk.ids()?;
        let before_view = desk.model().view(before, expected, before_id)?;
        let after_view = desk.model().view(after, expected, after_id)?;
        let capacity = 2 * limits.max_edit_distance + 5;
        let charge = size_of::<Self>() + capacity * size_of::<Correspondence>() + 2 * labels + 1024;
        let lease = desk.budget.try_reserve_managed(desk.model().owner(), metadata_id, ByteLength::new(charge as u64))
            .map_err(|_| ComparisonError::ResourceDenied)?;
        // The existing facade adapter hashes on the worker and shares the exact
        // Arc payload. No source bytes are copied or assigned a different ID.
        let session = BrowserSession::new(desk.model().owner());
        let before_capture = session.prepare_search_capture(before_view.source().clone()).map_err(|_| ComparisonError::Stale)?;
        check(&mut canceled)?;
        let after_capture = session.prepare_search_capture(after_view.source().clone()).map_err(|_| ComparisonError::Stale)?;
        let qgen = QueryGeneration::new(desk.model().owner(), generation).map_err(|_| ComparisonError::Stale)?;
        let comparison = CaptureComparison::build(before_capture.capture(), after_capture.capture(), qgen,
            limits, &desk.budget, engine_id, &mut canceled)?;
        if comparison.spans().len() > capacity { return Err(ComparisonError::ResourceDenied.into()); }
        let mut spans = Vec::new();
        spans.try_reserve_exact(capacity).map_err(|_| ComparisonError::ResourceDenied)?;
        if spans.capacity() > capacity { return Err(ComparisonError::ResourceDenied.into()); }
        spans.extend_from_slice(comparison.spans());
        let quality = comparison.quality(); let relation = comparison.relation(); let stats = comparison.stats();
        check(&mut canceled)?;
        Ok(Self { panes: [before, after], sources: [before_view, after_view], generation,
            limits, spans, quality, relation, stats, _lease: lease })
    }
    pub const fn generation(&self) -> u64 { self.generation }
    pub const fn panes(&self) -> [DeskPaneId; 2] { self.panes }
    pub const fn quality(&self) -> ComparisonQuality { self.quality }
    pub const fn relation(&self) -> ComparisonRelation { self.relation }
    pub const fn stats(&self) -> ComparisonStats { self.stats }
    pub fn is_complete(&self) -> bool { self.quality == ComparisonQuality::Exact }
    pub fn validate_sources(&self, desk: &DeskSession, expected: u64) -> Result<(), DeskComparisonError> {
        for (pane, view) in self.panes.iter().zip(&self.sources) {
            let current = desk.model().source(*pane, expected)?;
            let retained = view.source();
            if current.file() != retained.file() || current.revision() != retained.revision()
                || !std::ptr::eq(current.bytes(), retained.bytes()) { return Err(ComparisonError::Stale.into()); }
        }
        Ok(())
    }
    fn validate(&self, desk: &DeskSession, expected: u64, generation: u64) -> Result<(), DeskComparisonError> {
        self.validate_sources(desk, expected)?;
        if self.generation != generation { return Err(ComparisonError::Stale.into()); }
        Ok(())
    }
    pub fn spans(&self, desk: &DeskSession, expected: u64, generation: u64)
        -> Result<&[Correspondence], DeskComparisonError> {
        self.validate(desk, expected, generation)?; Ok(&self.spans)
    }
    pub fn page(&self, desk: &mut DeskSession, expected: u64, generation: u64,
        first: usize, count: usize, mut canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskComparisonError> {
        self.validate(desk, expected, generation)?; check(&mut canceled)?;
        if count == 0 || count > MAX_COMPARISON_PAGE || first > self.spans.len() { return Err(ComparisonError::InvalidRange.into()); }
        let mut out = self.output(desk, "compare-page")?;
        let end = first.saturating_add(count).min(self.spans.len());
        out.literal(",\"spans\":[")?;
        for (i, span) in self.spans[first..end].iter().enumerate() {
            check(&mut canceled)?;
            if i > 0 { out.literal(",")?; }
            out.literal("{\"span\":")?; out.integer((first + i) as u64)?;
            encode_span(&mut out, *span)?; out.literal("}")?;
        }
        out.literal("],\"next_span\":")?;
        if end < self.spans.len() { out.integer(end as u64)?; } else { out.literal("null")?; }
        out.literal("}\n")?;
        Ok(desk.finish(out, self.exit_code(), &mut canceled)?)
    }

    /// Independently page original bytes on EACH side of one span. Offsets are
    /// relative to that span, including unresolved regions. Never expand to a
    /// decoded character boundary or reconstruct malformed source from text.
    /// Empty insertion/deletion sides return real empty windows at their anchor.
    pub fn window(&self, desk: &mut DeskSession, expected: u64, generation: u64,
        ordinal: usize, skips: [u64; 2], max_bytes: usize, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, DeskComparisonError> {
        self.validate(desk, expected, generation)?; check(&mut canceled)?;
        if max_bytes == 0 || max_bytes > MAX_COMPARISON_WINDOW_BYTES { return Err(ComparisonError::Limits.into()); }
        let span = *self.spans.get(ordinal).ok_or(DeskComparisonError::MissingSpan)?;
        let mut out = self.output(desk, "compare-window")?;
        out.literal(",\"span\":")?; out.integer(ordinal as u64)?; encode_span(&mut out, span)?;
        for (side, region) in [(0, span.before()), (1, span.after())] {
            check(&mut canceled)?;
            if skips[side] > region.len().get() { return Err(ComparisonError::InvalidRange.into()); }
            let start = region.start().get() + skips[side];
            let end = start.saturating_add(max_bytes as u64).min(region.end().get());
            let window = ByteRange::new(ByteOffset::new(start), ByteOffset::new(end)).map_err(|_| ComparisonError::InvalidRange)?;
            let (a, b) = window.as_usize_bounds().map_err(|_| ComparisonError::InvalidRange)?;
            let bytes = self.sources[side].source().bytes().get(a..b).ok_or(ComparisonError::InvalidRange)?;
            out.literal(if side == 0 { ",\"before\":{" } else { ",\"after\":{" })?;
            out.literal("\"original_range\":")?; out.range(window)?;
            out.literal(",\"original_hex\":")?; out.hex(bytes)?;
            out.literal(",\"exact_utf8_text\":")?;
            match std::str::from_utf8(bytes) { Ok(text) => out.quoted(text)?, Err(_) => out.literal("null")? }
            out.literal(",\"whole_span_visible\":")?; out.boolean(skips[side] == 0 && end == region.end().get())?;
            out.literal(",\"next_skip\":")?;
            if end < region.end().get() { out.integer(end - region.start().get())?; } else { out.literal("null")?; }
            out.literal("}")?;
        }
        out.literal("}\n")?;
        Ok(desk.finish(out, self.exit_code(), &mut canceled)?)
    }

    /// Navigate ONE explicitly chosen side. Empty sides select a zero-byte caret
    /// at an insertion/deletion boundary. This does not silently reattach notes,
    /// move the other pane, or claim a two-pane transaction. Ordinary desk history,
    /// bookmarks and checkpointing retain the selected exact source region.
    pub fn select(&self, desk: &mut DeskSession, expected: u64, attempt: u64,
        generation: u64, ordinal: usize, side: ComparisonSide, mut canceled: impl FnMut() -> bool)
        -> Result<DeskChange, DeskComparisonError> {
        desk.validate_mutation(expected, attempt)?;
        self.validate(desk, expected, generation)?; check(&mut canceled)?;
        let span = self.spans.get(ordinal).ok_or(DeskComparisonError::MissingSpan)?;
        let (pane, range) = match side { ComparisonSide::Before => (self.panes[0], span.before()),
            ComparisonSide::After => (self.panes[1], span.after()) };
        Ok(desk.apply(expected, attempt, DeskCommand::Navigate { pane, offset: range.start().get(),
            selection: Some(range) }, &mut canceled)?)
    }
    fn exit_code(&self) -> u8 { if self.is_complete() { EXIT_OK } else { EXIT_PARTIAL } }
    fn output(&self, desk: &mut DeskSession, command: &str) -> Result<Output, DeskComparisonError> {
        let mut out = desk.output(command)?;
        out.literal(",\"comparison_generation\":")?; out.integer(self.generation)?;
        out.literal(",\"comparison_complete\":")?; out.boolean(self.is_complete())?;
        out.literal(",\"comparison_quality\":")?;
        out.quoted(match self.quality { ComparisonQuality::Exact => "exact", ComparisonQuality::WorkLimit => "work-limit", ComparisonQuality::EditLimit => "edit-limit" })?;
        out.literal(",\"relation\":")?;
        out.quoted(match self.relation { ComparisonRelation::Identical => "identical", ComparisonRelation::Different => "different", ComparisonRelation::Undetermined => "undetermined" })?;
        out.literal(",\"coordinate_domain\":\"original-bytes-may-split-text\",\"alignment_semantics\":\"deterministic-not-identity-proof\",\"source_reopened\":false,\"total_spans\":")?;
        out.integer(self.spans.len() as u64)?;
        out.literal(",\"changed_spans\":")?; out.integer(self.spans.iter().filter(|s| s.kind() == CorrespondenceKind::Changed).count() as u64)?;
        out.literal(",\"unresolved_spans\":")?; out.integer(self.spans.iter().filter(|s| s.kind() == CorrespondenceKind::Unresolved).count() as u64)?;
        out.literal(",\"work_units\":")?; out.integer(self.stats.work_units)?;
        out.literal(",\"max_work\":")?; out.integer(self.limits.max_work)?;
        out.literal(",\"max_edit_distance\":")?; out.integer(self.limits.max_edit_distance as u64)?;
        out.literal(",\"edit_distance\":")?;
        match self.stats.edit_distance { Some(n) => out.integer(n as u64)?, None => out.literal("null")? }
        for i in 0..2 {
            out.literal(if i == 0 { ",\"before_source\":{" } else { ",\"after_source\":{" })?;
            let source = self.sources[i].source();
            out.literal("\"pane\":")?; out.integer(self.panes[i].get())?;
            out.literal(",\"file_id\":")?; out.integer(source.file().get())?;
            out.literal(",\"source_revision\":")?; out.integer(source.revision().get())?;
            out.literal(",\"bytes\":")?; out.integer(source.bytes().len() as u64)?;
            out.literal(",\"label\":")?; out.quoted(source.logical_path())?; out.literal("}")?;
        }
        Ok(out)
    }
}
fn encode_span(out: &mut Output, span: Correspondence) -> Result<(), OutputError> {
    out.literal(",\"kind\":")?;
    out.quoted(match span.kind() { CorrespondenceKind::Equal => "equal", CorrespondenceKind::Changed => "changed", CorrespondenceKind::Unresolved => "unresolved" })?;
    out.literal(",\"before_range\":")?; out.range(span.before())?;
    out.literal(",\"after_range\":")?; out.range(span.after())
}

impl DeskSession {
    /// Read-only assistance for a saved personal anchor. The original pane may
    /// already be closed: the bookmark itself retains its exact capture. The
    /// comparison first checks for an unchanged span. If the alignment loses
    /// a passage, an overlapping byte search can propose its unique occurrence
    /// in the target capture. Confirmation rechecks both original byte ranges.
    pub fn suggest_bookmark_reattachment(&mut self, expected: u64, bookmark: u64,
        expected_update_sequence: u64, target: DeskPaneId, limits: DeskComparisonLimits,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskComparisonError> {
        if limits.max_edit_distance > MAX_DIFF_EDITS || limits.max_work > MAX_DIFF_WORK {
            return Err(ComparisonError::Limits.into());
        }
        check(&mut canceled)?;
        let (old, new, selected, _metadata) = self.bookmark_sources(expected, bookmark, expected_update_sequence,
            target, limits.max_source_bytes)?;
        let engine_id = self.next_id()?;
        let session = BrowserSession::new(self.model().owner());
        let before = session.prepare_search_capture(old.clone()).map_err(|_| ComparisonError::Stale)?;
        check(&mut canceled)?;
        let after = session.prepare_search_capture(new.clone()).map_err(|_| ComparisonError::Stale)?;
        let generation = QueryGeneration::new(self.model().owner(), expected.max(1)).map_err(|_| ComparisonError::Stale)?;
        let comparison = CaptureComparison::build(before.capture(), after.capture(), generation,
            limits, &self.budget, engine_id, &mut canceled)?;
        let aligned = comparison.corresponding_after(selected);
        let quality = comparison.quality();
        let stats = comparison.stats();
        let unresolved = comparison.spans().iter().any(|span| span.kind() == CorrespondenceKind::Unresolved
            && span.before().start() < selected.end() && selected.start() < span.before().end());
        drop(comparison);
        let (outcome, mapped, passage, passage_work) = match aligned {
            Some(range) => {
                let same = old.file() == new.file() && old.revision() == new.revision() && selected == range;
                (if same { "unchanged" } else { "mapped" }, Some(range), "not-needed", 0)
            }
            None => {
                let (start, end) = selected.as_usize_bounds().map_err(|_| ComparisonError::InvalidRange)?;
                let needle = old.bytes().get(start..end).ok_or(ComparisonError::InvalidRange)?;
                let page = find_passages(self, needle, new.bytes(), 0, 2, limits.max_work - stats.work_units, &mut canceled)?;
                let unmapped = if unresolved { "unresolved" } else { "changed" };
                match page.ranges() {
                    [range] if page.next.is_none() => ("relocated", Some(*range), "unique", page.work),
                    [_, _, ..] => ("ambiguous", None, "multiple", page.work),
                    [] if page.next.is_none() => (unmapped, None, "absent", page.work),
                    _ => (unmapped, None, "work-limit", page.work),
                }
            }
        };
        let mut out = self.output("suggest-reattachment")?;
        out.literal(",\"bookmark\":")?; out.integer(bookmark)?;
        out.literal(",\"update_sequence\":")?; out.integer(expected_update_sequence)?;
        out.literal(",\"target_pane\":")?; out.integer(target.get())?;
        out.literal(",\"outcome\":")?; out.quoted(outcome)?;
        out.literal(",\"passage_search\":")?; out.quoted(passage)?;
        out.literal(",\"passage_work_units\":")?; out.integer(passage_work)?;
        out.literal(",\"original_range\":")?; out.range(selected)?;
        out.literal(",\"target_range\":")?;
        match mapped { Some(range) => out.range(range)?, None => out.literal("null")? }
        out.literal(",\"comparison_complete\":")?; out.boolean(quality == ComparisonQuality::Exact)?;
        out.literal(",\"comparison_quality\":")?;
        out.quoted(match quality { ComparisonQuality::Exact => "exact", ComparisonQuality::WorkLimit => "work-limit",
            ComparisonQuality::EditLimit => "edit-limit" })?;
        out.literal(",\"coordinate_domain\":\"original-bytes-may-split-text\",\"alignment_semantics\":\"deterministic-not-identity-proof\",\"source_reopened\":false")?;
        out.literal(",\"work_units\":")?; out.integer(stats.work_units)?;
        out.literal(",\"max_work\":")?; out.integer(limits.max_work)?;
        out.literal(",\"max_edit_distance\":")?; out.integer(limits.max_edit_distance as u64)?;
        out.literal(",\"max_source_bytes\":")?; out.integer(limits.max_source_bytes as u64)?;
        bookmark_source_fields(&mut out, &old, &new)?;
        out.literal(",\"before_preview\":")?;
        reattachment_preview(self, &mut out, &old, selected, generation, &mut canceled)?;
        out.literal(",\"after_preview\":")?;
        if let Some(range) = mapped { reattachment_preview(self, &mut out, &new, range, generation, &mut canceled)?; }
        else { out.literal("null")?; }
        out.literal("}\n")?;
        let complete = quality == ComparisonQuality::Exact && passage != "work-limit";
        Ok(self.finish(out, if complete { EXIT_OK } else { EXIT_PARTIAL }, &mut canceled)?)
    }

    /// Inspect exact copies in source order without moving the bookmark or pane.
    pub fn bookmark_copies(&mut self, expected: u64, bookmark: u64, sequence: u64, target: DeskPaneId,
        start: u64, max_work: u64, mut canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskComparisonError> {
        if max_work > MAX_DIFF_WORK { return Err(ComparisonError::Limits.into()); }
        check(&mut canceled)?;
        let (old, new, selected, _metadata) = self.bookmark_sources(expected, bookmark, sequence, target, MAX_DIFF_SOURCE_BYTES)?;
        let (first, end) = selected.as_usize_bounds().map_err(|_| ComparisonError::InvalidRange)?;
        let needle = old.bytes().get(first..end).ok_or(ComparisonError::InvalidRange)?;
        let page = find_passages(self, needle, new.bytes(), start, COPY_WINDOW, max_work, &mut canceled)?;
        let generation = QueryGeneration::new(self.model().owner(), expected.max(1)).map_err(|_| ComparisonError::Stale)?;
        let mut out = self.output("bookmark-copies")?;
        out.literal(",\"bookmark\":")?; out.integer(bookmark)?;
        out.literal(",\"update_sequence\":")?; out.integer(sequence)?;
        out.literal(",\"target_pane\":")?; out.integer(target.get())?;
        out.literal(",\"original_range\":")?; out.range(selected)?;
        bookmark_source_fields(&mut out, &old, &new)?;
        out.literal(",\"before_preview\":")?;
        reattachment_preview(self, &mut out, &old, selected, generation, &mut canceled)?;
        out.literal(",\"start_byte\":")?; out.integer(start)?;
        out.literal(",\"next_start_byte\":")?;
        if let Some(next) = page.next { out.integer(next)?; } else { out.literal("null")?; }
        out.literal(",\"work_limited\":")?; out.boolean(page.limited)?;
        out.literal(",\"work_units\":")?; out.integer(page.work)?;
        out.literal(",\"max_work\":")?; out.integer(max_work)?;
        out.literal(",\"copies\":[")?;
        if !page.ranges().is_empty() {
            let reader_id = self.next_id()?;
            let mut reader = fcb::search::SourceReader::new(&new, super::ReaderLimits::default(), &self.budget, reader_id)
                .map_err(DeskSessionError::from)?;
            for (i, &range) in page.ranges().iter().enumerate() {
                if i > 0 { out.literal(",")?; }
                // Share sparse line checkpoints across the ascending previews.
                while reader.progress().indexed_through < range.start() {
                    if reader.index_step(64 * 1024, &mut canceled).map_err(DeskSessionError::from)?.canceled {
                        return Err(DeskError::Canceled.into());
                    }
                }
                out.literal("{\"range\":")?; out.range(range)?;
                // Show preceding context for repeated calls on the same line. At
                // most 32 earlier bytes also fit within the 64-line window.
                let spare = (REATTACHMENT_PREVIEW_BYTES as u64).saturating_sub(range.len().get());
                let start = ByteOffset::new(range.start().get().saturating_sub(spare.min(32)));
                out.literal(",\"preview\":")?;
                write_reattachment_preview(self, &mut out, &reader, range, start, generation, &mut canceled)?;
                out.literal("}")?;
            }
        }
        out.literal("]}\n")?;
        Ok(self.finish(out, if page.next.is_some() { EXIT_PARTIAL } else { EXIT_OK }, &mut canceled)?)
    }

    /// Find bounded, source-ordered exact copies of a saved observed passage in
    /// one complete retained pane. The old observation may be only a small
    /// extent at a full-width offset. Neither side is reopened by its label.
    /// A continuation is unfinished coverage, never proof of a unique match.
    pub fn observed_passage_copies(&mut self, expected: u64, passage: u64, sequence: u64,
        target: DeskPaneId, start: u64, max_work: u64, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, DeskComparisonError> {
        if max_work > MAX_DIFF_WORK { return Err(ComparisonError::Limits.into()); }
        check(&mut canceled)?;
        let saved = self.model().observed_passage(expected, passage)?;
        if saved.update_sequence() != sequence { return Err(DeskError::StalePassage.into()); }
        let selected = saved.selection();
        let kind = saved.kind();
        let observation_id = saved.observation();
        let target_source = self.model().source(target, expected)?;
        if target_source.bytes().len() > 4 * 1024 * 1024 { return Err(ComparisonError::Limits.into()); }
        let labels = target_source.logical_path().len();
        let metadata_id = self.next_id()?;
        // Only the target's bounded label is cloned; both source payloads keep
        // their existing immutable backing and leases for this worker call.
        let _metadata = self.budget.try_reserve_managed(self.model().owner(), metadata_id,
            ByteLength::new((4 * labels + 4096) as u64)).map_err(|_| ComparisonError::ResourceDenied)?;
        let observation = self.model().retained_observation(expected, observation_id)?;
        let target_source = self.model().source(target, expected)?.clone();
        let needle = observation.extent().range_bytes(selected).map_err(|_| ComparisonError::InvalidRange)?;
        let page = find_passages(self, needle, target_source.bytes(), start, COPY_WINDOW, max_work, &mut canceled)?;
        let target_encoding = fcb::source::detect_encoding(target_source.bytes());
        let generation = QueryGeneration::new(self.model().owner(), expected.max(1)).map_err(|_| ComparisonError::Stale)?;
        let mut out = self.output("observed-passage-copies")?;
        out.literal(",\"passage\":")?;
        super::observations::encode_passage(&mut out, self.model().observed_passage(expected, passage)?)?;
        out.literal(",\"observation\":")?; super::observations::encode_observation(&mut out, &observation)?;
        out.literal(",\"target_pane\":")?; out.integer(target.get())?;
        out.literal(",\"target_source\":{\"file_id\":")?; out.integer(target_source.file().get())?;
        out.literal(",\"source_revision\":")?; out.integer(target_source.revision().get())?;
        out.literal(",\"bytes\":")?; out.integer(target_source.bytes().len() as u64)?;
        out.literal(",\"label\":")?; out.quoted(target_source.logical_path())?; out.literal("}")?;
        out.literal(",\"target_encoding\":")?; out.quoted(observed_encoding_name(target_encoding))?;
        out.literal(",\"original_range\":")?; out.range(selected)?;
        out.literal(",\"before_preview\":")?;
        let text_encoding = (kind == DeskObservedPassageKind::DecodedText).then_some(observation.encoding());
        observed_extent_preview(self, &mut out, observation.extent(), selected, text_encoding, generation, &mut canceled)?;
        out.literal(",\"start_byte\":")?; out.integer(start)?;
        out.literal(",\"next_start_byte\":")?;
        if let Some(next) = page.next { out.integer(next)?; } else { out.literal("null")?; }
        out.literal(",\"work_limited\":")?; out.boolean(page.limited)?;
        out.literal(",\"work_units\":")?; out.integer(page.work)?;
        out.literal(",\"max_work\":")?; out.integer(max_work)?;
        out.literal(",\"coordinate_domain\":\"original-bytes-may-split-text\",\"match_semantics\":\"exact-bytes-not-identity-proof\",\"source_reopened\":false,\"copies\":[")?;
        for (i, &range) in page.ranges().iter().enumerate() {
            check(&mut canceled)?;
            let allocations = self.ids()?;
            let compatible = match self.model().validate_observed_passage_destination(expected, passage,
                sequence, target, target_source.file(), target_source.revision(), range, allocations, &mut canceled) {
                Ok(()) => true,
                Err(DeskError::SelectionMismatch | DeskError::InvalidLocation) => false,
                Err(error) => return Err(error.into()),
            };
            if i > 0 { out.literal(",")?; }
            out.literal("{\"range\":")?; out.range(range)?;
            out.literal(",\"selection_compatible\":")?; out.boolean(compatible)?;
            out.literal(",\"preview\":")?;
            let encoding = (compatible && kind == DeskObservedPassageKind::DecodedText).then_some(target_encoding);
            observed_capture_preview(self, &mut out, &target_source, range, encoding, generation, &mut canceled)?;
            out.literal("}")?;
        }
        out.literal("]}\n")?;
        Ok(self.finish(out, if page.next.is_some() { EXIT_PARTIAL } else { EXIT_OK }, &mut canceled)?)
    }

    fn bookmark_sources(&mut self, expected: u64, bookmark: u64, expected_update_sequence: u64,
        target: DeskPaneId, max_bytes: usize)
        -> Result<(super::SourceCapture, super::SourceCapture, ByteRange, ResourceLease), DeskComparisonError> {
        self.model().location(target, expected)?;
        let mark = self.model().bookmarks().iter().find(|mark| mark.id() == bookmark)
            .ok_or(DeskError::MissingBookmark)?;
        if mark.update_sequence() != expected_update_sequence { return Err(DeskError::StaleBookmark.into()); }
        let original = mark.location();
        let selected = original.selection.filter(|range| !range.is_empty()).ok_or(DeskError::InvalidLocation)?;
        let old = self.model().retained_capture(expected, original.file, original.revision)?;
        let new = self.model().source(target, expected)?;
        if max_bytes > MAX_DIFF_SOURCE_BYTES || old.bytes().len() > max_bytes || new.bytes().len() > max_bytes { return Err(ComparisonError::Limits.into()); }
        let labels = old.logical_path().len() + new.logical_path().len();
        let metadata_id = self.next_id()?;
        // These worker-local source adapters share bytes already owned by this
        // locked desk. Account their copied labels/metadata until output drains;
        // no comparison or uncharged capture clone escapes this operation.
        let metadata = self.budget.try_reserve_managed(self.model().owner(), metadata_id,
            ByteLength::new((4 * labels + 4096) as u64)).map_err(|_| ComparisonError::ResourceDenied)?;
        let old = self.model().retained_capture(expected, original.file, original.revision)?.clone();
        let new = self.model().source(target, expected)?.clone();
        Ok((old, new, selected, metadata))
    }
}

/// Original bytes always show the exact selected prefix, including a split
/// scalar at the preview boundary. Optional text is a same-start, nonempty
/// prefix inside it; trimming never changes the saved or candidate selection.
fn observed_preview_range(selected: ByteRange) -> Result<ByteRange, DeskComparisonError> {
    if selected.is_empty() { return Err(ComparisonError::InvalidRange.into()); }
    ByteRange::new(selected.start(), ByteOffset::new(selected.start().get()
        .saturating_add(REATTACHMENT_PREVIEW_BYTES as u64).min(selected.end().get())))
        .map_err(|_| ComparisonError::InvalidRange.into())
}

fn observed_encoding_name(encoding: DetectedEncoding) -> &'static str {
    match encoding { DetectedEncoding::Utf8 { .. } => "utf8", DetectedEncoding::Utf16Le => "utf16le",
        DetectedEncoding::Utf16Be => "utf16be", DetectedEncoding::Unsupported => "unselected" }
}

fn observed_extent_preview(desk: &mut DeskSession, out: &mut Output, extent: &ObservedExtent,
    selected: ByteRange, encoding: Option<DetectedEncoding>, generation: QueryGeneration,
    canceled: &mut impl FnMut() -> bool) -> Result<(), DeskComparisonError> {
    check(canceled)?;
    let range = observed_preview_range(selected)?;
    let bytes = extent.range_bytes(range).map_err(|_| ComparisonError::InvalidRange)?;
    let text = if let Some(encoding) = encoding {
        let allocation = desk.next_id()?;
        let view = BrowserSession::new(desk.model().owner()).open_extent(extent.clone())
            .map_err(|_| ComparisonError::Stale)?;
        match view.decode(range, encoding, generation, &desk.budget, allocation, &mut *canceled) {
            Ok(text) if !text.range().is_empty() && text.range().start() == range.start()
                && text.range().end() <= range.end() => Some(text),
            Ok(_) => None,
            Err(ExtentViewError::Canceled | ExtentViewError::Extent(ExtentError::Canceled)) =>
                return Err(DeskError::Canceled.into()),
            Err(ExtentViewError::ResourceDenied | ExtentViewError::Extent(ExtentError::ResourceDenied
                | ExtentError::AllocationFailed)) => return Err(ComparisonError::ResourceDenied.into()),
            // Missing decoder context or unsupported projection still leaves
            // the exact original bytes available for inspection.
            Err(_) => None,
        }
    } else { None };
    encode_observed_preview(out, range, bytes, selected, text.as_ref())?;
    check(canceled)?;
    Ok(())
}

fn observed_capture_preview(desk: &mut DeskSession, out: &mut Output, source: &super::SourceCapture,
    selected: ByteRange, encoding: Option<DetectedEncoding>, generation: QueryGeneration,
    canceled: &mut impl FnMut() -> bool) -> Result<(), DeskComparisonError> {
    check(canceled)?;
    let range = observed_preview_range(selected)?;
    let (start, end) = range.as_usize_bounds().map_err(|_| ComparisonError::InvalidRange)?;
    let bytes = source.bytes().get(start..end).ok_or(ComparisonError::InvalidRange)?;
    // Byte passages and incompatible text copies never need a decoder or an
    // intermediate extent; arbitrary original-byte endpoints remain usable.
    if encoding.is_none() { return encode_observed_preview(out, range, bytes, selected, None); }
    let context = ByteRange::new(ByteOffset::new(range.start().get().saturating_sub(8)),
        ByteOffset::new(range.end().get().saturating_add(8).min(source.bytes().len() as u64)))
        .map_err(|_| ComparisonError::InvalidRange)?;
    let (first, last) = context.as_usize_bounds().map_err(|_| ComparisonError::InvalidRange)?;
    let request = CaptureRequest::new(source.file(), source.revision())
        .and_then(|request| request.with_range(context)).map_err(|_| ComparisonError::InvalidRange)?;
    let allocation = desk.next_id()?;
    let extent = ObservedExtent::from_bytes(request, ByteLength::new(source.bytes().len() as u64),
        &source.bytes()[first..last], &desk.budget, allocation).map_err(|error| match error {
            ExtentError::Canceled => DeskComparisonError::from(DeskError::Canceled),
            ExtentError::ResourceDenied | ExtentError::AllocationFailed =>
                DeskComparisonError::from(ComparisonError::ResourceDenied),
            _ => DeskComparisonError::from(ComparisonError::InvalidRange),
        })?;
    observed_extent_preview(desk, out, &extent, selected, encoding, generation, canceled)
}

fn encode_observed_preview(out: &mut Output, range: ByteRange, bytes: &[u8], selected: ByteRange,
    text: Option<&ExtentText>) -> Result<(), DeskComparisonError> {
    out.literal("{\"original_range\":")?; out.range(range)?;
    out.literal(",\"original_hex\":")?; out.hex(bytes)?;
    out.literal(",\"text\":")?;
    if let Some(text) = text { out.quoted(text.text())?; } else { out.literal("null")?; }
    out.literal(",\"text_original_range\":")?;
    if let Some(text) = text { out.range(text.range())?; } else { out.literal("null")?; }
    out.literal(",\"selection_window_utf8_range\":")?;
    // Highlight only the entire exact selection. A clipped preview has no
    // invented partial highlight or claim to display the whole saved passage.
    let mapped = text.filter(|text| text.range() == selected).and_then(|text| {
        let mapped = text.source_to_text(selected).ok()?;
        let original = text.text_selection(mapped).ok()?;
        (original.original_range == selected && original.original_bytes == bytes).then_some(mapped)
    });
    if let Some(mapped) = mapped {
        out.literal("{\"start\":")?; out.integer(mapped.start().get())?;
        out.literal(",\"end\":")?; out.integer(mapped.end().get())?; out.literal("}")?;
    } else { out.literal("null")?; }
    out.literal(",\"contains_replacements\":")?;
    if let Some(text) = text { out.boolean(text.has_replacements())?; } else { out.literal("null")?; }
    out.literal("}")?;
    Ok(())
}

fn bookmark_source_fields(out: &mut Output, old: &super::SourceCapture, new: &super::SourceCapture) -> Result<(), OutputError> {
    for (name, source) in [("before_source", old), ("after_source", new)] {
        out.literal(",")?; out.quoted(name)?; out.literal(":{\"file_id\":")?; out.integer(source.file().get())?;
        out.literal(",\"source_revision\":")?; out.integer(source.revision().get())?;
        out.literal(",\"bytes\":")?; out.integer(source.bytes().len() as u64)?;
        out.literal(",\"label\":")?; out.quoted(source.logical_path())?; out.literal("}")?;
    }
    Ok(())
}

const COPY_WINDOW: usize = 4;
struct PassagePage {
    slots: [ByteRange; COPY_WINDOW],
    count: usize,
    work: u64,
    next: Option<u64>,
    limited: bool,
}
impl PassagePage {
    fn ranges(&self) -> &[ByteRange] { &self.slots[..self.count] }
    fn cutoff(mut self, next: u64) -> Self { self.next = Some(next); self.limited = true; self }
}

/// Scan from the first unexamined candidate start. A cutoff during long-tail
/// verification retries that candidate. Starting one byte beyond a verified
/// occurrence includes any overlapping match on the following page.
fn find_passages(desk: &mut DeskSession, needle: &[u8], target: &[u8], start: u64,
    limit: usize, max_work: u64, canceled: &mut impl FnMut() -> bool) -> Result<PassagePage, DeskComparisonError> {
    use fcb::search::{ByteMatch, ByteSearchCursor, MAX_STREAM_NEEDLE_BYTES};
    const QUANTUM: usize = 4096;
    check(canceled)?;
    if needle.is_empty() || start > target.len() as u64 || !(1..=COPY_WINDOW).contains(&limit) {
        return Err(ComparisonError::InvalidRange.into());
    }
    let point = ByteRange::new(ByteOffset::new(start), ByteOffset::new(start)).map_err(|_| ComparisonError::InvalidRange)?;
    let mut page = PassagePage { slots: [point; COPY_WINDOW], count: 0, work: 0, next: None, limited: false };
    let target = &target[start as usize..];
    if needle.len() > target.len() { return Ok(page); }
    let prefix_len = needle.len().min(MAX_STREAM_NEEDLE_BYTES);
    if prefix_len as u64 > max_work { return Ok(page.cutoff(start)); }
    page.work = prefix_len as u64;
    let id = desk.next_id()?;
    let scratch = prefix_len * size_of::<usize>() + size_of::<ByteMatch>();
    let _lease = desk.budget.try_reserve_managed(desk.model().owner(), id, ByteLength::new(scratch as u64))
        .map_err(|_| ComparisonError::ResourceDenied)?;
    let (prefix, tail) = needle.split_at(prefix_len);
    let mut cursor = ByteSearchCursor::new(prefix).map_err(|_| ComparisonError::ResourceDenied)?;
    let domain = &target[..target.len() - tail.len()];
    while (cursor.scanned_bytes() as usize) < domain.len() {
        check(canceled)?;
        let quantum = (max_work - page.work).min(QUANTUM as u64) as usize;
        if quantum == 0 {
            return Ok(page.cutoff(start + cursor.scanned_bytes().saturating_sub(prefix_len as u64 - 1)));
        }
        let batch = cursor.step(&domain[cursor.scanned_bytes() as usize..], quantum, 1)
            .map_err(|_| ComparisonError::ResourceDenied)?;
        page.work += batch.consumed as u64;
        let Some(hit) = batch.hits.first() else { continue };
        let mut verified = 0;
        while verified < tail.len() {
            check(canceled)?;
            let len = (tail.len() - verified).min(QUANTUM).min((max_work - page.work) as usize);
            if len == 0 { return Ok(page.cutoff(start + hit.start)); }
            let at = hit.end as usize + verified;
            page.work += len as u64;
            if target[at..at + len] != tail[verified..verified + len] { break; }
            verified += len;
        }
        if verified == tail.len() {
            page.slots[page.count] = ByteRange::new(ByteOffset::new(start + hit.start),
                ByteOffset::new(start + hit.end + tail.len() as u64)).map_err(|_| ComparisonError::InvalidRange)?;
            page.count += 1;
            if page.count == limit {
                if hit.start + (needle.len() as u64) < target.len() as u64 { page.next = Some(start + hit.start + 1); }
                return Ok(page);
            }
        }
    }
    Ok(page)
}

/// SourceReader supplies logical text and the original-byte-to-text map. A
/// preview is bounded independently of the selected range and never changes a
/// pane or silently expands the candidate to decoded character boundaries.
fn reattachment_preview(desk: &mut DeskSession, out: &mut Output, source: &super::SourceCapture,
    selected: ByteRange, generation: QueryGeneration, canceled: &mut impl FnMut() -> bool)
    -> Result<(), DeskComparisonError> {
    let reader_id = desk.next_id()?;
    let view = BrowserSession::new(desk.model().owner()).open_capture(source.clone())
        .map_err(|_| ComparisonError::Stale)?;
    let reader = view.source_reader(super::ReaderLimits::default(), &desk.budget, reader_id)
        .map_err(DeskSessionError::from)?;
    write_reattachment_preview(desk, out, &reader, selected, selected.start(), generation, canceled)
}

fn write_reattachment_preview(desk: &mut DeskSession, out: &mut Output, reader: &fcb::search::SourceReader<'_>,
    selected: ByteRange, start: ByteOffset, generation: QueryGeneration, canceled: &mut impl FnMut() -> bool)
    -> Result<(), DeskComparisonError> {
    let window_id = desk.next_id()?;
    let mut seek = reader.seek(super::ReadingTarget::Byte(start), generation).map_err(DeskSessionError::from)?;
    while seek.state() == super::ReadingSeekState::Pending {
        seek.step(64 * 1024, generation, &mut *canceled).map_err(DeskSessionError::from)?;
    }
    let anchor = match seek.state() {
        super::ReadingSeekState::Ready(anchor) => anchor,
        super::ReadingSeekState::Canceled => return Err(DeskError::Canceled.into()),
        _ => return Err(DeskSessionError::from(super::ReaderError::LineOutOfBounds).into()),
    };
    let window = reader.window(anchor, generation, super::ReadingWindowOptions {
        max_bytes: REATTACHMENT_PREVIEW_BYTES, max_lines: 64,
    }, &desk.budget, window_id, &mut *canceled).map_err(DeskSessionError::from)?;
    out.literal("{\"original_range\":")?; out.range(window.raw_range())?;
    out.literal(",\"content_start\":")?; out.integer(reader.encoding().bom_bytes_len())?;
    out.literal(",\"text\":")?; out.quoted(window.text())?;
    out.literal(",\"text_kind\":\"logical-captured-text-not-shaped\",\"has_replacements\":")?;
    out.boolean(window.has_replacements())?;
    out.literal(",\"selection_window_utf8_range\":")?;
    match window.source_to_text(selected).ok() {
        Some(range) => {
            out.literal("{\"start\":")?; out.integer(range.start().get())?;
            out.literal(",\"end\":")?; out.integer(range.end().get())?; out.literal("}")?;
        }
        None => out.literal("null")?,
    }
    out.literal("}")?;
    Ok(())
}
