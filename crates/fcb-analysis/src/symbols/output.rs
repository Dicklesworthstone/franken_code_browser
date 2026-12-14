#![forbid(unsafe_code)]

//! One bounded declaration sink for every source-language recognizer.
//!
//! Matching windows count declarations before retaining rows. Named ancestors
//! remain available after their rows were skipped, without copying their names
//! into every descendant. Only open scopes and ancestors of retained matches
//! survive; no complete declaration inventory is materialized.

use std::mem::size_of;
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use fcb_core::ByteRange;
use super::{CapturedSymbols, SymbolCandidate, SymbolError, SymbolLanguage,
    SymbolNameMode, SymbolScopeName, MAX_RECURSIVE_SCOPES};

const ARC_HEADER_BYTES: usize = 3 * size_of::<usize>();
const NAME_HEADER_BYTES: usize = size_of::<String>() + ARC_HEADER_BYTES;

#[derive(Debug)]
pub(super) struct SymbolAncestor {
    pub(super) id: u64,
    name: Arc<String>,
    start: usize,
    end: usize,
    pub(super) parent: Option<Arc<SymbolAncestor>>,
    // Accounting only, never lookup authority. Marking a shared ancestor once
    // avoids a second source-sized identity set during lease reconciliation.
    retained: AtomicBool,
}
impl SymbolAncestor {
    pub(super) fn lexical_name(&self) -> Option<&str> {
        (self.start < self.end).then(|| &self.name[self.start..self.end])
    }
    fn charge(&self) -> Result<usize, SymbolError> {
        size_of::<Self>().checked_add(ARC_HEADER_BYTES + NAME_HEADER_BYTES)
            .and_then(|bytes| bytes.checked_add(self.name.capacity()))
            .ok_or(SymbolError::ResourceDenied)
    }
}

struct ActiveAncestor {
    value: Arc<SymbolAncestor>,
    end: u64,
}

#[derive(Clone, Copy)]
pub(super) struct SymbolQuery<'query> {
    pub(super) needle: &'query str,
    pub(super) mode: SymbolNameMode,
    pub(super) case_sensitive: bool,
    pub(super) skip_matches: u64,
}

pub(super) struct SymbolOutput<'query> {
    language: SymbolLanguage,
    source_bytes: u64,
    limit: usize,
    query: Option<SymbolQuery<'query>>,
    candidates: Vec<SymbolCandidate>,
    active: Vec<ActiveAncestor>,
    possible_parents: usize,
    parents_seen: usize,
    retained_ancestry_bytes: usize,
    seen: u64,
    matched: u64,
    limited: bool,
    complete: bool,
}

pub(super) struct SymbolOutputResult {
    pub(super) candidates: Vec<SymbolCandidate>,
    pub(super) seen: u64,
    pub(super) matched: u64,
    pub(super) limited: bool,
    pub(super) complete: bool,
    pub(super) retained_bytes: usize,
}

impl<'query> SymbolOutput<'query> {
    pub(super) fn new(language: SymbolLanguage, source_bytes: usize, limit: usize,
        query: Option<SymbolQuery<'query>>, possible_parents: usize) -> Result<Self, SymbolError> {
        Ok(Self { language, source_bytes: source_bytes as u64, limit, query,
            candidates: reserve(limit)?,
            active: reserve(if query.is_some() { MAX_RECURSIVE_SCOPES + 1 } else { 0 })?,
            possible_parents, parents_seen: 0, retained_ancestry_bytes: 0,
            seen: 0, matched: 0, limited: false, complete: true })
    }

    /// Preserve the old bounded-prefix route, including its first omitted
    /// declaration. Query windows never stop at a retained-row boundary.
    pub(super) fn legacy_full(&mut self) -> bool {
        if self.query.is_some() || self.candidates.len() < self.limit { return false; }
        if !self.limited {
            self.seen = self.seen.saturating_add(1).min(self.source_bytes);
            self.matched = self.seen;
        }
        self.limited = true;
        self.complete = false;
        true
    }

