#![forbid(unsafe_code)]

//! Retained offline repositories over FCBS source archives and optional FCBD
//! posting pages. Reuses the production archive/index/query engines. Only one
//! source member is resident during verification; accepted results own metadata,
//! not all matching source files. Paths inside the archive are labels, not grants.
//! All operations (including final drop) belong on a host worker.

use std::{fs::File, mem::size_of, path::{Path, PathBuf}};
use fcb::{ArenaOwnerId, ByteLength, FileId, QueryGeneration, SourceRevision};
use fcb::search::{RawPath, ResourceAllocationId, ResourceBudget, StreamingNeedle, StreamReadStep};
use fcb::search::paged_snapshot::{IndexedNeedle, PagedCapture, PagedHit, PagedQuery,
    PagedQueryOptions, PagedQueryState, PagedReport, PagedSearchError, PagedSnapshot,
    PagedSnapshotError, PagedMemberData};
use fcb::search::snapshot_index::SnapshotIndexError;
use fcb::search::snapshot_index::paged::{PagedPostings, PagedPostingError};
use fcb::search::snapshot_catalog::CatalogError;
use fcb::search::snapshot_structure::StructureError;
use fcb::source::{CaptureEncodingMap, SpanKind, detect_encoding};
use fcb_core::ResourceLease;
pub use fcb::search::snapshot::{SnapshotLimits, Sha256Digest};
pub use fcb::search::snapshot_scope::SnapshotScope;
use crate::{AppError, input, MANAGED_BYTES, EXIT_OK, EXIT_PARTIAL};
use crate::output::{Output, OutputError, MAX_RESPONSE_BYTES};
use super::{HostResponse, reader::{ReaderSession, ReaderSessionError, MAX_READER_SOURCE_BYTES}};

pub const MAX_SAVED_HITS: usize = 4096;
pub const MAX_SAVED_PAGE: usize = 128;
pub const MAX_SAVED_NEEDLE_BYTES: usize = 1024;
/// Complete source scalars can contribute more bytes than their lowercase
/// match. Keep activation witnesses within the shared streaming witness bound.
pub const MAX_SAVED_MATCHED_TEXT_BYTES: usize = 12 * MAX_SAVED_NEEDLE_BYTES;
const INDEX_CACHE_PAGES: usize = 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SavedRepositoryError {
    App(AppError), Archive(PagedSnapshotError), Catalog(CatalogError), Query(PagedSearchError),
    Index(PagedPostingError), Reader(ReaderSessionError), Structure(StructureError),
    Regex(fcb::search::regex::RegexError),
    InvalidLimits, MissingQuery, StaleQuery, MissingHit, StaleIndex, MissingIndexBuild, StaleIndexBuild,
    MissingCatalogWrite, StaleCatalogWrite,
    IdentityExhausted, Canceled,
}
impl SavedRepositoryError {
    pub fn is_canceled(self) -> bool {
        match self {
            Self::Canceled | Self::Archive(PagedSnapshotError::Canceled)
                | Self::Catalog(CatalogError::Canceled | CatalogError::Archive(PagedSnapshotError::Canceled))
                | Self::Query(PagedSearchError::Canceled)
                | Self::Query(PagedSearchError::Archive(PagedSnapshotError::Canceled))
                | Self::Index(PagedPostingError::Index(SnapshotIndexError::Canceled))
                | Self::Reader(ReaderSessionError::Canceled) => true,
            Self::App(error) => error.is_canceled(),
            Self::Structure(error) => error.is_canceled(),
            Self::Reader(ReaderSessionError::Host(super::HostError::App(error))
                | ReaderSessionError::App(error)) => error.is_canceled(),
            Self::Reader(ReaderSessionError::View(error)) => AppError::View(error).is_canceled(),
            _ => false,
        }
    }
}
impl std::fmt::Display for SavedRepositoryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::App(e) => write!(f, "{e}"), Self::Archive(e) => write!(f, "{e}"), Self::Catalog(e) => write!(f, "{e}"),
            Self::Query(e) => write!(f, "{e}"), Self::Index(e) => write!(f, "{e}"),
            Self::Reader(e) => write!(f, "{e}"), Self::Structure(e) => write!(f, "{e}"),
            Self::Regex(e) => write!(f, "{e}"),
            Self::InvalidLimits => f.write_str("SAVED_SESSION_INVALID_LIMITS"),
            Self::MissingQuery => f.write_str("SAVED_SESSION_NO_QUERY"),
            Self::StaleQuery => f.write_str("SAVED_SESSION_STALE_QUERY"),
            Self::MissingHit => f.write_str("SAVED_SESSION_NO_HIT"),
            Self::StaleIndex => f.write_str("SAVED_SESSION_STALE_INDEX"),
            Self::MissingIndexBuild => f.write_str("SAVED_SESSION_NO_INDEX_BUILD"),
            Self::StaleIndexBuild => f.write_str("SAVED_SESSION_STALE_INDEX_BUILD"),
            Self::MissingCatalogWrite => f.write_str("SAVED_SESSION_NO_CATALOG_WRITE"),
            Self::StaleCatalogWrite => f.write_str("SAVED_SESSION_STALE_CATALOG_WRITE"),
            Self::IdentityExhausted => f.write_str("SAVED_SESSION_IDENTITY_EXHAUSTED"),
            Self::Canceled => f.write_str("SAVED_SESSION_CANCELED"),
        }
    }
}
impl std::error::Error for SavedRepositoryError {}
impl From<AppError> for SavedRepositoryError { fn from(e: AppError) -> Self { Self::App(e) } }
impl From<PagedSnapshotError> for SavedRepositoryError { fn from(e: PagedSnapshotError) -> Self { Self::Archive(e) } }
impl From<CatalogError> for SavedRepositoryError { fn from(e: CatalogError) -> Self { Self::Catalog(e) } }
impl From<PagedSearchError> for SavedRepositoryError { fn from(e: PagedSearchError) -> Self { Self::Query(e) } }
impl From<PagedPostingError> for SavedRepositoryError { fn from(e: PagedPostingError) -> Self { Self::Index(e) } }
impl From<ReaderSessionError> for SavedRepositoryError { fn from(e: ReaderSessionError) -> Self { Self::Reader(e) } }
impl From<StructureError> for SavedRepositoryError { fn from(e: StructureError) -> Self { Self::Structure(e) } }
impl From<OutputError> for SavedRepositoryError { fn from(e: OutputError) -> Self { Self::App(e.into()) } }

