#![forbid(unsafe_code)]

//! Resolve one native text selection through the same captured-source map as
//! its reader page. The host supplies decoded UTF-8 boundaries, not guessed
//! original-byte positions. No file, query, outline or document state changes.

use fcb_core::{ByteRange, DecodedUtf8Offset, DecodedUtf8Range};
use fcb::search::extents::{ExtentText, ExtentViewError};
use fcb::search::identifier::{identifier_at, MAX_IDENTIFIER_BYTES};
use fcb::search::symbols::ReferenceError;
use super::{AppError, BrowserSession, ByteLength, HostResponse, ObservedExtent,
    QueryGeneration, ReaderSession, ReaderSessionError, MAX_READER_WINDOW_BYTES, check, range};
use crate::EXIT_OK;

/// Reader page boundaries can move outward by a few scalar/CRLF context bytes.
/// The actual decoder request remains at most MAX_READER_WINDOW_BYTES, and its
/// exact resulting range must match the caller's accepted visible page.
pub const MAX_READER_SELECTION_WINDOW_BYTES: usize = MAX_READER_WINDOW_BYTES + 16;

impl ReaderSession {
    /// Resolve a nonempty decoded-text range within an accepted original-byte
    /// page. Both ranges are half-open; decoded positions count UTF-8 bytes,
    /// not UTF-16 units, scalars, graphemes or visual glyphs. The native host
    /// remains responsible for native grapheme-boundary hit testing and for
    /// associating the receipt with the source/page the user actually saw.
    ///
    /// The shared decoder owns BOM, malformed-sequence and CRLF semantics.
    /// Original bytes remain lossless even when selected text has replacements.
    /// This materializes at most one page and 256 KiB of selected source; larger
    /// selections fail explicitly instead of silently publishing a prefix.
    pub fn resolve_selection(
        &mut self,
        window_start: u64,
        window_end: u64,
        utf8_start: u64,
        utf8_end: u64,
        mut canceled: impl FnMut() -> bool,
    ) -> Result<HostResponse, ReaderSessionError> {
        check(&mut canceled)?;
        let window = range(window_start, window_end)?;
        if window.is_empty() || window_end > self.length() || utf8_start >= utf8_end {
            return Err(ReaderSessionError::InvalidRange);
        }
        if window.len().get() > MAX_READER_SELECTION_WINDOW_BYTES as u64 {
            return Err(ReaderSessionError::InvalidLimits);
        }
        let decoded = DecodedUtf8Range::new(
            DecodedUtf8Offset::new(utf8_start),
            DecodedUtf8Offset::new(utf8_end),
        ).map_err(|_| ReaderSessionError::InvalidRange)?;

        // A maximum-sized page can be slightly wider after its leading scalar
        // boundary moved backwards. Decode a bounded suffix request: only the
        // existing decoder may move that start, and only to EXACTLY window_start.
        let requested_start = window_start.max(window_end.saturating_sub(MAX_READER_WINDOW_BYTES as u64));
        let requested = range(requested_start, window_end)?;
        let text = self.decode_selection_window(requested, &mut canceled)?;
        if text.range() != window {
            return Err(ReaderSessionError::InvalidRange);
        }
        let selected = text.text_selection(decoded)?;
        if selected.original_range.is_empty()
            || text.source_to_text(selected.original_range)? != decoded
            || selected.original_bytes != text.extent().range_bytes(selected.original_range).map_err(ExtentViewError::from)?
        {
            return Err(ReaderSessionError::InvalidRange);
        }
        if selected.original_range.len().get() > MAX_READER_WINDOW_BYTES as u64 {
            return Err(ReaderSessionError::InvalidLimits);
        }
        check(&mut canceled)?;
        let mut out = self.output("resolve-selection")?;
        out.literal(",\"selection_namespace\":\"native-text\",\"window_original_range\":")?;
        out.range(window)?;
        out.literal(",\"window_utf8_range\":{\"start\":")?; out.integer(utf8_start)?;
        out.literal(",\"end\":")?; out.integer(utf8_end)?; out.literal("}")?;
        out.literal(",\"original_range\":")?; out.range(selected.original_range)?;
        out.literal(",\"text\":")?; out.quoted(selected.text)?;
        out.literal(",\"original_hex\":")?; out.hex(selected.original_bytes)?;
        out.literal(",\"contains_replacements\":")?; out.boolean(selected.contains_replacements)?;
        out.literal("}\n")?;
        self.finish_output(out, EXIT_OK, &mut canceled)
    }

