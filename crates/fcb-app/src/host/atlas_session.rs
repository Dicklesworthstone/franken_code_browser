#![forbid(unsafe_code)]

//! Retained native-host atlas navigation. Discover/pack/index once; subsequent
//! plans use the same spatial index. Candidate plans are NOT presented frames.
//! Explicit host acknowledgment selects the immutable plan used for picking.
//! All methods are worker operations; this module creates no thread or runtime.

use std::{fs, mem::size_of, path::Path, sync::Arc};
#[cfg(test)]
use std::path::PathBuf;
use fcb::{ArenaOwnerId, ByteLength, CameraGeneration, DisplayGeneration, DisplayMetrics,
    FileId, Point2D, Rect2D, Size2D};
use fcb::map::{AtlasDetail, AtlasError, AtlasHit, AtlasNodeId, Camera2D, CameraError,
    DisplayColorConfig, LayoutOptions, LayoutRevision, LodThresholds, VisibleLimits,
    VisiblePlan, VisibleQuery, VisibleState};
use fcb::map::atlas::focus::AtlasFocus;
use fcb::map::workspace::{WorkspaceAtlasError, WorkspaceAtlasLimits};
use fcb::map::workspace::retained::RetainedWorkspaceAtlas;
use fcb::search::{QueryGeneration, RawPath, ResourceAllocationId, ResourceBudget, RootId, SearchManifestId};
use fcb::search::workspace::{RootGrant, WorkspaceCatalog, WorkspaceError, WorkspaceLimits, WorkspaceStage};
use fcb::source::CancelFlag;
use fcb::source::ignore::repository::RuleLimits;
use fcb::source::path::NormalizedPath;
use fcb_core::{PresentedFrameId, ResourceLease};
use crate::{AppError, EXIT_OK, EXIT_PARTIAL, MANAGED_BYTES, input, workspace};
use crate::output::{Output, OutputError, MAX_RESPONSE_BYTES};
use super::{HostResponse, catalog_session::CatalogDiscoveryPolicy,
    reader::{ReaderSession, ReaderSessionError}};

pub const MAX_ATLAS_SESSION_FILES: usize = 20_000;
pub const MAX_ATLAS_DIRECTORY_BYTES: usize = fcb::search::workspace::MAX_WORKSPACE_PATH_BYTES;
pub const MAX_ATLAS_FILE_BYTES: usize = fcb::search::workspace::MAX_WORKSPACE_PATH_BYTES;
pub const MAX_ATLAS_SESSION_ITEMS: usize = 4096;
pub const MAX_ATLAS_SESSION_VISITS: usize = 131_072;
pub const MAX_ATLAS_HISTORY: usize = 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AtlasSessionError {
    App(AppError), Atlas(AtlasError), Workspace(WorkspaceAtlasError), Reader(ReaderSessionError),
    InvalidLimits, StaleGeneration, NoPendingPlan, NoPresentedPlan, StaleFrame,
    EmptyHistory, HistoryFull, NoFile, Canceled, IdentityExhausted,
}
impl std::fmt::Display for AtlasSessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::App(e) => write!(f, "{e}"), Self::Atlas(e) => write!(f, "{e}"),
            Self::Workspace(e) => write!(f, "{e}"), Self::Reader(e) => write!(f, "{e}"),
            other => f.write_str(match other {
                Self::InvalidLimits => "ATLAS_SESSION_INVALID_LIMITS", Self::StaleGeneration => "ATLAS_SESSION_STALE_GENERATION",
                Self::NoPendingPlan => "ATLAS_SESSION_NO_PENDING_PLAN", Self::NoPresentedPlan => "ATLAS_SESSION_NOT_PRESENTED",
                Self::StaleFrame => "ATLAS_SESSION_STALE_FRAME", Self::EmptyHistory => "ATLAS_SESSION_EMPTY_HISTORY",
                Self::HistoryFull => "ATLAS_SESSION_HISTORY_FULL", Self::NoFile => "ATLAS_SESSION_NOT_A_FILE",
                Self::Canceled => "ATLAS_SESSION_CANCELED", Self::IdentityExhausted => "ATLAS_SESSION_IDENTITY_EXHAUSTED",
                _ => unreachable!(),
            }),
        }
    }
}
impl std::error::Error for AtlasSessionError {}
impl From<AppError> for AtlasSessionError { fn from(e: AppError) -> Self { Self::App(e) } }
impl From<AtlasError> for AtlasSessionError { fn from(e: AtlasError) -> Self { Self::Atlas(e) } }
impl From<CameraError> for AtlasSessionError { fn from(e: CameraError) -> Self { Self::Atlas(e.into()) } }
impl From<WorkspaceAtlasError> for AtlasSessionError { fn from(e: WorkspaceAtlasError) -> Self { Self::Workspace(e) } }
impl From<WorkspaceError> for AtlasSessionError { fn from(e: WorkspaceError) -> Self { Self::Workspace(e.into()) } }
impl From<ReaderSessionError> for AtlasSessionError { fn from(e: ReaderSessionError) -> Self { Self::Reader(e) } }
impl From<OutputError> for AtlasSessionError { fn from(e: OutputError) -> Self { Self::App(e.into()) } }

/// Admit raw Unix directory components shared by metadata and retained atlases.
/// The path stays relative to the original project grant. No normalization of
/// backslashes, drive-looking names or non-UTF-8 bytes changes its identity.
pub fn directory_path(directory: &[u8]) -> Result<NormalizedPath, AtlasSessionError> {
    catalog_path(directory, MAX_ATLAS_DIRECTORY_BYTES, 31)
}

/// Admit one raw project-relative file, including its final name at depth 32.
/// No parent listing or display-string conversion participates in its identity.
pub fn file_path(file: &[u8]) -> Result<NormalizedPath, AtlasSessionError> {
    catalog_path(file, MAX_ATLAS_FILE_BYTES, 32)
}

fn catalog_path(raw: &[u8], max_bytes: usize, max_components: usize)
    -> Result<NormalizedPath, AtlasSessionError> {
    if raw.is_empty() || raw.len() > max_bytes
        || raw.split(|byte| *byte == b'/').count() > max_components {
        return Err(AtlasSessionError::InvalidLimits);
    }
    let mut segments = raw.split(|byte| *byte == b'/');
    let first = segments.next().ok_or(AtlasSessionError::InvalidLimits)?;
    let mut path = NormalizedPath::from_dirent_name(first)
        .map_err(|_| AtlasSessionError::InvalidLimits)?;
    for segment in segments {
        path = path.join_segment(segment).map_err(|_| AtlasSessionError::InvalidLimits)?;
    }
    Ok(path)
}

