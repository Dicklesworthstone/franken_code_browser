#![forbid(unsafe_code)]

//! Finite TypeScript alias navigation from exact captured configuration files.
//! FrankenMarkdown supplies JSONC string/comment boundaries. This module owns
//! only a bounded configuration grammar and closed-catalog filename policy.
//! Relative extends chains use only explicitly supplied captured metadata. It
//! does not execute tooling, infer compiler inclusion, inspect packages, or
//! establish compiler binding. Explicit baseUrl roots are a legacy
//! filename convention; compiler-version-specific resolution is not inferred.

mod grammar;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod inheritance_tests;

use std::mem::size_of;
use fcb_core::{ByteLength, ResourceAllocationId, ResourceBudget, ResourceLease};
use fcb_source::CaptureRequest;
use franken_markdown::highlight::{Span, Tok, highlight_into};
use super::{CatalogPath, ImportFact, ImportKind, ImportLanguage, ImportResolution,
    ImportResolutionKind, MAX_IMPORT_RESOLUTION_PATH_BYTES, candidates,
    typescript_source_candidate, valid_source_path};
use super::super::{ImportError, MAX_IMPORT_SPECIFIER_BYTES, Terminal, check, reserve, terminals};

pub const MAX_TYPESCRIPT_CONFIG_SOURCE_BYTES: usize = 64 * 1024;
pub const MAX_TYPESCRIPT_CONFIG_CHAIN_FILES: usize = 8;
pub const MAX_TYPESCRIPT_CONFIG_CHAIN_BYTES: usize = 256 * 1024;
const MAX_MAPPINGS: usize = 128;
const MAX_TARGETS: usize = 16;
const MAX_COMPONENTS: usize = 128;
const MAX_ANCESTORS: usize = 64;
const CONTEXT: &str = "typescript-config-context-unavailable";

pub struct TypeScriptConfigLocation<T> { pub target: T, path: CatalogPath }
impl<T> TypeScriptConfigLocation<T> {
    pub fn path(&self) -> &[u8] { self.path.bytes() }
}

/// The nearest catalogued tsconfig.json is a boundary even when its bytes are
/// unavailable or unsupported. No live filesystem lookup or parent fallback.
pub fn find_typescript_config<T>(source: &[u8], mut lookup: impl FnMut(&[u8]) -> Option<T>)
    -> Option<TypeScriptConfigLocation<T>> {
    let mut path = CatalogPath::parent(source)?;
    for _ in 0..MAX_ANCESTORS {
        let parent = path.len;
        if !path.push(b"tsconfig.json") { return None; }
        if let Some(target) = lookup(path.bytes()) {
            return Some(TypeScriptConfigLocation { target, path });
        }
        path.len = parent;
        if parent == 0 { return None; }
        path.len = path.bytes().iter().rposition(|&byte| byte == b'/').unwrap_or(0);
    }
    None
}

#[derive(Clone, Copy)]
struct TextRange { start: usize, end: usize }
impl TextRange {
    fn text(self, text: &str) -> &str { &text[self.start..self.end] }
}
struct Mapping { pattern: TextRange, targets: Vec<TextRange> }

