#![forbid(unsafe_code)]

//! Progressive project browsing with bounded repository-ignore observations.
//! One worker operation advances
//! the existing bounded walker by one batch; no full-tree vector, atlas layout,
//! source capture or runtime is required before the first page. Configuration
//! reads have separate admission, counters and limits from source-payload I/O.
//! Four immutable pages remain addressable independently of total files visited.
//! Discovery order is provisional, not a globally sorted namespace snapshot.
//! Each page also retains observed direct child folders for navigation. Folder
//! rows share its entry/path bounds with files and never acquire file-reader IDs.
//!
//! A directory iterator cannot be rolled back. A consumed batch is retained
//! BEFORE response encoding/cancellation; advance(N) can therefore replay page
//! N+1 after a lost reply. Cancellation is polled between bounded walker calls,
//! never claimed to interrupt one filesystem operation. Stop pauses the cursor.

#[path = "file_finder_session.rs"]
pub mod finder;
mod document_links;
mod atlas_page;
pub use document_links::{CatalogDocumentLinkSelection, CatalogReaderAcceptance, FIRST_CATALOG_LINK_FILE_ID, MAX_CATALOG_READER_RECEIPTS};
mod content_search;
pub use content_search::{CatalogContentSearchError, CatalogContentSearchMode, CatalogContentSearchOptions,
    CatalogContentSearchSession, DEFAULT_CATALOG_STREAM_REGEX_TRANSITIONS, MAX_CATALOG_STREAM_REGEX_TRANSITIONS,
    MAX_CATALOG_STREAM_STEPS};
pub(crate) use content_search::cli::CatalogSearchProgress;
mod structure_search;
pub use structure_search::{CatalogStructureSearchError, CatalogStructureSearchMode,
    CatalogStructureSearchOptions, CatalogStructureSearchSession, MAX_CATALOG_STRUCTURE_HITS,
    MAX_CATALOG_STRUCTURE_PAGE, MAX_CATALOG_STRUCTURE_STEPS, MAX_CATALOG_STRUCTURE_QUERY_BYTES,
    MAX_CATALOG_STRUCTURE_SCAN_BYTES, MAX_CATALOG_STRUCTURE_READ_CALLS,
    MAX_CATALOG_STRUCTURE_RETAINED_SOURCE_BYTES};
mod regex_search;
pub use regex_search::{CatalogRegexSearchError, CatalogRegexSearchOptions, CatalogRegexSearchSession,
    MAX_CATALOG_REGEX_HITS, MAX_CATALOG_REGEX_PAGE, MAX_CATALOG_REGEX_STEPS,
    MAX_CATALOG_REGEX_QUERY_BYTES, MAX_CATALOG_REGEX_FILE_BYTES, MAX_CATALOG_REGEX_SCAN_BYTES,
    MAX_CATALOG_REGEX_READ_CALLS, MAX_CATALOG_REGEX_TRANSITIONS, DEFAULT_CATALOG_REGEX_SCAN_BYTES,
    DEFAULT_CATALOG_REGEX_TRANSITIONS, MAX_CATALOG_REGEX_FILE_TRANSITIONS,
    MAX_CATALOG_REGEX_RETAINED_SOURCE_BYTES, MAX_CATALOG_REGEX_WITNESS_BYTES};

use std::{collections::VecDeque, fs, mem::size_of, path::Path};
use fcb::{ArenaOwnerId, ByteLength, FileId};
use fcb::search::{ResourceAllocationId, ResourceBudget, RootId};
use fcb::source::{CancelFlag, DirectoryId, NormalizedPath, RawPath, RootGrant, SourceError, SymlinkPolicy};
use fcb::source::discovery::{BoundedDiscovery, DiscoveryAggregate, DiscoveryKind, DiscoveryLimits, DiscoveryScope};
use fcb::source::ignore::IgnoreMatcher;
use fcb::source::ignore::repository::{RepositoryRules, RuleError, RuleLimits, RULE_POLICY_NAME};
use fcb_core::ResourceLease;
use crate::{AppError, EXIT_OK, EXIT_PARTIAL, MANAGED_BYTES, input, workspace};
use crate::output::{Output, OutputError};
use super::{HostError, HostResponse, reader::{ReaderSession, ReaderSessionError, MAX_READER_SOURCE_BYTES}};

pub const MAX_CATALOG_PAGE_ENTRIES: usize = 256;
pub const MAX_CATALOG_PATH_BYTES: usize = 2048;
pub const MAX_CATALOG_DIRECTORY_BYTES: usize = MAX_CATALOG_PATH_BYTES;
// The existing walker tests its threshold BEFORE admitting the next entry.
// Charge the possible final-path overshoot as well as its ordinary 64 KiB page.
pub const MAX_CATALOG_PAGE_PATH_BYTES: usize = 64 * 1024 + MAX_CATALOG_PATH_BYTES;
pub const MAX_CATALOG_RETAINED_PAGES: usize = 4;
pub const MAX_CATALOG_RETAINED_FILES: usize = MAX_CATALOG_PAGE_ENTRIES * MAX_CATALOG_RETAINED_PAGES;
pub const MAX_CATALOG_RETAINED_PATH_BYTES: usize = MAX_CATALOG_PAGE_PATH_BYTES * MAX_CATALOG_RETAINED_PAGES;
pub const MAX_CATALOG_RESPONSE_BYTES: usize = 1024 * 1024;
const WALK_QUEUE: u32 = 4096;
const WALK_DEPTH: u32 = 32;
// Covers queued normalized paths/segments/ancestry, ReadDir observations,
// retained and incoming pages (including both bounded row-slot vectors),
// root/path scratch, and native metadata overlap. Folder and file payloads
// SHARE each page's existing entry/path bounds; no second path budget exists.
// It is constant even after millions of visited entries. Response leases are
// separately reserved; opening a reader uses its existing independent budget.
const STATE_BYTES: u64 = 64 * 1024 * 1024;
const FIRST_WINDOW_BYTES: usize = 16 * 1024;

