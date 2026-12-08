#![deny(unsafe_op_in_unsafe_fn)]

//! Worker-only marshaling for progressive workspace Regex. The shared host
//! service owns discovery, complete captures, matching and retained evidence.

use std::{ffi::c_char, path::Path, sync::OnceLock};
use fcb_app::host::{HostResponse, catalog_session::{CatalogRegexSearchOptions,
    CatalogDiscoveryPolicy, MAX_CATALOG_REGEX_HITS, MAX_CATALOG_REGEX_QUERY_BYTES,
    MAX_CATALOG_REGEX_READ_CALLS, MAX_CATALOG_REGEX_SCAN_BYTES, MAX_CATALOG_REGEX_TRANSITIONS}};
use fcb_app::host::atlas_search::{AtlasSearchPathKind, AtlasSearchScope, MAX_SEARCH_SCOPE_LIST_BYTES};
use super::{cstr, reply, string_out};
use super::catalog_regex_sessions::{AccessError, CatalogRegexSessions, Command};

static SEARCHES: OnceLock<CatalogRegexSessions> = OnceLock::new();
fn answer(handle: u64, work: impl FnOnce(&CatalogRegexSessions) -> Result<HostResponse, AccessError>)
    -> Option<*mut c_char> {
    let result = match SEARCHES.get() { Some(searches) => work(searches), None => Err(AccessError::Unknown) };
    match result { Ok(response) => string_out(response.as_str()), Err(error) => string_out(&error.json(handle)) }
}
fn number(value: u64) -> Result<usize, AccessError> {
    usize::try_from(value).map_err(|_| AccessError::InvalidArgument)
}

/// Reserve an empty cancelable handle without filesystem work.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_catalog_regex_create() -> u64 {
    std::panic::catch_unwind(|| SEARCHES.get_or_init(CatalogRegexSessions::new).create().unwrap_or(0)).unwrap_or(0)
}

/// Fix one pattern, source scope, discovery policy and resource allowance. No
/// source-content reads happen until advance. All scalar inputs precede reads
/// through foreign pointers; a reply is released with fcb_free_string.
/// # Safety
/// With valid scalars, root is null or readable NUL-terminated UTF-8; pattern
/// is readable for exactly pattern_bytes. Optional scope strings are null or
/// readable through NUL within the documented bound plus one byte. All inputs
/// remain immutable through return; no foreign reference survives the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_catalog_regex_open_with_policy(handle: u64, root: *const c_char,
    generation: u64, pattern: *const u8, pattern_bytes: u64, start_after: u64,
    extensions: *const c_char, filenames: *const c_char, path_kind: u64, path: *const c_char,
    max_matches: u64, max_scan_bytes: u64, max_read_calls: u64, max_transitions: u64,
    discovery_policy: u64) -> *mut c_char {
    reply(|| answer(handle, |searches| {
        let policy = match discovery_policy {
            0 => CatalogDiscoveryPolicy::RepositoryRules, 1 => CatalogDiscoveryPolicy::IncludeExcluded,
            _ => return Err(AccessError::InvalidArgument),
        };
        let length = number(pattern_bytes)?;
        if generation == 0 || pattern.is_null() || length == 0 || length > MAX_CATALOG_REGEX_QUERY_BYTES
            || max_matches > MAX_CATALOG_REGEX_HITS as u64
            || !(1..=MAX_CATALOG_REGEX_SCAN_BYTES).contains(&max_scan_bytes)
            || !(1..=MAX_CATALOG_REGEX_READ_CALLS).contains(&max_read_calls)
            || !(1..=MAX_CATALOG_REGEX_TRANSITIONS).contains(&max_transitions)
            || start_after.checked_add(max_matches).and_then(|n| n.checked_add(1)).is_none() {
            return Err(AccessError::InvalidArgument);
        }
        let kind = match path_kind {
            0 => AtlasSearchPathKind::Workspace, 1 => AtlasSearchPathKind::Directory,
            2 => AtlasSearchPathKind::File, 3 => AtlasSearchPathKind::Visible,
            _ => return Err(AccessError::InvalidArgument),
        };
        let pattern = unsafe { std::slice::from_raw_parts(pattern, length) };
        let pattern = std::str::from_utf8(pattern).map_err(|_| AccessError::InvalidArgument)?;
        let scope = unsafe { bounded_scope(extensions, filenames, kind, path) }?;
        let root = unsafe { cstr(root) }.ok_or(AccessError::InvalidArgument)?;
        let options = CatalogRegexSearchOptions { scope, start_after,
            max_matches: number(max_matches)?, max_scan_bytes, max_read_calls, max_transitions };
        match policy {
            CatalogDiscoveryPolicy::RepositoryRules => searches.open(handle, Path::new(root), generation, pattern, options, || false),
            CatalogDiscoveryPolicy::IncludeExcluded => searches.open_with_policy(handle, Path::new(root), generation, pattern, options, policy, || false),
        }
    }))
}

