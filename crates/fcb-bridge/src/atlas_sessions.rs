#![forbid(unsafe_code)]

//! Bounded ownership for native retained atlases and search results.
//! This table owns no discovery, geometry, matching, decoding or source policy.
//! The table lock is never held during session work. All locks are try-locks.

use std::{mem::size_of, path::Path, sync::{Arc, Mutex, MutexGuard, TryLockError,
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering}}};
use fcb_app::host::{HostResponse, atlas_session::{AtlasAction, AtlasScope,
    AtlasSession, AtlasSessionError, AtlasSessionOptions},
    atlas_search::{AtlasSearchError, AtlasSearchOptions, AtlasSearchScope, AtlasStructureOptions, RetainedAtlasSearch},
    atlas_stream_search::{AtlasStreamSearchError, RetainedAtlasStreamSearch},
    atlas_paths::{AtlasPathError, RetainedAtlasPaths}, catalog_session::CatalogDiscoveryPolicy};
use fcb::source::path::NormalizedPath;
use fcb_core::{ArenaOwnerId, ByteLength, Point2D, ResourceAllocationId, ResourceBudget, ResourceLease};
use super::reader_sessions::{self, ReaderSessions};

#[path = "atlas_path_sessions.rs"]
mod paths;
pub(super) use paths::PathCommand;
#[path = "atlas_index_sessions.rs"]
mod index;
pub(super) use index::IndexCommand;
#[path = "atlas_stream_sessions.rs"]
mod stream;
pub(super) use stream::StreamCommand;
#[path = "atlas_links_sessions.rs"]
mod links;
pub(super) use links::LinksCommand;
#[path = "atlas_imports_sessions.rs"]
mod imports;
pub(super) use imports::ImportsCommand;

