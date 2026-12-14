#![deny(unsafe_op_in_unsafe_fn)]

//! Pointer-free pair-handle marshaling for retained observed passages. The
//! registry validates both owners/cancel epochs; the host owns range authority
//! and original observation receipts. No live file operation is performed.

use std::ffi::c_char;
use fcb::{ByteOffset, ByteRange};
use fcb_app::host::observed_reader::{ObservedReaderComparisonLimits,
    MAX_OBSERVED_READER_WINDOW_BYTES};
use super::{AccessError, answer, reply};

/// Compare two explicit original-byte intervals in retained observations.
/// The host runs this bounded synchronous operation on a worker. Generation
/// increases per before reader across admitted attempts. Cancel or close of
/// either reader revokes in-flight delivery. Free JSON using fcb_free_string.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_observed_reader_compare_ranges(
    before: u64, before_observation: u64, before_start: u64, before_end: u64,
    after: u64, after_observation: u64, after_start: u64, after_end: u64,
    generation: u64, max_edit_distance: u64, max_work: u64) -> *mut c_char {
    reply(|| answer(before, |readers| {
        let range = |start, end| ByteRange::new(ByteOffset::new(start), ByteOffset::new(end))
            .map_err(|_| AccessError::InvalidArgument);
        let max_edit_distance = usize::try_from(max_edit_distance)
            .map_err(|_| AccessError::InvalidArgument)?;
        readers.compare_ranges(before, before_observation, range(before_start, before_end)?,
            after, after_observation, range(after_start, after_end)?, generation,
            ObservedReaderComparisonLimits { max_source_bytes: MAX_OBSERVED_READER_WINDOW_BYTES,
                max_edit_distance, max_work }, || false)
    }))
}

#[cfg(all(test, unix))]
#[path = "observed_reader_comparison_ffi_tests.rs"]
mod tests;
