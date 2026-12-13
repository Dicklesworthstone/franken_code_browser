//! Cancelable project preparation over the existing production host services.
//! The native host supplies a worker and keeps grants/callback storage alive
//! until return. No native object, callback or pointer escapes these calls.

use std::{ffi::{c_char, c_void}, path::Path};
use crate::{cstr, reply, string_out, SearchCancellationCallback};
use fcb_app::host;

/// Metadata-only legacy atlas geometry, with cooperative discovery cancellation.
/// Null is failure/cancellation, not a successful empty project. No profiles are
/// scanned: the native consumer obtains text through the source-document route.
/// # Safety
/// root is null or a readable UTF-8 C string through return. poll/context obey
/// the same call-scoped, non-unwinding contract as fcb_search_workspace_cancelable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_atlas_layout_cancelable(root: *const c_char,
    poll: Option<SearchCancellationCallback>, context: *mut c_void) -> *mut c_char {
    reply(|| {
        let canceled = || poll.is_some_and(|p| unsafe { p(context) != 0 });
        if canceled() { return None; }
        let root = unsafe { cstr(root) }?;
        let options = host::atlas::LegacyAtlasOptions { max_profile_source_bytes: 0, ..Default::default() };
        let result = host::atlas::prepare(Path::new(root), options, canceled).ok()?;
        if canceled() { return None; }
        string_out(result.as_str())
    })
}

/// Complete source and upstream highlighting, with existing source/response
/// budgets. Cancellation cannot interrupt an in-progress operating-system call.
/// # Safety
/// path is null or readable UTF-8 C text through return. poll/context remain
/// callable/alive through return, do not unwind or mutate input, and never reenter.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_source_document_cancelable(path: *const c_char,
    poll: Option<SearchCancellationCallback>, context: *mut c_void) -> *mut c_char {
    reply(|| {
        let canceled = || poll.is_some_and(|p| unsafe { p(context) != 0 });
        if canceled() { return None; }
        let path = unsafe { cstr(path) }?;
        let result = host::source_document::read(Path::new(path), canceled).ok()?;
        if canceled() { return None; }
        string_out(result.as_str())
    })
}

/// Preserve the exact cached source/key contract, with cooperative cancellation.
/// out_key is unchanged on failure. A canceled call can have populated an
/// immutable cache record; cancellation is not rollback of cache persistence.
/// The returned C string is freed exactly once with fcb_free_string.
/// # Safety
/// path is readable UTF-8 C text, out_key is null or writable for 32 bytes, and
/// poll/context follow the lifetime contract above. Inputs must not alias the
/// output key. The handle is retained internally while the operation is active.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_source_document_cached_cancelable(handle: u64,
    path: *const c_char, out_key: *mut u8, poll: Option<SearchCancellationCallback>,
    context: *mut c_void) -> *mut c_char {
    reply(|| {
        let canceled = || poll.is_some_and(|p| unsafe { p(context) != 0 });
        if out_key.is_null() || canceled() { return None; }
        let path = unsafe { cstr(path) }?;
        let cache = super::cache(handle)?;
        let mut cache = cache.lock().ok()?;
        if canceled() { return None; }
        let (response, key) = cache.source(Path::new(path), canceled).ok()?;
        if canceled() { return None; }
        let answer = string_out(response.as_str())?;
        // No cancellation/fallible work after the output pair is published.
        unsafe { std::ptr::copy_nonoverlapping(key.as_bytes().as_ptr(), out_key, 32); }
        Some(answer)
    })
}

/// Plain-text fallback for digest-checked navigation, with the same scoped
/// open as the viewport and no dependency on successful highlighting.
/// # Safety
/// root and relative are null or stable UTF-8 C strings through return.
/// poll/context obey the call-scoped contract above. Release a non-null
/// result with fcb_free_string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_project_read_file_cancelable(root: *const c_char,
    relative: *const c_char, poll: Option<SearchCancellationCallback>,
    context: *mut c_void) -> *mut c_char {
    reply(|| {
        let canceled = || poll.is_some_and(|p| unsafe { p(context) != 0 });
        if canceled() { return None; }
        let root = Path::new(unsafe { cstr(root) }?);
        let relative = unsafe { cstr(relative) }?;
        let source = host::read_project_text(root, relative, canceled).ok()?;
        if canceled() { return None; }
        string_out(source.as_str())
    })
}

