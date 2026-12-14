#![forbid(unsafe_code)]

//! Owning transfer of prepared segments AND their complete captured universe.
//! Scoped borrowed views support existing consumers. Movable query cursors read
//! one descriptor directly by ordinal, without rebuilding the descriptor array.
//! Source and postings are shared/retained, never copied or rebuilt by a step.

#[path = "builder.rs"]
pub mod builder;

use std::{mem::{size_of, take}, sync::Arc};
use fcb_core::{ByteLength, FileId, ResourceAllocationId, ResourceBudget, ResourceLease};
use fcb_source::CompleteCapture;
use super::super::{CandidateIndex, EphemeralIndex, IndexError, IndexStatistics, MembershipState,
    SearchManifest, SearchManifestId, Segment, may_match_segment, segment_may_contain_literal, segment_uses_fallback};
use crate::{SearchDocument, ParsedQuery, QueryOptions};
use crate::indexed_query::QuerySource;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SourceRetentionLimits {
    pub max_files: usize,
    pub max_source_bytes: u64,
    pub max_path_bytes: usize,
}
impl Default for SourceRetentionLimits {
    fn default() -> Self {
        Self { max_files: 1_000_000, max_source_bytes: 256 * 1024 * 1024,
            max_path_bytes: 128 * 1024 * 1024 }
    }
}
struct OwnedDocument { file: FileId, path: String, capture: CompleteCapture }

/// Whole source captures remain pinned even for files rejected by the gram
/// quota or absent from the last query's top-k. Source retention has its own
/// admission, independent of the original caller's capture and index leases.
/// Methods are explicit worker operations. Final destruction is worker work.
pub struct OwnedEphemeralIndex {
    id: SearchManifestId,
    membership: MembershipState,
    documents: Vec<OwnedDocument>,
    unavailable: Vec<FileId>,
    segments: Vec<Segment>,
    grams: Vec<u32>,
    candidates: CandidateIndex,
    statistics: IndexStatistics,
    source_bytes: u64,
    // Private allocation identity survives moves and cannot alias a replacement
    // while any cursor still holds it, even when a host reused numeric IDs.
    query_identity: Arc<()>,
    _source_lease: ResourceLease,
    _index_lease: ResourceLease,
}
impl EphemeralIndex<'_> {
    /// Consume only a privately prepared candidate. On failure that candidate
    /// is discarded, not an independently accepted older index. Arc cloning
    /// shares the immutable source allocation; the new lease keeps it charged
    /// after the caller's original source owner goes away.
    pub fn into_owned(self, limits: SourceRetentionLimits, budget: &ResourceBudget,
        allocation: ResourceAllocationId, mut canceled: impl FnMut() -> bool)
        -> Result<OwnedEphemeralIndex, IndexError> {
        check(&mut canceled)?;
        let manifest = self.manifest;
        let files = manifest.documents.len().checked_add(manifest.unavailable.len())
            .ok_or(IndexError::LimitExceeded)?;
        if files > limits.max_files { return Err(IndexError::LimitExceeded); }
        let mut source_bytes = 0u64;
        let mut path_bytes = 0usize;
        for doc in manifest.documents {
            check(&mut canceled)?;
            crate::validate_whole_capture(doc.capture.request())?;
            source_bytes = source_bytes.checked_add(doc.capture.bytes().len() as u64)
                .ok_or(IndexError::LimitExceeded)?;
            path_bytes = path_bytes.checked_add(doc.path.len()).ok_or(IndexError::LimitExceeded)?;
            if source_bytes > limits.max_source_bytes || path_bytes > limits.max_path_bytes {
                return Err(IndexError::LimitExceeded);
            }
        }
        let metadata = manifest.documents.len().checked_mul(size_of::<OwnedDocument>() + 32)
            .and_then(|n| manifest.unavailable.len().checked_mul(size_of::<FileId>()).and_then(|m| n.checked_add(m)))
            .and_then(|n| n.checked_add(path_bytes))
            .and_then(|n| n.checked_add(size_of::<OwnedEphemeralIndex>() + 64))
            .ok_or(IndexError::LimitExceeded)?;
        let charge = source_bytes.checked_add(metadata as u64).ok_or(IndexError::LimitExceeded)?;
        let source_lease = budget.try_reserve_managed(manifest.id.owner(), allocation, ByteLength::new(charge))
            .map_err(|_| IndexError::ResourceDenied)?;
        let mut documents = reserve(manifest.documents.len())?;
        let mut unavailable = reserve(manifest.unavailable.len())?;
        for doc in manifest.documents {
            check(&mut canceled)?;
            let mut path = String::new();
            path.try_reserve_exact(doc.path.len()).map_err(|_| IndexError::AllocationFailed)?;
            if path.capacity() > doc.path.len() { return Err(IndexError::ResourceDenied); }
            path.push_str(doc.path);
            documents.push(OwnedDocument { file: doc.file_id, path, capture: doc.capture.clone() });
        }
        for &file in manifest.unavailable { check(&mut canceled)?; unavailable.push(file); }
        check(&mut canceled)?;
        Ok(OwnedEphemeralIndex { id: manifest.id, membership: manifest.membership,
            documents, unavailable, segments: self.segments, grams: self.grams,
            candidates: self.candidates,
            statistics: self.statistics, source_bytes, query_identity: Arc::new(()),
            _source_lease: source_lease, _index_lease: self._lease })
    }
}
/// Candidate evidence over one immutable capture. Both positive and fallback
/// cases require the consumer's exact verifier.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LiteralCandidate { Absent, Verify, Fallback }

