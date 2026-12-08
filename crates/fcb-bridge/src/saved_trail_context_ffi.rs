#![deny(unsafe_op_in_unsafe_fn)]

//! Pointer/framing adapter for a frozen source-context review. Candidate
//! extraction, exact identity, admission, reviewed order and create-only
//! publication remain in the same shared host used by Rust and the CLI.

use std::{ffi::c_void, path::Path};
use fcb::{ByteOffset, ByteRange};
use fcb::store::trail::{MAX_RATIONALE_BYTES, MAX_TRAIL_TITLE_BYTES};
use fcb_app::host::saved_repository::trail::{SavedTrailWriteParent,
    context::SavedTrailContextWriteRequest};
use super::{AccessError, Command, answer, c_char, cstr, number, pin, reply};
use super::trail_write::bounded_text;

/// Prepare bounded contextual evidence around one exact saved selection.
/// Generation attempts are independent of trail attachment/write generations.
/// A late canceled or lost response is reconciled with info and context_page.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_saved_trail_context_prepare(handle: u64, generation: u64,
    member: u64, start: u64, end: u64, max_candidates: u64,
    max_source_bytes: u64, max_reference_bytes: u64) -> *mut c_char {
    // No callback or foreign context is supplied by this safe entry point.
    unsafe { fcb_saved_trail_context_prepare_cancelable(handle, generation, member,
        start, end, max_candidates, max_source_bytes, max_reference_bytes,
        None, std::ptr::null_mut()) }
}

/// Cancelable worker-only preparation. A failed replacement preserves the
/// accepted review. Its optional candidates are qualified source evidence,
/// never compiler bindings or complete Markdown sections.
/// # Safety
/// Optional poll/context remain callable until return, do not block, unwind or
/// reenter the bridge, and return nonzero to cancel. Free each non-null reply.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_saved_trail_context_prepare_cancelable(handle: u64,
    generation: u64, member: u64, start: u64, end: u64, max_candidates: u64,
    max_source_bytes: u64, max_reference_bytes: u64,
    poll: Option<crate::SearchCancellationCallback>, context: *mut c_void) -> *mut c_char {
    reply(|| answer(handle, |sessions| {
        let selection = ByteRange::new(ByteOffset::new(start), ByteOffset::new(end))
            .map_err(|_| AccessError::InvalidArgument)?;
        sessions.execute(handle, Command::PrepareTrailContext {
            generation, member: number(member)?, selection,
            max_candidates: number(max_candidates)?, max_source_bytes, max_reference_bytes,
        }, || poll.is_some_and(|poll| unsafe { poll(context) != 0 }))
    }))
}

/// Recover the accepted frozen review without source/destination I/O. A stale
/// generation is an error; this does not rebuild or silently replace a review.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_saved_trail_context_page(handle: u64, generation: u64) -> *mut c_char {
    reply(|| answer(handle, |sessions| sessions.execute(handle,
        Command::TrailContextPage { generation }, || false)))
}

/// Publish the user-reviewed subset in frozen order as ordinary explicit FCBT
/// selections. Bit(id-1) selects candidate IDs1..32; bit0 is always required.
/// Unknown bits, stale review/parent and over-budget selections are rejected.
/// # Safety
/// digest/destination are borrowed NUL-terminated UTF-8. title/rationale are
/// UTF-8 slices <=256/4096 bytes, including NUL; null only with zero length.
/// Hold all inputs and explicit destination access until the worker drains.
/// Null/malformed delivery is uncertain: recover trail_write_receipt(operation)
/// rather than replaying a write. Free each non-null response exactly once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_saved_trail_context_write(handle: u64, operation: u64,
    context_generation: u64, selected_mask: u64, expected_trail_generation: u64,
    expected_trail_digest: *const c_char, title: *const u8, title_length: u64,
    rationale: *const u8, rationale_length: u64, destination: *const c_char) -> *mut c_char {
    unsafe { fcb_saved_trail_context_write_cancelable(handle, operation, context_generation,
        selected_mask, expected_trail_generation, expected_trail_digest, title, title_length,
        rationale, rationale_length, destination, None, std::ptr::null_mut()) }
}

/// Cancelable form sharing the existing create/append/edit operation clock and
/// retained terminal receipt. Late cancellation preserves effect-bearing replies.
/// # Safety
/// Same pointer contract as fcb_saved_trail_context_write. Optional poll/context
/// remain valid until return and never block, unwind or reenter the bridge.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_saved_trail_context_write_cancelable(handle: u64,
    operation: u64, context_generation: u64, selected_mask: u64,
    expected_trail_generation: u64, expected_trail_digest: *const c_char,
    title: *const u8, title_length: u64, rationale: *const u8, rationale_length: u64,
    destination: *const c_char, poll: Option<crate::SearchCancellationCallback>,
    context: *mut c_void) -> *mut c_char {
    reply(|| answer(handle, |sessions| {
        let digest = unsafe { cstr(expected_trail_digest) }.ok_or(AccessError::InvalidArgument)?;
        let parent = if expected_trail_generation == 0 {
            if !digest.is_empty() { return Err(AccessError::InvalidArgument); }
            None
        } else { Some(SavedTrailWriteParent { generation: expected_trail_generation, digest: pin(digest)? }) };
        let title = unsafe { bounded_text(title, title_length, MAX_TRAIL_TITLE_BYTES) }?;
        let rationale = unsafe { bounded_text(rationale, rationale_length, MAX_RATIONALE_BYTES) }?;
        let destination = unsafe { cstr(destination) }.ok_or(AccessError::InvalidArgument)?;
        let request = SavedTrailContextWriteRequest { operation, parent,
            generation: context_generation, selected_mask, title, rationale,
            destination: Path::new(destination) };
        sessions.write_trail_context(handle, request,
            || poll.is_some_and(|poll| unsafe { poll(context) != 0 }))
    }))
}

#[cfg(all(test, unix))]
#[path = "saved_trail_context_ffi_tests.rs"]
mod tests;
