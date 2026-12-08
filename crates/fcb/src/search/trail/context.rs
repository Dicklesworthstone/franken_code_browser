#![forbid(unsafe_code)]

//! Reviewable context from one exact saved capture. FCB owns only source
//! candidate generation and source-relative ordering. Existing outline and
//! FrankenMarkdown engines own extraction; no generic pack planner, Markdown
//! parser, compiler resolution, live path access or export formatter lives here.
//! A report retains bounded metadata, never source payloads. Reviewed rows can
//! later become explicit user selections in the existing FCBT format.

use std::mem::size_of;
use fcb_core::{ByteLength, ByteRange, FileId, QueryGeneration, ResourceAllocationId,
    ResourceBudget, ResourceLease, SourceRevision};
use super::{PagedCapture, Sha256Digest};
use crate::search::{CaptureRequest, CapturedSymbols, SymbolError, SymbolLanguage,
    MAX_SYMBOL_ITEMS, MAX_SYMBOL_SOURCE_BYTES};

pub const MAX_TRAIL_CONTEXT_CANDIDATES: usize = 32;
pub const MAX_TRAIL_CONTEXT_LABEL_BYTES: usize = 1024;
pub const MAX_TRAIL_CONTEXT_RATIONALE_BYTES: usize = 256;
const MAX_EXTRACTED_CANDIDATES: usize = 4096;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrailContextError { InvalidLimits, InvalidRange, OwnerMismatch, StaleSource, ResourceDenied, Canceled }
impl TrailContextError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::InvalidLimits => "TRAIL_CONTEXT_INVALID_LIMITS",
            Self::InvalidRange => "TRAIL_CONTEXT_INVALID_RANGE",
            Self::OwnerMismatch => "TRAIL_CONTEXT_OWNER_MISMATCH",
            Self::StaleSource => "TRAIL_CONTEXT_STALE_SOURCE",
            Self::ResourceDenied => "TRAIL_CONTEXT_RESOURCE_DENIED",
            Self::Canceled => "TRAIL_CONTEXT_CANCELED",
        }
    }
    pub const fn is_canceled(self) -> bool { matches!(self, Self::Canceled) }
}
impl std::fmt::Display for TrailContextError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(self.code()) }
}
impl std::error::Error for TrailContextError {}