enum CatalogTarget {
    Workspace,
    Directory(NormalizedPath),
    File(NormalizedPath),
}

#[derive(Clone, Copy, Debug)]
pub struct AtlasSessionOptions {
    pub max_files: usize,
    pub visible: VisibleLimits,
    pub width: f64,
    pub height: f64,
    pub scale: f64,
}
impl Default for AtlasSessionOptions {
    fn default() -> Self { Self { max_files: 4096, visible: VisibleLimits::default(), width: 1024.0, height: 768.0, scale: 1.0 } }
}
#[derive(Clone, Copy, Debug)]
pub enum AtlasAction {
    View,
    Pan(Point2D),
    Zoom { anchor: Point2D, factor: f64 },
    Focus(u32),
    Back,
    Forward,
    Resize { width: f64, height: f64, scale: f64 },
    /// Explicit file-type display scope. An accepted change may repack
    /// geometry from the frozen shared catalog on the worker; camera ticks
    /// never repack and never read or parse source. Restoring All reuses the
    /// retained base layout, so earlier All-frame geometry stays valid.
    Scope(AtlasScope),
}
#[derive(Clone, Copy)]
struct Position { focus: AtlasFocus, camera: Camera2D, selected: Option<AtlasNodeId> }

/// A pending or presented plan pins the layout that gives its node ordinals
/// meaning. Repacking another scope must not retire the displayed frame's
/// source bindings before the host acknowledges replacement pixels.
struct PlannedAtlas {
    plan: VisiblePlan,
    atlas: Arc<RetainedWorkspaceAtlas>,
    scope: AtlasScope,
}

#[derive(Clone, Copy)]
enum HistoryChange { Keep, Push, Back, Forward, Reset }

/// Metadata selection from a host-acknowledged frame. The subsequent read is a
/// NEW observation, not source bytes captured by metadata discovery or drawing.
struct AtlasReadTarget {
    node: AtlasNodeId,
    file: FileId,
    frame: u64,
    display: u64,
    atlas: Arc<RetainedWorkspaceAtlas>,
    scope: AtlasScope,
}
pub struct AtlasSession {
    atlas: Arc<RetainedWorkspaceAtlas>,
    scoped: Option<(AtlasScope, Arc<RetainedWorkspaceAtlas>)>,
    scope: AtlasScope,
    next_layout: u64,
    position: Position,
    history: Vec<Position>,
    forward: Vec<Position>,
    pending: Option<PlannedAtlas>,
    presented: Option<PlannedAtlas>,
    frame: Option<PresentedFrameId>,
    last_attempt: u64,
    last_display_generation: u64,
    next_allocation: u64,
    visible: VisibleLimits,
    budget: ResourceBudget,
    _lease: ResourceLease,
}
impl AtlasSession {
    /// Preserve the default repository-rule scope for existing hosts.
    pub fn open(owner: ArenaOwnerId, root: &Path, options: AtlasSessionOptions,
        canceled: impl FnMut() -> bool) -> Result<Self, AtlasSessionError> {
        Self::open_with_policy(owner, root, options, CatalogDiscoveryPolicy::RepositoryRules, canceled)
    }

    /// Prepare the atlas under the same explicit discovery policy as the
    /// progressive file browser. IncludeExcluded changes membership only:
    /// root grants, symlink/special-object refusal and all bounds still apply.
    /// No ignore configuration is read for that policy. A changed policy needs
    /// a new session; existing source/layout identities are never relabeled.
    pub fn open_with_policy(owner: ArenaOwnerId, root: &Path, options: AtlasSessionOptions,
        policy: CatalogDiscoveryPolicy, canceled: impl FnMut() -> bool)
        -> Result<Self, AtlasSessionError> {
        Self::open_catalog_scope(owner, root, CatalogTarget::Workspace, options, policy, canceled)
    }

    /// Prepare a bounded directory atlas while preserving the original project
    /// grant and root-relative source identities. Ancestors provide inherited
    /// repository rules, but their siblings are not enumerated. The existing
    /// file/path/depth/worker bounds also apply to this independently sized map.
    pub fn open_directory_with_policy(owner: ArenaOwnerId, root: &Path, directory: NormalizedPath,
        options: AtlasSessionOptions, policy: CatalogDiscoveryPolicy, canceled: impl FnMut() -> bool)
        -> Result<Self, AtlasSessionError> {
        Self::open_catalog_scope(owner, root, CatalogTarget::Directory(directory), options, policy, canceled)
    }

    /// Prepare a catalog containing only an explicitly selected regular file.
    /// The original root grant and inherited repository rules still apply.
    /// Sibling enumeration never spends the selected file's metadata allowance.
    pub fn open_file_with_policy(owner: ArenaOwnerId, root: &Path, file: NormalizedPath,
        options: AtlasSessionOptions, policy: CatalogDiscoveryPolicy, canceled: impl FnMut() -> bool)
        -> Result<Self, AtlasSessionError> {
        Self::open_catalog_scope(owner, root, CatalogTarget::File(file), options, policy, canceled)
    }

