#![forbid(unsafe_code)]

//! Bounded native ownership of the public reading desk. Source capture,
//! bookmark/history semantics and checkpoint I/O remain in fcb-app/fcb. All
//! operations, including final retirement, belong on a host worker.

use std::{mem::size_of, path::Path, sync::{Arc, Mutex, MutexGuard, TryLockError,
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering}}};
use fcb::{ByteOffset, ByteRange, FileId, SourceRevision};
use fcb::search::{ReadingTarget, ReadingWindowOptions};
use fcb::ui::reading_panes::desk::{MAX_ANNOTATION_BODY_BYTES, MAX_BOOKMARK_LABEL_BYTES};
use fcb_app::host::{HostResponse, desk::{DeskCommand, DeskError, DeskLimits, DeskSession, DeskSessionError,
    DeskFindOptions,
    imports::ImportedSourceId, persistence::CheckpointIoError, reader::DeskReaderError,
    comparison::{DeskComparisonError, DeskComparisonLimits}}};
use fcb_core::{ArenaOwnerId, ByteLength, ResourceAllocationId, ResourceBudget, ResourceLease};
use super::reader_sessions::{self, ReaderSessions};
use super::observed_reader_sessions::{self, ObservedReaderSessions};
use super::{atlas_sessions, catalog_stream_sessions};

pub(super) const MAX_DESK_SESSIONS: usize = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum AccessError {
    Unknown, NotOpen, AlreadyOpen, Busy, Capacity, Canceled, Closed, Poisoned,
    InvalidArgument, Desk(DeskSessionError), Checkpoint(CheckpointIoError),
    Reader(reader_sessions::AccessError), ReaderTransfer(DeskReaderError), Comparison(DeskComparisonError),
    ObservedReader(observed_reader_sessions::AccessError),
    AtlasStream(atlas_sessions::AccessError), CatalogStream(catalog_stream_sessions::AccessError),
}
impl From<DeskSessionError> for AccessError { fn from(e: DeskSessionError) -> Self { Self::Desk(e) } }
impl From<CheckpointIoError> for AccessError { fn from(e: CheckpointIoError) -> Self { Self::Checkpoint(e) } }
impl From<reader_sessions::AccessError> for AccessError { fn from(e: reader_sessions::AccessError) -> Self { Self::Reader(e) } }
impl From<DeskReaderError> for AccessError { fn from(e: DeskReaderError) -> Self { Self::ReaderTransfer(e) } }
impl From<DeskComparisonError> for AccessError { fn from(e: DeskComparisonError) -> Self { Self::Comparison(e) } }
impl From<observed_reader_sessions::AccessError> for AccessError {
    fn from(e: observed_reader_sessions::AccessError) -> Self { Self::ObservedReader(e) }
}
impl From<atlas_sessions::AccessError> for AccessError {
    fn from(e: atlas_sessions::AccessError) -> Self { Self::AtlasStream(e) }
}
impl From<catalog_stream_sessions::AccessError> for AccessError {
    fn from(e: catalog_stream_sessions::AccessError) -> Self { Self::CatalogStream(e) }
}
impl std::fmt::Display for AccessError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unknown => "DESK_HANDLE_UNKNOWN", Self::NotOpen => "DESK_HANDLE_NOT_OPEN",
            Self::AlreadyOpen => "DESK_HANDLE_ALREADY_OPEN", Self::Busy => "DESK_HANDLE_BUSY",
            Self::Capacity => "DESK_HANDLE_CAPACITY", Self::Canceled => "DESK_HANDLE_CANCELED",
            Self::Closed => "DESK_HANDLE_CLOSED", Self::Poisoned => "DESK_HANDLE_POISONED",
            Self::InvalidArgument => "DESK_HANDLE_INVALID_ARGUMENT",
            Self::Desk(e) => return write!(f, "{e}"), Self::Checkpoint(e) => return write!(f, "{e}"),
            Self::Reader(e) => return write!(f, "{e}"), Self::ReaderTransfer(e) => return write!(f, "{e}"),
            Self::Comparison(e) => return write!(f, "{e}"),
            Self::ObservedReader(e) => return write!(f, "{e}"),
            Self::AtlasStream(e) => return write!(f, "{e}"), Self::CatalogStream(e) => return write!(f, "{e}"),
        })
    }
}
impl AccessError {
    fn canceled(self) -> bool {
        match self {
            Self::Canceled | Self::Closed => true,
            Self::Desk(e) => e.is_canceled(), Self::Checkpoint(e) => e.is_canceled(),
            Self::Reader(e) => e.canceled(), Self::ReaderTransfer(e) => e.is_canceled(),
            Self::Comparison(e) => e.is_canceled(), Self::ObservedReader(e) => e.canceled(),
            Self::CatalogStream(e) => e.canceled(),
            Self::AtlasStream(e) => matches!(e, atlas_sessions::AccessError::Canceled | atlas_sessions::AccessError::Closed
                | atlas_sessions::AccessError::Stream(fcb_app::host::atlas_stream_search::AtlasStreamSearchError::Canceled
                    | fcb_app::host::atlas_stream_search::AtlasStreamSearchError::App(fcb_app::AppError::Canceled))),
            _ => false,
        }
    }
    pub(super) fn json(self, handle: u64) -> String {
        use std::fmt::Write;
        let code = self.to_string();
        let code = if code.len() <= 512 { code.as_str() } else { "DESK_DIAGNOSTIC_LIMIT" };
        let mut out = String::with_capacity(4096);
        let _ = write!(out, "{{\"schema\":\"fcb.reading-desk/1\",\"status\":\"error\",\"owner\":\"{handle}\",\"exit_code\":\"{}\",\"error\":{{\"code\":\"", if self.canceled() { 130 } else { 2 });
        for ch in code.chars() {
            match ch {
                '"' => out.push_str("\\\""), '\\' => out.push_str("\\\\"),
                ch if ch <= '\u{1f}' => { let _ = write!(out, "\\u{:04x}", ch as u32); }
                ch => out.push(ch),
            }
        }
        out.push_str("\"}}\n"); out
    }
}