    /// Resolve the identifier at a page-local decoded UTF-8 caret against the
    /// same complete capture. The token may cross either visible page edge.
    /// Its spelling follows the shared whole-token occurrence policy, including
    /// comments and strings. No declaration or compiler binding is inferred.
    pub fn identifier_at_caret(&mut self, window_start: u64, window_end: u64,
        utf8_caret: u64, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, ReaderSessionError> {
        check(&mut canceled)?;
        let window = range(window_start, window_end)?;
        if window.is_empty() || window_end > self.length() {
            return Err(ReaderSessionError::InvalidRange);
        }
        if window.len().get() > MAX_READER_SELECTION_WINDOW_BYTES as u64 {
            return Err(ReaderSessionError::InvalidLimits);
        }
        let requested_start = window_start.max(window_end.saturating_sub(MAX_READER_WINDOW_BYTES as u64));
        let text = self.decode_selection_window(range(requested_start, window_end)?, &mut canceled)?;
        if text.range() != window { return Err(ReaderSessionError::InvalidRange); }
        let decoded = DecodedUtf8Range::new(DecodedUtf8Offset::new(utf8_caret),
            DecodedUtf8Offset::new(utf8_caret)).map_err(|_| ReaderSessionError::InvalidRange)?;
        let caret = text.text_selection(decoded)?.original_range;
        if !caret.is_empty() || text.source_to_text(caret)? != decoded {
            return Err(ReaderSessionError::InvalidRange);
        }
        drop(text);

        // A valid token has <=1024 decoded UTF-8 bytes and <=2048 original
        // UTF-16 bytes. Extra scalar/CRLF context proves each boundary. Retain
        // only this bounded neighborhood after releasing the displayed page.
        let radius = (2 * MAX_IDENTIFIER_BYTES + 8) as u64;
        let neighborhood = range(caret.start().get().saturating_sub(radius),
            caret.end().get().saturating_add(radius).min(self.length()))?;
        let text = self.decode_selection_window(neighborhood, &mut canceled)?;
        let local_caret = text.source_to_text(caret)?.start().get() as usize;
        let token = identifier_at(text.text(), local_caret)
            .map_err(|_| ReaderSessionError::Reference(ReferenceError::InvalidName))?;
        if (token.start == 0 && neighborhood.start().get() != 0)
            || (token.end == text.text().len() && text.range().end().get() != self.length()) {
            return Err(ReaderSessionError::Reference(ReferenceError::InvalidName));
        }
        let selected = text.text_selection(DecodedUtf8Range::new(
            DecodedUtf8Offset::new(token.start as u64), DecodedUtf8Offset::new(token.end as u64))
            .map_err(|_| ReaderSessionError::InvalidRange)?)?;
        if selected.contains_replacements {
            return Err(ReaderSessionError::Reference(ReferenceError::UnsupportedEncoding));
        }
        check(&mut canceled)?;
        let mut out = self.output("identifier-at-caret")?;
        out.literal(",\"evidence_level\":\"whole-token-text-candidate\",\"window_original_range\":")?;
        out.range(window)?;
        out.literal(",\"window_utf8_caret\":")?; out.integer(utf8_caret)?;
        out.literal(",\"caret_original_offset\":")?; out.integer(caret.start().get())?;
        out.literal(",\"original_range\":")?; out.range(selected.original_range)?;
        out.literal(",\"text\":")?; out.quoted(selected.text)?;
        out.literal(",\"original_hex\":")?; out.hex(selected.original_bytes)?;
        out.literal("}\n")?;
        self.finish_output(out, EXIT_OK, &mut canceled)
    }

    fn decode_selection_window(&mut self, requested: ByteRange, canceled: &mut impl FnMut() -> bool)
        -> Result<ExtentText, ReaderSessionError> {
        let captured = range(requested.start().get().saturating_sub(8),
            requested.end().get().saturating_add(8).min(self.length()))?;
        let [extent_id, decode_id] = self.allocations()?;
        let request = self.capture.request().with_range(captured)?;
        let extent = ObservedExtent::from_bytes(request, ByteLength::new(self.length()),
            &self.capture.bytes()[captured.start().get() as usize..captured.end().get() as usize],
            &self.budget, extent_id).map_err(AppError::from)?;
        let view = BrowserSession::new(self.owner()).open_extent(extent)?;
        Ok(view.decode(requested, self.encoding,
            QueryGeneration::new(self.owner(), 1).map_err(|_| ReaderSessionError::IdentityExhausted)?,
            &self.budget, decode_id, canceled)?)
    }

}
