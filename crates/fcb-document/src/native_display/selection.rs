#![forbid(unsafe_code)]

//! Borrowed selections in an accepted upstream display run. These coordinates
//! never address the logical document flow or claim glyph-exact Markdown spans.

use std::ops::Range;
use fcb_core::ByteRange;
use franken_markdown::{DisplayItem, text::OwnedTextRun};
use super::{NativeDocumentDisplay, NativeDisplayError, check, MAX_DISPLAY_RUN_GLYPHS};

/// An explicitly enclosing original block, not the source of individual glyphs.
#[derive(Clone, Copy, Debug)]
pub struct NativeDisplayEnclosingMarkdown<'display> {
    pub original_range: ByteRange,
    pub original_bytes: &'display [u8],
    pub decoded_text: &'display str,
}

/// A cheap range description borrowing the exact text used to shape one run.
/// Display item order is drawing order, so this adapter does not join runs or
/// invent paragraph separators. A generated marker is ordinary rendered text;
/// its optional source association remains only an enclosing block.
#[derive(Clone, Debug)]
pub struct NativeDisplayTextSelection<'display> {
    pub item_index: usize,
    pub text_range: Range<usize>,
    pub utf16_range: Range<usize>,
    pub rendered_text: &'display str,
    pub enclosing_markdown: Option<NativeDisplayEnclosingMarkdown<'display>>,
}

impl NativeDocumentDisplay {
    /// Select complete upstream clusters in one retained shaped run. The host
    /// validates capture/document identity before delivery; the expected width
    /// additionally refuses geometry from a different accepted display. No text
    /// is copied, decoded, shaped or reparsed by this operation.
    pub fn text_selection(&self, width_points: u32, item_index: usize, range: Range<usize>,
        mut canceled: impl FnMut() -> bool) -> Result<NativeDisplayTextSelection<'_>, NativeDisplayError> {
        check(&mut canceled)?;
        if width_points != self.width_points { return Err(NativeDisplayError::StaleGeneration); }
        if range.start >= range.end { return Err(NativeDisplayError::InvalidRange); }
        let Some(DisplayItem::Text(text)) = self.display.items().get(item_index) else {
            return Err(NativeDisplayError::InvalidRange);
        };
        let run = text.font_run.as_ref().ok_or(NativeDisplayError::InvalidOutput)?;
        let start = cluster_boundary(run, range.start).ok_or(NativeDisplayError::InvalidRange)?;
        let end = cluster_boundary(run, range.end).ok_or(NativeDisplayError::InvalidRange)?;
        let rendered_text = run.logical_text.get(range.clone()).ok_or(NativeDisplayError::InvalidRange)?;
        let enclosing_markdown = match self.original_range(item_index)? {
            Some(original_range) => {
                let (first, last) = original_range.as_usize_bounds().map_err(|_| NativeDisplayError::InvalidOutput)?;
                let original_bytes = self.capture.bytes().get(first..last).ok_or(NativeDisplayError::InvalidOutput)?;
                let source = self.source_encoding.text(self.capture.bytes()).map_err(|_| NativeDisplayError::InvalidOutput)?;
                let span = text.source_span;
                let decoded_text = source.get(span.start..span.end).ok_or(NativeDisplayError::InvalidOutput)?;
                Some(NativeDisplayEnclosingMarkdown { original_range, original_bytes, decoded_text })
            }
            None => None,
        };
        check(&mut canceled)?;
        Ok(NativeDisplayTextSelection { item_index, text_range: range,
            utf16_range: start..end, rendered_text, enclosing_markdown })
    }
}

fn cluster_boundary(run: &OwnedTextRun, offset: usize) -> Option<usize> {
    if offset == run.logical_text.len() { return run.clusters.last().map(|cluster| cluster.utf16_range.end); }
    run.clusters.binary_search_by_key(&offset, |cluster| cluster.byte_range.start)
        .ok().map(|index| run.clusters[index].utf16_range.start)
}

/// Validate the public upstream run before publishing its selection geometry.
/// This is a wire-contract check, not a new grapheme, shaping or caret engine.
/// FCB's currently admitted runs are LTR; every range and advance must cover the
/// exact same immutable text/glyph arrays that native drawing receives.
pub(super) fn validate_clusters(run: &OwnedTextRun, canceled: &mut impl FnMut() -> bool)
    -> Result<(), NativeDisplayError> {
    if run.clusters.len() > MAX_DISPLAY_RUN_GLYPHS || !run.total_advance.is_finite()
        || !(0.0..=8192.0).contains(&run.total_advance) {
        return Err(NativeDisplayError::InvalidOutput);
    }
    let mut byte = 0; let mut utf16 = 0; let mut glyph = 0; let mut x = 0.0_f32;
    for (index, cluster) in run.clusters.iter().enumerate() {
        if index.is_multiple_of(256) { check(canceled)?; }
        let text = run.logical_text.get(cluster.byte_range.clone()).ok_or(NativeDisplayError::InvalidOutput)?;
        let glyphs = run.glyphs.get(cluster.glyph_range.clone()).ok_or(NativeDisplayError::InvalidOutput)?;
        if cluster.cluster_index != index || text.is_empty() || glyphs.is_empty()
            || cluster.byte_range.start != byte || cluster.utf16_range.start != utf16
            || cluster.glyph_range.start != glyph || !cluster.x_start.is_finite() || !cluster.x_end.is_finite()
            || cluster.x_start < 0.0 || cluster.x_end < cluster.x_start || cluster.x_end > 8192.0
            || (cluster.x_start - x).abs() > 0.01 {
            return Err(NativeDisplayError::InvalidOutput);
        }
        utf16 += text.encode_utf16().count();
        if cluster.utf16_range.end != utf16 { return Err(NativeDisplayError::InvalidOutput); }
        for value in glyphs {
            if value.cluster_index != index || value.font_id != cluster.font_id || !value.x_advance.is_finite() {
                return Err(NativeDisplayError::InvalidOutput);
            }
            x += value.x_advance;
        }
        if !x.is_finite() || (cluster.x_end - x).abs() > 0.01 { return Err(NativeDisplayError::InvalidOutput); }
        byte = cluster.byte_range.end; glyph = cluster.glyph_range.end;
    }
    if byte != run.logical_text.len() || glyph != run.glyphs.len() || (run.total_advance - x).abs() > 0.01 {
        return Err(NativeDisplayError::InvalidOutput);
    }
    check(canceled)
}
