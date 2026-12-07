#![forbid(unsafe_code)]

//! Source token presentation adapter. The upstream lexer owns every classification.
//! Offsets are UTF-16 code units for native attributed strings, not byte offsets.
use std::mem::size_of;
use fcb_core::{ByteLength, ResourceAllocationId, ResourceBudget, ResourceLease};
use franken_markdown::highlight::{self, Span, Tok};

pub const MAX_SOURCE_HIGHLIGHT_BYTES: usize = 4 * 1024 * 1024;
const SPANS_PER_CANCEL_CHECK: usize = 1024;
const SCALARS_PER_CANCEL_CHECK: usize = 4096;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SourceHighlightError { Limit, Admission, InvalidSpans, Canceled }
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SourceTokenRun { pub start: u64, pub length: u64, pub role: &'static str }
pub struct SourceHighlight {
    pub language: &'static str,
    pub syntax_supported: bool,
    pub runs: Vec<SourceTokenRun>,
    _lease: ResourceLease,
}

/// Highlight one complete supplied UTF-8 observation. This synchronous worker
/// operation does no I/O and must never run in a redraw callback.
pub fn source_highlight(text: &str, language: &str, budget: &ResourceBudget,
    allocation: ResourceAllocationId, owner: fcb_core::ArenaOwnerId)
    -> Result<SourceHighlight, SourceHighlightError> {
    source_highlight_with_cancel(text, language, budget, allocation, owner, || false)
}

/// Highlight a complete observation, checking cancellation before and after
/// upstream classification and during span validation and UTF-16 conversion.
/// The upstream whole-source classifier itself has no cancellation hook. Using
/// it preserves classifications that depend on earlier tokens or later input;
/// arbitrary chunk boundaries must not change those classifications.
///
/// The temporary span capacity is admitted before classification. The actual
/// coalesced run capacity is admitted while spans are still live, and only that
/// retained capacity remains charged after conversion. Cancellation and every
/// other failure release all of this operation's reservations and publish no
/// partial result.
pub fn source_highlight_with_cancel(text: &str, language: &str, budget: &ResourceBudget,
    allocation: ResourceAllocationId, owner: fcb_core::ArenaOwnerId,
    mut canceled: impl FnMut() -> bool) -> Result<SourceHighlight, SourceHighlightError> {
    if text.len() > MAX_SOURCE_HIGHLIGHT_BYTES { return Err(SourceHighlightError::Limit); }
    check_canceled(&mut canceled)?;
    let capacity = text.len().max(1);
    let lease = budget.try_reserve_managed(owner, allocation, managed_charge(capacity, 0)?)
        .map_err(|_| SourceHighlightError::Admission)?;
    let language = canonical_language(language);
    let supported = highlight::is_supported(language);
    let mut spans = Vec::new();
    spans.try_reserve_exact(capacity).map_err(|_| SourceHighlightError::Admission)?;
    if spans.capacity() > capacity { return Err(SourceHighlightError::Admission); }
    highlight::highlight_into(language, text, &mut spans);
    if spans.capacity() > capacity { return Err(SourceHighlightError::InvalidSpans); }
    check_canceled(&mut canceled)?;
    let run_count = validated_run_count(text, &spans, &mut canceled)?;
    lease.reconcile(managed_charge(spans.capacity(), run_count)?)
        .map_err(|_| SourceHighlightError::Admission)?;
    let mut runs = Vec::<SourceTokenRun>::new();
    runs.try_reserve_exact(run_count).map_err(|_| SourceHighlightError::Admission)?;
    if runs.capacity() > run_count { return Err(SourceHighlightError::Admission); }
    check_canceled(&mut canceled)?;
    let mut next_utf16 = 0u64;
    let mut scalars_until_check = SCALARS_PER_CANCEL_CHECK;
    for (index, span) in spans.iter().enumerate() {
        if index % SPANS_PER_CANCEL_CHECK == 0 { check_canceled(&mut canceled)?; }
        let fragment = text.get(span.start..span.end).ok_or(SourceHighlightError::InvalidSpans)?;
        let length = utf16_length(fragment, &mut scalars_until_check, &mut canceled)?;
        if length != 0 {
            let token_role = role(span.kind);
            if let Some(previous) = runs.last_mut().filter(|run| run.role == token_role) {
                previous.length = previous.length.checked_add(length)
                    .ok_or(SourceHighlightError::InvalidSpans)?;
            } else {
                if runs.len() == run_count { return Err(SourceHighlightError::InvalidSpans); }
                runs.push(SourceTokenRun { start: next_utf16, length, role: token_role });
            }
        }
        next_utf16 = next_utf16.checked_add(length).ok_or(SourceHighlightError::InvalidSpans)?;
    }
    if runs.len() != run_count { return Err(SourceHighlightError::InvalidSpans); }
    check_canceled(&mut canceled)?;
    drop(spans);
    lease.reconcile(managed_charge(0, runs.capacity())?)
        .map_err(|_| SourceHighlightError::Admission)?;
    check_canceled(&mut canceled)?;
    Ok(SourceHighlight { language, syntax_supported: supported, runs, _lease: lease })
}

fn managed_charge(span_capacity: usize, run_capacity: usize) -> Result<ByteLength, SourceHighlightError> {
    let bytes = span_capacity.checked_mul(size_of::<Span>())
        .and_then(|spans| run_capacity.checked_mul(size_of::<SourceTokenRun>())
            .and_then(|runs| spans.checked_add(runs)))
        .and_then(|bytes| bytes.checked_add(size_of::<SourceHighlight>()))
        .ok_or(SourceHighlightError::Admission)?;
    u64::try_from(bytes).map(ByteLength::new).map_err(|_| SourceHighlightError::Admission)
}

fn validated_run_count(text: &str, spans: &[Span], canceled: &mut impl FnMut() -> bool)
    -> Result<usize, SourceHighlightError> {
    let mut next_byte = 0;
    let mut previous_role = None;
    let mut count = 0usize;
    for (index, span) in spans.iter().enumerate() {
        if index % SPANS_PER_CANCEL_CHECK == 0 { check_canceled(canceled)?; }
        if span.start != next_byte || span.end < span.start || text.get(span.start..span.end).is_none() {
            return Err(SourceHighlightError::InvalidSpans);
        }
        next_byte = span.end;
        if span.start != span.end {
            let token_role = role(span.kind);
            if previous_role != Some(token_role) {
                count = count.checked_add(1).ok_or(SourceHighlightError::InvalidSpans)?;
                previous_role = Some(token_role);
            }
        }
    }
    if next_byte != text.len() { return Err(SourceHighlightError::InvalidSpans); }
    check_canceled(canceled)?;
    Ok(count)
}

fn utf16_length(text: &str, scalars_until_check: &mut usize, canceled: &mut impl FnMut() -> bool)
    -> Result<u64, SourceHighlightError> {
    let mut length = 0u64;
    for character in text.chars() {
        if *scalars_until_check == 0 {
            check_canceled(canceled)?;
            *scalars_until_check = SCALARS_PER_CANCEL_CHECK;
        }
        length = length.checked_add(character.len_utf16() as u64)
            .ok_or(SourceHighlightError::InvalidSpans)?;
        *scalars_until_check -= 1;
    }
    Ok(length)
}

fn check_canceled(canceled: &mut impl FnMut() -> bool) -> Result<(), SourceHighlightError> {
    if canceled() { Err(SourceHighlightError::Canceled) } else { Ok(()) }
}

fn role(kind: Tok) -> &'static str {
    match kind { Tok::Plain => "plain", Tok::Keyword => "keyword", Tok::Type => "type",
        Tok::Func => "function", Tok::Str => "string", Tok::Number => "number",
        Tok::Comment => "comment", Tok::Operator => "operator", Tok::Punct => "punctuation" }
}

/// Canonical language selection shared by source rendering and cache identity.
pub fn canonical_language(query: &str) -> &'static str {
    franken_markdown::LanguageId::from_query(query).map_or("plain", |id| id.canonical_name())
}