/// Highlight a UTF-8 catalog member using the original project grant. Handle
/// zero selects an uncached read. A failed cached read never widens access.
/// # Safety
/// root and relative are null or stable UTF-8 C strings through return. For
/// nonzero handle, out_key must be null or writable for 32 disjoint bytes.
/// poll/context obey the call-scoped contract above. Free each non-null reply
/// once with fcb_free_string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_project_source_document_cancelable(handle: u64,
    root: *const c_char, relative: *const c_char, out_key: *mut u8,
    poll: Option<SearchCancellationCallback>, context: *mut c_void) -> *mut c_char {
    reply(|| {
        let canceled = || poll.is_some_and(|p| unsafe { p(context) != 0 });
        if (handle != 0 && out_key.is_null()) || canceled() { return None; }
        let root = Path::new(unsafe { cstr(root) }?);
        let relative = unsafe { cstr(relative) }?;
        if handle == 0 {
            let response = host::source_document::read_project(root, relative, canceled).ok()?;
            if canceled() { return None; }
            return string_out(response.as_str());
        }
        let cache = super::cache(handle)?;
        let (response, key) = cache.lock().ok()?.project_source(root, relative, canceled).ok()?;
        if canceled() { return None; }
        let answer = string_out(response.as_str())?;
        // No fallible work after publishing the paired output.
        unsafe { std::ptr::copy_nonoverlapping(key.as_bytes().as_ptr(), out_key, 32); }
        Some(answer)
    })
}

#[cfg(all(test, unix))]
mod tests;

/// Partial-aware project metadata, before source previews. Original native
/// paths stay reversible and no source payload is read. Null is failure, never
/// an empty catalog; a non-null report uses fcb.project-catalog/1.
/// # Safety
/// root/poll/context follow the call-scoped lifetime contract above. Free the
/// returned non-null string exactly once with fcb_free_string. Worker only.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_project_catalog_cancelable(root: *const c_char,
    max_files: u64, poll: Option<SearchCancellationCallback>, context: *mut c_void) -> *mut c_char {
    unsafe { fcb_project_catalog_with_policy_cancelable(root, max_files, 0, poll, context) }
}

/// Explicit discovery policy shared with the progressive file browser: 0
/// applies repository rules; 1 includes ignored/generated regular files without
/// reading rule configuration. Every receipt identifies the actual policy.
/// # Safety
/// For a valid policy, root/poll/context obey fcb_project_catalog_cancelable's
/// contract. Other values are refused before dereferencing root or polling.
/// The returned non-null string must be freed once with fcb_free_string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_project_catalog_with_policy_cancelable(root: *const c_char,
    max_files: u64, discovery_policy: u64, poll: Option<SearchCancellationCallback>,
    context: *mut c_void) -> *mut c_char {
    reply(|| {
        let policy = match discovery_policy {
            0 => host::catalog_session::CatalogDiscoveryPolicy::RepositoryRules,
            1 => host::catalog_session::CatalogDiscoveryPolicy::IncludeExcluded,
            _ => return None,
        };
        let canceled = || poll.is_some_and(|p| unsafe { p(context) != 0 });
        if canceled() { return None; }
        let root = unsafe { cstr(root) }?;
        let max_files = usize::try_from(max_files).ok()?;
        let result = host::atlas::prepare_catalog_with_policy(Path::new(root), max_files, policy, canceled).ok()?;
        if canceled() { return None; }
        string_out(result.as_str())
    })
}

