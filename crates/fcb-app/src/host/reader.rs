#![forbid(unsafe_code)]

//! A retained native-host reading session over ONE immutable source capture.
//! `open`, explicitly authorized document image acquisition and create-only
//! original-byte export perform I/O.
//! Windows, physical-line navigation,
//! search, outlines, Markdown previews and exact copies use retained bytes.
//! Live opening and safe supplied captures admit at most 32 MiB in full; this
//! is not out-of-core storage. Windows/copies remain at most 256 KiB, while
//! foreign supplied buffers, comparison, desk and document services keep their
//! own independent limits. Forks share captured backing and its reservation.
//! No self-referential index, new matcher, decoder, runtime or native UI exists
//! here. Calls are bounded synchronous worker operations, not redraw callbacks.

mod outline;
mod references;
mod comparison;
mod highlight;
mod position;
mod selection;
mod delimiter;
mod export;
mod passage;
mod search;
pub(crate) mod document;
mod document_display;
mod document_images;
mod document_links;
mod document_find;
#[cfg(test)]
mod shared_tests;
pub use outline::{ReaderOutlineOptions, MAX_READER_SYMBOL_PAGE, MAX_READER_SYMBOL_QUERY_BYTES};
pub use references::{MAX_READER_REFERENCE_PAGE, MAX_READER_REFERENCE_NAME_BYTES,
    MAX_READER_REFERENCES, MAX_READER_REFERENCE_SOURCE_BYTES};
pub use document::{DocumentCopyMode, ReaderDocumentOptions, MAX_READER_DOCUMENT_PAGE};
pub use document_find::{MAX_READER_DOCUMENT_FIND_NEEDLE_BYTES, MAX_READER_DOCUMENT_FIND_PAGE,
    MAX_READER_DOCUMENT_FIND_BYTES};
pub use document_images::{DocumentImageError, MAX_DOCUMENT_IMAGE_BYTES,
    MAX_DOCUMENT_IMAGE_CACHE_BYTES, MAX_DOCUMENT_IMAGE_CHUNK, MAX_DOCUMENT_IMAGES};
pub use comparison::ReaderComparisonLimits;
pub use position::ReaderColumnKind;
pub use selection::MAX_READER_SELECTION_WINDOW_BYTES;
pub use passage::ReaderRetainedPassage;
pub use search::ReaderFindOptions;
use outline::{AcceptedOutline, SelectionIdentity};
use references::AcceptedReferences;

use std::{mem::size_of, path::{Path, PathBuf}, sync::Arc};
use fcb::{ArenaOwnerId, BrowserSession, ByteLength, ByteOffset, ByteRange, FileId, SourceRevision};
use fcb::search::{CaptureRequest, CompleteCapture, DetectedEncoding, ExtentViewError,
    ObservedExtent, QueryGeneration, ReaderSearch, ResourceAllocationId, ResourceBudget,
    StreamReadError, StreamReadOptions, StreamReadState, StreamReadStep, StreamingNeedle, SymbolError};
use fcb::source::{SourceError, detect_encoding};
use fcb::source::line_index::{LineNumber, LineWindowError, LineWindowScanner, LineWindowStatus};
use fcb::store::{Sha256, Sha256Digest};
use fcb_core::{ResourceLease, ResourcePool};
use crate::{AppError, EXIT_OK, EXIT_PARTIAL, MANAGED_BYTES};
use crate::output::{Output, OutputError, MAX_RESPONSE_BYTES};
use super::{HostError, HostResponse};