struct AcceptedIndex { generation: u64, pin: Sha256Digest, pages: PagedPostings<File> }
/// The original query domain survives result paging and source activation.
/// Hex is a wire/display representation, never the pattern searched as text.
enum AcceptedNeedle {
    Text { value: String, case_sensitive: bool },
    Raw(Vec<u8>),
}
#[derive(Clone, Copy)]
enum SavedNeedle<'a> {
    Text { value: &'a str, case_sensitive: bool },
    Raw(&'a [u8]),
}
impl SavedNeedle<'_> {
    fn len(self) -> usize {
        match self { Self::Text { value, .. } => value.len(), Self::Raw(value) => value.len() }
    }
    fn retain(self) -> Result<AcceptedNeedle, SavedRepositoryError> {
        match self {
            Self::Text { value, case_sensitive } =>
                Ok(AcceptedNeedle::Text { value: copy_text(value)?, case_sensitive }),
            Self::Raw(value) => {
                let mut copy = Vec::new();
                copy.try_reserve_exact(value.len()).map_err(|_| AppError::Admission)?;
                if copy.capacity() > value.len() { return Err(AppError::Admission.into()); }
                copy.extend_from_slice(value); Ok(AcceptedNeedle::Raw(copy))
            }
        }
    }
}
impl AcceptedNeedle {
    fn case_sensitive(&self) -> bool {
        match self { Self::Text { case_sensitive, .. } => *case_sensitive, Self::Raw(_) => true }
    }
    fn encode_matching(&self, out: &mut Output) -> Result<(), OutputError> {
        match self {
            Self::Text { case_sensitive, .. } => encode_matching(out, *case_sensitive),
            Self::Raw(_) => out.literal(",\"case_sensitive\":true,\"mode\":\"exact-raw-bytes\""),
        }
    }
}
struct AcceptedQuery {
    generation: u64, needle: AcceptedNeedle, report: PagedReport,
    scope_label: &'static str, scope_path: Vec<u8>,
    index_generation: Option<u64>, index_pin: Option<Sha256Digest>,
    member_bytes_read: u64, member_read_calls: u64, _label_lease: ResourceLease,
}
impl AcceptedQuery {
    fn index_policy(&self) -> &'static str {
        if self.index_generation.is_none() { "direct-verified-member-scan" }
        else if self.needle.case_sensitive() { "exact-compatible-postings" }
        else { "ascii-case-variants-with-source-fallback" }
    }
}

/// One explicitly opened archive, never rebound using its pathname. Index
/// attachment and query replacement prepare their response before acceptance.
/// Returned readers/strings have independent ownership. No implicit disk writes,
/// workspace discovery, native presentation, executor or external process.
pub struct SavedRepositorySession {
    archive: PagedSnapshot<File>,
    archive_limits: SnapshotLimits,
    catalog_open: Option<catalog::CatalogOpen>,
    catalog_write: Option<catalog::RetainedCatalogWrite>,
    index: Option<AcceptedIndex>,
    index_build: Option<index_build::RetainedIndexBuild>,
    query: Option<AcceptedQuery>,
    expression: Option<desk::SavedExpression>,
    structure: Option<structure::AcceptedStructure>,
    relationships: Option<relationships::AcceptedRelationships>,
    imports: Option<imports::AcceptedImports>,
    paths: Option<paths::AcceptedPaths>,
    trail: Option<trail::AcceptedTrail>,
    trail_context: Option<trail::context::AcceptedTrailContext>,
    trail_write: Option<trail::write::RetainedTrailWrite>,
    trail_export: Option<trail::export::RetainedTrailExport>,
    path: PathBuf,
    last_query_attempt: u64,
    last_regex_attempt: u64,
    last_expression_attempt: u64,
    last_structure_attempt: u64,
    last_index_attempt: u64,
    last_index_build_attempt: u64,
    last_catalog_write_attempt: u64,
    last_relationship_attempt: u64,
    last_import_attempt: u64,
    last_path_attempt: u64,
    last_trail_attempt: u64,
    last_trail_context_attempt: u64,
    last_trail_write_attempt: u64,
    last_trail_export_attempt: u64,
    next_allocation: u64,
    budget: ResourceBudget,
    _lease: ResourceLease,
}
impl SavedRepositorySession {
    /// Validate the complete bounded archive once while retaining only its
    /// directory. Member bytes are independently verified again on every load.
    /// Use `open_with_catalog` for explicit separately trusted catalog opening.
    /// Both routes are worker operations, not cheap UI callbacks.
    pub fn open(owner: ArenaOwnerId, path: &Path, limits: SnapshotLimits,
        canceled: impl FnMut() -> bool) -> Result<Self, SavedRepositoryError> {
        Self::open_source(owner, path, limits, None, canceled)
    }

