#![forbid(unsafe_code)]

//! Lookup through captured named lexical parents, never compiler resolution.

use std::mem::size_of;
use fcb_search::{SearchMode, UnicodeNormalization};
use fcb_search::normalized::{NormalizedCursor, SourceScalar, matched_text_capacity};
use super::{CapturedSymbols, SymbolCandidate, SymbolError, SymbolLanguage, SymbolNameMode, SymbolScopeName, MAX_RECURSIVE_SCOPES};

pub const MAX_SYMBOL_QUERY_BYTES: usize = 1024;
const GO_RECEIVER_BASIS: &str = "go-declared-receiver-v1";
pub const SYMBOL_QUALIFICATION_BASIS: &str = "lexical-named-ancestors-v1";

/// An allocation-free view of named lexical ancestors, nearest first internally.
/// It borrows one captured outline. At least two names are present; a parent
/// without a proved lexical scope name terminates the view. A synthesized
/// Rust impl label contributes only its separately qualified target token.
pub struct QualifiedSymbolName<'symbols> {
    names: [&'symbols str; MAX_RECURSIVE_SCOPES + 1],
    count: usize,
    separator: &'static str,
    basis: &'static str,
    bytes: usize,
}
/// A bounded retained spelling together with its evidence discriminator.
#[derive(Debug)]
pub struct OwnedQualifiedSymbolName {
    text: String,
    basis: &'static str,
}
impl OwnedQualifiedSymbolName {
    pub fn text(&self) -> &str { &self.text }
    pub const fn basis(&self) -> &'static str { self.basis }
}

impl QualifiedSymbolName<'_> {
    pub const fn basis(&self) -> &'static str { self.basis }
    pub fn try_to_owned(&self) -> Result<OwnedQualifiedSymbolName, SymbolError> {
        let mut text = String::new();
        text.try_reserve_exact(self.bytes).map_err(|_| SymbolError::ResourceDenied)?;
        if text.capacity() > self.bytes { return Err(SymbolError::ResourceDenied); }
        self.append_to(&mut text)?;
        Ok(OwnedQualifiedSymbolName { text, basis: self.basis })
    }
    pub const fn byte_len(&self) -> usize { self.bytes }
    pub const fn separator(&self) -> &'static str { self.separator }
    pub fn components(&self) -> impl DoubleEndedIterator<Item = &str> {
        self.names[..self.count].iter().copied().rev()
    }

    /// Append only into capacity already admitted and reserved by the caller.
    /// A refusal leaves the destination unchanged and never reallocates it.
    pub fn append_to(&self, destination: &mut String) -> Result<(), SymbolError> {
        if destination.capacity() - destination.len() < self.bytes {
            return Err(SymbolError::ResourceDenied);
        }
        for (index, name) in self.components().enumerate() {
            if index != 0 { destination.push_str(self.separator); }
            destination.push_str(name);
        }
        Ok(())
    }

    /// Encode a display label into caller-owned scratch without allocation.
    /// The candidate's exact name range still selects only the original leaf.
    pub fn copy_to<'buffer>(&self, buffer: &'buffer mut [u8]) -> Option<&'buffer str> {
        if self.bytes > buffer.len() { return None; }
        let mut at = 0;
        for (index, name) in self.components().enumerate() {
            if index != 0 {
                buffer[at..at + self.separator.len()].copy_from_slice(self.separator.as_bytes());
                at += self.separator.len();
            }
            buffer[at..at + name.len()].copy_from_slice(name.as_bytes());
            at += name.len();
        }
        std::str::from_utf8(&buffer[..at]).ok()
    }
}

impl CapturedSymbols<'_> {
    /// Recover a written Go method receiver or named lexical ancestors proved
    /// by this outline's parent IDs. The leaf retains its exact source range.
    pub fn qualified_name(&self, id: u64, mut canceled: impl FnMut() -> bool)
        -> Result<Option<QualifiedSymbolName<'_>>, SymbolError> {
        check(&mut canceled)?;
        let candidate = self.candidate(id).ok_or(SymbolError::NotFound)?;
        qualified_candidate(candidate, self.language(), |parent| self.candidate(parent), &mut canceled)
    }

    /// Preserve bare leaf matching, and additionally recognize a suffix of
    /// named lexical ancestry. Ancestors match complete components; the chosen
    /// exact/prefix/contains mode applies only to the final leaf. For example,
    /// `Service.ru` with Prefix can select `pkg.Service.run`, but `vice.run`
    /// cannot infer the parent `Service`. Parents without explicit lexical
    /// scope evidence remain hard boundaries; no synthetic label is parsed.
    /// Callers reserve `symbol_name_match_scratch_bytes` before matching.
    pub fn matches_qualified_name(&self, id: u64, needle: &str, mode: SymbolNameMode,
        case_sensitive: bool, mut canceled: impl FnMut() -> bool) -> Result<bool, SymbolError> {
        let candidate = self.candidate(id).ok_or(SymbolError::NotFound)?;
        if symbol_name_matches(candidate.name(), needle, mode, case_sensitive, &mut canceled)? {
            return Ok(true);
        }
        let Some(qualified) = self.qualified_name(id, &mut canceled)? else { return Ok(false); };
        let names = qualified.names[1..qualified.count].iter()
            .flat_map(|name| name.rsplit(qualified.separator));
        matches_components(candidate.name(), qualified.separator, names, needle, mode, case_sensitive, &mut canceled)
    }
}

