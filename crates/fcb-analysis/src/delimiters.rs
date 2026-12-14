#![forbid(unsafe_code)]

//! Matching `()`, `[]` and `{}` in one complete captured source.
//!
//! FrankenMarkdown owns lexical boundaries. Only its punctuation terminals
//! participate; comments, strings, template contents and other opaque tokens
//! never supply a mate. These are lexical navigation candidates, not compiler
//! structure. Both directions use the same bounded stack and original-source
//! mapping, including UTF-16 and a leading BOM. Angle brackets are excluded.

mod lexical;
#[cfg(test)]
mod tests;

use std::{mem::size_of, ops::Range};
use fcb_core::{ByteLength, ByteRange, FileId,
    ResourceAllocationId, ResourceBudget, ResourceLease, SourceRevision};
use fcb_source::{CaptureRequest, DetectedEncoding, detect_encoding};
use franken_markdown::highlight::{Span, Tok, highlight_into};
use crate::source_map::{SourceMap, SourceMapError};
use crate::symbols::SymbolLanguage;

/// Original bytes and decoded UTF-8 each have this ceiling. The upstream batch
/// lexer is bracketed by cancellation checks; work is bounded, not resumable.
/// Larger or expansion-limited captures remain readable without a delimiter claim.
pub const MAX_DELIMITER_SOURCE_BYTES: usize = 1024 * 1024;
pub const MAX_DELIMITER_DEPTH: usize = 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DelimiterError {
    SourceLimit, ComplexityLimit, InvalidSelection, UnsupportedLanguage,
    UnsupportedEncoding, UnsupportedLexicalContext, InvalidEvidence,
    ResourceDenied, Canceled,
}
impl DelimiterError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::SourceLimit => "DELIMITER_SOURCE_LIMIT",
            Self::ComplexityLimit => "DELIMITER_COMPLEXITY_LIMIT",
            Self::InvalidSelection => "DELIMITER_INVALID_SELECTION",
            Self::UnsupportedLanguage => "DELIMITER_UNSUPPORTED_LANGUAGE",
            Self::UnsupportedEncoding => "DELIMITER_UNSUPPORTED_ENCODING",
            Self::UnsupportedLexicalContext => "DELIMITER_UNSUPPORTED_LEXICAL_CONTEXT",
            Self::InvalidEvidence => "DELIMITER_INVALID_EVIDENCE",
            Self::ResourceDenied => "DELIMITER_RESOURCE_DENIED",
            Self::Canceled => "DELIMITER_CANCELED",
        }
    }
}
impl std::fmt::Display for DelimiterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(self.code()) }
}
impl std::error::Error for DelimiterError {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DelimiterState { Matched, Unmatched, Mismatched, NotCode, NotDelimiter }
impl DelimiterState {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Matched => "matched", Self::Unmatched => "unmatched",
            Self::Mismatched => "mismatched", Self::NotCode => "not-code",
            Self::NotDelimiter => "not-delimiter",
        }
    }
}

/// Source-specific receipt. A matching range is present only for `Matched`;
/// malformed nesting never produces a guessed destination.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DelimiterMatch {
    file: FileId,
    revision: SourceRevision,
    language: SymbolLanguage,
    state: DelimiterState,
    selected: ByteRange,
    matching: Option<ByteRange>,
}
impl DelimiterMatch {
    pub const fn file(self) -> FileId { self.file }
    pub const fn revision(self) -> SourceRevision { self.revision }
    pub const fn language(self) -> SymbolLanguage { self.language }
    pub const fn state(self) -> DelimiterState { self.state }
    pub const fn selected_range(self) -> ByteRange { self.selected }
    pub const fn matching_range(self) -> Option<ByteRange> { self.matching }
    pub const fn evidence_level(self) -> &'static str { "lexical-delimiter-candidate" }
}

struct Input<'a> {
    map: SourceMap<'a>,
    selected: Range<usize>,
    _lease: ResourceLease,
}

