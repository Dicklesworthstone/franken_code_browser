#![forbid(unsafe_code)]

//! Bounded JS/TS package navigation from captured package.json metadata.
//!
//! This finite policy recognizes explicit local file:/link: dependencies,
//! captured package.json workspace membership for explicit workspace:* /^ /~,
//! package self-references, exact or single-star exports/imports mappings, and
//! ordered import/require/default conditions from the written load form. It does not
//! perform node_modules discovery, semver solving, installation,
//! platform/custom condition inference, or Node/TypeScript compiler binding.
//! FrankenMarkdown owns lexical boundaries. Every successful result is a
//! closed-catalog navigation candidate backed by independently captured bytes.

mod grammar;
mod workspace;
pub use workspace::{PackageWorkspaceStatus, find_parent_package_manifest,
    resolve_package_workspace_import, MAX_PACKAGE_WORKSPACE_CANDIDATES,
    MAX_PACKAGE_WORKSPACE_ANCESTORS, MAX_PACKAGE_WORKSPACE_BYTES};
#[cfg(test)]
mod tests;
#[cfg(test)]
mod workspace_tests;

use std::mem::size_of;
use fcb_core::{ByteLength, ResourceAllocationId, ResourceBudget, ResourceLease};
use fcb_source::CaptureRequest;
use franken_markdown::highlight::{Span, Tok, highlight_into};
use super::{CatalogPath, ImportFact, ImportKind, ImportLanguage, ImportResolution,
    ImportResolutionKind, MAX_IMPORT_RESOLUTION_PATH_BYTES, valid_source_path};
use super::super::{ImportError, MAX_IMPORT_SPECIFIER_BYTES, Terminal, check, reserve, terminals};

pub const MAX_PACKAGE_MANIFEST_SOURCE_BYTES: usize = 64 * 1024;
const MAX_DEPENDENCIES: usize = 256;
const MAX_MAPPINGS: usize = 128;
const MAX_WORKSPACE_PATTERNS: usize = 128;
const MAX_COMPONENTS: usize = 128;
const MAX_ANCESTORS: usize = 64;
const CONTEXT: &str = "javascript-package-context-unavailable";
const UNMODELED: &str = "javascript-package-unmodeled";
const BLOCKED: &str = "javascript-package-export-blocked";
const TARGET: &str = "javascript-package-target";
const FIELD: &str = "javascript-package-field-candidate";
const SUBPATH: &str = "javascript-package-subpath-candidate";

pub struct PackageManifestLocation<T> { pub target: T, path: CatalogPath }
impl<T> PackageManifestLocation<T> { pub fn path(&self) -> &[u8] { self.path.bytes() } }

/// The nearest catalogued manifest is a boundary, even when its capture is
/// unavailable or its metadata cannot be interpreted.
pub fn find_package_manifest<T>(source: &[u8], mut lookup: impl FnMut(&[u8]) -> Option<T>)
    -> Option<PackageManifestLocation<T>> {
    let mut path = CatalogPath::parent(source)?;
    for _ in 0..MAX_ANCESTORS {
        let parent = path.len;
        if !path.push(b"package.json") { return None; }
        if let Some(target) = lookup(path.bytes()) { return Some(PackageManifestLocation { target, path }); }
        path.len = parent;
        if parent == 0 { return None; }
        path.len = path.bytes().iter().rposition(|&byte| byte == b'/').unwrap_or(0);
    }
    None
}

#[derive(Clone, Copy)]
struct TextRange { start: usize, end: usize }
impl TextRange { fn text(self, source: &str) -> &str { &source[self.start..self.end] } }
#[derive(Clone, Copy)]
enum PackageLeaf { Literal(TextRange), Template(TextRange), Blocked, Unsupported }

/// Evaluate a conditional object in written order for each lexical load form.
/// None means this object had no active branch, so its parent can continue.
/// An explicit null, unsupported array or unknowable environment condition
/// instead settles the branch and precludes fallback to a different target.
#[derive(Clone, Copy, Default)]
struct PackageTarget { import: Option<PackageLeaf>, require: Option<PackageLeaf> }
impl PackageTarget {
    fn leaf(value: PackageLeaf) -> Self { Self { import: Some(value), require: Some(value) } }