/// Complete immutable observations, not out-of-core reading. This is separate
/// from the legacy whole-text/foreign supplied-buffer limit; larger captures
/// still return bounded windows and do not widen optional analysis/desk limits.
pub const MAX_READER_SOURCE_BYTES: usize = 32 * 1024 * 1024;
/// One shared document ledger covers accepted layouts, rich output, candidate
/// reflows and provenance scratch. The independent general reader ledger stays
/// at 256 MiB. Both local ceilings also consume the same aggregate host pool;
/// neither a new reader nor a reflow can mint another aggregate allowance.
/// These are conservative managed reservations, not measured process memory.
pub const MAX_READER_DOCUMENT_MANAGED_BYTES: u64 = 768 * 1024 * 1024;
pub const MAX_READER_WINDOW_BYTES: usize = 256 * 1024;
pub const MAX_READER_MATCHES: usize = 4096;
// Workspace queries admit 1024 UTF-8 bytes, but their actual source spelling
// can be wider after lowercase comparison (for example, Kelvin sign vs "k").
// Retained-reader activation searches that original spelling exactly.
pub const MAX_READER_NEEDLE_BYTES: usize = 4096;
/// Raw shared expression syntax has a separate, smaller UTF-8 admission limit.
pub const MAX_READER_EXPRESSION_BYTES: usize = fcb::search::MAX_QUERY_LEN;
pub const MAX_READER_CONTEXT_BYTES: usize = 16 * 1024;
const LINE_SCAN_STEP: usize = 64 * 1024;
const LINE_CHECKPOINTS: usize = MAX_READER_SOURCE_BYTES / LINE_SCAN_STEP + 1;
const WINDOW_BOUNDARY_BYTES: u64 = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReaderSessionError {
    Host(HostError), App(AppError), Source(SourceError), Stream(StreamReadError),
    View(ExtentViewError), Lines(LineWindowError), InvalidLimits, InvalidRange,
    StaleQuery, MissingHit, MissingLine, MissingColumn, Canceled, IdentityExhausted,
    Symbol(SymbolError), MissingOutline, UnsupportedOutlineLanguage,
    Reference(fcb::search::symbols::ReferenceError), MissingReferences,
    Document(fcb::document::reader::DocumentReadError), MissingDocument,
    DocumentDisplay(fcb::document::native_display::NativeDisplayError),
    DocumentImage(DocumentImageError),
    DocumentLinks(fcb::document::links::DocumentLinkError), MissingDocumentLinks, MissingDocumentLink,
    Comparison(fcb::analysis::comparison::ComparisonError),
    Delimiter(fcb::analysis::delimiters::DelimiterError),
    Query(fcb::search::QueryError), ExpressionScopeUnsupported,
    Regex(fcb::search::regex::RegexError), RegexSourceLimit, RegexByteLimit,
    RegexWorkLimit, RegexUnsupportedText, RegexMatchLimit,
}
impl std::fmt::Display for ReaderSessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Host(e) => write!(f, "{e}"), Self::App(e) => write!(f, "{e}"),
            Self::Source(e) => write!(f, "{e}"), Self::Stream(e) => write!(f, "{e}"),
            Self::View(e) => write!(f, "{e}"), Self::Lines(e) => write!(f, "{e}"),
            Self::Symbol(e) => write!(f, "{e}"), Self::Document(e) => write!(f, "{e}"),
            Self::DocumentDisplay(e) => write!(f, "{e}"),
            Self::DocumentImage(e) => write!(f, "{e}"),
            Self::Reference(e) => write!(f, "{e}"),
            Self::DocumentLinks(e) => write!(f, "{e}"),
            Self::Comparison(e) => write!(f, "{e}"),
            Self::Delimiter(e) => write!(f, "{e}"),
            Self::Query(e) => write!(f, "{e}"),
            Self::Regex(e) => write!(f, "{e}"),
            Self::RegexSourceLimit => f.write_str("READER_REGEX_SOURCE_LIMIT"),
            Self::RegexByteLimit => f.write_str("READER_REGEX_BYTE_LIMIT"),
            Self::RegexWorkLimit => f.write_str("READER_REGEX_WORK_LIMIT"),
            Self::RegexUnsupportedText => f.write_str("READER_REGEX_UNSUPPORTED_TEXT"),
            Self::RegexMatchLimit => f.write_str("READER_REGEX_MATCH_LIMIT"),
            Self::ExpressionScopeUnsupported => f.write_str("READER_SESSION_EXPRESSION_SCOPE_UNSUPPORTED"),
            Self::MissingDocument => f.write_str("READER_SESSION_NO_DOCUMENT"),
            Self::MissingDocumentLinks => f.write_str("READER_SESSION_NO_DOCUMENT_LINKS"),
            Self::MissingDocumentLink => f.write_str("READER_SESSION_MISSING_DOCUMENT_LINK"),
            Self::MissingOutline => f.write_str("READER_SESSION_NO_OUTLINE"),
            Self::MissingReferences => f.write_str("READER_SESSION_NO_REFERENCES"),
            Self::UnsupportedOutlineLanguage => f.write_str("READER_SESSION_OUTLINE_LANGUAGE_UNSUPPORTED"),
            Self::InvalidLimits => f.write_str("READER_SESSION_INVALID_LIMITS"),
            Self::InvalidRange => f.write_str("READER_SESSION_INVALID_RANGE"),
            Self::StaleQuery => f.write_str("READER_SESSION_STALE_QUERY"),
            Self::MissingHit => f.write_str("READER_SESSION_MISSING_HIT"),
            Self::MissingLine => f.write_str("READER_SESSION_MISSING_LINE"),
            Self::MissingColumn => f.write_str("READER_SESSION_MISSING_COLUMN"),
            Self::Canceled => f.write_str("READER_SESSION_CANCELED"),
            Self::IdentityExhausted => f.write_str("READER_SESSION_IDENTITY_EXHAUSTED"),
        }
    }
}
impl std::error::Error for ReaderSessionError {}
impl From<HostError> for ReaderSessionError { fn from(e: HostError) -> Self { Self::Host(e) } }
impl From<AppError> for ReaderSessionError { fn from(e: AppError) -> Self { Self::App(e) } }
impl From<SourceError> for ReaderSessionError { fn from(e: SourceError) -> Self { Self::Source(e) } }
impl From<StreamReadError> for ReaderSessionError { fn from(e: StreamReadError) -> Self { Self::Stream(e) } }
impl From<ExtentViewError> for ReaderSessionError { fn from(e: ExtentViewError) -> Self { Self::View(e) } }
impl From<LineWindowError> for ReaderSessionError { fn from(e: LineWindowError) -> Self { Self::Lines(e) } }
impl From<SymbolError> for ReaderSessionError { fn from(e: SymbolError) -> Self { Self::Symbol(e) } }
impl From<fcb::search::QueryError> for ReaderSessionError {
    fn from(e: fcb::search::QueryError) -> Self {
        if e == fcb::search::QueryError::Canceled { Self::Canceled } else { Self::Query(e) }
    }
}
impl From<fcb::search::regex::RegexError> for ReaderSessionError {
    fn from(e: fcb::search::regex::RegexError) -> Self { Self::Regex(e) }
}
impl From<fcb::search::symbols::ReferenceError> for ReaderSessionError {
    fn from(e: fcb::search::symbols::ReferenceError) -> Self { Self::Reference(e) }
}
impl From<fcb::analysis::comparison::ComparisonError> for ReaderSessionError {
    fn from(e: fcb::analysis::comparison::ComparisonError) -> Self { Self::Comparison(e) }
}
impl From<fcb::analysis::delimiters::DelimiterError> for ReaderSessionError {
    fn from(e: fcb::analysis::delimiters::DelimiterError) -> Self {
        if e == fcb::analysis::delimiters::DelimiterError::Canceled { Self::Canceled } else { Self::Delimiter(e) }
    }
}
impl From<OutputError> for ReaderSessionError { fn from(e: OutputError) -> Self { Self::App(e.into()) } }

struct AcceptedQuery {
    generation: u64,
    raw_bytes: bool,
    hits: Vec<ByteRange>,
    _lease: ResourceLease,
}

#[derive(Clone, Copy)]
enum WindowTarget {
    Selection(SelectionIdentity, ByteRange),
    RawSelection(u64, ByteRange),
    Position(position::ReaderPosition),
}