    fn open_source(owner: ArenaOwnerId, path: &Path, limits: SnapshotLimits,
        selected_catalog: Option<(&Path, Sha256Digest)>,
        mut canceled: impl FnMut() -> bool) -> Result<Self, SavedRepositoryError> {
        check(&mut canceled)?;
        if path.as_os_str().is_empty() || path.as_os_str().len() > 16_384
            || selected_catalog.is_some_and(|(path, _)|
                path.as_os_str().is_empty() || path.as_os_str().len() > 16_384)
            || limits.max_file_bytes > MAX_READER_SOURCE_BYTES {
            return Err(SavedRepositoryError::InvalidLimits);
        }
        let budget = crate::managed_budget(owner, ByteLength::new(MANAGED_BYTES)).map_err(|_| AppError::Admission)?;
        let lease = budget.try_reserve_managed(owner, allocation(1)?,
            ByteLength::new((128 * 1024 + size_of::<Self>()) as u64)).map_err(|_| AppError::Admission)?;
        let path = input::absolute(path)?;
        // The session reservation includes both bounded path labels. Decode the
        // complete separately pinned catalog before opening or inspecting the
        // archive. Invalid metadata never silently falls back to a full scan.
        let opened_catalog = match selected_catalog {
            Some((path, pin)) => Some(catalog::decode_for_open(input::absolute(path)?, pin,
                owner, limits, &budget, [allocation(2)?, allocation(3)?], &mut canceled)?),
            None => None,
        };
        let (file, metadata) = input::open_regular(&path)?;
        if metadata.len() > limits.max_document_bytes as u64 { return Err(SavedRepositoryError::InvalidLimits); }
        let (archive, catalog_open, next_allocation) = match opened_catalog {
            Some((catalog, proof)) => (PagedSnapshot::open_pinned(file, catalog, &mut canceled)?, Some(proof), 4),
            None => (PagedSnapshot::open(file, owner, limits, &budget, allocation(2)?, &mut canceled)?, None, 3),
        };
        check(&mut canceled)?;
        Ok(Self { archive, archive_limits: limits, catalog_open, catalog_write: None,
            index: None, index_build: None, query: None, expression: None, structure: None, relationships: None, imports: None, paths: None, trail: None, trail_context: None, trail_write: None, trail_export: None, path, last_query_attempt: 0,
            last_regex_attempt: 0, last_expression_attempt: 0, last_structure_attempt: 0,
            last_index_attempt: 0, last_index_build_attempt: 0, last_catalog_write_attempt: 0,
            last_relationship_attempt: 0, last_import_attempt: 0, last_path_attempt: 0, last_trail_attempt: 0, last_trail_context_attempt: 0, last_trail_write_attempt: 0, last_trail_export_attempt: 0, next_allocation, budget, _lease: lease })
    }
    pub fn owner(&self) -> ArenaOwnerId { self.archive.directory().owner() }
    pub fn archive_digest(&self) -> Sha256Digest { self.archive.directory().digest() }
    pub fn accepted_generation(&self) -> Option<u64> { self.query.as_ref().map(|q| q.generation) }
    pub fn index_generation(&self) -> Option<u64> { self.index.as_ref().map(|i| i.generation) }

    pub fn info(&mut self, mut canceled: impl FnMut() -> bool) -> Result<HostResponse, SavedRepositoryError> {
        check(&mut canceled)?;
        let mut out = self.output("info")?;
        out.literal(",\"archive_path\":")?; out.path(&self.path)?;
        out.literal(",\"accepted_query_generation\":")?; optional(&mut out, self.accepted_generation())?;
        out.literal(",\"accepted_expression_generation\":")?; optional(&mut out, self.accepted_expression_generation())?;
        out.literal(",\"last_expression_attempt\":")?; out.integer(self.last_expression_attempt())?;
        out.literal(",\"accepted_structure_generation\":")?; optional(&mut out, self.accepted_structure_generation())?;
        out.literal(",\"last_structure_attempt\":")?; out.integer(self.last_structure_attempt())?;
        out.literal(",\"accepted_index_generation\":")?; optional(&mut out, self.index_generation())?;
        out.literal(",\"last_index_attempt\":")?; out.integer(self.last_index_attempt)?;
        out.literal(",\"last_index_build_attempt\":")?; out.integer(self.last_index_build_attempt())?;
        out.literal(",\"last_index_build_operation\":")?; optional(&mut out, self.last_index_build_operation())?;
        out.literal(",\"last_catalog_write_attempt\":")?; out.integer(self.last_catalog_write_attempt())?;
        out.literal(",\"last_catalog_write_operation\":")?; optional(&mut out, self.last_catalog_write_operation())?;
        out.literal(",\"accepted_relationship_generation\":")?; optional(&mut out, self.relationship_generation())?;
        out.literal(",\"accepted_import_generation\":")?; optional(&mut out, self.import_generation())?;
        out.literal(",\"last_import_attempt\":")?; out.integer(self.last_import_attempt())?;
        out.literal(",\"accepted_path_generation\":")?; optional(&mut out, self.accepted_path_generation())?;
        out.literal(",\"last_path_attempt\":")?; out.integer(self.last_path_attempt())?;
        out.literal(",\"accepted_trail_generation\":")?; optional(&mut out, self.trail_generation())?;
        out.literal(",\"last_trail_attempt\":")?; out.integer(self.last_trail_attempt())?;
        out.literal(",\"accepted_trail_context_generation\":")?; optional(&mut out, self.trail_context_generation())?;
        out.literal(",\"last_trail_context_attempt\":")?; out.integer(self.last_trail_context_attempt())?;
        out.literal(",\"last_trail_write_attempt\":")?; out.integer(self.last_trail_write_attempt())?;
        out.literal(",\"last_trail_write_operation\":")?; optional(&mut out, self.last_trail_write_operation())?;
        out.literal(",\"last_trail_export_attempt\":")?; out.integer(self.last_trail_export_attempt())?;
        out.literal(",\"last_trail_export_operation\":")?; optional(&mut out, self.last_trail_export_operation())?;
        let directory = self.archive.directory();
        out.literal(",\"initial_archive_bytes_read\":")?; out.integer(directory.validation_stats().bytes_read)?;
        catalog::encode_open_info(self, &mut out)?;
        out.literal(",\"directory_reserved_bytes\":")?; out.integer(directory.retained_charge() as u64)?;
        out.literal(",\"member_bytes_read\":")?; out.integer(self.archive.load_stats().bytes_read)?;
        out.literal(",\"member_read_calls\":")?; out.integer(self.archive.load_stats().read_calls)?;
        if let Some(index) = &self.index { index_fields(&mut out, index)?; }
        out.literal("}\n")?;
        self.finish(out, false, &mut canceled)
    }

