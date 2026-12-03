#![deny(unsafe_op_in_unsafe_fn)]

//! Borrowed byte framing only. Raw search, scope, indexes, exact witnesses and
//! reader ownership use the same production saved-session host as text search.

use super::{AccessError, Command, answer, c_char, number, reply, search_scope};
use fcb_app::host::saved_repository::MAX_SAVED_NEEDLE_BYTES;

/// Search exact original bytes across the saved archive, including NUL and
/// malformed text. No decoder, normalization or case conversion is requested.
/// Count, window and query generation semantics match the scoped entry point.
/// # Safety
/// needle must be readable for needle_bytes until return when the length is
/// admitted (1..=MAX_SAVED_NEEDLE_BYTES). No pointer is retained. Release every
/// non-null response exactly once with fcb_free_string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_saved_search_raw_page(handle: u64, generation: u64,
    needle: *const u8, needle_bytes: u64, count_all_matches: u64,
    max_matches: u64, skip_matches: u64) -> *mut c_char {
    unsafe { fcb_saved_search_raw_scoped_page(handle, generation, needle, needle_bytes,
        count_all_matches, max_matches, skip_matches, 0, std::ptr::null(), 0) }
}

/// Exact bytes within an explicitly selected saved scope. Uses the existing
/// literal query generation/results/clear/open-hit namespace. The accepted
/// report owns its needle and raw scope independently of foreign input buffers.
/// # Safety
/// needle must be readable for needle_bytes until return when admitted. For
/// scope kinds 1/2, path must be readable for path_bytes until return. Kind 0
/// requires a null path and zero bytes. Release every non-null response exactly
/// once with fcb_free_string. Cancellation uses fcb_saved_cancel on this owner.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_saved_search_raw_scoped_page(handle: u64, generation: u64,
    needle: *const u8, needle_bytes: u64, count_all_matches: u64,
    max_matches: u64, skip_matches: u64, scope_kind: u64,
    path: *const u8, path_bytes: u64) -> *mut c_char {
    reply(|| answer(handle, |sessions| {
        let length = number(needle_bytes)?;
        if needle.is_null() || length == 0 || length > MAX_SAVED_NEEDLE_BYTES
            || count_all_matches > 1 {
            return Err(AccessError::InvalidArgument);
        }
        let scope = unsafe { search_scope(scope_kind, path, path_bytes) }?;
        let needle = unsafe { std::slice::from_raw_parts(needle, length) };
        sessions.execute(handle, Command::SearchRawScopedPage { scope, generation, needle,
            limit: number(max_matches)?, count_all_matches: count_all_matches == 1, skip_matches }, || false)
    }))
}

#[cfg(all(test, unix))]
#[path = "saved_raw_search_ffi_tests.rs"]
mod tests;
