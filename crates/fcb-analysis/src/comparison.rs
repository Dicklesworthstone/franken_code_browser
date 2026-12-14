#![forbid(unsafe_code)]

//! Byte-exact correspondence between explicitly retained source ranges (FCB-056.A).
//! Bounded Myers search, with verified common prefix/suffix and an explicit
//! unresolved gaps around byte-verified interior matches after an edit limit. No path
//! lookup, source recapture, Git invocation, normalization, or line decoding.
//! Original-byte ranges may cut a Unicode scalar; they are NOT text positions.
//!
//! A deterministic alignment of repeated bytes is not proof of file continuity,
//! a rename, or annotation identity. Callers must separately authorize any
//! reattachment. This synchronous operation belongs on a worker; every byte
//! comparison and frontier cell spends a finite work allowance.

mod anchors;

use std::mem::size_of;
use fcb_core::{ByteLength, ByteOffset, ByteRange, QueryGeneration,
    ResourceAllocationId, ResourceBudget, ResourceLease};
use fcb_source::{CaptureRequest, CompleteCapture};
use fcb_source::confined::range::ObservedExtent;

pub const MAX_DIFF_EDITS: usize = 512;
pub const MAX_DIFF_SOURCE_BYTES: usize = 16 * 1024 * 1024;
/// Bound for explicit ranges in complete captures or retained observations.
pub const MAX_DIFF_RANGE_BYTES: usize = 1024 * 1024;
pub const MAX_DIFF_WORK: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ComparisonLimits {
    pub max_source_bytes: usize,
    pub max_edit_distance: usize,
    pub max_work: u64,
}
impl Default for ComparisonLimits {
    fn default() -> Self {
        Self { max_source_bytes: MAX_DIFF_SOURCE_BYTES, max_edit_distance: 256,
            max_work: 8 * 1024 * 1024 }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ComparisonError { Limits, OwnerMismatch, ResourceDenied, Canceled, Stale, InvalidRange }
impl ComparisonError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Limits => "COMPARISON_LIMIT", Self::OwnerMismatch => "COMPARISON_OWNER_MISMATCH",
            Self::ResourceDenied => "COMPARISON_RESOURCE_DENIED", Self::Canceled => "COMPARISON_CANCELED",
            Self::Stale => "COMPARISON_STALE", Self::InvalidRange => "COMPARISON_INVALID_RANGE",
        }
    }
}
impl std::fmt::Display for ComparisonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(self.code()) }
}
impl std::error::Error for ComparisonError {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ComparisonQuality { Exact, WorkLimit, EditLimit }
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ComparisonRelation { Identical, Different, Undetermined }
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CorrespondenceKind { Equal, Changed, Unresolved }
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Correspondence {
    kind: CorrespondenceKind,
    before: ByteRange,
    after: ByteRange,
}
impl Correspondence {
    pub const fn kind(self) -> CorrespondenceKind { self.kind }
    pub const fn before(self) -> ByteRange { self.before }
    pub const fn after(self) -> ByteRange { self.after }
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ComparisonStats {
    pub work_units: u64,
    pub frontier_cells: u64,
    pub prefix_equal_bytes: usize,
    pub suffix_equal_bytes: usize,
    /// Shortest insert/delete BYTE distance, only when refinement completed.
    pub edit_distance: Option<usize>,
}

/// Owns only bounded correspondence/trace reservations; borrows exact source.
/// Segments partition both selected input ranges completely, even when an
/// interior is unresolved. Whole-capture comparison selects both full sources.
/// Equal spans are always byte-verified, never a hash-only guess.
pub struct CaptureComparison<'a> {
    before: &'a CompleteCapture,
    after: &'a CompleteCapture,
    generation: QueryGeneration,
    before_range: ByteRange,
    after_range: ByteRange,
    spans: Vec<Correspondence>,
    quality: ComparisonQuality,
    relation: ComparisonRelation,
    stats: ComparisonStats,
    _lease: ResourceLease,
}
impl<'a> CaptureComparison<'a> {
    pub fn build(before: &'a CompleteCapture, after: &'a CompleteCapture,
        generation: QueryGeneration, limits: ComparisonLimits, budget: &ResourceBudget,
        allocation: ResourceAllocationId, canceled: impl FnMut() -> bool) -> Result<Self, ComparisonError> {
        let before_range = ByteRange::new(ByteOffset::new(0), ByteOffset::new(before.bytes().len() as u64))
            .map_err(|_| ComparisonError::InvalidRange)?;
        let after_range = ByteRange::new(ByteOffset::new(0), ByteOffset::new(after.bytes().len() as u64))
            .map_err(|_| ComparisonError::InvalidRange)?;
        Self::build_selected(before, after, before_range, after_range, generation, limits,
            budget, allocation, canceled)
    }
    /// Compare two explicit original-byte ranges while retaining the complete
    /// source identities. Neither source is copied, reopened, decoded or relabeled
    /// as a partial capture. Completeness/relation concern ONLY these ranges.
    /// Returned spans and correspondence mappings use absolute original offsets.
    pub fn build_ranges(before: &'a CompleteCapture, after: &'a CompleteCapture,
        before_range: ByteRange, after_range: ByteRange,
        generation: QueryGeneration, limits: ComparisonLimits, budget: &ResourceBudget,
        allocation: ResourceAllocationId, canceled: impl FnMut() -> bool) -> Result<Self, ComparisonError> {
        if limits.max_source_bytes > MAX_DIFF_RANGE_BYTES
            || before_range.len().get() > MAX_DIFF_RANGE_BYTES as u64
            || after_range.len().get() > MAX_DIFF_RANGE_BYTES as u64 {
            return Err(ComparisonError::Limits);
        }
        Self::build_selected(before, after, before_range, after_range, generation, limits,
            budget, allocation, canceled)
    }
    fn build_selected(before: &'a CompleteCapture, after: &'a CompleteCapture,
        before_range: ByteRange, after_range: ByteRange,
        generation: QueryGeneration, limits: ComparisonLimits, budget: &ResourceBudget,
        allocation: ResourceAllocationId, canceled: impl FnMut() -> bool) -> Result<Self, ComparisonError> {
        let owner = generation.owner();
        if before.request().file().owner() != owner || after.request().file().owner() != owner {
            return Err(ComparisonError::OwnerMismatch);
        }
        let a_bounds = before_range.as_usize_bounds().map_err(|_| ComparisonError::InvalidRange)?;
        let b_bounds = after_range.as_usize_bounds().map_err(|_| ComparisonError::InvalidRange)?;
        let a = before.bytes().get(a_bounds.0..a_bounds.1).ok_or(ComparisonError::InvalidRange)?;
        let b = after.bytes().get(b_bounds.0..b_bounds.1).ok_or(ComparisonError::InvalidRange)?;
        let ComparedRanges { spans, quality, relation, stats, lease } = compare_slices(
            a, b, before_range.start(), after_range.start(), generation, limits,
            budget, allocation, size_of::<Self>(), canceled)?;
        Ok(Self { before, after, generation, before_range, after_range,
            spans, quality, relation, stats, _lease: lease })
    }
    pub fn before(&self) -> &'a CompleteCapture { self.before }
    pub fn after(&self) -> &'a CompleteCapture { self.after }
    pub const fn generation(&self) -> QueryGeneration { self.generation }
    pub const fn before_range(&self) -> ByteRange { self.before_range }
    pub const fn after_range(&self) -> ByteRange { self.after_range }
    pub const fn quality(&self) -> ComparisonQuality { self.quality }
    pub const fn relation(&self) -> ComparisonRelation { self.relation }
    pub const fn stats(&self) -> ComparisonStats { self.stats }
    pub fn spans(&self) -> &[Correspondence] { &self.spans }
    pub fn before_bytes(&self, ordinal: usize) -> Option<&'a [u8]> {
        let range = self.spans.get(ordinal)?.before.as_usize_bounds().ok()?;
        self.before.bytes().get(range.0..range.1)
    }
    pub fn after_bytes(&self, ordinal: usize) -> Option<&'a [u8]> {
        let range = self.spans.get(ordinal)?.after.as_usize_bounds().ok()?;
        self.after.bytes().get(range.0..range.1)
    }
    pub fn validate_delivery(&self, before: CaptureRequest, after: CaptureRequest,
        generation: QueryGeneration) -> Result<(), ComparisonError> {
        if &before != self.before.request() || &after != self.after.request() || generation != self.generation {
            return Err(ComparisonError::Stale);
        }
        Ok(())
    }
    /// Only nonempty ranges wholly inside a verified equal span are mapped.
    /// Ambiguous insertion boundaries/cross-edit ranges return None. This is
    /// correspondence in THIS alignment, not automatic annotation reattachment.
    pub fn corresponding_after(&self, range: ByteRange) -> Option<ByteRange> {
        corresponding_after(&self.spans, range)
    }
}

