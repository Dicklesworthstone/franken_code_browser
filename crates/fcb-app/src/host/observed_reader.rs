#![forbid(unsafe_code)]

//! Bounded reading of ONE explicitly opened regular file, without retaining it
//! in full. This is a separate capability from the immutable `ReaderSession`.
//! Opening observes metadata only. Each window reads a fresh source revision;
//! retained windows and copies use only their original owned extent bytes.
//!
//! The host retains its selected-file or root grant and runs every call/drop on
//! a worker. Root-relative opening checks each selected component; exact-file
//! opening admits only the named file without discovering or granting its
//! parent. Both use the same no-follow regular-file opener. This is not a claim
//! of race-safe confinement against hostile ancestor replacement. An opened
//! descriptor does not follow later pathname replacements. Reopen explicitly
//! to observe those.
//!
//! `fcb.observed-reader/1` uses decimal-string integers and reversible absolute
//! path bytes. Window receipts distinguish requested/captured/visible ranges,
//! extent-only SHA-256, before/after lengths and metadata consistency. Neither
//! a matching stat nor an extent digest identifies a whole immutable file.
//! Declared encoding belongs to each observation; no earlier BOM is reused.
//! Logical text is not qualified paragraph shaping or a global line index.
//! Explicit bounded searches scan this same open object and retain only exact
//! match witnesses. Showing surrounding current bytes is a separate window
//! observation; it cannot silently replace the bytes behind an older hit.

mod comparison;
mod export;
mod lines;
pub(crate) mod position;
mod search;
mod selection;
pub use comparison::ObservedReaderComparisonLimits;
pub use export::{MAX_OBSERVED_READER_EXPORT_BYTES, MAX_OBSERVED_READER_EXPORT_CHUNK_BYTES,
    MAX_OBSERVED_READER_EXPORT_READ_CALLS, MAX_OBSERVED_READER_EXPORT_WRITE_CALLS};
pub use lines::{MAX_OBSERVED_READER_LINES, MAX_OBSERVED_READER_LINE_READ_CALLS,
    MAX_OBSERVED_READER_LINE_SCAN_BYTES};
pub use search::{ObservedReaderSearchKind, MAX_OBSERVED_READER_MATCHES, MAX_OBSERVED_READER_NEEDLE_BYTES,
    MAX_OBSERVED_READER_OCCURRENCE_BYTES, MAX_OBSERVED_READER_RAW_NEEDLE_BYTES,
    MAX_OBSERVED_READER_REGEX_WORK, MAX_OBSERVED_READER_REGEX_PATTERN_BYTES,
    MAX_OBSERVED_READER_SCAN_BYTES, MAX_OBSERVED_READER_SEARCH_CALLS};

use std::{fs, mem::size_of, path::{Path, PathBuf}, sync::Arc};
use fcb::{ArenaOwnerId, BrowserSession, ByteLength, ByteOffset, ByteRange, FileId, SourceRevision};
use fcb::search::{CaptureRequest, DetectedEncoding, ExtentConsistency, ExtentError,
    ExtentReadState, ExtentReadStats, ExtentStepBudget, ExtentText, ExtentViewError,
    ExtentWindowRequest, FileRangeReader, ObservedExtent, QueryGeneration,
    ResourceAllocationId, ResourceBudget};
use fcb::source::{NormalizedPath, SourceError};
use fcb::analysis::comparison::ComparisonError;
use fcb::store::{Sha256, Sha256Digest};
use fcb_core::ResourceLease;
use crate::{AppError, EXIT_OK, EXIT_PARTIAL, MANAGED_BYTES, input, workspace};
use crate::output::{MAX_RESPONSE_BYTES, Output, OutputError};
use super::HostResponse;

