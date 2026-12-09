#![forbid(unsafe_code)]

//! Workspace package discovery over the accepted catalog and captures only.
//! Keep one ancestor and one member parser alive at a time. A unique package
//! name is usable only after the bounded membership census finishes without
//! unavailable metadata; exports retain the shared resolver's finite policy.

use super::*;
use fcb::search::imports::{ImportFact, ImportResolution, PackageWorkspaceStatus,
    find_parent_package_manifest, resolve_package_workspace_import,
    MAX_PACKAGE_WORKSPACE_ANCESTORS, MAX_PACKAGE_WORKSPACE_CANDIDATES,
    MAX_PACKAGE_WORKSPACE_BYTES};

fn unavailable<T>() -> ImportResolution<T> {
    ImportResolution { target: None, kind: ImportResolutionKind::Unresolved,
        basis: "javascript-workspace-context-unavailable" }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn resolve(atlas: &AtlasSession, index: &RetainedIndex,
    snapshot: &mut ImportsSnapshot, source_path: &[u8], fact: &ImportFact,
    importer: &CapturedPackageManifest, budget: &ResourceBudget,
    allocations: [ResourceAllocationId; 2], canceled: &mut impl FnMut() -> bool)
    -> Result<ImportResolution<FileId>, AtlasSearchError> {
    let Some(name) = importer.workspace_dependency(source_path, fact) else { return Ok(unavailable()); };
    let mut metadata_bytes = importer.source_len();
    let mut retained_workspace = None;
    if importer.workspace_status() == PackageWorkspaceStatus::Absent {
        let mut location = find_parent_package_manifest(importer.path(), |path| find_file(atlas, path));
        for _ in 0..MAX_PACKAGE_WORKSPACE_ANCESTORS {
            check(canceled)?;
            let Some(current) = location else { return Ok(unavailable()); };
            let Some(manifest) = load(atlas, index, snapshot, current.path(), current.target,
                budget, allocations[0], &mut metadata_bytes, canceled)? else { return Ok(unavailable()); };
            if manifest.workspace_status() != PackageWorkspaceStatus::Absent {
                retained_workspace = Some(manifest);
                break;
            }
            location = find_parent_package_manifest(manifest.path(), |path| find_file(atlas, path));
            // Drop this unselected parser before reusing its allocation ID.
        }
        if retained_workspace.is_none() { return Ok(unavailable()); }
    }
    let workspace = retained_workspace.as_ref().unwrap_or(importer);
    if workspace.workspace_status() != PackageWorkspaceStatus::Supported {
        return Ok(ImportResolution { target: None, kind: ImportResolutionKind::Unresolved,
            basis: "javascript-workspace-unmodeled" });
    }
    if (workspace.path() != importer.path() && !workspace.workspace_member(importer.path()))
        || !workspace.workspace_exact_members_present(|path| find_file(atlas, path).is_some()) {
        return Ok(unavailable());
    }
    if !workspace.workspace_configuration_supported(importer.path(), |path| find_file(atlas, path).is_some()) {
        return Ok(ImportResolution { target: None, kind: ImportResolutionKind::Unresolved,
            basis: "javascript-workspace-unmodeled" });
    }
    let mut examined = 0usize;
    let mut selected = None;
    let catalog = atlas.atlas().catalog();
    for (ordinal, entry) in catalog.entries().iter().enumerate() {
        check(canceled)?;
        let path = entry.path().raw().as_bytes();
        if !workspace.workspace_member(path) { continue; }
        if examined == MAX_PACKAGE_WORKSPACE_CANDIDATES { return Ok(unavailable()); }
        examined += 1;
        let file = catalog.file_id(ordinal).ok_or(AtlasSearchError::WrongAtlas)?;
        let Some(member) = load(atlas, index, snapshot, path, file, budget,
            allocations[1], &mut metadata_bytes, canceled)? else { return Ok(unavailable()); };
        if member.package_name() == Some(name) {
            if selected.is_some() {
                return Ok(ImportResolution { target: None, kind: ImportResolutionKind::Ambiguous,
                    basis: "javascript-workspace-package-ambiguous" });
            }
            selected = Some((ordinal, file));
        }
    }
    let Some((ordinal, file)) = selected else {
        return Ok(ImportResolution { target: None, kind: ImportResolutionKind::Missing,
            basis: "javascript-workspace-package-missing" });
    };
    let path = catalog.entries()[ordinal].path().raw().as_bytes();
    // Reload the unique selected capture after census, rather than retaining
    // hundreds of parsed manifests or aliasing a live parser allocation ID.
    let Some(dependency) = load(atlas, index, snapshot, path, file, budget,
        allocations[1], &mut metadata_bytes, canceled)? else { return Ok(unavailable()); };
    Ok(resolve_package_workspace_import(source_path, fact, importer, workspace, &dependency,
        |path| find_file(atlas, path).is_some(), |path| find_file(atlas, path)))
}

#[allow(clippy::too_many_arguments)]
fn load(atlas: &AtlasSession, index: &RetainedIndex, snapshot: &mut ImportsSnapshot,
    path: &[u8], file: FileId, budget: &ResourceBudget, allocation: ResourceAllocationId,
    metadata_bytes: &mut usize, canceled: &mut impl FnMut() -> bool)
    -> Result<Option<CapturedPackageManifest>, AtlasSearchError> {
    check(canceled)?;
    let Some(capture) = index.engine.capture(file) else { return Ok(None); };
    if capture.bytes().len() > MAX_PACKAGE_WORKSPACE_BYTES.saturating_sub(*metadata_bytes) {
        return Ok(None);
    }
    let before = snapshot.module_bytes;
    let result = package_manifest(atlas, index, snapshot, path, file, budget, allocation, canceled)?;
    *metadata_bytes += (snapshot.module_bytes - before) as usize;
    Ok(result)
}
