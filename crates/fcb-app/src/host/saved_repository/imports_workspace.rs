#![forbid(unsafe_code)]

//! Offline workspace package navigation. Only verified archive members supply
//! package metadata; every load shares the import operation's cumulative I/O
//! quota and accounts for simultaneous source, importer and workspace bytes.

use super::*;
use fcb::search::imports::{ImportFact, ImportResolution, PackageWorkspaceStatus,
    find_parent_package_manifest, resolve_package_workspace_import,
    MAX_IMPORT_RESOLUTION_PATH_BYTES, MAX_PACKAGE_WORKSPACE_ANCESTORS,
    MAX_PACKAGE_WORKSPACE_CANDIDATES, MAX_PACKAGE_WORKSPACE_BYTES};

fn unavailable<T>() -> ImportResolution<T> {
    ImportResolution { target: None, kind: ImportResolutionKind::Unresolved,
        basis: "javascript-workspace-context-unavailable" }
}

impl SavedRepositorySession {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn resolve_workspace_package(&mut self, source: usize, fact: &ImportFact,
        importer: &CapturedPackageManifest, retained_source_bytes: usize,
        admitted_bytes: &mut u64, index: &mut AcceptedImports, canceled: &mut impl FnMut() -> bool)
        -> Result<ImportResolution<usize>, SavedImportError> {
        // The directory is borrowed only while copying this bounded native
        // path. Archive reads below may replace a page without invalidating it.
        let mut source_path = [0u8; MAX_IMPORT_RESOLUTION_PATH_BYTES];
        let path = self.archive.directory().member(source).ok_or(SavedImportError::MissingImport)?.path;
        if path.len() > source_path.len() { return Ok(unavailable()); }
        let source_len = path.len();
        source_path[..source_len].copy_from_slice(path);
        let source_path = &source_path[..source_len];
        let Some(name) = importer.workspace_dependency(source_path, fact) else { return Ok(unavailable()); };
        let mut metadata_bytes = importer.source_len();
        let base_bytes = retained_source_bytes.checked_add(importer.source_len()).ok_or(AppError::Admission)?;
        let mut retained_workspace = None;
        if importer.workspace_status() == PackageWorkspaceStatus::Absent {
            let mut location = find_parent_package_manifest(importer.path(), |path|
                self.archive.directory().find_path(path));
            for _ in 0..MAX_PACKAGE_WORKSPACE_ANCESTORS {
                check(canceled)?;
                let Some(current) = location else { return Ok(unavailable()); };
                let Some(manifest) = self.load_workspace_package(current.target, base_bytes,
                    &mut metadata_bytes, admitted_bytes, index, canceled)? else { return Ok(unavailable()); };
                if manifest.path() != current.path() { return Err(SavedImportError::MissingImport); }
                if manifest.workspace_status() != PackageWorkspaceStatus::Absent {
                    retained_workspace = Some(manifest);
                    break;
                }
                location = find_parent_package_manifest(manifest.path(), |path|
                    self.archive.directory().find_path(path));
            }
            if retained_workspace.is_none() { return Ok(unavailable()); }
        }
        let workspace = retained_workspace.as_ref().unwrap_or(importer);
        if workspace.workspace_status() != PackageWorkspaceStatus::Supported {
            return Ok(ImportResolution { target: None, kind: ImportResolutionKind::Unresolved,
                basis: "javascript-workspace-unmodeled" });
        }
        if (workspace.path() != importer.path() && !workspace.workspace_member(importer.path()))
            || !workspace.workspace_exact_members_present(|path| self.archive.directory().find_path(path).is_some()) {
            return Ok(unavailable());
        }
        if !workspace.workspace_configuration_supported(importer.path(), |path|
            self.archive.directory().find_path(path).is_some()) {
            return Ok(ImportResolution { target: None, kind: ImportResolutionKind::Unresolved,
                basis: "javascript-workspace-unmodeled" });
        }
        let retained_bytes = base_bytes.checked_add(retained_workspace.as_ref()
            .map_or(0, CapturedPackageManifest::source_len)).ok_or(AppError::Admission)?;
        let mut examined = 0usize;
        let mut selected = None;
        for ordinal in 0..self.archive.directory().len() {
            check(canceled)?;
            let member = self.archive.directory().member(ordinal).ok_or(SavedImportError::MissingImport)?;
            if !workspace.workspace_member(member.path) { continue; }
            if examined == MAX_PACKAGE_WORKSPACE_CANDIDATES { return Ok(unavailable()); }
            examined += 1;
            let Some(member) = self.load_workspace_package(ordinal, retained_bytes,
                &mut metadata_bytes, admitted_bytes, index, canceled)? else { return Ok(unavailable()); };
            if member.package_name() == Some(name) {
                if selected.is_some() {
                    return Ok(ImportResolution { target: None, kind: ImportResolutionKind::Ambiguous,
                        basis: "javascript-workspace-package-ambiguous" });
                }
                selected = Some(ordinal);
            }
        }
        let Some(ordinal) = selected else {
            return Ok(ImportResolution { target: None, kind: ImportResolutionKind::Missing,
                basis: "javascript-workspace-package-missing" });
        };
        let Some(dependency) = self.load_workspace_package(ordinal, retained_bytes,
            &mut metadata_bytes, admitted_bytes, index, canceled)? else { return Ok(unavailable()); };
        Ok(resolve_package_workspace_import(source_path, fact, importer, workspace, &dependency,
            |path| self.archive.directory().find_path(path).is_some(),
            |path| self.archive.directory().find_path(path)))
    }

    #[allow(clippy::too_many_arguments)]
    fn load_workspace_package(&mut self, ordinal: usize, retained_source_bytes: usize,
        metadata_bytes: &mut usize, admitted_bytes: &mut u64, index: &mut AcceptedImports,
        canceled: &mut impl FnMut() -> bool) -> Result<Option<CapturedPackageManifest>, SavedImportError> {
        check(canceled)?;
        let member = self.archive.directory().member(ordinal).ok_or(SavedImportError::MissingImport)?;
        let PagedMemberData::Captured { byte_length, .. } = member.data else { return Ok(None); };
        if byte_length > MAX_PACKAGE_WORKSPACE_BYTES.saturating_sub(*metadata_bytes) { return Ok(None); }
        let mut path = [0u8; MAX_IMPORT_RESOLUTION_PATH_BYTES];
        if member.path.len() > path.len() { return Ok(None); }
        let path_len = member.path.len();
        path[..path_len].copy_from_slice(member.path);
        let before = *admitted_bytes;
        let result = self.package_import_manifest(&path[..path_len], ordinal, retained_source_bytes,
            admitted_bytes, index, canceled)?;
        *metadata_bytes += (*admitted_bytes - before) as usize;
        Ok(result)
    }
}