pub(super) const MAX_ATLAS_SESSIONS: usize = 4;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum AccessError {
    Unknown, NotOpen, AlreadyOpen, Busy, Capacity, Canceled, Closed, Poisoned,
    InvalidArgument, Atlas(AtlasSessionError), Reader(reader_sessions::AccessError), Search(AtlasSearchError),
    Paths(AtlasPathError), Stream(AtlasStreamSearchError),
}
impl From<AtlasSessionError> for AccessError { fn from(e: AtlasSessionError) -> Self { Self::Atlas(e) } }
impl From<reader_sessions::AccessError> for AccessError { fn from(e: reader_sessions::AccessError) -> Self { Self::Reader(e) } }
impl From<AtlasSearchError> for AccessError { fn from(e: AtlasSearchError) -> Self { Self::Search(e) } }
impl From<AtlasPathError> for AccessError { fn from(e: AtlasPathError) -> Self { Self::Paths(e) } }
impl From<AtlasStreamSearchError> for AccessError { fn from(e: AtlasStreamSearchError) -> Self { Self::Stream(e) } }
impl std::fmt::Display for AccessError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unknown => "ATLAS_HANDLE_UNKNOWN", Self::NotOpen => "ATLAS_HANDLE_NOT_OPEN",
            Self::AlreadyOpen => "ATLAS_HANDLE_ALREADY_OPEN", Self::Busy => "ATLAS_HANDLE_BUSY",
            Self::Capacity => "ATLAS_HANDLE_CAPACITY", Self::Canceled => "ATLAS_HANDLE_CANCELED",
            Self::Closed => "ATLAS_HANDLE_CLOSED", Self::Poisoned => "ATLAS_HANDLE_POISONED",
            Self::InvalidArgument => "ATLAS_HANDLE_INVALID_ARGUMENT",
            Self::Atlas(e) => return write!(f, "{e}"), Self::Reader(e) => return write!(f, "{e}"),
            Self::Search(e) => return write!(f, "{e}"), Self::Paths(e) => return write!(f, "{e}"),
            Self::Stream(e) => return write!(f, "{e}"),
        })
    }
}
impl AccessError {
    pub(super) fn json(self, handle: u64) -> String {
        use std::fmt::Write;
        let mut out = String::with_capacity(4096);
        let _ = write!(out, "{{\"schema\":\"fcb.atlas-session/1\",\"status\":\"error\",\"owner\":\"{handle}\",\"error\":{{\"code\":\"");
        let code = self.to_string();
        let code = if code.len() <= 512 { code.as_str() } else { "ATLAS_HANDLE_DIAGNOSTIC_LIMIT" };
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
    Prepare { generation: u64, action: AtlasAction },
    Present { generation: u64, frame: u64, display: u64 },
    Pick { frame: u64, display: u64, point: Point2D },
    Children { parent: u32, start: usize, limit: usize },
    Search { generation: u64, needle: &'a str, options: AtlasSearchOptions },
    SearchBegin { generation: u64, needle: &'a str, options: AtlasSearchOptions },
    SearchScoped { generation: u64, needle: &'a str, scope: &'a AtlasSearchScope, options: AtlasSearchOptions },
    SearchBeginScoped { generation: u64, needle: &'a str, scope: &'a AtlasSearchScope, options: AtlasSearchOptions },
    SearchBeginCountedScoped { generation: u64, needle: &'a str, scope: &'a AtlasSearchScope, options: AtlasSearchOptions },
    SearchBeginExpression { generation: u64, expression: &'a str, scope: &'a AtlasSearchScope,
        options: AtlasSearchOptions, max_scan_bytes: u64 },
    SearchBeginCountedExpression { generation: u64, expression: &'a str, scope: &'a AtlasSearchScope,
        options: AtlasSearchOptions, max_scan_bytes: u64 },
    SearchBeginRegex { generation: u64, pattern: &'a str, scope: &'a AtlasSearchScope,
        options: AtlasSearchOptions, max_transitions: u64 },
    SearchLiveWindow { generation: u64, source_generation: u64, accepted_generation: u64, result_offset: u64, max_matches: usize },
    StructureBegin { generation: u64, needle: &'a str, scope: &'a AtlasSearchScope, options: AtlasStructureOptions },
    SearchStep { generation: u64 },
    SearchPage { generation: u64, start: usize, limit: usize },
    SearchOverlay { generation: u64 },
    SearchClear { generation: u64 },
    SearchFocus { generation: u64, hit: u64, plan_generation: u64 },
    Scope { generation: u64, scope: AtlasScope },
}
struct Session {
    atlas: AtlasSession,
    search: RetainedAtlasSearch,
    paths: RetainedAtlasPaths,
    stream: RetainedAtlasStreamSearch,
    operation_epoch: u64,
}
impl Session {
    /// One atlas epoch owns every resumable operation. Retire provisional work
    /// together while preserving already accepted sources and results.
    fn cancel_work(&mut self) {
        self.search.cancel_pending();
        self.search.cancel_index_build();
        self.search.cancel_relationships_pending();
        self.search.cancel_imports_pending();
    }
    /// Cancellation can arrive BETWEEN resumable calls. Reclaim obsolete query
    /// and index/relationship construction before reading or resuming it.
    /// Completed index/results are committed and are not rolled back here.
    fn synchronize(&mut self, epoch: u64) {
        if self.operation_epoch != epoch {
            self.cancel_work();
            self.operation_epoch = epoch;
        }
    }
}
impl std::ops::Deref for Session {
    type Target = AtlasSession;
    fn deref(&self) -> &Self::Target { &self.atlas }
}
struct Permit(Arc<AtomicUsize>);
impl Drop for Permit { fn drop(&mut self) { self.0.fetch_sub(1, Ordering::AcqRel); } }
struct Cell {
    id: u64,
    closed: AtomicBool,
    epoch: AtomicU64,
    state: Mutex<Option<Session>>,
    _lease: ResourceLease,
    _permit: Permit, // Last: source/geometry destruction precedes slot release.
}
// Cell embeds the session's fixed capture/query descriptors even while empty.
// Reserve the advertised handle capacity from its actual layout, including Arc
// bookkeeping, instead of a fixed allowance that shrinks as state grows.
const ATLAS_CELL_CHARGE: usize = size_of::<Cell>() + 256;
impl Cell {
    fn validate(&self, epoch: u64) -> Result<(), AccessError> {
        if self.closed.load(Ordering::Acquire) { Err(AccessError::Closed) }
        else if self.epoch.load(Ordering::Acquire) != epoch { Err(AccessError::Canceled) }
        else { Ok(()) }
    }
}

enum CatalogTarget {
    Workspace,
    Directory(NormalizedPath),
    File(NormalizedPath),
}

pub(super) struct AtlasSessions {
    cells: Mutex<[Option<Arc<Cell>>; MAX_ATLAS_SESSIONS]>,
    live: Arc<AtomicUsize>,
    budget: ResourceBudget,
}
impl AtlasSessions {
    pub(super) fn new() -> Self {
        Self { cells: Mutex::new(std::array::from_fn(|_| None)), live: Arc::new(AtomicUsize::new(0)),
            budget: fcb_app::managed_budget(ArenaOwnerId::new(1).expect("nonzero registry owner"),
                ByteLength::new((MAX_ATLAS_SESSIONS * ATLAS_CELL_CHARGE) as u64)).expect("constant registry admission") }
    }
    pub(super) fn create(&self) -> Result<u64, AccessError> {
        let mut cells = lock(&self.cells)?;
        let slot = cells.iter().position(Option::is_none).ok_or(AccessError::Capacity)?;
        if self.live.load(Ordering::Acquire) >= MAX_ATLAS_SESSIONS { return Err(AccessError::Capacity); }
        self.live.fetch_add(1, Ordering::AcqRel);
        let permit = Permit(Arc::clone(&self.live));
        // Share the reader ID allocator. A wrong-kind handle can never alias a
        // live object in the other table, even if an array slot is reused.
        let id = reader_sessions::fresh_handle()?;
        let lease = self.budget.try_reserve_managed(ArenaOwnerId::new(1).expect("nonzero registry owner"),
            ResourceAllocationId::new(id).map_err(|_| AccessError::Capacity)?,
            ByteLength::new(ATLAS_CELL_CHARGE as u64)).map_err(|_| AccessError::Capacity)?;
        cells[slot] = Some(Arc::new(Cell { id, closed: AtomicBool::new(false), epoch: AtomicU64::new(1),
            state: Mutex::new(None), _lease: lease, _permit: permit }));
        Ok(id)
    }
    fn get(&self, handle: u64) -> Result<Arc<Cell>, AccessError> {
        let cells = lock(&self.cells)?;
        cells.iter().flatten().find(|cell| cell.id == handle).cloned().ok_or(AccessError::Unknown)
    }
    pub(super) fn open(&self, handle: u64, root: &Path, options: AtlasSessionOptions,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        self.open_with_policy(handle, root, options, CatalogDiscoveryPolicy::RepositoryRules, canceled)
    }
    pub(super) fn open_with_policy(&self, handle: u64, root: &Path, options: AtlasSessionOptions,
        policy: CatalogDiscoveryPolicy, canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        self.open_scoped(handle, root, CatalogTarget::Workspace, options, policy, canceled)
    }
    /// Discovery starts in this directory before spending the metadata cap.
    /// The original root grant and project-relative source identities survive.
    pub(super) fn open_directory_with_policy(&self, handle: u64, root: &Path,
        directory: NormalizedPath, options: AtlasSessionOptions, policy: CatalogDiscoveryPolicy,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        self.open_scoped(handle, root, CatalogTarget::Directory(directory), options, policy, canceled)
    }
    /// Direct member discovery keeps sibling counts out of file admission.
    pub(super) fn open_file_with_policy(&self, handle: u64, root: &Path,
        file: NormalizedPath, options: AtlasSessionOptions, policy: CatalogDiscoveryPolicy,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        self.open_scoped(handle, root, CatalogTarget::File(file), options, policy, canceled)
    }
    fn open_scoped(&self, handle: u64, root: &Path, target: CatalogTarget,
        options: AtlasSessionOptions, policy: CatalogDiscoveryPolicy,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        let cell = self.get(handle)?;
        let epoch = cell.epoch.load(Ordering::Acquire);
        let mut state = lock(&cell.state)?;
        cell.validate(epoch)?;
        if state.is_some() { return Err(AccessError::AlreadyOpen); }
        let mut stop = || cell.validate(epoch).is_err() || canceled();
        let result = (|| {
            let owner = ArenaOwnerId::new(handle).map_err(|_| AccessError::InvalidArgument)?;
            let mut candidate = match target {
                CatalogTarget::Directory(directory) => AtlasSession::open_directory_with_policy(owner, root, directory,
                    options, policy, &mut stop)?,
                CatalogTarget::File(file) => AtlasSession::open_file_with_policy(owner, root, file,
                    options, policy, &mut stop)?,
                CatalogTarget::Workspace => AtlasSession::open_with_policy(owner, root, options, policy, &mut stop)?,
            };
            let search = RetainedAtlasSearch::new(&candidate)?;
            let paths = RetainedAtlasPaths::new(&candidate)?;
            let stream = RetainedAtlasStreamSearch::new(&candidate)?;
            let response = candidate.info(&mut stop)?;
            if stop() { return Err(AccessError::Canceled); }
            *state = Some(Session { atlas: candidate, search, paths, stream, operation_epoch: epoch });
            Ok(response)
        })();
        cell.validate(epoch)?;
        result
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
        let session = state.as_mut().ok_or(AccessError::NotOpen)?;
        session.synchronize(epoch);
        let mut stop = || cell.validate(epoch).is_err() || canceled();
        let result = match command {
            Command::Info => session.atlas.info(&mut stop).map_err(AccessError::from),
            Command::Prepare { generation, action } => session.atlas.prepare(generation, action, &mut stop).map_err(AccessError::from),
            Command::Present { generation, frame, display } => session.atlas.acknowledge(generation, frame, display, &mut stop).map_err(AccessError::from),
            Command::Pick { frame, display, point } => session.atlas.pick(frame, display, point, &mut stop).map_err(AccessError::from),
            Command::Children { parent, start, limit } => session.atlas.children(parent, start, limit, &mut stop).map_err(AccessError::from),
            Command::Search { generation, needle, options } => session.search.search(&session.atlas, generation, needle, options, &mut stop).map_err(AccessError::from),
            Command::SearchBegin { generation, needle, options } => session.search.begin(&session.atlas, generation, needle, options, &mut stop).map_err(AccessError::from),
            Command::SearchScoped { generation, needle, scope, options } => session.search.search_scoped(&session.atlas, generation, needle, scope.clone(), options, &mut stop).map_err(AccessError::from),
            Command::SearchBeginScoped { generation, needle, scope, options } => session.search.begin_scoped(&session.atlas, generation, needle, scope.clone(), options, &mut stop).map_err(AccessError::from),
            Command::SearchBeginCountedScoped { generation, needle, scope, options } =>
                session.search.begin_counted_scoped(&session.atlas, generation, needle, scope.clone(), options, &mut stop).map_err(AccessError::from),
            Command::SearchBeginExpression { generation, expression, scope, options, max_scan_bytes } =>
                session.search.begin_expression_scoped(&session.atlas, generation, expression,
                    scope.clone(), options, max_scan_bytes, &mut stop).map_err(AccessError::from),
            Command::SearchBeginCountedExpression { generation, expression, scope, options, max_scan_bytes } =>
                session.search.begin_expression_counted_scoped(&session.atlas, generation, expression,
                    scope.clone(), options, max_scan_bytes, &mut stop).map_err(AccessError::from),
            Command::SearchBeginRegex { generation, pattern, scope, options, max_transitions } =>
                session.search.begin_regex_scoped(&session.atlas, generation, pattern,
                    scope.clone(), options, max_transitions, &mut stop).map_err(AccessError::from),
            Command::SearchLiveWindow { generation, source_generation, accepted_generation, result_offset, max_matches } =>
                session.search.begin_live_result_window(&session.atlas, generation, source_generation,
                    accepted_generation, result_offset, max_matches, &mut stop).map_err(AccessError::from),
            Command::StructureBegin { generation, needle, scope, options } => session.search.begin_structure(&session.atlas, generation, needle, scope.clone(), options, &mut stop).map_err(AccessError::from),
            Command::SearchStep { generation } => session.search.step(&session.atlas, generation, &mut stop).map_err(AccessError::from),
            Command::SearchPage { generation, start, limit } => session.search.page(&session.atlas, generation, start, limit, &mut stop).map_err(AccessError::from),
            Command::SearchOverlay { generation } => session.search.overlay(&session.atlas, generation, &mut stop).map_err(AccessError::from),
            Command::SearchClear { generation } => session.search.clear(&session.atlas, generation, &mut stop).map_err(AccessError::from),
            Command::SearchFocus { generation, hit, plan_generation } => session.search.focus_hit(&mut session.atlas, generation, hit, plan_generation, &mut stop).map_err(AccessError::from),
            Command::Scope { generation, scope } => session.atlas.prepare(generation, AtlasAction::Scope(scope), &mut stop).map_err(AccessError::from),
        };
        if let Err(error) = cell.validate(epoch) {
            session.cancel_work();
            return Err(error);
        }
        result
    }
    /// Fixed lock order: atlas operation then reader operation, both nonblocking.
    /// Reader admission/empty-state checks precede capture. The shared safe app
    /// builds the reader and linked receipt before registry publication.
    pub(super) fn open_reader(&self, handle: u64, readers: &ReaderSessions, reader_handle: u64,
        frame: u64, display: u64, point: Point2D, max_bytes: usize,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        let cell = self.get(handle)?;
        let epoch = cell.epoch.load(Ordering::Acquire);
        let mut state = lock(&cell.state)?;
        cell.validate(epoch)?;
        let session = state.as_mut().ok_or(AccessError::NotOpen)?;
        session.synchronize(epoch);
        let mut stop = || cell.validate(epoch).is_err() || canceled();
        let result = readers.initialize_prepared(reader_handle,
            |owner, reader_stop| session.atlas.open_reader(owner, frame, display, point, max_bytes, reader_stop).map_err(AccessError::from),
            &mut stop);
        // A late close/cancel suppresses delivery, but does not pretend to undo
        // an already installed reader. The known destination can be reconciled.
        if let Err(error) = cell.validate(epoch) {
            session.cancel_work();
            return Err(error);
        }
        result
    }
    /// Same destination admission and lock order as metadata activation. Sources
    /// come only from a finished/running query's retained capture. Reader-only
    /// cancellation does not cancel the atlas query shared by other readers.
    pub(super) fn open_search_reader(&self, handle: u64, readers: &ReaderSessions,
        reader_handle: u64, generation: u64, hit: u64,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        let cell = self.get(handle)?;
        let epoch = cell.epoch.load(Ordering::Acquire);
        let mut state = lock(&cell.state)?;
        cell.validate(epoch)?;
        let session = state.as_mut().ok_or(AccessError::NotOpen)?;
        session.synchronize(epoch);
        let mut stop = || cell.validate(epoch).is_err() || canceled();
        let result = readers.initialize_prepared(reader_handle,
            |owner, reader_stop| session.search.open_reader(&session.atlas, owner, generation, hit, reader_stop).map_err(AccessError::from),
            &mut stop);
        if let Err(error) = cell.validate(epoch) {
            session.cancel_work();
            return Err(error);
        }
        result
    }
    pub(super) fn cancel(&self, handle: u64) -> Result<(), AccessError> {
        let cell = self.get(handle)?;
        if cell.closed.load(Ordering::Acquire) { return Err(AccessError::Closed); }
        if cell.epoch.fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_add(1)).is_err() {
            cell.closed.store(true, Ordering::Release);
            return Err(AccessError::Closed);
        }
        // No source destruction on this path. Active work observes the epoch;
        // a paused job is retired by the next worker operation or final close.
        Ok(())
    }
    pub(super) fn close(&self, handle: u64) -> Result<(), AccessError> {
        let removed = {
            let mut cells = lock(&self.cells)?;
            let slot = cells.iter().position(|cell| cell.as_ref().is_some_and(|cell| cell.id == handle))
                .ok_or(AccessError::Unknown)?;
            let cell = cells[slot].take().ok_or(AccessError::Unknown)?;
            cell.closed.store(true, Ordering::Release);
            cell
        };
        drop(removed); // Worker-side final reclamation, never under table lock.
        Ok(())
    }
}
fn lock<T>(mutex: &Mutex<T>) -> Result<MutexGuard<'_, T>, AccessError> {
    mutex.try_lock().map_err(|error| match error {
        TryLockError::WouldBlock => AccessError::Busy, TryLockError::Poisoned(_) => AccessError::Poisoned,
    })
}

#[cfg(all(test, unix))]
#[path = "atlas_sessions_tests.rs"]
mod tests;
#[cfg(all(test, unix))]
#[path = "atlas_search_sessions_tests.rs"]
mod search_tests;
#[cfg(all(test, unix))]
#[path = "atlas_progressive_tests.rs"]
mod progressive_tests;
#[cfg(all(test, unix))]
#[path = "atlas_expression_sessions_tests.rs"]
mod expression_tests;

#[cfg(all(test, unix))]
#[path = "atlas_directory_sessions_tests.rs"]
mod directory_tests;

#[cfg(all(test, unix))]
#[path = "atlas_file_sessions_tests.rs"]
mod file_tests;