fn prepare<'a>(source: &'a [u8], request: CaptureRequest,
    encoding: Option<DetectedEncoding>, selected: ByteRange, budget: &ResourceBudget,
    allocation: ResourceAllocationId, canceled: &mut impl FnMut() -> bool)
    -> Result<Input<'a>, DelimiterError> {
    check(canceled)?;
    if request.range().is_some() { return Err(DelimiterError::InvalidEvidence); }
    if source.len() > MAX_DELIMITER_SOURCE_BYTES { return Err(DelimiterError::SourceLimit); }
    if selected.end().get() > source.len() as u64 {
        return Err(DelimiterError::InvalidSelection);
    }
    let encoding = encoding.unwrap_or_else(|| detect_encoding(source));
    if encoding == DetectedEncoding::Unsupported { return Err(DelimiterError::UnsupportedEncoding); }
    // Reserve before constructing the sparse source map or upstream tokenizers.
    // One bounded decoder map replaces the source-sized provenance table. Four
    // token-sized buffers retain the existing upstream/JS-guard overlap allowance.
    let decoded_capacity = SourceMap::decoded_capacity(source.len(), encoding, MAX_DELIMITER_SOURCE_BYTES)
        .map_err(source_map_error)?;
    let token_bytes = decoded_capacity.max(1).checked_mul(4 * size_of::<Span>())
        .ok_or(DelimiterError::ResourceDenied)?;
    let charge = SourceMap::workspace_bytes(source.len(), decoded_capacity).map_err(source_map_error)?
        .checked_add(token_bytes)
        .and_then(|n| n.checked_add(MAX_DELIMITER_DEPTH * size_of::<usize>() + 4096))
        .ok_or(DelimiterError::ResourceDenied)?;
    let lease = budget.try_reserve_managed(request.file().owner(), allocation, ByteLength::new(charge as u64))
        .map_err(|_| DelimiterError::ResourceDenied)?;
    let map = SourceMap::build(source, encoding, MAX_DELIMITER_SOURCE_BYTES,
        MAX_DELIMITER_SOURCE_BYTES, canceled).map_err(source_map_error)?;
    check(canceled)?;
    if selected.is_empty() {
        let at = map.decoded_caret(selected.start()).map_err(|_| DelimiterError::InvalidSelection)?;
        let at = usize::try_from(at.get()).map_err(|_| DelimiterError::InvalidSelection)?;
        return Ok(Input { map, selected: at..at, _lease: lease });
    }
    let decoded = map.decoded_range_for_original(selected)
        .map_err(|_| DelimiterError::InvalidSelection)?;
    if map.mapped(decoded.start().get(), decoded.end().get()).map_err(|_| DelimiterError::InvalidSelection)? != selected {
        return Err(DelimiterError::InvalidSelection);
    }
    let start = usize::try_from(decoded.start().get()).map_err(|_| DelimiterError::InvalidSelection)?;
    let end = usize::try_from(decoded.end().get()).map_err(|_| DelimiterError::InvalidSelection)?;
    Ok(Input { map, selected: start..end, _lease: lease })
}

fn tokenize(text: &str, language: SymbolLanguage, canceled: &mut impl FnMut() -> bool)
    -> Result<Vec<Span>, DelimiterError> {
    lexical::check_source(text, language, canceled)?;
    let capacity = text.len().max(1);
    let mut spans = Vec::new();
    spans.try_reserve_exact(capacity).map_err(|_| DelimiterError::ResourceDenied)?;
    if spans.capacity() > capacity { return Err(DelimiterError::ResourceDenied); }
    check(canceled)?;
    highlight_into(language.name(), text, &mut spans);
    check(canceled)?;
    if spans.capacity() > capacity { return Err(DelimiterError::ResourceDenied); }
    lexical::validate(text, language, &spans, canceled)?;
    Ok(spans)
}

// Never scan opaque token contents or resynthesize a token stream from
// stripped source. Both queries see precisely the same lexical terminals.
fn punctuation<'a>(text: &'a str, spans: &'a [Span]) -> impl DoubleEndedIterator<Item = (usize, char)> + 'a {
    spans.iter().filter(|span| span.kind == Tok::Punct).flat_map(move |span| {
        text[span.start..span.end].char_indices().map(move |(offset, ch)| (span.start + offset, ch))
    })
}

