#![forbid(unsafe_code)]

//! Bounded lexical import evidence from one exact capture (FCB-048.A).
//!
//! FrankenMarkdown owns string/comment/keyword classification. This module
//! consumes its validated byte spans and recognizes a small source-specific
//! statement grammar: Rust modules, use trees and literal file inclusions, JS/TS static import/export-from and
//! literal require/import() expressions, Python import/from statements,
//! C/C++ literal include directives, Go package imports and Java imports.
//! It is not a compiler, build graph, package resolver, or replacement lexer.
//! Every result remains lexical evidence; closed-catalog navigation is explicit.
//! UTF-8/UTF-16 decoding and evidence conversion use the common source map.

#[cfg(test)]
mod mapping_tests;

mod javascript;
mod python;
mod cpp;
mod resolve;
mod rust;
mod rust_include;
mod go;
mod java;
pub mod graph;
pub use resolve::{resolve_import, ImportResolution, ImportResolutionKind, MAX_IMPORT_RESOLUTION_PATH_BYTES};
pub use resolve::{CapturedPackageManifest, PackageManifestLocation, PackageDependencyLocation,
    PackageWorkspaceStatus, find_package_manifest, find_parent_package_manifest, is_package_import,
    resolve_package_import, resolve_package_workspace_import, MAX_PACKAGE_MANIFEST_SOURCE_BYTES,
    MAX_PACKAGE_WORKSPACE_CANDIDATES, MAX_PACKAGE_WORKSPACE_ANCESTORS, MAX_PACKAGE_WORKSPACE_BYTES};
pub use resolve::{CapturedTypeScriptConfig, TypeScriptConfigLocation,
    find_typescript_config, is_typescript_config_import, resolve_typescript_import,
    MAX_TYPESCRIPT_CONFIG_SOURCE_BYTES, MAX_TYPESCRIPT_CONFIG_CHAIN_FILES, MAX_TYPESCRIPT_CONFIG_CHAIN_BYTES};
pub use resolve::{CapturedCargoManifest, CargoManifestLocation, CargoDependencyLocation,
    find_cargo_manifest, find_cargo_workspace_manifest, is_rust_dependency_import,
    resolve_rust_dependency_import, resolve_rust_dependency_import_with_workspace,
    MAX_CARGO_MANIFEST_SOURCE_BYTES};
pub use resolve::{CapturedGoModule, GoModuleLocation, find_go_module, go_package_source,
    resolve_go_import, MAX_GO_MODULE_SOURCE_BYTES};

use std::mem::size_of;
use fcb_core::{ByteLength, ByteRange, FileId,
    QueryGeneration, ResourceAllocationId, ResourceBudget, ResourceLease, SourceRevision};
use fcb_source::{CaptureRequest, DetectedEncoding, detect_encoding};
use crate::source_map::{SourceMap, SourceMapError};
use franken_markdown::highlight::{self, Span, Tok};