/// Owns the admitted metadata so archive callers can release source pages
/// before resolving imports. The CaptureRequest still names the exact source.
pub struct CapturedTypeScriptConfig {
    path: CatalogPath, text: String, request: CaptureRequest,
    base_url: Option<TextRange>, mappings: Vec<Mapping>, paths_present: bool,
    extends: Option<TextRange>, base: Option<Box<Self>>, _lease: ResourceLease,
}
impl CapturedTypeScriptConfig {
    /// Recognize unescaped UTF-8 JSONC strings, comments, trailing commas,
    /// compilerOptions.baseUrl and exact/single-wildcard paths. Unrelated JSON
    /// values are bounded and validated. A single relative extends string is
    /// parsed but cannot resolve imports until with_base() supplies its complete
    /// captured ancestry. Escaped strings, package/array extends, duplicate
    /// relevant fields, unsupported paths and malformed input refuse the capture.
    /// Ancestors may have any literal filename; the import resolver still
    /// requires the nearest catalogued tsconfig.json as the entry point.
    pub fn build(path: &[u8], source: &[u8], request: CaptureRequest,
        budget: &ResourceBudget, allocation: ResourceAllocationId, mut canceled: impl FnMut() -> bool)
        -> Result<Self, ImportError> {
        if source.len() > MAX_TYPESCRIPT_CONFIG_SOURCE_BYTES { return Err(ImportError::SourceLimit); }
        if request.range().is_some() || !valid_source_path(path) {
            return Err(ImportError::InvalidEvidence);
        }
        check(&mut canceled)?;
        let text = std::str::from_utf8(source).map_err(|_| ImportError::UnsupportedEncoding)?;
        let charge = source.len().max(1).checked_mul(128)
            .and_then(|n| n.checked_add(MAX_MAPPINGS * (size_of::<Mapping>() + MAX_TARGETS * size_of::<TextRange>())))
            .and_then(|n| n.checked_add(size_of::<Self>() + 16 * 1024))
            .ok_or(ImportError::ResourceDenied)?;
        let lease = budget.try_reserve_managed(request.file().owner(), allocation, ByteLength::new(charge as u64))
            .map_err(|_| ImportError::ResourceDenied)?;
        let mut spans = reserve::<Span>(text.len().max(1))?;
        highlight_into("jsonc", text, &mut spans);
        if spans.capacity() > text.len().max(1) { return Err(ImportError::ResourceDenied); }
        for span in &spans {
            check(&mut canceled)?;
            let word = text.get(span.start..span.end).ok_or(ImportError::InvalidEvidence)?;
            if span.kind == Tok::Str {
                let bytes = word.as_bytes();
                if bytes.len() < 2 || bytes.first() != Some(&b'"') || bytes.last() != Some(&b'"')
                    || word[1..word.len() - 1].contains(['"', '\\'])
                    || word.chars().any(char::is_control) {
                    return Err(ImportError::UnsupportedLexicalContext);
                }
            } else if span.kind == Tok::Comment {
                if word.starts_with("/*") && !word.ends_with("*/") {
                    return Err(ImportError::UnsupportedLexicalContext);
                }
            } else if word.chars().any(|c| (c.is_whitespace() || c.is_control())
                && !matches!(c, ' ' | '\t' | '\r' | '\n')) {
                return Err(ImportError::InvalidEvidence);
            }
        }
        let tokens = terminals(text, &spans, &mut canceled)?;
        let mut owned = String::new();
        owned.try_reserve_exact(text.len()).map_err(|_| ImportError::ResourceDenied)?;
        if owned.capacity() > text.len() { return Err(ImportError::ResourceDenied); }
        owned.push_str(text);
        let config_path = config_path(path).ok_or(ImportError::InvalidEvidence)?;
        let mut config = Self { path: config_path, text: owned, request, base_url: None,
            mappings: reserve(MAX_MAPPINGS)?, paths_present: false, extends: None, base: None, _lease: lease };
        grammar::parse(text, &tokens, &mut config, &mut canceled)?;
        // A baseUrl is relative to the file declaring it even when inherited.
        // Paths may depend on an inherited baseUrl and are checked only after
        // that ancestry is complete; pending options never authorize a target.
        let root = CatalogPath::parent(config.path()).ok_or(ImportError::InvalidEvidence)?;
        if config.base_url.is_some_and(|value| directory(&root, value.text(&config.text).as_bytes()).is_none()) {
            return Err(ImportError::InvalidEvidence);
        }
        if config.extends.is_none() { config.validate_targets(&mut canceled)?; }
        drop(tokens); drop(spans);
        let retained = size_of::<Self>().checked_add(config.text.capacity())
            .and_then(|n| n.checked_add(config.mappings.capacity() * size_of::<Mapping>()))
            .and_then(|n| config.mappings.iter().try_fold(n, |sum, entry|
                sum.checked_add(entry.targets.capacity() * size_of::<TextRange>())))
            .ok_or(ImportError::ResourceDenied)?;
        config._lease.reconcile(ByteLength::new(retained as u64)).map_err(|_| ImportError::ResourceDenied)?;
        check(&mut canceled)?;
        Ok(config)
    }
    pub fn path(&self) -> &[u8] { self.path.bytes() }
    pub const fn request(&self) -> CaptureRequest { self.request }
    pub fn source_bytes(&self) -> &[u8] { self.text.as_bytes() }
    pub fn source_len(&self) -> usize { self.text.len() }
    pub fn extends(&self) -> Option<&str> { self.extends.map(|value| value.text(&self.text)) }
    pub fn base(&self) -> Option<&Self> { self.base.as_deref() }
    pub fn chain_files(&self) -> usize { 1 + self.base().map_or(0, Self::chain_files) }
    pub fn chain_source_bytes(&self) -> usize { self.source_len() + self.base().map_or(0, Self::chain_source_bytes) }