/// Analyze only the supplied complete observation. `selected` must contain one
/// complete original-source scalar; an ordinary non-bracket scalar reports
/// `NotDelimiter`. Extents, malformed decoding, split scalars and unsupported
/// lexical contexts fail explicitly. The function performs no source I/O and
/// retains no source-sized state after returning.
#[allow(clippy::too_many_arguments)]
pub fn matching_delimiter(source: &[u8], request: CaptureRequest, language: SymbolLanguage,
    encoding: Option<DetectedEncoding>, selected: ByteRange, budget: &ResourceBudget,
    allocation: ResourceAllocationId, mut canceled: impl FnMut() -> bool)
    -> Result<DelimiterMatch, DelimiterError> {
    let input = prepare(source, request, encoding, selected, budget, allocation, &mut canceled)?;
    let map = &input.map;
    let text = map.decoded_text();
    let start = input.selected.start;
    let end = input.selected.end;
    let selected_text = text.get(start..end).ok_or(DelimiterError::InvalidSelection)?;
    let mut scalars = selected_text.chars();
    let scalar = scalars.next().ok_or(DelimiterError::InvalidSelection)?;
    if scalars.next().is_some() { return Err(DelimiterError::InvalidSelection); }
    let receipt = |state, matching| DelimiterMatch { file: request.file(), revision: request.revision(),
        language, state, selected, matching };
    if !is_delimiter(scalar) {
        check(&mut canceled)?;
        return Ok(receipt(DelimiterState::NotDelimiter, None));
    }

    let spans = tokenize(text, language, &mut canceled)?;
    let selected_token = spans.get(spans.partition_point(|span| span.end <= start))
        .ok_or(DelimiterError::InvalidEvidence)?;
    if selected_token.start > start || selected_token.end < end { return Err(DelimiterError::InvalidEvidence); }
    if selected_token.kind != Tok::Punct {
        check(&mut canceled)?;
        return Ok(receipt(DelimiterState::NotCode, None));
    }

    let punctuation = punctuation(text, &spans);
    let forward = is_open(scalar);
    let (state, counterpart) = if forward {
        walk(punctuation.filter(|(offset, _)| *offset > start), scalar, true, &mut canceled)?
    } else {
        walk(punctuation.rev().filter(|(offset, _)| *offset < start), scalar, false, &mut canceled)?
    };
    let matching = counterpart.map(|offset| {
        map.mapped(offset as u64, offset as u64 + 1).map_err(source_map_error)
    }).transpose()?;
    check(&mut canceled)?;
    Ok(receipt(state, matching))
}