#[unsafe(no_mangle)]
pub extern "C" fn fcb_catalog_regex_info(handle: u64) -> *mut c_char {
    reply(|| answer(handle, |searches| searches.execute(handle, Command::Info, || false)))
}
#[unsafe(no_mangle)]
pub extern "C" fn fcb_catalog_regex_advance(handle: u64, generation: u64,
    after_revision: u64, max_steps: u64) -> *mut c_char {
    reply(|| answer(handle, |searches| searches.execute(handle, Command::Advance {
        generation, after_revision, max_steps: number(max_steps)?,
    }, || false)))
}
#[unsafe(no_mangle)]
pub extern "C" fn fcb_catalog_regex_page(handle: u64, generation: u64,
    revision: u64, start: u64, count: u64) -> *mut c_char {
    reply(|| answer(handle, |searches| searches.execute(handle, Command::Page {
        generation, revision, start: number(start)?, count: number(count)?,
    }, || false)))
}
#[unsafe(no_mangle)]
pub extern "C" fn fcb_catalog_regex_hit(handle: u64, generation: u64,
    revision: u64, position: u64) -> *mut c_char {
    reply(|| answer(handle, |searches| searches.execute(handle, Command::Hit {
        generation, revision, position: number(position)?,
    }, || false)))
}

/// Transfer an admitted complete capture into an empty retained-reader handle.
/// The receipt binds the original selected range to the copied capture; no live
/// pathname is reopened, including after discovery-page eviction or disk edits.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_catalog_regex_open_hit_reader(handle: u64, reader: u64,
    generation: u64, revision: u64, position: u64) -> *mut c_char {
    reply(|| answer(handle, |searches| {
        let readers = super::reader_ffi::registry().ok_or(super::reader_sessions::AccessError::UnknownHandle)?;
        searches.open_hit_reader(handle, readers, reader, generation, revision, number(position)?, || false)
    }))
}
#[unsafe(no_mangle)]
pub extern "C" fn fcb_catalog_regex_stop(handle: u64, generation: u64) -> *mut c_char {
    reply(|| answer(handle, |searches| searches.execute(handle, Command::Stop { generation }, || false)))
}
#[unsafe(no_mangle)]
pub extern "C" fn fcb_catalog_regex_cancel(handle: u64) -> u8 {
    std::panic::catch_unwind(|| u8::from(SEARCHES.get().is_some_and(|searches| searches.cancel(handle).is_ok()))).unwrap_or(0)
}
#[unsafe(no_mangle)]
pub extern "C" fn fcb_catalog_regex_close(handle: u64) -> u8 {
    std::panic::catch_unwind(|| u8::from(SEARCHES.get().is_some_and(|searches| searches.close(handle).is_ok()))).unwrap_or(0)
}

unsafe fn bounded_scope(extensions: *const c_char, filenames: *const c_char,
    kind: AtlasSearchPathKind, path: *const c_char) -> Result<AtlasSearchScope, AccessError> {
    let extensions = unsafe { bounded_optional(extensions, MAX_SEARCH_SCOPE_LIST_BYTES) }?;
    let filenames = unsafe { bounded_optional(filenames, MAX_SEARCH_SCOPE_LIST_BYTES) }?;
    if path.is_null() && kind != AtlasSearchPathKind::Workspace { return Err(AccessError::InvalidArgument); }
    let scope = AtlasSearchScope::from_csv(extensions, filenames)?.with_case_sensitive(true);
    unsafe { crate::search_path_ffi::with_path(scope, kind, path,
        AccessError::InvalidArgument, AccessError::InvalidArgument) }
}
unsafe fn bounded_optional<'a>(pointer: *const c_char, limit: usize) -> Result<Option<&'a str>, AccessError> {
    if pointer.is_null() { return Ok(None); }
    for length in 0..=limit {
        if unsafe { *pointer.add(length) } == 0 {
            let bytes = unsafe { std::slice::from_raw_parts(pointer.cast::<u8>(), length) };
            return std::str::from_utf8(bytes).map(Some).map_err(|_| AccessError::InvalidArgument);
        }
    }
    Err(AccessError::InvalidArgument)
}

#[cfg(all(test, unix))]
#[path = "catalog_regex_ffi_tests.rs"]
mod tests;
