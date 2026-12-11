#![forbid(unsafe_code)]

//! Personal passages backed by bounded observed extents. These are neither
//! complete sources nor pane/history locations. Stored paths and origin IDs
//! describe old evidence and never authorize a live path or identity lookup.

use super::*;
use fcb_core::QueryGeneration;
use fcb_source::{CaptureRequest, DetectedEncoding, MappingSpan};
use crate::search::extents::{ExtentConsistency, ExtentError, ExtentText, ExtentViewError, ObservedExtent, MAX_EXTENT_TEXT_BYTES};
#[cfg(feature = "snapshot")]
use crate::store::envelope::{Sha256, Sha256Digest};

pub struct DeskObservation {
    pub(super) id: u64,
    // Process-local dedup authority is never serialized. Restored numeric
    // origin IDs may have been reused by a later host process.
    pub(super) live_import: bool,
    pub(super) origin_owner: ArenaOwnerId,
    pub(super) origin_file: u64,
    pub(super) origin_observation: u64,
    pub(super) path: Vec<u8>,
    pub(super) encoding: DetectedEncoding,
    pub(super) extent: ObservedExtent,
    #[cfg(feature = "snapshot")]
    pub(super) extent_sha256: Sha256Digest,
}
impl DeskObservation {
    pub const fn id(&self) -> u64 { self.id }
    pub const fn origin_owner(&self) -> ArenaOwnerId { self.origin_owner }
    pub const fn origin_file(&self) -> u64 { self.origin_file }
    pub const fn origin_observation(&self) -> u64 { self.origin_observation }
    pub fn path_bytes(&self) -> &[u8] { &self.path }
    pub const fn encoding(&self) -> DetectedEncoding { self.encoding }
    pub fn extent(&self) -> &ObservedExtent { &self.extent }
    #[cfg(feature = "snapshot")]
    pub const fn extent_sha256(&self) -> Sha256Digest { self.extent_sha256 }
}

/// A passage preserves the selection semantics under which it was admitted.
/// Original-byte passages have no promised Unicode projection, even when their
/// bytes happen to decode under the observation's recorded display encoding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeskObservedPassageKind { DecodedText, OriginalBytes }