/// Project-relative native bytes. Scope constrains enumeration before ranking.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CatalogPathScope<'a> { Workspace, Directory(&'a [u8]), File(&'a [u8]) }

/// An explicit, immutable discovery scope. Including excluded files bypasses
/// repository and product ignore rules, not root authority, special-object
/// refusal, or the walker's independent own-artifact exclusions and limits.
/// A policy change needs a new session; old page/file IDs keep their old scope.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CatalogDiscoveryPolicy {
    #[default]
    RepositoryRules,
    IncludeExcluded,
}
impl CatalogDiscoveryPolicy {
    pub const fn name(self) -> &'static str {
        match self {
            Self::RepositoryRules => RULE_POLICY_NAME,
            Self::IncludeExcluded => "all-regular-files/no-rule-files-v1",
        }
    }
    pub const fn reads_rule_files(self) -> bool { matches!(self, Self::RepositoryRules) }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CatalogSessionError {
    App(AppError), Source(SourceError), Rules(RuleError), Reader(ReaderSessionError),
    Atlas(fcb::map::AtlasError), Layout(fcb::map::LayoutError),
    InvalidLimits, ForeignOwner, StalePage, MissingFile, NoMorePages,
    StaleReaderReceipt, ReaderReceiptMismatch, OriginCaptureChanged, UnsupportedDocumentLink,
    LinkTargetNotRetained, AmbiguousLinkTarget,
    Canceled, IdentityExhausted,
}
impl CatalogSessionError {
    pub fn is_canceled(self) -> bool {
        match self {
            Self::Canceled | Self::Atlas(fcb::map::AtlasError::Canceled) | Self::Source(SourceError::Canceled) | Self::Rules(RuleError::Source(SourceError::Canceled))
                | Self::Reader(ReaderSessionError::Canceled | ReaderSessionError::Source(SourceError::Canceled)) => true,
            Self::App(error) => error.is_canceled(),
            Self::Reader(ReaderSessionError::Host(HostError::App(error)) | ReaderSessionError::App(error)) => error.is_canceled(),
            Self::Reader(ReaderSessionError::View(error)) => AppError::View(error).is_canceled(),
            _ => false,
        }
    }
}
impl std::fmt::Display for CatalogSessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::App(e) => write!(f, "{e}"), Self::Source(e) => write!(f, "{e}"), Self::Rules(e) => write!(f, "{e}"), Self::Reader(e) => write!(f, "{e}"),
            Self::Atlas(e) => write!(f, "{e}"), Self::Layout(e) => write!(f, "{e}"),
            Self::InvalidLimits => f.write_str("CATALOG_SESSION_INVALID_LIMITS"),
            Self::ForeignOwner => f.write_str("CATALOG_SESSION_FOREIGN_OWNER"),
            Self::StalePage => f.write_str("CATALOG_SESSION_STALE_PAGE"),
            Self::MissingFile => f.write_str("CATALOG_SESSION_MISSING_FILE"),
            Self::NoMorePages => f.write_str("CATALOG_SESSION_NO_MORE_PAGES"),
            Self::StaleReaderReceipt => f.write_str("CATALOG_SESSION_STALE_READER_RECEIPT"),
            Self::ReaderReceiptMismatch => f.write_str("CATALOG_SESSION_READER_RECEIPT_MISMATCH"),
            Self::OriginCaptureChanged => f.write_str("CATALOG_SESSION_ORIGIN_CAPTURE_CHANGED"),
            Self::UnsupportedDocumentLink => f.write_str("CATALOG_SESSION_UNSUPPORTED_DOCUMENT_LINK"),
            Self::LinkTargetNotRetained => f.write_str("CATALOG_SESSION_LINK_TARGET_NOT_RETAINED"),
            Self::AmbiguousLinkTarget => f.write_str("CATALOG_SESSION_AMBIGUOUS_LINK_TARGET"),
            Self::Canceled => f.write_str("CATALOG_SESSION_CANCELED"),
            Self::IdentityExhausted => f.write_str("CATALOG_SESSION_IDENTITY_EXHAUSTED"),
        }
    }
}
impl std::error::Error for CatalogSessionError {}
impl From<AppError> for CatalogSessionError { fn from(e: AppError) -> Self { Self::App(e) } }
impl From<SourceError> for CatalogSessionError { fn from(e: SourceError) -> Self { Self::Source(e) } }
impl From<RuleError> for CatalogSessionError { fn from(e: RuleError) -> Self { Self::Rules(e) } }
impl From<ReaderSessionError> for CatalogSessionError { fn from(e: ReaderSessionError) -> Self { Self::Reader(e) } }
impl From<OutputError> for CatalogSessionError { fn from(e: OutputError) -> Self { Self::App(e.into()) } }
impl From<fcb::map::AtlasError> for CatalogSessionError { fn from(e: fcb::map::AtlasError) -> Self { Self::Atlas(e) } }
impl From<fcb::map::LayoutError> for CatalogSessionError { fn from(e: fcb::map::LayoutError) -> Self { Self::Layout(e) } }

