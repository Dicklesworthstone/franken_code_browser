//! Finite-width Regex verification of a complete retained capture.
//!
//! This adapter feeds the existing streaming matcher from the shared stateful
//! decoder. It retains only bounded decoding/matcher windows and requested
//! ranges. A member's rows and count stay provisional until its real EOF;
//! unsupported suffixes, cancellation and work limits discard them all.

use std::{mem::size_of, sync::Arc};
use fcb_core::DecodedUtf8Offset;
use fcb_source::{CaptureEncodingMap, MappingSpan, SpanKind, StatefulChunkDecoder, detect_encoding};
use crate::normalized::SourceScalar;
use super::{RegexCoverage, RegexError, RegexMatch, RegexOptions, RegexPattern, RegexResult,
    RegexStreamCursor, MAX_REGEX_MATCHES, REGEX_STREAM_WORKSPACE_BYTES};

pub const MAX_REGEX_FINITE_CAPTURE_BYTES: usize = 32 * 1024 * 1024;
const DECODE_WINDOW: usize = 16 * 1024;

/// Reserve before scanning and retain until the returned ranges retire. The
/// envelope excludes borrowed source and separately admitted compiled pattern.
/// Its decoder maps, cursor and output capacity do not grow with source size.
pub fn regex_finite_workspace_bytes(max_matches: usize) -> Result<usize, RegexError> {
    if max_matches > MAX_REGEX_MATCHES { return Err(RegexError::InvalidOptions); }
    (DECODE_WINDOW + 8).checked_mul(4 * size_of::<MappingSpan>() + 32)
        .and_then(|bytes| bytes.checked_add(REGEX_STREAM_WORKSPACE_BYTES))
        .and_then(|bytes| bytes.checked_add(max_matches * (2 * size_of::<RegexMatch>() + 64)))
        .and_then(|bytes| bytes.checked_add(16 * 1024))
        .ok_or(RegexError::InvalidOptions)
}

/// Search a whole retained capture through bounded windows. Only patterns with
/// a proven finite consumed width are admitted. The complete-pattern scanner
/// remains the route for unbounded repetition. The original input must fit
/// both the explicit operation allowance and the 32 MiB capture ceiling before
/// any source is decoded; a byte cutoff can never become an invented EOF.
pub fn scan_regex_finite_capture(bytes: &[u8], pattern: &RegexPattern, options: RegexOptions,
    mut canceled: impl FnMut() -> bool) -> Result<RegexResult, RegexError> {
    scan(bytes, pattern, options, &mut canceled)
}

fn scan(bytes: &[u8], pattern: &RegexPattern, options: RegexOptions,
    canceled: &mut dyn FnMut() -> bool) -> Result<RegexResult, RegexError> {
    options.validate()?;
    if pattern.max_match_scalars().is_none() { return Err(RegexError::UnboundedMatch); }
    if canceled() { return Ok(RegexResult::empty(RegexCoverage::Canceled, options)); }
    if bytes.len() > MAX_REGEX_FINITE_CAPTURE_BYTES || bytes.len() as u64 > options.max_bytes_scanned {
        return Ok(RegexResult::empty(RegexCoverage::ByteLimit, options));
    }
    let mut result = RegexResult::empty(RegexCoverage::Complete, options);
    result.matches.try_reserve_exact(options.max_matches).map_err(|_| RegexError::AllocationFailed)?;
    if result.matches.capacity() > options.max_matches { return Err(RegexError::AllocationFailed); }
    let mut cursor = RegexStreamCursor::new(Arc::new(pattern.clone()), options.max_transitions)?;
    let mut decoder = StatefulChunkDecoder::new(detect_encoding(bytes));
    for chunk in bytes.chunks(DECODE_WINDOW) {
        if canceled() { return Ok(incomplete(result, &cursor, RegexCoverage::Canceled)); }
        let map = decoder.decode_chunk(chunk).map_err(|_| RegexError::InvalidRange)?;
        result.scanned_bytes += chunk.len() as u64;
        if let Some(coverage) = feed(&map, &mut cursor, &mut result, options, canceled)? {
            return Ok(incomplete(result, &cursor, coverage));
        }
    }
    if let Some(map) = decoder.finish().map_err(|_| RegexError::InvalidRange)? {
        if let Some(coverage) = feed(&map, &mut cursor, &mut result, options, canceled)? {
            return Ok(incomplete(result, &cursor, coverage));
        }
    }
    while !cursor.is_finished() {
        cursor.finish(&mut *canceled)?;
        drain(&mut cursor, &mut result, options);
    }
    result.transitions = cursor.transitions();
    if canceled() { return Ok(incomplete(result, &cursor, RegexCoverage::Canceled)); }
    match cursor.coverage() {
        Some(RegexCoverage::Complete) => {
            result.matches_seen = cursor.matches_seen();
            Ok(result)
        }
        Some(coverage) => Ok(incomplete(result, &cursor, coverage)),
        None => Err(RegexError::InvalidRange),
    }
}

fn feed(map: &CaptureEncodingMap, cursor: &mut RegexStreamCursor, result: &mut RegexResult,
    options: RegexOptions, canceled: &mut dyn FnMut() -> bool) -> Result<Option<RegexCoverage>, RegexError> {
    if map.spans().iter().any(|span| matches!(span.kind,
        SpanKind::ReplacementMalformed | SpanKind::EscapedByte)) {
        return Ok(Some(RegexCoverage::UnsupportedText));
    }
    for (offset, ch) in map.decoded_text().char_indices() {
        let decoded_start = map.base_decoded_offset().checked_add(offset as u64).ok_or(RegexError::InvalidRange)?;
        let decoded_end = decoded_start.checked_add(ch.len_utf8() as u64).ok_or(RegexError::InvalidRange)?;
        let raw_start = map.decoded_utf8_to_byte_offset(DecodedUtf8Offset::new(decoded_start))
            .map_err(|_| RegexError::InvalidRange)?.get();
        let raw_end = map.decoded_utf8_to_byte_offset(DecodedUtf8Offset::new(decoded_end))
            .map_err(|_| RegexError::InvalidRange)?.get();
        cursor.push(SourceScalar { ch, raw_start, raw_end, decoded_start, decoded_end }, &mut *canceled)?;
        drain(cursor, result, options);
        if let Some(coverage) = cursor.coverage() { return Ok(Some(coverage)); }
    }
    Ok(None)
}

fn drain(cursor: &mut RegexStreamCursor, result: &mut RegexResult, options: RegexOptions) {
    while let Some(matched) = cursor.next_match() {
        if matched.occurrence_id > options.skip_matches && result.matches.len() < options.max_matches {
            result.matches.push(matched);
        }
    }
}

fn incomplete(mut result: RegexResult, cursor: &RegexStreamCursor, coverage: RegexCoverage) -> RegexResult {
    result.matches.clear();
    result.matches_seen = 0;
    result.transitions = cursor.transitions();
    result.coverage = coverage;
    result
}