pub const MAX_IMPORT_SOURCE_BYTES: usize = 1024 * 1024;
pub const MAX_IMPORT_ITEMS: usize = 4096;
pub const MAX_IMPORT_SPECIFIER_BYTES: usize = 1024;
const MAX_STATEMENT_TERMINALS: usize = 1024;
const MAX_STATEMENT_BYTES: usize = 16 * 1024;
pub const IMPORT_EXTRACTOR: &str = "franken-markdown-d6fbd1d5/import-statements-v10";
pub const IMPORT_POLICY: &str = "rust-inline-modules-file-includes-use-tree-js-literal-loads-python-cpp-go-java-v10";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImportLanguage { Rust, JavaScript, TypeScript, Jsx, Tsx, Python, Cpp, Go, Java }
impl ImportLanguage {
    pub const fn name(self) -> &'static str {
        match self { Self::Rust => "rust", Self::JavaScript => "javascript", Self::TypeScript => "typescript",
            Self::Jsx => "jsx", Self::Tsx => "tsx", Self::Python => "python", Self::Cpp => "cpp", Self::Go => "go",
            Self::Java => "java" }
    }
    pub fn from_path(path: &[u8]) -> Option<Self> {
        let file = path.rsplit(|&byte| byte == b'/').next()?;
        let suffix = file.get(file.iter().rposition(|&byte| byte == b'.')? + 1..)?;
        if suffix.len() > 4 { return None; }
        let mut lower = [0u8; 4];
        for (to, &from) in lower.iter_mut().zip(suffix) { *to = from.to_ascii_lowercase(); }
        match &lower[..suffix.len()] {
            b"rs" => Some(Self::Rust), b"js" | b"mjs" | b"cjs" => Some(Self::JavaScript),
            b"ts" | b"mts" | b"cts" => Some(Self::TypeScript), b"jsx" => Some(Self::Jsx), b"tsx" => Some(Self::Tsx),
            b"py" | b"pyi" => Some(Self::Python), b"go" => Some(Self::Go), b"java" => Some(Self::Java),
            b"c" | b"h" | b"cc" | b"cpp" | b"cxx" | b"c++" | b"hh" | b"hpp" | b"hxx"
                | b"ipp" | b"tpp" | b"inl" | b"ixx" => Some(Self::Cpp),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImportKind { RustModule, RustPathModule, RustUse, RustInclude, RustIncludeStr, RustIncludeBytes, JavaScriptImport, JavaScriptExport,
    JavaScriptRequire, JavaScriptDynamicImport, PythonImport, PythonFrom,
    CppQuotedInclude, CppAngleInclude, CppComputedInclude, GoImport, JavaImport, JavaStaticImport }
impl ImportKind {
    pub const fn name(self) -> &'static str {
        match self { Self::RustModule => "rust-module", Self::RustPathModule => "rust-path-module",
            Self::RustUse => "rust-use", Self::RustInclude => "rust-include",
            Self::RustIncludeStr => "rust-include-str", Self::RustIncludeBytes => "rust-include-bytes",
            Self::JavaScriptImport => "javascript-import", Self::JavaScriptExport => "javascript-export",
            Self::JavaScriptRequire => "javascript-require", Self::JavaScriptDynamicImport => "javascript-dynamic-import",
            Self::PythonImport => "python-import", Self::PythonFrom => "python-from",
            Self::CppQuotedInclude => "cpp-quoted-include", Self::CppAngleInclude => "cpp-angle-include",
            Self::CppComputedInclude => "cpp-computed-include", Self::GoImport => "go-import",
            Self::JavaImport => "java-import", Self::JavaStaticImport => "java-static-import" }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImportError {
    SourceLimit, InvalidLimits, UnsupportedEncoding, UnsupportedLexicalContext, InvalidEvidence, ResourceDenied,
    Canceled, StaleSource, StaleQuery, OwnerMismatch, NotFound,
}
impl ImportError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::SourceLimit => "IMPORT_SOURCE_LIMIT", Self::InvalidLimits => "IMPORT_INVALID_LIMITS",
            Self::UnsupportedEncoding => "IMPORT_UNSUPPORTED_ENCODING", Self::InvalidEvidence => "IMPORT_INVALID_EVIDENCE",
            Self::UnsupportedLexicalContext => "IMPORT_UNSUPPORTED_LEXICAL_CONTEXT",
            Self::ResourceDenied => "IMPORT_RESOURCE_DENIED", Self::Canceled => "IMPORT_CANCELED",
            Self::StaleSource => "IMPORT_STALE_SOURCE", Self::StaleQuery => "IMPORT_STALE_QUERY",
            Self::OwnerMismatch => "IMPORT_OWNER_MISMATCH", Self::NotFound => "IMPORT_NOT_FOUND",
        }
    }
}
impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(self.code()) }
}
impl std::error::Error for ImportError {}

