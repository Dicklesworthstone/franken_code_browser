#![deny(unsafe_op_in_unsafe_fn)]

//! Foreign admission for the shared first-party project regex search. The host
//! owns compilation, scope, capture, budgets, result windows and hit authority.

use std::ffi::c_char;
use fcb::search::regex::MAX_REGEX_PATTERN_BYTES;
use super::{answer, number, parse_path_scope, reply, AccessError, AtlasSearchOptions, Command};

/// Admit case-sensitive regex search over a frozen atlas scope, without source
/// I/O. Counts continue beyond max_matches (0..4096, including count-only).
/// max_transitions is one aggregate budget across all complete source captures.
/// Use ordinary search_step/page/live_window/open_reader after admission.
///
/// # Safety
/// pattern is null or readable until NUL or 1025 bytes, whichever is first.
/// Scope pointers obey fcb_atlas_search_begin_matching's bounded list/native-
/// path contract and remain readable until return. No foreign borrow survives.
/// flags must be zero. Free each non-null response once with fcb_free_string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_atlas_search_begin_regex(
    handle: u64, generation: u64, pattern: *const c_char,
    extensions: *const c_char, filenames: *const c_char,
    path_kind: u64, path: *const c_char, max_matches: u64, max_files: u64,
    max_file_bytes: u64, max_source_bytes: u64, max_transitions: u64, flags: u64,
) -> *mut c_char {
    reply(|| answer(handle, |atlases| {
        if flags != 0 { return Err(AccessError::InvalidArgument); }
        let pattern = unsafe { bounded_pattern(pattern) }?;
        let scope = unsafe { parse_path_scope(extensions, filenames, path_kind, path) }?
            .with_case_sensitive(true);
        let options = AtlasSearchOptions {
            max_matches: number(max_matches)?, max_files: number(max_files)?,
            max_file_bytes: number(max_file_bytes)?, max_source_bytes: number(max_source_bytes)?,
        };
        atlases.execute(handle, Command::SearchBeginRegex {
            generation, pattern, scope: &scope, options, max_transitions,
        }, || false)
    }))
}

// Leave empty and unsupported syntax to the shared parser, preserving its
// specific REGEX_* error. Never read past the published pattern bound.
pub(super) unsafe fn bounded_pattern<'a>(pointer: *const c_char) -> Result<&'a str, AccessError> {
    if pointer.is_null() { return Err(AccessError::InvalidArgument); }
    for length in 0..=MAX_REGEX_PATTERN_BYTES {
        if unsafe { *pointer.add(length) } == 0 {
            let bytes = unsafe { std::slice::from_raw_parts(pointer.cast::<u8>(), length) };
            return std::str::from_utf8(bytes).map_err(|_| AccessError::InvalidArgument);
        }
    }
    Err(AccessError::InvalidArgument)
}

#[cfg(all(test, unix))]
#[path = "atlas_regex_ffi_tests.rs"]
mod tests;