#[derive(Clone, Copy)]
struct LineWindowMetadata {
    first: u64,
    /// A false value makes requested_original_range a proven prefix of the
    /// requested lines, not a claim to know their final original-byte offset.
    range_complete: bool,
}

/// The host supplies a fresh, non-reused owner for each session. No method swaps
/// this capture for a live file. Opening a changed file requires a NEW session.
/// Returned JSON buffers retain their own leases and may coexist; native copies
/// after handoff remain the native host's separately owned storage.
pub struct ReaderSession {
    capture: CompleteCapture,
    // Computed once over the supplied original bytes, then copied with shared
    // capture backing. Info/forks never rehash a retained source.
    capture_sha256: Sha256Digest,
    path: PathBuf,
    encoding: DetectedEncoding,
    // Immutable lexical roles over this complete capture, prepared at most once
    // on a worker. Page navigation only clips these source-associated roles.
    highlight: Option<highlight::CaptureHighlight>,
    // Fixed capacity is charged by size_of::<Self> before session allocation.
    // Checkpoints reference only this immutable capture, never a live path.
    line_checkpoints: [Option<LineWindowScanner>; LINE_CHECKPOINTS],
    source_bytes_read: u64,
    read_calls: u64,
    file_observation: bool,
    query: Option<AcceptedQuery>,
    last_query_attempt: u64,
    outline: Option<AcceptedOutline>,
    last_outline_attempt: u64,
    references: Option<AcceptedReferences>,
    last_reference_attempt: u64,
    document: Option<fcb::document::reader::DocumentReader<'static>>,
    document_display: Option<fcb::document::native_display::NativeDocumentDisplay>,
    document_images: Option<document_images::DocumentImages>,
    document_links: Option<document_links::AcceptedDocumentLinks>,
    last_document_attempt: u64,
    last_comparison_attempt: u64,
    next_allocation: u64,
    budget: ResourceBudget,
    document_budget: ResourceBudget,
    // Forks retain the SAME source reservation, even after its originating
    // budget handle/session closes. Private reader state is charged separately.
    _source_lease: ResourceLease,
    _state_lease: ResourceLease,
}
impl ReaderSession {
    /// Admit a complete regular-file observation, including arbitrary bytes.
    /// The legacy read_text service uses the SAME bounded byte reader but has
    /// stricter UTF-8/NUL requirements and its own smaller payload limit for
    /// the text-only C return value. No prefix is substituted on admission failure.
    pub fn open(owner: ArenaOwnerId, path: &Path, max_source_bytes: usize,
        mut canceled: impl FnMut() -> bool) -> Result<Self, ReaderSessionError> {
        let raw = super::read_bytes_with_limit(path, max_source_bytes, MAX_READER_SOURCE_BYTES, &mut canceled)?;
        Self::from_observation(owner, path, raw, canceled)
    }

    /// Explicit project startup uses root-relative native names and never
    /// falls back to the ordinary absolute-path reader after a refusal.
    pub fn open_project_file(owner: ArenaOwnerId, root: &Path, relative: &[u8],
        max_source_bytes: usize, mut canceled: impl FnMut() -> bool) -> Result<Self, ReaderSessionError> {
        check(&mut canceled)?;
        let root_bytes = root.as_os_str().as_encoded_bytes();
        if root_bytes.first() != Some(&b'/') || root_bytes.contains(&0)
            || (root_bytes != b"/" && root_bytes[1..].split(|b| *b == b'/')
                .any(|s| s.is_empty() || s == b"." || s == b".."))
            || root_bytes.len().saturating_add(usize::from(root_bytes != b"/"))
                .saturating_add(relative.len()) > 16_384
            || relative.split(|b| *b == b'/').count() > 256 {
            return Err(ReaderSessionError::InvalidRange);
        }
        let mut names = relative.split(|b| *b == b'/');
        let mut selected = fcb::source::NormalizedPath::from_dirent_name(names.next().ok_or(ReaderSessionError::InvalidRange)?)?;
        for name in names { check(&mut canceled)?; selected = selected.join_segment(name)?; }
        let raw = super::read_regular_bytes(max_source_bytes, MAX_READER_SOURCE_BYTES,
            || crate::input::open_scoped_regular(root, &selected), &mut canceled)?;
        Self::from_observation(owner, &root.join(selected.raw().to_path_buf()), raw, canceled)
    }

    fn from_observation(owner: ArenaOwnerId, path: &Path, raw: super::HostBytes,
        mut canceled: impl FnMut() -> bool) -> Result<Self, ReaderSessionError> {
        let mut session = Self::from_bytes(owner, path, &raw.bytes, &mut canceled)?;
        session.source_bytes_read = raw.bytes.len() as u64;
        session.read_calls = raw.read_calls;
        session.file_observation = true;
        check(&mut canceled)?;
        Ok(session)
    }

    /// Explicit supplied-source route. Copies only the bounded supplied capture;
    /// does not inspect the path or acquire filesystem authority from its label.
    pub fn from_bytes(owner: ArenaOwnerId, path: &Path, bytes: &[u8],
        canceled: impl FnMut() -> bool) -> Result<Self, ReaderSessionError> {
        let budget = crate::managed_budget(owner, ByteLength::new(MANAGED_BYTES)).map_err(|_| AppError::Admission)?;
        Self::from_bytes_with_budget(owner, path, bytes, budget, canceled)
    }

    /// Admit supplied bytes under an explicit host-owned aggregate pool. The
    /// local reader/document limits remain unchanged; forks and comparison
    /// scratch inherit this pool. Only the supplied pool's capacity is consumed.
    pub fn from_bytes_in_pool(owner: ArenaOwnerId, path: &Path, bytes: &[u8],
        pool: &ResourcePool, canceled: impl FnMut() -> bool) -> Result<Self, ReaderSessionError> {
        let budget = ResourceBudget::new_in_pool(owner, ByteLength::new(MANAGED_BYTES), pool)
            .map_err(|_| AppError::Admission)?;
        Self::from_bytes_with_budget(owner, path, bytes, budget, canceled)
    }