#[derive(Debug)]
pub struct DeskObservedPassage {
    pub(super) id: u64,
    pub(super) observation: u64,
    pub(super) selection: ByteRange,
    pub(super) kind: DeskObservedPassageKind,
    pub(super) label: String,
    pub(super) body: String,
    pub(super) update_sequence: u64,
}
impl DeskObservedPassage {
    pub const fn id(&self) -> u64 { self.id }
    pub const fn observation(&self) -> u64 { self.observation }
    pub const fn selection(&self) -> ByteRange { self.selection }
    pub const fn kind(&self) -> DeskObservedPassageKind { self.kind }
    pub fn label(&self) -> &str { &self.label }
    pub fn body(&self) -> &str { &self.body }
    pub const fn update_sequence(&self) -> u64 { self.update_sequence }
    pub(super) fn try_copy(&self) -> Result<Self, DeskError> {
        Ok(Self { id: self.id, observation: self.observation, selection: self.selection, kind: self.kind,
            label: personal_text(&self.label, MAX_BOOKMARK_LABEL_BYTES)?,
            body: personal_text(&self.body, MAX_ANNOTATION_BODY_BYTES)?,
            update_sequence: self.update_sequence })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeskObservationChange {
    pub change: DeskChange,
    pub observation: u64,
    pub passage: u64,
    pub next_source_identity: u64,
}

impl ReadingDesk {
    pub fn observations(&self) -> impl ExactSizeIterator<Item = &DeskObservation> {
        self.state.observations.iter().map(Arc::as_ref)
    }
    pub fn observed_passages(&self) -> &[DeskObservedPassage] { &self.state.observed_passages }
    pub fn observation(&self, expected: u64, id: u64) -> Result<&DeskObservation, DeskError> {
        self.validate(expected)?;
        self.state.observations.iter().find(|o| o.id == id).map(Arc::as_ref)
            .ok_or(DeskError::MissingObservation)
    }
    /// Pin an accepted observation's existing immutable backing and provenance.
    /// The returned reference confers no current-path access. A host retaining a
    /// collection admits its own bounded descriptors before cloning references.
    pub fn retained_observation(&self, expected: u64, id: u64) -> Result<Arc<DeskObservation>, DeskError> {
        self.validate(expected)?;
        self.state.observations.iter().find(|o| o.id == id).cloned().ok_or(DeskError::MissingObservation)
    }
    pub fn observed_passage(&self, expected: u64, id: u64) -> Result<&DeskObservedPassage, DeskError> {
        self.validate(expected)?;
        self.state.observed_passages.iter().find(|p| p.id == id).ok_or(DeskError::MissingPassage)
    }

    /// Retain exactly one reviewed selection and its decoder context. Repeated
    /// selections of the same immutable observation share one payload. Origin
    /// identity conflicts compare actual bytes and metadata, not only a digest.
    pub fn import_observation(&mut self, expected: u64, attempt: u64, extent: &ObservedExtent,
        path: &[u8], encoding: DetectedEncoding, selection: ByteRange,
        first_source_identity: u64, allocation: ResourceAllocationId,
        canceled: impl FnMut() -> bool) -> Result<DeskObservationChange, DeskError> {
        self.import_observation_kind(expected, attempt, extent, path, encoding, selection,
            first_source_identity, allocation, DeskObservedPassageKind::DecodedText, canceled)
    }

    /// Retain a reviewed original-byte selection without decoding it. Endpoints
    /// may split a BOM, scalar or malformed unit; the saved kind prevents later
    /// text APIs from interpreting those bytes as an accepted Unicode passage.
    /// Encoding remains observation provenance, not a text selection contract.
    /// `Unsupported` records that no decoder was selected or supported. That
    /// value is admitted only for original bytes and never authorizes text.
    pub fn import_observation_bytes(&mut self, expected: u64, attempt: u64, extent: &ObservedExtent,
        path: &[u8], encoding: DetectedEncoding, selection: ByteRange,
        first_source_identity: u64, allocation: ResourceAllocationId,
        canceled: impl FnMut() -> bool) -> Result<DeskObservationChange, DeskError> {
        self.import_observation_kind(expected, attempt, extent, path, encoding, selection,
            first_source_identity, allocation, DeskObservedPassageKind::OriginalBytes, canceled)
    }

    fn import_observation_kind(&mut self, expected: u64, attempt: u64, extent: &ObservedExtent,
        path: &[u8], encoding: DetectedEncoding, selection: ByteRange,
        first_source_identity: u64, allocation: ResourceAllocationId, kind: DeskObservedPassageKind,
        mut canceled: impl FnMut() -> bool) -> Result<DeskObservationChange, DeskError> {
        let mut next = self.begin(expected, attempt, &mut canceled)?;
        if first_source_identity == 0 { return Err(DeskError::IdentityExhausted); }
        if path.is_empty() || path.len() > MAX_READING_PATH_BYTES { return Err(DeskError::InvalidLocation); }
        if encoding == DetectedEncoding::Unsupported && kind != DeskObservedPassageKind::OriginalBytes {
            return Err(DeskError::InvalidLocation);
        }
        validate_selection_range(extent, selection)?;
        if personal_count(&next) == self.limits.bookmarks { return Err(DeskError::BookmarkLimit); }
        let origin = extent.request();
        let mut existing = None;
        for old in next.observations.iter().filter(|o| o.live_import && o.origin_owner == origin.file().owner()
            && o.origin_file == origin.file().get() && o.origin_observation == origin.revision().get()) {
            check(&mut canceled)?;
            // One search observation can retain several bounded excerpts. Keep
            // separate local rows for different requested/captured extents,
            // while rejecting conflicting meanings or bytes in any overlap.
            if old.path != path || old.encoding != encoding || !compatible_evidence(&old.extent, extent, &mut canceled)? {
                return Err(DeskError::IdentityConflict);
            }
            if old.extent.request().range() == extent.request().range() && old.extent.range() == extent.range() {
                existing = Some(old);
            }
        }
        let id = if let Some(old) = existing {
            old.id
        } else {
            if self.retained_source_count() == self.limits.sources { return Err(DeskError::SourceLimit); }
            let bytes = extent.bytes().len() as u64;
            if bytes > self.limits.source_bytes { return Err(DeskError::SourceLimit); }
            if bytes > self.limits.retained_bytes.saturating_sub(self.retained_source_bytes()) {
                return Err(DeskError::RetainedByteLimit);
            }
            let identity = self.next_source_identity()?.max(first_source_identity);
            identity.checked_add(1).ok_or(DeskError::IdentityExhausted)?;
            self.source_high_water = identity;
            let id = next.next_observation;
            next.next_observation = id.checked_add(1).filter(|_| id != 0).ok_or(DeskError::IdentityExhausted)?;
            id
        };
        if kind == DeskObservedPassageKind::DecodedText {
            // Decode in the origin owner's domain while charging the full
            // scratch reservation to this desk. Raw selections reserve none.
            // Drop scratch before reusing the allocation for retained bytes.
            let scratch = self.budget.try_reserve_managed(self.owner, allocation,
                ByteLength::new(decode_charge(selection)?)).map_err(|_| DeskError::ResourceDenied)?;
            validate_selection_with_scratch(extent, encoding, selection, &mut canceled)?;
            drop(scratch);
        }
        if existing.is_none() {
            let identity = self.source_high_water;
            let request = rebound_request(extent.request(), self.owner, identity)?;
            let charge = extent.bytes().len() + path.len() + size_of::<DeskObservation>() + 1024;
            let lease = self.budget.try_reserve_managed(self.owner, allocation, ByteLength::new(charge as u64))
                .map_err(|_| DeskError::ResourceDenied)?;
            let restored = ObservedExtent::restore_recorded(request, extent.range(), extent.observed_length(),
                extent.final_length(), extent.consistency(), extent.bytes(), lease).map_err(extent_error)?;
            let path = owned_path(path)?;
            #[cfg(feature = "snapshot")]
            let extent_sha256 = hash_extent(restored.bytes(), &mut canceled)?;
            next.observations.push(Arc::new(DeskObservation { id, live_import: true, origin_owner: origin.file().owner(),
                origin_file: origin.file().get(), origin_observation: origin.revision().get(), path,
                encoding, extent: restored,
                #[cfg(feature = "snapshot")]
                extent_sha256,
            }));
        }
        let passage = next.next_bookmark;
        next.next_bookmark = passage.checked_add(1).filter(|_| passage != 0).ok_or(DeskError::IdentityExhausted)?;
        next.observed_passages.push(DeskObservedPassage { id: passage, observation: id, selection, kind,
            label: personal_text("Retained passage", MAX_BOOKMARK_LABEL_BYTES)?, body: String::new(), update_sequence: 1 });
        let next_source_identity = self.next_source_identity()?.max(first_source_identity);
        let change = self.publish(next, attempt, None, &mut canceled)?;
        Ok(DeskObservationChange { change, observation: id, passage, next_source_identity })
    }

    /// Decode only the retained selected range. Boundary adjustment is refused:
    /// text and original bytes must still describe exactly the saved selection.
    pub fn read_observed_passage(&self, expected: u64, id: u64, allocation: ResourceAllocationId,
        mut canceled: impl FnMut() -> bool) -> Result<ExtentText, DeskError> {
        let passage = self.observed_passage(expected, id)?;
        check(&mut canceled)?;
        if passage.kind == DeskObservedPassageKind::OriginalBytes { return Err(DeskError::SelectionMismatch); }
        let observation = self.observation(expected, passage.observation)?;
        let text = decode_selection(&observation.extent, observation.encoding, passage.selection,
            &self.budget, allocation, &mut canceled)?;
        check(&mut canceled)?;
        Ok(text)
    }

    /// Check one explicitly chosen retained destination without changing personal
    /// state, pane selection, history, attempts or source identities. Equal bytes
    /// only establish a candidate; the host still owns any later confirmation.
    /// Original-byte passages need no decoder and may keep split source units.
    pub fn validate_observed_passage_destination(&self, expected: u64, id: u64,
        expected_update_sequence: u64, pane: DeskPaneId, file: FileId, revision: SourceRevision,
        selection: ByteRange, allocations: [ResourceAllocationId; 2],
        mut canceled: impl FnMut() -> bool) -> Result<(), DeskError> {
        let passage = self.observed_passage(expected, id)?;
        check(&mut canceled)?;
        if passage.update_sequence != expected_update_sequence { return Err(DeskError::StalePassage); }
        if file.owner() != self.owner || revision.owner() != self.owner { return Err(DeskError::OwnerMismatch); }
        let at = self.location(pane, expected)?;
        if at.file != file || at.revision != revision { return Err(DeskError::StaleRevision); }
        let target = self.retained_capture(expected, file, revision)?;
        if selection.is_empty() || selection.len() != passage.selection.len()
            || selection.len().get() > MAX_EXTENT_TEXT_BYTES as u64 {
            return Err(DeskError::SelectionMismatch);
        }
        let observation = self.observation(expected, passage.observation)?;
        let before = observation.extent.range_bytes(passage.selection).map_err(extent_error)?;
        let (start, end) = selection.as_usize_bounds().map_err(|_| DeskError::InvalidLocation)?;
        let after = target.bytes().get(start..end).ok_or(DeskError::InvalidLocation)?;
        // Old offsets can exceed usize or 4 GiB; only the extent's checked LOCAL
        // offsets are converted to slices. Compare every original byte, polling
        // bounded chunks even when the selected passage exceeds the finder prefix.
        for (before, after) in before.chunks(4096).zip(after.chunks(4096)) {
            check(&mut canceled)?;
            if before != after { return Err(DeskError::SelectionMismatch); }
        }
        if passage.kind == DeskObservedPassageKind::OriginalBytes { return check(&mut canceled); }
        let encoding = fcb_source::detect_encoding(target.bytes());
        if !compatible_passage_encoding(observation.encoding, encoding) {
            return Err(DeskError::SelectionMismatch);
        }
        // Retain only the selected range and its scalar/CRLF context while
        // validating text boundaries. Never decode or copy the complete target.
        let context = ByteRange::new(ByteOffset::new(selection.start().get().saturating_sub(8)),
            ByteOffset::new(selection.end().get().saturating_add(8).min(target.bytes().len() as u64)))
            .map_err(|_| DeskError::InvalidLocation)?;
        let (first, last) = context.as_usize_bounds().map_err(|_| DeskError::InvalidLocation)?;
        let request = CaptureRequest::new(file, revision).and_then(|request| request.with_range(context))
            .map_err(|_| DeskError::InvalidLocation)?;
        check(&mut canceled)?;
        let extent = ObservedExtent::from_bytes(request, ByteLength::new(target.bytes().len() as u64),
            &target.bytes()[first..last], &self.budget, allocations[0]).map_err(extent_error)?;
        let _text = decode_selection(&extent, encoding, selection, &self.budget, allocations[1], &mut canceled)?;
        check(&mut canceled)
    }

    /// Confirm a reader-chosen exact copy in a retained complete capture. This
    /// is one personal-state transaction: keep the passage identity, kind and
    /// note text, advance its sequence, and replace only its observed evidence.
    /// The new bounded extent records host-supplied bytes and the target's UTF-8
    /// logical label. That label is descriptive, never a native path or grant.
    pub fn reattach_observed_passage_range(&mut self, expected: u64, attempt: u64,
        id: u64, expected_update_sequence: u64, pane: DeskPaneId, file: FileId,
        revision: SourceRevision, selection: ByteRange, first_source_identity: u64,
        allocations: [ResourceAllocationId; 2], mut canceled: impl FnMut() -> bool)
        -> Result<DeskObservationChange, DeskError> {
        let mut next = self.begin(expected, attempt, &mut canceled)?;
        if first_source_identity == 0 { return Err(DeskError::IdentityExhausted); }
        self.validate_observed_passage_destination(expected, id, expected_update_sequence,
            pane, file, revision, selection, allocations, &mut canceled)?;
        let index = next.observed_passages.iter().position(|passage| passage.id == id)
            .ok_or(DeskError::MissingPassage)?;
        let old_id = next.observed_passages[index].observation;
        let sequence = next.observed_passages[index].update_sequence.checked_add(1)
            .ok_or(DeskError::IdentityExhausted)?;
        let old_unshared = !next.observed_passages.iter().any(|passage| passage.id != id && passage.observation == old_id);
        let old_bytes = next.observations.iter().find(|observation| observation.id == old_id)
            .ok_or(DeskError::MissingObservation)?.extent.bytes().len() as u64;
        let target = source(&next, file, revision)?;
        let label = target.logical_path().as_bytes();
        if label.is_empty() || label.len() > MAX_READING_PATH_BYTES { return Err(DeskError::InvalidLocation); }
        let length = ByteLength::new(target.bytes().len() as u64);
        let context = ByteRange::new(ByteOffset::new(selection.start().get().saturating_sub(8)),
            ByteOffset::new(selection.end().get().saturating_add(8).min(length.get())))
            .map_err(|_| DeskError::InvalidLocation)?;
        let bytes = context.len().get();
        if bytes > self.limits.source_bytes
            || self.retained_source_count() - usize::from(old_unshared) >= self.limits.sources {
            return Err(DeskError::SourceLimit);
        }
        let kept_bytes = self.retained_source_bytes() - if old_unshared { old_bytes } else { 0 };
        if bytes > self.limits.retained_bytes.saturating_sub(kept_bytes) {
            return Err(DeskError::RetainedByteLimit);
        }
        let identity = self.next_source_identity()?.max(first_source_identity);
        let next_source_identity = identity.checked_add(1).ok_or(DeskError::IdentityExhausted)?;
        let observation = next.next_observation;
        let next_observation = observation.checked_add(1).filter(|_| observation != 0)
            .ok_or(DeskError::IdentityExhausted)?;
        self.source_high_water = identity;
        let original = CaptureRequest::new(file, revision).and_then(|request| request.with_range(context))
            .map_err(|_| DeskError::InvalidLocation)?;
        let request = rebound_request(original, self.owner, identity)?;
        let encoding = fcb_source::detect_encoding(target.bytes());
        let charge = bytes.checked_add((label.len() + size_of::<DeskObservation>() + 1024) as u64)
            .ok_or(DeskError::ResourceDenied)?;
        // The old accepted state and any independent old view still own their
        // leases. Reserve the entire new evidence before copying or removing
        // the candidate state's old descriptor; no logical quota masks overlap.
        let lease = self.budget.try_reserve_managed(self.owner, allocations[0], ByteLength::new(charge))
            .map_err(|_| DeskError::ResourceDenied)?;
        let path = owned_path(label)?;
        let (start, end) = context.as_usize_bounds().map_err(|_| DeskError::InvalidLocation)?;
        check(&mut canceled)?;
        let extent = ObservedExtent::restore_recorded(request, context, length, Some(length),
            ExtentConsistency::HostSupplied, &target.bytes()[start..end], lease).map_err(extent_error)?;
        #[cfg(feature = "snapshot")]
        let extent_sha256 = hash_extent(extent.bytes(), &mut canceled)?;
        let fresh = Arc::new(DeskObservation { id: observation, live_import: false,
            origin_owner: self.owner, origin_file: file.get(), origin_observation: revision.get(),
            path, encoding, extent,
            #[cfg(feature = "snapshot")]
            extent_sha256,
        });
        next.next_observation = next_observation;
        // At the source-slot limit an unshared old row can be replaced without
        // growing the precharged Vec. A shared old observation stays intact.
        if old_unshared { next.observations.retain(|old| old.id != old_id); }
        next.observations.push(fresh);
        let passage = &mut next.observed_passages[index];
        passage.observation = observation;
        passage.selection = selection;
        passage.update_sequence = sequence;
        let change = self.publish(next, attempt, None, &mut canceled)?;
        Ok(DeskObservationChange { change, observation, passage: id, next_source_identity })
    }

    pub fn edit_observed_passage(&mut self, expected: u64, attempt: u64, id: u64,
        expected_update_sequence: u64, label: &str, body: &str,
        mut canceled: impl FnMut() -> bool) -> Result<DeskChange, DeskError> {
        let mut next = self.begin(expected, attempt, &mut canceled)?;
        let passage = next.observed_passages.iter_mut().find(|p| p.id == id).ok_or(DeskError::MissingPassage)?;
        if passage.update_sequence != expected_update_sequence { return Err(DeskError::StalePassage); }
        validate_personal_text(label, body)?;
        let sequence = passage.update_sequence.checked_add(1).ok_or(DeskError::IdentityExhausted)?;
        passage.label = personal_text(label, MAX_BOOKMARK_LABEL_BYTES)?;
        passage.body = personal_text(body, MAX_ANNOTATION_BODY_BYTES)?;
        passage.update_sequence = sequence;
        self.publish(next, attempt, None, &mut canceled)
    }
    pub fn forget_observed_passage(&mut self, expected: u64, attempt: u64, id: u64,
        expected_update_sequence: u64, mut canceled: impl FnMut() -> bool) -> Result<DeskChange, DeskError> {
        let mut next = self.begin(expected, attempt, &mut canceled)?;
        let index = next.observed_passages.iter().position(|p| p.id == id).ok_or(DeskError::MissingPassage)?;
        if next.observed_passages[index].update_sequence != expected_update_sequence { return Err(DeskError::StalePassage); }
        next.observed_passages.remove(index);
        self.publish(next, attempt, None, &mut canceled)
    }
}

fn compatible_passage_encoding(before: DetectedEncoding, after: DetectedEncoding) -> bool {
    matches!((before, after), (DetectedEncoding::Utf8 { .. }, DetectedEncoding::Utf8 { .. })
        | (DetectedEncoding::Utf16Le, DetectedEncoding::Utf16Le)
        | (DetectedEncoding::Utf16Be, DetectedEncoding::Utf16Be))
}

fn compatible_evidence(a: &ObservedExtent, b: &ObservedExtent, canceled: &mut impl FnMut() -> bool)
    -> Result<bool, DeskError> {
    if a.observed_length() != b.observed_length() || a.final_length() != b.final_length()
        || a.consistency() != b.consistency() { return Ok(false); }
    let start = a.range().start().max(b.range().start());
    let end = a.range().end().min(b.range().end());
    if start >= end { return Ok(true); }
    let overlap = ByteRange::new(start, end).map_err(|_| DeskError::InvalidLocation)?;
    let left = a.range_bytes(overlap).map_err(extent_error)?;
    let right = b.range_bytes(overlap).map_err(extent_error)?;
    // Existing rows and payload are already bounded by DeskLimits. Compare
    // borrowed slices without allocation and poll through larger overlaps.
    for (left, right) in left.chunks(4096).zip(right.chunks(4096)) {
        check(canceled)?;
        if left != right { return Ok(false); }
    }
    Ok(true)
}
pub(super) fn rebound_request(original: CaptureRequest, owner: ArenaOwnerId, identity: u64)
    -> Result<CaptureRequest, DeskError> {
    let request = CaptureRequest::new(FileId::new(owner, identity).map_err(|_| DeskError::IdentityExhausted)?,
        SourceRevision::new(owner, identity).map_err(|_| DeskError::IdentityExhausted)?)
        .map_err(|_| DeskError::InvalidLocation)?;
    match original.range() {
        Some(range) => request.with_range(range).map_err(|_| DeskError::InvalidLocation),
        None => Ok(request),
    }
}
pub(super) fn owned_path(path: &[u8]) -> Result<Vec<u8>, DeskError> {
    if path.is_empty() || path.len() > MAX_READING_PATH_BYTES { return Err(DeskError::InvalidLocation); }
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(path.len()).map_err(|_| DeskError::ResourceDenied)?;
    if bytes.capacity() > path.len() { return Err(DeskError::ResourceDenied); }
    bytes.extend_from_slice(path);
    Ok(bytes)
}
pub(super) fn validate_selection_range(extent: &ObservedExtent, selection: ByteRange) -> Result<(), DeskError> {
    if selection.is_empty() || selection.len().get() > MAX_EXTENT_TEXT_BYTES as u64 {
        return Err(DeskError::InvalidLocation);
    }
    extent.range_bytes(selection).map_err(extent_error)?;
    Ok(())
}
pub(super) fn decode_charge(selection: ByteRange) -> Result<u64, DeskError> {
    // ExtentView maps at most four preceding bytes and the selected bytes.
    // Include its own +8 slack, every mapping span and its owned descriptor.
    selection.len().get().checked_add(16)
        .and_then(|n| n.checked_mul((4 * size_of::<MappingSpan>() + 16) as u64))
        .and_then(|n| n.checked_add((size_of::<ExtentText>() + 1024) as u64))
        .ok_or(DeskError::ResourceDenied)
}
/// Caller has already admitted `decode_charge(selection)` in its owning budget.
pub(super) fn validate_selection_with_scratch(extent: &ObservedExtent, encoding: DetectedEncoding,
    selection: ByteRange, canceled: &mut impl FnMut() -> bool) -> Result<(), DeskError> {
    let budget = ResourceBudget::new(extent.request().file().owner(), ByteLength::new(decode_charge(selection)?))
        .map_err(|_| DeskError::ResourceDenied)?;
    let allocation = ResourceAllocationId::new(1).map_err(|_| DeskError::ResourceDenied)?;
    let _text = decode_selection(extent, encoding, selection, &budget, allocation, canceled)?;
    Ok(())
}
fn decode_selection(extent: &ObservedExtent, encoding: DetectedEncoding, selection: ByteRange,
    budget: &ResourceBudget, allocation: ResourceAllocationId, canceled: &mut impl FnMut() -> bool)
    -> Result<ExtentText, DeskError> {
    validate_selection_range(extent, selection)?;
    let owner = extent.request().file().owner();
    let view = BrowserSession::new(owner).open_extent(extent.clone()).map_err(view_error)?;
    let generation = QueryGeneration::new(owner, 1).map_err(|_| DeskError::InvalidLocation)?;
    let text = view.decode(selection, encoding, generation, budget, allocation, &mut *canceled).map_err(view_error)?;
    if text.range() != selection { return Err(DeskError::SelectionMismatch); }
    let selected = text.text_selection(text.source_to_text(selection).map_err(view_error)?).map_err(view_error)?;
    if selected.original_range != selection || selected.original_bytes != extent.range_bytes(selection).map_err(extent_error)? {
        return Err(DeskError::SelectionMismatch);
    }
    Ok(text)
}
pub(super) fn extent_error(error: ExtentError) -> DeskError {
    match error {
        ExtentError::Canceled => DeskError::Canceled,
        ExtentError::AllocationFailed | ExtentError::ResourceDenied => DeskError::ResourceDenied,
        _ => DeskError::InvalidLocation,
    }
}
fn view_error(error: ExtentViewError) -> DeskError {
    match error {
        ExtentViewError::Canceled => DeskError::Canceled,
        ExtentViewError::ResourceDenied => DeskError::ResourceDenied,
        ExtentViewError::Extent(error) => extent_error(error),
        _ => DeskError::InvalidLocation,
    }
}
#[cfg(feature = "snapshot")]
pub(super) fn hash_extent(bytes: &[u8], canceled: &mut impl FnMut() -> bool) -> Result<Sha256Digest, DeskError> {
    let mut hash = Sha256::new();
    for chunk in bytes.chunks(64 * 1024) { check(canceled)?; hash.update(chunk); }
    check(canceled)?;
    Ok(hash.finalize())
}

#[cfg(test)]
mod tests;