    /// Find a relative parent in the same catalog, exact spelling first and
    /// then a .json suffix. A known unavailable exact file is still a boundary.
    /// This does not load bytes or consult parent-directory/project fallbacks.
    pub fn find_base<T>(&self, mut lookup: impl FnMut(&[u8]) -> Option<T>)
        -> Option<TypeScriptConfigLocation<T>> {
        let mut path = self.base_path()?;
        if let Some(target) = lookup(path.bytes()) { return Some(TypeScriptConfigLocation { target, path }); }
        if path.bytes().ends_with(b".json") || !append_json(&mut path) { return None; }
        lookup(path.bytes()).map(|target| TypeScriptConfigLocation { target, path })
    }

    /// Attach one already-complete captured parent, retaining its source and
    /// allocation leases. Child paths replace the whole inherited paths table,
    /// including an empty table; baseUrl is inherited independently. The caller
    /// must use find_base() in its closed catalog; resolution rechecks that
    /// relationship so a .json fallback cannot hide an existing exact file.
    pub fn with_base(mut self, base: Self, mut canceled: impl FnMut() -> bool) -> Result<Self, ImportError> {
        check(&mut canceled)?;
        if self.base.is_some() || !base.inheritance_complete()
            || self.request.file().owner() != base.request.file().owner() {
            return Err(ImportError::InvalidEvidence);
        }
        let mut path = self.base_path().ok_or(ImportError::InvalidEvidence)?;
        if path.bytes() != base.path() && (path.bytes().ends_with(b".json")
            || !append_json(&mut path) || path.bytes() != base.path()) {
            return Err(ImportError::InvalidEvidence);
        }
        if base.chain_files() >= MAX_TYPESCRIPT_CONFIG_CHAIN_FILES
            || self.source_len() > MAX_TYPESCRIPT_CONFIG_CHAIN_BYTES.saturating_sub(base.chain_source_bytes()) {
            return Err(ImportError::SourceLimit);
        }
        let mut ancestor = Some(&base);
        while let Some(config) = ancestor {
            check(&mut canceled)?;
            if config.path() == self.path() { return Err(ImportError::InvalidEvidence); }
            ancestor = config.base();
        }
        self.base = Some(Box::new(base));
        self.validate_targets(&mut canceled)?;
        Ok(self)
    }

    fn base_path(&self) -> Option<CatalogPath> {
        let root = CatalogPath::parent(self.path())?;
        directory(&root, self.extends()?.as_bytes()).filter(|path| path.len != 0)
    }
    fn inheritance_complete(&self) -> bool {
        match (self.extends, self.base()) {
            (None, None) => true,
            (Some(_), Some(base)) => base.inheritance_complete(),
            _ => false,
        }
    }
    fn mappings_config(&self) -> &Self {
        if self.paths_present { self } else { self.base().map_or(self, Self::mappings_config) }
    }
    fn base_url_path(&self) -> Option<CatalogPath> {
        let mut current = self;
        loop {
            if let Some(value) = current.base_url {
                return directory(&CatalogPath::parent(current.path())?, value.text(&current.text).as_bytes());
            }
            current = current.base()?;
        }
    }
    fn mappings_base(&self) -> Option<CatalogPath> {
        self.base_url_path().or_else(|| CatalogPath::parent(self.mappings_config().path()))
    }
    fn validate_targets(&self, canceled: &mut impl FnMut() -> bool) -> Result<(), ImportError> {
        let base = self.mappings_base().ok_or(ImportError::InvalidEvidence)?;
        let config = self.mappings_config();
        for mapping in &config.mappings {
            check(canceled)?;
            for target in &mapping.targets {
                if template_path(&base, target.text(&config.text), "fcb-wildcard").is_none() {
                    return Err(ImportError::InvalidEvidence);
                }
            }
        }
        Ok(())
    }
}

fn config_path(path: &[u8]) -> Option<CatalogPath> {
    let mut result = CatalogPath::parent(path)?;
    if result.push(path.rsplit(|&byte| byte == b'/').next()?) { Some(result) } else { None }
}