/// Optional context status. Every successful report still contains the exact
/// explicit selection. `Complete` describes the bounded extractor inventory,
/// never compiler semantics, cross-source coverage or a complete evidence pack.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrailContextStatus {
    Complete, SourceLimit, UnsupportedLanguage, UnsupportedEncoding, ExtractionLimited,
    CapabilityUnavailable, InvalidProvenance, ExtractionFailed, ResourceLimited,
}
impl TrailContextStatus {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Complete => "complete", Self::SourceLimit => "source-limit",
            Self::UnsupportedLanguage => "unsupported-language", Self::UnsupportedEncoding => "unsupported-encoding",
            Self::ExtractionLimited => "extraction-limited", Self::CapabilityUnavailable => "capability-unavailable",
            Self::InvalidProvenance => "invalid-provenance", Self::ExtractionFailed => "extraction-failed",
            Self::ResourceLimited => "resource-limited",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum TrailContextEvidence { Selection, Declaration, Heading }
impl TrailContextEvidence {
    pub const fn code(self) -> &'static str {
        match self { Self::Selection => "explicit-user-selection",
            Self::Declaration => "heuristic-outline-candidate", Self::Heading => "fmd-heading" }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TrailContextStats {
    /// Rows emitted by the bounded extractor before exact-range deduplication.
    /// An extraction-limited status means further rows may remain unknown.
    pub extracted_candidates: usize,
    pub duplicate_ranges: usize,
    pub omitted_candidate_limit: usize,
    pub omitted_label_limit: usize,
}

#[derive(Debug)]
pub struct TrailContextCandidate {
    id: u64,
    range: ByteRange,
    evidence: TrailContextEvidence,
    label: String,
    rationale: &'static str,
    distance: u64,
}
impl TrailContextCandidate {
    pub const fn id(&self) -> u64 { self.id }
    pub const fn original_range(&self) -> ByteRange { self.range }
    pub const fn evidence(&self) -> TrailContextEvidence { self.evidence }
    pub fn label(&self) -> &str { &self.label }
    pub const fn rationale(&self) -> &'static str { self.rationale }
    pub const fn required(&self) -> bool { matches!(self.evidence, TrailContextEvidence::Selection) }
    pub const fn distance_bytes(&self) -> u64 { self.distance }
}

/// Retained metadata tied to one digest-verified capture and request generation.
/// Candidate IDs are dense, one-based and meaningful only in this report.
pub struct TrailContext {
    file: FileId,
    revision: SourceRevision,
    digest: Sha256Digest,
    source_bytes: u64,
    generation: QueryGeneration,
    selection: ByteRange,
    status: TrailContextStatus,
    stats: TrailContextStats,
    candidates: Vec<TrailContextCandidate>,
    reference_bytes: u64,
    _lease: ResourceLease,
}

impl TrailContext {
    /// Optional context uses only this capture. `native_path` is a language
    /// hint supplied by its archive directory, never a path to open. It neither
    /// grants access nor establishes the captured source's identity.
    ///
    /// allocations = [retained metadata, candidate ordering scratch, Markdown
    /// source copy, extractor, heading provenance]. They must all be distinct
    /// and disjoint from the caller's retained source/directory admissions.
    /// Exact selected raw-byte ranges may split an encoded scalar or be empty.
    /// Context rows are nonempty qualified original-byte evidence ranges.
    #[allow(clippy::too_many_arguments)]
    pub fn build(capture: &PagedCapture, native_path: &[u8], selection: ByteRange,
        generation: QueryGeneration, max_candidates: usize, budget: &ResourceBudget,
        allocations: [ResourceAllocationId; 5], mut canceled: impl FnMut() -> bool)
        -> Result<Self, TrailContextError> {
        if generation.owner() != capture.file().owner() || capture.revision().owner() != capture.file().owner() {
            return Err(TrailContextError::OwnerMismatch);
        }
        if !(1..=MAX_TRAIL_CONTEXT_CANDIDATES).contains(&max_candidates)
            || native_path.len() > fcb_store::trail::MAX_TRAIL_PATH_BYTES
            || allocations.iter().enumerate().any(|(i, id)| allocations[..i].contains(id)) {
            return Err(TrailContextError::InvalidLimits);
        }
        let source_bytes = capture.bytes().len() as u64;
        if selection.end().get() > source_bytes { return Err(TrailContextError::InvalidRange); }
        check(&mut canceled)?;
        let charge = size_of::<Self>().checked_add(max_candidates.checked_mul(
            size_of::<TrailContextCandidate>() + MAX_TRAIL_CONTEXT_LABEL_BYTES).ok_or(TrailContextError::ResourceDenied)?)
            .ok_or(TrailContextError::ResourceDenied)?;
        let lease = budget.try_reserve_managed(capture.file().owner(), allocations[0], ByteLength::new(charge as u64))
            .map_err(|_| TrailContextError::ResourceDenied)?;
        let mut candidates = Vec::new();
        candidates.try_reserve_exact(max_candidates).map_err(|_| TrailContextError::ResourceDenied)?;
        if candidates.capacity() > max_candidates { return Err(TrailContextError::ResourceDenied); }
        candidates.push(TrailContextCandidate { id: 1, range: selection, evidence: TrailContextEvidence::Selection,
            label: copy_label(if selection.is_empty() { "Selected source bookmark" } else { "Selected source range" })?,
            rationale: "Explicitly selected original-byte range in this captured source.", distance: 0 });
        let mut report = Self { file: capture.file(), revision: capture.revision(), digest: capture.source_digest(),
            source_bytes, generation, selection, status: TrailContextStatus::Complete,
            stats: TrailContextStats::default(), candidates, reference_bytes: selection.len().get(), _lease: lease };
        if crate::search::snapshot_structure::is_markdown_path(native_path) {
            report.markdown(capture, max_candidates, budget, allocations, &mut canceled)?;
        } else if let Some(language) = SymbolLanguage::from_path(native_path) {
            report.declarations(capture, language, max_candidates, budget, allocations, &mut canceled)?;
        } else {
            report.status = TrailContextStatus::UnsupportedLanguage;
        }
        check(&mut canceled)?;
        let retained = report.candidates.iter().try_fold(size_of::<Self>()
            + report.candidates.capacity() * size_of::<TrailContextCandidate>(), |bytes, row|
                bytes.checked_add(row.label.capacity()).ok_or(TrailContextError::ResourceDenied))?;
        report._lease.reconcile(ByteLength::new(retained as u64)).map_err(|_| TrailContextError::ResourceDenied)?;
        Ok(report)
    }