/// The next strictly larger lexical pair around an original selection.
/// The candidate includes both delimiters. A source bookmark must lie
/// between them, never just before the opener or just after the closer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EnclosingBlock {
    request: CaptureRequest,
    language: SymbolLanguage,
    selected: ByteRange,
    state: DelimiterState,
    block: Option<(ByteRange, &'static str)>,
}
impl EnclosingBlock {
    pub const fn request(self) -> CaptureRequest { self.request }
    pub const fn language(self) -> SymbolLanguage { self.language }
    pub const fn selected_range(self) -> ByteRange { self.selected }
    pub const fn state(self) -> DelimiterState { self.state }
    /// Original half-open range and the exact two ASCII delimiter characters.
    pub const fn block(self) -> Option<(ByteRange, &'static str)> { self.block }
    pub const fn evidence_level(self) -> &'static str { "lexical-delimiter-candidate" }
}

/// Expand a selected expression, a cross-page original range or a point in
/// one immutable source. Iterate upstream punctuation once, storing just
/// opening offsets. The first completed pair covering the full selection
/// is the innermost one. Reapplying the operation climbs exactly one level.
#[allow(clippy::too_many_arguments)]
pub fn enclosing_block(source: &[u8], request: CaptureRequest, language: SymbolLanguage,
    encoding: Option<DetectedEncoding>, selected: ByteRange, budget: &ResourceBudget,
    allocation: ResourceAllocationId, mut canceled: impl FnMut() -> bool)
    -> Result<EnclosingBlock, DelimiterError> {
    let input = prepare(source, request, encoding, selected, budget, allocation, &mut canceled)?;
    let text = input.map.decoded_text();
    let spans = tokenize(text, language, &mut canceled)?;
    let mut stack = [0usize; MAX_DELIMITER_DEPTH];
    let mut depth = 0;
    let mut answer = EnclosingBlock { request, language, selected, state: DelimiterState::Unmatched, block: None };
    let start = input.selected.start;
    let end = input.selected.end;
    for (ordinal, (offset, ch)) in punctuation(text, &spans).enumerate() {
        if ordinal & 255 == 0 { check(&mut canceled)?; }
        if depth == 0 && (offset > start || (start == end && offset == start)) { break; }
        if !is_delimiter(ch) { continue; }
        if is_open(ch) {
            if depth == stack.len() { return Err(DelimiterError::ComplexityLimit); }
            stack[depth] = offset;
            depth += 1;
            continue;
        }
        if depth == 0 { continue; }
        depth -= 1;
        let open = stack[depth];
        if !pair(text.as_bytes()[open] as char, ch) {
            // Never cross malformed nesting. A broken prefix cannot invalidate
            // a later independent pair or contribute an opener to that pair.
            if offset >= start {
                answer.state = DelimiterState::Mismatched;
                break;
            }
            depth = 0;
            continue;
        }
        let after = offset + 1;
        let contains = if start == end { open < start && start < after }
            else { open <= start && end <= after && (open < start || end < after) };
        if !contains { continue; }
        let pair = match ch {
            ')' => "()", ']' => "[]", '}' => "{}",
            _ => return Err(DelimiterError::InvalidEvidence),
        };
        let range = input.map.mapped(open as u64, after as u64).map_err(source_map_error)?;
        answer.state = DelimiterState::Matched;
        answer.block = Some((range, pair));
        break;
    }
    check(&mut canceled)?;
    Ok(answer)
}

fn source_map_error(error: SourceMapError) -> DelimiterError {
    match error {
        SourceMapError::SourceLimit => DelimiterError::SourceLimit,
        SourceMapError::UnsupportedEncoding => DelimiterError::UnsupportedEncoding,
        SourceMapError::InvalidEvidence => DelimiterError::InvalidEvidence,
        SourceMapError::ResourceDenied | SourceMapError::ComplexityLimit => DelimiterError::ResourceDenied,
        SourceMapError::Canceled => DelimiterError::Canceled,
    }
}

fn check(canceled: &mut impl FnMut() -> bool) -> Result<(), DelimiterError> {
    if canceled() { Err(DelimiterError::Canceled) } else { Ok(()) }
}
fn is_open(ch: char) -> bool { matches!(ch, '(' | '[' | '{') }
fn is_delimiter(ch: char) -> bool { matches!(ch, '(' | ')' | '[' | ']' | '{' | '}') }
fn pair(open: char, close: char) -> bool { matches!((open, close), ('(', ')') | ('[', ']') | ('{', '}')) }

fn walk(punctuation: impl Iterator<Item = (usize, char)>, selected: char, forward: bool,
    canceled: &mut impl FnMut() -> bool) -> Result<(DelimiterState, Option<usize>), DelimiterError> {
    let mut stack = [0u8; MAX_DELIMITER_DEPTH];
    stack[0] = selected as u8;
    let mut depth = 1;
    for (ordinal, (offset, ch)) in punctuation.enumerate() {
        if ordinal & 255 == 0 { check(canceled)?; }
        if !is_delimiter(ch) { continue; }
        if is_open(ch) == forward {
            if depth == stack.len() { return Err(DelimiterError::ComplexityLimit); }
            stack[depth] = ch as u8;
            depth += 1;
        } else {
            let top = stack[depth - 1] as char;
            if !(if forward { pair(top, ch) } else { pair(ch, top) }) {
                return Ok((DelimiterState::Mismatched, None));
            }
            depth -= 1;
            if depth == 0 { return Ok((DelimiterState::Matched, Some(offset))); }
        }
    }
    check(canceled)?;
    Ok((DelimiterState::Unmatched, None))
}
