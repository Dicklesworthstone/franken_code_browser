use super::*;
use fcb_core::{ByteOffset, DecodedUtf8Offset};
use fcb_source::{CaptureEncodingMap, MappingSpan, SpanKind, StatefulChunkDecoder, detect_encoding};

const DECODE_WINDOW: usize = 16 * 1024;

/// A conservative reservation envelope for the capture adapter. It includes
/// the admitted decoded String, endpoint table, decoder-map construction and
/// vector growth overlap, two NFA frontiers, selected ranges and endpoint maps.
/// The caller retains this reservation until the result and scratch are retired.
/// Pattern compilation needs REGEX_PATTERN_WORKSPACE_BYTES separately.
pub fn regex_workspace_bytes(source_bytes: usize, max_matches: usize) -> Result<usize, RegexError> {
    if max_matches > MAX_REGEX_MATCHES { return Err(RegexError::InvalidOptions); }
    // Malformed decoder output may transiently expand before it is refused;
    // only bounded maps exist, never a source-sized provenance vector.
    let decoded = source_bytes.min(MAX_REGEX_SOURCE_BYTES).saturating_mul(3).min(MAX_REGEX_SOURCE_BYTES);
    let decode_scratch = (DECODE_WINDOW + 8).checked_mul(4 * std::mem::size_of::<MappingSpan>() + 32)
        .ok_or(RegexError::InvalidOptions)?;
    decoded.checked_mul(2 + std::mem::size_of::<u32>())
        .and_then(|bytes| bytes.checked_add(decode_scratch))
        .and_then(|bytes| bytes.checked_add(MAX_REGEX_STATES * 4 * std::mem::size_of::<usize>()))
        .and_then(|bytes| bytes.checked_add(max_matches * (2 * std::mem::size_of::<RegexMatch>() + 64)))
        .and_then(|bytes| bytes.checked_add(16 * 1024))
        .ok_or(RegexError::InvalidOptions)
}