    pub const fn file(&self) -> FileId { self.file }
    pub const fn revision(&self) -> SourceRevision { self.revision }
    pub const fn source_digest(&self) -> Sha256Digest { self.digest }
    pub const fn source_bytes(&self) -> u64 { self.source_bytes }
    pub const fn generation(&self) -> QueryGeneration { self.generation }
    pub const fn selection(&self) -> ByteRange { self.selection }
    pub const fn status(&self) -> TrailContextStatus { self.status }
    pub const fn stats(&self) -> TrailContextStats { self.stats }
    pub fn candidates(&self) -> &[TrailContextCandidate] { &self.candidates }
    /// Sum of retained original ranges, counting overlapping ranges separately.
    /// This is not a decoded scalar count, an export byte budget or a token count.
    pub const fn reference_bytes(&self) -> u64 { self.reference_bytes }
    pub fn context_complete(&self) -> bool {
        self.status == TrailContextStatus::Complete && self.stats.omitted_candidate_limit == 0
            && self.stats.omitted_label_limit == 0
    }
    pub fn validate_source(&self, capture: &PagedCapture, generation: QueryGeneration) -> Result<(), TrailContextError> {
        if self.file != capture.file() || self.revision != capture.revision()
            || self.digest != capture.source_digest() || self.source_bytes != capture.bytes().len() as u64
            || self.generation != generation { return Err(TrailContextError::StaleSource); }
        Ok(())
    }

    fn declarations(&mut self, capture: &PagedCapture, language: SymbolLanguage, max_candidates: usize,
        budget: &ResourceBudget, allocations: [ResourceAllocationId; 5], canceled: &mut impl FnMut() -> bool)
        -> Result<(), TrailContextError> {
        if capture.bytes().len() > MAX_SYMBOL_SOURCE_BYTES { self.status = TrailContextStatus::SourceLimit; return Ok(()); }
        let request = CaptureRequest::new(self.file, self.revision).map_err(|_| TrailContextError::OwnerMismatch)?;
        let extracted = match CapturedSymbols::build(capture.bytes(), request, self.generation, language,
            None, MAX_SYMBOL_ITEMS, budget, allocations[3], &mut *canceled) {
            Ok(extracted) => extracted,
            Err(error) => { self.status = symbol_status(error)?; return Ok(()); }
        };
        if extracted.output_limited() { self.status = TrailContextStatus::ExtractionLimited; }
        let Some((mut inputs, _scratch)) = self.scratch(extracted.candidates().len(), budget, allocations[1])? else { return Ok(()); };
        for item in extracted.candidates() {
            check(canceled)?;
            inputs.push(ContextInput { range: item.original_range(), label: item.name(), evidence: TrailContextEvidence::Declaration });
        }
        self.accept_inputs(&mut inputs, max_candidates, canceled)
    }

    #[cfg(feature = "markdown")]
    fn markdown(&mut self, capture: &PagedCapture, max_candidates: usize,
        budget: &ResourceBudget, allocations: [ResourceAllocationId; 5], canceled: &mut impl FnMut() -> bool)
        -> Result<(), TrailContextError> {
        use std::sync::Arc;
        use fcb_core::{DocumentGeneration, DocumentId};
        use fcb_document::reader::{DocumentReadOptions, DocumentReader, MAX_HEADING_SEARCH_SOURCE_BYTES};
        use crate::search::CompleteCapture;
        if capture.bytes().len() > MAX_HEADING_SEARCH_SOURCE_BYTES { self.status = TrailContextStatus::SourceLimit; return Ok(()); }
        let request = CaptureRequest::new(self.file, self.revision).map_err(|_| TrailContextError::OwnerMismatch)?;
        let charge = capture.bytes().len() + size_of::<CompleteCapture>() + 64;
        let Ok(_source_lease) = budget.try_reserve_managed(self.file.owner(), allocations[2], ByteLength::new(charge as u64)) else {
            self.status = TrailContextStatus::ResourceLimited; return Ok(());
        };
        let source = CompleteCapture::new(request, ByteLength::new(self.source_bytes), Arc::from(capture.bytes()))
            .map_err(|_| TrailContextError::InvalidRange)?;
        let prepared = DocumentReader::prepare(&source,
            DocumentId::new(self.file.owner(), self.file.get()).map_err(|_| TrailContextError::InvalidLimits)?,
            DocumentGeneration::new(self.file.owner(), self.generation.get()).map_err(|_| TrailContextError::InvalidLimits)?,
            DocumentReadOptions { max_source_bytes: MAX_HEADING_SEARCH_SOURCE_BYTES, ..DocumentReadOptions::default() },
            budget, allocations[3], &mut *canceled);
        let document = match prepared {
            Ok(document) => document,
            Err(error) => { self.status = document_status(error)?; return Ok(()); }
        };
        if let Err(error) = document.qualify_heading_source_ranges(budget, allocations[4], &mut *canceled) {
            self.status = document_status(error)?; return Ok(());
        }
        let Some((mut inputs, _scratch)) = self.scratch(document.headings().len(), budget, allocations[1])? else { return Ok(()); };
        for heading in document.headings() {
            check(canceled)?;
            let range = match document.original_span(heading.source_span) {
                Ok(range) => range,
                Err(error) => { self.status = document_status(error)?; return Ok(()); }
            };
            inputs.push(ContextInput { range, label: &heading.title, evidence: TrailContextEvidence::Heading });
        }
        self.accept_inputs(&mut inputs, max_candidates, canceled)
    }