#[derive(Debug, Eq, PartialEq)]
pub struct ImportFact {
    id: u64, kind: ImportKind, destination: String, original_range: ByteRange,
    specifier_range: ByteRange, resolution_allowed: bool, rust_module_context: Option<String>,
}
impl ImportFact {
    pub const fn id(&self) -> u64 { self.id }
    pub const fn kind(&self) -> ImportKind { self.kind }
    /// Lexical destination under IMPORT_POLICY. Rust use trees produce one
    /// canonical path per leaf, omitting comments, whitespace and aliases;
    /// final `self` names its parent path. The exact specifier_range is the
    /// leaf spelling, while original_range preserves the whole use statement.
    /// Python dotted names omit
    /// inter-token whitespace/continuations. A bare-relative from import
    /// combines its explicit leading dots with each imported name; its exact
    /// specifier_range covers that name, and original_range retains the dots.
    /// Java names omit inter-token whitespace/comments and retain a terminal
    /// `.*`. The exact specifier span retains their original spelling. Java
    /// namespace wildcards and non-ASCII names remain evidence without a
    /// guessed file target.
    pub fn destination(&self) -> &str { &self.destination }
    pub const fn original_range(&self) -> ByteRange { self.original_range }
    pub const fn specifier_range(&self) -> ByteRange { self.specifier_range }
    pub const fn resolution_allowed(&self) -> bool { self.resolution_allowed }
    /// Proven named inline ancestors for conventional Rust mod/use candidates.
    /// An empty context is the source file's own module. Names retain their
    /// lexical spelling (including r#); source ranges and destination do not
    /// include this separate context. None withholds conventional navigation
    /// from unmodeled scopes and is also used by unrelated import kinds.
    pub fn rust_module_context(&self) -> Option<&str> { self.rust_module_context.as_deref() }
}
pub struct CapturedImports<'source> {
    source: &'source [u8], request: CaptureRequest, generation: QueryGeneration,
    language: ImportLanguage, facts: Vec<ImportFact>, seen: u64, diagnostics: usize,
    truncated: bool, _lease: ResourceLease,
}
impl<'source> CapturedImports<'source> {
    /// Worker operation; source, decoder, lexical terminals, output and cancellation
    /// are bounded. The upstream whole-block lexer receives at most 1 MiB original
    /// source and its admitted decoded expansion; no lexer runs on a UI callback.
    #[allow(clippy::too_many_arguments)]
    pub fn build(source: &'source [u8], request: CaptureRequest, generation: QueryGeneration,
        language: ImportLanguage, max_items: usize, budget: &ResourceBudget,
        allocation: ResourceAllocationId, mut canceled: impl FnMut() -> bool) -> Result<Self, ImportError> {
        if request.file().owner() != generation.owner() { return Err(ImportError::OwnerMismatch); }
        if request.range().is_some() { return Err(ImportError::InvalidEvidence); }
        if source.len() > MAX_IMPORT_SOURCE_BYTES { return Err(ImportError::SourceLimit); }
        if max_items > MAX_IMPORT_ITEMS { return Err(ImportError::InvalidLimits); }
        check(&mut canceled)?;
        let encoding = detect_encoding(source);
        if encoding == DetectedEncoding::Unsupported { return Err(ImportError::UnsupportedEncoding); }
        let decoded_limit = MAX_IMPORT_SOURCE_BYTES * 4;
        let decoded_capacity = SourceMap::decoded_capacity(source.len(), encoding, decoded_limit)
            .map_err(source_map_error)?;
        let charge = build_charge(source.len(), decoded_capacity, language, max_items)?;
        // Source bytes remain borrowed and charged by the capture's owner.
        // The admitted peak includes scratch and output before either is built.
        let lease = budget.try_reserve_managed(generation.owner(), allocation, ByteLength::new(charge as u64))
            .map_err(|_| ImportError::ResourceDenied)?;
        let map = SourceMap::build(source, encoding, MAX_IMPORT_SOURCE_BYTES,
            decoded_limit, &mut canceled).map_err(source_map_error)?;
        let text = map.decoded_text();
        if language == ImportLanguage::Cpp { cpp::check_source(text, &mut canceled)?; }
        if language == ImportLanguage::Java { java::check_source(text, &mut canceled)?; }
        check(&mut canceled)?;
        let capacity = text.len().max(1);
        let mut spans = reserve::<Span>(capacity)?;
        highlight::highlight_into(language.name(), text, &mut spans);
        if spans.capacity() > capacity { return Err(ImportError::InvalidEvidence); }
        if language == ImportLanguage::Rust {
            for span in &spans {
                check(&mut canceled)?;
                let word = text.get(span.start..span.end).ok_or(ImportError::InvalidEvidence)?;
                if !qualified_rust_span(span.kind, word, text.as_bytes().get(span.end).copied()) {
                    return Err(ImportError::UnsupportedLexicalContext);
                }
            }
        }
        if language == ImportLanguage::Go { go::validate_context(text, &spans, &mut canceled)?; }
        if language == ImportLanguage::Java { java::validate_context(text, &spans, &mut canceled)?; }
        let terminals = terminals(text, &spans, &mut canceled)?;
        if matches!(language, ImportLanguage::JavaScript | ImportLanguage::TypeScript | ImportLanguage::Jsx | ImportLanguage::Tsx) {
            javascript::check_context(text, &terminals, &mut canceled)?;
        }
        let mut parser = Statements { text, map: &map, tokens: &terminals,
            facts: reserve(max_items)?, max_items, seen: 0, diagnostics: 0, truncated: false };
        match language {
            ImportLanguage::Rust => parser.rust(&mut canceled)?,
            ImportLanguage::Python => parser.python(&mut canceled)?,
            ImportLanguage::Cpp => parser.cpp(&mut canceled)?,
            ImportLanguage::Go => parser.go(&mut canceled)?,
            ImportLanguage::Java => parser.java(&mut canceled)?,
            _ => parser.javascript(&mut canceled)?,
        }
        check(&mut canceled)?;
        let Statements { facts, seen, diagnostics, truncated, .. } = parser;
        drop(terminals);
        drop(spans);
        drop(map);
        let retained = facts.iter().try_fold(
            facts.capacity().checked_mul(size_of::<ImportFact>())
                .and_then(|bytes| bytes.checked_add(size_of::<Self>()))
                .ok_or(ImportError::ResourceDenied)?,
            |bytes, fact| bytes.checked_add(fact.destination.capacity())
                .and_then(|bytes| bytes.checked_add(fact.rust_module_context.as_ref().map_or(0, String::capacity)))
                .ok_or(ImportError::ResourceDenied))?;
        if retained > charge { return Err(ImportError::ResourceDenied); }
        lease.reconcile(ByteLength::new(retained as u64)).map_err(|_| ImportError::ResourceDenied)?;
        check(&mut canceled)?;
        Ok(Self { source, request, generation, language, facts, seen,
            diagnostics, truncated, _lease: lease })
    }
    pub fn facts(&self) -> &[ImportFact] { &self.facts }
    pub const fn language(&self) -> ImportLanguage { self.language }
    pub const fn links_seen(&self) -> u64 { self.seen }
    pub const fn diagnostics(&self) -> usize { self.diagnostics }
    pub const fn truncated(&self) -> bool { self.truncated }
    pub const fn is_complete(&self) -> bool { !self.truncated && self.diagnostics == 0 }
    pub fn validate_delivery(&self, file: FileId, revision: SourceRevision,
        generation: QueryGeneration) -> Result<(), ImportError> {
        if file.owner() != self.request.file().owner() || revision.owner() != file.owner()
            || generation.owner() != file.owner() { return Err(ImportError::OwnerMismatch); }
        if file != self.request.file() || revision != self.request.revision() { return Err(ImportError::StaleSource); }
        if generation != self.generation { return Err(ImportError::StaleQuery); }
        Ok(())
    }
    pub fn validate_source(&self, source: &[u8], file: FileId, revision: SourceRevision,
        generation: QueryGeneration) -> Result<(), ImportError> {
        self.validate_delivery(file, revision, generation)?;
        if source != self.source { return Err(ImportError::StaleSource); }
        Ok(())
    }
    pub fn source_bytes(&self, id: u64) -> Result<&'source [u8], ImportError> {
        let ordinal = id.checked_sub(1).and_then(|n| usize::try_from(n).ok()).ok_or(ImportError::NotFound)?;
        let fact = self.facts.get(ordinal).ok_or(ImportError::NotFound)?;
        let (start, end) = fact.original_range.as_usize_bounds().map_err(|_| ImportError::InvalidEvidence)?;
        self.source.get(start..end).ok_or(ImportError::InvalidEvidence)
    }
}
/// The pinned Rust lexer clamps nested block comments and lacks raw C strings.
pub(crate) fn qualified_rust_span(kind: Tok, word: &str, following: Option<u8>) -> bool {
    if kind == Tok::Comment && word.starts_with("/*") {
        // Validate nesting in one upstream-classified opaque comment. Counting
        // substrings would also count overlapping markers in repeated closers
        // and mistake many shallow sibling comments for deep nesting.
        let bytes = word.as_bytes();
        let mut cursor = 0;
        let mut depth = 0usize;
        while cursor + 1 < bytes.len() {
            match &bytes[cursor..cursor + 2] {
                b"/*" => {
                    depth += 1;
                    if depth >= 64 { return false; }
                    cursor += 2;
                }
                b"*/" => { depth = depth.saturating_sub(1); cursor += 2; }
                _ => cursor += 1,
            }
        }
    }
    !(!matches!(kind, Tok::Comment | Tok::Str) && word == "cr" && matches!(following, Some(b'#' | b'"')))
}
/// Shared source-specific guard for consumers of the pinned JS-family lexer.
/// Terminal normalization and regex/control/ASI policy stay identical to the
/// import route; callers still own their source/working-set admission.
pub(crate) fn validate_javascript_context(text: &str, spans: &[Span],
    canceled: &mut impl FnMut() -> bool) -> Result<(), ImportError> {
    let tokens = terminals(text, spans, canceled)?;
    javascript::check_context(text, &tokens, canceled)
}