/// Decode one explicitly complete original-byte input, match its exact scalar
/// representation and map retained endpoints back to its original coordinates.
/// UTF-8 and BOM-marked UTF-16 are admitted; malformed input is unsupported,
/// never searched through invented replacement characters. A byte budget below
/// the full input returns ByteLimit before parsing any source prefix.
pub fn scan_regex_capture(bytes: &[u8], pattern: &RegexPattern, options: RegexOptions,
    mut canceled: impl FnMut() -> bool) -> Result<RegexResult, RegexError> {
    options.validate()?;
    if canceled() { return Ok(RegexResult::empty(RegexCoverage::Canceled, options)); }
    if bytes.len() > MAX_REGEX_SOURCE_BYTES || bytes.len() as u64 > options.max_bytes_scanned {
        return Ok(RegexResult::empty(RegexCoverage::ByteLimit, options));
    }
    let encoding = detect_encoding(bytes);
    // Valid UTF-8 is already the exact scalar domain after removing one
    // initial BOM. Borrow it directly, avoiding a second source-sized string
    // and both decoder-map passes. Invalid UTF-8 stays on the shared decoder
    // path to preserve malformed-input diagnostics and byte accounting.
    let header = encoding.bom_bytes_len();
    if encoding.is_utf8() && let Ok(text) = std::str::from_utf8(&bytes[header as usize..]) {
        let mut result = engine::scan_text(text, pattern, options, &mut canceled)?;
        result.scanned_bytes = bytes.len() as u64;
        if header != 0 {
            for (i, hit) in result.matches.iter_mut().enumerate() {
                if i % 256 == 0 && canceled() {
                    return Ok(engine::incomplete(result, RegexCoverage::Canceled));
                }
                // Both endpoints are bounded by the admitted source length.
                hit.original_byte_range = ByteRange::new(
                    ByteOffset::new(header + hit.decoded_range.start().get()),
                    ByteOffset::new(header + hit.decoded_range.end().get()))
                    .map_err(|_| RegexError::InvalidRange)?;
            }
        }
        return Ok(result);
    }
    let mut decoder = StatefulChunkDecoder::new(encoding);
    let mut text = String::new();
    // All admitted encodings need no more than 3 decoded bytes per original
    // byte. Reserve the maximum admitted length once, avoiding growth overlap.
    text.try_reserve_exact(bytes.len().saturating_mul(3).min(MAX_REGEX_SOURCE_BYTES))
        .map_err(|_| RegexError::AllocationFailed)?;
    let mut status = RegexResult::empty(RegexCoverage::Complete, options);
    for chunk in bytes.chunks(DECODE_WINDOW) {
        if canceled() { status.coverage = RegexCoverage::Canceled; return Ok(status); }
        let map = decoder.decode_chunk(chunk).map_err(|_| RegexError::InvalidRange)?;
        status.scanned_bytes += chunk.len() as u64;
        if let Some(coverage) = append_text(&mut text, &map) { status.coverage = coverage; return Ok(status); }
    }
    if let Some(map) = decoder.finish().map_err(|_| RegexError::InvalidRange)? {
        if let Some(coverage) = append_text(&mut text, &map) { status.coverage = coverage; return Ok(status); }
    }
    if canceled() { status.coverage = RegexCoverage::Canceled; return Ok(status); }
    let mut result = engine::scan_text(&text, pattern, options, &mut canceled)?;
    result.scanned_bytes = status.scanned_bytes;
    if !result.is_complete() || result.matches.is_empty() { return Ok(result); }

    // Match endpoints are ordered because nonoverlapping ranges were selected.
    // A second bounded decoder pass maps only retained endpoints. It performs
    // no I/O and does not retain every source scalar's mapping.
    let mut decoder = StatefulChunkDecoder::new(encoding);
    let mut endpoint = 0usize;
    for chunk in bytes.chunks(DECODE_WINDOW) {
        if canceled() { return Ok(engine::incomplete(result, RegexCoverage::Canceled)); }
        let map = decoder.decode_chunk(chunk).map_err(|_| RegexError::InvalidRange)?;
        map_endpoints(&mut result.matches, &mut endpoint, &map)?;
        if endpoint == result.matches.len() * 2 { break; }
    }
    if endpoint < result.matches.len() * 2 {
        if let Some(map) = decoder.finish().map_err(|_| RegexError::InvalidRange)? {
            map_endpoints(&mut result.matches, &mut endpoint, &map)?;
        }
    }
    if endpoint != result.matches.len() * 2 { return Err(RegexError::InvalidRange); }
    if canceled() { return Ok(engine::incomplete(result, RegexCoverage::Canceled)); }
    Ok(result)
}

fn append_text(text: &mut String, map: &CaptureEncodingMap) -> Option<RegexCoverage> {
    if map.spans().iter().any(|span| matches!(span.kind, SpanKind::ReplacementMalformed | SpanKind::EscapedByte)) {
        return Some(RegexCoverage::UnsupportedText);
    }
    if text.len().checked_add(map.decoded_text().len()).is_none_or(|len| len > MAX_REGEX_SOURCE_BYTES) {
        return Some(RegexCoverage::DecodedLimit);
    }
    text.push_str(map.decoded_text()); None
}

fn map_endpoints(matches: &mut [RegexMatch], endpoint: &mut usize, map: &CaptureEncodingMap)
    -> Result<(), RegexError> {
    let first = map.base_decoded_offset();
    let last = first.checked_add(map.total_decoded_bytes()).ok_or(RegexError::InvalidRange)?;
    while *endpoint < matches.len() * 2 {
        let matched = &mut matches[*endpoint / 2];
        let start = *endpoint % 2 == 0;
        let decoded = if start { matched.decoded_range.start().get() } else { matched.decoded_range.end().get() };
        if decoded > last { break; }
        if decoded < first { return Err(RegexError::InvalidRange); }
        let raw = map.decoded_utf8_to_byte_offset(DecodedUtf8Offset::new(decoded))
            .map_err(|_| RegexError::InvalidRange)?;
        // Keep a valid temporary range while its two endpoints are mapped.
        // The original decoded offsets can be on either side of raw offsets.
        matched.original_byte_range = if start {
            ByteRange::new(raw, raw)
        } else { ByteRange::new(matched.original_byte_range.start(), ByteOffset::new(raw.get())) }
            .map_err(|_| RegexError::InvalidRange)?;
        *endpoint += 1;
    }
    Ok(())
}