/// Correspondence between two explicitly retained, possibly partial observations.
///
/// The source owners and revisions stay distinct from the comparison owner. Each
/// selected range must lie wholly inside its observation's delivered bytes; no
/// request suffix or unseen part of the file is inferred or read. Empty ranges
/// are permitted at delivered boundaries. Quality and relation describe only
/// the selected ranges, even when both observations cover part of a larger file.
///
/// The result borrows both original extents and owns only bounded correspondence
/// storage. Hosts must retain and validate their observation handles separately.
pub struct ObservedComparison<'a> {
    before: &'a ObservedExtent,
    after: &'a ObservedExtent,
    generation: QueryGeneration,
    before_range: ByteRange,
    after_range: ByteRange,
    spans: Vec<Correspondence>,
    quality: ComparisonQuality,
    relation: ComparisonRelation,
    stats: ComparisonStats,
    _lease: ResourceLease,
}
impl<'a> ObservedComparison<'a> {
    /// Compare exact original-byte selections without copying, reopening,
    /// decoding, or promoting either extent to a complete capture. Returned
    /// ranges use absolute source offsets, including offsets above 4 GiB.
    /// Both max_source_bytes and each selection must not exceed MAX_DIFF_RANGE_BYTES.
    /// The generation must belong to the comparison budget, independently of
    /// either source owner. Admission and refinement share CaptureComparison's
    /// bounded Myers/interior-anchor engine and cancellation behavior.
    pub fn build_ranges(before: &'a ObservedExtent, after: &'a ObservedExtent,
        before_range: ByteRange, after_range: ByteRange,
        generation: QueryGeneration, limits: ComparisonLimits, budget: &ResourceBudget,
        allocation: ResourceAllocationId, canceled: impl FnMut() -> bool) -> Result<Self, ComparisonError> {
        if limits.max_source_bytes > MAX_DIFF_RANGE_BYTES
            || before_range.len().get() > MAX_DIFF_RANGE_BYTES as u64
            || after_range.len().get() > MAX_DIFF_RANGE_BYTES as u64 {
            return Err(ComparisonError::Limits);
        }
        if generation.owner() != budget.domain() { return Err(ComparisonError::OwnerMismatch); }
        let a = before.range_bytes(before_range).map_err(|_| ComparisonError::InvalidRange)?;
        let b = after.range_bytes(after_range).map_err(|_| ComparisonError::InvalidRange)?;
        let ComparedRanges { spans, quality, relation, stats, lease } = compare_slices(
            a, b, before_range.start(), after_range.start(), generation, limits,
            budget, allocation, size_of::<Self>(), canceled)?;
        Ok(Self { before, after, generation, before_range, after_range,
            spans, quality, relation, stats, _lease: lease })
    }
    pub fn before(&self) -> &'a ObservedExtent { self.before }
    pub fn after(&self) -> &'a ObservedExtent { self.after }
    pub const fn generation(&self) -> QueryGeneration { self.generation }
    pub const fn before_range(&self) -> ByteRange { self.before_range }
    pub const fn after_range(&self) -> ByteRange { self.after_range }
    pub const fn quality(&self) -> ComparisonQuality { self.quality }
    pub const fn relation(&self) -> ComparisonRelation { self.relation }
    pub const fn stats(&self) -> ComparisonStats { self.stats }
    pub fn spans(&self) -> &[Correspondence] { &self.spans }
    pub fn before_bytes(&self, ordinal: usize) -> Option<&'a [u8]> {
        self.before.range_bytes(self.spans.get(ordinal)?.before).ok()
    }
    pub fn after_bytes(&self, ordinal: usize) -> Option<&'a [u8]> {
        self.after.range_bytes(self.spans.get(ordinal)?.after).ok()
    }
    /// Validate the exact delivered source witnesses and query before delivery.
    /// Equal requests alone cannot validate a short-read range or substituted
    /// bytes. Host observation IDs remain an additional host-side requirement.
    pub fn validate_delivery(&self, before: &ObservedExtent, after: &ObservedExtent,
        generation: QueryGeneration) -> Result<(), ComparisonError> {
        if generation != self.generation || !same_observation(self.before, before)
            || !same_observation(self.after, after) {
            return Err(ComparisonError::Stale);
        }
        Ok(())
    }
    /// Only nonempty ranges wholly inside a verified equal span are mapped.
    /// Crossing edits or unresolved bytes cannot reattach an annotation.
    pub fn corresponding_after(&self, range: ByteRange) -> Option<ByteRange> {
        corresponding_after(&self.spans, range)
    }
}