impl OwnedEphemeralIndex {
    pub const fn id(&self) -> SearchManifestId { self.id }
    pub const fn membership(&self) -> MembershipState { self.membership }
    pub fn captured_files(&self) -> usize { self.documents.len() }
    pub fn unavailable_files(&self) -> &[FileId] { &self.unavailable }
    pub const fn source_bytes(&self) -> u64 { self.source_bytes }
    pub const fn statistics(&self) -> IndexStatistics { self.statistics }
    pub fn capture(&self, file: FileId) -> Option<&CompleteCapture> {
        self.documents.binary_search_by_key(&file, |doc| doc.file)
            .ok().map(|i| &self.documents[i].capture)
    }
    /// Probe a necessary literal before running a more selective verifier,
    /// such as whole-token occurrence search. This reads segment metadata only.
    pub fn literal_candidate(&self, file: FileId, needle: &str, options: &QueryOptions)
        -> Result<LiteralCandidate, IndexError> {
        if file.owner() != self.id.owner() || options.generation.owner() != self.id.owner() {
            return Err(IndexError::OwnerMismatch);
        }
        if needle.is_empty() { return Err(crate::QueryError::EmptyNeedle.into()); }
        if needle.len() > crate::MAX_QUERY_LEN { return Err(crate::QueryError::NeedleTooLong.into()); }
        let ordinal = self.documents.binary_search_by_key(&file, |doc| doc.file)
            .map_err(|_| IndexError::InvalidManifest)?;
        let segment = &self.segments[ordinal];
        if segment_uses_fallback(segment, options, needle) {
            Ok(LiteralCandidate::Fallback)
        } else if segment_may_contain_literal(segment, &self.grams, needle, options) {
            Ok(LiteralCandidate::Verify)
        } else {
            Ok(LiteralCandidate::Absent)
        }
    }
    /// Check only necessary conditions derived from a compiled regex. A
    /// negative decision also certifies the original and decoded input fit
    /// the verifier. Invalid or potentially over-limit text must reach it
    /// even if none of the required trigrams occur in the raw segment.
    pub fn regex_candidate(&self, file: FileId, generation: fcb_core::QueryGeneration,
        pattern: &crate::regex::RegexPattern) -> Result<LiteralCandidate, IndexError> {
        use crate::regex::{MAX_REGEX_SOURCE_BYTES, MAX_REGEX_FINITE_CAPTURE_BYTES};
        if file.owner() != self.id.owner() || generation.owner() != self.id.owner() {
            return Err(IndexError::OwnerMismatch);
        }
        let ordinal = self.documents.binary_search_by_key(&file, |doc| doc.file)
            .map_err(|_| IndexError::InvalidManifest)?;
        let segment = &self.segments[ordinal];
        let bytes = self.documents[ordinal].capture.bytes().len();
        let finite = pattern.max_match_scalars().is_some();
        let source_limit = if finite { MAX_REGEX_FINITE_CAPTURE_BYTES } else { MAX_REGEX_SOURCE_BYTES };
        // Unbounded patterns still use the whole decoded-source verifier.
        // Finite patterns decode bounded windows, so valid UTF-16 expansion
        // does not remove an otherwise certified negative segment.
        if bytes > source_limit || !segment.utf8 &&
            (segment.valid_utf16.is_none() || !finite && bytes / 2 * 3 > MAX_REGEX_SOURCE_BYTES) {
            return Ok(LiteralCandidate::Fallback);
        }
        let options = QueryOptions::new(generation);
        let possible = pattern.literal_filter(|needle|
            segment_may_contain_literal(segment, &self.grams, needle, &options));
        Ok(match possible {
            Some(false) => LiteralCandidate::Absent,
            Some(true) => LiteralCandidate::Verify,
            None => LiteralCandidate::Fallback,
        })
    }
    pub(crate) fn query_identity(&self) -> &Arc<()> { &self.query_identity }

