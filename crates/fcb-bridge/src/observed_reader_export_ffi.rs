#![deny(unsafe_op_in_unsafe_fn)]

//! Marshaling only for a fresh, bounded streamed source export. The host owns
//! range admission, positioned source I/O and create-only destination effects.

use std::{ffi::{c_char, c_void}, path::Path};
use super::{answer, bounded_text, MAX_PATH_BYTES};
use crate::{reply, SearchCancellationCallback};

/// Export a fresh original-byte range from the already opened file object.
/// The range may span many windows; no old retained observation is its authority.
/// Always deliver an entered writer's terminal receipt, even after cancel/close.
/// A null response is uncertain delivery and never authorizes automatic replay.
///
/// # Safety
/// destination is null or readable NUL-terminated UTF-8, stable through return.
/// At most 16384 bytes plus its terminator are inspected. The native host keeps
/// source and destination grants alive until this synchronous worker call ends.
/// Optional poll/context remain valid on this thread through return. Poll must
/// be fast, nonblocking and never unwind, mutate inputs or reenter source work.
/// The cancel/close control entrypoints may revoke the operation cooperatively;
/// an in-progress filesystem syscall itself cannot be interrupted. Free every
/// non-null result once with fcb_free_string, including error/canceled receipts.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_observed_reader_export_range_cancelable(handle: u64,
    start: u64, end: u64, destination: *const c_char,
    poll: Option<SearchCancellationCallback>, context: *mut c_void) -> *mut c_char {
    reply(|| answer(handle, |readers| {
        let destination = unsafe { bounded_text(destination, MAX_PATH_BYTES) }?;
        readers.export_range(handle, start, end, Path::new(destination),
            || poll.is_some_and(|poll| unsafe { poll(context) != 0 }))
    }))
}

#[cfg(all(test, unix))]
#[path = "observed_reader_export_ffi_tests.rs"]
mod tests;