    /// Metadata-only member pagination. IDs are this session's ordinal+1, never
    /// trusted persistent FileIds; raw archived names remain labels only.
    pub fn members(&mut self, start: usize, limit: usize, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, SavedRepositoryError> {
        check(&mut canceled)?; page_limits(start, limit, self.archive.directory().len())?;
        let mut out = self.output("members")?;
        out.literal(",\"members\":[")?;
        let end = start.saturating_add(limit).min(self.archive.directory().len());
        for ordinal in start..end {
            check(&mut canceled)?;
            if ordinal != start { out.literal(",")?; }
            let member = self.archive.directory().member(ordinal).ok_or(SavedRepositoryError::MissingHit)?;
            out.literal("{\"member\":")?; out.integer(ordinal as u64)?;
            out.literal(",\"file_id\":")?; out.integer(ordinal as u64 + 1)?;
            out.literal(",\"path\":")?; out.path(&RawPath::from_bytes(member.path).to_path_buf())?;
            out.literal(",\"observed_bytes\":")?; out.integer(member.observed_bytes)?;
            match member.data {
                PagedMemberData::Captured { digest, .. } => {
                    out.literal(",\"captured\":true,\"source_digest\":")?; out.quoted(&digest.to_hex())?;
                }
                PagedMemberData::Unavailable(reason) => {
                    out.literal(",\"captured\":false,\"reason\":")?; out.quoted(reason)?;
                }
            }
            out.literal("}")?;
        }
        out.literal("],\"next_offset\":")?;
        optional(&mut out, (end < self.archive.directory().len()).then_some(end as u64))?;
        out.literal("}\n")?;
        self.finish(out, false, &mut canceled)
    }

    /// The pin must come from the original trusted build receipt, NOT this
    /// input file. Validates archive binding and FCBD metadata; posting pages
    /// are verified on demand in a retained four-page cache. No source loads.
    pub fn attach_index(&mut self, generation: u64, path: &Path, trusted_pin: Sha256Digest,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, SavedRepositoryError> {
        index_attempt(&mut self.last_index_attempt, generation)?; check(&mut canceled)?;
        if path.as_os_str().is_empty() || path.as_os_str().len() > 16_384 { return Err(SavedRepositoryError::InvalidLimits); }
        let [id] = self.allocations()?;
        let path = input::absolute(path)?;
        let (file, _) = input::open_regular(&path)?;
        let pages = PagedPostings::open_pinned(file, trusted_pin, self.archive.directory(),
            INDEX_CACHE_PAGES, &self.budget, id, &mut canceled)?;
        let candidate = AcceptedIndex { generation, pin: trusted_pin, pages };
        let mut out = self.output("index-attach")?;
        out.literal(",\"last_index_attempt\":")?; out.integer(generation)?;
        index_fields(&mut out, &candidate)?; out.literal("}\n")?;
        let response = self.finish(out, false, &mut canceled)?;
        self.index = Some(candidate);
        Ok(response)
    }
    /// Revert future searches to the existing direct scan; accepted result
    /// identity is unchanged and remains available under its query generation.
    pub fn detach_index(&mut self, generation: u64, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, SavedRepositoryError> {
        index_attempt(&mut self.last_index_attempt, generation)?; check(&mut canceled)?;
        let mut out = self.output("index-detach")?;
        out.literal(",\"last_index_attempt\":")?; out.integer(generation)?;
        out.literal(",\"accepted_index_generation\":null}\n")?;
        let response = self.finish(out, false, &mut canceled)?;
        self.index = None; Ok(response)
    }

    /// Search the fixed archive using the existing paged-source verifier.
    /// Only hit metadata survives; source residency does not grow with matching
    /// files. This API runs to completion on the caller's worker, with engine
    /// cancellation checkpoints, not continuation across native calls.
    pub fn search(&mut self, generation: u64, needle: &str, max_matches: usize,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, SavedRepositoryError> {
        self.search_matching(generation, needle, max_matches, true, false, canceled)
    }

    /// Count the full admitted archive while retaining at most max_matches
    /// exact witnesses. Zero requests counts alone. Optional persisted postings
    /// still exclude only proven negatives; unsupported/unavailable sources keep
    /// the count incomplete even when every admitted scan reached its end.
    pub fn search_counted(&mut self, generation: u64, needle: &str, max_matches: usize,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, SavedRepositoryError> {
        self.search_matching(generation, needle, max_matches, true, true, canceled)
    }

    /// Search with the shared exact or Unicode scalar-lowercase literal engine.
    /// Lowercasing is not full case folding or canonical normalization. Qualified
    /// ASCII rows can prune case variants; Unicode, legacy and uncovered rows
    /// keep the ordinary source verification route.
    /// The selected policy is frozen with counts, pages and activation receipts.
    pub fn search_matching(&mut self, generation: u64, needle: &str, max_matches: usize,
        case_sensitive: bool, count_all_matches: bool,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, SavedRepositoryError> {
        self.search_matching_page(generation, needle, max_matches, case_sensitive, count_all_matches, 0, canceled)
    }

    /// Reverify a later bounded window of the same saved archive. A fresh query
    /// generation replaces only this accepted result table; earlier readers
    /// retain their exact captured source. Offsets count verified occurrences,
    /// including overlaps, rather than files or distinct source spans.
    #[allow(clippy::too_many_arguments)]
    pub fn search_matching_page(&mut self, generation: u64, needle: &str, max_matches: usize,
        case_sensitive: bool, count_all_matches: bool, skip_matches: u64,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, SavedRepositoryError> {
        self.search_scoped_page(generation, needle, max_matches, case_sensitive,
            count_all_matches, skip_matches, SnapshotScope::Archive, canceled)
    }

    /// Freeze an exact saved directory or member before scanning or consulting
    /// index candidates. Accepted results retain this raw-byte scope for paging
    /// and reader activation, independently of later index attachment.
    #[allow(clippy::too_many_arguments)]
    pub fn search_scoped_page(&mut self, generation: u64, needle: &str, max_matches: usize,
        case_sensitive: bool, count_all_matches: bool, skip_matches: u64, scope: SnapshotScope<'_>,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, SavedRepositoryError> {
        self.search_needle_page(generation, SavedNeedle::Text { value: needle, case_sensitive },
            max_matches, count_all_matches, skip_matches, scope, canceled)
    }

    /// Search exact original bytes, including NUL, malformed text and byte
    /// sequences inside a UTF-8 scalar or UTF-16 code unit. No decoding, case
    /// conversion or normalization is applied. Counts include overlaps.
    pub fn search_raw_page(&mut self, generation: u64, needle: &[u8], max_matches: usize,
        count_all_matches: bool, skip_matches: u64, canceled: impl FnMut() -> bool)
        -> Result<HostResponse, SavedRepositoryError> {
        self.search_raw_scoped_page(generation, needle, max_matches, count_all_matches,
            skip_matches, SnapshotScope::Archive, canceled)
    }

    /// Raw-byte queries share the accepted query namespace with text queries.
    /// A compatible attached index can reject only proven negatives; short
    /// needles and uncovered members retain digest-verified source scans.
    #[allow(clippy::too_many_arguments)]
    pub fn search_raw_scoped_page(&mut self, generation: u64, needle: &[u8], max_matches: usize,
        count_all_matches: bool, skip_matches: u64, scope: SnapshotScope<'_>,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, SavedRepositoryError> {
        self.search_needle_page(generation, SavedNeedle::Raw(needle), max_matches,
            count_all_matches, skip_matches, scope, canceled)
    }

    #[allow(clippy::too_many_arguments)]
    fn search_needle_page(&mut self, generation: u64, needle: SavedNeedle<'_>, max_matches: usize,
        count_all_matches: bool, skip_matches: u64, scope: SnapshotScope<'_>,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, SavedRepositoryError> {
        query_attempt(&mut self.last_query_attempt, generation)?; check(&mut canceled)?;
        scope.validate()?;
        if needle.len() == 0 || needle.len() > MAX_SAVED_NEEDLE_BYTES
            || max_matches > MAX_SAVED_HITS || (!count_all_matches && max_matches == 0) {
            return Err(SavedRepositoryError::InvalidLimits);
        }
        let [label_id, pattern_id, result_id, member_id, scan_id] = self.allocations()?;
        let lease = self.budget.try_reserve_managed(self.owner(), label_id,
            ByteLength::new((needle.len() + scope.path().len() + size_of::<AcceptedQuery>()) as u64)).map_err(|_| AppError::Admission)?;
        let label = needle.retain()?;
        let scope_path = copy_scope_path(scope)?;
        let owner = self.owner();
        let qgen = QueryGeneration::new(owner, generation).map_err(|_| SavedRepositoryError::IdentityExhausted)?;
        let opts = PagedQueryOptions { generation: qgen,
            first_file: FileId::new(owner, 1).map_err(|_| SavedRepositoryError::IdentityExhausted)?,
            first_revision: SourceRevision::new(owner, 1).map_err(|_| SavedRepositoryError::IdentityExhausted)?, max_matches };
        let before = self.archive.load_stats();
        let ids = [result_id, member_id, scan_id];
        let used_index = self.index.is_some();
        let report = if let Some(index) = self.index.as_mut() {
            let pattern = match needle {
                SavedNeedle::Text { value, case_sensitive } =>
                    IndexedNeedle::text_matching(owner, value, case_sensitive, &self.budget, pattern_id),
                SavedNeedle::Raw(value) => IndexedNeedle::raw(owner, value, &self.budget, pattern_id),
            }.map_err(PagedSearchError::from)?;
            let query = PagedQuery::new_paged_scoped_page(&mut self.archive, &pattern, &mut index.pages,
                opts, scope, skip_matches, count_all_matches, &self.budget, ids)?;
            finish_query(query, qgen, &self.budget, &mut canceled)?
        } else {
            let pattern = match needle {
                SavedNeedle::Text { value, case_sensitive } =>
                    StreamingNeedle::text_matching(owner, value, case_sensitive, &self.budget, pattern_id),
                SavedNeedle::Raw(value) => StreamingNeedle::raw(owner, value, &self.budget, pattern_id),
            }.map_err(PagedSearchError::from)?;
            let query = PagedQuery::new_scoped_page(&mut self.archive, &pattern, opts,
                scope, skip_matches, count_all_matches, &self.budget, ids)?;
            finish_query(query, qgen, &self.budget, &mut canceled)?
        };
        check(&mut canceled)?;
        report.validate_delivery(self.archive_digest(), qgen)?;
        let after = self.archive.load_stats();
        let candidate = AcceptedQuery { generation, needle: label, report,
            scope_label: scope.label(), scope_path,
            index_generation: self.index_generation().filter(|_| used_index),
            index_pin: self.index.as_ref().filter(|_| used_index).map(|i| i.pin),
            member_bytes_read: after.bytes_read - before.bytes_read,
            member_read_calls: after.read_calls - before.read_calls, _label_lease: lease };
        let mut out = self.output("search")?;
        self.encode_page(&mut out, &candidate, 0, 64, &mut canceled)?;
        let response = self.finish(out, !candidate.report.is_complete(), &mut canceled)?;
        self.query = Some(candidate);
        Ok(response)
    }
    pub fn results(&mut self, generation: u64, start: usize, limit: usize,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, SavedRepositoryError> {
        check(&mut canceled)?;
        page_limits(start, limit, self.accepted(generation)?.report.hits().len())?;
        let mut out = self.output("results")?;
        let query = self.accepted(generation)?;
        self.encode_page(&mut out, query, start, limit, &mut canceled)?;
        let partial = !query.report.is_complete();
        self.finish(out, partial, &mut canceled)
    }
    pub fn clear_results(&mut self, generation: u64, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, SavedRepositoryError> {
        query_attempt(&mut self.last_query_attempt, generation)?; check(&mut canceled)?;
        let mut out = self.output("clear-results")?;
        out.literal(",\"accepted_query_generation\":null,\"retained_hits\":\"0\"}\n")?;
        let response = self.finish(out, false, &mut canceled)?;
        self.query = None; Ok(response)
    }

    pub fn open_hit_reader(&mut self, reader_owner: ArenaOwnerId, generation: u64, hit_id: u64,
        mut canceled: impl FnMut() -> bool) -> Result<(ReaderSession, HostResponse), SavedRepositoryError> {
        check(&mut canceled)?;
        let position = hit_id.checked_sub(1).and_then(|v| usize::try_from(v).ok()).ok_or(SavedRepositoryError::MissingHit)?;
        let hit = *self.accepted(generation)?.report.hits().get(position).ok_or(SavedRepositoryError::MissingHit)?;
        self.open_reader(reader_owner, hit.ordinal(), Some((hit_id, hit)), &mut canceled)
    }
    pub fn open_member_reader(&mut self, reader_owner: ArenaOwnerId, ordinal: usize,
        mut canceled: impl FnMut() -> bool) -> Result<(ReaderSession, HostResponse), SavedRepositoryError> {
        self.open_reader(reader_owner, ordinal, None, &mut canceled)
    }
    fn open_reader(&mut self, reader_owner: ArenaOwnerId, ordinal: usize, selected: Option<(u64, PagedHit)>,
        canceled: &mut impl FnMut() -> bool) -> Result<(ReaderSession, HostResponse), SavedRepositoryError> {
        check(canceled)?;
        if reader_owner == self.owner() { return Err(PagedSearchError::OwnerMismatch.into()); }
        let ids = self.allocations()?;
        let capture = if let Some((_, hit)) = selected {
            PagedCapture::open_hit(&mut self.archive, hit, hit.generation(), &self.budget, ids, &mut *canceled)?
        } else {
            let value = (ordinal as u64).checked_add(1).ok_or(SavedRepositoryError::IdentityExhausted)?;
            let file = FileId::new(self.owner(), value).map_err(|_| SavedRepositoryError::IdentityExhausted)?;
            let revision = SourceRevision::new(self.owner(), value).map_err(|_| SavedRepositoryError::IdentityExhausted)?;
            PagedCapture::load(&mut self.archive, ordinal, file, revision, &self.budget, ids, &mut *canceled)?
        };
        let member = self.archive.directory().member(ordinal).ok_or(SavedRepositoryError::MissingHit)?;
        let label = RawPath::from_bytes(member.path).to_path_buf();
        let mut reader = ReaderSession::from_bytes(reader_owner, &label, capture.bytes(), &mut *canceled)?;
        let info = reader.info(&mut *canceled)?;
        let (start, bytes) = if let Some((_, hit)) = selected {
            let range = hit.original_range();
            let start = range.start().get().saturating_sub(132);
            let end = range.end().get().saturating_add(132).min(capture.bytes().len() as u64);
            (start, ((end - start) as usize).max(4))
        } else { (0, 16 * 1024) };
        let window = reader.read_window(start, bytes, &mut *canceled)?;
        let mut out = self.output("open-reader")?;
        out.literal(",\"member\":")?; out.integer(ordinal as u64)?;
        out.literal(",\"file_id\":")?; out.integer(capture.file().get())?;
        out.literal(",\"source_revision\":")?; out.integer(capture.revision().get())?;
        out.literal(",\"source_digest\":")?; out.quoted(&capture.source_digest().to_hex())?;
        out.literal(",\"source_observation\":\"verified-saved-member\",\"live_source_reopened\":false,\"reader_owner\":")?;
        out.integer(reader_owner.get())?;
        if let Some((_, hit)) = selected {
            let query = self.accepted(hit.generation().get())?;
            scope_fields(&mut out, query.scope_label, &query.scope_path,
                query.report.selected_members(), query.report.captured_members(),
                query.report.membership_complete())?;
        }
        out.literal(",\"selection\":")?;
        if let Some((id, hit)) = selected {
            let original = capture.hit_bytes(hit)?;
            if original.len() > MAX_SAVED_MATCHED_TEXT_BYTES {
                return Err(SavedRepositoryError::MissingHit);
            }
            let query = self.accepted(hit.generation().get())?;
            if let AcceptedNeedle::Raw(needle) = &query.needle {
                // Raw matches may include a BOM or split a decoded source unit.
                // Their exact byte witness is independent of the scalar-aware
                // context window, which may omit or adjust those same bytes.
                if original != needle.as_slice() { return Err(SavedRepositoryError::MissingHit); }
                check(canceled)?;
                out.literal("{\"query_generation\":")?; out.integer(hit.generation().get())?;
                out.literal(",\"hit_id\":")?; out.integer(id)?;
                query.needle.encode_matching(&mut out)?;
                out.literal(",\"domain\":\"original-source-bytes\",\"original_range\":")?;
                out.range(hit.original_range())?;
                out.literal(",\"text\":null,\"needle_hex\":")?; out.hex(needle)?;
                out.literal(",\"original_hex\":")?; out.hex(original)?;
                out.literal(",\"index_generation\":")?; optional(&mut out, query.index_generation)?;
                out.literal(",\"index_pin\":")?;
                if let Some(pin) = query.index_pin { out.quoted(&pin.to_hex())?; } else { out.literal("null")?; }
                out.literal(",\"index_policy\":")?; out.quoted(query.index_policy())?;
                out.literal("}")?;
            } else {
                let case_sensitive = query.needle.case_sensitive();
                // Decode the verified original span, not the normalized needle.
                // Mapping starts at its original offset so an interior BOM stays text.
                let [text_id] = self.allocations()?;
                let text_lease = self.budget.try_reserve_managed(self.owner(), text_id,
                    ByteLength::new((original.len().max(4) * 256 + 4096) as u64))
                    .map_err(|_| AppError::Admission)?;
                let text = CaptureEncodingMap::build_with_base_offset(original,
                    detect_encoding(capture.bytes()), hit.original_range().start().get(), 0, 0, 0)
                    .map_err(|_| SavedRepositoryError::MissingHit)?;
                if text.decoded_text().is_empty() || text.decoded_text().len() > MAX_SAVED_MATCHED_TEXT_BYTES
                    || text.spans().iter().any(|span|
                        matches!(span.kind, SpanKind::ReplacementMalformed | SpanKind::EscapedByte)) {
                    return Err(SavedRepositoryError::MissingHit);
                }
                check(canceled)?;
                out.literal("{\"query_generation\":")?; out.integer(hit.generation().get())?;
                out.literal(",\"hit_id\":")?; out.integer(id)?;
                encode_matching(&mut out, case_sensitive)?;
                out.literal(",\"domain\":\"original-source-bytes\",\"original_range\":")?; out.range(hit.original_range())?;
                out.literal(",\"text\":")?; out.quoted(text.decoded_text())?;
                out.literal(",\"original_hex\":")?; out.hex(original)?; out.literal("}")?;
                drop(text); drop(text_lease);
            }
        } else { out.literal("null")?; }
        out.literal(",\"reader\":")?; out.literal(info.as_str())?;
        out.literal(",\"window\":")?; out.literal(window.as_str())?; out.literal("}\n")?;
        let response = self.finish(out, false, canceled)?;
        Ok((reader, response))
    }
    fn accepted(&self, generation: u64) -> Result<&AcceptedQuery, SavedRepositoryError> {
        let query = self.query.as_ref().ok_or(SavedRepositoryError::MissingQuery)?;
        if query.generation != generation { return Err(SavedRepositoryError::StaleQuery); }
        let qgen = QueryGeneration::new(self.owner(), generation).map_err(|_| SavedRepositoryError::StaleQuery)?;
        query.report.validate_delivery(self.archive_digest(), qgen)?;
        Ok(query)
    }
    fn encode_page(&self, out: &mut Output, query: &AcceptedQuery, start: usize, limit: usize,
        canceled: &mut impl FnMut() -> bool) -> Result<(), SavedRepositoryError> {
        let report = &query.report; let stats = report.stats();
        out.literal(",\"query_generation\":")?; out.integer(query.generation)?;
        scope_fields(out, query.scope_label, &query.scope_path, report.selected_members(),
            report.captured_members(), report.membership_complete())?;
        out.literal(",\"needle\":")?;
        match &query.needle {
            AcceptedNeedle::Text { value, .. } => out.quoted(value)?,
            AcceptedNeedle::Raw(value) => {
                out.literal("null,\"needle_hex\":")?; out.hex(value)?;
                out.literal(",\"needle_bytes\":")?; out.integer(value.len() as u64)?;
            }
        }
        out.literal(",\"index_generation\":")?; optional(out, query.index_generation)?;
        out.literal(",\"index_pin\":")?;
        if let Some(pin) = query.index_pin { out.quoted(&pin.to_hex())?; } else { out.literal("null")?; }
        query.needle.encode_matching(out)?;
        out.literal(",\"index_used\":")?; out.boolean(query.index_generation.is_some())?;
        out.literal(",\"index_policy\":")?;
        out.quoted(query.index_policy())?;
        out.literal(",\"search_complete\":")?; out.boolean(report.is_complete())?;
        out.literal(",\"count_all_matches\":")?; out.boolean(report.count_all_matches())?;
        out.literal(",\"matches_seen_exact\":")?; out.boolean(report.is_complete())?;
        out.literal(",\"truncated\":")?; out.boolean(report.truncated())?;
        window_fields(out, report.skip_matches(), report.skipped_matches(),
            report.has_more_matches(), report.next_match_offset())?;
        for (key, value) in [("retained_hits", report.hits().len() as u64), ("matches_seen", report.matches_seen()),
            ("max_matches", report.max_matches() as u64), ("matching_files", report.matching_files() as u64),
            ("retained_matching_files", report.retained_matching_files() as u64),
            ("unavailable_files", report.unavailable_files() as u64), ("unsupported_files", stats.unsupported_files as u64),
            ("member_bytes_read", query.member_bytes_read), ("member_read_calls", query.member_read_calls),
            ("scanned_bytes", stats.scanned_bytes), ("peak_source_bytes", stats.peak_source_bytes as u64),
            ("index_eliminated_files", stats.index_eliminated_files as u64), ("fallback_files", stats.index_fallback_files as u64),
            ("posting_entries_visited", stats.posting_entries_visited as u64)] {
            out.literal(",")?; out.quoted(key)?; out.literal(":")?; out.integer(value)?;
        }
        out.literal(",\"retained_source_payload_bytes\":\"0\",\"hits\":[")?;
        let end = start.saturating_add(limit).min(report.hits().len());
        for (position, &hit) in report.hits()[start..end].iter().enumerate() {
            check(canceled)?;
            if position > 0 { out.literal(",")?; }
            let member = self.archive.directory().member(hit.ordinal()).ok_or(SavedRepositoryError::MissingHit)?;
            out.literal("{\"hit_id\":")?; out.integer((start + position) as u64 + 1)?;
            out.literal(",\"member\":")?; out.integer(hit.ordinal() as u64)?;
            out.literal(",\"file_id\":")?; out.integer(hit.file().get())?;
            out.literal(",\"source_revision\":")?; out.integer(hit.revision().get())?;
            out.literal(",\"source_digest\":")?; out.quoted(&hit.source_digest().to_hex())?;
            out.literal(",\"path\":")?; out.path(&RawPath::from_bytes(member.path).to_path_buf())?;
            out.literal(",\"original_range\":")?; out.range(hit.original_range())?; out.literal("}")?;
        }
        out.literal("],\"next_offset\":")?;
        optional(out, (end < report.hits().len()).then_some(end as u64))?; out.literal("}\n")?;
        Ok(())
    }
    fn allocations<const N: usize>(&mut self) -> Result<[ResourceAllocationId; N], SavedRepositoryError> {
        let next = self.next_allocation.checked_add(N as u64).ok_or(SavedRepositoryError::IdentityExhausted)?;
        let start = self.next_allocation; self.next_allocation = next;
        Ok(std::array::from_fn(|n| ResourceAllocationId::new(start + n as u64).expect("checked nonzero allocation")))
    }
    fn output(&mut self, command: &str) -> Result<Output, SavedRepositoryError> {
        let [id] = self.allocations()?;
        let mut out = Output::new(self.owner(), MAX_RESPONSE_BYTES, &self.budget, id)?;
        out.literal("{\"schema\":\"fcb.saved-repository/1\",\"status\":\"ok\",\"command\":")?; out.quoted(command)?;
        out.literal(",\"owner\":")?; out.integer(self.owner().get())?;
        out.literal(",\"archive_digest\":")?; out.quoted(&self.archive_digest().to_hex())?;
        out.literal(",\"members_total\":")?; out.integer(self.archive.directory().len() as u64)?;
        out.literal(",\"captured_members\":")?; out.integer(self.archive.directory().captured_files() as u64)?;
        out.literal(",\"discovery_complete\":")?; out.boolean(self.archive.directory().discovery_complete())?;
        out.literal(",\"live_root_authority\":false,\"native_presented\":false")?;
        Ok(out)
    }
    fn finish(&mut self, out: Output, partial: bool, canceled: &mut impl FnMut() -> bool)
        -> Result<HostResponse, SavedRepositoryError> {
        check(canceled)?;
        let [id] = self.allocations()?;
        let charge = out.as_bytes().len().checked_mul(3).and_then(|n| n.checked_add(4096)).ok_or(AppError::Admission)?;
        let lease = self.budget.try_reserve_managed(self.owner(), id, ByteLength::new(charge as u64)).map_err(|_| AppError::Admission)?;
        let text = copy_text(std::str::from_utf8(out.as_bytes()).map_err(|_| AppError::InvalidRange)?)?;
        check(canceled)?;
        Ok(HostResponse { text, exit_code: if partial { EXIT_PARTIAL } else { EXIT_OK }, _lease: lease })
    }
}
fn finish_query(mut query: PagedQuery<'_, '_, File>, generation: QueryGeneration,
    budget: &ResourceBudget, canceled: &mut impl FnMut() -> bool) -> Result<PagedReport, SavedRepositoryError> {
    while query.state() == PagedQueryState::Pending {
        query.step(StreamReadStep::default(), generation, budget, &mut *canceled)?;
    }
    Ok(query.finish()?)
}
fn index_fields(out: &mut Output, index: &AcceptedIndex) -> Result<(), SavedRepositoryError> {
    let io = index.pages.io_stats();
    let coverage = index.pages.stats();
    out.literal(",\"index_generation\":")?; out.integer(index.generation)?;
    out.literal(",\"index_pin\":")?; out.quoted(&index.pin.to_hex())?;
    out.literal(",\"index_kind\":\"demand-paged-postings-v1\",\"index_pin_scope\":\"page-manifest-envelope-sha256\",\"index_body_verified_on_open\":false")?;
    for (key, value) in [("index_members", coverage.members as u64),
        ("index_indexed_files", coverage.indexed_files as u64),
        ("index_uncovered_files", coverage.uncovered_files as u64),
        ("index_unavailable_files", coverage.unavailable_files as u64),
        ("index_file_bytes", index.pages.file_bytes()), ("index_manifest_bytes_read", io.manifest_bytes_read),
        ("index_page_bytes_read", io.page_bytes_read), ("index_page_loads", io.page_loads),
        ("index_cache_hits", io.cache_hits), ("index_cache_capacity_bytes", index.pages.cache_capacity_bytes() as u64)] {
        out.literal(",")?; out.quoted(key)?; out.literal(":")?; out.integer(value)?;
    }
    Ok(())
}
fn query_attempt(last: &mut u64, next: u64) -> Result<(), SavedRepositoryError> {
    if next == 0 || next <= *last { return Err(SavedRepositoryError::StaleQuery); }
    *last = next; Ok(())
}
fn index_attempt(last: &mut u64, next: u64) -> Result<(), SavedRepositoryError> {
    if next == 0 || next <= *last { return Err(SavedRepositoryError::StaleIndex); }
    *last = next; Ok(())
}
fn allocation(id: u64) -> Result<ResourceAllocationId, SavedRepositoryError> {
    ResourceAllocationId::new(id).map_err(|_| SavedRepositoryError::IdentityExhausted)
}
fn check(canceled: &mut impl FnMut() -> bool) -> Result<(), SavedRepositoryError> {
    if canceled() { Err(SavedRepositoryError::Canceled) } else { Ok(()) }
}
fn page_limits(start: usize, limit: usize, count: usize) -> Result<(), SavedRepositoryError> {
    if !(1..=MAX_SAVED_PAGE).contains(&limit) || start > count { Err(SavedRepositoryError::InvalidLimits) } else { Ok(()) }
}
fn copy_scope_path(scope: SnapshotScope<'_>) -> Result<Vec<u8>, SavedRepositoryError> {
    let path = scope.path();
    let mut copy = Vec::new();
    copy.try_reserve_exact(path.len()).map_err(|_| AppError::Admission)?;
    if copy.capacity() > path.len() { return Err(AppError::Admission.into()); }
    copy.extend_from_slice(path); Ok(copy)
}
fn scope_fields(out: &mut Output, label: &str, path: &[u8], members: usize,
    captured: usize, membership_complete: bool) -> Result<(), OutputError> {
    out.literal(",\"scope\":")?; out.quoted(label)?;
    out.literal(",\"scope_path_hex\":")?; out.hex(path)?;
    out.literal(",\"scope_known_members\":")?; out.integer(members as u64)?;
    out.literal(",\"scope_captured_members\":")?; out.integer(captured as u64)?;
    out.literal(",\"scope_membership_complete\":")?; out.boolean(membership_complete)
}
fn encode_matching(out: &mut Output, case_sensitive: bool) -> Result<(), OutputError> {
    out.literal(",\"case_sensitive\":")?; out.boolean(case_sensitive)?;
    out.literal(",\"mode\":")?;
    out.quoted(if case_sensitive { "exact-decoded-literal" } else { "unicode-lowercase-literal" })
}
/// Shared metadata for literal, expression and structural result windows.
/// next_offset still pages only the currently retained metadata; this explicit
/// next_match_offset starts another bounded scan with a fresh generation.
fn window_fields(out: &mut Output, offset: u64, skipped: u64, more: bool, next: Option<u64>)
    -> Result<(), OutputError> {
    out.literal(",\"result_offset\":")?; out.integer(offset)?;
    out.literal(",\"skipped_matches\":")?; out.integer(skipped)?;
    out.literal(",\"has_more_matches\":")?; out.boolean(more)?;
    out.literal(",\"next_match_offset\":")?; optional(out, next)
}
fn optional(out: &mut Output, value: Option<u64>) -> Result<(), OutputError> {
    if let Some(value) = value { out.integer(value) } else { out.literal("null") }
}
fn copy_text(text: &str) -> Result<String, SavedRepositoryError> {
    let mut copy = String::new(); copy.try_reserve_exact(text.len()).map_err(|_| AppError::Admission)?;
    if copy.capacity() > text.len() { return Err(AppError::Admission.into()); }
    copy.push_str(text); Ok(copy)
}

mod regex;

/// Verified saved members and search hits transferred into persistent readers.
pub mod desk;

/// Parsed Markdown links and reverse backlinks in the closed saved manifest.
pub mod relationships;
pub mod images;
pub use relationships::{RelationshipDirection, RelationshipSide, SavedRelationshipError};

/// Lexical source imports and reverse importers in the closed saved manifest.
pub mod imports;
pub use imports::{SavedImportDirection, SavedImportSide, SavedImportError};

/// Metadata-only filename/path navigation over the closed saved directory.
pub mod paths;

/// Explicit user-owned reading trails over the already opened saved archive.
pub mod trail;
pub use trail::SavedTrailError;

/// Explicit create-only FCBD construction and retained write-effect receipts.
pub mod index_build;
pub use index_build::{SavedIndexBuildLimits, SavedIndexRefreshBase};
pub mod catalog;

/// Bounded symbol, Markdown heading and whole-token searches of saved members.
pub mod structure;