    fn from_bytes_with_budget(owner: ArenaOwnerId, path: &Path, bytes: &[u8],
        budget: ResourceBudget, mut canceled: impl FnMut() -> bool) -> Result<Self, ReaderSessionError> {
        check(&mut canceled)?;
        if bytes.len() > MAX_READER_SOURCE_BYTES || path.as_os_str().is_empty()
            || path.as_os_str().len() > 16_384 { return Err(ReaderSessionError::InvalidLimits); }
        let pool = budget.pool().ok_or(AppError::Admission)?;
        let document_budget = ResourceBudget::new_in_pool(owner,
            ByteLength::new(MAX_READER_DOCUMENT_MANAGED_BYTES), &pool).map_err(|_| AppError::Admission)?;
        // Preserve the conservative copy/overlap envelope once per supplied
        // source, not once per pin. Every reader separately admits private state
        // and path/checkpoint capacity before either allocation is constructed.
        let charge = bytes.len().checked_mul(2).and_then(|n| n.checked_add(64))
            .ok_or(AppError::Admission)?;
        let source_lease = budget.try_reserve_managed(owner, ResourceAllocationId::new(1).map_err(|_| AppError::Admission)?,
            ByteLength::new(charge as u64)).map_err(|_| AppError::Admission)?;
        let state_lease = Self::reserve_state(owner, &budget)?;
        let request = CaptureRequest::new(FileId::new(owner, 1).map_err(|_| ReaderSessionError::IdentityExhausted)?,
            SourceRevision::new(owner, 1).map_err(|_| ReaderSessionError::IdentityExhausted)?)?;
        let capture_sha256 = source_sha256(bytes, &mut canceled)?;
        let capture = CompleteCapture::new(request, ByteLength::new(bytes.len() as u64), Arc::from(bytes))?;
        let encoding = detect_encoding(&bytes[..bytes.len().min(3)]);
        let session = Self::retained(capture, capture_sha256, path, encoding, budget, document_budget, source_lease, state_lease);
        check(&mut canceled)?;
        Ok(session)
    }
    fn reserve_state(owner: ArenaOwnerId, budget: &ResourceBudget) -> Result<ResourceLease, ReaderSessionError> {
        let charge = (256 * 1024_usize).checked_add(size_of::<Self>()).ok_or(AppError::Admission)?;
        budget.try_reserve_managed(owner, ResourceAllocationId::new(2).map_err(|_| AppError::Admission)?,
            ByteLength::new(charge as u64)).map_err(|_| AppError::Admission.into())
    }
    fn retained(capture: CompleteCapture, capture_sha256: Sha256Digest, path: &Path, encoding: DetectedEncoding,
        budget: ResourceBudget, document_budget: ResourceBudget,
        source_lease: ResourceLease, state_lease: ResourceLease) -> Self {
        Self { capture, capture_sha256, path: path.to_path_buf(), encoding, highlight: None,
            line_checkpoints: std::array::from_fn(|_| None), source_bytes_read: 0, read_calls: 0,
            file_observation: false, query: None, last_query_attempt: 0,
            outline: None, last_outline_attempt: 0, references: None, last_reference_attempt: 0,
            document: None, document_display: None, document_images: None, document_links: None, last_document_attempt: 0,
            last_comparison_attempt: 0, next_allocation: 3,
            budget, document_budget, _source_lease: source_lease, _state_lease: state_lease }
    }
    /// Fork the exact retained bytes and native path into a fresh owner. This
    /// explicitly shares immutable backing and its accounting lease without
    /// copying or rehashing source bytes. It is not another file observation.
    /// The new owner admits only its own state and subsequent work allocations,
    /// under the same aggregate pool as the source reader.
    /// Query hits, outlines, document selections and line checkpoints are not
    /// transferred; the destination earns its own authority through normal calls.
    /// The source reservation remains charged until the last retaining reader closes;
    /// dropping either session releases only its own private state and work.
    pub fn fork(&self, owner: ArenaOwnerId, mut canceled: impl FnMut() -> bool)
        -> Result<Self, ReaderSessionError> {
        if owner == self.owner() { return Err(ReaderSessionError::InvalidLimits); }
        check(&mut canceled)?;
        let pool = self.budget.pool().ok_or(AppError::Admission)?;
        let budget = ResourceBudget::new_in_pool(owner, ByteLength::new(MANAGED_BYTES), &pool)
            .map_err(|_| AppError::Admission)?;
        let document_budget = ResourceBudget::new_in_pool(owner,
            ByteLength::new(MAX_READER_DOCUMENT_MANAGED_BYTES), &pool).map_err(|_| AppError::Admission)?;
        let state_lease = Self::reserve_state(owner, &budget)?;
        let request = CaptureRequest::new(FileId::new(owner, 1).map_err(|_| ReaderSessionError::IdentityExhausted)?,
            SourceRevision::new(owner, 1).map_err(|_| ReaderSessionError::IdentityExhausted)?)?;
        let capture = self.capture.share_with_request(request)?;
        let mut session = Self::retained(capture, self.capture_sha256, &self.path, self.encoding, budget,
            document_budget, self._source_lease.clone(), state_lease);
        session.highlight = self.highlight.clone();
        check(&mut canceled)?;
        Ok(session)
    }
    pub fn capture(&self) -> &CompleteCapture { &self.capture }
    /// Digest of the retained original bytes, computed once during admission.
    /// This identifies evidence; a caller must supply its own root authority.
    pub fn capture_sha256(&self) -> Sha256Digest { self.capture_sha256 }
    /// Display/provenance label only; it does not confer live filesystem access.
    pub fn path(&self) -> &Path { &self.path }
    pub fn accepted_generation(&self) -> Option<u64> { self.query.as_ref().map(|q| q.generation) }
    pub fn hit_range(&self, generation: u64, position: usize) -> Result<ByteRange, ReaderSessionError> {
        let query = self.query.as_ref().ok_or(ReaderSessionError::MissingHit)?;
        if query.generation != generation { return Err(ReaderSessionError::StaleQuery); }
        query.hits.get(position).copied().ok_or(ReaderSessionError::MissingHit)
    }
    pub fn info(&mut self, mut canceled: impl FnMut() -> bool) -> Result<HostResponse, ReaderSessionError> {
        check(&mut canceled)?;
        let mut out = self.output("info")?;
        out.literal(",\"capture_origin\":")?;
        out.quoted(if self.file_observation { "regular-file-observation-not-atomic" } else { "host-supplied" })?;
        out.literal(",\"capture_sha256\":")?; out.quoted(&self.capture_sha256.to_hex())?;
        out.literal(",\"initial_source_bytes_read\":")?; out.integer(self.source_bytes_read)?;
        out.literal(",\"initial_read_calls\":")?; out.integer(self.read_calls)?;
        out.literal(",\"accepted_query_generation\":")?;
        if let Some(generation) = self.accepted_generation() { out.integer(generation)?; } else { out.literal("null")?; }
        out.literal(",\"accepted_outline_generation\":")?;
        if let Some(generation) = self.outline_generation() { out.integer(generation)?; } else { out.literal("null")?; }
        out.literal(",\"accepted_reference_generation\":")?;
        if let Some(generation) = self.reference_generation() { out.integer(generation)?; } else { out.literal("null")?; }
        out.literal(",\"last_reference_attempt\":")?; out.integer(self.last_reference_attempt)?;
        out.literal(",\"accepted_document_generation\":")?;
        if let Some(generation) = self.document_generation() { out.integer(generation)?; } else { out.literal("null")?; }
        out.literal(",\"accepted_document_links_generation\":")?;
        if let Some(generation) = self.document_links_generation() { out.integer(generation)?; } else { out.literal("null")?; }
        out.literal("}\n")?;
        self.finish_output(out, EXIT_OK, &mut canceled)
    }