    #[cfg(not(feature = "markdown"))]
    fn markdown(&mut self, _: &PagedCapture, _: usize, _: &ResourceBudget,
        _: [ResourceAllocationId; 5], _: &mut impl FnMut() -> bool) -> Result<(), TrailContextError> {
        self.status = TrailContextStatus::CapabilityUnavailable; Ok(())
    }

    fn scratch<'a>(&mut self, count: usize, budget: &ResourceBudget, allocation: ResourceAllocationId)
        -> Result<Option<(Vec<ContextInput<'a>>, ResourceLease)>, TrailContextError> {
        if count > MAX_EXTRACTED_CANDIDATES {
            self.status = TrailContextStatus::ExtractionLimited; return Ok(None);
        }
        self.stats.extracted_candidates = count;
        let charge = size_of::<Vec<ContextInput<'a>>>() + count * size_of::<ContextInput<'a>>();
        let Ok(lease) = budget.try_reserve_managed(self.file.owner(), allocation, ByteLength::new(charge as u64)) else {
            self.status = TrailContextStatus::ResourceLimited; return Ok(None);
        };
        let mut inputs = Vec::new();
        if inputs.try_reserve_exact(count).is_err() || inputs.capacity() > count {
            self.status = TrailContextStatus::ResourceLimited; return Ok(None);
        }
        Ok(Some((inputs, lease)))
    }

    fn accept_inputs(&mut self, inputs: &mut Vec<ContextInput<'_>>, max_candidates: usize,
        canceled: &mut impl FnMut() -> bool) -> Result<(), TrailContextError> {
        for input in inputs.iter() {
            check(canceled)?;
            if input.range.is_empty() || input.range.end().get() > self.source_bytes {
                self.status = TrailContextStatus::InvalidProvenance; return Ok(());
            }
        }
        // Resolve equal ranges deterministically before distance ordering. The
        // exact explicit selection always wins; overlaps remain separate rows.
        inputs.sort_unstable_by(|a, b| (a.range.start().get(), a.range.end().get(), a.evidence, a.label)
            .cmp(&(b.range.start().get(), b.range.end().get(), b.evidence, b.label)));
        check(canceled)?;
        let mut previous = None;
        inputs.retain(|input| {
            let duplicate = input.range == self.selection || previous == Some(input.range);
            previous = Some(input.range);
            if duplicate { self.stats.duplicate_ranges += 1; }
            !duplicate
        });
        inputs.retain(|input| {
            if input.label.len() > MAX_TRAIL_CONTEXT_LABEL_BYTES {
                self.stats.omitted_label_limit += 1; false
            } else { true }
        });
        inputs.sort_unstable_by_key(|input| (distance(self.selection, input.range),
            input.range.start().get(), input.range.end().get()));
        check(canceled)?;
        let capacity = max_candidates - 1;
        self.stats.omitted_candidate_limit = inputs.len().saturating_sub(capacity);
        for input in inputs.iter().take(capacity) {
            check(canceled)?;
            let label = copy_label(input.label)?;
            self.reference_bytes = self.reference_bytes.checked_add(input.range.len().get())
                .ok_or(TrailContextError::InvalidLimits)?;
            self.candidates.push(TrailContextCandidate { id: self.candidates.len() as u64 + 1,
                range: input.range, evidence: input.evidence, label,
                rationale: rationale(self.selection, input.range, input.evidence),
                distance: distance(self.selection, input.range) });
        }
        Ok(())
    }
}

struct ContextInput<'a> { range: ByteRange, label: &'a str, evidence: TrailContextEvidence }

fn distance(selected: ByteRange, context: ByteRange) -> u64 {
    if context.end() < selected.start() { selected.start().get() - context.end().get() }
    else if selected.end() < context.start() { context.start().get() - selected.end().get() }
    else { 0 }
}

fn rationale(selected: ByteRange, context: ByteRange, evidence: TrailContextEvidence) -> &'static str {
    let contains = context.start() <= selected.start() && context.end() >= selected.end();
    let overlaps = context.start() < selected.end() && selected.start() < context.end();
    match (evidence, contains, overlaps) {
        (TrailContextEvidence::Declaration, true, _) => "Heuristic declaration evidence containing the selected range; not compiler-resolved semantics.",
        (TrailContextEvidence::Declaration, false, true) => "Heuristic declaration evidence overlapping the selected range; not compiler-resolved semantics.",
        (TrailContextEvidence::Declaration, false, false) => "Nearby heuristic declaration evidence in this captured source; byte proximity is not a semantic relationship.",
        (TrailContextEvidence::Heading, true, _) => "Qualified Markdown heading source span containing the selected range; the section body is not included.",
        (TrailContextEvidence::Heading, false, true) => "Qualified Markdown heading source span overlapping the selected range; the section body is not included.",
        (TrailContextEvidence::Heading, false, false) => "Nearby qualified Markdown heading source span; byte proximity does not establish a documentation relationship.",
        (TrailContextEvidence::Selection, _, _) => "Explicitly selected original-byte range in this captured source.",
    }
}