fn same_observation(a: &ObservedExtent, b: &ObservedExtent) -> bool {
    a.request() == b.request() && a.range() == b.range() && a.digest() == b.digest()
        && a.observed_length() == b.observed_length() && a.final_length() == b.final_length()
        && a.consistency() == b.consistency()
}

fn corresponding_after(spans: &[Correspondence], range: ByteRange) -> Option<ByteRange> {
    if range.is_empty() { return None; }
    let item = spans.iter().find(|item| item.kind == CorrespondenceKind::Equal
        && item.before.start() <= range.start() && item.before.end() >= range.end())?;
    let offset = range.start().get().checked_sub(item.before.start().get())?;
    let start = item.after.start().get().checked_add(offset)?;
    ByteRange::new(ByteOffset::new(start), ByteOffset::new(start.checked_add(range.len().get())?)).ok()
}

struct ComparedRanges {
    spans: Vec<Correspondence>,
    quality: ComparisonQuality,
    relation: ComparisonRelation,
    stats: ComparisonStats,
    lease: ResourceLease,
}

// Both public wrappers validate their typed source authority before reaching
// this engine. The slices are bounded borrowed bytes; only the selected starts
// are translated, after refinement, into their original coordinate domains.
fn compare_slices(a: &[u8], b: &[u8], before_start: ByteOffset, after_start: ByteOffset,
    generation: QueryGeneration, limits: ComparisonLimits, budget: &ResourceBudget,
    allocation: ResourceAllocationId, retained_size: usize, mut canceled: impl FnMut() -> bool)
    -> Result<ComparedRanges, ComparisonError> {
    let owner = generation.owner();
    if limits.max_source_bytes > MAX_DIFF_SOURCE_BYTES || a.len() > limits.max_source_bytes
        || b.len() > limits.max_source_bytes || limits.max_edit_distance > MAX_DIFF_EDITS
        || limits.max_work > MAX_DIFF_WORK { return Err(ComparisonError::Limits); }
    if canceled() { return Err(ComparisonError::Canceled); }
    let d = limits.max_edit_distance;
    let trace_capacity = (d + 1) * (d + 2) / 2;
    let span_capacity = 2 * d + 5;
    let charge = retained_size + trace_capacity * size_of::<usize>()
        + 2 * span_capacity * size_of::<Correspondence>();
    let lease = budget.try_reserve_managed(owner, allocation, ByteLength::new(charge as u64))
        .map_err(|_| ComparisonError::ResourceDenied)?;
    let mut spans = reserve(span_capacity)?;
    let mut reverse = reserve(span_capacity)?;
    let mut trace = reserve(trace_capacity)?;
    let mut work = Work { used: 0, limit: limits.max_work };
    let mut stats = ComparisonStats::default();
    let mut different = a.len() != b.len();
    let mut prefix = 0;
    while prefix < a.len().min(b.len()) {
        if !work.spend(&mut canceled)? { break; }
        if a[prefix] != b[prefix] { different = true; break; }
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < a.len().min(b.len()) - prefix {
        if !work.spend(&mut canceled)? { break; }
        if a[a.len() - 1 - suffix] != b[b.len() - 1 - suffix] { different = true; break; }
        suffix += 1;
    }
    let old_end = a.len() - suffix;
    let new_end = b.len() - suffix;
    append(&mut spans, CorrespondenceKind::Equal, 0, prefix, 0, prefix);
    let n = old_end - prefix;
    let m = new_end - prefix;
    let quality = if n == 0 || m == 0 {
        append(&mut spans, CorrespondenceKind::Changed, prefix, old_end, prefix, new_end);
        stats.edit_distance = Some(n + m);
        ComparisonQuality::Exact
    } else {
        let mut result = ComparisonQuality::EditLimit;
        // Every insert/delete script spends at least the length difference.
        // If no admitted script can reach the opposite corner, keep the
        // remaining work for verified interior blocks.
        let levels = if n.abs_diff(m) <= d { d + 1 } else { 0 };
        if levels == 0 && work.used == work.limit { result = ComparisonQuality::WorkLimit; }
        'search: for distance in 0..levels {
            for diagonal in (-(distance as isize)..=distance as isize).step_by(2) {
                if !work.spend(&mut canceled)? { result = ComparisonQuality::WorkLimit; break 'search; }
                stats.frontier_cells += 1;
                let candidate = predecessor(&trace, distance, diagonal, n, m);
                let Some((mut x, _, _)) = candidate else { trace.push(usize::MAX); continue; };
                let mut y = (x as isize - diagonal) as usize;
                while x < n && y < m {
                    if !work.spend(&mut canceled)? { result = ComparisonQuality::WorkLimit; break 'search; }
                    if a[prefix + x] != b[prefix + y] { different = true; break; }
                    x += 1; y += 1;
                }
                trace.push(x);
                if x == n && y == m {
                    // Bound backtracking and append work as well as search.
                    let reconstruction = 4 * (distance as u64 + 1);
                    if reconstruction > work.limit - work.used {
                        result = ComparisonQuality::WorkLimit; break 'search;
                    }
                    work.used += reconstruction;
                    let (mut x, mut y) = (n, m);
                    for level in (0..=distance).rev() {
                        if canceled() { return Err(ComparisonError::Canceled); }
                        let k = x as isize - y as isize;
                        let (sx, px, py) = predecessor(&trace, level, k, n, m)
                            .ok_or(ComparisonError::InvalidRange)?;
                        let sy = (sx as isize - k) as usize;
                        if x > sx { reverse.push(span(CorrespondenceKind::Equal,
                            prefix + sx, prefix + x, prefix + sy, prefix + y)); }
                        if level > 0 { reverse.push(span(CorrespondenceKind::Changed,
                            prefix + px, prefix + sx, prefix + py, prefix + sy)); }
                        x = px; y = py;
                    }
                    for item in reverse.iter().rev() {
                        append(&mut spans, item.kind, item.before.start().get() as usize,
                            item.before.end().get() as usize, item.after.start().get() as usize,
                            item.after.end().get() as usize);
                    }
                    stats.edit_distance = Some(distance);
                    result = ComparisonQuality::Exact;
                    break 'search;
                }
            }
        }
        if result == ComparisonQuality::EditLimit && n.min(m) >= anchors::WINDOW {
            if trace.is_empty() {
                trace.resize(trace_capacity.min(anchors::MAX_SAMPLES), 0);
            }
            anchors::refine(a, b, prefix, old_end, new_end, (span_capacity - 3) / 2,
                &mut trace, &mut spans, &mut work, &mut canceled)?;
        } else if result != ComparisonQuality::Exact {
            append(&mut spans, CorrespondenceKind::Unresolved, prefix, old_end, prefix, new_end);
        }
        result
    };
    append(&mut spans, CorrespondenceKind::Equal, old_end, a.len(), new_end, b.len());
    if canceled() { return Err(ComparisonError::Canceled); }
    stats.work_units = work.used;
    stats.prefix_equal_bytes = prefix;
    stats.suffix_equal_bytes = suffix;
    let relation = if quality == ComparisonQuality::Exact {
        if stats.edit_distance == Some(0) { ComparisonRelation::Identical } else { ComparisonRelation::Different }
    } else if different { ComparisonRelation::Different } else { ComparisonRelation::Undetermined };
    // Translate exactly once, after the bounded algorithm. Full-source
    // provenance and byte access stay bound to the original captures.
    for item in &mut spans {
        item.before = shifted(item.before, before_start)?;
        item.after = shifted(item.after, after_start)?;
    }
    // Trace and reverse buffers drop now; the lease conservatively retains
    // their admitted capacity until the result is released, with no copying.
    Ok(ComparedRanges { spans, quality, relation, stats, lease })
}

fn shifted(range: ByteRange, start: ByteOffset) -> Result<ByteRange, ComparisonError> {
    let a = start.get().checked_add(range.start().get()).ok_or(ComparisonError::InvalidRange)?;
    let b = start.get().checked_add(range.end().get()).ok_or(ComparisonError::InvalidRange)?;
    ByteRange::new(ByteOffset::new(a), ByteOffset::new(b)).map_err(|_| ComparisonError::InvalidRange)
}

struct Work { used: u64, limit: u64 }
impl Work {
    fn spend(&mut self, canceled: &mut impl FnMut() -> bool) -> Result<bool, ComparisonError> {
        if canceled() { return Err(ComparisonError::Canceled); }
        if self.used == self.limit { return Ok(false); }
        self.used += 1; Ok(true)
    }
}
fn row(distance: usize) -> usize { distance * (distance + 1) / 2 }
fn previous(trace: &[usize], distance: usize, k: isize) -> Option<usize> {
    if k.unsigned_abs() > distance || (k + distance as isize) % 2 != 0 { return None; }
    let value = *trace.get(row(distance) + ((k + distance as isize) / 2) as usize)?;
    (value != usize::MAX).then_some(value)
}
// Returns the snake's start x and its predecessor endpoint. Paths that leave
// the finite edit grid are ineligible. Ties choose insertion deterministically.
fn predecessor(trace: &[usize], distance: usize, k: isize, n: usize, m: usize) -> Option<(usize, usize, usize)> {
    if distance == 0 { return Some((0, 0, 0)); }
    let right = previous(trace, distance - 1, k - 1).and_then(|x| {
        let y = x as isize + 1 - k;
        (x < n && y >= 0 && y <= m as isize).then_some((x + 1, x, y.max(0) as usize))
    });
    let down = previous(trace, distance - 1, k + 1).and_then(|x| {
        let y = x as isize - k;
        (y > 0 && y <= m as isize).then_some((x, x, y.saturating_sub(1).max(0) as usize))
    });
    match (right, down) {
        (Some(a), Some(b)) => Some(if b.0 >= a.0 { b } else { a }),
        (a, b) => a.or(b),
    }
}
fn span(kind: CorrespondenceKind, a: usize, b: usize, c: usize, d: usize) -> Correspondence {
    Correspondence { kind,
        before: ByteRange::new(ByteOffset::new(a as u64), ByteOffset::new(b as u64)).expect("ordered admitted offsets"),
        after: ByteRange::new(ByteOffset::new(c as u64), ByteOffset::new(d as u64)).expect("ordered admitted offsets") }
}
fn append(items: &mut Vec<Correspondence>, kind: CorrespondenceKind, a: usize, b: usize, c: usize, d: usize) {
    if a == b && c == d { return; }
    if let Some(last) = items.last_mut() {
        if last.kind == kind && last.before.end().get() == a as u64 && last.after.end().get() == c as u64 {
            *last = span(kind, last.before.start().get() as usize, b, last.after.start().get() as usize, d);
            return;
        }
    }
    items.push(span(kind, a, b, c, d));
}
fn reserve<T>(count: usize) -> Result<Vec<T>, ComparisonError> {
    let mut values = Vec::new();
    values.try_reserve_exact(count).map_err(|_| ComparisonError::ResourceDenied)?;
    if values.capacity() > count { return Err(ComparisonError::ResourceDenied); }
    Ok(values)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use fcb_core::{ArenaOwnerId, FileId, SourceRevision};
    fn owner() -> ArenaOwnerId { ArenaOwnerId::new(856).unwrap() }
    fn generation() -> QueryGeneration { QueryGeneration::new(owner(), 1).unwrap() }
    fn capture(rev: u64, bytes: &[u8]) -> CompleteCapture {
        CompleteCapture::new(CaptureRequest::new(FileId::new(owner(), 1).unwrap(), SourceRevision::new(owner(), rev).unwrap()).unwrap(),
            ByteLength::new(bytes.len() as u64), Arc::from(bytes)).unwrap()
    }
    fn budget() -> ResourceBudget { ResourceBudget::new(owner(), ByteLength::new(16 * 1024 * 1024)).unwrap() }
    fn allocation() -> ResourceAllocationId { ResourceAllocationId::new(1).unwrap() }
    fn verify(diff: &CaptureComparison<'_>) {
        let (mut a, mut b) = (diff.before_range.start().get(), diff.after_range.start().get());
        let mut reconstructed = Vec::new();
        for (i, item) in diff.spans().iter().enumerate() {
            assert_eq!(item.before.start().get(), a); assert_eq!(item.after.start().get(), b);
            if item.kind == CorrespondenceKind::Equal {
                assert_eq!(diff.before_bytes(i), diff.after_bytes(i));
                reconstructed.extend_from_slice(diff.before_bytes(i).unwrap());
            } else { reconstructed.extend_from_slice(diff.after_bytes(i).unwrap()); }
            a = item.before.end().get(); b = item.after.end().get();
        }
        assert_eq!(a, diff.before_range.end().get()); assert_eq!(b, diff.after_range.end().get());
        let (start, end) = diff.after_range.as_usize_bounds().unwrap();
        assert_eq!(reconstructed, diff.after.bytes()[start..end]);
    }
    fn distance(a: &[u8], b: &[u8]) -> usize {
        let mut last = vec![0; b.len() + 1];
        for x in a {
            let mut next = vec![0; b.len() + 1];
            for (j, y) in b.iter().enumerate() { next[j + 1] = if x == y { last[j] + 1 } else { last[j + 1].max(next[j]) }; }
            last = next;
        }
        a.len() + b.len() - 2 * last[b.len()]
    }
    #[test]
    fn exhaustive_small_inputs_match_independent_lcs_distance_and_reconstruct_exact_bytes() {
        let strings: Vec<Vec<u8>> = (0..31usize).map(|i| {
            let n = (usize::BITS - (i + 1).leading_zeros() - 1) as usize;
            (0..n).map(|j| b'a' + ((i + 1) >> j & 1) as u8).collect()
        }).collect();
        let budget = budget();
        for a in &strings { for b in &strings {
            let old = capture(1, a); let new = capture(2, b);
            let diff = CaptureComparison::build(&old, &new, generation(), ComparisonLimits::default(), &budget, allocation(), || false).unwrap();
            verify(&diff); assert_eq!(diff.quality(), ComparisonQuality::Exact);
            assert_eq!(diff.stats().edit_distance, Some(distance(a, b)));
        } }
    }
    #[test]
    fn every_work_limit_preserves_ranges_and_never_labels_unexamined_bytes_equal() {
        let old = capture(1, b"prefix-ababab-old-ababab-suffix");
        let new = capture(2, b"prefix-bababa-new-bababa-suffix");
        let budget = budget();
        for max_work in 0..256 {
            let diff = CaptureComparison::build(&old, &new, generation(), ComparisonLimits { max_work, ..Default::default() },
                &budget, allocation(), || false).unwrap();
            verify(&diff); assert!(diff.stats().work_units <= max_work);
            assert_ne!(diff.relation(), ComparisonRelation::Identical);
            if diff.quality() != ComparisonQuality::Exact { assert!(diff.spans().iter().any(|s| s.kind == CorrespondenceKind::Unresolved)); }
        }
    }
    #[test]
    fn edit_limit_retains_known_context_and_explicit_unknown_middle() {
        let old = capture(1, b"same OLD tail"); let new = capture(2, b"same NEW tail");
        let budget = budget();
        let diff = CaptureComparison::build(&old, &new, generation(), ComparisonLimits { max_edit_distance: 0, ..Default::default() },
            &budget, allocation(), || false).unwrap();
        verify(&diff); assert_eq!(diff.quality(), ComparisonQuality::EditLimit);
        assert_eq!(diff.relation(), ComparisonRelation::Different);
        assert_eq!(diff.spans()[1].kind(), CorrespondenceKind::Unresolved);
    }
    #[test]
    fn unchanged_range_mapping_refuses_cross_edit_and_zero_width_ambiguity() {
        let old = capture(1, b"head tail"); let new = capture(2, b"head INSERT tail");
        let budget = budget();
        let diff = CaptureComparison::build(&old, &new, generation(), ComparisonLimits::default(), &budget, allocation(), || false).unwrap();
        let old_tail = ByteRange::new(ByteOffset::new(5), ByteOffset::new(9)).unwrap();
        assert_eq!(diff.corresponding_after(old_tail).unwrap().start().get(), 12);
        assert!(diff.corresponding_after(ByteRange::new(ByteOffset::new(0), ByteOffset::new(9)).unwrap()).is_none());
        assert!(diff.corresponding_after(ByteRange::new(ByteOffset::new(5), ByteOffset::new(5)).unwrap()).is_none());
        assert!(diff.validate_delivery(*new.request(), *old.request(), generation()).is_err());
    }
    #[test]
    fn arbitrary_bytes_utf16_units_and_repeated_lines_remain_original_ranges() {
        let a = [0xff, 0xfe, b'a', 0, 0, 0xd8, 0, 0xdc, 13, 0, 10, 0];
        let b = [0xff, 0xfe, b'b', 0, 0, 0xd8, 0, 0xdc, 13, 0, 10, 0];
        let budget = budget();
        let old = capture(1, &a); let new = capture(2, &b);
        verify(&CaptureComparison::build(&old, &new, generation(), ComparisonLimits::default(), &budget, allocation(), || false).unwrap());
        let old = capture(1, &b"same\n".repeat(4000)); let new = capture(2, &b"else\n".repeat(4000));
        let diff = CaptureComparison::build(&old, &new, generation(), ComparisonLimits { max_work: 1000, ..Default::default() },
            &budget, allocation(), || false).unwrap();
        verify(&diff); assert!(diff.stats().work_units <= 1000);
    }
    #[test]
    fn denied_and_canceled_candidates_release_capacity_without_a_partial_report() {
        let old = capture(1, b"abc"); let new = capture(2, b"def");
        let tiny = ResourceBudget::new(owner(), ByteLength::new(1)).unwrap();
        assert!(matches!(CaptureComparison::build(&old, &new, generation(), ComparisonLimits::default(), &tiny, allocation(), || false), Err(ComparisonError::ResourceDenied)));
        let budget = budget();
        assert!(matches!(CaptureComparison::build(&old, &new, generation(), ComparisonLimits::default(), &budget, allocation(),
            || budget.accounting().reserved().get() > 0), Err(ComparisonError::Canceled)));
        assert_eq!(budget.accounting().reserved().get(), 0);
    }
    fn selected(start: u64, end: u64) -> ByteRange {
        ByteRange::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap()
    }

    #[test]
    fn edit_limited_diff_recovers_shifted_interior_without_claiming_a_shortest_script() {
        // One frontier cell and one permitted interior anchor. The verified
        // block includes line breaks, NUL and bytes that are invalid UTF-8.
        let shared = b"fn unchanged() {\n    return retained_source();\n}\n\0\xff".repeat(12);
        let mut a = vec![b'A'; 160]; a.extend_from_slice(&shared); a.extend_from_slice(&[b'C'; 160]);
        let mut b = vec![b'B'; 380]; b.extend_from_slice(&shared); b.extend_from_slice(&[b'D'; 260]);
        let old = capture(1, &a); let new = capture(2, &b);
        let diff = CaptureComparison::build(&old, &new, generation(), ComparisonLimits {
            max_edit_distance: 0, ..Default::default() }, &budget(), allocation(), || false).unwrap();
        verify(&diff);
        assert_eq!(diff.quality(), ComparisonQuality::EditLimit);
        assert_eq!(diff.stats().edit_distance, None);
        assert_eq!(diff.stats().frontier_cells, 0, "length difference exceeds the edit bound");
        let shared_range = selected(160, (160 + shared.len()) as u64);
        // Repeated input permits more than one alignment. A separately
        // verified slice must still equal the exact bytes it maps to.
        let equal = diff.spans().iter().find(|span| span.kind() == CorrespondenceKind::Equal).unwrap();
        assert!(equal.before().len().get() >= 200);
        assert!(equal.before().start() >= shared_range.start() && equal.before().end() <= shared_range.end());
        assert_eq!(diff.corresponding_after(equal.before()), Some(equal.after()));
        assert!(diff.corresponding_after(selected(0, shared_range.end().get())).is_none());
        assert_eq!(diff.spans().len(), 3);
    }

    #[test]
    fn edit_limited_anchor_probe_is_bounded_and_obeys_cancellation() {
        let old = capture(1, &b"old source 0123456789\n".repeat(300));
        let new = capture(2, &b"new content ABCDEFGH!".repeat(300));
        for limit in [0, 3, 33, 100, 2048, 8192] {
            let diff = CaptureComparison::build(&old, &new, generation(), ComparisonLimits {
                max_edit_distance: 0, max_work: limit, ..Default::default() },
                &budget(), allocation(), || false).unwrap();
            verify(&diff);
            assert!(diff.stats().work_units <= limit);
            assert!(diff.spans().iter().all(|s| s.kind() == CorrespondenceKind::Unresolved));
        }
        let mut polls = 0;
        let b = budget();
        let stopped = CaptureComparison::build(&old, &new, generation(), ComparisonLimits {
            max_edit_distance: 0, ..Default::default() }, &b, allocation(), || { polls += 1; polls > 70 });
        assert!(matches!(stopped, Err(ComparisonError::Canceled)));
        assert_eq!(b.accounting().reserved().get(), 0);
    }

    fn range_limits() -> ComparisonLimits {
        ComparisonLimits { max_source_bytes: MAX_DIFF_RANGE_BYTES, ..Default::default() }
    }
    #[test]
    fn selected_ranges_in_large_captures_partition_original_offsets_and_keep_full_identity() {
        let start = MAX_DIFF_SOURCE_BYTES + 7;
        let mut a = vec![b'a'; start]; a.extend_from_slice(b"head old tail"); a.extend_from_slice(b"outside");
        let mut b = vec![b'b'; start + 5]; b.extend_from_slice(b"head new tail"); b.extend_from_slice(b"different outside");
        let old = capture(1, &a); let new = capture(2, &b);
        let budget = budget();
        assert!(matches!(CaptureComparison::build(&old, &new, generation(), ComparisonLimits::default(),
            &budget, allocation(), || false), Err(ComparisonError::Limits)));
        let old_range = selected(start as u64, start as u64 + 13);
        let new_range = selected(start as u64 + 5, start as u64 + 18);
        let diff = CaptureComparison::build_ranges(&old, &new, old_range, new_range,
            generation(), range_limits(), &budget, allocation(), || false).unwrap();
        verify(&diff);
        assert_eq!(diff.quality(), ComparisonQuality::Exact);
        assert_eq!(diff.relation(), ComparisonRelation::Different);
        assert_eq!(diff.stats().edit_distance, Some(6));
        assert!(std::ptr::eq(diff.before(), &old)); assert!(std::ptr::eq(diff.after(), &new));
        assert_eq!(diff.before_range(), old_range); assert_eq!(diff.after_range(), new_range);
        assert_eq!(diff.corresponding_after(selected(start as u64, start as u64 + 4)),
            Some(selected(start as u64 + 5, start as u64 + 9)));
        assert!(diff.corresponding_after(selected(0, 1)).is_none());
    }
    #[test]
    fn range_completeness_excludes_outside_bytes_and_supports_empty_and_split_encoding_edges() {
        let old = capture(1, &[0xff, 0xfe, 0x61, 0, 0, 0xd8, 0, 0xdc, 0xff]);
        let new = capture(2, &[9, 9, 9, 0x61, 0, 0, 0xd8, 0, 0xdc, 3]);
        let budget = budget();
        for (a, b) in [(selected(3, 7), selected(4, 8)),
            (selected(9, 9), selected(10, 10)), (selected(3, 3), selected(4, 8)),
            (selected(3, 7), selected(4, 4))] {
            let diff = CaptureComparison::build_ranges(&old, &new, a, b,
                generation(), range_limits(), &budget, allocation(), || false).unwrap();
            verify(&diff); assert_eq!(diff.quality(), ComparisonQuality::Exact);
            if a.len() == b.len() { assert_eq!(diff.relation(), ComparisonRelation::Identical); }
            else { assert_eq!(diff.relation(), ComparisonRelation::Different); }
        }
    }
    #[test]
    fn bounded_range_refinement_keeps_absolute_unresolved_spans_and_refuses_invalid_inputs() {
        let old = capture(1, b"outside same OLD tail"); let new = capture(2, b"other same NEW tail");
        let budget = budget();
        for max_work in 0..80 {
            let diff = CaptureComparison::build_ranges(&old, &new, selected(8, 21), selected(6, 19),
                generation(), ComparisonLimits { max_work, ..range_limits() },
                &budget, allocation(), || false).unwrap();
            verify(&diff); assert!(diff.stats().work_units <= max_work);
            assert_ne!(diff.relation(), ComparisonRelation::Identical);
        }
        assert!(matches!(CaptureComparison::build_ranges(&old, &new, selected(0, 22), selected(0, 1),
            generation(), range_limits(), &budget, allocation(), || false), Err(ComparisonError::InvalidRange)));
        assert!(matches!(CaptureComparison::build_ranges(&old, &new, selected(u64::MAX, u64::MAX), selected(0, 1),
            generation(), range_limits(), &budget, allocation(), || false), Err(ComparisonError::InvalidRange)));
        assert!(matches!(CaptureComparison::build_ranges(&old, &new, selected(0, MAX_DIFF_RANGE_BYTES as u64 + 1),
            selected(0, 1), generation(), range_limits(), &budget, allocation(), || false), Err(ComparisonError::Limits)));
        assert!(matches!(CaptureComparison::build_ranges(&old, &new, selected(0, 1), selected(0, 1),
            generation(), range_limits(), &budget, allocation(), || true), Err(ComparisonError::Canceled)));
    }

}