    /// Use the existing indexed-query, segment-export and exact-verification
    /// APIs. The callback's result cannot borrow the temporary descriptor view.
    /// Prepare owned result/activation records inside it, then publish only on
    /// success. Descriptor admission precedes allocation. Cancellation and panic
    /// unwinding restore the original segment buffers without allocation.
    pub fn with_index<R>(&mut self, budget: &ResourceBudget, allocation: ResourceAllocationId,
        mut canceled: impl FnMut() -> bool, work: impl FnOnce(&EphemeralIndex<'_>) -> R)
        -> Result<R, IndexError> {
        check(&mut canceled)?;
        let bytes = self.documents.len().checked_mul(size_of::<SearchDocument<'_>>())
            .and_then(|n| n.checked_add(size_of::<Restore<'_, '_>>() + size_of::<Vec<SearchDocument<'_>>>()))
            .ok_or(IndexError::LimitExceeded)?;
        let _scratch = budget.try_reserve_managed(self.id.owner(), allocation, ByteLength::new(bytes as u64))
            .map_err(|_| IndexError::ResourceDenied)?;
        let mut documents = reserve(self.documents.len())?;
        for doc in &self.documents {
            check(&mut canceled)?;
            documents.push(SearchDocument::new(doc.file, &doc.path, &doc.capture));
        }
        let manifest = SearchManifest { id: self.id, documents: &documents,
            unavailable: &self.unavailable, membership: self.membership };
        let view = EphemeralIndex { manifest, segments: take(&mut self.segments),
            grams: take(&mut self.grams), candidates: take(&mut self.candidates),
            statistics: self.statistics, _lease: self._index_lease.clone() };
        let restore = Restore { view, segments: &mut self.segments, grams: &mut self.grams,
            candidates: &mut self.candidates };
        check(&mut canceled)?;
        let result = work(&restore.view);
        drop(restore);
        check(&mut canceled)?;
        Ok(result)
    }
}
impl QuerySource for OwnedEphemeralIndex {
    // A suspended verifier owns an Arc capture even if the host drops this
    // index between steps. Keep its source allocation charged until it retires.
    fn source_lease(&self) -> Option<ResourceLease> { Some(self._source_lease.clone()) }
    fn id(&self) -> SearchManifestId { self.id }
    fn membership(&self) -> MembershipState { self.membership }
    fn count(&self) -> usize { self.documents.len() }
    fn candidates(&self) -> &CandidateIndex { &self.candidates }
    fn document(&self, ordinal: usize) -> SearchDocument<'_> {
        let doc = &self.documents[ordinal];
        SearchDocument::new(doc.file, &doc.path, &doc.capture)
    }
    fn may_match(&self, ordinal: usize, query: &ParsedQuery, options: &QueryOptions) -> Result<bool, IndexError> {
        if options.generation.owner() != self.id.owner() { return Err(IndexError::OwnerMismatch); }
        let segment = self.segments.get(ordinal).ok_or(IndexError::InvalidManifest)?;
        may_match_segment(segment, &self.grams, query, options)
    }
    fn fallback(&self, ordinal: usize, options: &QueryOptions, needle: &str) -> bool {
        segment_uses_fallback(&self.segments[ordinal], options, needle)
    }
}
struct Restore<'slot, 'source> {
    view: EphemeralIndex<'source>,
    segments: &'slot mut Vec<Segment>,
    grams: &'slot mut Vec<u32>,
    candidates: &'slot mut CandidateIndex,
}
impl Drop for Restore<'_, '_> {
    fn drop(&mut self) {
        *self.segments = take(&mut self.view.segments);
        *self.grams = take(&mut self.view.grams);
        *self.candidates = take(&mut self.view.candidates);
    }
}
fn check(canceled: &mut impl FnMut() -> bool) -> Result<(), IndexError> {
    if canceled() { Err(IndexError::Canceled) } else { Ok(()) }
}
fn reserve<T>(count: usize) -> Result<Vec<T>, IndexError> {
    let mut values = Vec::new();
    values.try_reserve_exact(count).map_err(|_| IndexError::AllocationFailed)?;
    if values.capacity() > count { return Err(IndexError::ResourceDenied); }
    Ok(values)
}