fn symbol_status(error: SymbolError) -> Result<TrailContextStatus, TrailContextError> {
    Ok(match error {
        SymbolError::Canceled => return Err(TrailContextError::Canceled),
        SymbolError::SourceLimit => TrailContextStatus::SourceLimit,
        SymbolError::ComplexityLimit => TrailContextStatus::ExtractionLimited,
        SymbolError::UnsupportedEncoding => TrailContextStatus::UnsupportedEncoding,
        SymbolError::ResourceDenied => TrailContextStatus::ResourceLimited,
        SymbolError::InvalidEvidence | SymbolError::StaleSource | SymbolError::StaleQuery | SymbolError::OwnerMismatch => TrailContextStatus::InvalidProvenance,
        SymbolError::UnsupportedLexicalContext | SymbolError::InvalidLimits | SymbolError::NotFound => TrailContextStatus::ExtractionFailed,
    })
}

#[cfg(feature = "markdown")]
fn document_status(error: fcb_document::reader::DocumentReadError) -> Result<TrailContextStatus, TrailContextError> {
    use fcb_document::reader::DocumentReadError;
    Ok(match error {
        DocumentReadError::Canceled => return Err(TrailContextError::Canceled),
        DocumentReadError::SourceLimit => TrailContextStatus::SourceLimit,
        DocumentReadError::InvalidUtf8 => TrailContextStatus::UnsupportedEncoding,
        DocumentReadError::EngineBudget => TrailContextStatus::ExtractionLimited,
        DocumentReadError::ResourceDenied => TrailContextStatus::ResourceLimited,
        DocumentReadError::InvalidOutput | DocumentReadError::InvalidRange | DocumentReadError::StaleCapture
            | DocumentReadError::StaleGeneration | DocumentReadError::OwnerMismatch => TrailContextStatus::InvalidProvenance,
        _ => TrailContextStatus::ExtractionFailed,
    })
}

fn copy_label(label: &str) -> Result<String, TrailContextError> {
    if label.len() > MAX_TRAIL_CONTEXT_LABEL_BYTES { return Err(TrailContextError::InvalidLimits); }
    let mut owned = String::new();
    owned.try_reserve_exact(label.len()).map_err(|_| TrailContextError::ResourceDenied)?;
    if owned.capacity() > label.len() { return Err(TrailContextError::ResourceDenied); }
    owned.push_str(label); Ok(owned)
}
fn check(canceled: &mut impl FnMut() -> bool) -> Result<(), TrailContextError> {
    if canceled() { Err(TrailContextError::Canceled) } else { Ok(()) }
}
