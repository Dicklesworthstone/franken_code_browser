#![forbid(unsafe_code)]

//! Captured package.json workspaces provide candidate membership, not an
//! installed dependency graph. Callers discover and inspect member metadata
//! through their immutable catalog; this module never opens a source.

use super::{CapturedPackageManifest, CatalogPath, ImportFact, ImportLanguage,
    ImportResolution, ImportResolutionKind, PackageManifestLocation, Specifier,
    MAX_COMPONENTS, MAX_IMPORT_SPECIFIER_BYTES, BLOCKED, FIELD, SUBPATH, TARGET,
    find_package_manifest, is_package_import, join, package_target, valid_source_path};

pub const MAX_PACKAGE_WORKSPACE_CANDIDATES: usize = 256;
pub const MAX_PACKAGE_WORKSPACE_ANCESTORS: usize = 8;
pub const MAX_PACKAGE_WORKSPACE_BYTES: usize = 1024 * 1024;

const CONTEXT: &str = "javascript-workspace-context-unavailable";
const UNMODELED: &str = "javascript-workspace-unmodeled";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageWorkspaceStatus { Absent, Supported, Unsupported }

/// Find the first catalogued ancestor package.json, excluding the supplied
/// manifest's own directory. Presence remains a boundary even if that
/// ancestor's captured metadata cannot subsequently be interpreted.
pub fn find_parent_package_manifest<T>(manifest_path: &[u8], lookup: impl FnMut(&[u8]) -> Option<T>)
    -> Option<PackageManifestLocation<T>> {
    if manifest_path.rsplit(|&byte| byte == b'/').next() != Some(b"package.json".as_slice()) { return None; }
    let directory = CatalogPath::parent(manifest_path)?;
    if directory.len == 0 { return None; }
    find_package_manifest(directory.bytes(), lookup)
}

/// Only literal directories and whole-component stars are modeled. Keeping
/// every declaration within this grammar prevents unsupported exclusions or
/// glob syntax from silently shrinking the candidate set.
pub(super) fn workspace_pattern(value: &str) -> bool {
    if value.is_empty() || value.len() > MAX_IMPORT_SPECIFIER_BYTES { return false; }
    let value = value.strip_prefix("./").unwrap_or(value);
    !value.is_empty() && value.split('/').count() <= MAX_COMPONENTS
        && value.split('/').all(|part| !matches!(part, "" | "." | "..")
            && !part.eq_ignore_ascii_case("node_modules")
            && (part == "*" || !part.bytes().any(|byte| byte.is_ascii_control()
                || matches!(byte, b'\\' | b':' | b'%' | b'?' | b'#' | b'*'
                    | b'[' | b']' | b'{' | b'}' | b'!' | b'(' | b')'))))
}

fn directory(path: &[u8]) -> &[u8] {
    &path[..path.iter().rposition(|&byte| byte == b'/').unwrap_or(0)]
}

fn pattern_matches(pattern: &str, relative: &[u8]) -> bool {
    let mut components = relative.split(|&byte| byte == b'/');
    for expected in pattern.strip_prefix("./").unwrap_or(pattern).split('/') {
        let Some(actual) = components.next() else { return false; };
        if actual.is_empty() || actual.eq_ignore_ascii_case(b"node_modules") { return false; }
        if expected == "*" {
            // Dot directories need an explicit literal declaration. A star
            // matches one raw native component, never a slash or globstar.
            if actual.starts_with(b".") { return false; }
        } else if actual != expected.as_bytes() { return false; }
    }
    components.next().is_none()
}

impl CapturedPackageManifest {
    pub const fn workspace_status(&self) -> PackageWorkspaceStatus { self.workspace_status }

    pub fn package_name(&self) -> Option<&str> { self.name.map(|name| name.text(&self.text)) }

    /// Membership is relative to this manifest's captured native directory.
    /// The root package itself is handled separately by the resolver; it is
    /// not implicitly included in wildcard member discovery.
    pub fn workspace_member(&self, manifest_path: &[u8]) -> bool {
        if self.workspace_status != PackageWorkspaceStatus::Supported || !valid_source_path(manifest_path)
            || manifest_path.rsplit(|&byte| byte == b'/').next() != Some(b"package.json".as_slice()) {
            return false;
        }
        let root = directory(self.path());
        let member = directory(manifest_path);
        let relative = if root.is_empty() { member }
            else if let Some(relative) = member.strip_prefix(root).and_then(|path| path.strip_prefix(b"/")) { relative }
            else { return false; };
        if relative.is_empty() { return false; }
        self.workspaces.iter().any(|pattern| pattern_matches(pattern.text(&self.text), relative))
    }

    /// An explicit name-based workspace protocol supplies the discovery hint.
    /// Semver, aliases, range-bearing protocols, private imports and package
    /// self-references retain their existing independent resolution policy.
    /// Conflicting declarations receive no invented field priority.
    pub fn workspace_dependency(&self, source_path: &[u8], fact: &ImportFact) -> Option<&str> {
        if !is_package_import(source_path, fact) { return None; }
        let specifier = Specifier::parse(fact.destination())?;
        if specifier.private || self.is_self(specifier.name) { return None; }
        let mut chosen: Option<(&str, &str)> = None;
        for dependency in &self.dependencies {
            let name = dependency.name.text(&self.text);
            if name != specifier.name { continue; }
            let target = dependency.target.text(&self.text);
            if !matches!(target, "workspace:*" | "workspace:^" | "workspace:~") { return None; }
            if chosen.is_some_and(|(_, previous)| previous != target) { return None; }
            chosen = Some((name, target));
        }
        chosen.map(|(name, _)| name)
    }