struct CatalogFile { id: FileId, path: NormalizedPath, observed_bytes: u64 }
// A session-local metadata identity in a namespace separate from FileId. It is
// not a directory descriptor or authority to reopen a previously observed path.
struct CatalogDirectory { id: u64, path: NormalizedPath }
struct CatalogPage { id: u64, files: Vec<CatalogFile>, directories: Vec<CatalogDirectory>, path_bytes: usize }

pub struct CatalogSession {
    grant: RootGrant,
    discovery_policy: CatalogDiscoveryPolicy,
    // Discovery is narrower than the project grant. Keep its exact raw target
    // after the walker retires so replay and complete/partial receipts agree.
    scope: DiscoveryScope,
    // Bounded exact spelling admitted at open, before canonicalization. It is
    // a label alias only; all later acquisition uses the canonical grant.
    requested_root: RawPath,
    root_identity: DirectoryId,
    discovery: Option<BoundedDiscovery>,
    // Preserve admitted rule observations/diagnostics when traversal ends;
    // retiring the cursor must not erase the evidence behind partial coverage.
    repository_rules: Option<RepositoryRules>,
    aggregate: DiscoveryAggregate,
    pages: VecDeque<CatalogPage>,
    latest_page: u64,
    catalogued_files: u64,
    catalogued_directories: u64,
    next_link_file: u64,
    complete: bool,
    paused: bool,
    reader_receipts: document_links::CatalogReaderReceipts,
    next_allocation: u64,
    budget: ResourceBudget,
    _lease: ResourceLease,
}
impl CatalogSession {
    /// Open a canonical, nonsymlink root and publish exactly one walker batch.
    /// Native browsing honors the shared supported .gitignore/.fcbignore policy;
    /// opening authorizes bounded configuration reads, never source capture.
    /// A page containing only directories/exclusions can have no file rows and
    /// still have more=true. That is progress, never proof of an empty project.
    pub fn open(owner: ArenaOwnerId, root: &Path, canceled: impl FnMut() -> bool)
        -> Result<Self, CatalogSessionError> {
        Self::open_with_policy(owner, root, CatalogDiscoveryPolicy::RepositoryRules, canceled)
    }

    /// Open with an explicitly selected discovery policy. IncludeExcluded
    /// performs metadata-only discovery: even malformed or unreadable ignore
    /// files do not become hidden configuration reads or block that scope.
    pub fn open_with_policy(owner: ArenaOwnerId, root: &Path, policy: CatalogDiscoveryPolicy,
        canceled: impl FnMut() -> bool)
        -> Result<Self, CatalogSessionError> {
        Self::open_for_path(owner, root, policy, CatalogPathScope::Workspace, canceled)
    }

    /// Browse one existing directory without enumerating its siblings. Paths,
    /// depth limits and explicit reader/link authority remain relative to the
    /// ORIGINAL project grant. Completing this walk proves nothing about other
    /// project directories. A different target requires a new session.
    pub fn open_directory_with_policy(owner: ArenaOwnerId, root: &Path,
        directory: &[u8], policy: CatalogDiscoveryPolicy, canceled: impl FnMut() -> bool)
        -> Result<Self, CatalogSessionError> {
        Self::open_for_path(owner, root, policy, CatalogPathScope::Directory(directory), canceled)
    }

    /// Start inside an explicit folder or at the exact file. A visible set can
    /// span the project and still uses the full walk to establish membership.
    fn open_for_search(owner: ArenaOwnerId, root: &Path, policy: CatalogDiscoveryPolicy,
        scope: &super::atlas_search::AtlasSearchScope, canceled: impl FnMut() -> bool)
        -> Result<Self, CatalogSessionError> {
        use super::atlas_search::AtlasSearchPathKind;
        let (kind, raw) = scope.path_predicate();
        let target = match kind {
            AtlasSearchPathKind::Directory => CatalogPathScope::Directory(raw),
            AtlasSearchPathKind::File => CatalogPathScope::File(raw),
            AtlasSearchPathKind::Workspace | AtlasSearchPathKind::Visible => CatalogPathScope::Workspace,
        };
        Self::open_for_path(owner, root, policy, target, canceled)
    }