pub const MAX_OBSERVED_READER_WINDOW_BYTES: usize = 256 * 1024;
pub const MAX_OBSERVED_READER_OBSERVATIONS: usize = 8;
pub const MAX_OBSERVED_READER_READ_CALLS: u64 = 4096;
const MAX_PATH_BYTES: usize = 16_384;
const MAX_PATH_COMPONENTS: usize = 256;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObservedReaderEncoding { Utf8, Utf16Le, Utf16Be }
impl ObservedReaderEncoding {
    pub const fn code(self) -> &'static str {
        match self { Self::Utf8 => "utf8", Self::Utf16Le => "utf16le", Self::Utf16Be => "utf16be" }
    }
    fn for_extent(self, extent: &ObservedExtent) -> DetectedEncoding {
        match self {
            Self::Utf8 => DetectedEncoding::Utf8 { has_bom: extent.range().start().get() == 0
                && extent.bytes().starts_with(&[0xef, 0xbb, 0xbf]) },
            Self::Utf16Le => DetectedEncoding::Utf16Le,
            Self::Utf16Be => DetectedEncoding::Utf16Be,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObservedReaderError {
    App(AppError), Source(SourceError), Extent(ExtentError), View(ExtentViewError),
    Comparison(ComparisonError),
    InvalidPath, InvalidLimits, InvalidRange, MissingObservation, ObservationChanged,
    StaleQuery, MissingHit, SearchHitChanged, SearchContextUnavailable, ExpressionScopeUnsupported, LineMissing, LineScanByteLimit,
    LineOutputByteLimit, LineReadCallLimit, PositionColumnMissing, PositionScanByteLimit,
    PositionReadCallLimit, Canceled, IdentityExhausted,
}
impl ObservedReaderError {
    pub fn is_canceled(&self) -> bool {
        match self {
            Self::Canceled | Self::Source(SourceError::Canceled) => true,
            Self::Extent(error) | Self::App(AppError::Extent(error)) => extent_canceled(*error),
            Self::View(error) | Self::App(AppError::View(error)) => view_canceled(*error),
            Self::App(error) => error.is_canceled(),
            Self::Comparison(ComparisonError::Canceled) => true,
            _ => false,
        }
    }
}
impl std::fmt::Display for ObservedReaderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::App(error) => write!(f, "{error}"), Self::Source(error) => write!(f, "{error}"),
            Self::Extent(error) => write!(f, "{error}"), Self::View(error) => write!(f, "{error}"),
            Self::Comparison(error) => write!(f, "{error}"),
            Self::InvalidPath => f.write_str("OBSERVED_READER_INVALID_PATH"),
            Self::InvalidLimits => f.write_str("OBSERVED_READER_INVALID_LIMITS"),
            Self::InvalidRange => f.write_str("OBSERVED_READER_INVALID_RANGE"),
            Self::MissingObservation => f.write_str("OBSERVED_READER_OBSERVATION_UNAVAILABLE"),
            Self::ObservationChanged => f.write_str("OBSERVED_READER_LENGTH_CHANGED_DURING_ADMISSION"),
            Self::StaleQuery => f.write_str("OBSERVED_READER_STALE_QUERY"),
            Self::MissingHit => f.write_str("OBSERVED_READER_MISSING_HIT"),
            Self::SearchHitChanged => f.write_str("OBSERVED_READER_SEARCH_HIT_CHANGED"),
            Self::SearchContextUnavailable => f.write_str("OBSERVED_READER_SEARCH_CONTEXT_UNAVAILABLE"),
            Self::ExpressionScopeUnsupported => f.write_str("OBSERVED_READER_EXPRESSION_SCOPE_UNSUPPORTED"),
            Self::LineMissing => f.write_str("OBSERVED_READER_LINE_MISSING"),
            Self::LineScanByteLimit => f.write_str("OBSERVED_READER_LINE_SCAN_BYTE_LIMIT"),
            Self::LineOutputByteLimit => f.write_str("OBSERVED_READER_LINE_OUTPUT_BYTE_LIMIT"),
            Self::LineReadCallLimit => f.write_str("OBSERVED_READER_LINE_READ_CALL_LIMIT"),
            Self::PositionColumnMissing => f.write_str("OBSERVED_READER_COLUMN_MISSING"),
            Self::PositionScanByteLimit => f.write_str("OBSERVED_READER_POSITION_SCAN_BYTE_LIMIT"),
            Self::PositionReadCallLimit => f.write_str("OBSERVED_READER_POSITION_READ_CALL_LIMIT"),
            Self::Canceled => f.write_str("OBSERVED_READER_CANCELED"),
            Self::IdentityExhausted => f.write_str("OBSERVED_READER_IDENTITY_EXHAUSTED"),
        }
    }
}
impl std::error::Error for ObservedReaderError {}
impl From<AppError> for ObservedReaderError { fn from(error: AppError) -> Self { Self::App(error) } }
impl From<SourceError> for ObservedReaderError { fn from(error: SourceError) -> Self { Self::Source(error) } }
impl From<ExtentError> for ObservedReaderError { fn from(error: ExtentError) -> Self { Self::Extent(error) } }
impl From<ExtentViewError> for ObservedReaderError { fn from(error: ExtentViewError) -> Self { Self::View(error) } }
impl From<ComparisonError> for ObservedReaderError { fn from(error: ComparisonError) -> Self { Self::Comparison(error) } }
impl From<OutputError> for ObservedReaderError { fn from(error: OutputError) -> Self { Self::App(error.into()) } }

// Keep raw payloads, not decoder maps: eight worst-case non-ASCII maps would
// multiply memory unnecessarily. Replay decodes this same bounded owned data.
#[derive(Clone, Copy)]
enum WindowAnchor { Offset(u64), Tail }

#[derive(Clone)]
struct Observation {
    extent: ObservedExtent,
    plan: ExtentWindowRequest,
    requested_bytes: usize,
    encoding: ObservedReaderEncoding,
    sha256: Sha256Digest,
    io: ExtentReadStats,
    find_hit: Option<search::FindHit>,
    line_navigation: Option<lines::LineNavigation>,
    position_navigation: Option<position::PositionNavigation>,
}