    fn append_condition(&mut self, key: &str, child: Self) {
        let choose = |form: &str, branch: Option<PackageLeaf>| {
            if key == "default" || key == form { branch }
            else if matches!(key, "import" | "require") { None }
            else { branch.map(|_| PackageLeaf::Unsupported) }
        };
        self.import = self.import.or_else(|| choose("import", child.import));
        self.require = self.require.or_else(|| choose("require", child.require));
    }

    fn selected(self, kind: ImportKind) -> PackageLeaf {
        (if kind == ImportKind::JavaScriptRequire { self.require } else { self.import })
            .unwrap_or(PackageLeaf::Blocked)
    }
}
struct Mapping { name: TextRange, target: PackageTarget }
struct Dependency { name: TextRange, target: TextRange }

/// The exact local dependency manifest requested by captured metadata. The
/// target manifest must be captured independently; this is not a live read.
pub struct PackageDependencyLocation { path: CatalogPath }
impl PackageDependencyLocation { pub fn path(&self) -> &[u8] { self.path.bytes() } }

pub struct CapturedPackageManifest {
    path: CatalogPath, text: String, request: CaptureRequest,
    name: Option<TextRange>, dependencies: Vec<Dependency>, entries: Vec<PackageTarget>,
    exports_present: bool, export_root: Option<PackageTarget>,
    exports: Vec<Mapping>, imports_present: bool, imports: Vec<Mapping>,
    workspace_status: PackageWorkspaceStatus, workspaces: Vec<TextRange>,
    _lease: ResourceLease,
}
impl CapturedPackageManifest {
    /// Parse one complete UTF-8 capture. FMD owns lexical boundaries; the
    /// bounded JSON grammar interprets only the metadata fields documented
    /// above. Temporary lexer buffers and retained metadata share one managed
    /// admission, which shrinks after construction.
    pub fn build(path: &[u8], bytes: &[u8], request: CaptureRequest,
        budget: &ResourceBudget, allocation: ResourceAllocationId,
        mut canceled: impl FnMut() -> bool) -> Result<Self, ImportError> {
        if bytes.len() > MAX_PACKAGE_MANIFEST_SOURCE_BYTES { return Err(ImportError::SourceLimit); }
        if request.range().is_some() || !valid_source_path(path)
            || path.rsplit(|&byte| byte == b'/').next() != Some(b"package.json".as_slice()) {
            return Err(ImportError::InvalidEvidence);
        }
        check(&mut canceled)?;
        let text = std::str::from_utf8(bytes).map_err(|_| ImportError::UnsupportedEncoding)?;
        let path = copied_path(path).ok_or(ImportError::InvalidEvidence)?;
        let capacity = text.len().max(1);
        let fixed = size_of::<Self>() + MAX_DEPENDENCIES * size_of::<Dependency>()
            + 2 * MAX_MAPPINGS * size_of::<Mapping>() + 4 * size_of::<PackageTarget>()
            + (MAX_MAPPINGS + MAX_WORKSPACE_PATTERNS) * size_of::<TextRange>();
        let charge = capacity.checked_mul(128).and_then(|bytes| bytes.checked_add(fixed))
            .ok_or(ImportError::ResourceDenied)?;
        let lease = budget.try_reserve_managed(request.file().owner(), allocation, ByteLength::new(charge as u64))
            .map_err(|_| ImportError::ResourceDenied)?;
        let mut spans = reserve::<Span>(capacity)?;
        highlight_into("jsonc", text, &mut spans);
        if spans.capacity() > capacity { return Err(ImportError::ResourceDenied); }
        check(&mut canceled)?;
        let tokens = terminals(text, &spans, &mut canceled)?;
        validate_terminals(text, &tokens, &mut canceled)?;
        let mut owned = String::new();
        owned.try_reserve_exact(text.len()).map_err(|_| ImportError::ResourceDenied)?;
        if owned.capacity() > text.len() { return Err(ImportError::ResourceDenied); }
        owned.push_str(text);
        let mut manifest = Self {
            path, text: owned, request, name: None, dependencies: reserve(MAX_DEPENDENCIES)?,
            entries: reserve(4)?, exports_present: false, export_root: None,
            exports: reserve(MAX_MAPPINGS)?, imports_present: false, imports: reserve(MAX_MAPPINGS)?,
            workspace_status: PackageWorkspaceStatus::Absent, workspaces: reserve(MAX_WORKSPACE_PATTERNS)?,
            // The original lease was declared before the lexer buffers.
            // Keep it alive through parsing so an error or panic cannot
            // release admission before those earlier scratch buffers drop.
            _lease: lease.clone(),
        };
        grammar::parse(text, &tokens, &mut manifest, &mut canceled)?;
        drop(tokens); drop(spans);
        let retained = size_of::<Self>().checked_add(manifest.text.capacity())
            .and_then(|n| n.checked_add(manifest.dependencies.capacity() * size_of::<Dependency>()))
            .and_then(|n| n.checked_add(manifest.entries.capacity() * size_of::<PackageTarget>()))
            .and_then(|n| n.checked_add((manifest.exports.capacity() + manifest.imports.capacity()) * size_of::<Mapping>()))
            .and_then(|n| n.checked_add(manifest.workspaces.capacity() * size_of::<TextRange>()))
            .ok_or(ImportError::ResourceDenied)?;
        manifest._lease.reconcile(ByteLength::new(retained as u64))
            .map_err(|_| ImportError::ResourceDenied)?;
        check(&mut canceled)?;
        Ok(manifest)
    }

