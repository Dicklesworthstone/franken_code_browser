#![forbid(unsafe_code)]

//! Bounded ownership for observed-range readers. No source policy or decoder
//! lives here. A source operation holds its cell, but never the registry lock.
//! Closing retires authority immediately and keeps the permit until work drains.

use std::{mem::size_of, path::Path, sync::{Arc, Mutex, MutexGuard, TryLockError,
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering}}};
use fcb_app::host::{HostResponse, observed_reader::{ObservedReaderSession,
    ObservedReaderError, ObservedReaderEncoding, ObservedReaderSearchKind,
    ObservedReaderComparisonLimits}, reader::ReaderColumnKind};
use fcb_core::{ArenaOwnerId, ByteLength, ByteRange, ResourceAllocationId, ResourceBudget, ResourceLease};

pub(super) const MAX_SESSIONS: usize = 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum AccessError {
    Unknown, NotOpen, AlreadyOpen, Busy, Capacity, Canceled, Closed,
    Poisoned, IdentityExhausted, InvalidArgument, Reader(ObservedReaderError),
}
impl From<ObservedReaderError> for AccessError {
    fn from(error: ObservedReaderError) -> Self { Self::Reader(error) }
}
impl std::fmt::Display for AccessError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unknown => "OBSERVED_READER_HANDLE_UNKNOWN",
            Self::NotOpen => "OBSERVED_READER_HANDLE_NOT_OPEN",
            Self::AlreadyOpen => "OBSERVED_READER_HANDLE_ALREADY_OPEN",
            Self::Busy => "OBSERVED_READER_HANDLE_BUSY",
            Self::Capacity => "OBSERVED_READER_HANDLE_CAPACITY",
            Self::Canceled => "OBSERVED_READER_HANDLE_CANCELED",
            Self::Closed => "OBSERVED_READER_HANDLE_CLOSED",
            Self::Poisoned => "OBSERVED_READER_HANDLE_POISONED",
            Self::IdentityExhausted => "OBSERVED_READER_HANDLE_IDENTITY_EXHAUSTED",
            Self::InvalidArgument => "OBSERVED_READER_HANDLE_INVALID_ARGUMENT",
            Self::Reader(error) => return write!(f, "{error}"),
        })
    }
}
impl AccessError {
    pub(super) fn canceled(&self) -> bool {
        matches!(self, Self::Canceled | Self::Closed)
            || matches!(self, Self::Reader(error) if error.is_canceled())
    }
    pub(super) fn json(&self, handle: u64) -> String {
        use std::fmt::Write;
        let diagnostic = self.to_string();
        let code = if diagnostic.len() <= 512 { diagnostic.as_str() }
            else { "OBSERVED_READER_ERROR_DIAGNOSTIC_LIMIT" };
        let mut out = String::with_capacity(4096);
        let _ = write!(out, "{{\"schema\":\"fcb.observed-reader/1\",\"status\":\"error\",\"owner\":\"{handle}\",\"exit_code\":\"{}\",\"error\":{{\"code\":\"",
            if self.canceled() { 130 } else { 2 });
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
    Info,
    Window { offset: u64, bytes: usize, encoding: ObservedReaderEncoding },
    Tail { bytes: usize, encoding: ObservedReaderEncoding },
    Lines { first_line: u64, line_count: u64, max_bytes: usize, max_scan_bytes: u64,
        encoding: ObservedReaderEncoding },
    Position { line: u64, column: u64, kind: ReaderColumnKind, max_bytes: usize,
        max_scan_bytes: u64, encoding: ObservedReaderEncoding },
    Retained { observation: u64 },
    Copy { observation: u64, start: u64, end: u64 },
    ResolveSelection { observation: u64, utf8_start: u64, utf8_end: u64 },
    Find { generation: u64, needle: &'a str, encoding: ObservedReaderEncoding,
        max_matches: usize, max_scan_bytes: u64 },
    FindCounted { generation: u64, needle: &'a str, encoding: ObservedReaderEncoding,
        max_matches: usize, max_scan_bytes: u64 },
    FindMatching { generation: u64, needle: &'a str, encoding: ObservedReaderEncoding,
        case_sensitive: bool, count_all_matches: bool, max_matches: usize, max_scan_bytes: u64 },
    FindMode { generation: u64, needle: &'a str, encoding: ObservedReaderEncoding,
        kind: ObservedReaderSearchKind, case_sensitive: bool, count_all_matches: bool,
        max_matches: usize, max_scan_bytes: u64 },
    FindPage { generation: u64, needle: &'a str, encoding: ObservedReaderEncoding,
        kind: ObservedReaderSearchKind, case_sensitive: bool, count_all_matches: bool,
        start_after: u64, max_matches: usize, max_scan_bytes: u64 },
    FindBytesPage { generation: u64, needle: &'a [u8], encoding: ObservedReaderEncoding,
        count_all_matches: bool, start_after: u64, max_matches: usize, max_scan_bytes: u64 },
    FindRegexPage { generation: u64, pattern: &'a str, encoding: ObservedReaderEncoding,
        count_all_matches: bool, start_after: u64, max_matches: usize, max_scan_bytes: u64, max_transitions: u64 },
    SearchHit { generation: u64, position: usize },
    SearchExcerpt { generation: u64, hit_index: usize },
    ObserveHit { generation: u64, hit_index: usize, context_bytes: usize, window_bytes: usize },
}

enum OpenSource<'a> {
    Project { root: &'a Path, relative: &'a [u8] },
    File(&'a Path),
}

struct Permit(Arc<AtomicUsize>);
impl Drop for Permit { fn drop(&mut self) { self.0.fetch_sub(1, Ordering::AcqRel); } }
struct Cell {
    id: u64,
    closed: AtomicBool,
    epoch: AtomicU64,
    state: Mutex<Option<ObservedReaderSession>>,
    _lease: ResourceLease,
    _permit: Permit,
}
const CELL_CHARGE: u64 = (size_of::<Cell>() + 256) as u64;
impl Cell {
    fn validate(&self, epoch: u64) -> Result<(), AccessError> {
        if self.closed.load(Ordering::Acquire) { Err(AccessError::Closed) }
        else if self.epoch.load(Ordering::Acquire) != epoch { Err(AccessError::Canceled) }
        else { Ok(()) }
    }
}

pub(super) struct ObservedReaderSessions {
    cells: Mutex<[Option<Arc<Cell>>; MAX_SESSIONS]>,
    live: Arc<AtomicUsize>,
    budget: ResourceBudget,
}
impl ObservedReaderSessions {
    pub(super) fn new() -> Self {
        Self { cells: Mutex::new(std::array::from_fn(|_| None)),
            live: Arc::new(AtomicUsize::new(0)),
            budget: fcb_app::managed_budget(ArenaOwnerId::new(1).expect("registry owner"),
                ByteLength::new(MAX_SESSIONS as u64 * CELL_CHARGE)).expect("bounded registry") }
    }
    pub(super) fn create(&self) -> Result<u64, AccessError> {
        let mut cells = lock(&self.cells)?;
        let position = cells.iter().position(Option::is_none).ok_or(AccessError::Capacity)?;
        if self.live.load(Ordering::Acquire) >= MAX_SESSIONS { return Err(AccessError::Capacity); }
        self.live.fetch_add(1, Ordering::AcqRel);
        let permit = Permit(Arc::clone(&self.live));
        // Share the identity allocator with complete readers, catalog and atlas
        // handles. Different reader kinds cannot accidentally alias an owner.
        let id = super::reader_sessions::fresh_handle().map_err(|_| AccessError::IdentityExhausted)?;
        let lease = self.budget.try_reserve_managed(ArenaOwnerId::new(1).expect("registry owner"),
            ResourceAllocationId::new(id).map_err(|_| AccessError::IdentityExhausted)?,
            ByteLength::new(CELL_CHARGE)).map_err(|_| AccessError::Capacity)?;
        cells[position] = Some(Arc::new(Cell { id, closed: AtomicBool::new(false),
            epoch: AtomicU64::new(1), state: Mutex::new(None), _lease: lease, _permit: permit }));
        Ok(id)
    }
    fn get(&self, handle: u64) -> Result<Arc<Cell>, AccessError> {
        lock(&self.cells)?.iter().flatten().find(|cell| cell.id == handle)
            .cloned().ok_or(AccessError::Unknown)
    }
    pub(super) fn open(&self, handle: u64, root: &Path, relative: &[u8],
        canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        self.open_source(handle, OpenSource::Project { root, relative }, canceled)
    }
    pub(super) fn open_file(&self, handle: u64, absolute_path: &Path,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        self.open_source(handle, OpenSource::File(absolute_path), canceled)
    }
    fn open_source(&self, handle: u64, source: OpenSource<'_>,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        let cell = self.get(handle)?;
        let epoch = cell.epoch.load(Ordering::Acquire);
        let mut state = lock(&cell.state)?;
        cell.validate(epoch)?;
        if state.is_some() { return Err(AccessError::AlreadyOpen); }
        let mut stop = || cell.validate(epoch).is_err() || canceled();
        let owner = ArenaOwnerId::new(handle).map_err(|_| AccessError::IdentityExhausted)?;
        let mut candidate = match source {
            OpenSource::Project { root, relative } => ObservedReaderSession::open(owner, root, relative, &mut stop)?,
            OpenSource::File(path) => ObservedReaderSession::open_file(owner, path, &mut stop)?,
        };
        let response = candidate.info(&mut stop)?;
        if stop() { return Err(AccessError::Canceled); }
        *state = Some(candidate);
        if let Err(error) = cell.validate(epoch) {
            // A concurrent cancel can win after the last poll but before the
            // state move. An undelivered open must leave its handle empty.
            *state = None;
            return Err(error);
        }
        Ok(response)
    }
    pub(super) fn execute(&self, handle: u64, command: Command<'_>,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        self.dispatch(handle, command, &mut canceled)
    }