/// Each session requires a fresh non-reused owner. All accepted observations
/// remain immutable, including after live writes. At most eight raw extents
/// survive; an evicted ID fails rather than rereading its old coordinates.
pub struct ObservedReaderSession {
    reader: FileRangeReader,
    // Duplicated from the admitted descriptor, never reopened by pathname.
    // Positioned scan reads do not move the range reader's shared file cursor.
    search_file: fs::File,
    path: PathBuf,
    initial_length: ByteLength,
    observations: [Option<Observation>; MAX_OBSERVED_READER_OBSERVATIONS],
    next_slot: usize,
    last_observation: u64,
    last_query_attempt: u64,
    last_comparison_attempt: u64,
    query: Option<Arc<search::AcceptedSearch>>,
    next_allocation: u64,
    source_bytes_read: u64,
    read_calls: u64,
    budget: ResourceBudget,
    _lease: ResourceLease,
}

/// A verified selection from one retained observation. The extent keeps its
/// original evidence and lease; the path is provenance, never new authority.
/// Borrowing this record does not reopen, stat, seek or read the live file.
pub struct RetainedObservedSelection<'a> {
    pub extent: ObservedExtent,
    pub path: &'a Path,
    pub encoding: DetectedEncoding,
    pub selection: ByteRange,
}
impl ObservedReaderSession {
    /// Open the CURRENT explicitly selected root-relative native path. No
    /// catalog/search capture is accepted or silently substituted by this API.
    /// Only metadata is read. The caller retains current access until close.
    pub fn open(owner: ArenaOwnerId, root: &Path, relative: &[u8],
        mut canceled: impl FnMut() -> bool) -> Result<Self, ObservedReaderError> {
        check(&mut canceled)?;
        validate_paths(root, relative)?;
        let (budget, lease) = Self::admit(owner)?;
        let root = input::absolute(root)?;
        let mut parts = relative.split(|byte| *byte == b'/');
        let mut selected = NormalizedPath::from_dirent_name(parts.next().ok_or(ObservedReaderError::InvalidPath)?)?;
        for part in parts { check(&mut canceled)?; selected = selected.join_segment(part)?; }
        check(&mut canceled)?;
        let metadata = fs::symlink_metadata(&root).map_err(|_| AppError::Io)?;
        if metadata.file_type().is_symlink() { return Err(AppError::Symlink.into()); }
        if !metadata.is_dir() { return Err(ObservedReaderError::InvalidPath); }
        // Preserve the original root spelling in receipts and existing
        // diagnostics. The descriptor open independently enforces the scope.
        let path = workspace::checked_source_path(&root, &selected)?;
        check(&mut canceled)?;
        let (file, metadata) = input::open_scoped_regular(&root, &selected)?;
        Self::from_opened_file(owner, path, file, metadata, budget, lease, &mut canceled)
    }

    /// Open only the CURRENT explicitly selected absolute native file path.
    /// The parent is not inspected or admitted as a project. The caller keeps
    /// this file's native access alive until close; opening reads metadata only.
    /// The path remains a lossless label for the admitted descriptor, not an
    /// immutable capture or authority to open another file beside it.
    pub fn open_file(owner: ArenaOwnerId, absolute_path: &Path,
        mut canceled: impl FnMut() -> bool) -> Result<Self, ObservedReaderError> {
        check(&mut canceled)?;
        validate_file_path(absolute_path)?;
        let (budget, lease) = Self::admit(owner)?;
        let path = absolute_path.to_path_buf();
        check(&mut canceled)?;
        let (file, metadata) = input::open_regular(&path)?;
        Self::from_opened_file(owner, path, file, metadata, budget, lease, &mut canceled)
    }

    fn admit(owner: ArenaOwnerId) -> Result<(ResourceBudget, ResourceLease), ObservedReaderError> {
        let budget = crate::managed_budget(owner, ByteLength::new(MANAGED_BYTES)).map_err(|_| AppError::Admission)?;
        // Admission includes temporary path/segment overlap, the retained path
        // and all fixed observation slots, before path allocation or native I/O.
        let lease = budget.try_reserve_managed(owner, allocation(1)?,
            ByteLength::new((256 * 1024 + size_of::<Self>()) as u64)).map_err(|_| AppError::Admission)?;
        Ok((budget, lease))
    }

    fn from_opened_file(owner: ArenaOwnerId, path: PathBuf, file: fs::File, metadata: fs::Metadata,
        budget: ResourceBudget, lease: ResourceLease, canceled: &mut impl FnMut() -> bool)
        -> Result<Self, ObservedReaderError> {
        check(canceled)?;
        let search_file = file.try_clone().map_err(|_| AppError::Io)?;
        let file_id = FileId::new(owner, 1).map_err(|_| ObservedReaderError::IdentityExhausted)?;
        let reader = FileRangeReader::new(file_id, file)?;
        check(canceled)?;
        Ok(Self { reader, search_file, path, initial_length: ByteLength::new(metadata.len()),
            observations: std::array::from_fn(|_| None), next_slot: 0, last_observation: 0,
            last_query_attempt: 0, last_comparison_attempt: 0, query: None,
            next_allocation: 2, source_bytes_read: 0, read_calls: 0, budget, _lease: lease })
    }