    pub fn path(&self) -> &[u8] { self.path.bytes() }
    pub const fn request(&self) -> CaptureRequest { self.request }
    pub fn source_len(&self) -> usize { self.text.len() }
    pub fn source_bytes(&self) -> &[u8] { self.text.as_bytes() }

    /// Only explicit file:/link: declarations name another local package.
    /// Conflicting declarations in dependencies/devDependencies/optionalDependencies
    /// are not assigned an invented priority.
    pub fn dependency(&self, source_path: &[u8], fact: &ImportFact) -> Option<PackageDependencyLocation> {
        if !is_package_import(source_path, fact) { return None; }
        let specifier = Specifier::parse(fact.destination())?;
        if specifier.private || self.is_self(specifier.name) { return None; }
        self.dependency_path(specifier.name).map(|path| PackageDependencyLocation { path })
    }
    fn is_self(&self, name: &str) -> bool {
        self.exports_present && self.name.is_some_and(|value| value.text(&self.text) == name)
    }
    fn declared_dependency(&self, name: &str) -> bool {
        self.dependencies.iter().any(|entry| entry.name.text(&self.text) == name)
    }
    fn dependency_path(&self, name: &str) -> Option<CatalogPath> {
        let mut chosen: Option<CatalogPath> = None;
        for dependency in &self.dependencies {
            if dependency.name.text(&self.text) != name { continue; }
            let value = dependency.target.text(&self.text);
            let value = value.strip_prefix("file:").or_else(|| value.strip_prefix("link:"))?;
            let mut path = join(self.path(), value, true)?;
            if !path.push(b"package.json") { return None; }
            if chosen.as_ref().is_some_and(|chosen| chosen.bytes() != path.bytes()) { return None; }
            chosen = Some(path);
        }
        chosen
    }
}