    fn open_catalog_scope(owner: ArenaOwnerId, root: &Path, target: CatalogTarget,
        options: AtlasSessionOptions, policy: CatalogDiscoveryPolicy, mut canceled: impl FnMut() -> bool)
        -> Result<Self, AtlasSessionError> {
        check(&mut canceled)?;
        if root.as_os_str().is_empty() || root.as_os_str().len() > 16_384 || !(1..=MAX_ATLAS_SESSION_FILES).contains(&options.max_files)
            || !(1..=MAX_ATLAS_SESSION_ITEMS).contains(&options.visible.max_items)
            || !(1..=MAX_ATLAS_SESSION_VISITS).contains(&options.visible.max_visits) {
            return Err(AtlasSessionError::InvalidLimits);
        }
        let display = display(owner, 1, options.width, options.height, options.scale)?;
        let budget = crate::managed_budget(owner, ByteLength::new(MANAGED_BYTES)).map_err(|_| AppError::Admission)?;
        let lease = budget.try_reserve_managed(owner, allocation(4)?,
            ByteLength::new((256 * 1024 + 2 * MAX_ATLAS_HISTORY * size_of::<Position>() + size_of::<Self>()) as u64))
            .map_err(|_| AppError::Admission)?;
        if !input::NATIVE_FILE_SUPPORTED { return Err(AppError::UnsupportedPlatform.into()); }
        let root = input::absolute(root)?;
        let metadata = fs::symlink_metadata(&root).map_err(|_| AppError::Io)?;
        if metadata.file_type().is_symlink() { return Err(AppError::Symlink.into()); }
        if !metadata.is_dir() { return Err(AppError::InvalidRange.into()); }
        let root = fs::canonicalize(root).map_err(|_| AppError::Io)?;
        let grant = RootGrant::new(RootId::new(owner, 1).map_err(|_| AtlasSessionError::IdentityExhausted)?, RawPath::from_path(&root));
        let limits = WorkspaceLimits { max_files: options.max_files, max_file_bytes: 0, max_source_bytes: 0,
            ..WorkspaceLimits::default() };
        let manifest = SearchManifestId::new(owner, 1).map_err(AppError::from)?;
        let first_file = FileId::new(owner, 1).map_err(|_| AtlasSessionError::IdentityExhausted)?;
        let mut catalog = match (policy, target) {
            (CatalogDiscoveryPolicy::RepositoryRules, CatalogTarget::Workspace) => WorkspaceCatalog::open_rule_aware(
                grant, manifest, first_file, limits, RuleLimits::default(), &budget,
                [allocation(1)?, allocation(5)?])?,
            (CatalogDiscoveryPolicy::IncludeExcluded, CatalogTarget::Workspace) => WorkspaceCatalog::open(
                grant, manifest, first_file, limits, true, &budget, allocation(1)?)?,
            (CatalogDiscoveryPolicy::RepositoryRules, CatalogTarget::Directory(directory)) => WorkspaceCatalog::open_rule_aware_in_directory(
                grant, directory, manifest, first_file, limits, RuleLimits::default(), &budget,
                [allocation(1)?, allocation(5)?])?,
            (CatalogDiscoveryPolicy::IncludeExcluded, CatalogTarget::Directory(directory)) => WorkspaceCatalog::open_in_directory(
                grant, directory, manifest, first_file, limits, true, &budget, allocation(1)?)?,
            (CatalogDiscoveryPolicy::RepositoryRules, CatalogTarget::File(file)) => WorkspaceCatalog::open_rule_aware_for_file(
                grant, file, manifest, first_file, limits, RuleLimits::default(), &budget,
                [allocation(1)?, allocation(5)?])?,
            (CatalogDiscoveryPolicy::IncludeExcluded, CatalogTarget::File(file)) => WorkspaceCatalog::open_for_file(
                grant, file, manifest, first_file, limits, true, &budget, allocation(1)?)?,
        };
        while catalog.stage() == WorkspaceStage::Discovering {
            check(&mut canceled)?;
            catalog.step(&CancelFlag::new())?;
        }
        let atlas = RetainedWorkspaceAtlas::build(catalog, LayoutRevision::new(owner, 1).map_err(|_| AtlasSessionError::IdentityExhausted)?,
            Size2D::new(4096.0, 4096.0).map_err(|_| AtlasSessionError::InvalidLimits)?, LayoutOptions::modest(),
            WorkspaceAtlasLimits::default(), &budget, [allocation(2)?, allocation(3)?], &mut canceled)?;
        let index = atlas.index()?;
        let focus = index.root_node();
        let camera = index.focus_camera(focus, camera_generation(owner, 1)?, display, 12.0)?;
        drop(index);
        let mut history = Vec::new();
        let mut forward = Vec::new();
        history.try_reserve_exact(MAX_ATLAS_HISTORY).map_err(|_| AppError::Admission)?;
        forward.try_reserve_exact(MAX_ATLAS_HISTORY).map_err(|_| AppError::Admission)?;
        if history.capacity() > MAX_ATLAS_HISTORY || forward.capacity() > MAX_ATLAS_HISTORY {
            return Err(AppError::Admission.into());
        }
        check(&mut canceled)?;
        Ok(Self { atlas: Arc::new(atlas), scoped: None, scope: AtlasScope::All, next_layout: 2,
            position: Position { focus: AtlasFocus::new(focus), camera, selected: None }, history, forward, pending: None,
            presented: None, frame: None, last_attempt: 0, last_display_generation: 1, next_allocation: 10,
            visible: options.visible, budget, _lease: lease })
    }
    /// The base (All) atlas for this session's declared catalog scope. A
    /// directory or file session never widens to the project root. Search
    /// and path queries validate against this layout so an explicit scope
    /// change never retires retained workspace-wide results or re-reads source.
    pub fn atlas(&self) -> &RetainedWorkspaceAtlas { &self.atlas }
    /// The active prepared scope. A presented frame pins its own layout until
    /// a replacement is acknowledged, including while this scope changes.
    pub fn view(&self) -> &RetainedWorkspaceAtlas {
        if let Some((scope, atlas)) = &self.scoped {
            if *scope == self.scope { return atlas; }
        }
        &self.atlas
    }
    fn view_shared(&self) -> Arc<RetainedWorkspaceAtlas> {
        match &self.scoped {
            Some((scope, atlas)) if *scope == self.scope => Arc::clone(atlas),
            _ => Arc::clone(&self.atlas),
        }
    }
    pub fn scope(&self) -> &AtlasScope { &self.scope }
    /// Displayed node of a workspace file in the ACTIVE layout, for focusing
    /// workspace-wide hits without re-reading source. Out-of-scope files have
    /// no displayed node.
    pub fn focus_target_for_file(&self, file: FileId) -> Option<AtlasNodeId> {
        self.view().node_for_file(file).ok()
    }
    /// Metadata-only scope membership for a workspace file: catalog path
    /// lookup and extension comparison. Never reads or parses source bytes.
    pub fn scope_matches_file(&self, file: FileId) -> bool {
        match self.atlas.catalog().entry(file) {
            Some(entry) => self.scope.matches_path(entry.path().as_bytes()),
            None => false,
        }
    }
    /// Wire identity of the active scope plus the workspace-wide file count.
    /// Extension tokens were validated UTF-8 at construction.
    pub fn encode_scope(&self, out: &mut Output) -> Result<(), AtlasSessionError> {
        encode_scope(out, self.scope, self.atlas.file_count())
    }
    /// The immutable discovery universe, independent of display/query filters.
    /// Complete directory or file coverage never advertises complete project coverage.
    /// Paths remain reversible identities relative to the original root grant.
    pub fn encode_discovery_scope(&self, out: &mut Output) -> Result<(), AtlasSessionError> {
        out.literal(",\"discovery_scope\":")?;
        let catalog = self.atlas.catalog();
        if let Some(file) = catalog.file() {
            out.quoted("file")?;
            out.literal(",\"discovery_directory\":null,\"discovery_file\":")?;
            out.path(&file.raw().to_path_buf())?;
        } else if let Some(directory) = catalog.directory() {
            out.quoted("directory")?;
            out.literal(",\"discovery_directory\":")?;
            out.path(&directory.raw().to_path_buf())?;
            out.literal(",\"discovery_file\":null")?;
        } else {
            out.quoted("workspace")?;
            out.literal(",\"discovery_directory\":null,\"discovery_file\":null")?;
        }
        out.literal(",\"path_basis\":\"project-root\"")?;
        let aggregate = catalog.aggregate();
        for (key, count) in [
            ("discovery_excluded_entries", aggregate.excluded),
            ("discovery_unavailable_entries", aggregate.unavailable),
            ("discovery_symlinks_not_followed", aggregate.symlinks),
            ("discovery_special_objects", aggregate.special),
        ] {
            out.literal(",")?; out.quoted(key)?; out.literal(":")?; out.integer(count)?;
        }
        Ok(())
    }
    /// Named scope presets are pure extension sets; product naming lives at
    /// the host boundary, not in the layout engine.
    pub fn preset_scope(name: &str) -> Option<AtlasScope> {
        match name {
            "all" => Some(AtlasScope::All),
            "markdown" => Some(extension_scope(&["md"])?),
            "python" => Some(extension_scope(&["py"])?),
            "rust" => Some(extension_scope(&["rs"])?),
            _ => None,
        }
    }
    /// Prepare a display scope without publishing it. All uses the retained base
    /// layout, so returning to it is a cache hit by construction. One alternative
    /// scope is cached; a displayed older scope stays pinned until replacement
    /// pixels are acknowledged. Every rebuild mints a fresh layout revision.
    ///
    /// Only the successful plan transaction installs a new cached layout. A
    /// failed attempt consumes identity counters, never scope/history/source
    /// bindings. Old/new overlap remains charged by the retained atlas leases.
    fn prepare_scope(&mut self, next: AtlasScope, canceled: &mut impl FnMut() -> bool)
        -> Result<Arc<RetainedWorkspaceAtlas>, AtlasSessionError> {
        if next.is_all() { return Ok(Arc::clone(&self.atlas)); }
        if let Some((scope, atlas)) = &self.scoped {
            if *scope == next { return Ok(Arc::clone(atlas)); }
        }
        let revision = LayoutRevision::new(self.owner(), self.next_layout)
            .map_err(|_| AtlasSessionError::IdentityExhausted)?;
        self.next_layout = self.next_layout.checked_add(1)
            .ok_or(AtlasSessionError::IdentityExhausted)?;
        let layout_alloc = self.next_id()?;
        let index_alloc = self.next_id()?;
        let catalog = self.atlas.catalog_shared();
        let world = Size2D::new(4096.0, 4096.0).map_err(|_| AtlasSessionError::InvalidLimits)?;
        let scoped = RetainedWorkspaceAtlas::build_scoped(catalog, &next, revision, world,
            LayoutOptions::modest(), WorkspaceAtlasLimits::default(), &self.budget,
            [layout_alloc, index_alloc],
            &mut || canceled() || self.atlas.validate_active().is_err())?;
        Ok(Arc::new(scoped))
    }
    pub fn validate_active(&self) -> Result<(), AtlasSessionError> { Ok(self.atlas.validate_active()?) }
    pub fn pending_plan(&self) -> Option<&VisiblePlan> { self.pending.as_ref().map(|frame| &frame.plan) }
    pub fn presented_plan(&self) -> Option<&VisiblePlan> { self.presented.as_ref().map(|frame| &frame.plan) }