    /// Stored metadata and actual cumulative I/O counters; performs no stat or
    /// payload read. Initial length is explicitly the opening observation.
    pub fn info(&mut self, mut canceled: impl FnMut() -> bool) -> Result<HostResponse, ObservedReaderError> {
        check(&mut canceled)?;
        let mut out = self.output("info")?;
        out.literal(",\"initial_observed_length\":")?; out.integer(self.initial_length.get())?;
        out.literal(",\"payload_bytes_read\":")?; out.integer(self.source_bytes_read)?;
        out.literal(",\"read_calls\":")?; out.integer(self.read_calls)?;
        out.literal(",\"cache_capacity\":")?; out.integer(MAX_OBSERVED_READER_OBSERVATIONS as u64)?;
        out.literal(",\"retained_payload_bytes\":")?;
        out.integer(self.observations.iter().flatten().map(|page| page.extent.bytes().len() as u64).sum())?;
        out.literal(",\"retained_copied_bytes\":")?;
        out.integer(self.observations.iter().flatten().map(|page| search::copied_context_bytes(page.find_hit.as_ref())).sum())?;
        let mut ids: [u64; MAX_OBSERVED_READER_OBSERVATIONS] = std::array::from_fn(|i|
            self.observations[i].as_ref().map_or(0, |page| page.extent.request().revision().get()));
        ids.sort_unstable();
        out.literal(",\"retained_observations\":[")?;
        for (position, id) in ids.into_iter().filter(|id| *id != 0).enumerate() {
            if position > 0 { out.literal(",")?; }
            out.integer(id)?;
        }
        out.literal("]")?;
        search::encode_search_info(&mut out, self.query.as_deref())?;
        out.literal("}\n")?;
        self.finish_output(out, EXIT_OK, &mut canceled)
    }

