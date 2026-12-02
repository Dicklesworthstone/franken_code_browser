#![deny(unsafe_op_in_unsafe_fn)]

//! Pointer-free pair-handle marshaling. The registry owns source lifetime and
//! cancellation; the supported reader host and existing analysis engine own
//! all comparison policy. No implicit filesystem or Git operation is present.

use std::ffi::c_char;
use fcb_app::host::{MAX_HOST_TEXT_BYTES, reader::ReaderComparisonLimits};
use fcb::{ByteOffset, ByteRange, analysis::comparison::MAX_DIFF_RANGE_BYTES};
use super::{AccessError, answer, number, reply};

/// Compare two different retained reader handles, in caller-selected before
/// and after roles. Generation increases per before handle across attempts.
/// The host invokes this synchronous bounded operation on a worker. Returned
/// JSON is released exactly once using this library's fcb_free_string.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_reader_compare(before: u64, after: u64, generation: u64,
    max_edit_distance: u64, max_work: u64) -> *mut c_char {
    reply(|| answer(before, |readers| readers.compare(before, after, generation,
        ReaderComparisonLimits { max_source_bytes: MAX_HOST_TEXT_BYTES,
            max_edit_distance: number(max_edit_distance)?, max_work }, || false)))
}

/// Compare explicit original-byte intervals in retained readers, at most 1 MiB
/// per side. The input intervals and full source identities are returned; exact
/// completion never claims coverage outside the selected ranges.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_reader_compare_ranges(before: u64, after: u64, generation: u64,
    before_start: u64, before_end: u64, after_start: u64, after_end: u64,
    max_edit_distance: u64, max_work: u64) -> *mut c_char {
    reply(|| answer(before, |readers| {
        let range = |start, end| ByteRange::new(ByteOffset::new(start), ByteOffset::new(end))
            .map_err(|_| AccessError::InvalidArgument);
        readers.compare_ranges(before, after, generation, range(before_start, before_end)?,
            range(after_start, after_end)?, ReaderComparisonLimits {
                max_source_bytes: MAX_DIFF_RANGE_BYTES,
                max_edit_distance: number(max_edit_distance)?, max_work }, || false)
    }))
}

#[cfg(all(test, unix))]
#[path = "reader_comparison_ffi_tests.rs"]
mod tests;