fn source_map_error(error: SourceMapError) -> ImportError {
    match error {
        SourceMapError::SourceLimit => ImportError::SourceLimit,
        SourceMapError::UnsupportedEncoding => ImportError::UnsupportedEncoding,
        SourceMapError::InvalidEvidence => ImportError::InvalidEvidence,
        SourceMapError::ResourceDenied | SourceMapError::ComplexityLimit => ImportError::ResourceDenied,
        SourceMapError::Canceled => ImportError::Canceled,
    }
}

fn build_charge(source_bytes: usize, decoded_capacity: usize, language: ImportLanguage, max_items: usize)
    -> Result<usize, ImportError> {
    // Ordinary pinned lexers peak at simultaneous Span/Terminal buffers or
    // Span output plus JS interpolation/template stack growth (at most 48 bytes
    // per decoded byte on 64-bit); 64 admits their growth floors and slack. JSX
    // composition also owns an input-sized mode stack, requiring 128. Decoded
    // text, bounded decoder maps and final facts are charged separately below.
    // Whole-block owner calls remain bounded worker jobs, not resumable lexers.
    let lexical_bytes_per_byte = match language {
        ImportLanguage::Jsx | ImportLanguage::Tsx => 128,
        ImportLanguage::Rust | ImportLanguage::Python | ImportLanguage::Cpp
            | ImportLanguage::Go | ImportLanguage::Java | ImportLanguage::JavaScript
            | ImportLanguage::TypeScript => 64,
    };
    SourceMap::workspace_bytes(source_bytes, decoded_capacity).map_err(source_map_error)?
        .checked_add(decoded_capacity.max(1).checked_mul(lexical_bytes_per_byte).ok_or(ImportError::ResourceDenied)?)
        .and_then(|bytes| max_items.checked_mul(size_of::<ImportFact>() + MAX_IMPORT_SPECIFIER_BYTES
            + if language == ImportLanguage::Rust { MAX_IMPORT_SPECIFIER_BYTES } else { 0 })
            .and_then(|facts| bytes.checked_add(facts)))
        .and_then(|bytes| MAX_STATEMENT_TERMINALS.checked_mul(size_of::<usize>())
            .and_then(|terminals| bytes.checked_add(terminals)))
        // Fixed grammar arrays and bounded recursion, with no source-sized
        // temporary path strings. Each retained specifier is separately capped.
        .and_then(|bytes| bytes.checked_add(size_of::<CapturedImports<'_>>() + 16 * 1024))
        .and_then(|bytes| bytes.checked_add(if language == ImportLanguage::Rust { rust::CONTEXT_WORKSPACE_BYTES } else { 0 }))
        .ok_or(ImportError::ResourceDenied)
}

#[derive(Clone, Copy)]
struct Terminal { start: usize, end: usize, kind: Tok }
impl Terminal {
    fn text<'a>(self, source: &'a str) -> &'a str { &source[self.start..self.end] }
}
// Grammar terminals are split ONLY inside validated upstream non-comment,
// non-string spans. We never classify a quote, comment delimiter or language
// escape locally. String spans remain opaque until a literal-specifier rule.
fn terminals(text: &str, spans: &[Span], canceled: &mut impl FnMut() -> bool) -> Result<Vec<Terminal>, ImportError> {
    let mut result = reserve(text.len())?;
    let mut next = 0;
    for span in spans {
        check(canceled)?;
        if span.start != next || span.end < span.start || text.get(span.start..span.end).is_none() {
            return Err(ImportError::InvalidEvidence);
        }
        next = span.end;
        if span.kind == Tok::Comment { continue; }
        if span.kind == Tok::Str {
            if span.start != span.end { result.push(Terminal { start: span.start, end: span.end, kind: span.kind }); }
            continue;
        }
        let mut at = span.start;
        while at < span.end {
            if at & 4095 == 0 { check(canceled)?; }
            let scalar = text[at..span.end].chars().next().ok_or(ImportError::InvalidEvidence)?;
            if scalar.is_whitespace() { at += scalar.len_utf8(); continue; }
            let start = at; at += scalar.len_utf8();
            if !punctuation(scalar) {
                while at < span.end {
                    let scalar = text[at..span.end].chars().next().ok_or(ImportError::InvalidEvidence)?;
                    if scalar.is_whitespace() || punctuation(scalar) { break; }
                    at += scalar.len_utf8();
                }
            }
            result.push(Terminal { start, end: at, kind: span.kind });
        }
    }
    if next != text.len() { return Err(ImportError::InvalidEvidence); }
    Ok(result)
}
fn punctuation(scalar: char) -> bool { scalar.is_ascii_punctuation() && scalar != '_' && scalar != '$' }
struct Statements<'a> {
    text: &'a str, map: &'a SourceMap<'a>, tokens: &'a [Terminal], facts: Vec<ImportFact>,
    max_items: usize, seen: u64, diagnostics: usize, truncated: bool,
}
impl<'a> Statements<'a> {
    fn word(&self, at: usize) -> &'a str { self.tokens.get(at).map_or("", |token| token.text(self.text)) }
    fn keyword(&self, at: usize, word: &str) -> bool {
        self.tokens.get(at).is_some_and(|token| token.kind == Tok::Keyword && token.text(self.text) == word)
    }
    fn range(&self, start: usize, end: usize) -> Result<ByteRange, ImportError> {
        self.map.mapped(start as u64, end as u64).map_err(source_map_error)
    }
    fn add(&mut self, kind: ImportKind, start: usize, end: usize, spec_start: usize,
        spec_end: usize, destination: &str, allowed: bool) -> Result<(), ImportError> {
        if destination.is_empty() || destination.len() > MAX_IMPORT_SPECIFIER_BYTES {
            self.diagnostics += 1; return Ok(());
        }
        self.seen += 1;
        if self.facts.len() == self.max_items { self.truncated = true; return Ok(()); }
        let original_range = self.range(start, end)?;
        let specifier_range = self.range(spec_start, spec_end)?;
        if original_range.is_empty() || specifier_range.is_empty() { return Err(ImportError::InvalidEvidence); }
        let mut owned = String::new();
        owned.try_reserve_exact(destination.len()).map_err(|_| ImportError::ResourceDenied)?;
        if owned.capacity() > destination.len() { return Err(ImportError::ResourceDenied); }
        owned.push_str(destination);
        self.facts.push(ImportFact { id: self.facts.len() as u64 + 1, kind, destination: owned,
            original_range, specifier_range, resolution_allowed: allowed, rust_module_context: None });
        Ok(())
    }
    fn javascript(&mut self, canceled: &mut impl FnMut() -> bool) -> Result<(), ImportError> {
        let mut i = 0;
        while i < self.tokens.len() {
            check(canceled)?;
            if self.javascript_require(i) {
                i = self.javascript_call(i, ImportKind::JavaScriptRequire, canceled)?; continue;
            }
            let import = self.keyword(i, "import"); let export = self.keyword(i, "export");
            if (!import && !export) || (i > 0 && matches!(self.word(i - 1), "." | "?")) { i += 1; continue; }
            let kind = if import { ImportKind::JavaScriptImport } else { ImportKind::JavaScriptExport };
            let next = self.word(i + 1);
            if import && next == "." { i += 1; continue; } // import.meta is not an import edge.
            if import && next == "(" {
                i = self.javascript_call(i, ImportKind::JavaScriptDynamicImport, canceled)?; continue;
            }
            // TypeScript import-equals delegates its load expression to the
            // same literal require grammar. The evidence begins at require;
            // it does not establish the imported binding or compiler types.
            if import && identifier(next) && self.word(i + 2) == "=" && self.javascript_require(i + 3) {
                i += 3; continue;
            }
            if export && !matches!(next, "*" | "{" | "type") { i += 1; continue; }
            let mut literal = None;
            let mut requires_source = import || next == "*";
            if import && self.tokens.get(i + 1).is_some_and(|token| token.kind == Tok::Str) { literal = Some(i + 1); }
            else {
                let mut depth = 0usize; let mut j = i + 1;
                while j < self.tokens.len() && j - i <= MAX_STATEMENT_TERMINALS
                    && self.tokens[j].end - self.tokens[i].start <= MAX_STATEMENT_BYTES {
                    let word = self.word(j);
                    if depth == 0 && word == "from" {
                        requires_source = true;
                        if self.tokens.get(j + 1).is_some_and(|token| token.kind == Tok::Str) { literal = Some(j + 1); }
                        break;
                    }
                    if depth == 0 && matches!(word, ";" | "(" | ")" | "=") { break; }
                    if j > i + 1 && depth == 0 && (self.keyword(j, "import") || self.keyword(j, "export")
                        || self.keyword(j, "const") || self.keyword(j, "function") || self.keyword(j, "class")) { break; }
                    if word == "{" { depth += 1; }
                    else if word == "}" { if depth == 0 { break; } depth -= 1; }
                    j += 1;
                }
            }
            if let Some(literal) = literal {
                let token = self.tokens[literal]; let text = token.text(self.text);
                let quote = text.as_bytes().first().copied();
                if matches!(quote, Some(b'\'' | b'"')) && text.len() >= 2 && text.as_bytes().last().copied() == quote {
                    let destination = &text[1..text.len() - 1];
                    let allowed = !destination.contains('\\') && !destination.chars().any(char::is_control)
                        && !destination.as_bytes().contains(&quote.ok_or(ImportError::InvalidEvidence)?);
                    let end = if self.word(literal + 1) == ";" { self.tokens[literal + 1].end } else { token.end };
                    self.add(kind, self.tokens[i].start, end, token.start + 1, token.end - 1, destination, allowed)?;
                    i = literal + 1; continue;
                }
                self.diagnostics += 1;
            } else if requires_source {
                self.diagnostics += 1;
            }
            i += 1;
        }
        Ok(())
    }
}
fn identifier(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|scalar| scalar == '_' || scalar.is_alphabetic())
        && chars.all(|scalar| scalar == '_' || scalar.is_alphanumeric())
}
fn reserve<T>(capacity: usize) -> Result<Vec<T>, ImportError> {
    let mut result = Vec::new(); result.try_reserve_exact(capacity).map_err(|_| ImportError::ResourceDenied)?;
    if result.capacity() > capacity { return Err(ImportError::ResourceDenied); }
    Ok(result)
}
fn check(canceled: &mut impl FnMut() -> bool) -> Result<(), ImportError> {
    if canceled() { Err(ImportError::Canceled) } else { Ok(()) }
}