    // Share one command tree across the distinct callback types of C entry points.
    fn dispatch(&self, handle: u64, command: Command<'_>,
        canceled: &mut dyn FnMut() -> bool) -> Result<HostResponse, AccessError> {
        let cell = self.get(handle)?;
        let epoch = cell.epoch.load(Ordering::Acquire);
        let mut state = lock(&cell.state)?;
        cell.validate(epoch)?;
        let reader = state.as_mut().ok_or(AccessError::NotOpen)?;
        let mut stop = || cell.validate(epoch).is_err() || canceled();
        let result = match command {
            Command::Info => reader.info(&mut stop),
            Command::Window { offset, bytes, encoding } => reader.read_window(offset, bytes, encoding, &mut stop),
            Command::Tail { bytes, encoding } => reader.read_tail(bytes, encoding, &mut stop),
            Command::Lines { first_line, line_count, max_bytes, max_scan_bytes, encoding } =>
                reader.read_lines(first_line, line_count, max_bytes, max_scan_bytes, encoding, &mut stop),
            Command::Position { line, column, kind, max_bytes, max_scan_bytes, encoding } =>
                reader.read_position(line, column, kind, max_bytes, max_scan_bytes, encoding, &mut stop),
            Command::Retained { observation } => reader.retained_window(observation, &mut stop),
            Command::Copy { observation, start, end } => reader.copy_range(observation, start, end, &mut stop),
            Command::ResolveSelection { observation, utf8_start, utf8_end } =>
                reader.resolve_selection(observation, utf8_start, utf8_end, &mut stop),
            Command::Find { generation, needle, encoding, max_matches, max_scan_bytes } =>
                reader.search(generation, needle, encoding, max_matches, max_scan_bytes, &mut stop),
            Command::FindCounted { generation, needle, encoding, max_matches, max_scan_bytes } =>
                reader.search_counted(generation, needle, encoding, max_matches, max_scan_bytes, &mut stop),
            Command::FindMatching { generation, needle, encoding, case_sensitive, count_all_matches, max_matches, max_scan_bytes } =>
                reader.find_matching(generation, needle, encoding, case_sensitive, count_all_matches, max_matches, max_scan_bytes, &mut stop),
            Command::FindMode { generation, needle, encoding, kind, case_sensitive, count_all_matches, max_matches, max_scan_bytes } =>
                reader.find_with_kind(generation, needle, encoding, kind, case_sensitive,
                    count_all_matches, max_matches, max_scan_bytes, &mut stop),
            Command::FindPage { generation, needle, encoding, kind, case_sensitive, count_all_matches,
                start_after, max_matches, max_scan_bytes } =>
                reader.find_page(generation, needle, encoding, kind, case_sensitive,
                    count_all_matches, start_after, max_matches, max_scan_bytes, &mut stop),
            Command::FindBytesPage { generation, needle, encoding, count_all_matches,
                start_after, max_matches, max_scan_bytes } =>
                reader.find_bytes_page(generation, needle, encoding, count_all_matches,
                    start_after, max_matches, max_scan_bytes, &mut stop),
            Command::FindRegexPage { generation, pattern, encoding, count_all_matches,
                start_after, max_matches, max_scan_bytes, max_transitions } =>
                reader.find_regex_page(generation, pattern, encoding, count_all_matches,
                    start_after, max_matches, max_scan_bytes, max_transitions, &mut stop),
            Command::SearchHit { generation, position } => reader.search_hit(generation, position, &mut stop),
            Command::SearchExcerpt { generation, hit_index } => reader.open_search_excerpt(generation, hit_index, &mut stop),
            Command::ObserveHit { generation, hit_index, context_bytes, window_bytes } =>
                reader.observe_hit(generation, hit_index, context_bytes, window_bytes, &mut stop),
        };
        cell.validate(epoch)?;
        result.map_err(AccessError::from)
    }
    /// Compare two distinct retained observation owners. Lock in numeric owner
    /// order, using try-lock only: reciprocal requests never wait or deadlock.
    /// Both cells and their permits remain alive through response construction;
    /// no registry lock, source I/O, or observation replacement occurs here.
    pub(super) fn compare_ranges(&self, before: u64, before_observation: u64, before_range: ByteRange,
        after: u64, after_observation: u64, after_range: ByteRange, generation: u64,
        limits: ObservedReaderComparisonLimits, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, AccessError> {
        if before == after { return Err(AccessError::InvalidArgument); }
        let before_cell = self.get(before)?;
        let after_cell = self.get(after)?;
        let before_epoch = before_cell.epoch.load(Ordering::Acquire);
        let after_epoch = after_cell.epoch.load(Ordering::Acquire);
        let (first, second) = if before < after {
            (&before_cell, &after_cell)
        } else { (&after_cell, &before_cell) };
        let mut first_state = lock(&first.state)?;
        let mut second_state = lock(&second.state)?;
        before_cell.validate(before_epoch)?;
        after_cell.validate(after_epoch)?;
        let (before_reader, after_reader) = if before < after {
            (first_state.as_mut().ok_or(AccessError::NotOpen)?,
                second_state.as_ref().ok_or(AccessError::NotOpen)?)
        } else {
            (second_state.as_mut().ok_or(AccessError::NotOpen)?,
                first_state.as_ref().ok_or(AccessError::NotOpen)?)
        };
        let id = super::reader_sessions::fresh_handle().map_err(|_| AccessError::IdentityExhausted)?;
        let owner = ArenaOwnerId::new(id).map_err(|_| AccessError::IdentityExhausted)?;
        let mut stop = || before_cell.validate(before_epoch).is_err()
            || after_cell.validate(after_epoch).is_err() || canceled();
        let result = before_reader.compare_retained_ranges(before_observation, before_range,
            after_reader, after_observation, after_range, owner, generation, limits, &mut stop);
        // Poll the caller before the final epoch checks: a callback may itself
        // retire either owner while returning false. No stale receipt escapes.
        let user_canceled = canceled();
        before_cell.validate(before_epoch)?;
        after_cell.validate(after_epoch)?;
        if user_canceled { return Err(AccessError::Canceled); }
        result.map_err(AccessError::from)
    }

    /// Stream a fresh observation of the admitted file to one chosen NEW
    /// destination. The cell, source grant and admission permit survive until
    /// the writer returns; no registry lock encloses source or destination I/O.
    /// Terminal write effects must survive late cancellation and source close.
    pub(super) fn export_range(&self, handle: u64, start: u64, end: u64,
        destination: &Path, mut canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        let cell = self.get(handle)?;
        let epoch = cell.epoch.load(Ordering::Acquire);
        let mut state = lock(&cell.state)?;
        cell.validate(epoch)?;
        let reader = state.as_mut().ok_or(AccessError::NotOpen)?;
        // The host records cancellation in its terminal effect receipt. A
        // post-write epoch check would hide an already-created destination.
        reader.export_range(start, end, destination,
            || cell.validate(epoch).is_err() || canceled()).map_err(AccessError::from)
    }

    /// Borrow an accepted observation provider for an explicit cross-owner
    /// transfer. Both cancellation epochs are checked through publication and
    /// response delivery. A canceled delivery does not undo accepted Desk work.
    pub(super) fn with_retained<T, E: From<AccessError>>(&self, handle: u64,
        work: impl FnOnce(&mut ObservedReaderSession, &mut dyn FnMut() -> bool) -> Result<T, E>,
        mut canceled: impl FnMut() -> bool) -> Result<T, E> {
        let cell = self.get(handle)?;
        let epoch = cell.epoch.load(Ordering::Acquire);
        let mut state = lock(&cell.state)?;
        cell.validate(epoch)?;
        if canceled() { return Err(AccessError::Canceled.into()); }
        let reader = state.as_mut().ok_or(AccessError::NotOpen)?;
        let result = work(reader, &mut || cell.validate(epoch).is_err() || canceled());
        cell.validate(epoch)?;
        if canceled() { return Err(AccessError::Canceled.into()); }
        result
    }
    pub(super) fn cancel(&self, handle: u64) -> Result<(), AccessError> {
        let cell = self.get(handle)?;
        if cell.closed.load(Ordering::Acquire) { return Err(AccessError::Closed); }
        if cell.epoch.fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_add(1)).is_err() {
            cell.closed.store(true, Ordering::Release);
            return Err(AccessError::IdentityExhausted);
        }
        Ok(())
    }
    pub(super) fn close(&self, handle: u64) -> Result<(), AccessError> {
        let removed = {
            let mut cells = lock(&self.cells)?;
            let position = cells.iter().position(|cell| cell.as_ref().is_some_and(|cell| cell.id == handle))
                .ok_or(AccessError::Unknown)?;
            let cell = cells[position].take().ok_or(AccessError::Unknown)?;
            cell.closed.store(true, Ordering::Release);
            cell
        };
        drop(removed);
        Ok(())
    }
}
fn lock<T>(mutex: &Mutex<T>) -> Result<MutexGuard<'_, T>, AccessError> {
    mutex.try_lock().map_err(|error| match error {
        TryLockError::WouldBlock => AccessError::Busy, TryLockError::Poisoned(_) => AccessError::Poisoned,
    })
}

#[cfg(all(test, unix))]
#[path = "observed_reader_sessions_tests.rs"]
mod tests;

#[cfg(all(test, unix))]
#[path = "observed_reader_export_sessions_tests.rs"]
mod export_tests;

#[cfg(all(test, unix))]
#[path = "observed_reader_comparison_sessions_tests.rs"]
mod comparison_tests;
