#![deny(unsafe_op_in_unsafe_fn)]

//! Thin marshaling for an explicitly prepared reusable capture index. Existing
//! search step/paging/overlay/focus/reader entrypoints consume progressive output.
use std::ffi::c_char;
use fcb_app::host::atlas_search::{AtlasIndexOptions, MAX_ATLAS_SEARCH_NEEDLE_BYTES};
use crate::atlas_sessions::IndexCommand;
use super::{answer, cstr, number, parse_case_sensitive, parse_path_scope, reply, AccessError};

/// Capture and index the frozen catalog to completion on a host worker.
/// Uses the same one-file pipeline as index_begin/index_step, without yielding.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_atlas_index_prepare(handle: u64, generation: u64, max_files: u64,
    max_file_bytes: u64, max_source_bytes: u64, max_index_grams: u64) -> *mut c_char {
    prepare(handle, generation, max_files, max_file_bytes, max_source_bytes, max_index_grams, false)
}
/// Admit a replacement index without source I/O. Use index_step, not search_step,
/// to capture/build one member. The previous accepted index remains queryable.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_atlas_index_begin(handle: u64, generation: u64, max_files: u64,
    max_file_bytes: u64, max_source_bytes: u64, max_index_grams: u64) -> *mut c_char {
    prepare(handle, generation, max_files, max_file_bytes, max_source_bytes, max_index_grams, true)
}

/// Capture only the frozen path/file-type intersection, before source and file
/// quotas. The query scope may later change without replacing these captures.
/// # Safety
/// Non-null strings must be readable NUL-terminated UTF-8 through this call.
/// Scope limits and path encoding match fcb_atlas_search_path_scoped. Returned
/// strings must be freed once with fcb_free_string. Host-worker use only.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_atlas_index_prepare_scoped(handle: u64, generation: u64,
    max_files: u64, max_file_bytes: u64, max_source_bytes: u64, max_index_grams: u64,
    extensions: *const c_char, filenames: *const c_char, path_kind: u64,
    path: *const c_char) -> *mut c_char {
    unsafe { prepare_scoped(handle, generation, max_files, max_file_bytes,
        max_source_bytes, max_index_grams, extensions, filenames, path_kind, path, false) }
}

/// Freeze scoped capture membership without reading source. The supplied
/// strings are owned after admission; continue with the ordinary index_step.
/// # Safety
/// Same pointer, scope and returned-string contract as index_prepare_scoped.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_atlas_index_begin_scoped(handle: u64, generation: u64,
    max_files: u64, max_file_bytes: u64, max_source_bytes: u64, max_index_grams: u64,
    extensions: *const c_char, filenames: *const c_char, path_kind: u64,
    path: *const c_char) -> *mut c_char {
    unsafe { prepare_scoped(handle, generation, max_files, max_file_bytes,
        max_source_bytes, max_index_grams, extensions, filenames, path_kind, path, true) }
}

unsafe fn prepare_scoped(handle: u64, generation: u64, max_files: u64, max_file_bytes: u64,
    max_source_bytes: u64, max_index_grams: u64, extensions: *const c_char,
    filenames: *const c_char, path_kind: u64, path: *const c_char, progressive: bool) -> *mut c_char {
    reply(|| answer(handle, |atlases| {
        let scope = unsafe { parse_path_scope(extensions, filenames, path_kind, path) }?;
        let options = AtlasIndexOptions { max_files: number(max_files)?, max_file_bytes: number(max_file_bytes)?,
            max_source_bytes: number(max_source_bytes)?, max_index_grams: number(max_index_grams)? };
        let command = if progressive { IndexCommand::PrepareBeginScoped { generation, scope: &scope, options } }
            else { IndexCommand::PrepareScoped { generation, scope: &scope, options } };
        atlases.execute_index(handle, command, || false)
    }))
}