fn qualified_candidate<'symbols>(mut candidate: &'symbols SymbolCandidate, language: SymbolLanguage,
    mut lookup: impl FnMut(u64) -> Option<&'symbols SymbolCandidate>, canceled: &mut impl FnMut() -> bool)
    -> Result<Option<QualifiedSymbolName<'symbols>>, SymbolError> {
    check(canceled)?;
        if candidate.name_range().is_none() { return Ok(None); }
        let separator = separator(language);
        let mut result = QualifiedSymbolName {
            names: [""; MAX_RECURSIVE_SCOPES + 1], count: 1,
            separator, basis: SYMBOL_QUALIFICATION_BASIS, bytes: candidate.name().len(),
        };
        result.names[0] = candidate.name();
        let declared = match &candidate.scope_name {
            Some(SymbolScopeName::GoReceiver { name, .. }) => Some((name.as_str(), GO_RECEIVER_BASIS)),
            Some(SymbolScopeName::CppDeclarator(Some(name))) => Some((name.as_str(), "cpp-written-declarator-v1")),
            Some(SymbolScopeName::CppDeclarator(None)) => return Ok(None),
            _ => None,
        };
        if let Some((qualifier, basis)) = declared {
            result.names[1] = qualifier;
            result.count = 2;
            result.bytes = result.bytes.checked_add(separator.len()).and_then(|n| n.checked_add(qualifier.len()))
                .ok_or(SymbolError::ResourceDenied)?;
            result.basis = basis;
            return Ok(Some(result));
        }
        if let Some(mut ancestor) = candidate.ancestry.as_deref() {
            let mut child_id = candidate.id();
            loop {
                check(canceled)?;
                if ancestor.id >= child_id || result.count == result.names.len() {
                    return Err(SymbolError::InvalidEvidence);
                }
                let Some(name) = ancestor.lexical_name() else { break; };
                result.bytes = result.bytes.checked_add(separator.len())
                    .and_then(|bytes| bytes.checked_add(name.len())).ok_or(SymbolError::ResourceDenied)?;
                result.names[result.count] = name;
                result.count += 1;
                child_id = ancestor.id;
                let Some(parent) = ancestor.parent.as_deref() else { break; };
                ancestor = parent;
            }
        } else {
        while let Some(parent) = candidate.parent_id() {
            check(canceled)?;
            if parent >= candidate.id() || result.count == result.names.len() {
                return Err(SymbolError::InvalidEvidence);
            }
            candidate = lookup(parent).ok_or(SymbolError::InvalidEvidence)?;
            let Some(name) = candidate.lexical_scope_name() else { break; };
            result.bytes = result.bytes.checked_add(separator.len())
                .and_then(|bytes| bytes.checked_add(name.len()))
                .ok_or(SymbolError::ResourceDenied)?;
            result.names[result.count] = name;
            result.count += 1;
        }
        }
        Ok((result.count > 1).then_some(result))
    }


pub(super) fn matches_candidate(candidate: &SymbolCandidate, language: SymbolLanguage, needle: &str,
    mode: SymbolNameMode, case_sensitive: bool, canceled: &mut impl FnMut() -> bool)
    -> Result<bool, SymbolError> {
    if symbol_name_matches(candidate.name(), needle, mode, case_sensitive, &mut *canceled)? {
        return Ok(true);
    }
    let Some(qualified) = qualified_candidate(candidate, language, |_| None, canceled)? else { return Ok(false); };
    let names = qualified.names[1..qualified.count].iter().flat_map(|name| name.rsplit(qualified.separator));
    matches_components(candidate.name(), qualified.separator, names, needle, mode, case_sensitive, canceled)
}