    fn open_for_path(owner: ArenaOwnerId, root: &Path, policy: CatalogDiscoveryPolicy,
        target: CatalogPathScope<'_>,
        mut canceled: impl FnMut() -> bool)
        -> Result<Self, CatalogSessionError> {
        check(&mut canceled)?;
        if root.as_os_str().is_empty() || root.as_os_str().len() > 16_384 {
            return Err(CatalogSessionError::InvalidLimits);
        }
        if !input::NATIVE_FILE_SUPPORTED { return Err(AppError::UnsupportedPlatform.into()); }
        let budget = crate::managed_budget(owner, ByteLength::new(MANAGED_BYTES)).map_err(|_| AppError::Admission)?;
        let lease = budget.try_reserve_managed(owner, allocation(1)?,
            ByteLength::new(STATE_BYTES + size_of::<Self>() as u64)).map_err(|_| AppError::Admission)?;
        // Share the existing raw Unix component admission with directory atlas
        // focus. This preserves backslashes/non-UTF-8 names and the 31-component
        // limit; all path allocations are covered by the state reservation.
        let scope = match target {
            CatalogPathScope::Workspace => Ok(DiscoveryScope::Workspace),
            CatalogPathScope::Directory(raw) => super::atlas_session::directory_path(raw).map(DiscoveryScope::Directory),
            CatalogPathScope::File(raw) => super::atlas_session::file_path(raw).map(DiscoveryScope::File),
        }.map_err(|_| CatalogSessionError::InvalidLimits)?;
        if scope.directory().or_else(|| scope.file()).is_some_and(|path| path.as_bytes().len() > MAX_CATALOG_PATH_BYTES) {
            return Err(CatalogSessionError::InvalidLimits);
        }
        let root = input::absolute(root)?;
        let requested_root = RawPath::from_path(&root);
        let metadata = fs::symlink_metadata(&root).map_err(|_| AppError::Io)?;
        if metadata.file_type().is_symlink() { return Err(AppError::Symlink.into()); }
        if !metadata.is_dir() { return Err(AppError::InvalidRange.into()); }
        let root = fs::canonicalize(root).map_err(|_| AppError::Io)?;
        if root.as_os_str().len() > 16_384 { return Err(CatalogSessionError::InvalidLimits); }
        let root_identity = DirectoryId::from_path(&root)?;
        let grant = RootGrant::new(RootId::new(owner, 1).map_err(|_| CatalogSessionError::IdentityExhausted)?, RawPath::from_path(&root));
        let limits = DiscoveryLimits::new(1, WALK_DEPTH, MAX_CATALOG_PATH_BYTES as u32,
            MAX_CATALOG_PAGE_ENTRIES as u32, 64 * 1024, WALK_QUEUE)?;
        let discovery = match (policy, &scope) {
            (CatalogDiscoveryPolicy::RepositoryRules, DiscoveryScope::Workspace) => BoundedDiscovery::open_rule_aware(
                grant.clone(), limits, RuleLimits::default(), &budget, allocation(2)?)?,
            (CatalogDiscoveryPolicy::IncludeExcluded, DiscoveryScope::Workspace) => BoundedDiscovery::open_metadata_only(
                grant.clone(), SymlinkPolicy::DisallowAll, limits, IgnoreMatcher::include_all())?,
            (CatalogDiscoveryPolicy::RepositoryRules, DiscoveryScope::Directory(directory)) => BoundedDiscovery::open_rule_aware_in_directory(
                grant.clone(), directory.clone(), limits, RuleLimits::default(), &budget, allocation(2)?)?,
            (CatalogDiscoveryPolicy::IncludeExcluded, DiscoveryScope::Directory(directory)) => BoundedDiscovery::open_metadata_only_in_directory(
                grant.clone(), directory.clone(), limits, IgnoreMatcher::include_all())?,
            (CatalogDiscoveryPolicy::RepositoryRules, DiscoveryScope::File(file)) => BoundedDiscovery::open_rule_aware_for_file(
                grant.clone(), file.clone(), limits, RuleLimits::default(), &budget, allocation(2)?)?,
            (CatalogDiscoveryPolicy::IncludeExcluded, DiscoveryScope::File(file)) => BoundedDiscovery::open_metadata_only_for_file(
                grant.clone(), file.clone(), limits, IgnoreMatcher::include_all())?,
        };
        let mut pages = VecDeque::new();
        pages.try_reserve_exact(MAX_CATALOG_RETAINED_PAGES).map_err(|_| AppError::Admission)?;
        if pages.capacity() > MAX_CATALOG_RETAINED_PAGES { return Err(AppError::Admission.into()); }
        let mut session = Self { grant, discovery_policy: policy, scope, requested_root, root_identity, discovery: Some(discovery), repository_rules: None,
            aggregate: DiscoveryAggregate::default(),
            pages, latest_page: 0, catalogued_files: 0, catalogued_directories: 0,
            next_link_file: FIRST_CATALOG_LINK_FILE_ID, complete: false, paused: false,
            reader_receipts: document_links::CatalogReaderReceipts::default(), next_allocation: 3, budget, _lease: lease };
        session.consume_page(&mut canceled)?;
        session.validate_active()?;
        check(&mut canceled)?;
        Ok(session)
    }

    pub fn owner(&self) -> ArenaOwnerId { self.grant.owner() }
    pub fn grant(&self) -> &RootGrant { &self.grant }
    pub const fn discovery_policy(&self) -> CatalogDiscoveryPolicy { self.discovery_policy }
    pub fn directory(&self) -> Option<&NormalizedPath> { self.scope.directory() }

    fn rule_policy_complete(&self) -> bool {
        !self.discovery_policy.reads_rule_files()
            || self.rule_policy().is_some_and(|rules| rules.stats().is_complete())
    }

