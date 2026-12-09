#![forbid(unsafe_code)]

//! Lexical imports and reverse importers in one closed saved manifest.
//! The shared capture extractor and finite catalog resolver own language rules.
//! This adapter verifies one archived source at a time and retains only bounded
//! occurrence metadata. No member pathname grants access to a live source.
//! Accepted projections survive failed/canceled replacements independently of
//! Markdown relationships, text queries, structure searches and posting indexes.

#[path = "imports_path.rs"]
mod path;

#[path = "imports_workspace.rs"]
mod package_workspace;

use std::mem::size_of;
use fcb::ByteRange;
use fcb::search::imports::graph::{ImportGraphError, ImportGraphFilter, ImportGraphMode, IMPORT_GRAPH_MAX_BYTES};
use fcb::search::{CaptureRequest, imports::{CapturedCargoManifest, CapturedGoModule, CapturedPackageManifest, CapturedTypeScriptConfig, TypeScriptConfigLocation, CapturedImports, ImportError, ImportKind,
    ImportLanguage, ImportResolutionKind, find_cargo_manifest, find_cargo_workspace_manifest, find_go_module, go_package_source, is_rust_dependency_import,
    find_typescript_config, is_typescript_config_import, resolve_typescript_import,
    find_package_manifest, is_package_import, resolve_package_import, MAX_PACKAGE_MANIFEST_SOURCE_BYTES,
    resolve_go_import, resolve_import, resolve_rust_dependency_import_with_workspace,
    IMPORT_EXTRACTOR, IMPORT_POLICY, MAX_CARGO_MANIFEST_SOURCE_BYTES, MAX_GO_MODULE_SOURCE_BYTES,
    MAX_TYPESCRIPT_CONFIG_SOURCE_BYTES, MAX_TYPESCRIPT_CONFIG_CHAIN_FILES, MAX_TYPESCRIPT_CONFIG_CHAIN_BYTES,
    MAX_IMPORT_ITEMS, MAX_IMPORT_SOURCE_BYTES}};
use super::{ArenaOwnerId, AppError, ByteLength, FileId, HostResponse, Output, OutputError,
    PagedCapture, PagedMemberData, PagedSearchError, QueryGeneration, RawPath,
    ReaderSession, ReaderSessionError, ResourceLease, SavedRepositoryError,
    SavedRepositorySession, Sha256Digest, SourceRevision, MAX_SAVED_PAGE, check, copy_text, optional};

pub const MAX_SAVED_IMPORTS: usize = MAX_IMPORT_ITEMS;
pub const MAX_SAVED_IMPORT_SOURCE_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SavedImportDirection { All, Outgoing, Incoming, Dependencies, Dependents, Cycle }
impl SavedImportDirection {
    pub const fn name(self) -> &'static str {
        match self { Self::All => "all", Self::Outgoing => "outgoing", Self::Incoming => "incoming",
            Self::Dependencies => "dependencies", Self::Dependents => "dependents", Self::Cycle => "cycle" }
    }
    const fn graph_mode(self) -> Option<ImportGraphMode> {
        match self {
            Self::Dependencies => Some(ImportGraphMode::Dependencies),
            Self::Dependents => Some(ImportGraphMode::Dependents), Self::Cycle => Some(ImportGraphMode::Cycle),
            Self::All | Self::Outgoing | Self::Incoming => None,
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SavedImportSide { Evidence, Target }
impl SavedImportSide {
    pub const fn name(self) -> &'static str { match self { Self::Evidence => "evidence", Self::Target => "target" } }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SavedImportError {
    Saved(SavedRepositoryError), Import(ImportError), Graph(ImportGraphError), InvalidLimits, MissingImports,
    StaleGeneration, MissingImport, UnresolvedTarget, TargetUnavailable, OwnerMismatch,
}
impl std::fmt::Display for SavedImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Saved(error) => write!(f, "{error}"), Self::Import(error) => write!(f, "{error}"),
            Self::Graph(error) => write!(f, "{error}"),
            Self::InvalidLimits => f.write_str("SAVED_IMPORT_INVALID_LIMITS"),
            Self::MissingImports => f.write_str("SAVED_IMPORT_NOT_PREPARED"),
            Self::StaleGeneration => f.write_str("SAVED_IMPORT_STALE_GENERATION"),
            Self::MissingImport => f.write_str("SAVED_IMPORT_NOT_FOUND"),
            Self::UnresolvedTarget => f.write_str("SAVED_IMPORT_TARGET_UNRESOLVED"),
            Self::TargetUnavailable => f.write_str("SAVED_IMPORT_TARGET_UNAVAILABLE"),
            Self::OwnerMismatch => f.write_str("SAVED_IMPORT_OWNER_MISMATCH"),
        }
    }
}
impl std::error::Error for SavedImportError {}
impl From<SavedRepositoryError> for SavedImportError { fn from(error: SavedRepositoryError) -> Self { Self::Saved(error) } }
impl From<ImportError> for SavedImportError { fn from(error: ImportError) -> Self { Self::Import(error) } }
impl From<ImportGraphError> for SavedImportError { fn from(error: ImportGraphError) -> Self { Self::Graph(error) } }
impl From<OutputError> for SavedImportError { fn from(error: OutputError) -> Self { Self::Saved(error.into()) } }
impl From<AppError> for SavedImportError { fn from(error: AppError) -> Self { Self::Saved(error.into()) } }
impl From<PagedSearchError> for SavedImportError { fn from(error: PagedSearchError) -> Self { Self::Saved(error.into()) } }
impl From<ReaderSessionError> for SavedImportError { fn from(error: ReaderSessionError) -> Self { Self::Saved(error.into()) } }
impl SavedImportError {
    pub fn is_canceled(self) -> bool {
        match self { Self::Saved(error) => error.is_canceled(),
            Self::Import(ImportError::Canceled) | Self::Graph(ImportGraphError::Canceled) => true, _ => false }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Resolution { Captured, Unavailable, Missing, Ambiguous, External, Unresolved }
impl Resolution {
    fn name(self) -> &'static str {
        match self {
            Self::Captured => "captured", Self::Unavailable => "unavailable", Self::Missing => "missing",
            Self::Ambiguous => "ambiguous", Self::External => "external", Self::Unresolved => "unresolved",
        }
    }
}
#[derive(Clone, Copy)]
struct SourceProof { member: usize, file: FileId, revision: SourceRevision, digest: Sha256Digest, bytes: u64 }
/// A selected endpoint from one accepted projection, never a supplied path.
/// Both independent readers and Desk imports reverify this same proof.
#[derive(Clone, Copy)]
pub(super) struct ImportTarget { source: SourceProof, pub selection: Option<ByteRange> }
impl ImportTarget { pub fn member(self) -> usize { self.source.member } }
struct Link {
    source: SourceProof, source_link: u64, evidence: ByteRange, specifier: ByteRange,
    language: ImportLanguage, kind: ImportKind, destination: String, resolution: Resolution,
    basis: &'static str, target_member: Option<usize>, target: Option<SourceProof>, _text_lease: ResourceLease,
}
impl Link {
    fn matches(&self, member: Option<usize>, direction: SavedImportDirection, graph: Option<&ImportGraphFilter>) -> bool {
        if let Some(graph) = graph {
            return self.resolution == Resolution::Captured
                && self.target.is_some_and(|target| graph.includes(self.source.file.get(), target.file.get()));
        }
        match (member, direction) {
            (None, SavedImportDirection::All) => true,
            (Some(id), SavedImportDirection::All) => self.source.member == id || self.target_member == Some(id),
            (Some(id), SavedImportDirection::Outgoing) => self.source.member == id,
            (Some(id), SavedImportDirection::Incoming) => self.target_member == Some(id),
            _ => false,
        }
    }
}
struct SavedImportGraph { filter: ImportGraphFilter, omitted: usize, _lease: ResourceLease }
pub(super) struct AcceptedImports {
    generation: u64, owner: ArenaOwnerId, archive: Sha256Digest, links: Vec<Link>,
    max_links: usize, max_source_bytes: u64, sources: u64, scanned: u64, unavailable: u64,
    unsupported: u64, source_limited: u64, diagnostic_sources: u64, diagnostics: u64,
    links_seen: u64, truncated: bool, source_bytes: u64, read_calls: u64,
    peak_source_bytes: u64, complete: bool, _lease: ResourceLease,
}

impl SavedRepositorySession {
    pub fn import_generation(&self) -> Option<u64> { self.imports.as_ref().map(|index| index.generation) }
    pub const fn last_import_attempt(&self) -> u64 { self.last_import_attempt }

