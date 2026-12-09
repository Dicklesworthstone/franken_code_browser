#![forbid(unsafe_code)]

//! Source-import navigation over the retained project's exact captured index.
//! Extraction and finite catalog resolution use the public analysis facade.
//! This independent projection does not alter Markdown relationships. No step,
//! page or activation opens working-tree source or evaluates project tooling.

use fcb::search::imports::{CapturedCargoManifest, CapturedGoModule, CapturedPackageManifest, CapturedTypeScriptConfig, TypeScriptConfigLocation, CapturedImports, ImportError, ImportLanguage, ImportKind,
    ImportResolutionKind, find_cargo_manifest, find_cargo_workspace_manifest, find_go_module, go_package_source, is_rust_dependency_import,
    find_typescript_config, is_typescript_config_import, resolve_typescript_import,
    find_package_manifest, is_package_import, resolve_package_import, MAX_PACKAGE_MANIFEST_SOURCE_BYTES,
    resolve_go_import, resolve_import, resolve_rust_dependency_import_with_workspace,
    MAX_CARGO_MANIFEST_SOURCE_BYTES, MAX_GO_MODULE_SOURCE_BYTES, MAX_TYPESCRIPT_CONFIG_SOURCE_BYTES,
    MAX_TYPESCRIPT_CONFIG_CHAIN_FILES, MAX_TYPESCRIPT_CONFIG_CHAIN_BYTES,
    MAX_IMPORT_SOURCE_BYTES, MAX_IMPORT_ITEMS, IMPORT_EXTRACTOR, IMPORT_POLICY};
use fcb::store::Sha256Digest;
use fcb::search::imports::graph::{ImportGraphFilter, ImportGraphMode, ImportGraphError,
    ImportPathWitness, IMPORT_GRAPH_MAX_BYTES, IMPORT_PATH_POLICY};
use super::*;

#[path = "imports_wire.rs"]
mod wire;

#[path = "imports_path.rs"]
mod shortest_path;

#[path = "imports_workspace.rs"]
mod package_workspace;

pub const MAX_ATLAS_IMPORTS: usize = MAX_IMPORT_ITEMS;
pub const MAX_ATLAS_IMPORT_PARSE_BYTES: u64 = 32 * 1024 * 1024;
pub const MAX_ATLAS_IMPORT_METADATA_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_ATLAS_IMPORT_SOURCE_BYTES: usize = MAX_IMPORT_SOURCE_BYTES;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AtlasImportDirection { All, Outgoing, Incoming, Dependencies, Dependents, Cycle }
impl AtlasImportDirection {
    pub const fn name(self) -> &'static str {
        match self { Self::All => "all", Self::Outgoing => "outgoing", Self::Incoming => "incoming",
            Self::Dependencies => "dependencies", Self::Dependents => "dependents", Self::Cycle => "cycle" }
    }
    fn graph_mode(self) -> Option<ImportGraphMode> {
        match self { Self::Dependencies => Some(ImportGraphMode::Dependencies),
            Self::Dependents => Some(ImportGraphMode::Dependents), Self::Cycle => Some(ImportGraphMode::Cycle),
            _ => None }
    }
}