fn append_json(path: &mut CatalogPath) -> bool {
    let Some(end) = path.len.checked_add(5).filter(|&end| end <= MAX_IMPORT_RESOLUTION_PATH_BYTES) else { return false; };
    path.data[path.len..end].copy_from_slice(b".json");
    path.len = end;
    true
}

/// Only literal bare imports in TypeScript-family captures request metadata.
pub fn is_typescript_config_import(source: &[u8], fact: &ImportFact) -> bool {
    valid_source_path(source)
        && matches!(ImportLanguage::from_path(source), Some(ImportLanguage::TypeScript | ImportLanguage::Tsx))
        && matches!(fact.kind(), ImportKind::JavaScriptImport | ImportKind::JavaScriptExport
            | ImportKind::JavaScriptRequire | ImportKind::JavaScriptDynamicImport)
        && fact.resolution_allowed() && bare_specifier(fact.destination(), false)
}

fn bare_specifier(value: &str, wildcard: bool) -> bool {
    !value.is_empty() && value.len() <= MAX_IMPORT_SPECIFIER_BYTES
        && !value.starts_with('/') && !value.starts_with("./") && !value.starts_with("../")
        && !value.ends_with('/') && !value.chars().any(|c| c.is_control() || matches!(c, '\\' | ':' | '?' | '#' | '%'))
        && value.bytes().filter(|&b| b == b'*').count() <= usize::from(wildcard)
        && value.split('/').all(|part| !part.is_empty() && !matches!(part, "." | ".."))
}

fn relative_value(value: &str, wildcard: bool, allow_empty: bool) -> bool {
    (allow_empty || !value.is_empty()) && value.len() <= MAX_IMPORT_SPECIFIER_BYTES
        && !value.starts_with('/') && !value.contains("${")
        && !value.chars().any(|c| c.is_control() || matches!(c, '\\' | ':' | '?' | '#' | '%'))
        && value.bytes().filter(|&b| b == b'*').count() <= usize::from(wildcard)
        && value.split('/').count() <= MAX_COMPONENTS
}

/// Normalize relative metadata components within the catalog root. Raw native
/// bytes in the config's parent are copied without lossy decoding.
fn directory(base: &CatalogPath, value: &[u8]) -> Option<CatalogPath> {
    if value.starts_with(b"/") || value.split(|&b| b == b'/').count() > MAX_COMPONENTS { return None; }
    let mut path = CatalogPath { data: base.data, len: base.len };
    let mut parts = value.split(|&b| b == b'/').peekable();
    while let Some(part) = parts.next() {
        match part {
            b"" if parts.peek().is_none() => {},
            b"" => return None,
            b"." => {},
            b".." => {
                if path.len == 0 { return None; }
                path.len = path.bytes().iter().rposition(|&b| b == b'/').unwrap_or(0);
            }
            part => if !path.push(part) { return None; },
        }
    }
    Some(path)
}

fn template_path(base: &CatalogPath, template: &str, substitution: &str) -> Option<CatalogPath> {
    let Some(star) = template.find('*') else { return directory(base, template.as_bytes()); };
    let suffix = &template[star + 1..];
    let len = star.checked_add(substitution.len())?.checked_add(suffix.len())?;
    if len > MAX_IMPORT_RESOLUTION_PATH_BYTES { return None; }
    let mut expanded = [0u8; MAX_IMPORT_RESOLUTION_PATH_BYTES];
    expanded[..star].copy_from_slice(&template.as_bytes()[..star]);
    expanded[star..star + substitution.len()].copy_from_slice(substitution.as_bytes());
    expanded[star + substitution.len()..len].copy_from_slice(suffix.as_bytes());
    directory(base, &expanded[..len])
}

fn matched<'a>(pattern: &str, destination: &'a str) -> Option<(bool, usize, &'a str)> {
    match pattern.find('*') {
        None => (pattern == destination).then_some((true, pattern.len(), "")),
        Some(star) => {
            let prefix = &pattern[..star]; let suffix = &pattern[star + 1..];
            let rest = destination.strip_prefix(prefix)?.strip_suffix(suffix)?;
            Some((false, prefix.len(), rest))
        }
    }
}

const SOURCE_SUFFIXES: [&[u8]; 18] = [
    b".ts", b".tsx", b".mts", b".cts", b".d.ts", b".js", b".jsx", b".mjs", b".cjs",
    b"/index.ts", b"/index.tsx", b"/index.mts", b"/index.cts", b"/index.d.ts",
    b"/index.js", b"/index.jsx", b"/index.mjs", b"/index.cjs",
];