/// Independently bounded directory catalog under the ORIGINAL project root.
/// Raw file paths remain project-root-relative; the reply echoes the directory
/// in fcb.project-directory-catalog/1. This never broadens the grant or follows
/// symlinks. Policy 0 loads bounded inherited rules; policy 1 reads no rules.
/// # Safety
/// root/poll/context obey fcb_project_catalog_cancelable's call-scoped contract.
/// For admitted lengths, directory points to directory_len initialized readable
/// bytes in one allocation, stable until return. It is a normalized raw Unix
/// relative directory, not a UTF-8 C string. Invalid policy/length/file bounds
/// refuse before either input is dereferenced or poll is invoked. Null is
/// failure/cancellation; release a non-null result once with fcb_free_string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_project_directory_catalog_cancelable(root: *const c_char,
    directory: *const u8, directory_len: u64, max_files: u64, discovery_policy: u64,
    poll: Option<SearchCancellationCallback>, context: *mut c_void) -> *mut c_char {
    reply(|| {
        let policy = match discovery_policy {
            0 => host::catalog_session::CatalogDiscoveryPolicy::RepositoryRules,
            1 => host::catalog_session::CatalogDiscoveryPolicy::IncludeExcluded,
            _ => return None,
        };
        let max_files = usize::try_from(max_files).ok()?;
        let directory_len = usize::try_from(directory_len).ok()?;
        if !(1..=host::atlas_session::MAX_ATLAS_SESSION_FILES).contains(&max_files)
            || !(1..=host::atlas::MAX_PROJECT_DIRECTORY_BYTES).contains(&directory_len)
            || directory.is_null() { return None; }
        let canceled = || poll.is_some_and(|p| unsafe { p(context) != 0 });
        if canceled() { return None; }
        let root = unsafe { cstr(root) }?;
        let directory = unsafe { std::slice::from_raw_parts(directory, directory_len) };
        let result = host::atlas::prepare_directory_catalog(Path::new(root),
            directory, max_files, policy, canceled).ok()?;
        if canceled() { return None; }
        string_out(result.as_str())
    })
}

#[cfg(all(test, unix))]
mod directory_tests;

/// Metadata for exactly one regular file under the ORIGINAL project root.
/// Siblings are not enumerated, so a file discovered after a bounded directory
/// catalog can still receive its own atlas. The fcb.project-file-catalog/1 reply
/// echoes the exact raw file path; completeness describes only that file.
/// # Safety
/// root/poll/context obey fcb_project_catalog_cancelable's call-scoped contract.
/// For admitted lengths, file points to file_len initialized readable bytes in
/// one allocation, stable until return. Invalid policy/length/file limits and
/// null file pointers refuse before input dereference or callback polling.
/// Free each non-null result exactly once with fcb_free_string. Worker only.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_project_file_catalog_cancelable(root: *const c_char,
    file: *const u8, file_len: u64, max_files: u64, discovery_policy: u64,
    poll: Option<SearchCancellationCallback>, context: *mut c_void) -> *mut c_char {
    reply(|| {
        let policy = match discovery_policy {
            0 => host::catalog_session::CatalogDiscoveryPolicy::RepositoryRules,
            1 => host::catalog_session::CatalogDiscoveryPolicy::IncludeExcluded,
            _ => return None,
        };
        let max_files = usize::try_from(max_files).ok()?;
        let file_len = usize::try_from(file_len).ok()?;
        if !(1..=host::atlas_session::MAX_ATLAS_SESSION_FILES).contains(&max_files)
            || !(1..=host::atlas::MAX_PROJECT_FILE_BYTES).contains(&file_len)
            || file.is_null() { return None; }
        let canceled = || poll.is_some_and(|p| unsafe { p(context) != 0 });
        if canceled() { return None; }
        let root = unsafe { cstr(root) }?;
        let file = unsafe { std::slice::from_raw_parts(file, file_len) };
        let result = host::atlas::prepare_file_catalog(Path::new(root),
            file, max_files, policy, canceled).ok()?;
        if canceled() { return None; }
        string_out(result.as_str())
    })
}

#[cfg(all(test, unix))]
mod file_tests;

#[cfg(test)]
mod catalog_tests {
    use super::*;
    #[test]
    fn catalog_abi_and_null_admission() {
        let _: unsafe extern "C" fn(*const c_char, u64, Option<SearchCancellationCallback>, *mut c_void)
            -> *mut c_char = fcb_project_catalog_cancelable;
        let _: unsafe extern "C" fn(*const c_char, u64, u64, Option<SearchCancellationCallback>, *mut c_void)
            -> *mut c_char = fcb_project_catalog_with_policy_cancelable;
        let header = include_str!("../../include/fcb_project_catalog.h");
        assert_eq!(header.matches("fcb_project_catalog_cancelable(").count(), 1);
        assert_eq!(header.matches("fcb_project_catalog_with_policy_cancelable(").count(), 1);
        assert!(unsafe { fcb_project_catalog_cancelable(std::ptr::null(), 20_000, None, std::ptr::null_mut()) }.is_null());
        assert!(unsafe { fcb_project_catalog_with_policy_cancelable(std::ptr::null(), 20_000, 1,
            None, std::ptr::null_mut()) }.is_null());
    }
}