struct Specifier<'a> { private: bool, name: &'a str, subpath: Option<&'a str> }
impl<'a> Specifier<'a> {
    fn parse(value: &'a str) -> Option<Self> {
        if value.is_empty() || value.len() > MAX_IMPORT_SPECIFIER_BYTES
            || value.starts_with('.') || value.starts_with('/') { return None; }
        if value.starts_with('#') {
            return private_specifier(value).then_some(Self { private: true, name: value, subpath: None });
        }
        let scoped = value.starts_with('@');
        let plain = if scoped { &value[1..] } else { value };
        if !components(plain) { return None; }
        let boundary = if scoped {
            let first = plain.find('/')?;
            plain[first + 1..].find('/').map(|next| first + 1 + next + 1)
        } else { value.find('/') };
        Some(match boundary {
            Some(at) => Self { private: false, name: &value[..at], subpath: Some(&value[at + 1..]) },
            None => Self { private: false, name: value, subpath: None },
        })
    }
}
fn components(value: &str) -> bool {
    !value.is_empty() && value.split('/').count() <= MAX_COMPONENTS
        && value.split('/').all(|part| !matches!(part, "" | "." | "..")
            && part.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.')))
}
fn private_specifier(value: &str) -> bool {
    value.len() <= MAX_IMPORT_SPECIFIER_BYTES
        && value.strip_prefix('#').is_some_and(components)
}
fn package_name(value: &str) -> bool {
    Specifier::parse(value).is_some_and(|parsed| !parsed.private && parsed.subpath.is_none())
}

/// Match only lexical literal package imports; relative imports retain the
/// existing resolver and unqualified expressions remain unresolved.
pub fn is_package_import(source_path: &[u8], fact: &ImportFact) -> bool {
    valid_source_path(source_path)
        && matches!(ImportLanguage::from_path(source_path),
            Some(ImportLanguage::JavaScript | ImportLanguage::TypeScript | ImportLanguage::Jsx | ImportLanguage::Tsx))
        && matches!(fact.kind(), ImportKind::JavaScriptImport | ImportKind::JavaScriptExport
            | ImportKind::JavaScriptRequire | ImportKind::JavaScriptDynamicImport)
        && fact.resolution_allowed() && Specifier::parse(fact.destination()).is_some()
}

fn relative_target(value: &str, require_dot: bool) -> bool {
    if value.is_empty() || value.len() > MAX_IMPORT_SPECIFIER_BYTES
        || (require_dot && !value.starts_with("./")) { return false; }
    let value = value.strip_prefix("./").unwrap_or(value);
    valid_relative(value, false)
}
fn valid_relative(value: &str, parents: bool) -> bool {
    valid_components(value, parents, false)
}
fn valid_components(value: &str, parents: bool, template: bool) -> bool {
    !value.is_empty() && value.len() <= MAX_IMPORT_SPECIFIER_BYTES
        && !value.bytes().any(|byte| byte.is_ascii_control()
            || matches!(byte, b'\\' | b':' | b'%' | b'?' | b'#') || (byte == b'*' && !template))
        && value.split('/').count() <= MAX_COMPONENTS
        && value.split('/').all(|part| !part.is_empty() && !part.eq_ignore_ascii_case("node_modules")
            && (parents || !matches!(part, "." | "..")))
}
fn join(manifest: &[u8], value: &str, parents: bool) -> Option<CatalogPath> {
    let value = value.strip_prefix("./").unwrap_or(value);
    if !valid_relative(value, parents) { return None; }
    let mut path = CatalogPath::parent(manifest)?;
    for part in value.split('/') {
        match part {
            "." if parents => {}
            ".." if parents => {
                if path.len == 0 { return None; }
                path.len = path.bytes().iter().rposition(|&byte| byte == b'/').unwrap_or(0);
            }
            _ => if !path.push(part.as_bytes()) { return None; },
        }
    }
    Some(path)
}
fn copied_path(value: &[u8]) -> Option<CatalogPath> {
    let mut path = CatalogPath::parent(value)?;
    if path.push(value.rsplit(|&byte| byte == b'/').next()?) { Some(path) } else { None }
}
fn suffixed(path: &CatalogPath, end: usize, suffix: &[u8]) -> Option<CatalogPath> {
    let len = end.checked_add(suffix.len())?;
    if end > path.len || len > MAX_IMPORT_RESOLUTION_PATH_BYTES { return None; }
    let mut bytes = [0u8; MAX_IMPORT_RESOLUTION_PATH_BYTES];
    bytes[..end].copy_from_slice(&path.bytes()[..end]);
    bytes[end..len].copy_from_slice(suffix);
    copied_path(&bytes[..len])
}

struct Matches<T> { target: Option<T>, path: Option<CatalogPath>, ambiguous: bool }
impl<T: Copy + Eq> Matches<T> {
    fn new() -> Self { Self { target: None, path: None, ambiguous: false } }
    fn record(&mut self, path: CatalogPath, target: T) {
        if let Some(first) = self.path.as_ref() {
            if first.bytes() != path.bytes() || self.target != Some(target) { self.ambiguous = true; }
        } else { self.target = Some(target); self.path = Some(path); }
    }
    fn finish(self, basis: &'static str) -> ImportResolution<T> {
        if self.ambiguous { ImportResolution::without(ImportResolutionKind::Ambiguous, basis) }
        else if let Some(target) = self.target { ImportResolution::local(target, basis) }
        else { ImportResolution::without(ImportResolutionKind::Missing, basis) }
    }
}

const SOURCE_SUFFIXES: [&[u8]; 16] = [
    b".ts", b".tsx", b".js", b".jsx", b".mts", b".cts", b".mjs", b".cjs",
    b"/index.ts", b"/index.tsx", b"/index.js", b"/index.jsx",
    b"/index.mts", b"/index.cts", b"/index.mjs", b"/index.cjs",
];

fn candidates<T: Copy + Eq>(path: CatalogPath, typed: bool, extensionless: bool,
    matches: &mut Matches<T>, lookup: &mut impl FnMut(&[u8]) -> Option<T>) -> Result<(), ()> {
    if let Some(target) = lookup(path.bytes()) { matches.record(path, target); return Ok(()); }
    let file = path.file_name();
    if typed {
        let substitutions: Option<(&[u8], &[&[u8]])> = if file.ends_with(b".jsx") {
            Some((b".jsx", &[b".tsx"]))
        } else if file.ends_with(b".mjs") {
            Some((b".mjs", &[b".mts", b".d.mts"]))
        } else if file.ends_with(b".cjs") {
            Some((b".cjs", &[b".cts", b".d.cts"]))
        } else if file.ends_with(b".js") {
            Some((b".js", &[b".ts", b".tsx", b".d.ts"]))
        } else { None };
        if let Some((extension, replacements)) = substitutions {
            let end = path.len - extension.len();
            if replacements.iter().any(|suffix| end + suffix.len() > MAX_IMPORT_RESOLUTION_PATH_BYTES) { return Err(()); }
            for replacement in replacements {
                let candidate = suffixed(&path, end, replacement).ok_or(())?;
                if let Some(target) = lookup(candidate.bytes()) { matches.record(candidate, target); }
            }
            return Ok(());
        }
    }
    if !extensionless || file.contains(&b'.') { return Ok(()); }
    // Partial enumeration cannot establish uniqueness. Admit every spelling
    // before consulting the catalog for any extension/index alternative.
    if SOURCE_SUFFIXES.iter().any(|suffix| path.len + suffix.len() > MAX_IMPORT_RESOLUTION_PATH_BYTES) { return Err(()); }
    for suffix in SOURCE_SUFFIXES {
        let candidate = suffixed(&path, path.len, suffix).ok_or(())?;
        if let Some(target) = lookup(candidate.bytes()) { matches.record(candidate, target); }
    }
    Ok(())
}

/// Substitute raw UTF-8 bytes in a fixed-size buffer. A selected mapping never
/// consults the catalog until the complete expansion passes component validation.
fn mapped_path(manifest: &CapturedPackageManifest, target: PackageLeaf, capture: Option<&str>)
    -> Option<CatalogPath> {
    match target {
        PackageLeaf::Literal(value) => join(manifest.path(), value.text(&manifest.text), false),
        PackageLeaf::Template(value) => {
            let replacement = capture?.as_bytes();
            let mut bytes = [0u8; MAX_IMPORT_SPECIFIER_BYTES];
            let mut used = 0;
            for (index, piece) in value.text(&manifest.text).split('*').enumerate() {
                if index > 0 {
                    let end = used + replacement.len();
                    bytes.get_mut(used..end)?.copy_from_slice(replacement);
                    used = end;
                }
                let end = used + piece.len();
                bytes.get_mut(used..end)?.copy_from_slice(piece.as_bytes());
                used = end;
            }
            join(manifest.path(), std::str::from_utf8(&bytes[..used]).ok()?, false)
        }
        PackageLeaf::Blocked | PackageLeaf::Unsupported => None,
    }
}

fn selected_target<T: Copy + Eq>(manifest: &CapturedPackageManifest, target: PackageLeaf,
    capture: Option<&str>, typed: bool, lookup: &mut impl FnMut(&[u8]) -> Option<T>) -> ImportResolution<T> {
    if matches!(target, PackageLeaf::Blocked) {
        return ImportResolution::without(ImportResolutionKind::Unresolved, BLOCKED);
    }
    if capture.is_some_and(|part| !valid_relative(part, false)) {
        return ImportResolution::without(ImportResolutionKind::Unresolved, UNMODELED);
    }
    let Some(path) = mapped_path(manifest, target, capture) else {
        return ImportResolution::without(ImportResolutionKind::Unresolved, UNMODELED);
    };
    let mut matches = Matches::new();
    if candidates(path, typed, false, &mut matches, lookup).is_err() {
        return ImportResolution::without(ImportResolutionKind::Unresolved, UNMODELED);
    }
    matches.finish(TARGET)
}
fn mapping<T: Copy + Eq>(manifest: &CapturedPackageManifest, entries: &[Mapping], key: &str,
    kind: ImportKind, typed: bool, lookup: &mut impl FnMut(&[u8]) -> Option<T>) -> ImportResolution<T> {
    if let Some(entry) = entries.iter().find(|entry| entry.name.text(&manifest.text) == key) {
        return selected_target(manifest, entry.target.selected(kind), None, typed, lookup);
    }
    // Node subpath keys have exactly one star. Compare matching keys by
    // prefix length then total length, independently of declaration order.
    let best = entries.iter().filter_map(|entry| {
        let pattern = entry.name.text(&manifest.text);
        let (prefix, trailer) = pattern.split_once('*')?;
        if trailer.contains('*') { return None; }
        let capture = key.strip_prefix(prefix)?.strip_suffix(trailer)?;
        if capture.is_empty() { return None; }
        Some(((prefix.len(), pattern.len()), entry.target, capture))
    }).max_by_key(|(rank, _, _)| *rank);
    match best {
        Some((_, target, capture)) => selected_target(manifest, target.selected(kind), Some(capture), typed, lookup),
        None => ImportResolution::without(ImportResolutionKind::Unresolved, BLOCKED),
    }
}
fn package_target<T: Copy + Eq>(manifest: &CapturedPackageManifest, subpath: Option<&str>,
    kind: ImportKind, typed: bool, lookup: &mut impl FnMut(&[u8]) -> Option<T>) -> ImportResolution<T> {
    if manifest.exports_present {
        if let Some(root) = manifest.export_root {
            return if subpath.is_none() { selected_target(manifest, root.selected(kind), None, typed, lookup) }
                else { ImportResolution::without(ImportResolutionKind::Unresolved, BLOCKED) };
        }
        if let Some(subpath) = subpath {
            let mut key = [0u8; MAX_IMPORT_SPECIFIER_BYTES + 2];
            key[..2].copy_from_slice(b"./");
            key[2..subpath.len() + 2].copy_from_slice(subpath.as_bytes());
            // The prefix and original UTF-8 subpath preserve encoding.
            let key = std::str::from_utf8(&key[..subpath.len() + 2]).unwrap_or("");
            return mapping(manifest, &manifest.exports, key, kind, typed, lookup);
        }
        return mapping(manifest, &manifest.exports, ".", kind, typed, lookup);
    }
    let mut matches = Matches::new();
    if let Some(subpath) = subpath {
        let Some(path) = join(manifest.path(), subpath, false) else {
            return ImportResolution::without(ImportResolutionKind::Unresolved, UNMODELED);
        };
        if candidates(path, typed, true, &mut matches, lookup).is_err() {
            return ImportResolution::without(ImportResolutionKind::Unresolved, UNMODELED);
        }
        return matches.finish(SUBPATH);
    }
    if manifest.entries.is_empty() {
        let Some(path) = join(manifest.path(), "index", false) else {
            return ImportResolution::without(ImportResolutionKind::Unresolved, UNMODELED);
        };
        if candidates(path, typed, true, &mut matches, lookup).is_err() {
            return ImportResolution::without(ImportResolutionKind::Unresolved, UNMODELED);
        }
    } else {
        for entry in &manifest.entries {
            let PackageLeaf::Literal(value) = entry.selected(kind) else {
                return ImportResolution::without(ImportResolutionKind::Unresolved, UNMODELED);
            };
            let Some(path) = join(manifest.path(), value.text(&manifest.text), false) else {
                return ImportResolution::without(ImportResolutionKind::Unresolved, UNMODELED);
            };
            if candidates(path, typed, true, &mut matches, lookup).is_err() {
                return ImportResolution::without(ImportResolutionKind::Unresolved, UNMODELED);
            }
        }
    }
    matches.finish(FIELD)
}

/// Resolve finite package navigation using only the supplied captures and
/// catalog. TypeScript paths/baseUrl must be attempted before this resolver;
/// callers may fall through only for an unmatched External result.
pub fn resolve_package_import<T: Copy + Eq>(
    source_path: &[u8], fact: &ImportFact,
    manifest: Option<&CapturedPackageManifest>, dependency: Option<&CapturedPackageManifest>,
    mut exists: impl FnMut(&[u8]) -> bool, mut lookup: impl FnMut(&[u8]) -> Option<T>,
) -> ImportResolution<T> {
    if !is_package_import(source_path, fact) {
        return super::resolve_import(source_path, fact, lookup);
    }
    let Some(specifier) = Specifier::parse(fact.destination()) else {
        return ImportResolution::without(ImportResolutionKind::Unresolved, UNMODELED);
    };
    let Some(nearest) = find_package_manifest(source_path, |path| exists(path).then_some(())) else {
        return if manifest.is_some() || specifier.private {
            ImportResolution::without(ImportResolutionKind::Unresolved, CONTEXT)
        } else { ImportResolution::without(ImportResolutionKind::External, "external-specifier") };
    };
    let Some(manifest) = manifest.filter(|manifest| manifest.path() == nearest.path()) else {
        return ImportResolution::without(ImportResolutionKind::Unresolved, CONTEXT);
    };
    let typed = matches!(ImportLanguage::from_path(source_path), Some(ImportLanguage::TypeScript | ImportLanguage::Tsx));
    if specifier.private {
        return if manifest.imports_present { mapping(manifest, &manifest.imports, specifier.name, fact.kind(), typed, &mut lookup) }
            else { ImportResolution::without(ImportResolutionKind::Unresolved, BLOCKED) };
    }
    if manifest.is_self(specifier.name) { return package_target(manifest, specifier.subpath, fact.kind(), typed, &mut lookup); }
    if !manifest.declared_dependency(specifier.name) {
        return ImportResolution::without(ImportResolutionKind::External, "external-specifier");
    }
    let Some(expected) = manifest.dependency_path(specifier.name) else {
        return ImportResolution::without(ImportResolutionKind::Unresolved, UNMODELED);
    };
    let Some(dependency) = dependency.filter(|dependency| dependency.path() == expected.bytes()
        && dependency.request.file().owner() == manifest.request.file().owner() && exists(dependency.path())) else {
        return ImportResolution::without(ImportResolutionKind::Unresolved, CONTEXT);
    };
    package_target(dependency, specifier.subpath, fact.kind(), typed, &mut lookup)
}

/// Validate FMD string boundaries and the complete JSON token coverage.
/// Comments and non-JSON whitespace cannot disappear between terminals.
fn validate_terminals(text: &str, tokens: &[Terminal], canceled: &mut impl FnMut() -> bool)
    -> Result<(), ImportError> {
    let mut previous = 0;
    for token in tokens {
        check(canceled)?;
        if token.start < previous || token.end <= token.start || token.end > text.len()
            || !text.is_char_boundary(token.start) || !text.is_char_boundary(token.end)
            || !text.as_bytes()[previous..token.start].iter().all(|byte| matches!(*byte, b' ' | b'\t' | b'\r' | b'\n')) {
            return Err(ImportError::InvalidEvidence);
        }
        if token.kind == Tok::Str && !json_string(token.text(text).as_bytes()) {
            return Err(ImportError::InvalidEvidence);
        }
        previous = token.end;
    }
    if !text.as_bytes()[previous..].iter().all(|byte| matches!(*byte, b' ' | b'\t' | b'\r' | b'\n')) {
        return Err(ImportError::InvalidEvidence);
    }
    Ok(())
}
fn json_string(bytes: &[u8]) -> bool {
    if bytes.len() < 2 || bytes.first() != Some(&b'"') || bytes.last() != Some(&b'"') { return false; }
    let end = bytes.len() - 1;
    let mut at = 1;
    while at < end {
        match bytes[at] {
            b'"' | 0..=0x1f => return false,
            b'\\' => {
                at += 1;
                if at >= end { return false; }
                match bytes[at] {
                    b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => {}
                    b'u' => {
                        if at + 4 >= end || !bytes[at + 1..at + 5].iter().all(u8::is_ascii_hexdigit) { return false; }
                        at += 4;
                    }
                    _ => return false,
                }
            }
            _ => {}
        }
        at += 1;
    }
    true
}