    /// An absent exact member is unavailable context, even if another
    /// catalogued member has the requested package name. Wildcard membership
    /// uses the caller's explicitly bounded catalog coverage instead.
    pub fn workspace_exact_members_present(&self, mut exists: impl FnMut(&[u8]) -> bool) -> bool {
        if self.workspace_status != PackageWorkspaceStatus::Supported { return false; }
        self.workspaces.iter().all(|pattern| {
            let pattern = pattern.text(&self.text);
            if pattern.contains('*') { return true; }
            let Some(mut path) = join(self.path(), pattern, false) else { return false; };
            path.push(b"package.json") && exists(path.bytes())
        })
    }

    /// Check the package.json-only policy before beginning member discovery.
    /// A catalogued pnpm workspace boundary requires an independently modeled
    /// configuration; it must not be reported as a missing or unique package
    /// merely because this finite package.json census has a different result.
    /// The importer must be the root itself or a declared workspace member.
    pub fn workspace_configuration_supported(&self, importer_path: &[u8],
        mut exists: impl FnMut(&[u8]) -> bool) -> bool {
        self.workspace_status == PackageWorkspaceStatus::Supported
            && (self.path() == importer_path || self.workspace_member(importer_path))
            && matches!(pnpm_boundary(importer_path, self.path(), &mut exists), Ok(false))
    }
}

/// Refuse package.json-only membership if a pnpm workspace boundary is
/// catalogued at any directory from the importer through the chosen root.
/// That file has separate precedence and requires a different parser/policy.
fn pnpm_boundary(importer: &[u8], workspace: &[u8], exists: &mut impl FnMut(&[u8]) -> bool)
    -> Result<bool, ()> {
    let root = directory(workspace);
    let mut path = CatalogPath::parent(importer).ok_or(())?;
    for _ in 0..=MAX_COMPONENTS {
        let parent = path.len;
        let at_root = path.bytes() == root;
        if !path.push(b"pnpm-workspace.yaml") { return Err(()); }
        if exists(path.bytes()) { return Ok(true); }
        path.len = parent;
        if at_root { return Ok(false); }
        if parent == 0 { return Err(()); }
        path.len = path.bytes().iter().rposition(|&byte| byte == b'/').unwrap_or(0);
    }
    Err(())
}

/// Resolve one uniquely selected workspace package using only captured
/// metadata and catalog callbacks. Callers must first inspect every admitted
/// member manifest under MAX_PACKAGE_WORKSPACE_CANDIDATES / BYTES, respecting
/// unavailable metadata, duplicate names and exact missing declarations.
/// They must choose the nearest captured ancestor declaring workspaces, with
/// unavailable or unsupported ancestors blocking fallback to a farther root.
/// The callbacks inspect that same immutable catalog; they never read paths.
///
/// This validates selected identities, ownership, declaration and membership;
/// it cannot establish a complete name census from a single selected capture.
/// Successful results preserve lexical source ranges and remain navigation
/// candidates, without installation, semver solving or compiler binding.
pub fn resolve_package_workspace_import<T: Copy + Eq>(
    source_path: &[u8], fact: &ImportFact, importer: &CapturedPackageManifest,
    workspace: &CapturedPackageManifest, dependency: &CapturedPackageManifest,
    mut exists: impl FnMut(&[u8]) -> bool, mut lookup: impl FnMut(&[u8]) -> Option<T>,
) -> ImportResolution<T> {
    let unavailable = || ImportResolution::without(ImportResolutionKind::Unresolved, CONTEXT);
    let unmodeled = || ImportResolution::without(ImportResolutionKind::Unresolved, UNMODELED);
    if !is_package_import(source_path, fact) { return unmodeled(); }
    let Some(nearest) = find_package_manifest(source_path, |path| exists(path).then_some(())) else {
        return unavailable();
    };
    if importer.path() != nearest.path() || !exists(workspace.path()) || !exists(dependency.path())
        || importer.request.file().owner() != workspace.request.file().owner()
        || importer.request.file().owner() != dependency.request.file().owner()
        || (workspace.path() == importer.path() && workspace.request != importer.request)
        || (dependency.path() == importer.path() && dependency.request != importer.request) { return unavailable(); }
    if workspace.workspace_status != PackageWorkspaceStatus::Supported { return unmodeled(); }
    if (workspace.path() != importer.path() && !workspace.workspace_member(importer.path()))
        || !workspace.workspace_member(dependency.path()) { return unavailable(); }
    let Some(name) = importer.workspace_dependency(source_path, fact) else { return unmodeled(); };
    if dependency.package_name() != Some(name) || !workspace.workspace_exact_members_present(&mut exists) {
        return unavailable();
    }
    match pnpm_boundary(importer.path(), workspace.path(), &mut exists) {
        Ok(false) => {}
        Ok(true) => return unmodeled(),
        Err(()) => return unavailable(),
    }
    let Some(specifier) = Specifier::parse(fact.destination()) else { return unmodeled(); };
    let typed = matches!(ImportLanguage::from_path(source_path), Some(ImportLanguage::TypeScript | ImportLanguage::Tsx));
    let mut result = package_target(dependency, specifier.subpath, fact.kind(), typed, &mut lookup);
    result.basis = match result.basis {
        TARGET => "javascript-workspace-export-candidate",
        FIELD => "javascript-workspace-field-candidate",
        SUBPATH => "javascript-workspace-subpath-candidate",
        BLOCKED => "javascript-workspace-export-blocked",
        _ => UNMODELED,
    };
    result
}