    /// One bounded current-file observation. Failed/canceled attempts consume
    /// their revision and actual I/O, but cannot evict any accepted observation.
    /// Scalars/CRLF may adjust the visible bounds; no prefix scan is performed.
    pub fn read_window(&mut self, offset: u64, bytes: usize, encoding: ObservedReaderEncoding,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, ObservedReaderError> {
        self.read_anchored_window(WindowAnchor::Offset(offset), bytes, encoding, &mut canceled)
    }

    /// Read a bounded suffix using the length of this opened descriptor at
    /// request time, including after append or truncation. The final visible
    /// boundary is EOF even when the start lands inside a scalar or CRLF.
    pub fn read_tail(&mut self, bytes: usize, encoding: ObservedReaderEncoding,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, ObservedReaderError> {
        self.read_anchored_window(WindowAnchor::Tail, bytes, encoding, &mut canceled)
    }

    fn read_anchored_window(&mut self, anchor: WindowAnchor, bytes: usize,
        encoding: ObservedReaderEncoding, canceled: &mut impl FnMut() -> bool)
        -> Result<HostResponse, ObservedReaderError> {
        let revision = self.next_revision()?;
        let candidate = self.capture_window(revision, anchor, bytes, encoding, canceled)?;
        let command = match anchor {
            WindowAnchor::Offset(_) => "window",
            WindowAnchor::Tail => {
                if !candidate.extent.request_filled()
                    || candidate.extent.consistency() != ExtentConsistency::UnchangedMetadata {
                    return Err(ObservedReaderError::ObservationChanged);
                }
                "tail"
            }
        };
        let response = self.page_response(command, &candidate, true, canceled)?;
        self.accept_observation(candidate);
        Ok(response)
    }

    fn capture_window(&mut self, revision: SourceRevision, anchor: WindowAnchor, bytes: usize,
        encoding: ObservedReaderEncoding, canceled: &mut impl FnMut() -> bool)
        -> Result<Observation, ObservedReaderError> {
        check(canceled)?;
        if !(4..=MAX_OBSERVED_READER_WINDOW_BYTES).contains(&bytes) { return Err(ObservedReaderError::InvalidLimits); }
        // Refuse before reading if cumulative accounting could no longer be
        // represented. Failed native reads spend these allowances too.
        self.source_bytes_read.checked_add((MAX_OBSERVED_READER_WINDOW_BYTES + 16) as u64)
            .ok_or(ObservedReaderError::IdentityExhausted)?;
        self.read_calls.checked_add(MAX_OBSERVED_READER_READ_CALLS).ok_or(ObservedReaderError::IdentityExhausted)?;
        let length = self.reader.observed_length()?;
        // The decoder can floor an interior UTF-8 scalar, UTF-16 surrogate
        // pair or CRLF start by up to three original bytes. Leave this room
        // in a suffix request so clipping at the byte budget cannot lose EOF.
        let offset = match anchor {
            WindowAnchor::Offset(offset) => offset,
            WindowAnchor::Tail if length.get() <= bytes as u64 => 0,
            WindowAnchor::Tail => length.get() - (bytes as u64 - 3),
        };
        let plan = ExtentWindowRequest::new(ByteOffset::new(offset), bytes, length)?;
        let mut request = CaptureRequest::new(self.reader.file_id(), revision)?;
        if !plan.capture.is_empty() { request = request.with_range(plan.capture)?; }
        let [read_id] = self.allocations()?;
        let (captured, io) = capture(&mut self.reader, request, &self.budget, read_id, canceled);
        self.source_bytes_read += io.bytes_read; // Headroom was admitted above.
        self.read_calls += io.read_calls;
        let extent = captured?;
        // Planning and the read's initial stat are distinct observations. Do
        // not encode bounds planned from a different length as though identical.
        if extent.observed_length() != length { return Err(ObservedReaderError::ObservationChanged); }
        let sha256 = extent_sha256(extent.bytes(), canceled)?;
        Ok(Observation { extent, plan, requested_bytes: bytes, encoding, sha256, io,
            find_hit: None, line_navigation: None, position_navigation: None })
    }

    fn accept_observation(&mut self, candidate: Observation) {
        // Publication is a single infallible move after the final delivery
        // cancellation gate. A missing foreign reply can recover by ID/info.
        self.observations[self.next_slot] = Some(candidate);
        self.next_slot = (self.next_slot + 1) % MAX_OBSERVED_READER_OBSERVATIONS;
    }

    pub fn retained_window(&mut self, observation: u64, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, ObservedReaderError> {
        check(&mut canceled)?;
        let page = self.observation(observation)?.clone(); // Shares payload AND its lease.
        self.page_response("retained-window", &page, false, &mut canceled)
    }

    /// Retain an exact nonempty selection from the logical window the host
    /// accepted. Decoder context alone does not authorize a visible selection.
    /// Round-trip the original endpoints through the shared decoder so BOMs,
    /// surrogate pairs and malformed-input replacements cannot be split.
    pub fn retained_selection(&mut self, observation: u64, selection: ByteRange,
        mut canceled: impl FnMut() -> bool) -> Result<RetainedObservedSelection<'_>, ObservedReaderError> {
        check(&mut canceled)?;
        if selection.is_empty() || selection.len().get() > MAX_OBSERVED_READER_WINDOW_BYTES as u64 {
            return Err(ObservedReaderError::InvalidRange);
        }
        let page = self.observation(observation)?.clone();
        let ids = self.allocations()?;
        let text = decode(&page, &self.budget, ids, &mut canceled)?;
        let logical = text.source_to_text(selection)?;
        let selected = text.text_selection(logical)?;
        if selected.original_range != selection
            || selected.original_bytes != page.extent.range_bytes(selection)? {
            return Err(ObservedReaderError::InvalidRange);
        }
        check(&mut canceled)?;
        let encoding = page.encoding.for_extent(&page.extent);
        Ok(RetainedObservedSelection { extent: page.extent, path: &self.path, encoding, selection })
    }

    /// Retain exact original bytes selected in the observation's accepted byte
    /// window. This explicit byte route permits BOM bytes, malformed input and
    /// partial UTF-8/UTF-16 units without claiming that they form logical text.
    /// Decoder context outside the requested visible window is not selectable.
    /// No decoding, source I/O or new observation occurs.
    pub fn retained_byte_selection(&self, observation: u64, selection: ByteRange,
        mut canceled: impl FnMut() -> bool) -> Result<RetainedObservedSelection<'_>, ObservedReaderError> {
        check(&mut canceled)?;
        if selection.is_empty() || selection.len().get() > MAX_OBSERVED_READER_WINDOW_BYTES as u64 {
            return Err(ObservedReaderError::InvalidRange);
        }
        let page = self.observation(observation)?.clone();
        let available = page.extent.range();
        if selection.start() < page.plan.visible.start().max(available.start())
            || selection.end() > page.plan.visible.end().min(available.end()) {
            return Err(ObservedReaderError::InvalidRange);
        }
        page.extent.range_bytes(selection)?;
        check(&mut canceled)?;
        let encoding = page.encoding.for_extent(&page.extent);
        Ok(RetainedObservedSelection { extent: page.extent, path: &self.path, encoding, selection })
    }

    /// Exact retained bytes, never a live read or a clipboard side effect.
    /// A stale ID, unknown hole, reversed range or oversized copy is refused.
    pub fn copy_range(&mut self, observation: u64, start: u64, end: u64,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, ObservedReaderError> {
        check(&mut canceled)?;
        let selected = range(start, end)?;
        if selected.len().get() > MAX_OBSERVED_READER_WINDOW_BYTES as u64 { return Err(ObservedReaderError::InvalidLimits); }
        let page = self.observation(observation)?.clone();
        let bytes = page.extent.range_bytes(selected)?;
        let mut out = self.output("copy-range")?;
        encode_observation(&mut out, &page, false)?;
        out.literal(",\"copy_domain\":\"original-bytes\",\"original_range\":")?; out.range(selected)?;
        out.literal(",\"original_hex\":")?; out.hex(bytes)?;
        out.literal("}\n")?;
        self.finish_output(out, EXIT_OK, &mut canceled)
    }

    fn owner(&self) -> ArenaOwnerId { self.reader.file_id().owner() }
    fn next_revision(&mut self) -> Result<SourceRevision, ObservedReaderError> {
        self.last_observation = self.last_observation.checked_add(1).ok_or(ObservedReaderError::IdentityExhausted)?;
        SourceRevision::new(self.owner(), self.last_observation).map_err(|_| ObservedReaderError::IdentityExhausted)
    }
    fn observation(&self, id: u64) -> Result<&Observation, ObservedReaderError> {
        self.observations.iter().flatten().find(|page| page.extent.request().revision().get() == id)
            .ok_or(ObservedReaderError::MissingObservation)
    }
    fn allocations<const N: usize>(&mut self) -> Result<[ResourceAllocationId; N], ObservedReaderError> {
        let first = self.next_allocation;
        self.next_allocation = first.checked_add(N as u64).ok_or(ObservedReaderError::IdentityExhausted)?;
        Ok(std::array::from_fn(|i| ResourceAllocationId::new(first + i as u64).expect("checked nonzero allocation")))
    }
    fn page_response(&mut self, command: &str, page: &Observation, new_read: bool,
        canceled: &mut impl FnMut() -> bool) -> Result<HostResponse, ObservedReaderError> {
        check(canceled)?;
        if search::is_raw_hit(page.find_hit.as_ref()) {
            return self.byte_page_response(command, page, new_read, canceled);
        }
        let [decode_id, clipped_decode_id] = self.allocations()?;
        let text = decode(page, &self.budget, [decode_id, clipped_decode_id], canceled)?;
        self.page_response_decoded(command, page, &text, new_read, canceled)
    }
    /// Raw Find pages never invent text or require scalar boundary context.
    /// The byte window is clipped to the actual retained observation, including
    /// a search excerpt whose suffix stopped at a scan allowance.
    fn byte_page_response(&mut self, command: &str, page: &Observation, new_read: bool,
        canceled: &mut impl FnMut() -> bool) -> Result<HostResponse, ObservedReaderError> {
        check(canceled)?;
        let available = page.extent.range();
        let visible = range(page.plan.visible.start().get().max(available.start().get()),
            page.plan.visible.end().get().min(available.end().get()))?;
        let bytes = page.extent.range_bytes(visible)?;
        let mut out = self.output(command)?;
        encode_observation(&mut out, page, new_read)?;
        out.literal(",\"text_kind\":\"original-bytes\",\"visible_range\":")?; out.range(visible)?;
        out.literal(",\"boundaries_adjusted\":false,\"first_physical_line\":null,\"text\":null,\"original_hex\":")?;
        out.hex(bytes)?;
        out.literal(",\"has_replacements\":null,\"text_unavailable_reason\":\"raw-bytes\",\"next_offset\":")?;
        if !visible.is_empty() && visible.end().get() < page.extent.observed_length().get() {
            out.integer(visible.end().get())?;
        } else { out.literal("null")?; }
        search::encode_find_hit(&mut out, page.find_hit.as_ref())?;
        super::byte_window::encode(&mut out, page.plan.visible, &page.extent)?;
        out.literal("}\n")?;
        self.finish_output(out, if whole_observation(&page.extent) { EXIT_OK } else { EXIT_PARTIAL }, canceled)
    }
    fn page_response_decoded(&mut self, command: &str, page: &Observation, text: &ExtentText,
        new_read: bool, canceled: &mut impl FnMut() -> bool) -> Result<HostResponse, ObservedReaderError> {
        check(canceled)?;
        let mut out = self.output(command)?;
        encode_observation(&mut out, page, new_read)?;
        out.literal(",\"text_kind\":\"logical-observed-text-not-shaped\",\"visible_range\":")?; out.range(text.range())?;
        out.literal(",\"boundaries_adjusted\":")?; out.boolean(text.range() != page.plan.visible)?;
        out.literal(",\"first_physical_line\":")?;
        let first_line = page.line_navigation.and_then(|receipt| receipt.first_physical_line(page, text))
            .or_else(|| page.position_navigation.and_then(|receipt| receipt.first_physical_line(text)))
            .or_else(|| text.first_line_number().filter(|_| !text.range().is_empty()));
        if let Some(line) = first_line {
            out.integer(line)?;
        } else { out.literal("null")?; }
        out.literal(",\"text\":")?; out.quoted(text.text())?;
        out.literal(",\"original_hex\":")?; out.hex(page.extent.range_bytes(text.range())?)?;
        out.literal(",\"has_replacements\":")?; out.boolean(text.has_replacements())?;
        out.literal(",\"next_offset\":")?;
        if let Some(next) = text.next_offset() { out.integer(next.get())?; } else { out.literal("null")?; }
        search::encode_find_hit(&mut out, page.find_hit.as_ref())?;
        super::byte_window::encode(&mut out, page.plan.visible, &page.extent)?;
        out.literal("}\n")?;
        let exit = if whole_observation(&page.extent) { EXIT_OK } else { EXIT_PARTIAL };
        self.finish_output(out, exit, canceled)
    }
    fn output(&mut self, command: &str) -> Result<Output, ObservedReaderError> {
        let [id] = self.allocations()?;
        let mut out = Output::new(self.owner(), MAX_RESPONSE_BYTES, &self.budget, id)?;
        out.literal("{\"schema\":\"fcb.observed-reader/1\",\"status\":\"ok\",\"command\":")?; out.quoted(command)?;
        out.literal(",\"owner\":")?; out.integer(self.owner().get())?;
        out.literal(",\"file_id\":")?; out.integer(self.reader.file_id().get())?;
        out.literal(",\"path\":")?; out.path(&self.path)?;
        out.literal(",\"capture_kind\":\"observed-extent\",\"source_observation\":\"open-file-ranges-not-atomic\",\"whole_file_immutable\":false,\"native_presented\":false")?;
        Ok(out)
    }
    fn finish_output(&mut self, out: Output, exit_code: u8, canceled: &mut impl FnMut() -> bool)
        -> Result<HostResponse, ObservedReaderError> {
        check(canceled)?;
        let [id] = self.allocations()?;
        let length = out.as_bytes().len();
        let charge = length.checked_mul(2).and_then(|n| n.checked_add(size_of::<HostResponse>() + 16))
            .ok_or(AppError::Admission)?;
        let lease = self.budget.try_reserve_managed(self.owner(), id, ByteLength::new(charge as u64))
            .map_err(|_| AppError::Admission)?;
        let mut text = String::new(); text.try_reserve_exact(length).map_err(|_| AppError::Admission)?;
        if text.capacity() > length { return Err(AppError::Admission.into()); }
        text.push_str(std::str::from_utf8(out.as_bytes()).map_err(|_| AppError::InvalidRange)?);
        check(canceled)?;
        Ok(HostResponse { text, exit_code, _lease: lease })
    }
}

fn capture(reader: &mut FileRangeReader, request: CaptureRequest, budget: &ResourceBudget,
    allocation: ResourceAllocationId, canceled: &mut impl FnMut() -> bool)
    -> (Result<ObservedExtent, ObservedReaderError>, ExtentReadStats) {
    let mut io = ExtentReadStats::default();
    let result = (|| {
        check(canceled)?;
        let mut read = reader.begin(request, budget, allocation)?;
        while read.state() == ExtentReadState::Pending {
            if io.read_calls >= MAX_OBSERVED_READER_READ_CALLS { return Err(AppError::IoCallLimit.into()); }
            let calls = (MAX_OBSERVED_READER_READ_CALLS - io.read_calls).min(32) as usize;
            let result = read.step(ExtentStepBudget { max_bytes: 64 * 1024, max_calls: calls }, &mut *canceled);
            io = read.stats(); // Preserve spent work even when this step fails.
            result?;
        }
        Ok(read.finish(&mut *canceled)?)
    })();
    (result, io)
}

fn decode(page: &Observation, budget: &ResourceBudget, ids: [ResourceAllocationId; 2],
    canceled: &mut impl FnMut() -> bool) -> Result<ExtentText, ObservedReaderError> {
    // A byte-only page has no accepted Unicode selection map. Callers must use
    // exact original-byte copy; selection/Desk APIs cannot reinterpret it.
    if search::is_raw_hit(page.find_hit.as_ref()) { return Err(ObservedReaderError::InvalidRange); }
    let owner = page.extent.request().file().owner();
    let generation = QueryGeneration::new(owner, page.extent.request().revision().get())
        .map_err(|_| ObservedReaderError::IdentityExhausted)?;
    let view = BrowserSession::new(owner).open_extent(page.extent.clone())?;
    let encoding = page.encoding.for_extent(&page.extent);
    let text = view.decode(page.plan.visible, encoding, generation, budget, ids[0], &mut *canceled)?;
    if text.range().len().get() <= page.requested_bytes as u64 { return Ok(text); }
    // Flooring the start can expand a mid-scalar request by up to three bytes.
    // Ask the SAME decoder to clip the end, retaining its scalar/CRLF rules.
    // Drop the first map before allocating the replacement; no overlap spike.
    let end = text.range().start().get().checked_add(page.requested_bytes as u64)
        .ok_or(ObservedReaderError::InvalidRange)?;
    drop(text);
    Ok(view.decode(range(page.plan.visible.start().get(), end)?, encoding,
        generation, budget, ids[1], canceled)?)
}

fn encode_observation(out: &mut Output, page: &Observation, new_read: bool) -> Result<(), ObservedReaderError> {
    let extent = &page.extent;
    out.literal(",\"observation\":")?; out.integer(extent.request().revision().get())?;
    out.literal(",\"encoding\":")?; out.quoted(page.encoding.code())?;
    out.literal(",\"encoding_basis\":\"explicit-for-this-observation\",\"requested_offset\":")?;
    out.integer(page.plan.visible.start().get())?;
    out.literal(",\"requested_bytes\":")?; out.integer(page.requested_bytes as u64)?;
    out.literal(",\"requested_visible_range\":")?; out.range(page.plan.visible)?;
    out.literal(",\"requested_capture_range\":")?; out.range(page.plan.capture)?;
    out.literal(",\"observed_length\":")?; out.integer(extent.observed_length().get())?;
    out.literal(",\"final_observed_length\":")?;
    if let Some(length) = extent.final_length() { out.integer(length.get())?; } else { out.literal("null")?; }
    out.literal(",\"captured_range\":")?; out.range(extent.range())?;
    out.literal(",\"captured_bytes\":")?; out.integer(extent.bytes().len() as u64)?;
    out.literal(",\"extent_sha256\":")?; out.quoted(&page.sha256.to_hex())?;
    out.literal(",\"consistency\":")?;
    out.quoted(match extent.consistency() {
        ExtentConsistency::HostSupplied => "host-supplied-sequence",
        ExtentConsistency::UnchangedMetadata => "unchanged-metadata-not-atomic",
        ExtentConsistency::ChangedDuringRead => "changed-during-read",
        ExtentConsistency::ShortRead => "short-read",
        ExtentConsistency::MetadataUnavailable => "metadata-unavailable",
    })?;
    out.literal(",\"requested_capture_filled\":")?; out.boolean(extent.request_filled())?;
    out.literal(",\"whole_file_observed\":")?; out.boolean(whole_observation(extent))?;
    for (key, value) in [("observation_source_bytes_read", page.io.bytes_read), ("observation_read_calls", page.io.read_calls),
        ("additional_source_bytes_read", if new_read { page.io.bytes_read } else { 0 }),
        ("additional_read_calls", if new_read { page.io.read_calls } else { 0 })] {
        out.literal(",")?; out.quoted(key)?; out.literal(":")?; out.integer(value)?;
    }
    lines::encode_line_navigation(out, page.line_navigation)?;
    position::encode_position_navigation(out, page.position_navigation)?;
    search::encode_context_origin(out, page.find_hit.as_ref())?;
    Ok(())
}
fn whole_observation(extent: &ObservedExtent) -> bool {
    extent.request_filled() && extent.covers_whole_observation()
        && extent.consistency() == ExtentConsistency::UnchangedMetadata
}
fn extent_sha256(bytes: &[u8], canceled: &mut impl FnMut() -> bool) -> Result<Sha256Digest, ObservedReaderError> {
    let mut hash = Sha256::new();
    for chunk in bytes.chunks(64 * 1024) { check(canceled)?; hash.update(chunk); }
    check(canceled)?;
    Ok(hash.finalize())
}
fn range(start: u64, end: u64) -> Result<ByteRange, ObservedReaderError> {
    ByteRange::new(ByteOffset::new(start), ByteOffset::new(end)).map_err(|_| ObservedReaderError::InvalidRange)
}
fn allocation(id: u64) -> Result<ResourceAllocationId, ObservedReaderError> {
    ResourceAllocationId::new(id).map_err(|_| ObservedReaderError::IdentityExhausted)
}
fn check(canceled: &mut impl FnMut() -> bool) -> Result<(), ObservedReaderError> {
    if canceled() { Err(ObservedReaderError::Canceled) } else { Ok(()) }
}
fn extent_canceled(error: ExtentError) -> bool {
    matches!(error, ExtentError::Canceled | ExtentError::Source(SourceError::Canceled))
}
fn view_canceled(error: ExtentViewError) -> bool {
    match error { ExtentViewError::Canceled => true, ExtentViewError::Extent(error) => extent_canceled(error), _ => false }
}

fn validate_paths(root: &Path, relative: &[u8]) -> Result<(), ObservedReaderError> {
    if !input::NATIVE_FILE_SUPPORTED { return Err(AppError::UnsupportedPlatform.into()); }
    #[cfg(unix)] {
        use std::os::unix::ffi::OsStrExt;
        let root = root.as_os_str().as_bytes();
        if root.first() != Some(&b'/') || root.len() > MAX_PATH_BYTES || root.contains(&0)
            || (root != b"/" && root[1..].split(|byte| *byte == b'/').any(invalid_component))
            || relative.is_empty() || relative.contains(&0) || relative.len() > MAX_PATH_BYTES
            || relative.split(|byte| *byte == b'/').any(invalid_component)
            || relative.split(|byte| *byte == b'/').count() > MAX_PATH_COMPONENTS {
            return Err(ObservedReaderError::InvalidPath);
        }
        let separator = usize::from(root != b"/");
        if root.len().checked_add(separator).and_then(|n| n.checked_add(relative.len()))
            .is_none_or(|length| length > MAX_PATH_BYTES) { return Err(ObservedReaderError::InvalidPath); }
        Ok(())
    }
    #[cfg(not(unix))] { let _ = (root, relative); Err(AppError::UnsupportedPlatform.into()) }
}
fn validate_file_path(path: &Path) -> Result<(), ObservedReaderError> {
    if !input::NATIVE_FILE_SUPPORTED { return Err(AppError::UnsupportedPlatform.into()); }
    #[cfg(unix)] {
        use std::os::unix::ffi::OsStrExt;
        let bytes = path.as_os_str().as_bytes();
        if bytes.first() != Some(&b'/') || bytes.len() > MAX_PATH_BYTES || bytes.contains(&0)
            || bytes[1..].split(|byte| *byte == b'/').any(invalid_component)
            || bytes[1..].split(|byte| *byte == b'/').count() > MAX_PATH_COMPONENTS {
            return Err(ObservedReaderError::InvalidPath);
        }
        Ok(())
    }
    #[cfg(not(unix))] { let _ = path; Err(AppError::UnsupportedPlatform.into()) }
}
fn invalid_component(component: &[u8]) -> bool {
    component.is_empty() || component == b"." || component == b".."
}