    fn rule_policy(&self) -> Option<&RepositoryRules> {
        self.repository_rules.as_ref().or_else(|| self.discovery.as_ref().and_then(BoundedDiscovery::repository_rules))
    }
    fn retire_discovery(&mut self) {
        self.repository_rules = self.discovery.take().and_then(BoundedDiscovery::into_repository_rules);
    }
    fn encode_discovery_scope(&self, out: &mut Output) -> Result<(), OutputError> {
        out.literal(",\"discovery_scope\":")?;
        out.quoted(match self.scope {
            DiscoveryScope::Workspace => "workspace", DiscoveryScope::Directory(_) => "directory",
            DiscoveryScope::File(_) => "file",
        })?;
        for (key, path) in [("discovery_directory", self.scope.directory()), ("discovery_file", self.scope.file())] {
            out.literal(",")?; out.quoted(key)?; out.literal(":")?;
            if let Some(path) = path { out.path(&path.raw().to_path_buf())?; } else { out.literal("null")?; }
        }
        out.literal(",\"path_basis\":\"project-root\"")
    }

    fn encode_rule_policy(&self, out: &mut Output) -> Result<(), OutputError> {
        // Eight worst-case diagnostic paths fit alongside a full catalog page
        // in the existing response envelope. The omitted count remains exact.
        workspace::rule_output::policy_fields(out, self.discovery_policy.reads_rule_files(),
            self.rule_policy(), self.complete, 8)
    }

    /// Root identity is pinned across a long-lived iterator. This detects an
    /// observed replacement/root symlink, not hostile ancestor races; those
    /// require the separately qualified native descriptor-relative service.
    pub fn validate_active(&self) -> Result<(), CatalogSessionError> {
        self.grant.validate_active()?;
        let root = self.grant.root_path().to_path_buf();
        let metadata = fs::symlink_metadata(&root).map_err(|_| AppError::SourceChanged)?;
        if metadata.file_type().is_symlink() || !metadata.is_dir()
            || DirectoryId::from_path(&root).map_err(|_| AppError::SourceChanged)? != self.root_identity
            || fs::canonicalize(&root).map_err(|_| AppError::SourceChanged)? != root {
            return Err(AppError::SourceChanged.into());
        }
        self.grant.validate_active()?;
        Ok(())
    }

    pub fn info(&mut self, mut canceled: impl FnMut() -> bool) -> Result<HostResponse, CatalogSessionError> {
        check(&mut canceled)?; self.validate_active()?;
        let mut out = self.output("info")?;
        out.literal("}\n")?;
        self.finish(out, &mut canceled)
    }

    /// Replay immutable rows; current-session retention/progress fields may be
    /// newer than this page. No discovery or source-payload operation occurs.
    pub fn page(&mut self, page_id: u64, mut canceled: impl FnMut() -> bool) -> Result<HostResponse, CatalogSessionError> {
        check(&mut canceled)?;
        let index = self.page_index(page_id)?;
        self.validate_active()?;
        let mut out = self.output("page")?;
        let page = &self.pages[index];
        out.literal(",\"page_id\":")?; out.integer(page.id)?;
        out.literal(",\"after_page\":")?; out.integer(page.id - 1)?;
        out.literal(",\"files\":[")?;
        for (i, file) in page.files.iter().enumerate() {
            check(&mut canceled)?;
            if i != 0 { out.literal(",")?; }
            out.literal("{\"file_id\":")?; out.integer(file.id.get())?;
            out.literal(",\"path\":")?; out.path(&file.path.raw().to_path_buf())?;
            out.literal(",\"observed_bytes\":")?; out.integer(file.observed_bytes)?;
            out.literal("}")?;
        }
        out.literal("],\"directories\":[")?;
        for (i, directory) in page.directories.iter().enumerate() {
            check(&mut canceled)?;
            if i != 0 { out.literal(",")?; }
            out.literal("{\"directory_id\":")?; out.integer(directory.id)?;
            out.literal(",\"path\":")?; out.path(&directory.path.raw().to_path_buf())?;
            out.literal(",\"within_browse_limits\":")?;
            // The walker may observe a depth-32 child without descending into
            // it. Keep that observation visible; scoped opening admits at most
            // 31 components and must not turn this row into a whole-page error.
            out.boolean(directory.path.segments().len() < WALK_DEPTH as usize)?;
            out.literal("}")?;
        }
        out.literal("]}\n")?;
        self.finish(out, &mut canceled)
    }