pub(super) enum Command<'a> {
    State,
    Open { expected: u64, attempt: u64, path: &'a Path },
    Apply { expected: u64, attempt: u64, kind: u64, subject: u64,
        start: u64, end: u64, label: &'a str },
    Annotate { expected: u64, attempt: u64, pane: u64, label: &'a str, body: &'a str },
    EditBookmark { expected: u64, attempt: u64, bookmark: u64, label: &'a str, body: &'a str },
    ObservedPassage { expected: u64, passage: u64 },
    EditObservedPassage { expected: u64, attempt: u64, passage: u64, sequence: u64,
        label: &'a str, body: &'a str },
    ForgetObservedPassage { expected: u64, attempt: u64, passage: u64, sequence: u64 },
    ObservedPassageCopies { expected: u64, passage: u64, sequence: u64, pane: u64,
        start: u64, max_work: u64 },
    ReattachObservedPassageRange { expected: u64, attempt: u64, passage: u64,
        sequence: u64, pane: u64, file: u64, revision: u64, start: u64, end: u64 },
    BookmarkCopies { expected: u64, bookmark: u64, sequence: u64, pane: u64, start: u64, max_work: u64 },
    SuggestReattachment { expected: u64, bookmark: u64, sequence: u64, pane: u64,
        max_work: u64, max_edits: usize },
    ReattachRange { expected: u64, attempt: u64, bookmark: u64, sequence: u64, pane: u64,
        file: u64, revision: u64, start: u64, end: u64 },
    Window { expected: u64, pane: u64, offset: u64, bytes: usize },
    FindCaptures { expected: u64, generation: u64, needle: &'a str,
        max_matches: usize, max_scan_bytes: u64, options: DeskFindOptions },
    FindCaptureRegex { expected: u64, generation: u64, pattern: &'a str,
        max_matches: usize, max_scan_bytes: u64, count_all_matches: bool, start_after: u64 },
    NextCaptureMatches { expected: u64, accepted_generation: u64, generation: u64 },
    ActivateCaptureHit { expected: u64, attempt: u64, generation: u64, index: usize },
    ClearCaptureQuery { expected: u64, generation: u64 },
    FindPassages { expected: u64, generation: u64, needle: &'a str,
        max_matches: usize, max_scan_bytes: u64, start_after: u64, case_sensitive: bool },
    FindPassageBytes { expected: u64, generation: u64, needle: &'a [u8],
        max_matches: usize, max_scan_bytes: u64, start_after: u64 },
    NextPassageMatches { expected: u64, accepted_generation: u64, generation: u64 },
    ReadPassageHit { expected: u64, generation: u64, index: usize },
    ClearPassageQuery { expected: u64, generation: u64 },
    Restore { expected: u64, attempt: u64, path: &'a Path },
}

struct Permit(Arc<AtomicUsize>);
impl Drop for Permit { fn drop(&mut self) { self.0.fetch_sub(1, Ordering::AcqRel); } }
struct Cell {
    id: u64, closed: AtomicBool, epoch: AtomicU64, state: Mutex<Option<DeskSession>>,
    _lease: ResourceLease,
    _permit: Permit,
}
impl Cell {
    fn validate(&self, epoch: u64) -> Result<(), AccessError> {
        if self.closed.load(Ordering::Acquire) { Err(AccessError::Closed) }
        else if self.epoch.load(Ordering::Acquire) != epoch { Err(AccessError::Canceled) }
        else { Ok(()) }
    }
}
pub(super) struct DeskSessions {
    cells: Mutex<[Option<Arc<Cell>>; MAX_DESK_SESSIONS]>,
    live: Arc<AtomicUsize>, budget: ResourceBudget,
}
impl DeskSessions {
    pub(super) fn new() -> Self {
        Self { cells: Mutex::new(std::array::from_fn(|_| None)), live: Arc::new(AtomicUsize::new(0)),
            budget: fcb_app::managed_budget(ArenaOwnerId::new(1).expect("registry owner"),
                ByteLength::new(64 * 1024)).expect("constant registry budget") }
    }
    /// Admit an empty slot without source I/O or desk construction. The global
    /// allocator prevents a desk handle from aliasing a reader or atlas handle.
    pub(super) fn create(&self) -> Result<u64, AccessError> {
        let mut cells = lock(&self.cells)?;
        let position = cells.iter().position(Option::is_none).ok_or(AccessError::Capacity)?;
        if self.live.load(Ordering::Acquire) >= MAX_DESK_SESSIONS { return Err(AccessError::Capacity); }
        self.live.fetch_add(1, Ordering::AcqRel);
        let permit = Permit(Arc::clone(&self.live));
        let id = reader_sessions::fresh_handle()?;
        let lease = self.budget.try_reserve_managed(ArenaOwnerId::new(1).expect("registry owner"),
            ResourceAllocationId::new(id).map_err(|_| AccessError::Capacity)?,
            ByteLength::new((size_of::<Cell>() + 256) as u64)).map_err(|_| AccessError::Capacity)?;
        cells[position] = Some(Arc::new(Cell { id, closed: AtomicBool::new(false), epoch: AtomicU64::new(1),
            state: Mutex::new(None), _lease: lease, _permit: permit }));
        Ok(id)
    }
    fn get(&self, handle: u64) -> Result<Arc<Cell>, AccessError> {
        let cells = lock(&self.cells)?;
        cells.iter().flatten().find(|cell| cell.id == handle).cloned().ok_or(AccessError::Unknown)
    }
    pub(super) fn start(&self, handle: u64, mut canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        let cell = self.get(handle)?;
        let epoch = cell.epoch.load(Ordering::Acquire);
        let mut state = lock(&cell.state)?;
        cell.validate(epoch)?;
        if state.is_some() { return Err(AccessError::AlreadyOpen); }
        let owner = ArenaOwnerId::new(handle).map_err(|_| AccessError::InvalidArgument)?;
        let mut candidate = DeskSession::new(owner, DeskLimits::default())?;
        let mut stop = || cell.validate(epoch).is_err() || canceled();
        let reply = candidate.state(&mut stop)?;
        if stop() { return Err(AccessError::Canceled); }
        *state = Some(candidate);
        Ok(reply)
    }
    fn with_session<T>(&self, handle: u64, mut canceled: impl FnMut() -> bool,
        work: impl FnOnce(&mut DeskSession, &mut dyn FnMut() -> bool) -> Result<T, AccessError>) -> Result<T, AccessError> {
        let cell = self.get(handle)?;
        let epoch = cell.epoch.load(Ordering::Acquire);
        let mut state = lock(&cell.state)?;
        cell.validate(epoch)?;
        let desk = state.as_mut().ok_or(AccessError::NotOpen)?;
        let mut stop = || cell.validate(epoch).is_err() || canceled();
        let result = work(desk, &mut stop);
        // A canceled response cannot roll back a published mutation. Native
        // callers reconcile state and last_attempt instead of replaying intent.
        cell.validate(epoch)?;
        result
    }
    pub(super) fn execute(&self, handle: u64, command: Command<'_>, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, AccessError> {
        self.dispatch(handle, command, &mut canceled)
    }

    // Share one command tree across the distinct callback types of C entry points.
    fn dispatch(&self, handle: u64, command: Command<'_>, canceled: &mut dyn FnMut() -> bool)
        -> Result<HostResponse, AccessError> {
        self.with_session(handle, canceled, |desk, stop| {
            match command {
                Command::State => return Ok(desk.state(&mut *stop)?),
                Command::FindCaptures { expected, generation, needle, max_matches, max_scan_bytes, options } => {
                    return Ok(desk.search_open_captures(expected, generation, needle,
                        max_matches, max_scan_bytes, options, &mut *stop)?);
                }
                Command::FindCaptureRegex { expected, generation, pattern, max_matches,
                    max_scan_bytes, count_all_matches, start_after } => {
                    return Ok(desk.search_open_captures_regex(expected, generation, pattern,
                        max_matches, max_scan_bytes, count_all_matches, start_after, &mut *stop)?);
                }
                Command::NextCaptureMatches { expected, accepted_generation, generation } => {
                    return Ok(desk.next_open_capture_matches(expected, accepted_generation,
                        generation, &mut *stop)?);
                }
                Command::ActivateCaptureHit { expected, attempt, generation, index } => {
                    desk.activate_open_capture_hit(expected, attempt, generation, index, &mut *stop)?;
                }
                Command::ClearCaptureQuery { expected, generation } => {
                    return Ok(desk.clear_open_capture_query(expected, generation, &mut *stop)?);
                }
                Command::FindPassages { expected, generation, needle, max_matches,
                    max_scan_bytes, start_after, case_sensitive } => {
                    return Ok(desk.search_kept_passages(expected, generation, needle,
                        max_matches, max_scan_bytes, start_after, case_sensitive, &mut *stop)?);
                }
                Command::FindPassageBytes { expected, generation, needle, max_matches,
                    max_scan_bytes, start_after } => {
                    return Ok(desk.search_kept_passages_bytes(expected, generation, needle,
                        max_matches, max_scan_bytes, start_after, &mut *stop)?);
                }
                Command::NextPassageMatches { expected, accepted_generation, generation } => {
                    return Ok(desk.next_kept_passage_matches(expected, accepted_generation,
                        generation, &mut *stop)?);
                }
                Command::ReadPassageHit { expected, generation, index } => {
                    return Ok(desk.read_kept_passage_hit(expected, generation, index, &mut *stop)?);
                }
                Command::ClearPassageQuery { expected, generation } => {
                    return Ok(desk.clear_kept_passage_query(expected, generation, &mut *stop)?);
                }
                Command::ObservedPassage { expected, passage } => {
                    return Ok(desk.observed_passage(expected, passage, &mut *stop)?);
                }
                Command::EditObservedPassage { expected, attempt, passage, sequence, label, body } => {
                    validate_note(label, body)?;
                    desk.edit_observed_passage(expected, attempt, passage, sequence, label, body, &mut *stop)?;
                }
                Command::ForgetObservedPassage { expected, attempt, passage, sequence } => {
                    desk.forget_observed_passage(expected, attempt, passage, sequence, &mut *stop)?;
                }
                Command::ObservedPassageCopies { expected, passage, sequence, pane, start, max_work } => {
                    let pane = desk.model().pane_id(pane).map_err(DeskSessionError::from)?;
                    return Ok(desk.observed_passage_copies(expected, passage, sequence,
                        pane, start, max_work, &mut *stop)?);
                }
                Command::ReattachObservedPassageRange {
                    expected, attempt, passage, sequence, pane, file, revision, start, end,
                } => {
                    let owner = desk.model().owner();
                    let pane = desk.model().pane_id(pane).map_err(DeskSessionError::from)?;
                    let file = FileId::new(owner, file).map_err(|_| AccessError::InvalidArgument)?;
                    let revision = SourceRevision::new(owner, revision).map_err(|_| AccessError::InvalidArgument)?;
                    desk.reattach_observed_passage_range(expected, attempt, passage, sequence,
                        pane, file, revision, range(start, end)?, &mut *stop)?;
                }
                Command::Open { expected, attempt, path } => { desk.open_file(expected, attempt, path, &mut *stop)?; }
                Command::Restore { expected, attempt, path } => { desk.restore_checkpoint_file(expected, attempt, path, &mut *stop)?; }
                Command::Annotate { expected, attempt, pane, label, body } => {
                    validate_note(label, body)?;
                    let pane = desk.model().pane_id(pane).map_err(DeskSessionError::from)?;
                    desk.apply(expected, attempt, DeskCommand::Annotate {
                        pane, label: label.to_owned(), body: body.to_owned(),
                    }, &mut *stop)?;
                }
                Command::EditBookmark { expected, attempt, bookmark, label, body } => {
                    validate_note(label, body)?;
                    desk.apply(expected, attempt, DeskCommand::EditBookmark {
                        bookmark, label: label.to_owned(), body: body.to_owned(),
                    }, &mut *stop)?;
                }
                Command::BookmarkCopies { expected, bookmark, sequence, pane, start, max_work } => {
                    let pane = desk.model().pane_id(pane).map_err(DeskSessionError::from)?;
                    return Ok(desk.bookmark_copies(expected, bookmark, sequence, pane, start, max_work, &mut *stop)?);
                }
                Command::SuggestReattachment { expected, bookmark, sequence, pane, max_work, max_edits } => {
                    let pane = desk.model().pane_id(pane).map_err(DeskSessionError::from)?;
                    return Ok(desk.suggest_bookmark_reattachment(expected, bookmark, sequence, pane,
                        DeskComparisonLimits { max_source_bytes: 4 * 1024 * 1024,
                            max_work, max_edit_distance: max_edits }, &mut *stop)?);
                }
                Command::ReattachRange { expected, attempt, bookmark, sequence, pane, file, revision, start, end } => {
                    let owner = desk.model().owner();
                    let pane = desk.model().pane_id(pane).map_err(DeskSessionError::from)?;
                    let file = FileId::new(owner, file).map_err(|_| AccessError::InvalidArgument)?;
                    let revision = SourceRevision::new(owner, revision).map_err(|_| AccessError::InvalidArgument)?;
                    desk.apply(expected, attempt, DeskCommand::ReattachBookmarkRange {
                        bookmark, expected_update_sequence: sequence, pane, file, revision,
                        selection: range(start, end)?,
                    }, &mut *stop)?;
                }
                Command::Window { expected, pane, offset, bytes } => {
                    if !(4..=64 * 1024).contains(&bytes) { return Err(AccessError::InvalidArgument); }
                    let pane = desk.model().pane_id(pane).map_err(DeskSessionError::from)?;
                    return Ok(desk.window(expected, pane, Some(ReadingTarget::Byte(ByteOffset::new(offset))),
                        ReadingWindowOptions { max_bytes: bytes, max_lines: 1024 }, &mut *stop)?);
                }
                Command::Apply { expected, attempt, kind, subject, start, end, label } => {
                    let pane = || desk.model().pane_id(subject).map_err(DeskSessionError::from);
                    let command = match kind {
                        0 => DeskCommand::Focus(pane()?),
                        1 => DeskCommand::Navigate { pane: pane()?, offset: start, selection: None },
                        2 => DeskCommand::Navigate { pane: pane()?, offset: start, selection: Some(range(start, end)?) },
                        3 => {
                            if label.is_empty() || label.len() > 256 { return Err(AccessError::InvalidArgument); }
                            DeskCommand::Bookmark { pane: pane()?, label: label.to_owned() }
                        }
                        4 => DeskCommand::RecallBookmark(subject), 5 => DeskCommand::ForgetBookmark(subject),
                        6 => DeskCommand::Pin { pane: pane()?, pinned: true },
                        7 => DeskCommand::Pin { pane: pane()?, pinned: false },
                        8 => DeskCommand::Close(pane()?), 9 => DeskCommand::Back, 10 => DeskCommand::Forward,
                        11 => DeskCommand::ClearHistory,
                        // This explicit mapping uses two independently captured ranges.
                        // A note sequence is not a byte endpoint for this command.
                        12 => DeskCommand::ReattachBookmark { bookmark: subject,
                            pane: desk.model().pane_id(start).map_err(DeskSessionError::from)?,
                            expected_update_sequence: end },
                        _ => return Err(AccessError::InvalidArgument),
                    };
                    desk.apply(expected, attempt, command, &mut *stop)?;
                }
            }
            Ok(desk.state(&mut *stop)?)
        })
    }
    /// Explicit original-source transfer; no UI text/hex roundtrip or live path
    /// lookup. Receiving IDs are allocated by DeskSession, never copied from a
    /// foreign owner. Both registries use try_lock and retain cells until drain.
    pub(super) fn import_reader(&self, handle: u64, readers: &ReaderSessions, reader: u64,
        expected: u64, attempt: u64, start: u64, end: u64, canceled: impl FnMut() -> bool)
        -> Result<HostResponse, AccessError> {
        let selected = range(start, end)?;
        self.with_session(handle, canceled, |desk, desk_stop| {
            readers.with_retained(reader, |source, source_stop| {
                let capture = source.capture();
                let origin = ImportedSourceId { file: capture.request().file(), revision: capture.request().revision() };
                let label = fcb::source::RawPath::from_path(source.path()).display_escaped().to_string();
                desk.import_source(expected, attempt, origin, &label, capture.bytes(), start, Some(selected), &mut *source_stop)?;
                Ok(desk.state(&mut *source_stop)?)
            }, &mut *desk_stop)
        })
    }
    /// Save only a bounded selection from a complete immutable reader. The
    /// reader admits its excerpt before copying; both handle epochs cover
    /// preparation, publication and response delivery. No source path is read.
    pub(super) fn import_reader_passage(&self, handle: u64, readers: &ReaderSessions, reader: u64,
        expected: u64, attempt: u64, start: u64, end: u64, canceled: impl FnMut() -> bool)
        -> Result<HostResponse, AccessError> {
        let selected = range(start, end)?;
        self.with_session(handle, canceled, |desk, desk_stop| {
            readers.with_retained_mut(reader, |source, source_stop| {
                let passage = source.retained_passage(selected, &mut *source_stop)
                    .map_err(reader_sessions::AccessError::from)?;
                desk.import_reader_passage(expected, attempt, &passage, &mut *source_stop)?;
                Ok(desk.state(&mut *source_stop)?)
            }, &mut *desk_stop)
        })
    }
    /// Keep original bytes from a complete retained reader under both handle
    /// epochs. The existing passage capability supplies a bounded captured
    /// extent; the byte API never applies decoded-text endpoint requirements.
    pub(super) fn import_reader_byte_passage(&self, handle: u64, readers: &ReaderSessions, reader: u64,
        expected: u64, attempt: u64, start: u64, end: u64, canceled: impl FnMut() -> bool)
        -> Result<HostResponse, AccessError> {
        let selected = range(start, end)?;
        self.with_session(handle, canceled, |desk, desk_stop| {
            readers.with_retained_mut(reader, |source, source_stop| {
                let passage = source.retained_passage(selected, &mut *source_stop)
                    .map_err(reader_sessions::AccessError::from)?;
                desk.import_reader_byte_passage(expected, attempt, &passage, &mut *source_stop)?;
                Ok(desk.state(&mut *source_stop)?)
            }, &mut *desk_stop)
        })
    }
    /// Retain selected observed bytes without treating an extent as a complete
    /// capture. The source handle supplies provenance, decoder and exact data;
    /// no caller-provided display text or pathname authorizes this transfer.
    pub(super) fn import_observation(&self, handle: u64, readers: &ObservedReaderSessions,
        reader: u64, expected: u64, attempt: u64, observation: u64, start: u64, end: u64,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        let selected = range(start, end)?;
        self.with_session(handle, canceled, |desk, desk_stop| {
            readers.with_retained(reader, |source, source_stop| {
                desk.import_observation(expected, attempt, source, observation, selected, &mut *source_stop)?;
                Ok(desk.state(&mut *source_stop)?)
            }, &mut *desk_stop)
        })
    }
    /// Keep an explicit byte selection under both handle epochs. The source
    /// validates its accepted byte window without decoding or reading again.
    pub(super) fn import_observation_bytes(&self, handle: u64, readers: &ObservedReaderSessions,
        reader: u64, expected: u64, attempt: u64, observation: u64, start: u64, end: u64,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        let selected = range(start, end)?;
        self.with_session(handle, canceled, |desk, desk_stop| {
            readers.with_retained(reader, |source, source_stop| {
                desk.import_observation_bytes(expected, attempt, source, observation, selected, &mut *source_stop)?;
                Ok(desk.state(&mut *source_stop)?)
            }, &mut *desk_stop)
        })
    }
    /// Preserve a frozen-atlas search excerpt under its accepted query owner.
    pub(super) fn import_atlas_stream_excerpt(&self, handle: u64, streams: &atlas_sessions::AtlasSessions,
        stream: u64, expected: u64, attempt: u64, generation: u64, position: usize,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        self.import_atlas_stream_excerpt_kind(handle, streams, stream, expected, attempt, generation, position, false, canceled)
    }
    pub(super) fn import_atlas_stream_byte_excerpt(&self, handle: u64, streams: &atlas_sessions::AtlasSessions,
        stream: u64, expected: u64, attempt: u64, generation: u64, position: usize,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        self.import_atlas_stream_excerpt_kind(handle, streams, stream, expected, attempt, generation, position, true, canceled)
    }
    fn import_atlas_stream_excerpt_kind(&self, handle: u64, streams: &atlas_sessions::AtlasSessions,
        stream: u64, expected: u64, attempt: u64, generation: u64, position: usize, original_bytes: bool,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        self.with_session(handle, canceled, |desk, desk_stop| {
            streams.with_retained_stream(stream, |source, atlas, source_stop| {
                let excerpt = if original_bytes {
                    source.retained_byte_excerpt(atlas, generation, position, &mut *source_stop)
                } else { source.retained_excerpt(atlas, generation, position, &mut *source_stop) }
                .map_err(atlas_sessions::AccessError::from)?;
                if original_bytes { desk.import_search_byte_excerpt(expected, attempt, &excerpt, &mut *source_stop)?; }
                else { desk.import_search_excerpt(expected, attempt, &excerpt, &mut *source_stop)?; }
                Ok(desk.state(&mut *source_stop)?)
            }, &mut *desk_stop)
        })
    }

    /// Progressive queries also bind the publication revision: a row from an
    /// earlier advance cannot silently select a newer result at the same index.
    pub(super) fn import_catalog_stream_excerpt(&self, handle: u64,
        streams: &catalog_stream_sessions::CatalogStreamSessions, stream: u64,
        expected: u64, attempt: u64, generation: u64, revision: u64, position: usize,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        self.import_catalog_stream_excerpt_kind(handle, streams, stream, expected, attempt, generation, revision, position, false, canceled)
    }
    pub(super) fn import_catalog_stream_byte_excerpt(&self, handle: u64,
        streams: &catalog_stream_sessions::CatalogStreamSessions, stream: u64,
        expected: u64, attempt: u64, generation: u64, revision: u64, position: usize,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        self.import_catalog_stream_excerpt_kind(handle, streams, stream, expected, attempt, generation, revision, position, true, canceled)
    }
    fn import_catalog_stream_excerpt_kind(&self, handle: u64,
        streams: &catalog_stream_sessions::CatalogStreamSessions, stream: u64,
        expected: u64, attempt: u64, generation: u64, revision: u64, position: usize, original_bytes: bool,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        self.with_session(handle, canceled, |desk, desk_stop| {
            streams.with_retained(stream, |source, source_stop| {
                let excerpt = if original_bytes {
                    source.retained_byte_excerpt(generation, revision, position, &mut *source_stop)
                } else { source.retained_excerpt(generation, revision, position, &mut *source_stop) }
                .map_err(catalog_stream_sessions::AccessError::from)?;
                if original_bytes { desk.import_search_byte_excerpt(expected, attempt, &excerpt, &mut *source_stop)?; }
                else { desk.import_search_excerpt(expected, attempt, &excerpt, &mut *source_stop)?; }
                Ok(desk.state(&mut *source_stop)?)
            }, &mut *desk_stop)
        })
    }

    /// Open a desk pane through the same retained reader registry used by file,
    /// search and pinned readers. The destination must already be admitted and
    /// empty. Source and destination cells survive the complete worker call;
    /// both epochs revoke delivery, and try_lock avoids reciprocal-transfer
    /// deadlock. Only a complete source-bound receipt publishes the destination.
    pub(super) fn open_reader(&self, handle: u64, readers: &ReaderSessions,
        expected: u64, pane: u64, destination: u64, canceled: impl FnMut() -> bool)
        -> Result<HostResponse, AccessError> {
        self.with_session(handle, canceled, |desk, desk_stop| {
            let pane = desk.model().pane_id(pane).map_err(DeskSessionError::from)?;
            readers.initialize_prepared(destination, |owner, reader_stop| -> Result<_, AccessError> {
                Ok(desk.open_reader(expected, pane, owner, &mut *reader_stop)?)
            }, &mut *desk_stop)
        })
    }
    /// Preserve the authoritative write receipt even if cancel/close races its
    /// completion. A filesystem effect is never translated into a generic
    /// canceled/no-effect result by a final registry epoch check.
    pub(super) fn save(&self, handle: u64, expected: u64, path: &Path, max_source_bytes: u64,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        let cell = self.get(handle)?;
        let epoch = cell.epoch.load(Ordering::Acquire);
        let mut state = lock(&cell.state)?;
        cell.validate(epoch)?;
        let desk = state.as_mut().ok_or(AccessError::NotOpen)?;
        let outcome = desk.save_checkpoint(expected, path, max_source_bytes,
            || cell.validate(epoch).is_err() || canceled());
        Ok(desk.checkpoint_save_response(&outcome)?)
    }
    /// Export is a write operation too: retain its exact terminal receipt when
    /// cancellation or close races publication, without a final epoch filter.
    pub(super) fn export(&self, handle: u64, expected: u64, path: &Path,
        limits: fcb_app::host::desk::export::DeskSourcePackLimits,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        let cell = self.get(handle)?;
        let epoch = cell.epoch.load(Ordering::Acquire);
        let mut state = lock(&cell.state)?;
        cell.validate(epoch)?;
        let desk = state.as_mut().ok_or(AccessError::NotOpen)?;
        let outcome = desk.export_source_pack(expected, path, limits,
            || cell.validate(epoch).is_err() || canceled());
        Ok(desk.source_pack_response(&outcome)?)
    }
    pub(super) fn cancel(&self, handle: u64) -> Result<(), AccessError> {
        let cell = self.get(handle)?;
        if cell.epoch.fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_add(1)).is_err() {
            cell.closed.store(true, Ordering::Release); return Err(AccessError::Closed);
        }
        Ok(())
    }
    pub(super) fn close(&self, handle: u64) -> Result<(), AccessError> {
        let removed = {
            let mut cells = lock(&self.cells)?;
            let position = cells.iter().position(|c| c.as_ref().is_some_and(|c| c.id == handle)).ok_or(AccessError::Unknown)?;
            let cell = cells[position].take().ok_or(AccessError::Unknown)?;
            cell.closed.store(true, Ordering::Release); cell
        };
        drop(removed); Ok(())
    }
}
fn range(start: u64, end: u64) -> Result<ByteRange, AccessError> {
    ByteRange::new(ByteOffset::new(start), ByteOffset::new(end)).map_err(|_| AccessError::InvalidArgument)
}
fn validate_note(label: &str, body: &str) -> Result<(), AccessError> {
    // Bound caller-to-command allocation before copying. The shared desk owns
    // exact text, stable IDs, accepted attempts and all subsequent source pins.
    if label.is_empty() || label.len() > MAX_BOOKMARK_LABEL_BYTES {
        return Err(DeskSessionError::from(DeskError::InvalidLabel).into());
    }
    if body.len() > MAX_ANNOTATION_BODY_BYTES {
        return Err(DeskSessionError::from(DeskError::InvalidBody).into());
    }
    Ok(())
}
fn lock<T>(mutex: &Mutex<T>) -> Result<MutexGuard<'_, T>, AccessError> {
    mutex.try_lock().map_err(|e| match e { TryLockError::WouldBlock => AccessError::Busy,
        TryLockError::Poisoned(_) => AccessError::Poisoned })
}

#[cfg(all(test, unix))]
#[path = "desk_sessions_tests.rs"]
mod tests;

#[cfg(all(test, unix))]
#[path = "desk_reader_sessions_tests.rs"]
mod reader_tests;

#[cfg(all(test, unix))]
#[path = "desk_annotations_sessions_tests.rs"]
mod annotation_tests;

#[cfg(all(test, unix))]
#[path = "desk_observed_sessions_tests.rs"]
mod observed_tests;

#[cfg(all(test, unix))]
#[path = "desk_passage_find_sessions_tests.rs"]
mod passage_find_tests;
