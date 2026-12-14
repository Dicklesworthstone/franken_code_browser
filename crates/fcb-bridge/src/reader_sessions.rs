#![forbid(unsafe_code)]

//! Fixed-capacity ownership for C reader handles. No raw session pointers,
//! filesystem policy, worker threads or alternate search/decoder implementation.
//! Table locks never enclose source work; a busy session fails instead of
//! blocking another caller. Closing removes authority immediately, but its
//! admission permit survives until the last in-flight call releases the cell.

use std::{mem::size_of, path::Path, sync::{Arc, Mutex, MutexGuard, TryLockError,
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering}}};
use fcb_app::host::{HostError, HostResponse};
use fcb_app::host::reader::{ReaderSession, ReaderSessionError, ReaderOutlineOptions,
    ReaderDocumentOptions, DocumentCopyMode, ReaderComparisonLimits, ReaderColumnKind, ReaderFindOptions};
use fcb::search::{SymbolError, SymbolNameMode};
use fcb::search::symbols::ReferenceError;
use fcb::document::reader::DocumentReadError;
use fcb_core::{ArenaOwnerId, ByteLength, ByteRange, ResourceAllocationId, ResourceBudget, ResourceLease};

pub(super) const MAX_READER_SESSIONS: usize = 8;
// Process/library-instance-local identities, not persistent file anchors. Value
// 1 is reserved for the old one-shot application service's observation domain.
static NEXT_HANDLE: AtomicU64 = AtomicU64::new(2);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum AccessError {
    UnknownHandle, NotOpen, AlreadyOpen, Busy, Capacity, Canceled, Closed,
    Poisoned, IdentityExhausted, InvalidArgument, Reader(ReaderSessionError),
}
impl From<ReaderSessionError> for AccessError { fn from(e: ReaderSessionError) -> Self { Self::Reader(e) } }
impl std::fmt::Display for AccessError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::UnknownHandle => "READER_HANDLE_UNKNOWN", Self::NotOpen => "READER_HANDLE_NOT_OPEN",
            Self::AlreadyOpen => "READER_HANDLE_ALREADY_OPEN", Self::Busy => "READER_HANDLE_BUSY",
            Self::Capacity => "READER_HANDLE_CAPACITY", Self::Canceled => "READER_HANDLE_CANCELED",
            Self::Closed => "READER_HANDLE_CLOSED", Self::Poisoned => "READER_HANDLE_POISONED",
            Self::IdentityExhausted => "READER_HANDLE_IDENTITY_EXHAUSTED", Self::InvalidArgument => "READER_HANDLE_INVALID_ARGUMENT",
            Self::Reader(error) => return write!(f, "{error}"),
        })
    }
}
impl AccessError {
    pub(super) fn canceled(self) -> bool {
        match self {
            Self::Canceled | Self::Closed | Self::Reader(ReaderSessionError::Canceled)
                | Self::Reader(ReaderSessionError::Symbol(SymbolError::Canceled))
                | Self::Reader(ReaderSessionError::Reference(ReferenceError::Canceled))
                | Self::Reader(ReaderSessionError::Document(DocumentReadError::Canceled))
                | Self::Reader(ReaderSessionError::DocumentDisplay(fcb::document::native_display::NativeDisplayError::Canceled))
                | Self::Reader(ReaderSessionError::DocumentLinks(fcb::document::links::DocumentLinkError::Canceled)) => true,
            Self::Reader(ReaderSessionError::Comparison(fcb::analysis::comparison::ComparisonError::Canceled)) => true,
            Self::Reader(ReaderSessionError::Host(HostError::App(e)) | ReaderSessionError::App(e)) => e.is_canceled(),
            Self::Reader(ReaderSessionError::View(e)) => fcb_app::AppError::View(e).is_canceled(),
            _ => false,
        }
    }
    /// Small, bounded error marshaling only. Never includes a source payload or
    /// native path, and never turns a failure into an empty successful source.
    pub(super) fn json(self, handle: u64) -> String {
        use std::fmt::Write;
        let diagnostic = self.to_string();
        let code = if diagnostic.len() <= 512 { diagnostic.as_str() } else { "READER_ERROR_DIAGNOSTIC_LIMIT" };
        let mut out = String::with_capacity(4096);
        let _ = write!(out, "{{\"schema\":\"fcb.reader-session/1\",\"status\":\"error\",\"owner\":\"{handle}\",\"exit_code\":\"{}\",\"error\":{{\"code\":\"", if self.canceled() { 130 } else { 2 });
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
    Window { offset: u64, bytes: usize },
    Lines { first: u64, count: u64, bytes: usize },
    Position { line: u64, column: u64, kind: ReaderColumnKind, bytes: usize },
    Find { generation: u64, needle: &'a str, limit: usize, scan_bytes: u64 },
    FindWithOptions { generation: u64, needle: &'a str, limit: usize, scan_bytes: u64,
        options: ReaderFindOptions },
    FindPage { generation: u64, needle: &'a str, start_after: u64, limit: usize,
        scan_bytes: u64, options: ReaderFindOptions },
    FindBytesPage { generation: u64, needle: &'a [u8], start_after: u64, limit: usize,
        scan_bytes: u64, count_all_matches: bool },
    FindExpressionPage { generation: u64, expression: &'a str, start_after: u64, limit: usize,
        scan_bytes: u64, options: ReaderFindOptions },
    FindRegexPage { generation: u64, pattern: &'a str, start_after: u64, limit: usize,
        scan_bytes: u64 },
    Hit { generation: u64, index: usize, context: usize },
    CopyRange { start: u64, end: u64 },
    ResolveSelection { window_start: u64, window_end: u64, utf8_start: u64, utf8_end: u64 },
    IdentifierAtCaret { window_start: u64, window_end: u64, utf8_caret: u64 },
    MatchingDelimiter { start: u64, end: u64 },
    EnclosingBlock { start: u64, end: u64 },
    CopyHit { generation: u64, index: usize },
    Outline { generation: u64, options: ReaderOutlineOptions },
    Symbols { generation: u64, needle: &'a str, mode: SymbolNameMode, start: usize, limit: usize },
    Symbol { generation: u64, id: u64, context: usize },
    CopySymbol { generation: u64, id: u64, whole_declaration: bool },
    ClearOutline { generation: u64 },
    References { generation: u64, name: &'a str, max_items: usize },
    ReferencesWindow { generation: u64, name: &'a str, max_items: usize,
        count_all_matches: bool, result_offset: u64 },
    ReferencesMatchingWindow { generation: u64, name: &'a str, max_items: usize,
        case_sensitive: bool, count_all_matches: bool, result_offset: u64 },
    ReferencePage { generation: u64, start: usize, limit: usize },
    Reference { generation: u64, id: u64, context: usize },
    CopyReference { generation: u64, id: u64 },
    ClearReferences { generation: u64 },
    Document { generation: u64, options: ReaderDocumentOptions },
    DocumentWindow { generation: u64, first: usize, count: usize },
    DocumentFind { generation: u64, needle: &'a str, first: usize, count: usize },
    DocumentDisplay { generation: u64, width_points: u32 },
    DocumentDisplayPage { generation: u64, first: usize, count: usize },
    DocumentDisplayFromSource { generation: u64, offset: u64, count: usize },
    DocumentDisplayFont { generation: u64, index: usize, offset: usize, count: usize },
    DocumentDisplayCopy { generation: u64, width_points: u32, item_index: usize,
        start: usize, end: usize, mode: DocumentCopyMode },
    DocumentImagesAuthorize { generation: u64, root: &'a Path, source_relative: &'a [u8] },
    DocumentImagePrepare { generation: u64, item_index: usize, request_id: u64 },
    DocumentImageChunk { generation: u64, item_index: usize, request_id: u64, offset: usize, count: usize },
    DocumentHeadings { generation: u64, first: usize, count: usize },
    DocumentHeading { generation: u64, slug: &'a str, count: usize },
    DocumentLinksPrepare { generation: u64, max_links: usize },
    DocumentLinks { generation: u64, first: usize, count: usize },
    DocumentLink { generation: u64, id: u64, count: usize },
    DocumentFromSource { generation: u64, offset: u64, count: usize },
    DocumentSource { generation: u64, start: usize, end: usize, context: usize },
    DocumentCopy { generation: u64, start: usize, end: usize, mode: DocumentCopyMode },
    ClearDocument { generation: u64 },
}

struct Permit(Arc<AtomicUsize>);
impl Drop for Permit { fn drop(&mut self) { self.0.fetch_sub(1, Ordering::AcqRel); } }
struct Cell {
    id: u64,
    closed: AtomicBool,
    epoch: AtomicU64,
    state: Mutex<Option<ReaderSession>>,
    _lease: ResourceLease,
    // Last: source destruction precedes releasing the live/retiring slot.
    _permit: Permit,
}
// The fixed scanner checkpoints and retained views live inline, even in
// an unopened slot. Keep the local ledger large enough for every handle.
// Each live or retiring cell still reserves its share in the process pool.
const READER_CELL_CHARGE: u64 = (size_of::<Cell>() + 256) as u64;
impl Cell {
    fn validate(&self, epoch: u64) -> Result<(), AccessError> {
        if self.closed.load(Ordering::Acquire) { Err(AccessError::Closed) }
        else if self.epoch.load(Ordering::Acquire) != epoch { Err(AccessError::Canceled) }
        else { Ok(()) }
    }
}

pub(super) struct ReaderSessions {
    cells: Mutex<[Option<Arc<Cell>>; MAX_READER_SESSIONS]>,
    live: Arc<AtomicUsize>,
    budget: ResourceBudget,
}
impl ReaderSessions {
    pub(super) fn new() -> Self {
        Self { cells: Mutex::new(std::array::from_fn(|_| None)), live: Arc::new(AtomicUsize::new(0)),
            budget: fcb_app::managed_budget(ArenaOwnerId::new(1).expect("nonzero registry owner"),
                ByteLength::new(MAX_READER_SESSIONS as u64 * READER_CELL_CHARGE)).expect("bounded reader registry") }
    }
    /// Acquire a small empty handle before any source open, so another native
    /// thread can cancel/close even initial capture. There is no hidden work.
    pub(super) fn create(&self) -> Result<u64, AccessError> {
        let mut cells = lock(&self.cells)?;
        let position = cells.iter().position(Option::is_none).ok_or(AccessError::Capacity)?;
        // create is serialized by the table. Other threads can only decrement
        // this counter by releasing retired cells, never race a second increment.
        if self.live.load(Ordering::Acquire) >= MAX_READER_SESSIONS { return Err(AccessError::Capacity); }
        self.live.fetch_add(1, Ordering::AcqRel);
        let permit = Permit(Arc::clone(&self.live));
        let id = fresh_handle()?;
        let lease = self.budget.try_reserve_managed(ArenaOwnerId::new(1).expect("nonzero registry owner"),
            ResourceAllocationId::new(id).map_err(|_| AccessError::IdentityExhausted)?,
            ByteLength::new(READER_CELL_CHARGE)).map_err(|_| AccessError::Capacity)?;
        cells[position] = Some(Arc::new(Cell { id, closed: AtomicBool::new(false), epoch: AtomicU64::new(1),
            state: Mutex::new(None), _lease: lease, _permit: permit }));
        Ok(id)
    }
    fn get(&self, handle: u64) -> Result<Arc<Cell>, AccessError> {
        let cells = lock(&self.cells)?;
        cells.iter().flatten().find(|cell| cell.id == handle).cloned().ok_or(AccessError::UnknownHandle)
    }
    /// Write an explicitly chosen new destination from this immutable capture.
    /// Unlike read-only delivery, terminal effects survive late cancel/close.
    /// Cell ownership and its source admission remain pinned through the writer;
    /// no registry lock encloses filesystem work and no source handle escapes.
    pub(super) fn export_original(&self, handle: u64, start: u64, end: u64,
        destination: &Path, mut canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        let cell = self.get(handle)?;
        let epoch = cell.epoch.load(Ordering::Acquire);
        let mut state = lock(&cell.state)?;
        cell.validate(epoch)?;
        let reader = state.as_mut().ok_or(AccessError::NotOpen)?;
        // The writer records cancellation in its receipt. There is deliberately
        // no validation/poll after it: already-created files cannot be undone.
        reader.export_original(start, end, destination,
            || cell.validate(epoch).is_err() || canceled()).map_err(AccessError::from)
    }

    /// Explicitly borrow an exact retained source for another host service.
    /// The original cell and its admission survive the callback. The registry
    /// lock never encloses source work; closure/cancellation revoke delivery.
    /// A callback that publishes external state must reconcile its own outcome
    /// if authority changes after that publication and before this call returns.
    pub(super) fn with_retained<T, E: From<AccessError>>(&self, handle: u64,
        work: impl FnOnce(&ReaderSession, &mut dyn FnMut() -> bool) -> Result<T, E>,
        mut canceled: impl FnMut() -> bool) -> Result<T, E> {
        let cell = self.get(handle)?;
        let epoch = cell.epoch.load(Ordering::Acquire);
        let state = lock(&cell.state)?;
        cell.validate(epoch)?;
        if canceled() { return Err(AccessError::Canceled.into()); }
        let reader = state.as_ref().ok_or(AccessError::NotOpen)?;
        let result = work(reader, &mut || cell.validate(epoch).is_err() || canceled());
        cell.validate(epoch)?;
        if canceled() { return Err(AccessError::Canceled.into()); }
        result
    }
    /// Borrow one retained reader for the saved archive's image adapter. Both
    /// registries keep their own cancellation epochs; no handle/borrow escapes.
    /// try_lock returns Busy for competing work rather than nesting waits.
    pub(super) fn with_document_images<T, E: From<AccessError>>(&self, handle: u64,
        work: impl FnOnce(&mut ReaderSession, &mut dyn FnMut() -> bool) -> Result<T, E>,
        canceled: impl FnMut() -> bool) -> Result<T, E> {
        self.with_retained_mut(handle, work, canceled)
    }
    /// Borrow retained state for a bounded cross-service operation that needs
    /// fresh accounting identities. No source handle or mutable borrow escapes;
    /// close/cancel still revokes delivery after an already committed effect.
    pub(super) fn with_retained_mut<T, E: From<AccessError>>(&self, handle: u64,
        work: impl FnOnce(&mut ReaderSession, &mut dyn FnMut() -> bool) -> Result<T, E>,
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
    /// Borrow both reader cells without waiting on either. Different owner
    /// handles explicitly authorize the host comparison adapter's private
    /// source transfer; no generic same-owner analysis check is bypassed.
    /// Reciprocal calls return Busy rather than deadlocking. Closing/canceling
    /// either source aborts refinement and prevents delayed publication.
    pub(super) fn compare(&self, before: u64, after: u64, generation: u64,
        limits: ReaderComparisonLimits, canceled: impl FnMut() -> bool)
        -> Result<HostResponse, AccessError> {
        self.compare_selected(before, after, generation, None, limits, canceled)
    }
    pub(super) fn compare_ranges(&self, before: u64, after: u64, generation: u64,
        before_range: ByteRange, after_range: ByteRange,
        limits: ReaderComparisonLimits, canceled: impl FnMut() -> bool)
        -> Result<HostResponse, AccessError> {
        self.compare_selected(before, after, generation, Some((before_range, after_range)), limits, canceled)
    }
    fn compare_selected(&self, before: u64, after: u64, generation: u64,
        ranges: Option<(ByteRange, ByteRange)>,
        limits: ReaderComparisonLimits, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, AccessError> {
        if before == after { return Err(AccessError::InvalidArgument); }
        let before_cell = self.get(before)?;
        let after_cell = self.get(after)?;
        let before_epoch = before_cell.epoch.load(Ordering::Acquire);
        let after_epoch = after_cell.epoch.load(Ordering::Acquire);
        let mut before_state = lock(&before_cell.state)?;
        let after_state = lock(&after_cell.state)?;
        before_cell.validate(before_epoch)?;
        after_cell.validate(after_epoch)?;
        let before_reader = before_state.as_mut().ok_or(AccessError::NotOpen)?;
        let after_reader = after_state.as_ref().ok_or(AccessError::NotOpen)?;
        let owner = ArenaOwnerId::new(fresh_handle()?).map_err(|_| AccessError::IdentityExhausted)?;
        let mut stop = || before_cell.validate(before_epoch).is_err()
            || after_cell.validate(after_epoch).is_err() || canceled();
        let result = if let Some((old, new)) = ranges {
            before_reader.compare_retained_ranges(after_reader, owner, generation, old, new, limits, &mut stop)
        } else { before_reader.compare_retained(after_reader, owner, generation, limits, &mut stop) };
        before_cell.validate(before_epoch)?;
        after_cell.validate(after_epoch)?;
        result.map_err(AccessError::from)
    }
    pub(super) fn open(&self, handle: u64, path: &Path, limit: usize,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        self.initialize(handle, |owner, stop| ReaderSession::open(owner, path, limit, stop), canceled)
    }
    pub(super) fn open_project_file(&self, handle: u64, root: &Path, relative: &[u8], limit: usize,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        self.initialize(handle, |owner, stop| ReaderSession::open_project_file(owner, root, relative, limit, stop), canceled)
    }
    fn initialize(&self, handle: u64,
        build: impl FnOnce(ArenaOwnerId, &mut dyn FnMut() -> bool) -> Result<ReaderSession, ReaderSessionError>,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        self.initialize_prepared(handle, |owner, stop| {
            let mut candidate = build(owner, &mut *stop)?;
            let reply = candidate.info(&mut *stop)?;
            Ok((candidate, reply))
        }, canceled)
    }
    /// Admit an empty destination before a shared application workflow prepares
    /// its capture and complete receipt. Used by acknowledged atlas activation;
    /// the same cancellation/close/owner rules apply as ordinary reader open.
    pub(super) fn initialize_prepared<E: From<AccessError>>(&self, handle: u64,
        build: impl FnOnce(ArenaOwnerId, &mut dyn FnMut() -> bool) -> Result<(ReaderSession, HostResponse), E>,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, E> {
        self.initialize_prepared_with_acceptance(handle, |owner, stop| {
            let (candidate, reply) = build(owner, stop)?;
            Ok::<_, E>((candidate, reply, || {}))
        }, canceled)
    }
    /// Coordinate external capture authority with destination acceptance. The
    /// one-shot callback runs immediately after installation, without a fallible
    /// operation or cancellation poll between them. Rejected candidates drop
    /// their staged authority; accepted late-canceled readers keep their receipt.
    pub(super) fn initialize_prepared_with_acceptance<E: From<AccessError>, F: FnOnce()>(&self, handle: u64,
        build: impl FnOnce(ArenaOwnerId, &mut dyn FnMut() -> bool) -> Result<(ReaderSession, HostResponse, F), E>,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, E> {
        let cell = self.get(handle)?;
        let epoch = cell.epoch.load(Ordering::Acquire);
        let mut state = lock(&cell.state)?;
        cell.validate(epoch)?;
        if state.is_some() { return Err(AccessError::AlreadyOpen.into()); }
        let mut stop = || cell.validate(epoch).is_err() || canceled();
        let result = (|| {
            let (candidate, reply, accept) = build(ArenaOwnerId::new(handle).map_err(|_| AccessError::IdentityExhausted)?, &mut stop)?;
            if candidate.capture().request().file().owner().get() != handle {
                return Err(AccessError::InvalidArgument.into());
            }
            if stop() { return Err(AccessError::Canceled.into()); }
            *state = Some(candidate);
            accept();
            Ok(reply)
        })();
        // A close/revocation during work suppresses newly returned output. A
        // cancel after state acceptance is not a rollback; info exposes accepted
        // state, and hosts still reject responses for closed/obsolete handles.
        cell.validate(epoch)?;
        result
    }
    /// Fork immutable source into an already admitted empty destination. Both
    /// handles use the existing eight-slot bound, including retiring cells.
    /// Source and destination locks use try_lock; reciprocal calls cannot wait
    /// on each other. The registry lock is never held during source sharing or
    /// private reader-state admission. Forks neither copy nor rehash source bytes.
    /// No query authority, native path argument, or filesystem read is involved.
    pub(super) fn fork(&self, source: u64, destination: u64, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, AccessError> {
        if source == destination { return Err(AccessError::InvalidArgument); }
        let cell = self.get(source)?;
        let epoch = cell.epoch.load(Ordering::Acquire);
        let state = lock(&cell.state)?;
        cell.validate(epoch)?;
        let reader = state.as_ref().ok_or(AccessError::NotOpen)?;
        let result = self.initialize(destination, |owner, stop| reader.fork(owner, stop),
            || cell.validate(epoch).is_err() || canceled());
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
        let reader = state.as_mut().ok_or(AccessError::NotOpen)?;
        let mut stop = || cell.validate(epoch).is_err() || canceled();
        let result = match command {
            Command::Info => reader.info(&mut stop),
            Command::Window { offset, bytes } => reader.read_window(offset, bytes, &mut stop),
            Command::Lines { first, count, bytes } => reader.read_lines(first, count, bytes, &mut stop),
            Command::Position { line, column, kind, bytes } =>
                reader.read_position(line, column, kind, bytes, &mut stop),
            Command::Find { generation, needle, limit, scan_bytes } => reader.search(generation, needle, limit, scan_bytes, &mut stop),
            Command::FindWithOptions { generation, needle, limit, scan_bytes, options } =>
                reader.search_with_options(generation, needle, limit, scan_bytes, options, &mut stop),
            Command::FindPage { generation, needle, start_after, limit, scan_bytes, options } =>
                reader.search_page(generation, needle, start_after, limit, scan_bytes, options, &mut stop),
            Command::FindBytesPage { generation, needle, start_after, limit, scan_bytes, count_all_matches } =>
                reader.search_bytes_page(generation, needle, start_after, limit, scan_bytes, count_all_matches, &mut stop),
            Command::FindExpressionPage { generation, expression, start_after, limit, scan_bytes, options } =>
                reader.search_expression_page(generation, expression, start_after, limit, scan_bytes, options, &mut stop),
            Command::FindRegexPage { generation, pattern, start_after, limit, scan_bytes } =>
                reader.search_regex_page(generation, pattern, start_after, limit, scan_bytes, &mut stop),
            Command::Hit { generation, index, context } => reader.hit_window(generation, index, context, &mut stop),
            Command::CopyRange { start, end } => reader.copy_range(start, end, &mut stop),
            Command::ResolveSelection { window_start, window_end, utf8_start, utf8_end } =>
                reader.resolve_selection(window_start, window_end, utf8_start, utf8_end, &mut stop),
            Command::IdentifierAtCaret { window_start, window_end, utf8_caret } =>
                reader.identifier_at_caret(window_start, window_end, utf8_caret, &mut stop),
            Command::MatchingDelimiter { start, end } => reader.matching_delimiter(start, end, &mut stop),
            Command::EnclosingBlock { start, end } => reader.enclosing_block(start, end, &mut stop),
            Command::CopyHit { generation, index } => reader.copy_hit(generation, index, &mut stop),
            Command::Outline { generation, options } => reader.prepare_outline(generation, options, &mut stop),
            Command::Symbols { generation, needle, mode, start, limit } => reader.symbol_page(generation, needle, mode, start, limit, &mut stop),
            Command::Symbol { generation, id, context } => reader.symbol_window(generation, id, context, &mut stop),
            Command::CopySymbol { generation, id, whole_declaration } => reader.copy_symbol(generation, id, whole_declaration, &mut stop),
            Command::ClearOutline { generation } => reader.clear_outline(generation, &mut stop),
            Command::References { generation, name, max_items } => reader.prepare_references(generation, name, max_items, &mut stop),
            Command::ReferencesWindow { generation, name, max_items, count_all_matches, result_offset } =>
                reader.prepare_references_window(generation, name, max_items, count_all_matches, result_offset, &mut stop),
            Command::ReferencesMatchingWindow { generation, name, max_items, case_sensitive, count_all_matches, result_offset } =>
                reader.prepare_references_matching_window(generation, name, max_items, case_sensitive,
                    count_all_matches, result_offset, &mut stop),
            Command::ReferencePage { generation, start, limit } => reader.reference_page(generation, start, limit, &mut stop),
            Command::Reference { generation, id, context } => reader.reference_window(generation, id, context, &mut stop),
            Command::CopyReference { generation, id } => reader.copy_reference(generation, id, &mut stop),
            Command::ClearReferences { generation } => reader.clear_references(generation, &mut stop),
            Command::Document { generation, options } => reader.prepare_document(generation, options, &mut stop),
            Command::DocumentWindow { generation, first, count } => reader.document_window(generation, first, count, &mut stop),
            Command::DocumentFind { generation, needle, first, count } => reader.find_document(generation, needle, first, count, &mut stop),
            Command::DocumentDisplay { generation, width_points } => reader.prepare_document_display(generation, width_points, &mut stop),
            Command::DocumentDisplayPage { generation, first, count } => reader.document_display_page(generation, first, count, &mut stop),
            Command::DocumentDisplayFromSource { generation, offset, count } => reader.document_display_from_source(generation, offset, count, &mut stop),
            Command::DocumentDisplayFont { generation, index, offset, count } => reader.document_display_font(generation, index, offset, count, &mut stop),
            Command::DocumentDisplayCopy { generation, width_points, item_index, start, end, mode } =>
                reader.copy_document_display_selection(generation, width_points, item_index, start, end, mode, &mut stop),
            Command::DocumentImagesAuthorize { generation, root, source_relative } =>
                reader.authorize_document_images(generation, root, source_relative, &mut stop),
            Command::DocumentImagePrepare { generation, item_index, request_id } =>
                reader.prepare_document_image(generation, item_index, request_id, &mut stop),
            Command::DocumentImageChunk { generation, item_index, request_id, offset, count } =>
                reader.document_image_chunk(generation, item_index, request_id, offset, count, &mut stop),
            Command::DocumentHeadings { generation, first, count } => reader.document_headings(generation, first, count, &mut stop),
            Command::DocumentHeading { generation, slug, count } => reader.document_at_heading(generation, slug, count, &mut stop),
            Command::DocumentLinksPrepare { generation, max_links } => reader.prepare_document_links(generation, max_links, &mut stop),
            Command::DocumentLinks { generation, first, count } => reader.document_links(generation, first, count, &mut stop),
            Command::DocumentLink { generation, id, count } => reader.document_link(generation, id, count, &mut stop),
            Command::DocumentFromSource { generation, offset, count } => reader.document_at_source(generation, offset, count, &mut stop),
            Command::DocumentSource { generation, start, end, context } => reader.document_selection_source(generation, start, end, context, &mut stop),
            Command::DocumentCopy { generation, start, end, mode } => reader.copy_document_selection(generation, start, end, mode, &mut stop),
            Command::ClearDocument { generation } => reader.clear_document(generation, &mut stop),
        };
        cell.validate(epoch)?;
        result.map_err(AccessError::from)
    }
    /// Invalidate the current operation without locking source/query state. The
    /// immutable capture remains open; a later operation starts in the new epoch.
    /// No worker is killed and no foreign filesystem call gains a hard deadline.
    pub(super) fn cancel(&self, handle: u64) -> Result<(), AccessError> {
        let cell = self.get(handle)?;
        if cell.closed.load(Ordering::Acquire) { return Err(AccessError::Closed); }
        if cell.epoch.fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_add(1)).is_err() {
            cell.closed.store(true, Ordering::Release);
            return Err(AccessError::IdentityExhausted);
        }
        Ok(())
    }
    /// Nonblocking with respect to active source work. Destruction of the final
    /// (bounded) source allocation is worker work and happens outside the table.
    pub(super) fn close(&self, handle: u64) -> Result<(), AccessError> {
        let removed = {
            let mut cells = lock(&self.cells)?;
            let position = cells.iter().position(|c| c.as_ref().is_some_and(|c| c.id == handle))
                .ok_or(AccessError::UnknownHandle)?;
            let cell = cells[position].take().ok_or(AccessError::UnknownHandle)?;
            cell.closed.store(true, Ordering::Release);
            cell
        };
        drop(removed);
        Ok(())
    }
    #[cfg(all(test, unix))]
    pub(super) fn supply(&self, handle: u64, bytes: &[u8]) -> Result<HostResponse, AccessError> {
        self.initialize(handle, |owner, stop| ReaderSession::from_bytes(owner, Path::new("retained.rs"), bytes, stop), || false)
    }
}
fn lock<T>(mutex: &Mutex<T>) -> Result<MutexGuard<'_, T>, AccessError> {
    mutex.try_lock().map_err(|error| match error {
        TryLockError::WouldBlock => AccessError::Busy, TryLockError::Poisoned(_) => AccessError::Poisoned,
    })
}
// One identity source for every retained C handle kind in this loaded library.
pub(super) fn fresh_handle() -> Result<u64, AccessError> { allocate_handle(&NEXT_HANDLE) }
fn allocate_handle(next: &AtomicU64) -> Result<u64, AccessError> {
    next.fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_add(1))
        .map_err(|_| AccessError::IdentityExhausted)
}

#[cfg(all(test, unix))]
#[path = "reader_sessions_tests.rs"]
mod tests;
#[cfg(all(test, unix))]
#[path = "reader_outline_sessions_tests.rs"]
mod outline_tests;
#[cfg(all(test, unix))]
#[path = "reader_references_sessions_tests.rs"]
mod references_tests;
#[cfg(all(test, unix))]
#[path = "reader_document_sessions_tests.rs"]
mod document_tests;
#[cfg(all(test, unix))]
#[path = "reader_fork_tests.rs"]
mod fork_tests;
#[cfg(all(test, unix))]
#[path = "reader_comparison_sessions_tests.rs"]
mod comparison_tests;

#[cfg(all(test, unix))]
#[path = "reader_selection_sessions_tests.rs"]
mod selection_tests;

#[cfg(all(test, unix))]
#[path = "reader_delimiter_sessions_tests.rs"]
mod delimiter_tests;

#[cfg(all(test, unix))]
#[path = "reader_export_sessions_tests.rs"]
mod export_tests;