    /// A candidate replaces only the previous candidate, never the accepted
    /// picking frame. Failed/canceled preparation preserves camera/history/plan.
    /// Generation attempts are monotone even when work fails after admission.
    pub fn prepare(&mut self, generation: u64, action: AtlasAction, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, AtlasSessionError> {
        self.validate_active()?;
        if generation == 0 || generation <= self.last_attempt { return Err(AtlasSessionError::StaleGeneration); }
        self.last_attempt = generation;
        check(&mut canceled)?;
        // Camera 1 belongs to the initial info state, before any plan exists.
        // Keep plan/query generations distinct from that initial camera identity.
        let camera_id = camera_generation(self.owner(), generation.checked_add(1)
            .ok_or(AtlasSessionError::IdentityExhausted)?)?;
        let plan_allocation = self.next_id()?;
        // Keep a candidate's scope and retained geometry private until every
        // fallible query and response step has completed. The displayed frame
        // continues to pin its own layout while this candidate is prepared.
        let next_scope = match action {
            AtlasAction::Scope(next) => next,
            _ => self.scope,
        };
        let scope_changed = next_scope != self.scope;
        let active = self.prepare_scope(next_scope, &mut canceled)?;
        let mut out = self.output_for("plan", &active, next_scope)?;
        let index = active.index()?;
        let old = self.position;
        let mut next = old;
        let mut history_change = HistoryChange::Keep;
        match action {
            AtlasAction::Scope(_) => {},
            AtlasAction::View => {},
            AtlasAction::Pan(delta) => next.camera = old.camera.pan(delta)?,
            AtlasAction::Zoom { anchor, factor } => (next.focus, next.camera) = old.focus.zoom(&index, old.camera, anchor, factor)?,
            AtlasAction::Focus(ordinal) => {
                let node = AtlasNodeId::new(index.root(), index.revision(), ordinal);
                index.node(node)?;
                next.focus = AtlasFocus::new(node);
                next.camera = index.focus_camera(node, camera_id, old.camera.display(), 12.0)?;
                if next.focus != old.focus || next.camera.origin() != old.camera.origin()
                    || next.camera.points_per_unit() != old.camera.points_per_unit() {
                    history_change = HistoryChange::Push;
                }
                if active.file(node).is_ok() { next.selected = Some(node); }
            }
            AtlasAction::Back => {
                next = *self.history.last().ok_or(AtlasSessionError::EmptyHistory)?;
                next.camera = next.camera.with_display(old.camera.display())?;
                history_change = HistoryChange::Back;
            }
            AtlasAction::Forward => {
                next = *self.forward.last().ok_or(AtlasSessionError::EmptyHistory)?;
                next.camera = next.camera.with_display(old.camera.display())?;
                history_change = HistoryChange::Forward;
            }
            AtlasAction::Resize { width, height, scale } => {
                let dg = self.last_display_generation.checked_add(1).ok_or(AtlasSessionError::IdentityExhausted)?;
                self.last_display_generation = dg;
                next.camera = old.camera.with_display(display(self.owner(), dg, width, height, scale)?)?;
            }
        }
        if scope_changed {
            // History entries and selection identify nodes of the PREVIOUS
            // layout revision; carrying them across a repack would alias a
            // different file. A scope change is an explicit navigation reset
            // to the new layout's root.
            next.focus = AtlasFocus::new(index.root_node());
            next.camera = index.focus_camera(next.focus.node(), camera_id, old.camera.display(), 12.0)?;
            next.selected = None;
            history_change = HistoryChange::Reset;
        }
        (next.focus, next.camera) = next.focus.accommodate(&index, next.camera)?;
        if matches!(history_change, HistoryChange::Keep) && next.focus != old.focus {
            history_change = HistoryChange::Push;
        }
        // History restores transforms, not old camera identities.
        next.camera = Camera2D::new(camera_id, next.camera.display(),
            next.camera.origin(), next.camera.points_per_unit())?;
        let query_generation = QueryGeneration::new(self.owner(), generation).map_err(|_| AtlasSessionError::IdentityExhausted)?;
        let previous = self.pending_plan().or(self.presented_plan());
        let mut query = VisibleQuery::new(&index, next.focus.node(), next.camera, query_generation, LodThresholds::default(),
            self.visible, previous, &self.budget, plan_allocation)?;
        while query.state() == VisibleState::Pending {
            self.validate_active()?;
            query.step(256, query_generation, &mut canceled)?;
        }
        let plan = query.finish()?;
        let limited = plan.stats().budget_aggregates != 0 || plan.stats().precision_aggregates != 0;
        out.literal(",\"plan_generation\":")?; out.integer(generation)?;
        out.literal(",\"host_acknowledgment_required\":true,\"native_presented\":false,\"detail_limited\":")?; out.boolean(limited)?;
        position_json(&mut out, &active, next)?;
        out.literal(",\"parcels\":[")?;
        for (i, parcel) in plan.parcels().iter().enumerate() {
            check(&mut canceled)?;
            if i != 0 { out.literal(",")?; }
            out.literal("{\"node\":")?; node_json(&mut out, &active, parcel.node())?;
            out.literal(",\"detail\":")?; out.quoted(detail(parcel.detail()))?;
            out.literal(",\"logical_rect\":")?; rectangle(&mut out, parcel.logical_rect())?;
            out.literal(",\"represented_leaves\":")?; out.integer(parcel.represented_leaves() as u64)?;
            out.literal(",\"contains_selection\":")?;
            out.boolean(next.selected.map(|node| parcel.contains_file(&index, node)).transpose()?.unwrap_or(false))?;
            out.literal(",\"reason\":")?; out.quoted(&format!("{:?}", parcel.reason()))?;
            out.literal("}")?;
        }
        out.literal("],\"visited_nodes\":")?; out.integer(plan.stats().visited_nodes as u64)?;
        out.literal(",\"max_items\":")?; out.integer(self.visible.max_items as u64)?;
        out.literal(",\"max_visits\":")?; out.integer(self.visible.max_visits as u64)?;
        out.literal("}\n")?;
        drop(index);
        let response = self.finish(out, limited, &mut canceled)?;
        match history_change {
            HistoryChange::Keep => {},
            HistoryChange::Push => {
                push_history(&mut self.history, old);
                self.forward.clear();
            }
            HistoryChange::Back => {
                self.history.pop();
                push_history(&mut self.forward, old);
            }
            HistoryChange::Forward => {
                self.forward.pop();
                push_history(&mut self.history, old);
            }
            HistoryChange::Reset => {
                self.history.clear();
                self.forward.clear();
            }
        }
        if !next_scope.is_all() {
            self.scoped = Some((next_scope, Arc::clone(&active)));
        }
        self.scope = next_scope;
        self.position = next;
        self.pending = Some(PlannedAtlas { plan, atlas: active, scope: next_scope });
        Ok(response)
    }

    /// The host declares what was actually displayed; this method cannot
    /// observe a native/GPU presentation. Old picking remains active while a
    /// newer candidate is prepared. Superseded unacknowledged plans are refused.
    pub fn acknowledge(&mut self, generation: u64, frame: u64, actual_display: u64,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, AtlasSessionError> {
        self.validate_active()?; check(&mut canceled)?;
        if self.frame.is_some_and(|old| frame <= old.get()) { return Err(AtlasSessionError::StaleFrame); }
        let frame = PresentedFrameId::new(self.owner(), frame).map_err(|_| AtlasSessionError::StaleFrame)?;
        let candidate = self.pending.as_ref().is_some_and(|retained| retained.plan.generation().get() == generation);
        let retained = if candidate { self.pending.as_ref() } else {
            self.presented.as_ref().filter(|retained| retained.plan.generation().get() == generation)
        }.ok_or(AtlasSessionError::NoPendingPlan)?;
        let plan = &retained.plan;
        if plan.camera().display().generation().get() != actual_display { return Err(AtlasError::DisplayMismatch.into()); }
        plan.acknowledge_presented(frame, plan.camera().display())?;
        let atlas = Arc::clone(&retained.atlas);
        let scope = retained.scope;
        let mut out = self.output_for("acknowledge", &atlas, scope)?;
        out.literal(",\"plan_generation\":")?; out.integer(generation)?;
        out.literal(",\"frame\":")?; out.integer(frame.get())?;
        out.literal(",\"display_generation\":")?; out.integer(actual_display)?;
        out.literal(",\"presentation_evidence\":\"host-declared-not-observed\"}\n")?;
        let response = self.finish(out, false, &mut canceled)?;
        if candidate { self.presented = self.pending.take(); }
        self.frame = Some(frame);
        Ok(response)
    }
    pub fn pick(&mut self, frame: u64, actual_display: u64, point: Point2D,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, AtlasSessionError> {
        check(&mut canceled)?;
        let hit = self.hit(frame, actual_display, point)?;
        let retained = self.presented.as_ref().ok_or(AtlasSessionError::NoPresentedPlan)?;
        let atlas = Arc::clone(&retained.atlas);
        let scope = retained.scope;
        let mut out = self.output_for("pick", &atlas, scope)?;
        out.literal(",\"frame\":")?; out.integer(frame)?;
        out.literal(",\"hit\":")?;
        if let Some(hit) = hit {
            out.literal("{\"node\":")?; node_json(&mut out, &atlas, hit.node())?;
            out.literal(",\"detail\":")?; out.quoted(detail(hit.detail()))?;
            out.literal(",\"can_open_source\":")?; out.boolean(hit.detail() == AtlasDetail::File)?;
            out.literal("}")?;
        } else { out.literal("null")?; }
        out.literal("}\n")?;
        self.finish(out, false, &mut canceled)
    }
    fn hit(&self, frame: u64, actual_display: u64, point: Point2D) -> Result<Option<AtlasHit>, AtlasSessionError> {
        self.validate_active()?;
        let accepted = self.frame.ok_or(AtlasSessionError::NoPresentedPlan)?;
        if accepted.get() != frame { return Err(AtlasSessionError::StaleFrame); }
        let plan = &self.presented.as_ref().ok_or(AtlasSessionError::NoPresentedPlan)?.plan;
        let display = DisplayGeneration::new(self.owner(), actual_display).map_err(|_| AtlasError::DisplayMismatch)?;
        Ok(plan.acknowledge_presented(accepted, plan.camera().display())?.hit_test(point, display)?)
    }

    /// Explicit source action, separate from metadata-only picking. Revalidate
    /// the existing application path policy; do not open a label supplied by UI.
    /// The caller must include validate_active in its read cancellation scope.
    fn reader_target(&self, frame: u64, actual_display: u64, point: Point2D) -> Result<AtlasReadTarget, AtlasSessionError> {
        let hit = self.hit(frame, actual_display, point)?.ok_or(AtlasSessionError::NoFile)?;
        if hit.detail() != AtlasDetail::File { return Err(AtlasSessionError::NoFile); }
        let retained = self.presented.as_ref().ok_or(AtlasSessionError::NoPresentedPlan)?;
        let entry = retained.atlas.entry(hit.node())?;
        let root = retained.atlas.catalog().grant().root_path().to_path_buf();
        workspace::checked_source_path(&root, entry.path()).map_err(|_| AppError::SourceChanged)?;
        self.validate_active()?;
        Ok(AtlasReadTarget {
            node: hit.node(), file: retained.atlas.file(hit.node())?, frame, display: actual_display,
            atlas: Arc::clone(&retained.atlas), scope: retained.scope,
        })
    }
    /// Safe host composition of acknowledged file selection and retained source.
    /// Reader ownership is distinct from atlas metadata identity and is reported
    /// explicitly. A failed activation never replaces the caller's older reader.
    pub fn open_reader(&mut self, reader_owner: ArenaOwnerId, frame: u64, actual_display: u64,
        point: Point2D, max_source_bytes: usize, mut canceled: impl FnMut() -> bool)
        -> Result<(ReaderSession, HostResponse), AtlasSessionError> {
        check(&mut canceled)?;
        if reader_owner == self.owner() { return Err(AtlasError::OwnerMismatch.into()); }
        let target = self.reader_target(frame, actual_display, point)?;
        let mut stop = || canceled() || self.validate_active().is_err();
        let root = target.atlas.catalog().grant().root_path().to_path_buf();
        let member = target.atlas.entry(target.node)?.path();
        let mut reader = ReaderSession::open_project_file(reader_owner, &root, member.as_bytes(),
            max_source_bytes, &mut stop)?;
        let info = reader.info(&mut stop)?;
        let response = self.reader_link(&target, reader_owner.get(), &info, &mut canceled)?;
        Ok((reader, response))
    }
    // Internal: called only with the info of the reader just captured above.
    // Foreign callers cannot relabel arbitrary HostResponse values as readers.
    fn reader_link(&mut self, target: &AtlasReadTarget, reader_owner: u64, reader_info: &HostResponse,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, AtlasSessionError> {
        self.validate_active()?;
        if target.node.root().owner() != self.owner() || self.frame.map(|f| f.get()) != Some(target.frame)
            || self.presented_plan().map(|p| p.camera().display().generation().get()) != Some(target.display) {
            return Err(AtlasSessionError::StaleFrame);
        }
        let retained = self.presented.as_ref().ok_or(AtlasSessionError::NoPresentedPlan)?;
        if !Arc::ptr_eq(&retained.atlas, &target.atlas) || target.atlas.file(target.node)? != target.file {
            return Err(AtlasSessionError::NoFile);
        }
        let mut out = self.output_for("open-reader", &target.atlas, target.scope)?;
        out.literal(",\"frame\":")?; out.integer(target.frame)?;
        out.literal(",\"selected_node\":")?; node_json(&mut out, &target.atlas, target.node)?;
        out.literal(",\"reader_owner\":")?; out.integer(reader_owner)?;
        out.literal(",\"source_observation\":\"new-capture-after-metadata-selection\",\"reader\":")?;
        out.literal(reader_info.as_str())?; out.literal("}\n")?;
        let response = self.finish(out, false, &mut canceled)?;
        self.position.selected = self.view().node_for_file(target.file).ok();
        Ok(response)
    }

    /// Conventional tree access for keyboard/nonspatial navigation. Rows retain
    /// raw paths and stable layout ordinals; no source payload or disk walk.
    pub fn children(&mut self, parent: u32, start: usize, limit: usize, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, AtlasSessionError> {
        self.validate_active()?; check(&mut canceled)?;
        if limit == 0 || limit > 1024 || start > self.view().layout().nodes().len() { return Err(AtlasSessionError::InvalidLimits); }
        let mut out = self.output("children")?;
        let index = self.view().index()?;
        let parent = AtlasNodeId::new(index.root(), index.revision(), parent);
        let mut children = index.children(parent)?.skip(start);
        out.literal(",\"parent\":")?; node_json(&mut out, self.view(), parent)?;
        out.literal(",\"rows\":[")?;
        let mut count = 0usize;
        for node in children.by_ref().take(limit) {
            check(&mut canceled)?;
            if count != 0 { out.literal(",")?; }
            node_json(&mut out, self.view(), node)?; count += 1;
        }
        let more = children.next().is_some();
        out.literal("],\"next_offset\":")?;
        if more { out.integer((start + count) as u64)?; } else { out.literal("null")?; }
        out.literal("}\n")?;
        drop(children); drop(index);
        self.finish(out, more, &mut canceled)
    }
    pub fn info(&mut self, mut canceled: impl FnMut() -> bool) -> Result<HostResponse, AtlasSessionError> {
        self.validate_active()?; check(&mut canceled)?;
        let mut out = self.output("info")?;
        // The host may have requested this root through a different absolute
        // spelling. Bind downstream observations to the retained grant's exact
        // canonical bytes without another filesystem lookup in native input.
        out.literal(",\"root_path\":")?;
        out.path(&self.atlas.catalog().grant().root_path().to_path_buf())?;
        out.literal(",\"source_manifest\":")?;
        out.integer(self.atlas.catalog().id().revision())?;
        position_json(&mut out, self.view(), self.position)?;
        out.literal(",\"history_depth\":")?; out.integer(self.history.len() as u64)?;
        out.literal(",\"forward_history_depth\":")?; out.integer(self.forward.len() as u64)?;
        out.literal(",\"pending_plan_generation\":")?; optional(&mut out, self.pending_plan().map(|p| p.generation().get()))?;
        out.literal(",\"presented_plan_generation\":")?; optional(&mut out, self.presented_plan().map(|p| p.generation().get()))?;
        out.literal(",\"frame\":")?; optional(&mut out, self.frame.map(|f| f.get()))?;
        out.literal(",\"last_attempted_generation\":")?; out.integer(self.last_attempt)?;
        out.literal("}\n")?;
        self.finish(out, false, &mut canceled)
    }
    fn owner(&self) -> ArenaOwnerId { self.atlas.layout().owner() }
    fn next_id(&mut self) -> Result<ResourceAllocationId, AtlasSessionError> {
        let value = self.next_allocation;
        self.next_allocation = value.checked_add(1).ok_or(AtlasSessionError::IdentityExhausted)?;
        allocation(value)
    }
    fn output(&mut self, command: &str) -> Result<Output, AtlasSessionError> {
        let atlas = self.view_shared();
        self.output_for(command, &atlas, self.scope)
    }
    fn output_for(&mut self, command: &str, atlas: &RetainedWorkspaceAtlas, scope: AtlasScope)
        -> Result<Output, AtlasSessionError> {
        let id = self.next_id()?;
        let mut out = Output::new(self.owner(), MAX_RESPONSE_BYTES, &self.budget, id)?;
        out.literal("{\"schema\":\"fcb.atlas-session/1\",\"status\":\"ok\",\"command\":")?; out.quoted(command)?;
        out.literal(",\"owner\":")?; out.integer(self.owner().get())?;
        out.literal(",\"layout_revision\":")?; out.integer(atlas.layout().revision().get())?;
        out.literal(",\"discovery_complete\":")?; out.boolean(atlas.discovery_complete())?;
        out.literal(",\"catalogued_files\":")?; out.integer(atlas.file_count() as u64)?;
        out.literal(",\"discovery_policy\":")?; out.quoted(self.atlas.catalog().policy_name())?;
        workspace::rule_output::fields(&mut out, self.atlas.catalog())?;
        self.encode_discovery_scope(&mut out)?;
        encode_scope(&mut out, scope, self.atlas.file_count())?;
        out.literal(",\"retention\":\"frozen-catalog-and-spatial-index\"")?;
        Ok(out)
    }
    fn finish(&mut self, out: Output, partial: bool, canceled: &mut impl FnMut() -> bool) -> Result<HostResponse, AtlasSessionError> {
        self.validate_active()?; check(canceled)?;
        let charge = out.as_bytes().len().checked_mul(3).and_then(|n| n.checked_add(4096)).ok_or(AppError::Admission)?;
        let id = self.next_id()?;
        let lease = self.budget.try_reserve_managed(self.owner(), id, ByteLength::new(charge as u64)).map_err(|_| AppError::Admission)?;
        let mut text = String::new();
        text.try_reserve_exact(out.as_bytes().len()).map_err(|_| AppError::Admission)?;
        if text.capacity() > out.as_bytes().len() { return Err(AppError::Admission.into()); }
        text.push_str(std::str::from_utf8(out.as_bytes()).map_err(|_| AppError::InvalidRange)?);
        self.validate_active()?; check(canceled)?;
        Ok(HostResponse { text, exit_code: if partial || !self.atlas.discovery_complete() { EXIT_PARTIAL } else { EXIT_OK }, _lease: lease })
    }
}
fn position_json(out: &mut Output, atlas: &RetainedWorkspaceAtlas, position: Position) -> Result<(), AtlasSessionError> {
    out.literal(",\"focus\":")?; node_json(out, atlas, position.focus.node())?;
    out.literal(",\"selection\":")?;
    if let Some(node) = position.selected { node_json(out, atlas, node)?; } else { out.literal("null")?; }
    let c = position.camera;
    out.literal(",\"camera\":{\"generation\":")?; out.integer(c.generation().get())?;
    out.literal(",\"display_generation\":")?; out.integer(c.display().generation().get())?;
    out.literal(",\"origin_x\":")?; number(out, c.origin().x())?;
    out.literal(",\"origin_y\":")?; number(out, c.origin().y())?;
    out.literal(",\"points_per_unit\":")?; number(out, c.points_per_unit())?;
    out.literal(",\"width\":")?; number(out, c.display().logical_size().width())?;
    out.literal(",\"height\":")?; number(out, c.display().logical_size().height())?;
    out.literal(",\"scale\":")?; number(out, c.display().scale_factor())?;
    out.literal("}")?; Ok(())
}
fn node_json(out: &mut Output, atlas: &RetainedWorkspaceAtlas, key: AtlasNodeId) -> Result<(), AtlasSessionError> {
    let index = atlas.index()?;
    let node = index.node(key)?;
    out.literal("{\"ordinal\":")?; out.integer(u64::from(key.ordinal()))?;
    out.literal(",\"path\":")?; out.path(&RawPath::from_bytes(node.path()).to_path_buf())?;
    out.literal(",\"file_id\":")?;
    match atlas.file(key) { Ok(file) => out.integer(file.get())?, Err(_) => out.literal("null")? }
    out.literal(",\"kind\":")?; out.quoted(match node.kind() {
        fcb::map::NodeKind::File => "file", fcb::map::NodeKind::Directory => "directory", fcb::map::NodeKind::Placeholder => "placeholder" })?;
    out.literal("}")?; Ok(())
}

fn encode_scope(out: &mut Output, scope: AtlasScope, workspace_files: usize) -> Result<(), AtlasSessionError> {
    out.literal(",\"scope\":")?;
    match scope {
        AtlasScope::All => out.literal("\"all\"")?,
        AtlasScope::Extensions(extensions) => {
            out.literal("{\"kind\":\"extensions\",\"extensions\":[")?;
            for (i, token) in extensions.extensions().enumerate() {
                if i != 0 { out.literal(",")?; }
                out.quoted(std::str::from_utf8(token).unwrap_or(""))?;
            }
            out.literal("]}")?;
        }
    }
    out.literal(",\"workspace_files\":")?;
    out.integer(workspace_files as u64)?;
    Ok(())
}
fn push_history(history: &mut Vec<Position>, position: Position) {
    if history.len() == MAX_ATLAS_HISTORY {
        history.remove(0);
    }
    history.push(position);
}

/// Re-exported for host FFI marshaling; the scope type is engine vocabulary
/// and directly usable inside this module.
pub use fcb::map::workspace::{AtlasExtensionScope, AtlasScope, AtlasScopeError};
fn extension_scope(tokens: &[&str]) -> Option<AtlasScope> {
    AtlasExtensionScope::from_extensions(tokens.iter().map(|token| token.as_bytes()))
        .ok().map(AtlasScope::Extensions)
}
fn allocation(value: u64) -> Result<ResourceAllocationId, AtlasSessionError> {
    ResourceAllocationId::new(value).map_err(|_| AtlasSessionError::IdentityExhausted)
}
fn camera_generation(owner: ArenaOwnerId, value: u64) -> Result<CameraGeneration, AtlasSessionError> {
    CameraGeneration::new(owner, value).map_err(|_| AtlasSessionError::IdentityExhausted)
}
fn display(owner: ArenaOwnerId, generation: u64, width: f64, height: f64, scale: f64) -> Result<DisplayMetrics, AtlasSessionError> {
    if !width.is_finite() || !height.is_finite() || !scale.is_finite()
        || !(64.0..=16_384.0).contains(&width) || !(64.0..=16_384.0).contains(&height) || !(0.25..=8.0).contains(&scale) {
        return Err(AtlasSessionError::InvalidLimits);
    }
    DisplayMetrics::new(scale, Size2D::new(width, height).map_err(|_| AtlasSessionError::InvalidLimits)?, DisplayColorConfig::Srgb,
        DisplayGeneration::new(owner, generation).map_err(|_| AtlasSessionError::IdentityExhausted)?)
        .map_err(|_| AtlasSessionError::InvalidLimits)
}
fn check(canceled: &mut impl FnMut() -> bool) -> Result<(), AtlasSessionError> {
    if canceled() { Err(AtlasSessionError::Canceled) } else { Ok(()) }
}
fn optional(out: &mut Output, value: Option<u64>) -> Result<(), OutputError> {
    match value { Some(value) => out.integer(value), None => out.literal("null") }
}
fn number(out: &mut Output, value: f64) -> Result<(), AtlasSessionError> {
    if !value.is_finite() { return Err(AtlasSessionError::InvalidLimits); }
    out.literal(&value.to_string())?; Ok(())
}
fn rectangle(out: &mut Output, rect: Rect2D) -> Result<(), AtlasSessionError> {
    out.literal("{\"x\":")?; number(out, rect.min_x())?;
    out.literal(",\"y\":")?; number(out, rect.min_y())?;
    out.literal(",\"width\":")?; number(out, rect.size().width())?;
    out.literal(",\"height\":")?; number(out, rect.size().height())?;
    out.literal("}")?; Ok(())
}
fn detail(detail: AtlasDetail) -> &'static str {
    match detail { AtlasDetail::File => "file", AtlasDetail::Placeholder => "placeholder", AtlasDetail::Directory => "directory", AtlasDetail::SiblingGroup => "sibling-group" }
}


#[cfg(all(test, unix))]
mod admission_tests {
    use super::*;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("fcb-atlas-admission-{}-{}",
                std::process::id(),
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
            fs::create_dir_all(&root).unwrap();
            fs::write(root.join("a.rs"), b"rust\n").unwrap();
            fs::write(root.join("b.md"), b"markdown\n").unwrap();
            Self(root)
        }
        fn ready(&self) -> (AtlasSession, Point2D) {
            let owner = ArenaOwnerId::new(29603).unwrap();
            let mut session = AtlasSession::open(owner, &self.0, Default::default(), || false).unwrap();
            session.prepare(1, AtlasAction::Scope(AtlasSession::preset_scope("rust").unwrap()), || false).unwrap();
            let node = session.view().index().unwrap().find_path(b"a.rs").unwrap().ordinal();
            session.prepare(2, AtlasAction::Focus(node), || false).unwrap();
            let rect = session.pending_plan().unwrap().parcels()[0].logical_rect();
            let at = Point2D::new(rect.min_x() + rect.size().width() / 2.0,
                rect.min_y() + rect.size().height() / 2.0).unwrap();
            session.acknowledge(2, 1, 1, || false).unwrap();
            session.prepare(3, AtlasAction::View, || false).unwrap();
            (session, at)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    #[test]
    fn scope_admission_refusal_preserves_old_state_before_output_and_at_handoff() {
        let fixture = Fixture::new();
        let (mut probe, _) = fixture.ready();
        let mut polls = 0;
        probe.prepare(4, AtlasAction::Scope(AtlasScope::All), || {
            polls += 1;
            false
        }).unwrap();
        assert!(polls >= 3);
        drop(probe);

        // The penultimate cancellation poll precedes the complete response's
        // lease reservation. Deny that late admission as well as initial
        // output admission; both must leave the old usable scope installed.
        for deny_at in [0, polls - 1] {
            let (mut session, at) = fixture.ready();
            let scope = session.scope;
            let layout = session.view().layout().nodes().as_ptr();
            let position = session.position;
            let selected = session.position.selected;
            let history: Vec<_> = session.history.iter().map(|p| (p.focus, p.camera)).collect();
            let before_pick = session.pick(1, 1, at, || false).unwrap().as_str().to_owned();
            let reserved = session.budget.accounting().reserved();
            let budget = session.budget.clone();
            let owner = session.owner();
            let mut held = None;
            if deny_at == 0 {
                held = Some(budget.try_reserve_managed(owner, allocation(u64::MAX).unwrap(),
                    budget.accounting().ordinary_available()).unwrap());
            }
            let mut reached = 0;
            let result = session.prepare(4, AtlasAction::Scope(AtlasScope::All), || {
                reached += 1;
                if reached == deny_at {
                    held = Some(budget.try_reserve_managed(owner, allocation(u64::MAX).unwrap(),
                        budget.accounting().ordinary_available()).unwrap());
                }
                false
            });
            assert!(matches!(result, Err(AtlasSessionError::App(AppError::Admission))));
            assert!(held.is_some());
            assert_eq!(session.scope, scope);
            assert_eq!(session.view().layout().nodes().as_ptr(), layout);
            assert_eq!(session.position.focus, position.focus);
            assert_eq!(session.position.camera, position.camera);
            assert_eq!(session.position.selected, selected);
            assert_eq!(session.history.iter().map(|p| (p.focus, p.camera)).collect::<Vec<_>>(), history);
            assert_eq!(session.pending_plan().unwrap().generation().get(), 3);
            assert_eq!(session.presented_plan().unwrap().generation().get(), 2);
            drop(held);
            assert_eq!(session.budget.accounting().reserved(), reserved);
            assert_eq!(session.pick(1, 1, at, || false).unwrap().as_str(), before_pick);
            assert!(matches!(session.prepare(4, AtlasAction::View, || false),
                Err(AtlasSessionError::StaleGeneration)));
            session.prepare(5, AtlasAction::Back, || false).unwrap();
        }
    }
}