    pub(super) fn is_window(&self) -> bool { self.query.is_some() }
    pub(super) fn limit(&self) -> usize { self.limit }

    /// Every declaration owns a distinct nonempty source name or keyword.
    /// Enforce the byte-derived bound independently of that recognizer proof,
    /// including synthetic labels and UTF-16 inputs, before publishing an ID.
    pub(super) fn next_id(&self) -> Result<u64, SymbolError> {
        self.seen.checked_add(1).filter(|&id| id <= self.source_bytes)
            .ok_or(SymbolError::InvalidEvidence)
    }

    pub(super) fn emit(&mut self, mut candidate: SymbolCandidate, has_children: bool,
        canceled: &mut impl FnMut() -> bool) -> Result<(), SymbolError> {
        check(canceled)?;
        if candidate.id != self.next_id()? || candidate.range.end().get() > self.source_bytes {
            return Err(SymbolError::InvalidEvidence);
        }
        if self.query.is_none() {
            if self.candidates.len() == self.limit { return Err(SymbolError::InvalidEvidence); }
            self.seen += 1;
            self.matched += 1;
            self.candidates.push(candidate);
            return Ok(());
        }

        // C++ directives can be emitted inside an otherwise opaque body while
        // having no namespace parent. Retire by range, not by that row's parent,
        // so the following declaration keeps its still-open lexical ancestry.
        while self.active.last().is_some_and(|scope| scope.end <= candidate.range.start().get()) {
            self.active.pop();
        }
        if let Some(parent) = candidate.parent {
            if parent >= candidate.id { return Err(SymbolError::InvalidEvidence); }
            candidate.ancestry = Some(Arc::clone(&self.active.iter().rev()
                .find(|scope| scope.value.id == parent).ok_or(SymbolError::InvalidEvidence)?.value));
        }
        self.seen += 1;
        let query = self.query.ok_or(SymbolError::InvalidEvidence)?;
        let matched = query.needle.is_empty()
            || super::qualified::matches_candidate(&candidate, self.language,
                query.needle, query.mode, query.case_sensitive, canceled)?;

        if has_children {
            if self.active.len() == MAX_RECURSIVE_SCOPES + 1
                || self.parents_seen == self.possible_parents {
                return Err(SymbolError::ComplexityLimit);
            }
            let (start, end) = if candidate.name_range.is_some() { (0, candidate.name.len()) }
                else if let Some(SymbolScopeName::ImplTarget { label_start, label_end, .. }) = &candidate.scope_name {
                    (*label_start, *label_end)
                } else { (0, 0) };
            if candidate.name.get(start..end).is_none() { return Err(SymbolError::InvalidEvidence); }
            let value = Arc::new(SymbolAncestor { id: candidate.id, name: Arc::clone(&candidate.name),
                start, end, parent: candidate.ancestry.clone(), retained: AtomicBool::new(false) });
            self.active.push(ActiveAncestor { value,
                // Python closes declaration ranges on dedent/real EOF. The
                // same finalize_range call also retires this active frame.
                end: if self.language == SymbolLanguage::Python { u64::MAX }
                    else { candidate.range.end().get() } });
            self.parents_seen += 1;
        }

        if matched {
            self.matched = self.matched.checked_add(1).ok_or(SymbolError::InvalidEvidence)?;
            if self.matched > query.skip_matches {
                if self.candidates.len() < self.limit {
                    let mut parent = candidate.ancestry.as_deref();
                    while let Some(ancestor) = parent {
                        check(canceled)?;
                        if ancestor.retained.swap(true, Ordering::Relaxed) { break; }
                        self.retained_ancestry_bytes = self.retained_ancestry_bytes
                            .checked_add(ancestor.charge()?).ok_or(SymbolError::ResourceDenied)?;
                        parent = ancestor.parent.as_deref();
                    }
                    self.candidates.push(candidate);
                } else {
                    self.limited = true;
                }
            }
        }
        Ok(())
    }