    /// Exactly-once cursor consumption under a replayable after-page token.
    /// Repeating an older token replays its retained successor; an evicted token
    /// is refused, never interpreted as permission to skip ahead in the walk.
    pub fn advance(&mut self, after_page: u64, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, CatalogSessionError> {
        check(&mut canceled)?;
        self.page_index(after_page)?;
        let next = after_page.checked_add(1).ok_or(CatalogSessionError::IdentityExhausted)?;
        if after_page < self.latest_page { return self.page(next, canceled); }
        if self.discovery.is_none() { return Err(CatalogSessionError::NoMorePages); }
        self.consume_page(&mut canceled)?;
        // consume_page has already retained the successor. A cancellation here
        // or a failed output reservation cannot lose the consumed observations.
        self.page(next, canceled)
    }

    /// Pause between bounded worker steps without tripping the walker's
    /// terminal CancelFlag. The next advance(latest_page) resumes this cursor.
    pub fn stop(&mut self, mut canceled: impl FnMut() -> bool) -> Result<HostResponse, CatalogSessionError> {
        check(&mut canceled)?; self.validate_active()?;
        self.paused = self.discovery.is_some();
        let mut out = self.output("stop")?;
        out.literal("}\n")?;
        self.finish(out, &mut canceled)
    }

    /// The selected identity is metadata, not old source-capture authority.
    /// Capture the current regular file explicitly, using the same leaf
    /// no-follow/nonblocking opened-object checks as ReaderSession::open.
    /// Stale/foreign selections fail before ANY path metadata or source read.
    pub fn open_reader(&mut self, reader_owner: ArenaOwnerId, page_id: u64, file: FileId,
        max_source_bytes: usize, canceled: impl FnMut() -> bool)
        -> Result<(ReaderSession, HostResponse), CatalogSessionError> {
        let (reader, response, acceptance) = self.prepare_reader_capture(reader_owner,
            page_id, file, max_source_bytes, canceled)?;
        acceptance.accept();
        Ok((reader, response))
    }

    /// Prepare the same capture without publishing its receipt. A receiving
    /// registry consumes the opaque acceptance only after installing the reader;
    /// dropping it preserves all previously accepted catalog receipts.
    pub fn prepare_reader_capture(&mut self, reader_owner: ArenaOwnerId, page_id: u64,
        file: FileId, max_source_bytes: usize, mut canceled: impl FnMut() -> bool)
        -> Result<(ReaderSession, HostResponse, CatalogReaderAcceptance<'_>), CatalogSessionError> {
        if file.owner() != self.owner() || reader_owner == self.owner() { return Err(CatalogSessionError::ForeignOwner); }
        let index = self.page_index(page_id)?;
        let entry = self.pages[index].files.iter().find(|entry| entry.id == file).ok_or(CatalogSessionError::MissingFile)?;
        if max_source_bytes == 0 || max_source_bytes > MAX_READER_SOURCE_BYTES { return Err(CatalogSessionError::InvalidLimits); }
        let relative = entry.path.clone();
        let (reader, info, window, source_bytes, source_calls) =
            self.capture_reader(reader_owner, &relative, max_source_bytes, &mut canceled)?;
        let label = relative.raw().to_path_buf();
        let mut out = self.output("open-reader")?;
        out.literal(",\"page_id\":")?; out.integer(page_id)?;
        out.literal(",\"file_id\":")?; out.integer(file.get())?;
        out.literal(",\"path\":")?; out.path(&label)?;
        out.literal(",\"reader_owner\":")?; out.integer(reader_owner.get())?;
        out.literal(",\"source_observation\":\"new-capture-after-metadata-selection\",\"source_bytes_read\":")?;
        out.integer(source_bytes)?;
        out.literal(",\"source_read_calls\":")?; out.integer(source_calls)?;
        out.literal(",\"reader\":")?; out.literal(info.as_str())?;
        out.literal(",\"window\":")?; out.literal(window.as_str())?;
        out.literal("}\n")?;
        let response = self.finish(out, &mut canceled)?;
        self.validate_active()?;
        let acceptance = self.reader_acceptance(page_id, file, &relative, &reader)?;
        Ok((reader, response, acceptance))
    }

    /// Shared capture seam for retained metadata selections. Callers establish
    /// owner/page/query authority before entering this filesystem operation.
    fn capture_reader(&self, reader_owner: ArenaOwnerId, relative: &NormalizedPath,
        max_source_bytes: usize, canceled: &mut impl FnMut() -> bool)
        -> Result<(ReaderSession, HostResponse, HostResponse, u64, u64), CatalogSessionError> {
        if reader_owner == self.owner() { return Err(CatalogSessionError::ForeignOwner); }
        if max_source_bytes == 0 || max_source_bytes > MAX_READER_SOURCE_BYTES { return Err(CatalogSessionError::InvalidLimits); }
        check(canceled)?; self.validate_active()?;
        let root = self.grant.root_path().to_path_buf();
        workspace::checked_source_path(&root, relative)?;
        let label = relative.raw().to_path_buf();
        let (reader, info, window, source_bytes, source_calls) = {
            let mut stop = || canceled() || self.validate_active().is_err();
            // Retain a relative raw label for the native supplied-source reader;
            // actual filesystem observation and counters stay in this receipt.
            let raw = super::read_regular_bytes(max_source_bytes, MAX_READER_SOURCE_BYTES,
                || crate::input::open_scoped_regular(&root, relative), &mut stop)
                .map_err(ReaderSessionError::from)?;
            let mut reader = ReaderSession::from_bytes(reader_owner, &label, &raw.bytes, &mut stop)?;
            let info = reader.info(&mut stop)?;
            let window = reader.read_window(0, FIRST_WINDOW_BYTES, &mut stop)?;
            (reader, info, window, raw.bytes.len() as u64, raw.read_calls)
        };
        self.validate_active()?; check(canceled)?;
        Ok((reader, info, window, source_bytes, source_calls))
    }

    fn page_index(&self, id: u64) -> Result<usize, CatalogSessionError> {
        self.pages.iter().position(|page| page.id == id).ok_or(CatalogSessionError::StalePage)
    }
    fn consume_page(&mut self, canceled: &mut impl FnMut() -> bool) -> Result<(), CatalogSessionError> {
        check(canceled)?; self.validate_active()?;
        let id = self.latest_page.checked_add(1).ok_or(CatalogSessionError::IdentityExhausted)?;
        self.catalogued_files.checked_add(MAX_CATALOG_PAGE_ENTRIES as u64)
            .filter(|last| *last < FIRST_CATALOG_LINK_FILE_ID).ok_or(CatalogSessionError::IdentityExhausted)?;
        self.catalogued_directories.checked_add(MAX_CATALOG_PAGE_ENTRIES as u64)
            .ok_or(CatalogSessionError::IdentityExhausted)?;
        let mut files = Vec::new();
        files.try_reserve_exact(MAX_CATALOG_PAGE_ENTRIES).map_err(|_| AppError::Admission)?;
        if files.capacity() > MAX_CATALOG_PAGE_ENTRIES { return Err(AppError::Admission.into()); }
        let mut directories = Vec::new();
        directories.try_reserve_exact(MAX_CATALOG_PAGE_ENTRIES).map_err(|_| AppError::Admission)?;
        if directories.capacity() > MAX_CATALOG_PAGE_ENTRIES { return Err(AppError::Admission.into()); }
        let discovery = self.discovery.as_mut().ok_or(CatalogSessionError::NoMorePages)?;
        // An FnMut poll cannot be installed inside this existing synchronous
        // walker. Its documented entry/path/transition limits bound the step.
        // Do not cancel its Flag after consuming a page and discard that page.
        let batch = discovery.next_batch(&CancelFlag::new());
        self.aggregate = discovery.aggregate();
        let walker_complete = discovery.is_complete();
        let batch = match batch {
            Ok(batch) => batch,
            Err(error) => { self.retire_discovery(); self.complete = false; self.paused = false; return Err(error.into()); }
        };
        let more = batch.as_ref().is_some_and(|batch| batch.more());
        let mut path_bytes = 0;
        if let Some(batch) = batch {
            for entry in batch.entries() {
                if entry.is_excluded() { continue; }
                match entry.kind() {
                    DiscoveryKind::File => {
                        self.catalogued_files += 1; // Whole-batch headroom checked before advancing.
                        let file = FileId::new(self.owner(), self.catalogued_files).expect("checked nonzero catalog identity");
                        path_bytes += entry.path().as_bytes().len();
                        files.push(CatalogFile { id: file, path: entry.path().clone(), observed_bytes: entry.observed_len().unwrap_or(0) });
                    }
                    DiscoveryKind::Directory if direct_child(entry.path().as_bytes(), self.scope.directory()) => {
                        self.catalogued_directories += 1;
                        path_bytes += entry.path().as_bytes().len();
                        directories.push(CatalogDirectory { id: self.catalogued_directories, path: entry.path().clone() });
                    }
                    _ => {}
                }
            }
        }
        let a = self.aggregate;
        self.complete = !more && walker_complete && a.unavailable == 0 && a.cycles == 0
            && a.depth_limited == 0 && a.path_limited == 0 && a.queue_refused == 0
            && self.rule_policy_complete();
        if !more { self.retire_discovery(); }
        self.paused = false;
        if self.pages.len() == MAX_CATALOG_RETAINED_PAGES { self.pages.pop_front(); }
        self.pages.push_back(CatalogPage { id, files, directories, path_bytes });
        self.latest_page = id;
        Ok(()) // No fallible work between cursor consumption and page retention.
    }

    fn output(&mut self, command: &str) -> Result<Output, CatalogSessionError> {
        let allocation = self.next_id()?;
        let mut out = Output::new(self.owner(), MAX_CATALOG_RESPONSE_BYTES, &self.budget, allocation)?;
        out.literal("{\"schema\":\"fcb.project-catalog-session/1\",\"status\":\"ok\",\"command\":")?;
        out.quoted(command)?;
        out.literal(",\"owner\":")?; out.integer(self.owner().get())?;
        out.literal(",\"identity_scope\":\"retained-session\",\"ordering\":\"provisional-discovery-order\",\"policy\":")?;
        out.quoted(self.discovery_policy.name())?;
        self.encode_discovery_scope(&mut out)?;
        out.literal(",\"directory_rows_policy\":\"direct-child-directories-v1\"")?;
        self.encode_rule_policy(&mut out)?;
        out.literal(",\"native_presented\":false,\"discovery_source_bytes_read\":\"0\",\"discovery_source_read_calls\":\"0\",\"state\":")?;
        out.quoted(if self.complete { "complete" } else if self.discovery.is_none() { "partial" }
            else if self.paused { "paused" } else { "discovering" })?;
        out.literal(",\"more\":")?; out.boolean(self.discovery.is_some())?;
        out.literal(",\"paused\":")?; out.boolean(self.paused)?;
        out.literal(",\"discovery_complete\":")?; out.boolean(self.complete)?;
        for (key, value) in [("latest_page", self.latest_page),
            ("first_retained_page", self.pages.front().map_or(0, |page| page.id)),
            ("retained_pages", self.pages.len() as u64),
            ("retained_files", self.pages.iter().map(|page| page.files.len() as u64).sum()),
            ("retained_directories", self.pages.iter().map(|page| page.directories.len() as u64).sum()),
            ("retained_path_bytes", self.pages.iter().map(|page| page.path_bytes as u64).sum()),
            ("catalogued_files", self.catalogued_files), ("catalogued_directories", self.catalogued_directories)] {
            out.literal(",")?; out.quoted(key)?; out.literal(":")?; out.integer(value)?;
        }
        out.literal(",\"limits\":{")?;
        for (i, (key, value)) in [("page_entries", MAX_CATALOG_PAGE_ENTRIES),
            ("page_path_bytes", MAX_CATALOG_PAGE_PATH_BYTES), ("max_path_bytes", MAX_CATALOG_PATH_BYTES),
            ("retained_pages", MAX_CATALOG_RETAINED_PAGES), ("retained_files", MAX_CATALOG_RETAINED_FILES),
            ("retained_path_bytes", MAX_CATALOG_RETAINED_PATH_BYTES)].into_iter().enumerate() {
            if i != 0 { out.literal(",")?; }
            out.quoted(key)?; out.literal(":")?; out.integer(value as u64)?;
        }
        out.literal("},\"discovery\":{")?;
        let a = self.aggregate;
        for (i, (key, value)) in [("files", a.files), ("directories", a.directories),
            ("excluded_entries", a.excluded), ("symlinks_not_followed", a.symlinks),
            ("special_objects", a.special), ("unavailable", a.unavailable), ("cycles", a.cycles),
            ("path_limited", a.path_limited), ("depth_limited", a.depth_limited),
            ("queue_refused", a.queue_refused)].into_iter().enumerate() {
            if i != 0 { out.literal(",")?; }
            out.quoted(key)?; out.literal(":")?; out.integer(value)?;
        }
        out.literal("}")?;
        Ok(out)
    }
    fn next_id(&mut self) -> Result<ResourceAllocationId, CatalogSessionError> {
        let value = self.next_allocation;
        self.next_allocation = value.checked_add(1).ok_or(CatalogSessionError::IdentityExhausted)?;
        allocation(value)
    }
    fn finish(&mut self, out: Output, canceled: &mut impl FnMut() -> bool) -> Result<HostResponse, CatalogSessionError> {
        self.validate_active()?; check(canceled)?;
        let charge = out.as_bytes().len().checked_mul(3).and_then(|n| n.checked_add(4096)).ok_or(AppError::Admission)?;
        let allocation = self.next_id()?;
        let lease = self.budget.try_reserve_managed(self.owner(), allocation, ByteLength::new(charge as u64))
            .map_err(|_| AppError::Admission)?;
        let mut text = String::new();
        text.try_reserve_exact(out.as_bytes().len()).map_err(|_| AppError::Admission)?;
        if text.capacity() > out.as_bytes().len() { return Err(AppError::Admission.into()); }
        text.push_str(std::str::from_utf8(out.as_bytes()).map_err(|_| AppError::InvalidRange)?);
        self.validate_active()?; check(canceled)?;
        Ok(HostResponse { text, exit_code: if self.complete { EXIT_OK } else { EXIT_PARTIAL }, _lease: lease })
    }
}
fn direct_child(path: &[u8], directory: Option<&NormalizedPath>) -> bool {
    let parent = path.iter().rposition(|byte| *byte == b'/').map_or(&[][..], |at| &path[..at]);
    parent == directory.map_or(&[][..], NormalizedPath::as_bytes)
}
fn allocation(value: u64) -> Result<ResourceAllocationId, CatalogSessionError> {
    ResourceAllocationId::new(value).map_err(|_| CatalogSessionError::IdentityExhausted)
}
fn check(canceled: &mut impl FnMut() -> bool) -> Result<(), CatalogSessionError> {
    if canceled() { Err(CatalogSessionError::Canceled) } else { Ok(()) }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn output_admission_failure_cannot_lose_a_consumed_page() {
        let owner = ArenaOwnerId::new(72001).unwrap();
        let root = std::env::temp_dir().join(format!("fcb-catalog-output-denial-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&root).unwrap();
        for i in 0..300 { fs::write(root.join(format!("file-{i:03}.rs")), b"").unwrap(); }
        let mut session = CatalogSession::open(owner, &root, || false).unwrap();
        let admitted = session.budget.try_reserve_managed(owner, allocation(10000).unwrap(),
            ByteLength::new(MANAGED_BYTES - STATE_BYTES - size_of::<CatalogSession>() as u64)).unwrap();
        assert!(matches!(session.advance(1, || false), Err(CatalogSessionError::App(AppError::Output(OutputError::Allocation)))));
        assert_eq!(session.latest_page, 2);
        assert_eq!(session.catalogued_files, 300);
        drop(admitted);
        let recovered = session.advance(1, || false).unwrap();
        assert!(recovered.as_str().contains("\"page_id\":\"2\""));
        assert!(recovered.as_str().contains("\"catalogued_files\":\"300\""));
        assert_eq!(session.latest_page, 2);
        // Retain the diagnostic fixture, as for the integration tests.
    }
}
