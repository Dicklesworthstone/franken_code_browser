#![deny(unsafe_op_in_unsafe_fn)]

//! Explicit catalog input/output framing. Trust, source validation, resource
//! admission and create-only publication remain in the shared safe host engine.

use super::{AccessError, Command, SnapshotLimits, answer, c_char, cstr, pin, reply};
use std::{ffi::c_void, path::Path};

/// Open an empty saved handle using an explicitly selected FCBC and its trusted
/// full-artifact SHA-256. No catalog discovery, inferred pin or fallback scan.
/// # Safety
/// All strings are null or readable NUL-terminated UTF-8 stable until return.
/// Hold both input grants through drain, and archive authority through session
/// and independently retained reader lifetime. Free every owned reply once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_saved_open_with_catalog(handle: u64,
    archive: *const c_char, catalog: *const c_char, trusted_digest: *const c_char) -> *mut c_char {
    unsafe { fcb_saved_open_with_catalog_cancelable(handle, archive, catalog, trusted_digest,
        None, std::ptr::null_mut()) }
}

/// Catalog validation precedes archive opening. A successful response describes
/// trusted metadata and boundary checks, never a fresh whole-body verification.
/// # Safety
/// Strings and grants remain valid until return. poll/context, if supplied, must
/// stay callable, nonblocking, non-reentrant and non-unwinding through drain;
/// poll returns nonzero to cancel. Free every non-null reply with fcb_free_string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_saved_open_with_catalog_cancelable(handle: u64,
    archive: *const c_char, catalog: *const c_char, trusted_digest: *const c_char,
    poll: Option<crate::SearchCancellationCallback>, context: *mut c_void) -> *mut c_char {
    reply(|| answer(handle, |sessions| {
        let archive = unsafe { cstr(archive) }.ok_or(AccessError::InvalidArgument)?;
        let catalog = unsafe { cstr(catalog) }.ok_or(AccessError::InvalidArgument)?;
        let digest = unsafe { cstr(trusted_digest) }.ok_or(AccessError::InvalidArgument)?;
        sessions.open_with_catalog(handle, Path::new(archive), Path::new(catalog), pin(digest)?,
            SnapshotLimits::paged(), || poll.is_some_and(|poll| unsafe { poll(context) != 0 }))
    }))
}

/// Save a new FCBC from the fully validated directory already retained by the
/// session. A session opened only through a catalog cannot mint a new catalog.
/// # Safety
/// destination is null or readable NUL-terminated UTF-8 stable until return.
/// Retain the selected write grant through actual worker completion. Free every
/// owned response, including failure receipts describing publication effects.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_saved_write_catalog(handle: u64, operation: u64,
    destination: *const c_char) -> *mut c_char {
    unsafe { fcb_saved_write_catalog_cancelable(handle, operation, destination,
        None, std::ptr::null_mut()) }
}

/// An effect-bearing terminal receipt survives late cancellation/close. A null
/// or unparseable reply is uncertain; recover this exact operation's receipt
/// instead of replaying a write. There is no overwrite, implicit open or retry.
/// # Safety
/// destination, the write grant and optional poll/context remain valid until
/// return. poll follows the open callback contract above. Release every owned
/// reply exactly once with fcb_free_string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_saved_write_catalog_cancelable(handle: u64, operation: u64,
    destination: *const c_char, poll: Option<crate::SearchCancellationCallback>,
    context: *mut c_void) -> *mut c_char {
    reply(|| answer(handle, |sessions| {
        let destination = unsafe { cstr(destination) }.ok_or(AccessError::InvalidArgument)?;
        sessions.write_catalog(handle, operation, Path::new(destination),
            || poll.is_some_and(|poll| unsafe { poll(context) != 0 }))
    }))
}

/// Replay the latest admitted catalog publication receipt without input/output
/// I/O. Opening and index publication use separate state and operation counters.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_saved_catalog_receipt(handle: u64, operation: u64) -> *mut c_char {
    reply(|| answer(handle, |sessions| sessions.execute(handle,
        Command::CatalogReceipt { operation }, || false)))
}

#[cfg(all(test, unix))]
#[path = "saved_catalog_ffi_tests.rs"]
mod tests;