fn prepare(handle: u64, generation: u64, max_files: u64, max_file_bytes: u64,
    max_source_bytes: u64, max_index_grams: u64, progressive: bool) -> *mut c_char {
    reply(|| answer(handle, |atlases| {
        let options = AtlasIndexOptions { max_files: number(max_files)?, max_file_bytes: number(max_file_bytes)?,
            max_source_bytes: number(max_source_bytes)?, max_index_grams: number(max_index_grams)? };
        let command = if progressive { IndexCommand::PrepareBegin { generation, options } }
            else { IndexCommand::Prepare { generation, options } };
        atlases.execute_index(handle, command, || false)
    }))
}
/// One bounded member per worker call. Terminal retries are read-only. Check
/// index_build_in_progress separately from capture_complete and gram coverage.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_atlas_index_step(handle: u64, generation: u64) -> *mut c_char {
    reply(|| answer(handle, |atlases| atlases.execute_index(handle, IndexCommand::PrepareStep { generation }, || false)))
}
/// Reconcile a known build without advancing it or rereading any source. Epoch
/// cancellation first retires obsolete provisional work on this worker.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_atlas_index_progress(handle: u64, generation: u64) -> *mut c_char {
    reply(|| answer(handle, |atlases| atlases.execute_index(handle, IndexCommand::PrepareProgress { generation }, || false)))
}
#[unsafe(no_mangle)]
pub extern "C" fn fcb_atlas_index_info(handle: u64) -> *mut c_char {
    reply(|| answer(handle, |atlases| atlases.execute_index(handle, IndexCommand::Info, || false)))
}
/// Finish an indexed literal query on this host worker.
/// # Safety
/// needle is null or readable NUL-terminated UTF-8 stable until return. Every
/// non-null response must be freed once with this library's fcb_free_string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_atlas_search_indexed(handle: u64, generation: u64, index_generation: u64,
    needle: *const c_char, max_matches: u64, max_scan_bytes: u64) -> *mut c_char {
    unsafe { submit(handle, generation, index_generation, needle, std::ptr::null(), std::ptr::null(),
        max_matches, max_scan_bytes, false) }
}
/// Admit without verifying source. Continue with fcb_atlas_search_step on a
/// worker; each call visits at most one captured file. All normal search result
/// operations work between steps. The foreign query string is copied at begin.
/// # Safety
/// Same pointer and returned-string ownership contract as fcb_atlas_search_indexed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_atlas_search_indexed_begin(handle: u64, generation: u64, index_generation: u64,
    needle: *const c_char, max_matches: u64, max_scan_bytes: u64) -> *mut c_char {
    unsafe { submit(handle, generation, index_generation, needle, std::ptr::null(), std::ptr::null(),
        max_matches, max_scan_bytes, true) }
}

/// Finish an indexed literal query using a frozen native-path file-type scope.
/// Filtering precedes gram candidates, exact verification and occurrence limits.
/// # Safety
/// Pointer/list limits and ownership match fcb_atlas_search_scoped. Null/null
/// lists mean all; present empty lists select no files. Worker only.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_atlas_search_indexed_scoped(handle: u64, generation: u64, index_generation: u64,
    needle: *const c_char, extensions: *const c_char, filenames: *const c_char,
    max_matches: u64, max_scan_bytes: u64) -> *mut c_char {
    unsafe { submit(handle, generation, index_generation, needle, extensions, filenames,
        max_matches, max_scan_bytes, false) }
}

/// Admit a scoped indexed query without verifying source. Resume through the
/// ordinary search step. Captures/index identity stay pinned across all steps.
/// # Safety
/// Same pointer/list and returned-string contract as fcb_atlas_search_indexed_scoped.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_atlas_search_indexed_begin_scoped(handle: u64, generation: u64, index_generation: u64,
    needle: *const c_char, extensions: *const c_char, filenames: *const c_char,
    max_matches: u64, max_scan_bytes: u64) -> *mut c_char {
    unsafe { submit(handle, generation, index_generation, needle, extensions, filenames,
        max_matches, max_scan_bytes, true) }
}

/// Query retained captures within the exact path and file-type intersection.
/// The existing index is reused; excluded files spend no verification or match
/// quota. Selected catalog members absent from the index still remain partial.
/// # Safety
/// Same pointer/list/path limits and ownership as fcb_atlas_search_path_scoped.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_atlas_search_indexed_path_scoped(handle: u64, generation: u64, index_generation: u64,
    needle: *const c_char, extensions: *const c_char, filenames: *const c_char,
    path_kind: u64, path: *const c_char, max_matches: u64, max_scan_bytes: u64) -> *mut c_char {
    unsafe { submit_with_path(handle, generation, index_generation, needle, extensions, filenames,
        path_kind, path, max_matches, max_scan_bytes, false) }
}

/// Admit the same retained path/type query; resume with the existing search_step.
/// Input strings are copied at admission and need not remain alive afterward.
/// # Safety
/// Same pointer/list/path and returned-string contract as indexed_path_scoped.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_atlas_search_indexed_begin_path_scoped(handle: u64, generation: u64, index_generation: u64,
    needle: *const c_char, extensions: *const c_char, filenames: *const c_char,
    path_kind: u64, path: *const c_char, max_matches: u64, max_scan_bytes: u64) -> *mut c_char {
    unsafe { submit_with_path(handle, generation, index_generation, needle, extensions, filenames,
        path_kind, path, max_matches, max_scan_bytes, true) }
}