    /// Python's range end is known only after its suite closes. A skipped row
    /// requires no storage, while an accepted row keeps the same global ID.
    pub(super) fn finalize_range(&mut self, id: u64, range: ByteRange) -> Result<(), SymbolError> {
        if id == 0 || id > self.seen || range.end().get() > self.source_bytes {
            return Err(SymbolError::InvalidEvidence);
        }
        if let Ok(index) = self.candidates.binary_search_by_key(&id, |candidate| candidate.id) {
            let candidate = &mut self.candidates[index];
            if candidate.range.start() != range.start() || candidate.range.end() > range.end() {
                return Err(SymbolError::InvalidEvidence);
            }
            candidate.range = range;
        }
        if self.query.is_some() {
            let scope = self.active.pop().ok_or(SymbolError::InvalidEvidence)?;
            if scope.value.id != id { return Err(SymbolError::InvalidEvidence); }
        }
        Ok(())
    }

    pub(super) fn finish(self) -> Result<SymbolOutputResult, SymbolError> {
        let mut retained = self.candidates.capacity().checked_mul(size_of::<SymbolCandidate>())
            .and_then(|bytes| bytes.checked_add(size_of::<CapturedSymbols<'_>>()))
            .and_then(|bytes| bytes.checked_add(self.retained_ancestry_bytes))
            .ok_or(SymbolError::ResourceDenied)?;
        for candidate in &self.candidates {
            let qualifier = match &candidate.scope_name {
                Some(SymbolScopeName::GoReceiver { name, .. } | SymbolScopeName::CppDeclarator(Some(name))) => name.capacity(),
                _ => 0,
            };
            retained = retained.checked_add(candidate.name.capacity())
                .and_then(|bytes| bytes.checked_add(NAME_HEADER_BYTES + qualifier))
                .ok_or(SymbolError::ResourceDenied)?;
        }
        // Names shared by a retained parent row and its ancestry node may be
        // conservatively charged twice, but their payload is allocated once.
        Ok(SymbolOutputResult { candidates: self.candidates, seen: self.seen,
            matched: self.matched, limited: self.limited, complete: self.complete,
            retained_bytes: retained })
    }
}

/// Count a conservative number of possible container declarations before
/// allocating any parent graph. Every modeled container owns a '{', ':', or
/// ';' (including C# file-scoped namespaces). Strings/comments only overcount.
/// The retained graph is also bounded by the result rows times maximum depth,
/// plus the active chain. This keeps ordinary flat-source admission small.
pub(super) fn ancestry_admission(text: &str, max_items: usize,
    canceled: &mut impl FnMut() -> bool) -> Result<(usize, usize), SymbolError> {
    let mut possible = 1usize;
    for (index, byte) in text.bytes().enumerate() {
        if index % 1024 == 0 { check(canceled)?; }
        if matches!(byte, b'{' | b':' | b';') { possible += 1; }
    }
    check(canceled)?;
    let active = MAX_RECURSIVE_SCOPES + 1;
    let retained_bound = max_items.checked_mul(MAX_RECURSIVE_SCOPES)
        .and_then(|nodes| nodes.checked_add(active)).ok_or(SymbolError::ResourceDenied)?;
    let nodes = possible.min(retained_bound);
    let per_node = size_of::<SymbolAncestor>() + ARC_HEADER_BYTES + NAME_HEADER_BYTES;
    let bytes = nodes.checked_mul(per_node)
        .and_then(|bytes| bytes.checked_add(active * size_of::<ActiveAncestor>()))
        .ok_or(SymbolError::ResourceDenied)?;
    Ok((possible, bytes))
}

fn reserve<T>(capacity: usize) -> Result<Vec<T>, SymbolError> {
    let mut values = Vec::new();
    values.try_reserve_exact(capacity).map_err(|_| SymbolError::ResourceDenied)?;
    if values.capacity() > capacity { return Err(SymbolError::ResourceDenied); }
    Ok(values)
}
fn check(canceled: &mut impl FnMut() -> bool) -> Result<(), SymbolError> {
    if canceled() { Err(SymbolError::Canceled) } else { Ok(()) }
}