    /// No file is reopened. Byte windows use the existing scalar/CRLF-aware
    /// extent decoder. They are logical text, not native shaping/bidi results.
    pub fn read_window(&mut self, offset: u64, bytes: usize, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, ReaderSessionError> {
        window_limit(bytes)?;
        if offset > self.length() { return Err(ReaderSessionError::InvalidRange); }
        let range = range(offset, offset.saturating_add(bytes as u64).min(self.length()))?;
        self.window("window", range, bytes, None, None, &mut canceled)
    }

    /// Physical CR/LF/CRLF source lines, not editor rows: empty source has no
    /// physical line and a final terminator adds no phantom row. This bounded
    /// worker scan retains bounded coarse checkpoints, not a per-line table,
    /// and does not imply a native layout. Once enough selected bytes exist for
    /// the page and decoder context, a giant line's remainder is left unscanned.
    /// `requested_range_complete:false` labels the returned requested range as
    /// a proven prefix, rather than inventing the unresolved line-window end.
    pub fn read_lines(&mut self, first: u64, count: u64, max_bytes: usize,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, ReaderSessionError> {
        window_limit(max_bytes)?;
        if count == 0 || count > 1024 { return Err(ReaderSessionError::InvalidLimits); }
        let first_line = LineNumber::new(first)?;
        let mut scan = self.line_checkpoints.iter().flatten()
            .filter(|cursor| cursor.lines_seen() < first)
            .max_by_key(|cursor| cursor.bytes_scanned())
            .map(|cursor| cursor.retarget(first_line, count))
            .unwrap_or_else(|| LineWindowScanner::new(first_line, count, self.encoding))?;
        let length = self.length();
        let utf16 = self.encoding.is_utf16();
        let page_prefix_end = |cursor: &LineWindowScanner| {
            cursor.selected_start().map(|start| {
                // The complete capture and page are bounded well below u64.
                // Finish a UTF-16 unit so a half-unit following a bare CR can
                // never be mistaken for part of the selected line prefix.
                let end = start.get() + max_bytes as u64 + WINDOW_BOUNDARY_BYTES;
                (end + u64::from(utf16 && end % 2 != 0)).min(length)
            })
        };
        while !scan.is_finished() && scan.bytes_scanned() < self.length() {
            check(&mut canceled)?;
            let prefix_end = page_prefix_end(&scan).unwrap_or(length);
            if scan.bytes_scanned() >= prefix_end { break; }
            let at = scan.bytes_scanned() as usize; // Bounded capture length.
            let step = (LINE_SCAN_STEP - at % LINE_SCAN_STEP).min((prefix_end - at as u64) as usize);
            scan.step(ByteOffset::new(at as u64), &self.capture.bytes()[at..], step)?;
            let scanned = scan.bytes_scanned() as usize;
            if !scan.is_finished() && scanned.is_multiple_of(LINE_SCAN_STEP) {
                // A checkpoint inside a giant selected line also accelerates
                // subsequent requests for later lines in this same capture.
                let slot = scanned / LINE_SCAN_STEP;
                self.line_checkpoints[slot] = Some(scan.clone());
            }
        }
        check(&mut canceled)?;
        if !scan.is_finished() && scan.bytes_scanned() == length { scan.finish()?; }
        let (requested, range_complete) = match scan.status() {
            LineWindowStatus::Resolved { range, .. } => (range, true),
            LineWindowStatus::Pending => {
                let start = scan.selected_start().ok_or(ReaderSessionError::MissingLine)?;
                let end = page_prefix_end(&scan).ok_or(ReaderSessionError::MissingLine)?;
                (range(start.get(), end)?, false)
            },
            LineWindowStatus::Missing => return Err(ReaderSessionError::MissingLine),
        };
        self.window("lines", requested, max_bytes, None,
            Some(LineWindowMetadata { first, range_complete }), &mut canceled)
    }

    /// A replacement query is accepted only after scanning and complete private
    /// response encoding. Failed/canceled replacement work leaves old rows usable
    /// under THEIR generation. Attempts consume strictly increasing generations.
    pub fn search(&mut self, generation: u64, needle: &str, max_matches: usize, max_scan_bytes: u64,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, ReaderSessionError> {
        if generation == 0 || generation <= self.last_query_attempt { return Err(ReaderSessionError::StaleQuery); }
        if needle.is_empty() || needle.len() > MAX_READER_NEEDLE_BYTES || max_matches > MAX_READER_MATCHES {
            return Err(ReaderSessionError::InvalidLimits);
        }
        self.last_query_attempt = generation;
        check(&mut canceled)?;
        let [pattern_id, worker_id, result_id] = self.allocations()?;
        let charge = max_matches.checked_mul(size_of::<ByteRange>())
            .and_then(|n| n.checked_add(size_of::<AcceptedQuery>())).ok_or(AppError::Admission)?;
        let lease = self.budget.try_reserve_managed(self.owner(), result_id, ByteLength::new(charge as u64))
            .map_err(|_| AppError::Admission)?;
        let mut hits = reserve(max_matches)?;
        let pattern = StreamingNeedle::text(self.owner(), needle, &self.budget, pattern_id)?;
        let query_generation = QueryGeneration::new(self.owner(), generation).map_err(|_| ReaderSessionError::IdentityExhausted)?;
        let mut options = StreamReadOptions::new(query_generation);
        options.max_matches = max_matches; options.max_bytes = max_scan_bytes;
        let mut scan = ReaderSearch::new(self.capture.bytes(), *self.capture.request(),
            ByteLength::new(self.length()), &pattern, options, &self.budget, worker_id)?;
        while scan.state() == StreamReadState::Pending {
            scan.step(StreamReadStep::default(), query_generation, &mut canceled)?;
        }
        let (_, report) = scan.finish()?;
        check(&mut canceled)?;
        if report.state() == StreamReadState::Canceled { return Err(ReaderSessionError::Canceled); }
        if let StreamReadState::Failed(error) = report.state() { return Err(error.into()); }
        hits.extend(report.hits().iter().map(|hit| hit.original_range()));
        let mut out = self.output("find")?;
        out.literal(",\"query_generation\":")?; out.integer(generation)?;
        out.literal(",\"mode\":\"exact-decoded-literal\",\"needle\":")?; out.quoted(needle)?;
        out.literal(",\"state\":")?; out.quoted(report.state().code())?;
        out.literal(",\"search_complete\":")?; out.boolean(report.input_complete())?;
        out.literal(",\"scanned_bytes\":")?; out.integer(report.stats().scanned_bytes)?;
        out.literal(",\"matches_seen\":")?; out.integer(report.matches_seen())?;
        out.literal(",\"retained_hits\":")?; out.integer(hits.len() as u64)?;
        out.literal(",\"literal_original_hex\":")?;
        if hits.is_empty() { out.literal("null")?; } else { out.hex(report.witness_bytes(0)?)?; }
        out.literal(",\"unsupported_at\":")?;
        if let Some(offset) = report.unsupported_at() { out.integer(offset.get())?; } else { out.literal("null")?; }
        out.literal(",\"hits\":[")?;
        for (i, hit) in report.hits().iter().enumerate() {
            check(&mut canceled)?;
            if i > 0 { out.literal(",")?; }
            out.literal("{\"hit_index\":")?; out.integer(i as u64)?;
            out.literal(",\"occurrence_id\":")?; out.integer(hit.occurrence_id())?;
            out.literal(",\"original_range\":")?; out.range(hit.original_range())?; out.literal("}")?;
        }
        out.literal("]}\n")?;
        let exit = if report.input_complete() { EXIT_OK } else { EXIT_PARTIAL };
        let response = self.finish_output(out, exit, &mut canceled)?;
        check(&mut canceled)?;
        self.query = Some(AcceptedQuery { generation, raw_bytes: false, hits, _lease: lease });
        Ok(response)
    }

    /// Context and the entire hit come from this session's capture, including
    /// after a working-tree replacement. No source byte outside it is invented.
    pub fn hit_window(&mut self, generation: u64, position: usize, context: usize,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, ReaderSessionError> {
        if context > MAX_READER_CONTEXT_BYTES { return Err(ReaderSessionError::InvalidLimits); }
        let selected = self.hit_range(generation, position)?;
        // Padding keeps the entire scalar/CRLF match inside the decoded window.
        let requested = range(selected.start().get().saturating_sub(context as u64 + 4),
            selected.end().get().saturating_add(context as u64 + 4).min(self.length()))?;
        let target = if self.query.as_ref().is_some_and(|query| query.raw_bytes) {
            WindowTarget::RawSelection(generation, selected)
        } else { WindowTarget::Selection(SelectionIdentity::Search(generation), selected) };
        self.window_with_target("hit", requested, MAX_READER_WINDOW_BYTES, Some(target), None, &mut canceled)
    }
    pub fn copy_hit(&mut self, generation: u64, position: usize, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, ReaderSessionError> {
        let selected = self.hit_range(generation, position)?;
        self.copy("copy-hit", selected, Some(SelectionIdentity::Search(generation)), &mut canceled)
    }
    /// Exact raw-byte export data, NOT a clipboard write. Non-scalar selections,
    /// NUL and malformed bytes remain representable as original hex. Oversized
    /// copies are refused, never silently shortened to fit the window allowance.
    pub fn copy_range(&mut self, start: u64, end: u64, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, ReaderSessionError> {
        self.copy("copy-range", range(start, end)?, None, &mut canceled)
    }
    fn copy(&mut self, command: &str, selected: ByteRange, identity: Option<SelectionIdentity>,
        canceled: &mut impl FnMut() -> bool) -> Result<HostResponse, ReaderSessionError> {
        check(canceled)?;
        if selected.end().get() > self.length() || selected.len().get() > MAX_READER_WINDOW_BYTES as u64 {
            return Err(ReaderSessionError::InvalidRange);
        }
        let mut out = self.output(command)?;
        out.literal(",")?;
        if let Some(identity) = identity { identity.encode(&mut out)?; } else { out.literal("\"query_generation\":null")?; }
        out.literal(",\"copy_domain\":\"original-bytes\",\"original_range\":")?; out.range(selected)?;
        out.literal(",\"original_hex\":")?;
        out.hex(&self.capture.bytes()[selected.start().get() as usize..selected.end().get() as usize])?;
        out.literal("}\n")?;
        self.finish_output(out, EXIT_OK, canceled)
    }
    /// Count through the unit containing the first displayed byte. This keeps
    /// a split CRLF on its original line and does not need a per-line table.
    /// Persist only whole 64 KiB checkpoints, shared with line/column jumps.
    fn physical_line_at(&mut self, offset: ByteOffset, canceled: &mut impl FnMut() -> bool)
        -> Result<u64, ReaderSessionError> {
        // Retained captures are bounded at 32 MiB. The extent decoder floors
        // UTF-16 starts to unit boundaries, including a final malformed byte.
        let width = if self.encoding.is_utf16() { 2 } else { 1 };
        let through = (offset.get() + width).min(self.length());
        let beyond_capture = LineNumber::new(self.length() + 1)?;
        let mut scan = self.line_checkpoints.iter().flatten()
            .filter(|cursor| cursor.bytes_scanned() <= through)
            .max_by_key(|cursor| cursor.bytes_scanned())
            .map(|cursor| cursor.retarget(beyond_capture, 1))
            .unwrap_or_else(|| LineWindowScanner::new(beyond_capture, 1, self.encoding))?;
        while scan.bytes_scanned() < through {
            check(canceled)?;
            let at = scan.bytes_scanned() as usize;
            let step = LINE_SCAN_STEP - at % LINE_SCAN_STEP;
            scan.step(ByteOffset::new(at as u64), &self.capture.bytes()[at..through as usize], step)?;
            let scanned = scan.bytes_scanned() as usize;
            if scanned.is_multiple_of(LINE_SCAN_STEP) {
                self.line_checkpoints[scanned / LINE_SCAN_STEP] = Some(scan.clone());
            }
        }
        if through == self.length() { scan.finish()?; }
        Ok(scan.lines_seen())
    }
    fn window(&mut self, command: &str, requested: ByteRange, max_bytes: usize,
        selected: Option<(SelectionIdentity, ByteRange)>, lines: Option<LineWindowMetadata>, canceled: &mut impl FnMut() -> bool)
        -> Result<HostResponse, ReaderSessionError> {
        let target = selected.map(|(identity, range)| WindowTarget::Selection(identity, range));
        self.window_with_target(command, requested, max_bytes, target, lines, canceled)
    }
    fn window_with_target(&mut self, command: &str, requested: ByteRange, max_bytes: usize,
        target: Option<WindowTarget>, lines: Option<LineWindowMetadata>, canceled: &mut impl FnMut() -> bool)
        -> Result<HostResponse, ReaderSessionError> {
        check(canceled)?;
        self.prepare_highlight(canceled)?;
        let [extent_id, decode_id] = self.allocations()?;
        let end = requested.start().get().saturating_add(max_bytes as u64).min(requested.end().get());
        let visible = range(requested.start().get(), end)?;
        let captured = range(visible.start().get().saturating_sub(WINDOW_BOUNDARY_BYTES),
            end.saturating_add(WINDOW_BOUNDARY_BYTES).min(self.length()))?;
        let mut request = *self.capture.request();
        if !captured.is_empty() { request = request.with_range(captured)?; }
        let extent = ObservedExtent::from_bytes(request, ByteLength::new(self.length()),
            &self.capture.bytes()[captured.start().get() as usize..captured.end().get() as usize],
            &self.budget, extent_id).map_err(AppError::from)?;
        let view = BrowserSession::new(self.owner()).open_extent(extent)?;
        let text = view.decode(visible, self.encoding,
            QueryGeneration::new(self.owner(), 1).map_err(|_| ReaderSessionError::IdentityExhausted)?,
            &self.budget, decode_id, &mut *canceled)?;
        // Older clients require first_physical_line to be null for byte and
        // selection windows. Supply their verified gutter base additively.
        let visible_start_line = if lines.is_none() && !text.range().is_empty() {
            Some(self.physical_line_at(text.range().start(), canceled)?)
        } else { None };
        let limited = end < requested.end().get();
        let mut out = self.output(command)?;
        out.literal(",\"text_kind\":\"logical-captured-text-not-shaped\",\"requested_original_range\":")?; out.range(requested)?;
        out.literal(",\"visible_range\":")?; out.range(text.range())?;
        out.literal(",\"range_limited\":")?; out.boolean(limited)?;
        out.literal(",\"boundaries_adjusted\":")?; out.boolean(visible != text.range())?;
        out.literal(",\"first_physical_line\":")?;
        if let Some(lines) = lines {
            out.integer(lines.first)?;
            out.literal(",\"requested_range_complete\":")?; out.boolean(lines.range_complete)?;
        } else { out.literal("null")?; }
        if let Some(line) = visible_start_line {
            out.literal(",\"visible_start_line\":")?; out.integer(line)?;
        }
        out.literal(",\"text\":")?; out.quoted(text.text())?;
        out.literal(",\"original_hex\":")?; out.hex(view.raw_selection(text.range())?)?;
        out.literal(",\"has_replacements\":")?; out.boolean(text.has_replacements())?;
        out.literal(",\"next_offset\":")?;
        if let Some(offset) = text.next_offset() { out.integer(offset.get())?; } else { out.literal("null")?; }
        out.literal(",\"selection\":")?;
        if let Some(WindowTarget::Selection(identity, range)) = target {
            let decoded = text.source_to_text(range)?;
            let resolved = text.text_selection(decoded)?;
            let original = &self.capture.bytes()[range.start().get() as usize..range.end().get() as usize];
            if resolved.original_range != range || resolved.original_bytes != original {
                return Err(ReaderSessionError::InvalidRange);
            }
            out.literal("{")?; identity.encode(&mut out)?;
            out.literal(",\"original_range\":")?; out.range(range)?;
            out.literal(",\"window_utf8_range\":{\"start\":")?; out.integer(decoded.start().get())?;
            out.literal(",\"end\":")?; out.integer(decoded.end().get())?;
            out.literal("},\"original_hex\":")?; out.hex(original)?; out.literal("}")?;
        } else { out.literal("null")?; }
        if let Some(WindowTarget::RawSelection(generation, range)) = target {
            // Raw witnesses can include the stripped BOM or only part of a
            // scalar. The decoded context has independent boundaries; neither
            // source_to_text nor a rounded Unicode selection may name this hit.
            let original = self.capture.bytes().get(range.start().get() as usize..range.end().get() as usize)
                .ok_or(ReaderSessionError::InvalidRange)?;
            out.literal(",\"selection_namespace\":\"raw-byte-search\",\"mode\":\"raw-bytes\",\"raw_selection\":{\"query_generation\":")?;
            out.integer(generation)?;
            out.literal(",\"original_range\":")?; out.range(range)?;
            out.literal(",\"original_hex\":")?; out.hex(original)?; out.literal("}")?;
        }
        if let Some(WindowTarget::Position(position)) = target {
            out.literal(",\"position\":")?;
            position.encode(&mut out, &text)?;
        }
        // The requested raw window includes BOM and partial scalar bytes even
        // when the independent text window trims or rounds those boundaries.
        super::byte_window::encode(&mut out, visible, view.extent())?;
        self.encode_highlight(&mut out, text.range(), text.text(), text.has_replacements(), canceled)?;
        out.literal("}\n")?;
        self.finish_output(out, if limited { EXIT_PARTIAL } else { EXIT_OK }, canceled)
    }
    fn owner(&self) -> ArenaOwnerId { self.capture.request().file().owner() }
    fn length(&self) -> u64 { self.capture.bytes().len() as u64 }
    fn allocations<const N: usize>(&mut self) -> Result<[ResourceAllocationId; N], ReaderSessionError> {
        let next = self.next_allocation.checked_add(N as u64).ok_or(ReaderSessionError::IdentityExhausted)?;
        let first = self.next_allocation;
        self.next_allocation = next;
        Ok(std::array::from_fn(|i| ResourceAllocationId::new(first + i as u64).expect("nonzero checked allocation")))
    }
    fn output(&mut self, command: &str) -> Result<Output, ReaderSessionError> {
        self.output_with_source_reads(command, 0)
    }
    fn output_with_source_reads(&mut self, command: &str, source_bytes_read: u64)
        -> Result<Output, ReaderSessionError> {
        let [id] = self.allocations()?;
        let mut out = Output::new(self.owner(), MAX_RESPONSE_BYTES, &self.budget, id)?;
        out.literal("{\"schema\":\"fcb.reader-session/1\",\"status\":\"ok\",\"command\":")?; out.quoted(command)?;
        out.literal(",\"owner\":")?; out.integer(self.owner().get())?;
        out.literal(",\"file_id\":")?; out.integer(self.capture.request().file().get())?;
        out.literal(",\"source_revision\":")?; out.integer(self.capture.request().revision().get())?;
        out.literal(",\"path\":")?; out.path(&self.path)?;
        out.literal(",\"captured_bytes\":")?; out.integer(self.length())?;
        out.literal(",\"additional_source_bytes_read\":")?; out.integer(source_bytes_read)?;
        out.literal(",\"native_presented\":false,\"encoding\":")?;
        out.quoted(match self.encoding { DetectedEncoding::Utf16Le => "utf16le", DetectedEncoding::Utf16Be => "utf16be",
            DetectedEncoding::Utf8 { .. } => "utf8", _ => "unsupported" })?;
        Ok(out)
    }
    fn finish_output(&mut self, out: Output, exit_code: u8, canceled: &mut impl FnMut() -> bool)
        -> Result<HostResponse, ReaderSessionError> {
        check(canceled)?;
        let [id] = self.allocations()?;
        let length = out.as_bytes().len();
        let lease = self.budget.try_reserve_managed(self.owner(), id,
            ByteLength::new((2 * length + size_of::<HostResponse>() + 16) as u64)).map_err(|_| AppError::Admission)?;
        let mut text = String::new();
        text.try_reserve_exact(length).map_err(|_| AppError::Admission)?;
        if text.capacity() > length { return Err(AppError::Admission.into()); }
        text.push_str(std::str::from_utf8(out.as_bytes()).map_err(|_| AppError::InvalidRange)?);
        check(canceled)?;
        Ok(HostResponse { text, exit_code, _lease: lease })
    }
}
fn range(start: u64, end: u64) -> Result<ByteRange, ReaderSessionError> {
    ByteRange::new(ByteOffset::new(start), ByteOffset::new(end)).map_err(|_| ReaderSessionError::InvalidRange)
}
fn source_sha256(bytes: &[u8], canceled: &mut impl FnMut() -> bool)
    -> Result<Sha256Digest, ReaderSessionError> {
    check(canceled)?;
    let mut hash = Sha256::new();
    for chunk in bytes.chunks(64 * 1024) {
        check(canceled)?;
        hash.update(chunk);
    }
    check(canceled)?;
    Ok(hash.finalize())
}

fn window_limit(bytes: usize) -> Result<(), ReaderSessionError> {
    if !(4..=MAX_READER_WINDOW_BYTES).contains(&bytes) { Err(ReaderSessionError::InvalidLimits) } else { Ok(()) }
}
fn check(canceled: &mut impl FnMut() -> bool) -> Result<(), ReaderSessionError> {
    if canceled() { Err(ReaderSessionError::Canceled) } else { Ok(()) }
}
fn reserve<T>(count: usize) -> Result<Vec<T>, ReaderSessionError> {
    let mut values = Vec::new();
    values.try_reserve_exact(count).map_err(|_| AppError::Admission)?;
    if values.capacity() > count { return Err(AppError::Admission.into()); }
    Ok(values)
}