struct ImportGraphPage {
    filter: ImportGraphFilter,
    omitted_links: usize,
    _lease: ResourceLease,
}
struct ImportPathPage {
    witness: ImportPathWitness,
    // Input-edge ordinals map the upstream witness back to exact occurrences.
    ordinals: Vec<usize>,
    omitted_links: usize,
    _lease: ResourceLease,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AtlasImportSide { Evidence, Target }
impl AtlasImportSide {
    pub const fn name(self) -> &'static str { match self { Self::Evidence => "evidence", Self::Target => "target" } }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Resolution { Captured, Unavailable, Uncaptured, OutsideScope, Missing, Ambiguous, External, Unresolved }
impl Resolution {
    fn name(self) -> &'static str {
        match self {
            Self::Captured => "captured", Self::Unavailable => "unavailable", Self::Uncaptured => "uncaptured",
            Self::OutsideScope => "outside-capture-scope", Self::Missing => "missing", Self::Ambiguous => "ambiguous",
            Self::External => "external", Self::Unresolved => "unresolved",
        }
    }
}
#[derive(Clone, Copy, Eq, PartialEq)]
enum Stop { All, ParseBytes }
impl Stop {
    fn name(self) -> &'static str { match self { Self::All => "all-source-files-examined", Self::ParseBytes => "parse-byte-limit" } }
}
#[derive(Clone, Copy)]
struct SourceProof { file: FileId, revision: SourceRevision, digest: Sha256Digest, bytes: u64 }
struct Link {
    source: SourceProof, source_link: u64, evidence: ByteRange, specifier: ByteRange,
    language: ImportLanguage, kind: ImportKind, destination: String, resolution: Resolution,
    basis: &'static str, target_file: Option<FileId>, target: Option<SourceProof>,
}
impl Link {
    fn matches(&self, file: Option<FileId>, direction: AtlasImportDirection) -> bool {
        match (file, direction) {
            (None, AtlasImportDirection::All) => true,
            (Some(file), AtlasImportDirection::All) => self.source.file == file || self.target_file == Some(file),
            (Some(file), AtlasImportDirection::Outgoing) => self.source.file == file,
            (Some(file), AtlasImportDirection::Incoming) => self.target_file == Some(file),
            _ => false,
        }
    }
}
pub(crate) struct ImportsSnapshot {
    generation: u64, index_generation: u64, manifest: u64,
    max_links: usize, max_parse_bytes: u64, metadata_bytes: usize,
    sources: Vec<FileId>, proofs: Vec<SourceProof>, links: Vec<Link>,
    eligible: usize, capture_unavailable: usize, outside_scope: usize, uncaptured: usize,
    examined: usize, scanned: usize, unsupported: usize, source_limited: usize,
    diagnostics: u64, links_seen: u64, parsed_bytes: u64, module_bytes: u64, hashed_bytes: u64,
    truncated: bool, stop: Option<Stop>, complete: bool, steps: u64, last_files: usize,
    _lease: ResourceLease,
}
pub(crate) struct ImportsWork {
    snapshot: ImportsSnapshot, parser_id: ResourceAllocationId, module_parser_id: ResourceAllocationId,
    dependency_parser_id: ResourceAllocationId, workspace_parser_id: ResourceAllocationId,
    package_parser_id: ResourceAllocationId,
    typescript_parser_ids: [ResourceAllocationId; MAX_TYPESCRIPT_CONFIG_CHAIN_FILES],
}
impl From<ImportError> for AtlasSearchError {
    fn from(error: ImportError) -> Self {
        match error { ImportError::Canceled => Self::Canceled, error => Self::Import(error) }
    }
}
impl From<ImportGraphError> for AtlasSearchError {
    fn from(error: ImportGraphError) -> Self {
        match error {
            ImportGraphError::Canceled => Self::Canceled,
            ImportGraphError::AllocationFailed => Self::App(AppError::Admission),
            ImportGraphError::EdgeLimit => Self::InvalidLimits,
            ImportGraphError::InvalidNode => Self::Import(ImportError::InvalidEvidence),
        }
    }
}
impl RetainedAtlasSearch {
    pub fn import_generation(&self) -> Option<u64> { self.imports.as_ref().map(|s| s.generation) }
    pub fn pending_import_generation(&self) -> Option<u64> { self.imports_pending.as_ref().map(|work| work.snapshot.generation) }
    pub fn cancel_imports_pending(&mut self) -> bool { self.imports_pending.take().is_some() }