impl OwnedQualifiedSymbolName {
    /// Match only the qualified form. The caller can match the bare leaf first.
    /// Strip its verified suffix before splitting ancestors so punctuation in
    /// the source declaration name cannot be mistaken for another scope.
    pub fn matches_qualified(&self, leaf: &str, language: SymbolLanguage, needle: &str,
        mode: SymbolNameMode, case_sensitive: bool, mut canceled: impl FnMut() -> bool)
        -> Result<bool, SymbolError> {
        let separator = separator(language);
        let ancestors = self.text.strip_suffix(leaf).and_then(|prefix| prefix.strip_suffix(separator))
            .ok_or(SymbolError::InvalidEvidence)?;
        matches_components(leaf, separator, ancestors.rsplit(separator), needle, mode, case_sensitive, &mut canceled)
    }
}

fn matches_components<'a>(name: &str, separator: &str, mut ancestors: impl Iterator<Item = &'a str>,
    needle: &str, mode: SymbolNameMode, case_sensitive: bool, canceled: &mut impl FnMut() -> bool)
    -> Result<bool, SymbolError> {
    if !needle.contains(separator) { return Ok(false); }
    let mut query = needle.rsplit(separator);
    let leaf = query.next().ok_or(SymbolError::InvalidLimits)?;
    if leaf.is_empty() || !symbol_name_matches(name, leaf, mode, case_sensitive, &mut *canceled)? {
        return Ok(false);
    }
    for component in query {
        check(canceled)?;
        if component.is_empty() { return Ok(false); }
        let Some(name) = ancestors.next() else { return Ok(false); };
        if !symbol_name_matches(name, component, SymbolNameMode::Exact, case_sensitive, &mut *canceled)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Scratch admission for Unicode-lowercase Contains, the only allocating route.
/// Sequential ancestor tests reuse this envelope and never copy a source/name.
pub fn symbol_name_match_scratch_bytes(needle: &str, mode: SymbolNameMode, case_sensitive: bool)
    -> Result<usize, SymbolError> {
    validate(needle)?;
    if case_sensitive || mode != SymbolNameMode::Contains { return Ok(0); }
    matched_text_capacity(needle, lowercase_mode()).map_err(|_| SymbolError::ResourceDenied)?
        .checked_mul(size_of::<char>() + size_of::<usize>() + size_of::<SourceScalar>())
        .and_then(|bytes| bytes.checked_add(size_of::<NormalizedCursor>()))
        .ok_or(SymbolError::ResourceDenied)
}

/// Shared literal name/title matching, with cancellation during Unicode work.
pub fn symbol_name_matches(name: &str, needle: &str, mode: SymbolNameMode, case_sensitive: bool,
    mut canceled: impl FnMut() -> bool) -> Result<bool, SymbolError> {
    validate(needle)?;
    check(&mut canceled)?;
    if case_sensitive {
        return Ok(match mode { SymbolNameMode::Exact => name == needle,
            SymbolNameMode::Prefix => name.starts_with(needle), SymbolNameMode::Contains => name.contains(needle) });
    }
    if mode != SymbolNameMode::Contains {
        let mut source = name.chars().flat_map(char::to_lowercase);
        for (index, unit) in needle.chars().flat_map(char::to_lowercase).enumerate() {
            if index % 256 == 0 { check(&mut canceled)?; }
            if source.next() != Some(unit) { return Ok(false); }
        }
        return Ok(mode == SymbolNameMode::Prefix || source.next().is_none());
    }
    let mut cursor = NormalizedCursor::new(needle, lowercase_mode())
        .map_err(|_| SymbolError::ResourceDenied)?.ok_or(SymbolError::InvalidLimits)?;
    for (index, (start, ch)) in name.char_indices().enumerate() {
        if index % 256 == 0 { check(&mut canceled)?; }
        let end = (start + ch.len_utf8()) as u64;
        let scalar = SourceScalar { ch, raw_start: start as u64, raw_end: end,
            decoded_start: start as u64, decoded_end: end };
        for unit in cursor.units(ch) {
            if cursor.push(unit, scalar).is_some() { return Ok(true); }
        }
    }
    Ok(false)
}

fn separator(language: SymbolLanguage) -> &'static str {
    match language { SymbolLanguage::Rust | SymbolLanguage::Cpp => "::", _ => "." }
}
fn validate(needle: &str) -> Result<(), SymbolError> {
    if needle.is_empty() || needle.len() > MAX_SYMBOL_QUERY_BYTES || needle.as_bytes().contains(&0) {
        Err(SymbolError::InvalidLimits)
    } else { Ok(()) }
}
fn check(canceled: &mut impl FnMut() -> bool) -> Result<(), SymbolError> {
    if canceled() { Err(SymbolError::Canceled) } else { Ok(()) }
}
fn lowercase_mode() -> SearchMode {
    SearchMode::DecodedText { case_sensitive: false, normalization: UnicodeNormalization::Exact }
}
