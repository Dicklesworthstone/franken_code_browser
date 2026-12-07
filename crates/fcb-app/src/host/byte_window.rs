#![forbid(unsafe_code)]

//! Exact byte presentation alongside the independently decoded text window.
//! Borrow only requested original bytes from the already admitted observation;
//! decoding context, BOM stripping and scalar rounding never change this range.

use fcb::{ByteLength, ByteOffset, ByteRange};
use fcb::search::ObservedExtent;
use crate::{AppError, output::Output};

const MAX_BYTE_WINDOW_BYTES: u64 = 256 * 1024;

struct ByteWindow<'a> {
    range: ByteRange,
    bytes: &'a [u8],
    next_offset: Option<ByteOffset>,
}
impl<'a> ByteWindow<'a> {
    fn new(requested: ByteRange, available: ByteRange, bytes: &'a [u8],
        source_length: ByteLength) -> Result<Self, AppError> {
        if requested.len().get() > MAX_BYTE_WINDOW_BYTES
            || requested.end().get() > source_length.get()
            || available.end().get() > source_length.get()
            || available.len().get() != bytes.len() as u64 {
            return Err(AppError::InvalidRange);
        }
        // A short observation can supply only the overlapping requested bytes.
        // A disjoint observation cannot manufacture a visible byte window.
        let start = requested.start().get().max(available.start().get());
        let end = requested.end().get().min(available.end().get());
        let range = ByteRange::new(ByteOffset::new(start), ByteOffset::new(end))
            .map_err(|_| AppError::InvalidRange)?;
        // Subtract absolute offsets BEFORE narrowing: observed files may be
        // larger than usize even though each retained extent is tightly bounded.
        let local_start = usize::try_from(start.checked_sub(available.start().get())
            .ok_or(AppError::InvalidRange)?).map_err(|_| AppError::InvalidRange)?;
        let local_end = usize::try_from(end.checked_sub(available.start().get())
            .ok_or(AppError::InvalidRange)?).map_err(|_| AppError::InvalidRange)?;
        let bytes = bytes.get(local_start..local_end).ok_or(AppError::InvalidRange)?;
        let next_offset = (!range.is_empty() && end < source_length.get()).then_some(range.end());
        Ok(Self { range, bytes, next_offset })
    }
}

/// Both reader routes keep their existing text fields and observation identity.
/// Hex output writes directly into the already reserved response buffer; this
/// adds no source read, decoder, retained allocation or source ownership.
pub(super) fn encode(out: &mut Output, requested: ByteRange, extent: &ObservedExtent)
    -> Result<(), AppError> {
    let window = ByteWindow::new(requested, extent.range(), extent.bytes(), extent.observed_length())?;
    out.literal(",\"byte_window\":{\"original_range\":")?; out.range(window.range)?;
    out.literal(",\"original_hex\":")?; out.hex(window.bytes)?;
    out.literal(",\"next_offset\":")?;
    if let Some(next) = window.next_offset { out.integer(next.get())?; } else { out.literal("null")?; }
    out.literal("}")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(start: u64, end: u64) -> ByteRange {
        ByteRange::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap()
    }

    #[test]
    fn short_observations_expose_only_the_retained_part_of_the_requested_window() {
        let bytes = b"context\x00\xff!";
        let window = ByteWindow::new(range(107, 120), range(100, 110), bytes, ByteLength::new(200)).unwrap();
        assert_eq!(window.range, range(107, 110));
        assert_eq!(window.bytes, b"\x00\xff!");
        assert_eq!(window.next_offset, Some(ByteOffset::new(110)));
        assert!(ByteWindow::new(range(111, 115), range(100, 110), bytes, ByteLength::new(200)).is_err());
        assert!(ByteWindow::new(range(90, 99), range(100, 110), bytes, ByteLength::new(200)).is_err());
    }

    #[test]
    fn empty_windows_never_offer_a_nonadvancing_continuation() {
        for (requested, available, bytes, length) in [
            (range(0, 0), range(0, 0), b"".as_slice(), 0),
            (range(4, 4), range(0, 4), b"data".as_slice(), 4),
            (range(4, 8), range(0, 4), b"data".as_slice(), 8),
        ] {
            let window = ByteWindow::new(requested, available, bytes, ByteLength::new(length)).unwrap();
            assert!(window.range.is_empty());
            assert!(window.bytes.is_empty());
            assert_eq!(window.next_offset, None);
        }
    }

    #[test]
    fn absolute_offsets_are_narrowed_only_after_extent_local_subtraction() {
        let base = (1u64 << 53) + 7;
        let window = ByteWindow::new(range(base + 1, base + 4), range(base, base + 5),
            b"\x00\xffABC", ByteLength::new(base + 5)).unwrap();
        assert_eq!(window.range, range(base + 1, base + 4));
        assert_eq!(window.bytes, b"\xffAB");
        assert_eq!(window.next_offset, Some(ByteOffset::new(base + 4)));
    }

    #[test]
    fn inconsistent_extents_and_oversized_requests_are_refused_before_encoding() {
        for (requested, available, length) in [
            (range(0, 4), range(0, 3), 4),
            (range(0, 5), range(0, 4), 4),
            (range(0, 3), range(0, 4), 3),
            (range(0, MAX_BYTE_WINDOW_BYTES + 1), range(0, 4), MAX_BYTE_WINDOW_BYTES + 1),
        ] {
            assert!(ByteWindow::new(requested, available, b"data", ByteLength::new(length)).is_err());
        }
        assert_eq!(MAX_BYTE_WINDOW_BYTES, super::super::reader::MAX_READER_WINDOW_BYTES as u64);
        assert_eq!(MAX_BYTE_WINDOW_BYTES, super::super::observed_reader::MAX_OBSERVED_READER_WINDOW_BYTES as u64);
    }
}