fn source_candidate<T: Copy + Eq>(mut path: CatalogPath, lookup: &mut impl FnMut(&[u8]) -> Option<T>)
    -> ImportResolution<T> {
    if path.len == 0 { return ImportResolution::without(ImportResolutionKind::Unresolved, "unsupported-specifier"); }
    if let Some(target) = lookup(path.bytes()) {
        return ImportResolution::local(target, "typescript-config-path-candidate");
    }
    if let Some(result) = typescript_source_candidate(&mut path, lookup) { return result; }
    if path.file_name().contains(&b'.') {
        return ImportResolution::without(ImportResolutionKind::Missing, "no-catalog-target");
    }
    candidates(&mut path, &SOURCE_SUFFIXES, "typescript-config-path-candidate", lookup)
}

/// The supplied metadata must still be the nearest catalog boundary. A matched
/// alias uses exact-key then longest-prefix selection. Tied patterns and more
/// than one successful mapping alternative remain ambiguous; no compiler-order
/// preference is inferred. Every final destination comes from the closed lookup.
pub fn resolve_typescript_import<T: Copy + Eq>(source: &[u8], fact: &ImportFact,
    config: Option<&CapturedTypeScriptConfig>, mut lookup: impl FnMut(&[u8]) -> Option<T>)
    -> ImportResolution<T> {
    use ImportResolutionKind::{Ambiguous, External, Missing, Unresolved};
    if !is_typescript_config_import(source, fact) {
        return super::resolve_import(source, fact, lookup);
    }
    let Some(config) = config else { return ImportResolution::without(Unresolved, CONTEXT); };
    if !config.inheritance_complete()
        || find_typescript_config(source, &mut lookup).is_none_or(|found| found.path() != config.path()) {
        return ImportResolution::without(Unresolved, CONTEXT);
    }
    let mut current = config;
    while let Some(parent) = current.base() {
        if current.find_base(&mut lookup).is_none_or(|found| found.path() != parent.path()) {
            return ImportResolution::without(Unresolved, CONTEXT);
        }
        current = parent;
    }
    let base = match config.mappings_base() {
        Some(path) => path, None => return ImportResolution::without(Unresolved, CONTEXT),
    };
    let mappings_config = config.mappings_config();
    let mut selected: Option<(&Mapping, (bool, usize), &str)> = None;
    let mut tied = false;
    for mapping in &mappings_config.mappings {
        if let Some((exact, prefix, substitution)) = matched(mapping.pattern.text(&mappings_config.text), fact.destination()) {
            let rank = (exact, prefix);
            match selected {
                Some((_, best, _)) if rank < best => {},
                Some((_, best, _)) if rank == best => tied = true,
                _ => { selected = Some((mapping, rank, substitution)); tied = false; },
            }
        }
    }
    if tied { return ImportResolution::without(Ambiguous, "typescript-config-pattern-ambiguous"); }
    if let Some((mapping, _, substitution)) = selected {
        let mut found = None;
        for target in &mapping.targets {
            let Some(path) = template_path(&base, target.text(&mappings_config.text), substitution) else {
                return ImportResolution::without(Unresolved, "unsupported-specifier");
            };
            let result = source_candidate(path, &mut lookup);
            match result.kind {
                Ambiguous | Unresolved => return result,
                ImportResolutionKind::Local => {
                    if found.is_some() { return ImportResolution::without(Ambiguous, "ambiguous-catalog-target"); }
                    found = result.target;
                }
                _ => {},
            }
        }
        return match found {
            Some(target) => ImportResolution::local(target, "typescript-config-path-candidate"),
            None => ImportResolution::without(Missing, "no-catalog-target"),
        };
    }
    if config.base_url_path().is_some() {
        let Some(path) = directory(&base, fact.destination().as_bytes()) else {
            return ImportResolution::without(Unresolved, "unsupported-specifier");
        };
        let result = source_candidate(path, &mut lookup);
        return match result.kind {
            ImportResolutionKind::Local => ImportResolution { basis: "typescript-base-url-candidate", ..result },
            Missing => ImportResolution::without(External, "external-specifier"),
            _ => result,
        };
    }
    ImportResolution::without(External, "external-specifier")
}