    /// Freeze supported source membership without parsing or source I/O. The
    /// requested generation is independent of text and Markdown inventories.
    pub fn begin_imports(&mut self, atlas: &AtlasSession, generation: u64,
        index_generation: u64, max_links: usize, max_parse_bytes: u64,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, AtlasSearchError> {
        self.validate(atlas)?;
        if generation == 0 || generation <= self.last_import_attempt { return Err(AtlasSearchError::StaleImports); }
        self.last_import_attempt = generation;
        self.imports_pending = None;
        if !(1..=MAX_ATLAS_IMPORTS).contains(&max_links) || max_parse_bytes > MAX_ATLAS_IMPORT_PARSE_BYTES {
            return Err(AtlasSearchError::InvalidLimits);
        }
        check(&mut canceled)?;
        let [state_id, parser_id, module_parser_id, dependency_parser_id, workspace_parser_id] =
            [self.next_id()?, self.next_id()?, self.next_id()?, self.next_id()?, self.next_id()?];
        let package_parser_id = self.next_id()?;
        let mut typescript_parser_ids = [module_parser_id; MAX_TYPESCRIPT_CONFIG_CHAIN_FILES];
        for id in &mut typescript_parser_ids[1..] { *id = self.next_id()?; }
        let index = self.index.as_ref().ok_or(AtlasSearchError::MissingIndex)?;
        if index.generation != index_generation { return Err(AtlasSearchError::StaleIndex); }
        let capacity = index.engine.captured_files();
        let fixed = max_links.checked_mul(size_of::<Link>())
            .and_then(|n| capacity.checked_mul(size_of::<FileId>() + size_of::<SourceProof>()).and_then(|m| n.checked_add(m)))
            .and_then(|n| n.checked_add(size_of::<ImportsWork>() + 4096)).ok_or(AppError::Admission)?;
        if fixed > MAX_ATLAS_IMPORT_METADATA_BYTES { return Err(AtlasSearchError::InvalidLimits); }
        let lease = self.budget.try_reserve_managed(self.manifest.owner(), state_id,
            ByteLength::new(MAX_ATLAS_IMPORT_METADATA_BYTES as u64)).map_err(|_| AppError::Admission)?;
        let mut snapshot = ImportsSnapshot { generation, index_generation, manifest: index.engine.id().revision(),
            max_links, max_parse_bytes, metadata_bytes: fixed, sources: reserve(capacity)?, proofs: reserve(capacity)?,
            links: reserve(max_links)?, eligible: 0, capture_unavailable: 0, outside_scope: 0, uncaptured: 0,
            examined: 0, scanned: 0, unsupported: 0, source_limited: 0, diagnostics: 0, links_seen: 0,
            parsed_bytes: 0, module_bytes: 0, hashed_bytes: 0, truncated: false, stop: None, complete: false,
            steps: 0, last_files: 0, _lease: lease };
        let catalog = atlas.atlas().catalog();
        for (ordinal, entry) in catalog.entries().iter().enumerate() {
            check(&mut canceled)?;
            if ImportLanguage::from_path(entry.path().raw().as_bytes()).is_none() { continue; }
            snapshot.eligible += 1;
            let file = catalog.file_id(ordinal).ok_or(AtlasSearchError::WrongAtlas)?;
            if index.engine.capture(file).is_some() {
                if snapshot.sources.len() == capacity { return Err(AtlasSearchError::WrongAtlas); }
                snapshot.sources.push(file);
            } else if index.engine.unavailable_files().binary_search(&file).is_ok() {
                snapshot.capture_unavailable += 1;
            } else if !index.capture_scope.scope.includes_path(entry.path().raw().as_bytes()) {
                snapshot.outside_scope += 1;
            } else { snapshot.uncaptured += 1; }
        }
        self.validate(atlas)?; check(&mut canceled)?;
        let response = self.import_response(atlas, &snapshot, "imports-begin", &mut canceled)?;
        self.imports_pending = Some(ImportsWork { snapshot, parser_id, module_parser_id, dependency_parser_id,
            workspace_parser_id, package_parser_id, typescript_parser_ids });
        Ok(response)
    }

    /// At most one captured file is parsed per step. A canceled/failed replacement
    /// withdraws its own work and preserves the older accepted inventory.
    pub fn step_imports(&mut self, atlas: &AtlasSession, generation: u64,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, AtlasSearchError> {
        self.validate(atlas)?;
        if self.pending_import_generation() != Some(generation) {
            if self.imports_pending.is_none() && self.import_generation() == Some(generation)
                && self.last_import_attempt == generation {
                let mut out = self.import_output(atlas, "imports-step")?;
                let snapshot = self.import_snapshot(generation)?;
                let index = self.import_index(snapshot)?;
                wire::page(&mut out, atlas, index, snapshot, None, AtlasImportDirection::All, 0, 64, None, &mut canceled)?;
                return self.finish(atlas, out, !snapshot.complete, &mut canceled);
            }
            return Err(AtlasSearchError::StaleImports);
        }
        let mut work = self.imports_pending.take().ok_or(AtlasSearchError::MissingImports)?;
        self.advance_imports(atlas, &mut work, &mut canceled)?;
        let response = self.import_response(atlas, &work.snapshot, "imports-step", &mut canceled)?;
        if work.snapshot.stop.is_some() { self.imports = Some(work.snapshot); }
        else { self.imports_pending = Some(work); }
        Ok(response)
    }

    pub fn imports_page(&mut self, atlas: &AtlasSession, generation: u64,
        direction: AtlasImportDirection, relative_path: Option<&[u8]>, start: usize, limit: usize,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, AtlasSearchError> {
        self.validate(atlas)?; check(&mut canceled)?;
        if !(1..=MAX_ATLAS_SEARCH_PAGE).contains(&limit)
            || (relative_path.is_none() && direction != AtlasImportDirection::All) {
            return Err(AtlasSearchError::InvalidLimits);
        }
        let filter = match relative_path {
            Some(path) => {
                if path.is_empty() || path.len() > MAX_SEARCH_SCOPE_PATH_BYTES || path.contains(&0) {
                    return Err(AtlasSearchError::InvalidScope);
                }
                Some(find_file(atlas, path).ok_or(AtlasSearchError::MissingImportPath)?)
            }
            None => None,
        };
        let mut out = self.import_output(atlas, "imports-page")?;
        let graph_id = if direction.graph_mode().is_some() { Some(self.next_id()?) } else { None };
        let snapshot = self.import_snapshot(generation)?; let index = self.import_index(snapshot)?;
        let graph = if let (Some(mode), Some(id)) = (direction.graph_mode(), graph_id) {
            // Traversal describes only an accepted immutable inventory. It must
            // never turn an unfinished replacement into the current graph.
            if snapshot.stop.is_none() { return Err(AtlasSearchError::InvalidLimits); }
            let root = filter.ok_or(AtlasSearchError::InvalidScope)?;
            let lease = self.budget.try_reserve_managed(self.manifest.owner(), id,
                ByteLength::new(IMPORT_GRAPH_MAX_BYTES as u64)).map_err(|_| AppError::Admission)?;
            let mut edges = reserve(snapshot.links.len())?;
            for link in &snapshot.links {
                check(&mut canceled)?;
                if let Some(target) = link.target { edges.push((link.source.file.get(), target.file.get())); }
            }
            let omitted_links = snapshot.links.len() - edges.len();
            let filter = ImportGraphFilter::build(root.get(), &edges, mode, &mut canceled)?;
            Some(ImportGraphPage { filter, omitted_links, _lease: lease })
        } else { None };
        wire::page(&mut out, atlas, index, snapshot, filter, direction, start, limit, graph.as_ref(), &mut canceled)?;
        self.finish(atlas, out, !snapshot.complete, &mut canceled)
    }

    /// Selected exact source is copied to an independent reader namespace.
    /// Evidence opens at the mapped import range; target opens at byte zero.
    /// A target is a declared catalog candidate, not proof of compiler binding.
    pub fn open_import_reader(&mut self, atlas: &AtlasSession, reader_owner: ArenaOwnerId,
        generation: u64, id: u64, side: AtlasImportSide, mut canceled: impl FnMut() -> bool)
        -> Result<(ReaderSession, HostResponse), AtlasSearchError> {
        self.validate(atlas)?; check(&mut canceled)?;
        if reader_owner == self.manifest.owner() { return Err(AtlasSearchError::WrongAtlas); }
        let mut out = self.import_output(atlas, "imports-open-reader")?;
        let snapshot = self.import_snapshot(generation)?; let index = self.import_index(snapshot)?;
        let ordinal = id.checked_sub(1).and_then(|n| usize::try_from(n).ok()).ok_or(AtlasSearchError::MissingImport)?;
        let link = snapshot.links.get(ordinal).ok_or(AtlasSearchError::MissingImport)?;
        let selected = match side {
            AtlasImportSide::Evidence => link.source,
            AtlasImportSide::Target => link.target.ok_or(AtlasSearchError::ImportTargetUnavailable)?,
        };
        let source = index.engine.capture(selected.file).ok_or(AtlasSearchError::StaleIndex)?;
        if source.request().revision() != selected.revision || source.bytes().len() as u64 != selected.bytes {
            return Err(AtlasSearchError::StaleIndex);
        }
        let label = atlas.atlas().catalog().entry(selected.file).ok_or(AtlasSearchError::WrongAtlas)?.path().raw().to_path_buf();
        let mut stop = || canceled() || atlas.validate_active().is_err();
        let mut reader = ReaderSession::from_bytes(reader_owner, &label, source.bytes(), &mut stop)?;
        if reader.capture_sha256() != selected.digest { return Err(AtlasSearchError::StaleIndex); }
        let info = reader.info(&mut stop)?;
        wire::reader(&mut out, atlas, snapshot, link, id, side, selected, reader_owner, &info)?;
        let response = self.finish(atlas, out, false, &mut canceled)?;
        Ok((reader, response))
    }

    fn import_snapshot(&self, generation: u64) -> Result<&ImportsSnapshot, AtlasSearchError> {
        if let Some(work) = &self.imports_pending {
            if work.snapshot.generation == generation { return Ok(&work.snapshot); }
        }
        let snapshot = self.imports.as_ref().ok_or(AtlasSearchError::MissingImports)?;
        if snapshot.generation != generation { return Err(AtlasSearchError::StaleImports); }
        Ok(snapshot)
    }
    fn import_index(&self, snapshot: &ImportsSnapshot) -> Result<&RetainedIndex, AtlasSearchError> {
        let index = self.index.as_ref().ok_or(AtlasSearchError::MissingIndex)?;
        if index.generation != snapshot.index_generation || index.engine.id().revision() != snapshot.manifest {
            return Err(AtlasSearchError::StaleIndex);
        }
        Ok(index)
    }
    fn import_output(&mut self, atlas: &AtlasSession, command: &str) -> Result<Output, AtlasSearchError> {
        let id = self.next_id()?;
        let mut out = Output::new(self.manifest.owner(), 4 * 1024 * 1024, &self.budget, id)?;
        out.literal("{\"schema\":\"fcb.atlas-imports/1\",\"status\":\"ok\",\"command\":")?; out.quoted(command)?;
        out.literal(",\"owner\":")?; out.integer(self.manifest.owner().get())?;
        out.literal(",\"source_manifest\":")?; out.integer(self.manifest.revision())?;
        out.literal(",\"layout_revision\":")?; out.integer(self.layout.get())?;
        out.literal(",\"catalogued_files\":")?; out.integer(atlas.atlas().file_count() as u64)?;
        out.literal(",\"discovery_policy\":")?; out.quoted(atlas.atlas().catalog().policy_name())?;
        crate::workspace::rule_output::fields(&mut out, atlas.atlas().catalog())?;
        atlas.encode_discovery_scope(&mut out)?;
        Ok(out)
    }
    fn import_response(&mut self, atlas: &AtlasSession, snapshot: &ImportsSnapshot,
        command: &str, canceled: &mut impl FnMut() -> bool) -> Result<HostResponse, AtlasSearchError> {
        let mut out = self.import_output(atlas, command)?;
        let index = self.import_index(snapshot)?;
        wire::page(&mut out, atlas, index, snapshot, None, AtlasImportDirection::All, 0, 64, None, canceled)?;
        self.finish(atlas, out, !snapshot.complete, canceled)
    }
    fn advance_imports(&self, atlas: &AtlasSession, work: &mut ImportsWork,
        canceled: &mut impl FnMut() -> bool) -> Result<(), AtlasSearchError> {
        self.validate(atlas)?; check(canceled)?;
        let index = self.import_index(&work.snapshot)?;
        let before = work.snapshot.examined;
        if work.snapshot.examined < work.snapshot.sources.len() { self.import_one_source(atlas, index, work, canceled)?; }
        let snapshot = &mut work.snapshot;
        if snapshot.examined == snapshot.sources.len() { snapshot.stop = Some(Stop::All); }
        snapshot.complete = snapshot.stop == Some(Stop::All) && atlas.atlas().discovery_complete()
            && index.capture_scope.all_requested_catalogued() && snapshot.capture_unavailable == 0
            && snapshot.outside_scope == 0 && snapshot.uncaptured == 0 && snapshot.unsupported == 0
            && snapshot.source_limited == 0 && snapshot.diagnostics == 0 && !snapshot.truncated;
        snapshot.steps = snapshot.steps.checked_add(1).ok_or(AtlasSearchError::IdentityExhausted)?;
        snapshot.last_files = snapshot.examined - before;
        self.validate(atlas)?; check(canceled)
    }
    fn import_one_source(&self, atlas: &AtlasSession, index: &RetainedIndex, work: &mut ImportsWork,
        canceled: &mut impl FnMut() -> bool) -> Result<(), AtlasSearchError> {
        let snapshot = &mut work.snapshot;
        let file = snapshot.sources[snapshot.examined];
        let capture = index.engine.capture(file).ok_or(AtlasSearchError::StaleIndex)?;
        if capture.bytes().len() > MAX_IMPORT_SOURCE_BYTES {
            snapshot.source_limited += 1; snapshot.examined += 1; return Ok(());
        }
        let entry = atlas.atlas().catalog().entry(file).ok_or(AtlasSearchError::WrongAtlas)?;
        let path = entry.path().raw().as_bytes();
        let language = ImportLanguage::from_path(path).ok_or(AtlasSearchError::WrongAtlas)?;
        let bytes = capture.bytes().len() as u64;
        if bytes > snapshot.max_parse_bytes.saturating_sub(snapshot.parsed_bytes + snapshot.module_bytes) {
            snapshot.stop = Some(Stop::ParseBytes); return Ok(());
        }
        let qgen = QueryGeneration::new(self.manifest.owner(), snapshot.generation).map_err(|_| AtlasSearchError::IdentityExhausted)?;
        snapshot.parsed_bytes += bytes;
        let imports = match CapturedImports::build(capture.bytes(), *capture.request(), qgen,
            language, snapshot.max_links - snapshot.links.len(), &self.budget, work.parser_id,
            || canceled() || atlas.validate_active().is_err()) {
            Ok(imports) => imports,
            Err(ImportError::UnsupportedEncoding | ImportError::UnsupportedLexicalContext
                | ImportError::InvalidEvidence | ImportError::SourceLimit) => {
                snapshot.unsupported += 1; snapshot.examined += 1; return Ok(());
            }
            Err(error) => return Err(error.into()),
        };
        // The nearest catalog boundary wins even when its metadata was not
        // captured. Never reopen go.mod or fall through to an enclosing module.
        let location = if language == ImportLanguage::Go && imports.facts().iter()
            .any(|fact| fact.resolution_allowed() && fact.destination() != "C") {
            find_go_module(path, |candidate| find_file(atlas, candidate))
        } else { None };
        let module = if let Some(location) = &location {
            if let Some(metadata) = index.engine.capture(location.target).filter(|capture|
                capture.bytes().len() <= MAX_GO_MODULE_SOURCE_BYTES
                    && capture.bytes().len() as u64 <= snapshot.max_parse_bytes
                        .saturating_sub(snapshot.parsed_bytes + snapshot.module_bytes)) {
                snapshot.module_bytes += metadata.bytes().len() as u64;
                match CapturedGoModule::build(location.path(), metadata.bytes(), *metadata.request(),
                    &self.budget, work.module_parser_id, || canceled() || atlas.validate_active().is_err()) {
                    Ok(module) => Some(module),
                    Err(ImportError::UnsupportedEncoding | ImportError::UnsupportedLexicalContext
                        | ImportError::InvalidEvidence | ImportError::SourceLimit) => None,
                    Err(error) => return Err(error.into()),
                }
            } else { None }
        } else { None };
        let cargo = if imports.facts().iter().any(is_rust_dependency_import) {
            if let Some(location) = find_cargo_manifest(path, |candidate| find_file(atlas, candidate)) {
                cargo_manifest(atlas, index, snapshot, location.path(), location.target,
                    &self.budget, work.module_parser_id, canceled)?
            } else { None }
        } else { None };
        // Inheritance may consult one additional captured ancestor, never a
        // live pathname or an outer fallback after an unavailable boundary.
        // Root packages use their already-held manifest without another parse.
        let workspace = if let Some(location) = cargo.as_ref().and_then(|manifest|
            find_cargo_workspace_manifest(manifest, |candidate| find_file(atlas, candidate))) {
            cargo_manifest(atlas, index, snapshot, location.path(), location.target,
                &self.budget, work.workspace_parser_id, canceled)?
        } else { None };
        // A catalogued tsconfig remains the boundary even when its exact
        // capture is unavailable, unsupported or outside the parse budget.
        // Do not reopen metadata or borrow an enclosing project's aliases.
        let typescript_location = if imports.facts().iter()
            .any(|fact| is_typescript_config_import(path, fact)) {
            find_typescript_config(path, |candidate| find_file(atlas, candidate))
        } else { None };
        let typescript = if let Some(location) = &typescript_location {
            typescript_config(atlas, index, snapshot, location.path(), location.target,
                &self.budget, &work.typescript_parser_ids, canceled)?
        } else { None };
        // A package boundary is resolved only from retained metadata. Its
        // absence differs from a catalogued manifest whose capture is missing.
        let package_location = if imports.facts().iter().any(|fact| is_package_import(path, fact)) {
            find_package_manifest(path, |candidate| find_file(atlas, candidate))
        } else { None };
        let mut package = None;
        let mut package_loaded = false;
        snapshot.scanned += 1;
        snapshot.diagnostics = snapshot.diagnostics.checked_add(imports.diagnostics() as u64).ok_or(AtlasSearchError::IdentityExhausted)?;
        snapshot.links_seen = snapshot.links_seen.checked_add(imports.links_seen()).ok_or(AtlasSearchError::IdentityExhausted)?;
        snapshot.truncated |= imports.truncated();
        for fact in imports.facts() {
            check(canceled)?;
            let dependency = if is_rust_dependency_import(fact) {
                if let Some(location) = cargo.as_ref().and_then(|manifest| manifest.dependency_with_workspace(path, fact, workspace.as_ref())) {
                    if let Some(file) = find_file(atlas, location.path()) {
                        cargo_manifest(atlas, index, snapshot, location.path(), file,
                            &self.budget, work.dependency_parser_id, canceled)?
                    } else { None }
                } else { None }
            } else { None };
            // Honor a selected TypeScript alias or unavailable configuration.
            // Only an explicitly external result can continue to a package.
            let typescript_resolution = if typescript_location.is_some() && is_typescript_config_import(path, fact) {
                Some(resolve_typescript_import(path, fact, typescript.as_ref(),
                    |candidate| find_file(atlas, candidate)))
            } else { None };
            let use_package = is_package_import(path, fact)
                && typescript_resolution.as_ref().is_none_or(|resolved| resolved.kind == ImportResolutionKind::External);
            if use_package && !package_loaded {
                package_loaded = true;
                if let Some(location) = &package_location {
                    package = package_manifest(atlas, index, snapshot, location.path(), location.target,
                        &self.budget, work.package_parser_id, canceled)?;
                }
            }
            let package_dependency = if use_package {
                if let Some(location) = package.as_ref().and_then(|manifest| manifest.dependency(path, fact)) {
                    if let Some(file) = find_file(atlas, location.path()) {
                        package_manifest(atlas, index, snapshot, location.path(), file,
                            &self.budget, work.dependency_parser_id, canceled)?
                    } else { None }
                } else { None }
            } else { None };
            let mut lookup_canceled = false;
            let resolved = if language == ImportLanguage::Go {
                resolve_go_import(path, fact, module.as_ref(), |candidate| find_file(atlas, candidate).is_some(),
                    |prefix| {
                        let catalog = atlas.atlas().catalog();
                        let start = catalog.entries().partition_point(|entry| entry.path().raw().as_bytes() < prefix);
                        for (offset, entry) in catalog.entries()[start..].iter().enumerate() {
                            if canceled() || atlas.validate_active().is_err() { lookup_canceled = true; return None; }
                            let path = entry.path().raw().as_bytes();
                            if !path.starts_with(prefix) { break; }
                            if go_package_source(prefix, path) { return catalog.file_id(start + offset); }
                        }
                        None
                    })
            } else if is_rust_dependency_import(fact) {
                resolve_rust_dependency_import_with_workspace(path, fact, cargo.as_ref(), workspace.as_ref(),
                    dependency.as_ref(), |candidate| find_file(atlas, candidate))
            } else if use_package {
                if let Some(manifest) = package.as_ref().filter(|manifest|
                    manifest.workspace_dependency(path, fact).is_some()) {
                    package_workspace::resolve(atlas, index, snapshot, path, fact, manifest,
                        &self.budget, [work.workspace_parser_id, work.dependency_parser_id], canceled)?
                } else {
                    resolve_package_import(path, fact, package.as_ref(), package_dependency.as_ref(),
                        |candidate| find_file(atlas, candidate).is_some(), |candidate| find_file(atlas, candidate))
                }
            } else if let Some(resolved) = typescript_resolution { resolved }
            else { resolve_import(path, fact, |candidate| find_file(atlas, candidate)) };
            if lookup_canceled { return Err(AtlasSearchError::Canceled); }
            let (resolution, target_file) = match resolved.kind {
                ImportResolutionKind::Local => {
                    let target = resolved.target.ok_or(AtlasSearchError::WrongAtlas)?;
                    (target_resolution(atlas, index, target)?, Some(target))
                }
                ImportResolutionKind::Missing => (Resolution::Missing, None),
                ImportResolutionKind::Ambiguous => (Resolution::Ambiguous, None),
                ImportResolutionKind::External => (Resolution::External, None),
                ImportResolutionKind::Unresolved => (Resolution::Unresolved, None),
            };
            if fact.destination().len() > MAX_ATLAS_IMPORT_METADATA_BYTES - snapshot.metadata_bytes {
                snapshot.truncated = true; continue;
            }
            let source = proof(snapshot, index, file, canceled)?;
            let target = if resolution == Resolution::Captured {
                Some(proof(snapshot, index, target_file.ok_or(AtlasSearchError::WrongAtlas)?, canceled)?)
            } else { None };
            let destination = copy_text(fact.destination())?;
            snapshot.metadata_bytes += destination.len();
            snapshot.links.push(Link { source, source_link: fact.id(), evidence: fact.original_range(),
                specifier: fact.specifier_range(), language, kind: fact.kind(), destination, resolution,
                basis: resolved.basis, target_file, target });
        }
        snapshot.examined += 1;
        Ok(())
    }
}
/// Load only the chosen captured ancestry. Each layer has its own retained
/// parser lease and consumes the same cumulative parse quota as source files.
/// Keep only boxed config pointers in the pending stack: native path buffers
/// must not accumulate in recursive host frames on a worker's bounded stack.
#[allow(clippy::too_many_arguments)]
fn typescript_config(atlas: &AtlasSession, index: &RetainedIndex, snapshot: &mut ImportsSnapshot,
    path: &[u8], file: FileId, budget: &ResourceBudget,
    allocations: &[ResourceAllocationId; MAX_TYPESCRIPT_CONFIG_CHAIN_FILES],
    canceled: &mut impl FnMut() -> bool) -> Result<Option<CapturedTypeScriptConfig>, AtlasSearchError> {
    let mut pending: [Option<Box<CapturedTypeScriptConfig>>; MAX_TYPESCRIPT_CONFIG_CHAIN_FILES] =
        std::array::from_fn(|_| None);
    let mut ancestors = [None; MAX_TYPESCRIPT_CONFIG_CHAIN_FILES];
    let mut next: Option<TypeScriptConfigLocation<FileId>> = None;
    let mut depth = 0;
    let mut retained_bytes = 0;
    let mut config = loop {
        check(canceled)?;
        let path = next.as_ref().map_or(path, |location| location.path());
        let file = next.as_ref().map_or(file, |location| location.target);
        if depth >= MAX_TYPESCRIPT_CONFIG_CHAIN_FILES || ancestors[..depth].contains(&Some(file)) { return Ok(None); }
        let Some(metadata) = index.engine.capture(file).filter(|capture|
            capture.bytes().len() <= MAX_TYPESCRIPT_CONFIG_SOURCE_BYTES
                && capture.bytes().len() <= MAX_TYPESCRIPT_CONFIG_CHAIN_BYTES.saturating_sub(retained_bytes)
                && capture.bytes().len() as u64 <= snapshot.max_parse_bytes
                    .saturating_sub(snapshot.parsed_bytes + snapshot.module_bytes)) else { return Ok(None); };
        snapshot.module_bytes += metadata.bytes().len() as u64;
        let config = match CapturedTypeScriptConfig::build(path, metadata.bytes(), *metadata.request(),
            budget, allocations[depth], || canceled() || atlas.validate_active().is_err()) {
            Ok(config) => config,
            Err(ImportError::UnsupportedEncoding | ImportError::UnsupportedLexicalContext
                | ImportError::InvalidEvidence | ImportError::SourceLimit) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        if config.extends().is_none() { break config; }
        next = config.find_base(|candidate| find_file(atlas, candidate));
        if next.is_none() { return Ok(None); }
        retained_bytes += config.source_len();
        ancestors[depth] = Some(file);
        pending[depth] = Some(Box::new(config));
        depth += 1;
    };
    while depth != 0 {
        depth -= 1;
        let child = pending[depth].take().ok_or(AtlasSearchError::WrongAtlas)?;
        config = match child.with_base(config, || canceled() || atlas.validate_active().is_err()) {
            Ok(config) => config,
            Err(ImportError::InvalidEvidence | ImportError::SourceLimit) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
    }
    Ok(Some(config))
}

#[allow(clippy::too_many_arguments)]
fn cargo_manifest(atlas: &AtlasSession, index: &RetainedIndex, snapshot: &mut ImportsSnapshot,
    path: &[u8], file: FileId, budget: &ResourceBudget, allocation: ResourceAllocationId,
    canceled: &mut impl FnMut() -> bool) -> Result<Option<CapturedCargoManifest>, AtlasSearchError> {
    check(canceled)?;
    let Some(metadata) = index.engine.capture(file).filter(|capture|
        capture.bytes().len() <= MAX_CARGO_MANIFEST_SOURCE_BYTES
            && capture.bytes().len() as u64 <= snapshot.max_parse_bytes
                .saturating_sub(snapshot.parsed_bytes + snapshot.module_bytes)) else { return Ok(None); };
    snapshot.module_bytes += metadata.bytes().len() as u64;
    match CapturedCargoManifest::build(path, metadata.bytes(), *metadata.request(), budget, allocation,
        || canceled() || atlas.validate_active().is_err()) {
        Ok(manifest) => Ok(Some(manifest)),
        Err(ImportError::UnsupportedEncoding | ImportError::UnsupportedLexicalContext
            | ImportError::InvalidEvidence | ImportError::SourceLimit) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Package metadata consumes the existing parse quota and a separate managed
/// parser lease while an inherited TypeScript configuration remains retained.
#[allow(clippy::too_many_arguments)]
fn package_manifest(atlas: &AtlasSession, index: &RetainedIndex, snapshot: &mut ImportsSnapshot,
    path: &[u8], file: FileId, budget: &ResourceBudget, allocation: ResourceAllocationId,
    canceled: &mut impl FnMut() -> bool) -> Result<Option<CapturedPackageManifest>, AtlasSearchError> {
    check(canceled)?;
    let Some(metadata) = index.engine.capture(file).filter(|capture|
        capture.bytes().len() <= MAX_PACKAGE_MANIFEST_SOURCE_BYTES
            && capture.bytes().len() as u64 <= snapshot.max_parse_bytes
                .saturating_sub(snapshot.parsed_bytes + snapshot.module_bytes)) else { return Ok(None); };
    snapshot.module_bytes += metadata.bytes().len() as u64;
    match CapturedPackageManifest::build(path, metadata.bytes(), *metadata.request(), budget, allocation,
        || canceled() || atlas.validate_active().is_err()) {
        Ok(manifest) => Ok(Some(manifest)),
        Err(ImportError::UnsupportedEncoding | ImportError::UnsupportedLexicalContext
            | ImportError::InvalidEvidence | ImportError::SourceLimit) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn proof(snapshot: &mut ImportsSnapshot, index: &RetainedIndex, file: FileId,
    canceled: &mut impl FnMut() -> bool) -> Result<SourceProof, AtlasSearchError> {
    let position = match snapshot.proofs.binary_search_by_key(&file, |proof| proof.file) {
        Ok(position) => return Ok(snapshot.proofs[position]), Err(position) => position,
    };
    if snapshot.proofs.len() == snapshot.proofs.capacity() { return Err(AtlasSearchError::WrongAtlas); }
    let source = index.engine.capture(file).ok_or(AtlasSearchError::StaleIndex)?;
    let witness = CaptureWitness::new(source.bytes(), canceled)?;
    let proof = SourceProof { file, revision: source.request().revision(), digest: witness.digest(), bytes: witness.byte_length() };
    snapshot.hashed_bytes = snapshot.hashed_bytes.checked_add(proof.bytes)
        .filter(|&bytes| bytes <= index.engine.source_bytes()).ok_or(AtlasSearchError::WrongAtlas)?;
    snapshot.proofs.insert(position, proof);
    Ok(proof)
}
fn find_file(atlas: &AtlasSession, path: &[u8]) -> Option<FileId> {
    let catalog = atlas.atlas().catalog();
    let ordinal = catalog.entries().binary_search_by(|entry| entry.path().raw().as_bytes().cmp(path)).ok()?;
    catalog.file_id(ordinal)
}
fn target_resolution(atlas: &AtlasSession, index: &RetainedIndex, file: FileId) -> Result<Resolution, AtlasSearchError> {
    Ok(if index.engine.capture(file).is_some() { Resolution::Captured }
        else if index.engine.unavailable_files().binary_search(&file).is_ok() { Resolution::Unavailable }
        else {
            let path = atlas.atlas().catalog().entry(file).ok_or(AtlasSearchError::WrongAtlas)?.path().raw().as_bytes();
            if index.capture_scope.scope.includes_path(path) { Resolution::Uncaptured } else { Resolution::OutsideScope }
        })
}