/// Admit a retained-index literal query with frozen case and path/type scope.
/// case_sensitive is 1 for exact spelling or 0 for Unicode lowercase matching.
/// The source index is reused, while incompatible gram negatives are bypassed
/// by the shared verifier. No source path is reopened by this query.
/// # Safety
/// Same pointer/list/path and returned-string contract as indexed_path_scoped.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_atlas_search_indexed_begin_matching(handle: u64, generation: u64, index_generation: u64,
    needle: *const c_char, extensions: *const c_char, filenames: *const c_char,
    path_kind: u64, path: *const c_char, case_sensitive: u64,
    max_matches: u64, max_scan_bytes: u64) -> *mut c_char {
    unsafe { submit_matching(handle, generation, index_generation, needle, extensions, filenames,
        path_kind, path, case_sensitive, max_matches, max_scan_bytes, true, false) }
}
/// Count every verified occurrence while retaining only the first max_matches
/// rows (0..4096, including count-only requests). The independent scan budget
/// still bounds verification. Read match_count_complete separately from
/// truncated: a complete count can have fewer retained rows than matches_seen.
/// # Safety
/// Same pointer/list/path and returned-string contract as indexed_begin_matching.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_atlas_search_indexed_begin_counted_matching(handle: u64, generation: u64,
    index_generation: u64, needle: *const c_char, extensions: *const c_char, filenames: *const c_char,
    path_kind: u64, path: *const c_char, case_sensitive: u64,
    max_matches: u64, max_scan_bytes: u64) -> *mut c_char {
    unsafe { submit_matching(handle, generation, index_generation, needle, extensions, filenames,
        path_kind, path, case_sensitive, max_matches, max_scan_bytes, true, true) }
}

/// Synchronous worker form of indexed_begin_counted_matching. Existing indexed
/// entrypoints retain their early-stop behavior and nonzero row limit.
/// # Safety
/// Same pointer/list/path and returned-string contract as indexed_begin_matching.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_atlas_search_indexed_counted_matching(handle: u64, generation: u64,
    index_generation: u64, needle: *const c_char, extensions: *const c_char, filenames: *const c_char,
    path_kind: u64, path: *const c_char, case_sensitive: u64,
    max_matches: u64, max_scan_bytes: u64) -> *mut c_char {
    unsafe { submit_matching(handle, generation, index_generation, needle, extensions, filenames,
        path_kind, path, case_sensitive, max_matches, max_scan_bytes, false, true) }
}

unsafe fn submit(handle: u64, generation: u64, index_generation: u64, needle: *const c_char,
    extensions: *const c_char, filenames: *const c_char,
    max_matches: u64, max_scan_bytes: u64, progressive: bool) -> *mut c_char {
    unsafe { submit_with_path(handle, generation, index_generation, needle, extensions, filenames,
        0, std::ptr::null(), max_matches, max_scan_bytes, progressive) }
}
unsafe fn submit_with_path(handle: u64, generation: u64, index_generation: u64, needle: *const c_char,
    extensions: *const c_char, filenames: *const c_char, path_kind: u64, path: *const c_char,
    max_matches: u64, max_scan_bytes: u64, progressive: bool) -> *mut c_char {
    unsafe { submit_matching(handle, generation, index_generation, needle, extensions, filenames,
        path_kind, path, 1, max_matches, max_scan_bytes, progressive, false) }
}
unsafe fn submit_matching(handle: u64, generation: u64, index_generation: u64, needle: *const c_char,
    extensions: *const c_char, filenames: *const c_char, path_kind: u64, path: *const c_char,
    case_sensitive: u64, max_matches: u64, max_scan_bytes: u64, progressive: bool,
    count_all_matches: bool) -> *mut c_char {
    reply(|| answer(handle, |atlases| {
        let case_sensitive = parse_case_sensitive(case_sensitive)?;
        let needle = unsafe { cstr(needle) }.ok_or(AccessError::InvalidArgument)?;
        if needle.is_empty() || needle.len() > MAX_ATLAS_SEARCH_NEEDLE_BYTES { return Err(AccessError::InvalidArgument); }
        let scope = unsafe { parse_path_scope(extensions, filenames, path_kind, path) }?
            .with_case_sensitive(case_sensitive);
        let max_matches = number(max_matches)?;
        let command = match (count_all_matches, scope.is_all() && case_sensitive, progressive) {
            (true, _, true) => IndexCommand::BeginCounted { generation, index_generation, needle, scope: &scope, max_matches, max_scan_bytes },
            (true, _, false) => IndexCommand::QueryCountedScoped { generation, index_generation, needle, scope: &scope, max_matches, max_scan_bytes },
            (false, true, true) => IndexCommand::Begin { generation, index_generation, needle, max_matches, max_scan_bytes },
            (false, true, false) => IndexCommand::Query { generation, index_generation, needle, max_matches, max_scan_bytes },
            (false, false, true) => IndexCommand::BeginScoped { generation, index_generation, needle, scope: &scope, max_matches, max_scan_bytes },
            (false, false, false) => IndexCommand::QueryScoped { generation, index_generation, needle, scope: &scope, max_matches, max_scan_bytes },
        };
        atlases.execute_index(handle, command, || false)
    }))
}
/// Admit an occurrence window over the same retained captures. Flags are 0/1;
/// expression selects the existing bounded expression grammar, otherwise text
/// is literal. Each window consumes a fresh query generation. The unchanged
/// search_step/page/overlay/open_reader calls consume the resulting generation.
/// # Safety
/// text is readable through NUL or 1025 bytes, whichever is first. Scope strings
/// obey fcb_atlas_search_path_scoped. No foreign borrow survives this call.
/// Every non-null response is owned and must be freed once with fcb_free_string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_atlas_search_indexed_begin_window(handle: u64, generation: u64,
    index_generation: u64, text: *const c_char, extensions: *const c_char, filenames: *const c_char,
    path_kind: u64, path: *const c_char, case_sensitive: u64, expression: u64,
    count_all_matches: u64, skip_matches: u64, max_matches: u64, max_scan_bytes: u64) -> *mut c_char {
    reply(|| answer(handle, |atlases| {
        let case_sensitive = parse_case_sensitive(case_sensitive)?;
        let expression = parse_case_sensitive(expression)?;
        let count_all_matches = parse_case_sensitive(count_all_matches)?;
        let text = unsafe { bounded_window_text(text) }?;
        let scope = unsafe { parse_path_scope(extensions, filenames, path_kind, path) }?
            .with_case_sensitive(case_sensitive);
        atlases.execute_index(handle, IndexCommand::BeginWindow { generation, index_generation,
            text, scope: &scope, expression, count_all_matches, result_offset: skip_matches,
            max_matches: number(max_matches)?, max_scan_bytes }, || false)
    }))
}

