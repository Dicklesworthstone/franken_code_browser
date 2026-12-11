#![deny(unsafe_op_in_unsafe_fn)]

//! Pointer marshaling only; shared desk APIs own source and personal state.
use std::{ffi::c_char, path::Path, sync::OnceLock};
use fcb_app::host::HostResponse;
use fcb_app::host::desk::{DeskFindMode, DeskFindOptions, MAX_DESK_NEEDLE_BYTES};
use super::{cstr, reply, string_out, desk_sessions::{AccessError, Command, DeskSessions}};

static DESKS: OnceLock<DeskSessions> = OnceLock::new();
fn answer(handle: u64, work: impl FnOnce(&DeskSessions) -> Result<HostResponse, AccessError>) -> Option<*mut c_char> {
    let result = match DESKS.get() { Some(desks) => work(desks), None => Err(AccessError::Unknown) };
    match result { Ok(response) => string_out(response.as_str()), Err(e) => string_out(&e.json(handle)) }
}
fn number(n: u64) -> Result<usize, AccessError> { usize::try_from(n).map_err(|_| AccessError::InvalidArgument) }

#[unsafe(no_mangle)]
pub extern "C" fn fcb_desk_create() -> u64 {
    std::panic::catch_unwind(|| DESKS.get_or_init(DeskSessions::new).create().unwrap_or(0)).unwrap_or(0)
}
#[unsafe(no_mangle)]
pub extern "C" fn fcb_desk_start(handle: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| desks.start(handle, || false)))
}
#[unsafe(no_mangle)]
pub extern "C" fn fcb_desk_state(handle: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| desks.execute(handle, Command::State, || false)))
}
/// # Safety
/// path is null or a readable NUL-terminated UTF-8 string stable until return.
/// Free non-null responses exactly once with fcb_free_string, including errors.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_desk_open(handle: u64, expected: u64, attempt: u64, path: *const c_char) -> *mut c_char {
    reply(|| answer(handle, |desks| {
        let path = unsafe { cstr(path) }.ok_or(AccessError::InvalidArgument)?;
        desks.execute(handle, Command::Open { expected, attempt, path: Path::new(path) }, || false)
    }))
}
/// Apply a semantic desk command. Kind 12 deliberately reattaches a bookmark:
/// subject is its ID, start is the target pane ID, and end is the expected
/// bookmark update sequence. The expected model revision binds both locations.
/// Both original-byte selections must be nonempty and identical; personal text
/// is preserved. Failed response delivery requires state reconciliation.
/// # Safety
/// label is null (empty) or readable NUL-terminated UTF-8 stable until return.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_desk_apply(handle: u64, expected: u64, attempt: u64, kind: u64,
    subject: u64, start: u64, end: u64, label: *const c_char) -> *mut c_char {
    reply(|| answer(handle, |desks| {
        let label = if label.is_null() { "" } else { unsafe { cstr(label) }.ok_or(AccessError::InvalidArgument)? };
        desks.execute(handle, Command::Apply { expected, attempt, kind, subject, start, end, label }, || false)
    }))
}
/// # Safety
/// label is null or readable NUL-terminated UTF-8 stable until return. For an
/// admitted nonzero body_bytes, body addresses that many initialized readable
/// bytes in one allocation, stable until return. A zero-length body may be null.
/// Body text is exact UTF-8: NUL/newline are data, never terminators. No foreign
/// borrow survives the call. Oversized lengths are rejected before dereference.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_desk_annotate(handle: u64, expected: u64, attempt: u64,
    pane: u64, label: *const c_char, body: *const u8, body_bytes: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| {
        let body = unsafe { note_body(body, body_bytes) }?;
        let label = unsafe { cstr(label) }.ok_or(AccessError::InvalidArgument)?;
        desks.execute(handle, Command::Annotate { expected, attempt, pane, label, body }, || false)
    }))
}
/// Edit only personal text; the bookmark's capture and range remain unchanged.
/// # Safety
/// The label/body pointer contracts are identical to fcb_desk_annotate. Free
/// every non-null response with fcb_free_string, including rejection responses.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_desk_edit_bookmark(handle: u64, expected: u64, attempt: u64,
    bookmark: u64, label: *const c_char, body: *const u8, body_bytes: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| {
        let body = unsafe { note_body(body, body_bytes) }?;
        let label = unsafe { cstr(label) }.ok_or(AccessError::InvalidArgument)?;
        desks.execute(handle, Command::EditBookmark { expected, attempt, bookmark, label, body }, || false)
    }))
}
unsafe fn note_body<'a>(body: *const u8, body_bytes: u64) -> Result<&'a str, AccessError> {
    let length = number(body_bytes)?;
    if length > fcb::ui::reading_panes::desk::MAX_ANNOTATION_BODY_BYTES
        || (length != 0 && body.is_null()) { return Err(AccessError::InvalidArgument); }
    let bytes = if length == 0 { &[] } else {
        unsafe { std::slice::from_raw_parts(body, length) }
    };
    std::str::from_utf8(bytes).map_err(|_| AccessError::InvalidArgument)
}
#[unsafe(no_mangle)]
pub extern "C" fn fcb_desk_window(handle: u64, expected: u64, pane: u64, offset: u64, bytes: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| desks.execute(handle,
        Command::Window { expected, pane, offset, bytes: number(bytes)? }, || false)))
}
/// Search the distinct complete captures in all currently open Desk panes.
/// mode: 0 literal, 1 expression, 2 whole-token candidate, 3 bounded Regex.
/// flags: bit 0 selects Unicode lowercase matching (unavailable for Regex);
/// bit 1 requests exhaustive counting. Scope and
/// options remain frozen for later pages. This performs no source-path I/O.
/// # Safety
/// For an admitted length (1..=1024), query must address query_bytes initialized
/// readable bytes in one allocation, stable until return. UTF-8 is required;
/// NUL/newline are data. No borrowed pointer escapes. Unknown modes/flags and
/// oversized lengths are rejected before dereference. Free each non-null
/// response exactly once with fcb_free_string, including error responses.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_desk_find_captures(handle: u64, expected: u64, generation: u64,
    mode: u64, flags: u64, start_after: u64, max_matches: u64, max_scan_bytes: u64,
    query: *const u8, query_bytes: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| {
        let options = if mode == 3 {
            if flags & !2 != 0 { return Err(AccessError::InvalidArgument); }
            None
        } else { Some(capture_find_options(mode, flags, start_after)?) };
        let max_matches = number(max_matches)?;
        if max_matches > fcb_app::host::desk::MAX_DESK_MATCHES { return Err(AccessError::InvalidArgument); }
        let needle = unsafe { capture_query(query, query_bytes) }?;
        match options {
            Some(options) => desks.execute(handle, Command::FindCaptures { expected, generation, needle,
                max_matches, max_scan_bytes, options }, || false),
            None => desks.execute(handle, Command::FindCaptureRegex { expected, generation, pattern: needle,
                max_matches, max_scan_bytes, count_all_matches: flags & 2 != 0, start_after }, || false),
        }
    }))
}
fn capture_find_options(mode: u64, flags: u64, start_after: u64) -> Result<DeskFindOptions, AccessError> {
    if flags & !3 != 0 { return Err(AccessError::InvalidArgument); }
    let mode = match mode {
        0 => DeskFindMode::Literal, 1 => DeskFindMode::Expression, 2 => DeskFindMode::Identifier,
        _ => return Err(AccessError::InvalidArgument),
    };
    Ok(DeskFindOptions { mode, case_sensitive: flags & 1 == 0,
        count_all_matches: flags & 2 != 0, start_after })
}
unsafe fn capture_query<'a>(query: *const u8, query_bytes: u64) -> Result<&'a str, AccessError> {
    let bytes = unsafe { bounded_query_bytes(query, query_bytes) }?;
    std::str::from_utf8(bytes).map_err(|_| AccessError::InvalidArgument)
}
unsafe fn bounded_query_bytes<'a>(query: *const u8, query_bytes: u64) -> Result<&'a [u8], AccessError> {
    let length = number(query_bytes)?;
    if !(1..=MAX_DESK_NEEDLE_BYTES).contains(&length) || query.is_null() {
        return Err(AccessError::InvalidArgument);
    }
    Ok(unsafe { std::slice::from_raw_parts(query, length) })
}
/// Replay the accepted frozen scope under a fresh query generation. The core
/// advances by the retained row count and keeps mode/options/budgets unchanged.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_desk_find_captures_next(handle: u64, expected: u64,
    accepted_generation: u64, generation: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| desks.execute(handle,
        Command::NextCaptureMatches { expected, accepted_generation, generation }, || false)))
}
/// Activate a zero-based row from the exact accepted page. The desk revision
/// and mutation attempt guard focus/navigation; a lost response is not rollback.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_desk_activate_capture_hit(handle: u64, expected: u64, attempt: u64,
    generation: u64, index: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| desks.execute(handle,
        Command::ActivateCaptureHit { expected, attempt, generation, index: number(index)? }, || false)))
}
/// Release only the exact accepted all-open-capture query. Its generation must
/// match; clearing leaves the query-attempt high-water unchanged.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_desk_clear_capture_query(handle: u64, expected: u64, generation: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| desks.execute(handle,
        Command::ClearCaptureQuery { expected, generation }, || false)))
}
/// Find decoded text within the selected ranges of saved text passages. Scope,
/// query and limits are frozen for later windows; every admitted member counts
/// all occurrences. Original-byte passages are explicitly excluded from text.
/// flags bit 0 selects Unicode lowercase matching; all other bits are invalid.
/// # Safety
/// query is 1..=1024 initialized readable UTF-8 bytes in one allocation, stable
/// through return. NUL/newline are data. Invalid flags/limits/lengths are rejected
/// before dereference. No foreign borrow survives the call. Free every non-null
/// response exactly once with fcb_free_string, including errors.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_desk_find_passages(handle: u64, expected: u64, generation: u64,
    flags: u64, start_after: u64, max_matches: u64, max_scan_bytes: u64,
    query: *const u8, query_bytes: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| {
        if flags & !1 != 0 { return Err(AccessError::InvalidArgument); }
        let max_matches = number(max_matches)?;
        if max_matches > fcb_app::host::desk::MAX_DESK_MATCHES
            || max_scan_bytes > fcb_app::host::desk::passage_search::MAX_PASSAGE_SCAN_BYTES {
            return Err(AccessError::InvalidArgument);
        }
        let needle = unsafe { capture_query(query, query_bytes) }?;
        desks.execute(handle, Command::FindPassages { expected, generation, needle,
            max_matches, max_scan_bytes, start_after, case_sensitive: flags & 1 == 0 }, || false)
    }))
}
/// Find exact original bytes within every saved passage's selected range.
/// Text and byte passages are both eligible; no decoder is selected or inferred.
/// # Safety
/// query addresses query_bytes initialized readable bytes in one allocation,
/// stable through return. Length must be 1..=1024; arbitrary bytes and NUL are
/// data. Invalid limits/lengths reject before dereference. No foreign borrow
/// escapes. Free every non-null response once with fcb_free_string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_desk_find_passages_bytes(handle: u64, expected: u64, generation: u64,
    start_after: u64, max_matches: u64, max_scan_bytes: u64,
    query: *const u8, query_bytes: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| {
        let max_matches = number(max_matches)?;
        if max_matches > fcb_app::host::desk::MAX_DESK_MATCHES
            || max_scan_bytes > fcb_app::host::desk::passage_search::MAX_PASSAGE_SCAN_BYTES {
            return Err(AccessError::InvalidArgument);
        }
        let needle = unsafe { bounded_query_bytes(query, query_bytes) }?;
        desks.execute(handle, Command::FindPassageBytes { expected, generation, needle,
            max_matches, max_scan_bytes, start_after }, || false)
    }))
}
/// Replay only the accepted frozen passage scope at its actual continuation.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_desk_find_passages_next(handle: u64, expected: u64,
    accepted_generation: u64, generation: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| desks.execute(handle,
        Command::NextPassageMatches { expected, accepted_generation, generation }, || false)))
}
/// Read the exact accepted passage hit without changing Desk state. A forgotten
/// or edited passage is stale; its source pathname is never reopened.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_desk_read_passage_hit(handle: u64, expected: u64,
    generation: u64, index: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| desks.execute(handle,
        Command::ReadPassageHit { expected, generation, index: number(index)? }, || false)))
}
/// Clear only the current accepted passage query, preserving its high-water.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_desk_clear_passage_query(handle: u64, expected: u64, generation: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| desks.execute(handle,
        Command::ClearPassageQuery { expected, generation }, || false)))
}
/// Read-only bounded correspondence from a bookmark's retained capture to an
/// explicit destination pane. The original pane need not remain open. No
/// returned candidate is authority to change the note without confirmation.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_desk_suggest_reattachment(handle: u64, expected: u64, bookmark: u64,
    sequence: u64, pane: u64, max_work: u64, max_edits: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| desks.execute(handle, Command::SuggestReattachment {
        expected, bookmark, sequence, pane, max_work, max_edits: number(max_edits)?,
    }, || false)))
}
/// List a bounded page of verified alternatives in a retained destination.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_desk_bookmark_copies(handle: u64, expected: u64, bookmark: u64,
    sequence: u64, pane: u64, start: u64, max_work: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| desks.execute(handle, Command::BookmarkCopies {
        expected, bookmark, sequence, pane, start, max_work,
    }, || false)))
}
/// Atomic explicit confirmation. Rechecks note version, destination capture and
/// exact original bytes; does not change pane selections or navigation history.
/// A lost reply requires state reconciliation, never automatic replay.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_desk_reattach_range(handle: u64, expected: u64, attempt: u64,
    bookmark: u64, sequence: u64, pane: u64, file: u64, revision: u64, start: u64, end: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| desks.execute(handle, Command::ReattachRange {
        expected, attempt, bookmark, sequence, pane, file, revision, start, end,
    }, || false)))
}
#[unsafe(no_mangle)]
pub extern "C" fn fcb_desk_import_reader(handle: u64, expected: u64, attempt: u64,
    reader: u64, start: u64, end: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| {
        let readers = super::reader_ffi::registry().ok_or(AccessError::InvalidArgument)?;
        desks.import_reader(handle, readers, reader, expected, attempt, start, end, || false)
    }))
}
/// Keep <=256 KiB of selected original bytes from an immutable retained reader,
/// including readers larger than the desk's 4 MiB whole-capture import limit.
/// Saves a bounded host-supplied excerpt with original offsets and evidence;
/// does not reopen a path or claim that the desk retained the complete file.
/// Both handles remain alive through return. Reconcile lost mutation replies
/// through desk state; cancellation after publication is not a rollback.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_desk_import_reader_passage(handle: u64, expected: u64, attempt: u64,
    reader: u64, start: u64, end: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| {
        let readers = super::reader_ffi::registry().ok_or(AccessError::InvalidArgument)?;
        desks.import_reader_passage(handle, readers, reader, expected, attempt, start, end, || false)
    }))
}
/// Keep <=256 KiB of exact original bytes from a complete retained reader.
/// Partial UTF-8/UTF-16 units, BOM bytes and malformed data retain an explicit
/// original-bytes passage kind, with no invented text. The admitted excerpt
/// preserves capture provenance without reopening a source path. Both handles
/// remain alive through return; reconcile canceled/lost replies with desk state.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_desk_import_reader_byte_passage(handle: u64, expected: u64, attempt: u64,
    reader: u64, start: u64, end: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| {
        let readers = super::reader_ffi::registry().ok_or(AccessError::InvalidArgument)?;
        desks.import_reader_byte_passage(handle, readers, reader, expected, attempt, start, end, || false)
    }))
}
/// Keep a verified selection from one retained bounded observation. Both opaque
/// handles must remain alive through return; no source path or text is supplied.
/// Canceled/lost mutation replies require state reconciliation before retry.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_desk_import_observation(handle: u64, expected: u64, attempt: u64,
    reader: u64, observation: u64, start: u64, end: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| {
        let readers = super::observed_reader_ffi::registry().ok_or(AccessError::InvalidArgument)?;
        desks.import_observation(handle, readers, reader, expected, attempt, observation, start, end, || false)
    }))
}
/// Keep <=256 KiB of exact original bytes from the observation's accepted byte
/// window, including partial scalar/BOM bytes and malformed input. No decoder,
/// live source read or pathname lookup is used. The passage is explicitly
/// original-bytes; saved text and contains_replacements are null. Both handles
/// remain alive through return, and a lost reply requires state reconciliation.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_desk_import_observation_bytes(handle: u64, expected: u64, attempt: u64,
    reader: u64, observation: u64, start: u64, end: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| {
        let readers = super::observed_reader_ffi::registry().ok_or(AccessError::InvalidArgument)?;
        desks.import_observation_bytes(handle, readers, reader, expected, attempt, observation, start, end, || false)
    }))
}
/// Keep the accepted search result's full lossless captured excerpt, including
/// its original observation and bounded decoder context. Family 0 is a frozen
/// atlas query and requires revision 0; family 1 is a progressive catalog query
/// and requires its exact nonzero publication revision. The engine derives all
/// bytes, offsets and provenance. There are no pathname or text arguments.
/// Both handles remain alive through return. Lost replies require Desk state
/// reconciliation before retry. Free every non-null result with fcb_free_string.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_desk_import_stream_excerpt(handle: u64, expected: u64, attempt: u64,
    stream: u64, family: u64, generation: u64, revision: u64, index: u64) -> *mut c_char {
    import_stream_excerpt(handle, expected, attempt, stream, family, generation, revision, index, false)
}
/// Keep the accepted result's complete original-byte context without decoding.
/// The family, identity, ownership and reconciliation contract is the same as
/// the text excerpt import. A raw query records encoding="unselected".
#[unsafe(no_mangle)]
pub extern "C" fn fcb_desk_import_stream_byte_excerpt(handle: u64, expected: u64, attempt: u64,
    stream: u64, family: u64, generation: u64, revision: u64, index: u64) -> *mut c_char {
    import_stream_excerpt(handle, expected, attempt, stream, family, generation, revision, index, true)
}
fn import_stream_excerpt(handle: u64, expected: u64, attempt: u64,
    stream: u64, family: u64, generation: u64, revision: u64, index: u64, original_bytes: bool) -> *mut c_char {
    reply(|| answer(handle, |desks| {
        let index = number(index)?;
        if generation == 0 { return Err(AccessError::InvalidArgument); }
        match family {
            0 if revision == 0 => {
                let streams = super::atlas_ffi::registry().ok_or(AccessError::InvalidArgument)?;
                if original_bytes { desks.import_atlas_stream_byte_excerpt(handle, streams, stream, expected, attempt, generation, index, || false) }
                else { desks.import_atlas_stream_excerpt(handle, streams, stream, expected, attempt, generation, index, || false) }
            }
            1 if revision > 0 => {
                let streams = super::catalog_stream_ffi::registry().ok_or(AccessError::InvalidArgument)?;
                if original_bytes { desks.import_catalog_stream_byte_excerpt(handle, streams, stream, expected, attempt, generation, revision, index, || false) }
                else { desks.import_catalog_stream_excerpt(handle, streams, stream, expected, attempt, generation, revision, index, || false) }
            }
            _ => Err(AccessError::InvalidArgument),
        }
    }))
}
/// Read exact saved original bytes and logical text, without source I/O.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_desk_observed_passage(handle: u64, expected: u64, passage: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| desks.execute(handle,
        Command::ObservedPassage { expected, passage }, || false)))
}
/// Edit personal text only, guarded by model revision, attempt and note version.
/// # Safety
/// Label/body contracts are identical to fcb_desk_annotate, including exact
/// embedded NUL handling in length-prefixed bodies and one free per response.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_desk_edit_observed_passage(handle: u64, expected: u64, attempt: u64,
    passage: u64, sequence: u64, label: *const c_char, body: *const u8, body_bytes: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| {
        let body = unsafe { note_body(body, body_bytes) }?;
        let label = unsafe { cstr(label) }.ok_or(AccessError::InvalidArgument)?;
        desks.execute(handle, Command::EditObservedPassage {
            expected, attempt, passage, sequence, label, body,
        }, || false)
    }))
}
/// Forget one exact note version and release its observation when unreferenced.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_desk_forget_observed_passage(handle: u64, expected: u64, attempt: u64,
    passage: u64, sequence: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| desks.execute(handle,
        Command::ForgetObservedPassage { expected, attempt, passage, sequence }, || false)))
}
/// Find exact copies of a saved observed passage in a retained destination.
/// The bounded page is read-only and never reopens either source pathname.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_desk_observed_passage_copies(handle: u64, expected: u64, passage: u64,
    sequence: u64, pane: u64, start: u64, max_work: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| desks.execute(handle, Command::ObservedPassageCopies {
        expected, passage, sequence, pane, start, max_work,
    }, || false)))
}
/// Confirm a saved observed passage's exact destination against frozen identities.
/// Publishes fresh bounded evidence and preserves note identity, kind and contents.
/// A lost reply requires state reconciliation, never automatic replay.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_desk_reattach_observed_passage_range(handle: u64, expected: u64,
    attempt: u64, passage: u64, sequence: u64, pane: u64, file: u64, revision: u64,
    start: u64, end: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| desks.execute(handle, Command::ReattachObservedPassageRange {
        expected, attempt, passage, sequence, pane, file, revision, start, end,
    }, || false)))
}
/// Open an exact retained pane into an admitted empty reader. No path argument
/// exists: the desk's label cannot authorize a live source read. A non-null
/// response is always desk JSON; successful receipts contain ordinary reader
/// info under `reader`. Retire the destination if its receipt is not accepted.
#[unsafe(no_mangle)]
pub extern "C" fn fcb_desk_open_reader(handle: u64, expected: u64, pane: u64,
    destination: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| {
        let readers = super::reader_ffi::registry().ok_or(AccessError::InvalidArgument)?;
        desks.open_reader(handle, readers, expected, pane, destination, || false)
    }))
}
/// # Safety
/// path is null or readable NUL-terminated UTF-8 stable until return. The host
/// grants the selected checkpoint, not live source paths stored inside it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_desk_restore(handle: u64, expected: u64, attempt: u64, path: *const c_char) -> *mut c_char {
    reply(|| answer(handle, |desks| {
        let path = unsafe { cstr(path) }.ok_or(AccessError::InvalidArgument)?;
        desks.execute(handle, Command::Restore { expected, attempt, path: Path::new(path) }, || false)
    }))
}
/// # Safety
/// path is a selected NEW destination, null or readable NUL-terminated UTF-8
/// stable until return. Saving discloses retained source and personal labels.
/// Always inspect the write receipt, including errors and canceled writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_desk_save(handle: u64, expected: u64, path: *const c_char, max_source_bytes: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| {
        let path = unsafe { cstr(path) }.ok_or(AccessError::InvalidArgument)?;
        desks.save(handle, expected, Path::new(path), max_source_bytes, || false)
    }))
}
/// Export retained bookmarked selections and full notes to a NEW JSON file.
/// Limits cover original source bytes (including repeats), serialized UTF-8
/// bytes and Unicode scalars in that JSON. No source path is reopened.
/// # Safety
/// path is null or readable NUL-terminated UTF-8 stable until return. Explicit
/// user consent grants the destination and disclosure ceilings. Free every
/// non-null response once, including errors with actual partial-write effects.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fcb_desk_export(handle: u64, expected: u64, path: *const c_char,
    source_bytes: u64, output_bytes: u64, output_scalars: u64) -> *mut c_char {
    reply(|| answer(handle, |desks| {
        let path = unsafe { cstr(path) }.ok_or(AccessError::InvalidArgument)?;
        let limits = fcb_app::host::desk::export::DeskSourcePackLimits {
            source_bytes, output_bytes: number(output_bytes)?, output_scalars: number(output_scalars)?,
        };
        desks.export(handle, expected, Path::new(path), limits, || false)
    }))
}
#[unsafe(no_mangle)]
pub extern "C" fn fcb_desk_cancel(handle: u64) -> u8 {
    std::panic::catch_unwind(|| u8::from(DESKS.get().is_some_and(|desks| desks.cancel(handle).is_ok()))).unwrap_or(0)
}
#[unsafe(no_mangle)]
pub extern "C" fn fcb_desk_close(handle: u64) -> u8 {
    std::panic::catch_unwind(|| u8::from(DESKS.get().is_some_and(|desks| desks.close(handle).is_ok()))).unwrap_or(0)
}

#[cfg(all(test, unix))]
#[path = "desk_ffi_tests.rs"]
mod tests;

#[cfg(all(test, unix))]
#[path = "desk_reader_ffi_tests.rs"]
mod reader_tests;

#[cfg(all(test, unix))]
#[path = "desk_annotations_ffi_tests.rs"]
mod annotation_tests;

#[cfg(all(test, unix))]
#[path = "desk_observed_ffi_tests.rs"]
mod observed_tests;

#[cfg(all(test, unix))]
#[path = "desk_capture_find_ffi_tests.rs"]
mod capture_find_tests;

#[cfg(all(test, unix))]
#[path = "desk_passage_find_ffi_tests.rs"]
mod passage_find_tests;
