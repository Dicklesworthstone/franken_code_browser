#![forbid(unsafe_code)]

//! Search does not need line breaking, a viewport or the rendered fixture.
//! Use the same upstream AST and source map as the preview, audit every block
//! once, then retain only the heading anchors and verified original ranges.

use std::mem::size_of;
use crate::{DocumentSourceMap, HeadingSourceAnchor, SourceSpan};
use super::{ByteLength, ByteRange, CompleteCapture, DocumentReadError, DocumentSourceEncoding,
    MAX_HEADING_SEARCH_SOURCE_BYTES, ResourceAllocationId, ResourceBudget, ResourceLease,
    document_parse_workspace, heading_provenance::{audit_blocks, audit_map, parse}};

const MAX_BLOCKS: usize = 8192;
const MAX_MAP_ITEMS: usize = 32768;
const MAX_HEADINGS: usize = 4096;

/// A completely audited inventory over one immutable observation. Repeated
/// titles and even colliding slugs stay in source order. Their ordinals and
/// original byte ranges distinguish them without a slug lookup.
pub struct HeadingCatalog<'capture> {
    capture: &'capture CompleteCapture,
    headings: Vec<HeadingSourceAnchor>,
    ranges: Vec<ByteRange>,
    _lease: ResourceLease,
}

impl<'capture> HeadingCatalog<'capture> {
    /// Bounded worker operation. Poll around the synchronous upstream calls
    /// and throughout validation. A refused input never yields a prefix.
    pub fn prepare(capture: &'capture CompleteCapture, budget: &ResourceBudget,
        allocation: ResourceAllocationId, canceled: impl FnMut() -> bool)
        -> Result<Self, DocumentReadError> {
        Self::prepare_with_limit(capture, MAX_HEADING_SEARCH_SOURCE_BYTES, budget, allocation, canceled)
    }

    /// Preserve a host's smaller per-file limit independently for original
    /// bytes and decoded UTF-8. A UTF-16 capture can fit while its text cannot.
    pub fn prepare_with_limit(capture: &'capture CompleteCapture, max_bytes: usize,
        budget: &ResourceBudget, allocation: ResourceAllocationId, mut canceled: impl FnMut() -> bool)
        -> Result<Self, DocumentReadError> {
        if max_bytes > MAX_HEADING_SEARCH_SOURCE_BYTES { return Err(DocumentReadError::InvalidLimits); }
        check(&mut canceled)?;
        let owner = capture.request().file().owner();
        if owner != budget.domain() { return Err(DocumentReadError::OwnerMismatch); }
        let bytes = capture.bytes();
        if bytes.len() > max_bytes { return Err(DocumentReadError::SourceLimit); }
        let base = DocumentSourceEncoding::workspace(bytes)?.checked_add(256 * 1024)
            .ok_or(DocumentReadError::ResourceDenied)?;
        let lease = budget.try_reserve_managed(owner, allocation, ByteLength::new(base as u64))
            .map_err(|_| DocumentReadError::ResourceDenied)?;
        let encoding = DocumentSourceEncoding::build(bytes, max_bytes)?;
        check(&mut canceled)?;
        let source = encoding.text(bytes)?;
        // Account for expanded reference definitions in the decoded input.
        // The full AST overlaps only one isolated reparse at a time. Release
        // the last slice before requesting space for the upstream source map.
        let charge = base.checked_add(document_parse_workspace(source.as_bytes())?)
            .ok_or(DocumentReadError::ResourceDenied)?;
        resize(&lease, charge)?;
        let parsed = parse(source, &mut canceled)?;
        if parsed.blocks.len() > MAX_BLOCKS { return Err(DocumentReadError::EngineBudget); }
        audit_blocks(source, &parsed, &lease, charge, &mut canceled)?;
        // Keep tiny documents usable in small host budgets too. The parser
        // envelope already accounts for reference amplification. Supplement
        // it with the reader's per-item allowance for the transient map.
        let map_items = MAX_MAP_ITEMS.min(source.len() * 4 + 1);
        let map_charge = charge.checked_add(map_items * 512)
            .and_then(|n| n.checked_add(source.len() * 8))
            .ok_or(DocumentReadError::ResourceDenied)?;
        resize(&lease, map_charge)?;
        check(&mut canceled)?;
        let map = DocumentSourceMap::from_spanned_document(&parsed, source)
            .map_err(|_| DocumentReadError::InvalidOutput)?;
        check(&mut canceled)?;
        if map.elements().len() > map_items || map.headings().len() > MAX_HEADINGS {
            return Err(DocumentReadError::EngineBudget);
        }
        audit_map(source, &parsed, &map, &mut canceled)?;
        drop(parsed);

        // The map owns its anchors. Admit their exact copy alongside the
        // working set before allocation, then shed the decoder and map.
        let count = map.headings().len();
        let mut retained = size_of::<Self>() + count * (size_of::<HeadingSourceAnchor>() + size_of::<ByteRange>());
        for heading in map.headings() {
            check(&mut canceled)?;
            retained = retained.checked_add(heading.title.len())
                .and_then(|n| n.checked_add(heading.slug.len())).ok_or(DocumentReadError::ResourceDenied)?;
        }
        resize(&lease, map_charge.checked_add(retained).ok_or(DocumentReadError::ResourceDenied)?)?;
        let mut headings = Vec::new();
        let mut ranges = Vec::new();
        headings.try_reserve_exact(count).map_err(|_| DocumentReadError::ResourceDenied)?;
        ranges.try_reserve_exact(count).map_err(|_| DocumentReadError::ResourceDenied)?;
        if headings.capacity() > count || ranges.capacity() > count { return Err(DocumentReadError::ResourceDenied); }
        for heading in map.headings() {
            check(&mut canceled)?;
            ranges.push(encoding.original_span(bytes, heading.source_span)?);
            let owned = heading.clone();
            if owned.title.capacity() > owned.title.len() || owned.slug.capacity() > owned.slug.len() {
                return Err(DocumentReadError::ResourceDenied);
            }
            headings.push(owned);
        }
        drop(map);
        drop(encoding);
        resize(&lease, retained)?;
        check(&mut canceled)?;
        Ok(Self { capture, headings, ranges, _lease: lease })
    }

    pub fn capture(&self) -> &CompleteCapture { self.capture }
    pub fn headings(&self) -> &[HeadingSourceAnchor] { &self.headings }

    /// Map only complete qualified heading spans. Neither caller-supplied
    /// subranges nor other blocks are authorized by a heading inventory.
    pub fn original_span(&self, span: SourceSpan) -> Result<ByteRange, DocumentReadError> {
        let index = self.headings.binary_search_by_key(&span.start, |h| h.source_span.start)
            .map_err(|_| DocumentReadError::InvalidRange)?;
        if self.headings[index].source_span != span { return Err(DocumentReadError::InvalidRange); }
        Ok(self.ranges[index])
    }
}

fn resize(lease: &ResourceLease, bytes: usize) -> Result<(), DocumentReadError> {
    lease.reconcile(ByteLength::new(bytes as u64)).map_err(|_| DocumentReadError::ResourceDenied)
}

fn check(canceled: &mut impl FnMut() -> bool) -> Result<(), DocumentReadError> {
    if canceled() { Err(DocumentReadError::Canceled) } else { Ok(()) }
}