/// Admit a case-sensitive regex window over the accepted immutable index.
/// Every eligible capture is verified by the shared bounded regex engine;
/// arbitrary patterns never use literal-gram exclusions or reopen live source.
/// Counts continue after the retained window fills, including count-only calls.
/// Resume with ordinary search_step/page/overlay/open_reader entrypoints.
/// # Safety
/// pattern is readable through NUL or 1025 bytes, whichever comes first. Scope
/// pointers follow indexed_begin_window. No foreign borrow survives this call.
/// Free every non-null response exactly once with fcb_free_string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_atlas_search_indexed_begin_regex(handle: u64, generation: u64,
    index_generation: u64, pattern: *const c_char, extensions: *const c_char,
    filenames: *const c_char, path_kind: u64, path: *const c_char, result_offset: u64,
    max_matches: u64, max_scan_bytes: u64, max_transitions: u64) -> *mut c_char {
    reply(|| answer(handle, |atlases| {
        let pattern = unsafe { super::regex::bounded_pattern(pattern) }?;
        let scope = unsafe { parse_path_scope(extensions, filenames, path_kind, path) }?
            .with_case_sensitive(true);
        atlases.execute_index(handle, IndexCommand::BeginRegex { generation, index_generation,
            pattern, scope: &scope, result_offset, max_matches: number(max_matches)?,
            max_scan_bytes, max_transitions }, || false)
    }))
}

unsafe fn bounded_window_text<'a>(pointer: *const c_char) -> Result<&'a str, AccessError> {
    if pointer.is_null() { return Err(AccessError::InvalidArgument); }
    for length in 0..=MAX_ATLAS_SEARCH_NEEDLE_BYTES {
        if unsafe { *pointer.add(length) } == 0 {
            let bytes = unsafe { std::slice::from_raw_parts(pointer.cast::<u8>(), length) };
            return std::str::from_utf8(bytes).map_err(|_| AccessError::InvalidArgument);
        }
    }
    Err(AccessError::InvalidArgument)
}

/// Clear the reusable index and obsolete paused work, not accepted hit captures
/// or independently opened readers. Fresh search-attempt generation; worker only.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_atlas_index_clear(handle: u64, generation: u64) -> *mut c_char {
    reply(|| answer(handle, |atlases| atlases.execute_index(handle, IndexCommand::Clear { generation }, || false)))
}

#[cfg(test)]
#[path = "atlas_index_ffi_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "atlas_index_build_ffi_tests.rs"]
mod build_tests;
#[cfg(all(test, unix))]
#[path = "atlas_index_regex_ffi_tests.rs"]
mod regex_tests;

#[path = "atlas_index_source_ffi.rs"]
mod source;