    /// Worker operation over the exact opened archive. Each eligible source is
    /// independently verified before extraction. An output cap does not stop
    /// occurrence counting in other admitted members. Zero source quota permits
    /// empty members; unavailable/unsupported/oversized members remain explicit.
    pub fn prepare_imports(&mut self, generation: u64, max_links: usize, max_source_bytes: u64,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, SavedImportError> {
        import_attempt(&mut self.last_import_attempt, generation)?;
        check(&mut canceled)?;
        if !(1..=MAX_SAVED_IMPORTS).contains(&max_links) || max_source_bytes > MAX_SAVED_IMPORT_SOURCE_BYTES {
            return Err(SavedImportError::InvalidLimits);
        }
        let owner = self.owner();
        let qgen = QueryGeneration::new(owner, generation).map_err(|_| SavedImportError::StaleGeneration)?;
        let [index_id] = self.allocations()?;
        let charge = max_links.checked_mul(size_of::<Link>())
            .and_then(|n| n.checked_add(size_of::<AcceptedImports>() + 4096)).ok_or(AppError::Admission)?;
        let lease = self.budget.try_reserve_managed(owner, index_id, ByteLength::new(charge as u64))
            .map_err(|_| AppError::Admission)?;
        let mut links = Vec::new();
        links.try_reserve_exact(max_links).map_err(|_| AppError::Admission)?;
        if links.capacity() > max_links { return Err(AppError::Admission.into()); }
        let mut candidate = AcceptedImports { generation, owner, archive: self.archive_digest(), links,
            max_links, max_source_bytes, sources: 0, scanned: 0, unavailable: 0, unsupported: 0,
            source_limited: 0, diagnostic_sources: 0, diagnostics: 0, links_seen: 0, truncated: false,
            source_bytes: 0, read_calls: 0, peak_source_bytes: 0, complete: false, _lease: lease };
        let before = self.archive.load_stats();
        let mut admitted_bytes = 0u64;
        for ordinal in 0..self.archive.directory().len() {
            check(&mut canceled)?;
            let member = self.archive.directory().member(ordinal).ok_or(SavedImportError::MissingImport)?;
            let Some(language) = ImportLanguage::from_path(member.path) else { continue; };
            candidate.sources += 1;
            let (length, digest) = match member.data {
                PagedMemberData::Captured { byte_length, digest, .. } => (byte_length, digest),
                PagedMemberData::Unavailable(_) => { candidate.unavailable += 1; continue; }
            };
            if length > MAX_IMPORT_SOURCE_BYTES || length as u64 > max_source_bytes.saturating_sub(admitted_bytes) {
                candidate.source_limited += 1;
                continue;
            }
            let source = source_proof(owner, ordinal, digest, length as u64)?;
            let [load_id, pin_id, parser_id] = self.allocations()?;
            admitted_bytes += length as u64;
            let capture = PagedCapture::load(&mut self.archive, ordinal, source.file, source.revision,
                &self.budget, [load_id, pin_id], &mut canceled)?;
            candidate.peak_source_bytes = candidate.peak_source_bytes.max(capture.bytes().len() as u64);
            let request = CaptureRequest::new(source.file, source.revision).map_err(|_| AppError::InvalidRange)?;
            let imports = match CapturedImports::build(capture.bytes(), request, qgen, language,
                max_links - candidate.links.len(), &self.budget, parser_id, &mut canceled) {
                Ok(imports) => imports,
                Err(ImportError::UnsupportedEncoding | ImportError::UnsupportedLexicalContext
                    | ImportError::InvalidEvidence | ImportError::SourceLimit) => {
                    candidate.unsupported += 1;
                    continue;
                }
                Err(error) => return Err(error.into()),
            };
            // Read only the nearest archived module, through the same verified
            // member loader as source. Both total I/O and simultaneous source
            // payloads remain inside the existing import limits.
            let location = if language == ImportLanguage::Go && imports.facts().iter()
                .any(|fact| fact.resolution_allowed() && fact.destination() != "C") {
                let path = self.archive.directory().member(ordinal).ok_or(SavedImportError::MissingImport)?.path;
                find_go_module(path, |candidate| self.archive.directory().find_path(candidate))
            } else { None };
            let module_capture = if let Some(location) = &location {
                let member = self.archive.directory().member(location.target).ok_or(SavedImportError::MissingImport)?;
                if let PagedMemberData::Captured { byte_length, digest, .. } = member.data {
                    if byte_length <= MAX_GO_MODULE_SOURCE_BYTES
                        && byte_length <= MAX_IMPORT_SOURCE_BYTES - length
                        && byte_length as u64 <= max_source_bytes.saturating_sub(admitted_bytes) {
                        let proof = source_proof(owner, location.target, digest, byte_length as u64)?;
                        let ids = self.allocations()?;
                        admitted_bytes += byte_length as u64;
                        let metadata = PagedCapture::load(&mut self.archive, location.target, proof.file, proof.revision,
                            &self.budget, ids, &mut canceled)?;
                        candidate.peak_source_bytes = candidate.peak_source_bytes.max((length + byte_length) as u64);
                        Some((metadata, CaptureRequest::new(proof.file, proof.revision).map_err(|_| AppError::InvalidRange)?))
                    } else { None }
                } else { None }
            } else { None };
            let module = if let (Some(location), Some((metadata, request))) = (&location, &module_capture) {
                let [module_parser_id] = self.allocations()?;
                match CapturedGoModule::build(location.path(), metadata.bytes(), *request,
                    &self.budget, module_parser_id, &mut canceled) {
                    Ok(module) => Some(module),
                    Err(ImportError::UnsupportedEncoding | ImportError::UnsupportedLexicalContext
                        | ImportError::InvalidEvidence | ImportError::SourceLimit) => None,
                    Err(error) => return Err(error.into()),
                }
            } else { None };
            let cargo_location = if imports.facts().iter().any(is_rust_dependency_import) {
                let path = self.archive.directory().member(ordinal).ok_or(SavedImportError::MissingImport)?.path;
                find_cargo_manifest(path, |candidate| self.archive.directory().find_path(candidate))
            } else { None };
            let cargo = if let Some(location) = &cargo_location {
                self.cargo_import_manifest(location.path(), location.target, length,
                    &mut admitted_bytes, &mut candidate, &mut canceled)?
            } else { None };
            let workspace_location = cargo.as_ref().and_then(|manifest|
                find_cargo_workspace_manifest(manifest, |candidate| self.archive.directory().find_path(candidate)));
            let workspace = if let Some(location) = &workspace_location {
                let retained_bytes = length + cargo.as_ref().map_or(0, CapturedCargoManifest::source_len);
                self.cargo_import_manifest(location.path(), location.target, retained_bytes,
                    &mut admitted_bytes, &mut candidate, &mut canceled)?
            } else { None };
            // TypeScript configuration is supplied only by the nearest
            // retained archive member. Missing bytes never authorize live
            // tsconfig reads or fallback into an enclosing project's aliases.
            let typescript_location = {
                let path = self.archive.directory().member(ordinal).ok_or(SavedImportError::MissingImport)?.path;
                if imports.facts().iter().any(|fact| is_typescript_config_import(path, fact)) {
                    find_typescript_config(path, |candidate| self.archive.directory().find_path(candidate))
                } else { None }
            };
            let typescript = if let Some(location) = &typescript_location {
                self.typescript_import_config(location.path(), location.target, length,
                    &mut admitted_bytes, &mut candidate, &mut canceled)?
            } else { None };
            let typescript_bytes = typescript.as_ref().map_or(0, CapturedTypeScriptConfig::chain_source_bytes);
            let package_location = {
                let path = self.archive.directory().member(ordinal).ok_or(SavedImportError::MissingImport)?.path;
                if imports.facts().iter().any(|fact| is_package_import(path, fact)) {
                    find_package_manifest(path, |candidate| self.archive.directory().find_path(candidate))
                } else { None }
            };
            // Load only when no TypeScript alias has claimed the statement.
            // A missing or invalid nearest manifest never permits live reads.
            let mut package = None;
            let mut package_loaded = false;
            candidate.scanned += 1;
            if imports.diagnostics() > 0 { candidate.diagnostic_sources += 1; }
            candidate.diagnostics = candidate.diagnostics.checked_add(imports.diagnostics() as u64)
                .ok_or(SavedRepositoryError::IdentityExhausted)?;
            candidate.links_seen = candidate.links_seen.checked_add(imports.links_seen())
                .ok_or(SavedRepositoryError::IdentityExhausted)?;
            candidate.truncated |= imports.truncated();
            for fact in imports.facts() {
                check(&mut canceled)?;
                let dependency_location = if is_rust_dependency_import(fact) {
                    let path = self.archive.directory().member(ordinal).ok_or(SavedImportError::MissingImport)?.path;
                    cargo.as_ref().and_then(|manifest| manifest.dependency_with_workspace(path, fact, workspace.as_ref()))
                } else { None };
                let dependency = if let Some(location) = &dependency_location {
                    if let Some(member) = self.archive.directory().find_path(location.path()) {
                        let retained_bytes = length + cargo.as_ref().map_or(0, CapturedCargoManifest::source_len)
                            + workspace.as_ref().map_or(0, CapturedCargoManifest::source_len);
                        self.cargo_import_manifest(location.path(), member, retained_bytes,
                            &mut admitted_bytes, &mut candidate, &mut canceled)?
                    } else { None }
                } else { None };
                let typescript_resolution = {
                    let path = self.archive.directory().member(ordinal).ok_or(SavedImportError::MissingImport)?.path;
                    if typescript_location.is_some() && is_typescript_config_import(path, fact) {
                        Some(resolve_typescript_import(path, fact, typescript.as_ref(),
                            |candidate| self.archive.directory().find_path(candidate)))
                    } else { None }
                };
                let use_package = {
                    let path = self.archive.directory().member(ordinal).ok_or(SavedImportError::MissingImport)?.path;
                    is_package_import(path, fact)
                        && typescript_resolution.as_ref().is_none_or(|resolved| resolved.kind == ImportResolutionKind::External)
                };
                if use_package && !package_loaded {
                    package_loaded = true;
                    if let Some(location) = &package_location {
                        package = self.package_import_manifest(location.path(), location.target, length + typescript_bytes,
                            &mut admitted_bytes, &mut candidate, &mut canceled)?;
                    }
                }
                let package_dependency_location = if use_package {
                    let path = self.archive.directory().member(ordinal).ok_or(SavedImportError::MissingImport)?.path;
                    package.as_ref().and_then(|manifest| manifest.dependency(path, fact))
                } else { None };
                let package_dependency = if let Some(location) = &package_dependency_location {
                    if let Some(member) = self.archive.directory().find_path(location.path()) {
                        let retained_bytes = length + typescript_bytes + package.as_ref().map_or(0, CapturedPackageManifest::source_len);
                        self.package_import_manifest(location.path(), member, retained_bytes,
                            &mut admitted_bytes, &mut candidate, &mut canceled)?
                    } else { None }
                } else { None };
                let [text_id] = self.allocations()?;
                let text_charge = fact.destination().len().checked_add(128).ok_or(AppError::Admission)?;
                let text_lease = self.budget.try_reserve_managed(owner, text_id, ByteLength::new(text_charge as u64))
                    .map_err(|_| AppError::Admission)?;
                let path = self.archive.directory().member(ordinal).ok_or(SavedImportError::MissingImport)?.path;
                let mut lookup_canceled = false;
                let resolved = if language == ImportLanguage::Go {
                    resolve_go_import(path, fact, module.as_ref(),
                        |candidate| self.archive.directory().find_path(candidate).is_some(), |prefix| {
                            let directory = self.archive.directory();
                            let (mut start, mut end) = (0, directory.len());
                            while start < end {
                                let mid = start + (end - start) / 2;
                                if directory.member(mid)?.path < prefix { start = mid + 1; } else { end = mid; }
                            }
                            for ordinal in start..directory.len() {
                                if canceled() { lookup_canceled = true; return None; }
                                let member = directory.member(ordinal)?;
                                if !member.path.starts_with(prefix) { break; }
                                if go_package_source(prefix, member.path) { return Some(ordinal); }
                            }
                            None
                        })
                } else if is_rust_dependency_import(fact) {
                    resolve_rust_dependency_import_with_workspace(path, fact, cargo.as_ref(), workspace.as_ref(),
                        dependency.as_ref(), |candidate| self.archive.directory().find_path(candidate))
                } else if use_package {
                    if let Some(manifest) = package.as_ref().filter(|manifest|
                        manifest.workspace_dependency(path, fact).is_some()) {
                        self.resolve_workspace_package(ordinal, fact, manifest, length + typescript_bytes,
                            &mut admitted_bytes, &mut candidate, &mut canceled)?
                    } else {
                        resolve_package_import(path, fact, package.as_ref(), package_dependency.as_ref(),
                            |candidate| self.archive.directory().find_path(candidate).is_some(),
                            |candidate| self.archive.directory().find_path(candidate))
                    }
                } else if let Some(resolved) = typescript_resolution { resolved }
                else { resolve_import(path, fact, |candidate| self.archive.directory().find_path(candidate)) };
                if lookup_canceled { return Err(ImportError::Canceled.into()); }
                let (resolution, target_member, target) = match resolved.kind {
                    ImportResolutionKind::Local => {
                        let ordinal = resolved.target.ok_or(SavedImportError::UnresolvedTarget)?;
                        let member = self.archive.directory().member(ordinal).ok_or(SavedImportError::MissingImport)?;
                        match member.data {
                            PagedMemberData::Captured { byte_length, digest, .. } =>
                                (Resolution::Captured, Some(ordinal), Some(source_proof(owner, ordinal, digest, byte_length as u64)?)),
                            PagedMemberData::Unavailable(_) => (Resolution::Unavailable, Some(ordinal), None),
                        }
                    }
                    ImportResolutionKind::Missing => (Resolution::Missing, None, None),
                    ImportResolutionKind::Ambiguous => (Resolution::Ambiguous, None, None),
                    ImportResolutionKind::External => (Resolution::External, None, None),
                    ImportResolutionKind::Unresolved => (Resolution::Unresolved, None, None),
                };
                candidate.links.push(Link { source, source_link: fact.id(), evidence: fact.original_range(),
                    specifier: fact.specifier_range(), language, kind: fact.kind(), destination: copy_text(fact.destination())?,
                    resolution, basis: resolved.basis, target_member, target, _text_lease: text_lease });
            }
        }
        let after = self.archive.load_stats();
        candidate.source_bytes = after.bytes_read - before.bytes_read;
        candidate.read_calls = after.read_calls - before.read_calls;
        candidate.complete = self.archive.directory().discovery_complete()
            && candidate.scanned == candidate.sources && candidate.diagnostics == 0 && !candidate.truncated;
        let mut out = self.output("imports-prepare")?;
        self.encode_import_page(&mut out, &candidate, None, SavedImportDirection::All, 0, 64, None, &mut canceled)?;
        let response = self.finish(out, !candidate.complete, &mut canceled)?;
        self.imports = Some(candidate);
        Ok(response)
    }

    /// Verify only captured Cargo metadata. The parsed manifest owns its bounded
    /// bytes, so its temporary archive pages can be released before loading a
    /// dependency manifest; importer, workspace and target metadata retain their
    /// own leases and count against the same simultaneous source-byte limit.
    fn cargo_import_manifest(&mut self, path: &[u8], ordinal: usize, retained_source_bytes: usize,
        admitted_bytes: &mut u64, index: &mut AcceptedImports, canceled: &mut impl FnMut() -> bool)
        -> Result<Option<CapturedCargoManifest>, SavedImportError> {
        check(canceled)?;
        let member = self.archive.directory().member(ordinal).ok_or(SavedImportError::MissingImport)?;
        if member.path != path { return Err(SavedImportError::MissingImport); }
        let PagedMemberData::Captured { byte_length, digest, .. } = member.data else { return Ok(None); };
        if byte_length > MAX_CARGO_MANIFEST_SOURCE_BYTES
            || byte_length > MAX_IMPORT_SOURCE_BYTES.saturating_sub(retained_source_bytes)
            || byte_length as u64 > index.max_source_bytes.saturating_sub(*admitted_bytes) {
            return Ok(None);
        }
        let proof = source_proof(self.owner(), ordinal, digest, byte_length as u64)?;
        let [load_id, pin_id, parser_id] = self.allocations()?;
        *admitted_bytes += byte_length as u64;
        let metadata = PagedCapture::load(&mut self.archive, ordinal, proof.file, proof.revision,
            &self.budget, [load_id, pin_id], &mut *canceled)?;
        index.peak_source_bytes = index.peak_source_bytes.max((retained_source_bytes + byte_length) as u64);
        let request = CaptureRequest::new(proof.file, proof.revision).map_err(|_| AppError::InvalidRange)?;
        match CapturedCargoManifest::build(path, metadata.bytes(), request, &self.budget, parser_id, &mut *canceled) {
            Ok(manifest) => Ok(Some(manifest)),
            Err(ImportError::UnsupportedEncoding | ImportError::UnsupportedLexicalContext
                | ImportError::InvalidEvidence | ImportError::SourceLimit) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// Importer and dependency package metadata use verified archive members
    /// under the same I/O quota. Count an inherited TypeScript configuration and
    /// both package captures against the simultaneous source payload allowance.
    fn package_import_manifest(&mut self, path: &[u8], ordinal: usize, retained_source_bytes: usize,
        admitted_bytes: &mut u64, index: &mut AcceptedImports, canceled: &mut impl FnMut() -> bool)
        -> Result<Option<CapturedPackageManifest>, SavedImportError> {
        check(canceled)?;
        let member = self.archive.directory().member(ordinal).ok_or(SavedImportError::MissingImport)?;
        if member.path != path { return Err(SavedImportError::MissingImport); }
        let PagedMemberData::Captured { byte_length, digest, .. } = member.data else { return Ok(None); };
        if byte_length > MAX_PACKAGE_MANIFEST_SOURCE_BYTES
            || byte_length > MAX_IMPORT_SOURCE_BYTES.saturating_sub(retained_source_bytes)
            || byte_length as u64 > index.max_source_bytes.saturating_sub(*admitted_bytes) {
            return Ok(None);
        }
        let proof = source_proof(self.owner(), ordinal, digest, byte_length as u64)?;
        let [load_id, pin_id, parser_id] = self.allocations()?;
        *admitted_bytes += byte_length as u64;
        let metadata = PagedCapture::load(&mut self.archive, ordinal, proof.file, proof.revision,
            &self.budget, [load_id, pin_id], &mut *canceled)?;
        index.peak_source_bytes = index.peak_source_bytes.max((retained_source_bytes + byte_length) as u64);
        let request = CaptureRequest::new(proof.file, proof.revision).map_err(|_| AppError::InvalidRange)?;
        match CapturedPackageManifest::build(path, metadata.bytes(), request, &self.budget, parser_id, &mut *canceled) {
            Ok(manifest) => Ok(Some(manifest)),
            Err(ImportError::UnsupportedEncoding | ImportError::UnsupportedLexicalContext
                | ImportError::InvalidEvidence | ImportError::SourceLimit) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// Metadata is verified under the same cumulative I/O and simultaneous
    /// source-byte limits as imports. The parsed config owns its bounded data;
    /// archive page leases need not survive per-fact candidate resolution.
    fn typescript_import_config(&mut self, path: &[u8], ordinal: usize, retained_source_bytes: usize,
        admitted_bytes: &mut u64, index: &mut AcceptedImports, canceled: &mut impl FnMut() -> bool)
        -> Result<Option<CapturedTypeScriptConfig>, SavedImportError> {
        // The config leases account for their boxed storage. This fixed array
        // holds only pointers, keeping large native path buffers off recursive
        // worker frames even at the maximum admitted inheritance depth.
        let mut pending: [Option<Box<CapturedTypeScriptConfig>>; MAX_TYPESCRIPT_CONFIG_CHAIN_FILES] =
            std::array::from_fn(|_| None);
        let mut ancestors = [None; MAX_TYPESCRIPT_CONFIG_CHAIN_FILES];
        let mut next: Option<TypeScriptConfigLocation<usize>> = None;
        let mut depth = 0;
        let mut chain_bytes = 0;
        let mut config = loop {
            check(canceled)?;
            let path = next.as_ref().map_or(path, |location| location.path());
            let ordinal = next.as_ref().map_or(ordinal, |location| location.target);
            if depth >= MAX_TYPESCRIPT_CONFIG_CHAIN_FILES || ancestors[..depth].contains(&Some(ordinal)) { return Ok(None); }
            let member = self.archive.directory().member(ordinal).ok_or(SavedImportError::MissingImport)?;
            if member.path != path { return Err(SavedImportError::MissingImport); }
            let PagedMemberData::Captured { byte_length, digest, .. } = member.data else { return Ok(None); };
            if byte_length > MAX_TYPESCRIPT_CONFIG_SOURCE_BYTES
                || byte_length > MAX_TYPESCRIPT_CONFIG_CHAIN_BYTES.saturating_sub(chain_bytes)
                || byte_length > MAX_IMPORT_SOURCE_BYTES.saturating_sub(retained_source_bytes + chain_bytes)
                || byte_length as u64 > index.max_source_bytes.saturating_sub(*admitted_bytes) {
                return Ok(None);
            }
            let proof = source_proof(self.owner(), ordinal, digest, byte_length as u64)?;
            let [load_id, pin_id, parser_id] = self.allocations()?;
            *admitted_bytes += byte_length as u64;
            let metadata = PagedCapture::load(&mut self.archive, ordinal, proof.file, proof.revision,
                &self.budget, [load_id, pin_id], &mut *canceled)?;
            index.peak_source_bytes = index.peak_source_bytes.max((retained_source_bytes + chain_bytes + byte_length) as u64);
            let request = CaptureRequest::new(proof.file, proof.revision).map_err(|_| AppError::InvalidRange)?;
            let config = match CapturedTypeScriptConfig::build(path, metadata.bytes(), request, &self.budget, parser_id, &mut *canceled) {
                Ok(config) => config,
                Err(ImportError::UnsupportedEncoding | ImportError::UnsupportedLexicalContext
                    | ImportError::InvalidEvidence | ImportError::SourceLimit) => return Ok(None),
                Err(error) => return Err(error.into()),
            };
            // Parsed source owns its bytes; release archive page pins before
            // the next member load, retaining all config allocation leases.
            drop(metadata);
            if config.extends().is_none() { break config; }
            next = config.find_base(|candidate| self.archive.directory().find_path(candidate));
            if next.is_none() { return Ok(None); }
            chain_bytes += byte_length;
            ancestors[depth] = Some(ordinal);
            pending[depth] = Some(Box::new(config));
            depth += 1;
        };
        while depth != 0 {
            depth -= 1;
            let child = pending[depth].take().ok_or(SavedImportError::MissingImport)?;
            config = match child.with_base(config, &mut *canceled) {
                Ok(config) => config,
                Err(ImportError::InvalidEvidence | ImportError::SourceLimit) => return Ok(None),
                Err(error) => return Err(error.into()),
            };
        }
        Ok(Some(config))
    }

    /// Metadata-only filtering and pagination. Occurrence IDs do not change
    /// under direct and transitive filters, and no archived source is loaded again.
    pub fn import_page(&mut self, generation: u64, member: Option<usize>, direction: SavedImportDirection,
        start: usize, limit: usize, mut canceled: impl FnMut() -> bool) -> Result<HostResponse, SavedImportError> {
        check(&mut canceled)?;
        self.accepted_imports(generation)?;
        if member.is_some_and(|id| id >= self.archive.directory().len())
            || (member.is_none() && direction != SavedImportDirection::All)
            || !(1..=MAX_SAVED_PAGE).contains(&limit) { return Err(SavedImportError::InvalidLimits); }
        let graph = self.import_graph(generation, member, direction, &mut canceled)?;
        let mut out = self.output("imports")?;
        let index = self.accepted_imports(generation)?;
        self.encode_import_page(&mut out, index, member, direction, start, limit, graph.as_ref(), &mut canceled)?;
        let partial = !index.complete;
        Ok(self.finish(out, partial, &mut canceled)?)
    }

    /// Freeze only retained occurrences with two exact saved-member proofs.
    /// The numeric IDs are meaningful solely within this accepted archive and
    /// generation. The upstream graph kernel supplies traversal, not resolution.
    fn import_graph(&mut self, generation: u64, member: Option<usize>, direction: SavedImportDirection,
        canceled: &mut impl FnMut() -> bool) -> Result<Option<SavedImportGraph>, SavedImportError> {
        let Some(mode) = direction.graph_mode() else { return Ok(None); };
        let root = member_id(member.ok_or(SavedImportError::InvalidLimits)?)?;
        let [allocation] = self.allocations()?;
        let lease = self.budget.try_reserve_managed(self.owner(), allocation,
            ByteLength::new(IMPORT_GRAPH_MAX_BYTES as u64)).map_err(|_| AppError::Admission)?;
        let index = self.accepted_imports(generation)?;
        let mut edges = Vec::new();
        edges.try_reserve_exact(index.links.len()).map_err(|_| AppError::Admission)?;
        let mut omitted = 0;
        for link in &index.links {
            check(canceled)?;
            if let Some(target) = link.target.filter(|_| link.resolution == Resolution::Captured) {
                edges.push((link.source.file.get(), target.file.get()));
            } else { omitted += 1; }
        }
        let filter = ImportGraphFilter::build(root, &edges, mode, &mut *canceled)?;
        Ok(Some(SavedImportGraph { filter, omitted, _lease: lease }))
    }

    pub fn clear_imports(&mut self, generation: u64, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, SavedImportError> {
        import_attempt(&mut self.last_import_attempt, generation)?;
        check(&mut canceled)?;
        let mut out = self.output("imports-clear")?;
        out.literal(",\"accepted_import_generation\":null,\"last_import_attempt\":")?;
        out.integer(generation)?;
        out.literal(",\"retained_links\":\"0\"}\n")?;
        let response = self.finish(out, false, &mut canceled)?;
        self.imports = None;
        Ok(response)
    }

    /// The selection is copied from one accepted occurrence and the member is
    /// reverified against its archived digest. The returned independent reader
    /// survives projection replacement, archive detachment and path replacement.
    pub fn open_import_reader(&mut self, owner: ArenaOwnerId, generation: u64, link_id: u64,
        side: SavedImportSide, mut canceled: impl FnMut() -> bool)
        -> Result<(ReaderSession, HostResponse), SavedImportError> {
        if owner == self.owner() { return Err(SavedImportError::OwnerMismatch); }
        check(&mut canceled)?;
        let target = self.import_target(generation, link_id, side)?;
        let selected = target.source;
        let selection = target.selection;
        let before = self.archive.load_stats();
        let capture = self.load_import_target(target, &mut canceled)?;
        let path = self.archive.directory().member(selected.member).ok_or(SavedImportError::MissingImport)?.path;
        let label = RawPath::from_bytes(path).to_path_buf();
        let mut reader = ReaderSession::from_bytes(owner, &label, capture.bytes(), &mut canceled)?;
        let info = reader.info(&mut canceled)?;
        let offset = selection.map_or(0, |range| range.start().get());
        let window = reader.read_window(offset.saturating_sub(128), 16 * 1024, &mut canceled)?;
        let after = self.archive.load_stats();
        let mut out = self.output("imports-open-reader")?;
        contract(&mut out)?;
        out.literal(",\"import_generation\":")?; out.integer(generation)?;
        out.literal(",\"link_id\":")?; out.integer(link_id)?;
        out.literal(",\"side\":")?; out.quoted(side.name())?;
        out.literal(",\"relationship\":")?; self.encode_import(&mut out, link_id, self.import_link(generation, link_id)?, None)?;
        out.literal(",\"member\":")?; out.integer(selected.member as u64)?;
        out.literal(",\"file_id\":")?; out.integer(selected.file.get())?;
        out.literal(",\"source_revision\":")?; out.integer(selected.revision.get())?;
        out.literal(",\"source_digest\":")?; out.quoted(&selected.digest.to_hex())?;
        out.literal(",\"path\":")?; out.path(&label)?;
        out.literal(",\"source_bytes\":")?; out.integer(selected.bytes)?;
        out.literal(",\"reader_owner\":")?; out.integer(owner.get())?;
        out.literal(",\"source_observation\":\"verified-saved-member\",\"live_source_reopened\":false,\"offset\":")?;
        out.integer(offset)?;
        out.literal(",\"selection\":")?;
        if let Some(range) = selection { out.range(range)?; } else { out.literal("null")?; }
        out.literal(",\"member_bytes_read\":")?; out.integer(after.bytes_read - before.bytes_read)?;
        out.literal(",\"member_read_calls\":")?; out.integer(after.read_calls - before.read_calls)?;
        out.literal(",\"reader\":")?; out.literal(info.as_str().trim_end())?;
        out.literal(",\"window\":")?; out.literal(window.as_str().trim_end())?;
        out.literal("}\n")?;
        let response = self.finish(out, false, &mut canceled)?;
        Ok((reader, response))
    }

    pub(super) fn import_target(&self, generation: u64, link_id: u64, side: SavedImportSide)
        -> Result<ImportTarget, SavedImportError> {
        let link = self.import_link(generation, link_id)?;
        let (source, selection) = match side {
            SavedImportSide::Evidence => (link.source, Some(link.evidence)),
            SavedImportSide::Target => match link.resolution {
                Resolution::Captured => (link.target.ok_or(SavedImportError::UnresolvedTarget)?, None),
                Resolution::Unavailable => return Err(SavedImportError::TargetUnavailable),
                _ => return Err(SavedImportError::UnresolvedTarget),
            }
        };
        Ok(ImportTarget { source, selection })
    }
    pub(super) fn load_import_target(&mut self, target: ImportTarget,
        canceled: &mut impl FnMut() -> bool) -> Result<PagedCapture, SavedImportError> {
        check(canceled)?;
        let selected = target.source;
        let ids = self.allocations()?;
        let capture = PagedCapture::load(&mut self.archive, selected.member, selected.file, selected.revision,
            &self.budget, ids, &mut *canceled)?;
        if capture.source_digest() != selected.digest || capture.bytes().len() as u64 != selected.bytes {
            return Err(PagedSearchError::InvalidHit.into());
        }
        if let Some(range) = target.selection {
            let (start, end) = range.as_usize_bounds().map_err(|_| AppError::InvalidRange)?;
            capture.bytes().get(start..end).ok_or(AppError::InvalidRange)?;
        }
        Ok(capture)
    }

    fn accepted_imports(&self, generation: u64) -> Result<&AcceptedImports, SavedImportError> {
        let index = self.imports.as_ref().ok_or(SavedImportError::MissingImports)?;
        if index.owner != self.owner() || index.archive != self.archive_digest() || index.generation != generation {
            return Err(SavedImportError::StaleGeneration);
        }
        Ok(index)
    }
    fn import_link(&self, generation: u64, id: u64) -> Result<&Link, SavedImportError> {
        let position = id.checked_sub(1).and_then(|n| usize::try_from(n).ok()).ok_or(SavedImportError::MissingImport)?;
        self.accepted_imports(generation)?.links.get(position).ok_or(SavedImportError::MissingImport)
    }
    #[allow(clippy::too_many_arguments)]
    fn encode_import_page(&self, out: &mut Output, index: &AcceptedImports, member: Option<usize>,
        direction: SavedImportDirection, start: usize, limit: usize, graph: Option<&SavedImportGraph>,
        canceled: &mut impl FnMut() -> bool) -> Result<(), SavedImportError> {
        let filter = graph.map(|graph| &graph.filter);
        let count = index.links.iter().filter(|link| link.matches(member, direction, filter)).count();
        if start > count { return Err(SavedImportError::InvalidLimits); }
        import_summary(out, index)?;
        for (key, value) in [("offset", start as u64), ("limit", limit as u64), ("matching_links", count as u64)] {
            out.literal(",")?; out.quoted(key)?; out.literal(":")?; out.integer(value)?;
        }
        out.literal(",\"retained_source_payload_bytes\":\"0\",\"direction\":")?; out.quoted(direction.name())?;
        out.literal(",\"filter_member\":")?; optional(out, member.map(|n| n as u64))?;
        if let Some(graph) = graph {
            out.literal(",\"graph_projection\":\"captured-import-candidates-v1\"")?;
            for (key, value) in [("graph_nodes", graph.filter.node_count()), ("graph_edges", graph.filter.edge_count()),
                ("graph_omitted_links", graph.omitted), ("graph_reachable_files", graph.filter.reachable_files())] {
                out.literal(",")?; out.quoted(key)?; out.literal(":")?; out.integer(value as u64)?;
            }
            out.literal(",\"graph_has_cycle\":")?; out.boolean(graph.filter.has_cycle())?;
        }
        out.literal(",\"links\":[")?;
        let mut emitted = 0usize;
        for (id, link) in index.links.iter().enumerate().filter(|(_, link)| link.matches(member, direction, filter))
            .skip(start).take(limit) {
            check(canceled)?;
            let checkpoint = out.checkpoint();
            let encoded = (|| {
                if emitted != 0 { out.literal(",")?; }
                self.encode_import(out, id as u64 + 1, link, filter)?;
                if out.remaining_bytes() < 128 { return Err(SavedImportError::from(OutputError::Limit)); }
                Ok(())
            })();
            match encoded {
                Ok(()) => emitted += 1,
                Err(SavedImportError::Saved(SavedRepositoryError::App(AppError::Output(OutputError::Limit))))
                    if emitted > 0 => { out.restore(checkpoint)?; break; }
                Err(error) => return Err(error),
            }
        }
        let next = start.checked_add(emitted).ok_or(AppError::Admission)?;
        out.literal("],\"next_offset\":")?; optional(out, (next < count).then_some(next as u64))?;
        out.literal("}\n")?;
        Ok(())
    }
    fn encode_import(&self, out: &mut Output, id: u64, link: &Link,
        graph: Option<&ImportGraphFilter>) -> Result<(), SavedImportError> {
        let source = self.archive.directory().member(link.source.member).ok_or(SavedImportError::MissingImport)?;
        out.literal("{\"link_id\":")?; out.integer(id)?;
        out.literal(",\"source_member\":")?; out.integer(link.source.member as u64)?;
        out.literal(",\"source_file_id\":")?; out.integer(link.source.file.get())?;
        out.literal(",\"source_revision\":")?; out.integer(link.source.revision.get())?;
        out.literal(",\"source_digest\":")?; out.quoted(&link.source.digest.to_hex())?;
        out.literal(",\"source_path\":")?; out.path(&RawPath::from_bytes(source.path).to_path_buf())?;
        out.literal(",\"source_bytes\":")?; out.integer(link.source.bytes)?;
        out.literal(",\"source_link_id\":")?; out.integer(link.source_link)?;
        out.literal(",\"evidence_range\":")?; out.range(link.evidence)?;
        out.literal(",\"specifier_range\":")?; out.range(link.specifier)?;
        out.literal(",\"language\":")?; out.quoted(link.language.name())?;
        out.literal(",\"lexical_import_kind\":")?; out.quoted(link.kind.name())?;
        out.literal(",\"destination\":")?; out.quoted(&link.destination)?;
        out.literal(",\"resolution\":")?; out.quoted(link.resolution.name())?;
        out.literal(",\"resolution_basis\":")?; out.quoted(link.basis)?;
        out.literal(",\"target_member\":")?; optional(out, link.target_member.map(|n| n as u64))?;
        out.literal(",\"target_file_id\":")?;
        optional(out, link.target_member.map(member_id).transpose()?)?;
        out.literal(",\"target_path\":")?;
        if let Some(ordinal) = link.target_member {
            let target = self.archive.directory().member(ordinal).ok_or(SavedImportError::MissingImport)?;
            out.path(&RawPath::from_bytes(target.path).to_path_buf())?;
        } else { out.literal("null")?; }
        out.literal(",\"target_revision\":")?; optional(out, link.target.map(|target| target.revision.get()))?;
        out.literal(",\"target_digest\":")?;
        if let Some(target) = link.target { out.quoted(&target.digest.to_hex())?; } else { out.literal("null")?; }
        out.literal(",\"target_bytes\":")?; optional(out, link.target.map(|target| target.bytes))?;
        if let Some(graph) = graph {
            out.literal(",\"graph_depth\":")?; optional(out, graph.source_depth(link.source.file.get()).map(|n| n as u64))?;
        }
        out.literal("}")?;
        Ok(())
    }
}

fn import_summary(out: &mut Output, index: &AcceptedImports) -> Result<(), SavedImportError> {
    contract(out)?;
    out.literal(",\"import_generation\":")?; out.integer(index.generation)?;
    out.literal(",\"completeness_scope\":\"parsed-source-imports-in-saved-manifest\",\"imports_complete\":")?;
    out.boolean(index.complete)?;
    out.literal(",\"truncated\":")?; out.boolean(index.truncated)?;
    out.literal(",\"source_observation\":\"verified-saved-members\"")?;
    for (key, value) in [("source_members", index.sources), ("scanned_source_members", index.scanned),
        ("unavailable_source_members", index.unavailable), ("unsupported_source_members", index.unsupported),
        ("source_limited_members", index.source_limited), ("diagnostic_source_members", index.diagnostic_sources),
        ("parser_diagnostics", index.diagnostics), ("retained_links", index.links.len() as u64),
        ("links_seen", index.links_seen), ("member_bytes_read", index.source_bytes), ("member_read_calls", index.read_calls),
        ("peak_source_bytes", index.peak_source_bytes), ("max_links", index.max_links as u64),
        ("max_source_bytes", index.max_source_bytes), ("max_member_source_bytes", MAX_IMPORT_SOURCE_BYTES as u64)] {
        out.literal(",")?; out.quoted(key)?; out.literal(":")?; out.integer(value)?;
    }
    Ok(())
}

fn contract(out: &mut Output) -> Result<(), SavedImportError> {
    out.literal(",\"projection\":\"lexical-source-imports\",\"relationship_kind\":\"lexical-import\",\"evidence_precision\":\"exact-import-source-range\",\"resolution_domain\":\"declared-catalog-candidates\",\"compiler_resolved\":false,\"semantic_complete\":false,\"extractor\":")?;
    out.quoted(IMPORT_EXTRACTOR)?;
    out.literal(",\"resolver\":\"fcb-closed-catalog-imports-v22\",\"extraction_policy\":")?; out.quoted(IMPORT_POLICY)?;
    out.literal(",\"cpp_angle_include_policy\":\"project-root-and-include-exact-candidates-v1\"")?;
    Ok(())
}
fn import_attempt(last: &mut u64, next: u64) -> Result<(), SavedImportError> {
    if next == 0 || next <= *last { return Err(SavedImportError::StaleGeneration); }
    *last = next;
    Ok(())
}
fn member_id(ordinal: usize) -> Result<u64, SavedImportError> {
    u64::try_from(ordinal).ok().and_then(|n| n.checked_add(1))
        .ok_or(SavedRepositoryError::IdentityExhausted.into())
}
fn source_proof(owner: ArenaOwnerId, member: usize, digest: Sha256Digest, bytes: u64)
    -> Result<SourceProof, SavedImportError> {
    let value = member_id(member)?;
    let file = FileId::new(owner, value).map_err(|_| SavedRepositoryError::IdentityExhausted)?;
    let revision = SourceRevision::new(owner, value).map_err(|_| SavedRepositoryError::IdentityExhausted)?;
    Ok(SourceProof { member, file, revision, digest, bytes })
}

