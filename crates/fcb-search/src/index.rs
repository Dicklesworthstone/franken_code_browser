#![forbid(unsafe_code)]

//! Ephemeral source-capture indexes (FCB-027 / FCB-085).
//!
//! The host supplies immutable, authorized captures, in FileId order. Borrowing
//! pins that exact universe: this module never reopens a path or discovers files.
//! Each file has an immutable sorted set of byte trigrams. A missing trigram is
//! a negative certificate only for a fully indexed, compatible representation.
//! Quota-refused files remain in the universe and take the direct-scan route.
//! Bounded inverted posting runs select sparse candidates without walking every
//! compatible file. Unknown representations and acceleration-quota refusals
//! retain explicit fallback membership and still reach the existing verifier.
//!
//! Index construction and query steps belong on a source/search worker, not an
//! interaction callback. Per-file sorting is bounded by the scratch admission;
//! it is not preemptible. This is an in-memory index, not a persistence format.

/// Immutable segment images for explicit, digest-bound persistence adapters.
pub mod export;
pub(crate) mod candidates;

use std::mem::size_of;
use candidates::CandidateIndex;

use fcb_core::{
    ArenaOwnerId, ByteLength, FileId, ResourceAllocationId,
    ResourceBudget, ResourceLease,
};
use fcb_source::{DetectedEncoding, detect_encoding};

use crate::{
    ParsedQuery, QueryError, QueryOptions, SearchDocument,
    SearchMode, UnicodeNormalization,
};

/// A source-universe revision, deliberately distinct from a query generation.
/// Hosts allocate a fresh, non-reused value for each changed membership/capture
/// snapshot. Neither equal paths nor equal lengths establish this identity.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct SearchManifestId {
    owner: ArenaOwnerId,
    revision: u64,
}

impl SearchManifestId {
    pub fn new(owner: ArenaOwnerId, revision: u64) -> Result<Self, IndexError> {
        if revision == 0 { return Err(IndexError::InvalidManifest); }
        Ok(Self { owner, revision })
    }
    pub const fn owner(self) -> ArenaOwnerId { self.owner }
    pub const fn revision(self) -> u64 { self.revision }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MembershipState {
    /// The caller has enumerated the complete eligible, authorized universe.
    Closed,
    /// Additional members may still be discovered. No global completeness claim.
    Discovering,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ManifestLimits {
    pub max_files: usize,
    pub max_path_bytes: usize,
}

impl Default for ManifestLimits {
    fn default() -> Self { Self { max_files: 1_000_000, max_path_bytes: 16_384 } }
}

/// Validated immutable membership. Paths are borrowed UTF-8 *search keys*, not
/// native-path authority. FileId and the captured SourceRevision name hits.
/// Native adapters retain their reversible raw paths separately.
/// Every document must capture its whole file; completed range requests are
/// rejected with `IndexError::Query(QueryError::PartialCapture)` before they can
/// supply candidate exclusion or a complete result for this universe.
///
/// `unavailable` contains eligible identities for which the host could not pin
/// a capture. Both lists must be strictly FileId-sorted and disjoint. Exclusions
/// decided by the host before forming this scope are not unavailable captures.
#[derive(Clone, Copy, Debug)]
pub struct SearchManifest<'a> {
    id: SearchManifestId,
    documents: &'a [SearchDocument<'a>],
    unavailable: &'a [FileId],
    membership: MembershipState,
}

impl<'a> SearchManifest<'a> {
    pub fn new(
        id: SearchManifestId,
        documents: &'a [SearchDocument<'a>],
        unavailable: &'a [FileId],
        membership: MembershipState,
        limits: ManifestLimits,
    ) -> Result<Self, IndexError> {
        let members = documents.len().checked_add(unavailable.len())
            .ok_or(IndexError::LimitExceeded)?;
        if members > limits.max_files { return Err(IndexError::LimitExceeded); }
        let mut previous = None;
        for doc in documents {
            if doc.file_id.owner() != id.owner
                || doc.capture.request().revision().owner() != id.owner {
                return Err(IndexError::OwnerMismatch);
            }
            if doc.file_id != doc.capture.request().file()
                || previous.is_some_and(|last| last >= doc.file_id) {
                return Err(IndexError::InvalidManifest);
            }
            crate::validate_whole_capture(doc.capture.request())?;
            if doc.path.len() > limits.max_path_bytes { return Err(IndexError::LimitExceeded); }
            previous = Some(doc.file_id);
        }
        previous = None;
        let mut present = 0;
        for &file in unavailable {
            if file.owner() != id.owner { return Err(IndexError::OwnerMismatch); }
            if previous.is_some_and(|last| last >= file) {
                return Err(IndexError::InvalidManifest);
            }
            while present < documents.len() && documents[present].file_id < file { present += 1; }
            if present < documents.len() && documents[present].file_id == file {
                return Err(IndexError::InvalidManifest);
            }
            previous = Some(file);
        }
        Ok(Self { id, documents, unavailable, membership })
    }
    pub const fn id(self) -> SearchManifestId { self.id }
    pub const fn documents(self) -> &'a [SearchDocument<'a>] { self.documents }
    pub const fn unavailable(self) -> &'a [FileId] { self.unavailable }
    pub const fn membership(self) -> MembershipState { self.membership }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IndexError {
    InvalidManifest,
    OwnerMismatch,
    LimitExceeded,
    AllocationFailed,
    ResourceDenied,
    Canceled,
    StaleQuery,
    Query(QueryError),
}
impl From<QueryError> for IndexError {
    fn from(error: QueryError) -> Self { Self::Query(error) }
}
impl std::fmt::Display for IndexError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidManifest => "INDEX_INVALID_MANIFEST",
            Self::OwnerMismatch => "INDEX_OWNER_MISMATCH",
            Self::LimitExceeded => "INDEX_LIMIT_EXCEEDED",
            Self::AllocationFailed => "INDEX_ALLOCATION_FAILED",
            Self::ResourceDenied => "INDEX_RESOURCE_DENIED",
            Self::Canceled => "INDEX_CANCELED",
            Self::StaleQuery => "INDEX_STALE_QUERY",
            Self::Query(error) => error.code(),
        })
    }
}
impl std::error::Error for IndexError {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IndexLimits {
    pub max_source_bytes_per_file: usize,
    pub max_source_bytes_total: u64,
    pub max_grams_per_file: usize,
    pub max_total_grams: usize,
    pub max_scratch_bytes: usize,
}
impl Default for IndexLimits {
    fn default() -> Self {
        Self {
            max_source_bytes_per_file: 256 * 1024,
            max_source_bytes_total: 256 * 1024 * 1024,
            max_grams_per_file: 65_536,
            max_total_grams: 2 * 1024 * 1024,
            max_scratch_bytes: 1024 * 1024,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UncoveredReason { SourceLimit, ScratchLimit, FileGramLimit, TotalGramLimit, BuildByteLimit }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SegmentCoverage { Indexed, Uncovered(UncoveredReason) }

#[derive(Clone, Copy, Debug)]
struct Segment {
    // Prefixes of trigrams cover all starts except the final two bytes.
    tail: [u8; 2],
    tail_len: u8,
    start: usize,
    len: usize,
    utf8: bool,
    ascii: bool,
    // Every ASCII unit in the scalar-lowercased stream came from ASCII source.
    lowercase_ascii_from_ascii: bool,
    valid_utf16: Option<DetectedEncoding>,
    coverage: SegmentCoverage,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct IndexStatistics {
    pub indexed_files: usize,
    pub uncovered_files: usize,
    pub source_bytes_examined: u64,
    pub unique_grams: usize,
    /// Index-owned capacity, not borrowed captures or total process footprint.
    pub retained_bytes: u64,
    pub peak_reserved_bytes: u64,
}

/// A capture-bound collection of immutable per-file substring segments.
/// Query preparation allocates no repository-sized candidate list. Bounded
/// inverted runs select a necessary positive trigram; compatible candidates
/// still pass per-file probes and exact verification. Short/incompatible terms
/// and queries with path/language filters retain ordinary metadata traversal.
#[derive(Debug)]
pub struct EphemeralIndex<'a> {
    manifest: SearchManifest<'a>,
    segments: Vec<Segment>,
    grams: Vec<u32>,
    candidates: CandidateIndex,
    statistics: IndexStatistics,
    // Last field: index buffers are destroyed before their reservation releases.
    _lease: ResourceLease,
}

impl<'a> EphemeralIndex<'a> {
    /// Reserve metadata, worst-admitted gram capacity and reusable scratch
    /// *before* constructing them. A canceled candidate never publishes a
    /// partial replacement and releases its own lease, not an older index's.
    pub fn build(
        manifest: SearchManifest<'a>,
        limits: IndexLimits,
        budget: &ResourceBudget,
        allocation: ResourceAllocationId,
        mut canceled: impl FnMut() -> bool,
    ) -> Result<Self, IndexError> {
        if canceled() { return Err(IndexError::Canceled); }
        let mut gram_capacity = 0usize;
        let mut scratch_capacity = 0usize;
        let mut admitted_bytes = 0u64;
        for doc in manifest.documents {
            if canceled() { return Err(IndexError::Canceled); }
            let size = doc.capture.bytes().len();
            if source_refusal(size, limits).is_some() { continue; }
            if size as u64 > limits.max_source_bytes_total.saturating_sub(admitted_bytes) { continue; }
            admitted_bytes += size as u64;
            let count = size.saturating_sub(2);
            scratch_capacity = scratch_capacity.max(count);
            gram_capacity = gram_capacity.saturating_add(count.min(limits.max_grams_per_file))
                .min(limits.max_total_grams);
        }
        let planned = allocation_bytes(manifest.documents.len(), gram_capacity, scratch_capacity)?;
        let lease = budget.try_reserve_managed(manifest.id.owner, allocation, ByteLength::new(planned))
            .map_err(|_| IndexError::ResourceDenied)?;
        let mut segments = Vec::new();
        let mut grams = Vec::new();
        let mut scratch = Vec::new();
        reserve(&mut segments, manifest.documents.len())?;
        reserve(&mut grams, gram_capacity)?;
        reserve(&mut scratch, scratch_capacity)?;
        let mut candidates = CandidateIndex::new(manifest.documents.len(), gram_capacity)?;
        let actual = allocation_bytes(segments.capacity(), grams.capacity(), scratch.capacity())?;
        // try_reserve_exact may return extra allocator capacity. Do not publish
        // an allocation outside the admitted envelope under a smaller charge.
        if actual > planned { return Err(IndexError::ResourceDenied); }
        let mut statistics = IndexStatistics { peak_reserved_bytes: planned, ..Default::default() };
        for doc in manifest.documents {
            if canceled() { return Err(IndexError::Canceled); }
            let bytes = doc.capture.bytes();
            let mut refusal = source_refusal(bytes.len(), limits);
            if refusal.is_none() && bytes.len() as u64 > limits.max_source_bytes_total
                .saturating_sub(statistics.source_bytes_examined) {
                refusal = Some(UncoveredReason::BuildByteLimit);
            }
            let mut segment = Segment {
                tail: [0; 2], tail_len: 0,
                start: grams.len(), len: 0, utf8: false, ascii: false, lowercase_ascii_from_ascii: false, valid_utf16: None,
                coverage: SegmentCoverage::Indexed,
            };
            if refusal.is_none() {
                statistics.source_bytes_examined += bytes.len() as u64;
                scratch.clear();
                for (offset, triple) in bytes.windows(3).enumerate() {
                    if offset % 16_384 == 0 && canceled() { return Err(IndexError::Canceled); }
                    scratch.push(gram(triple));
                }
                if canceled() { return Err(IndexError::Canceled); }
                scratch.sort_unstable();
                scratch.dedup();
                if canceled() { return Err(IndexError::Canceled); }
                if scratch.len() > limits.max_grams_per_file {
                    refusal = Some(UncoveredReason::FileGramLimit);
                } else if scratch.len() > gram_capacity.saturating_sub(grams.len()) {
                    refusal = Some(UncoveredReason::TotalGramLimit);
                } else {
                    // This proof covers the complete capture, not just the
                    // sampled query grams. Unicode elsewhere can contribute
                    // normalized matches whose raw grams are different.
                    segment.ascii = bytes.is_ascii();
                    if segment.ascii {
                        segment.utf8 = true;
                        segment.lowercase_ascii_from_ascii = true;
                    } else if let Ok(text) = std::str::from_utf8(bytes) {
                        segment.utf8 = true;
                        segment.lowercase_ascii_from_ascii = lowercase_ascii_from_ascii(text, &mut canceled)?;
                    } else if let Some((encoding, ascii_proof)) = validated_utf16(bytes, &mut canceled)? {
                        segment.valid_utf16 = Some(encoding);
                        segment.lowercase_ascii_from_ascii = ascii_proof;
                    }
                    let tail = &bytes[bytes.len().saturating_sub(2)..];
                    segment.tail[..tail.len()].copy_from_slice(tail);
                    segment.tail_len = tail.len() as u8;
                    segment.len = scratch.len();
                    grams.extend_from_slice(&scratch);
                }
            }
            if let Some(reason) = refusal {
                segment.coverage = SegmentCoverage::Uncovered(reason);
                statistics.uncovered_files += 1;
            } else {
                statistics.indexed_files += 1;
            }
            candidates.append(segments.len(), &segment,
                &grams[segment.start..segment.start + segment.len], bytes.len(), &mut canceled)?;
            segments.push(segment);
        }
        if canceled() { return Err(IndexError::Canceled); }
        candidates.finish(&mut canceled)?;
        statistics.unique_grams = grams.len();
        // No shrink_to_fit copy/overlap: charge the actual retained capacities.
        drop(scratch);
        statistics.retained_bytes = allocation_bytes(segments.capacity(), grams.capacity(), 0)?;
        lease.reconcile(ByteLength::new(statistics.retained_bytes))
            .map_err(|_| IndexError::ResourceDenied)?;
        Ok(Self { manifest, segments, grams, candidates, statistics, _lease: lease })
    }

    pub const fn manifest(&self) -> SearchManifest<'a> { self.manifest }
    pub const fn statistics(&self) -> IndexStatistics { self.statistics }
    pub(crate) fn candidate_index(&self) -> &CandidateIndex { &self.candidates }
    pub fn segment_coverage(&self, file: FileId) -> Option<SegmentCoverage> {
        self.manifest.documents.binary_search_by_key(&file, |doc| doc.file_id)
            .ok().map(|index| self.segments[index].coverage)
    }

    /// A false return certifies the absence of a required positive term.
    /// True means "verify", never "there is a match". Unknown encodings,
    /// non-ASCII normalization and uncovered segments cannot borrow byte-index
    /// negatives. ASCII normalization uses bounded case variants of raw grams.
    /// Exact UTF-16 terms probe their encoded bytes when the entire capture
    /// proves the matching byte order and valid surrogate structure.
    /// One- and two-byte terms probe sorted gram prefixes plus the captured tail.
    /// Exclusions and metadata filters never become required source trigrams.
    pub fn may_match(
        &self, document_index: usize, query: &ParsedQuery, options: &QueryOptions,
    ) -> Result<bool, IndexError> {
        self.validate_options(options)?;
        let segment = self.segments.get(document_index).ok_or(IndexError::InvalidManifest)?;
        may_match_segment(segment, &self.grams, query, options)
    }

    pub(crate) fn uses_fallback(&self, document_index: usize, options: &QueryOptions, needle: &str) -> bool {
        segment_uses_fallback(&self.segments[document_index], options, needle)
    }

    pub(crate) fn validate_options(&self, options: &QueryOptions) -> Result<(), IndexError> {
        if options.generation.owner() != self.manifest.id.owner { return Err(IndexError::OwnerMismatch); }
        Ok(())
    }
}

// Both borrowed and owning query routes use these same prepared-segment probes.
// This is a negative certificate only; the existing exact verifier owns hits.
fn may_match_segment(segment: &Segment, grams: &[u32], query: &ParsedQuery,
    options: &QueryOptions) -> Result<bool, IndexError> {
    let needle = query.primary_needle.as_str();
    if needle.is_empty() { return Err(QueryError::EmptyNeedle.into()); }
    // Required terms are independent necessary conditions. Missing a trigram
    // from ANY positive term can avoid decoding a file with a common primary
    // needle. Present grams never establish co-occurrence or an excluded term:
    // the existing exact verifier still owns those decisions and occurrence IDs.
    //
    // Public AST fields may bypass parser validation. Probe at most the normal
    // token limit even for such a value; ignoring excess terms only admits extra
    // candidates. Query constructors separately reject malformed/oversized ASTs.
    Ok(std::iter::once(needle)
        .chain(query.conjunction_terms.iter().map(String::as_str))
        .take(crate::MAX_QUERY_TOKENS)
        .all(|term| segment_may_contain_literal(segment, grams, term, options)))
}

fn segment_may_contain_literal(segment: &Segment, grams: &[u32], needle: &str, options: &QueryOptions) -> bool {
    let keys = &grams[segment.start..segment.start + segment.len];
    if let Some(encoding) = utf16_query_encoding(segment, options) {
        return !utf16_probe_supported(needle, options.mode)
            || utf16_prefix_present(segment, keys, needle, encoding, options.mode);
    }
    let bytes = needle.as_bytes();
    if !compatible_segment(segment, options) || !compatible_needle(bytes, options.mode) {
        return true;
    }
    if bytes.len() < 3 { return contains_short(segment, keys, bytes, options.mode); }
    let last = bytes.len() - 3;
    [0, last / 2, last].into_iter().all(|offset|
        contains_gram(keys, &bytes[offset..offset + 3], options.mode))
}
// A malformed member must reach the exact scanner even for an absent term:
// it contributes an unsupported file to the coverage report.
fn validated_utf16(bytes: &[u8], canceled: &mut impl FnMut() -> bool)
    -> Result<Option<(DetectedEncoding, bool)>, IndexError> {
    let encoding = detect_encoding(bytes);
    if !encoding.is_utf16() || bytes.len() % 2 != 0 { return Ok(None); }
    let units = bytes.chunks_exact(2).map(|pair| {
        let bytes = [pair[0], pair[1]];
        if encoding == DetectedEncoding::Utf16Le { u16::from_le_bytes(bytes) }
        else { u16::from_be_bytes(bytes) }
    });
    let mut ascii_proof = true;
    for (i, scalar) in char::decode_utf16(units).enumerate() {
        if i % 8192 == 0 && canceled() { return Err(IndexError::Canceled); }
        let Ok(ch) = scalar else { return Ok(None); };
        ascii_proof = ascii_proof && lowercase_preserves_ascii_origin(ch);
    }
    Ok(Some((encoding, ascii_proof)))
}

fn utf16_query_encoding(segment: &Segment, options: &QueryOptions) -> Option<DetectedEncoding> {
    let encoding = segment.valid_utf16?;
    let supported = match options.mode {
        SearchMode::DecodedText { case_sensitive, normalization: UnicodeNormalization::Exact } => {
            case_sensitive || segment.lowercase_ascii_from_ascii
        }
        _ => false,
    };
    (supported && options.declared_encoding.is_none_or(|declared| declared == encoding)).then_some(encoding)
}

fn utf16_probe_supported(needle: &str, mode: SearchMode) -> bool {
    // Only a whole-capture ASCII-origin proof licenses lowercase variants.
    // The query itself must also be ASCII: a non-ASCII needle may lower to ASCII.
    (mode == SearchMode::default() || needle.is_ascii()) && !needle.is_empty()
}

// Only the first four UTF-16 units are needed. Each of their raw trigrams
// must occur in the file if this term occurs; incidental unaligned grams
// merely admit extra candidates. A single BMP scalar uses a two-byte probe.
fn utf16_prefix_present(segment: &Segment, keys: &[u32], needle: &str, encoding: DetectedEncoding, mode: SearchMode) -> bool {
    let (prefix, len) = utf16_gram_prefix(needle, encoding);
    if len == 2 { return contains_short(segment, keys, &prefix[..2], mode); }
    prefix[..len].windows(3).all(|triple| contains_gram(keys, triple, mode))
}

fn utf16_gram_prefix(needle: &str, encoding: DetectedEncoding) -> ([u8; 8], usize) {
    let mut prefix = [0u8; 8];
    let mut len = 0;
    for unit in needle.encode_utf16().take(4) {
        let bytes = if encoding == DetectedEncoding::Utf16Le { unit.to_le_bytes() }
            else { unit.to_be_bytes() };
        prefix[len..len + 2].copy_from_slice(&bytes);
        len += 2;
    }
    (prefix, len)
}

// Scalar lowercase never deletes a scalar. If every non-ASCII scalar emits
// only non-ASCII units, each contiguous lowercased ASCII trigram must have a
// contiguous raw ASCII spelling. Discover this from the same Unicode tables
// as the verifier, including every unit of expansions such as İ -> i + dot.
// This proof applies only to scalar lowercase, not folding or decomposition.
fn lowercase_ascii_from_ascii(text: &str, canceled: &mut impl FnMut() -> bool) -> Result<bool, IndexError> {
    for (i, ch) in text.chars().enumerate() {
        if i % 8192 == 0 && canceled() { return Err(IndexError::Canceled); }
        if !lowercase_preserves_ascii_origin(ch) { return Ok(false); }
    }
    Ok(true)
}

fn lowercase_preserves_ascii_origin(ch: char) -> bool {
    ch.is_ascii() || !ch.to_lowercase().any(|unit| unit.is_ascii())
}

fn compatible_segment(segment: &Segment, options: &QueryOptions) -> bool {
    if segment.coverage != SegmentCoverage::Indexed { return false; }
    match options.mode {
        SearchMode::RawBytes => true,
        SearchMode::DecodedText { case_sensitive: true, normalization: UnicodeNormalization::Exact } => {
            segment.utf8 && matches!(options.declared_encoding, None | Some(DetectedEncoding::Utf8 { .. }))
        }
        SearchMode::DecodedText { case_sensitive: false, normalization: UnicodeNormalization::Exact } => {
            segment.utf8 && segment.lowercase_ascii_from_ascii
                && matches!(options.declared_encoding, None | Some(DetectedEncoding::Utf8 { .. }))
        }
        SearchMode::DecodedText { .. } => {
            segment.ascii && matches!(options.declared_encoding, None | Some(DetectedEncoding::Utf8 { .. }))
        }
    }
}
fn compatible_needle(needle: &[u8], mode: SearchMode) -> bool {
    !needle.is_empty() && match mode {
        SearchMode::RawBytes |
        SearchMode::DecodedText { case_sensitive: true, normalization: UnicodeNormalization::Exact } => true,
        // A Unicode needle can fold to ASCII (for example Kelvin sign to k).
        // Such terms must retain direct verification even in an ASCII capture.
        SearchMode::DecodedText { .. } => needle.is_ascii(),
    }
}
fn segment_uses_fallback(segment: &Segment, options: &QueryOptions, needle: &str) -> bool {
    if utf16_query_encoding(segment, options).is_some() { return !utf16_probe_supported(needle, options.mode); }
    !compatible_segment(segment, options) || !compatible_needle(needle.as_bytes(), options.mode)
}
// All starts before the final two bytes occur as the high byte(s) of a
// stored trigram. Each case variant therefore costs one lower-bound lookup,
// independent of file size; the tail also handles captures shorter than three.
fn contains_short(segment: &Segment, keys: &[u32], bytes: &[u8], mode: SearchMode) -> bool {
    let insensitive = ascii_variants(mode);
    if segment.tail[..usize::from(segment.tail_len)].windows(bytes.len()).any(|end| {
        if insensitive { end.eq_ignore_ascii_case(bytes) } else { end == bytes }
    }) {
        return true;
    }
    let mut padded = [0; 3];
    padded[..bytes.len()].copy_from_slice(bytes);
    let missing_bits = (3 - bytes.len()) * 8;
    let suffix_mask = (1u32 << missing_bits) - 1;
    any_gram_variant(&padded, insensitive, |prefix| {
        let position = keys.partition_point(|&key| key < prefix);
        keys.get(position).is_some_and(|&key| key <= (prefix | suffix_mask))
    })
}

fn ascii_variants(mode: SearchMode) -> bool {
    matches!(mode, SearchMode::DecodedText { case_sensitive: false, .. }
        | SearchMode::DecodedText { normalization: UnicodeNormalization::CaseFold, .. })
}

fn contains_gram(keys: &[u32], bytes: &[u8], mode: SearchMode) -> bool {
    any_gram_variant(bytes, ascii_variants(mode), |key| keys.binary_search(&key).is_ok())
}

fn any_gram_variant(bytes: &[u8], insensitive: bool, mut present: impl FnMut(u32) -> bool) -> bool {
    if !insensitive { return present(gram(bytes)); }
    let lower = [bytes[0].to_ascii_lowercase(), bytes[1].to_ascii_lowercase(), bytes[2].to_ascii_lowercase()];
    let case_bits = gram(&lower.map(|byte| if byte.is_ascii_lowercase() { 0x20 } else { 0 }));
    let folded = gram(&lower);
    let mut variant = case_bits;
    // At most eight raw spellings per trigram, independent of needle length.
    // Any present spelling admits exact verification; it never proves a hit.
    loop {
        if present(folded ^ variant) { return true; }
        if variant == 0 { return false; }
        variant = (variant - 1) & case_bits;
    }
}
fn source_refusal(size: usize, limits: IndexLimits) -> Option<UncoveredReason> {
    if size > limits.max_source_bytes_per_file { return Some(UncoveredReason::SourceLimit); }
    if size.saturating_sub(2) > limits.max_scratch_bytes / size_of::<u32>() {
        return Some(UncoveredReason::ScratchLimit);
    }
    None
}
fn gram(bytes: &[u8]) -> u32 {
    (u32::from(bytes[0]) << 16) | (u32::from(bytes[1]) << 8) | u32::from(bytes[2])
}
fn reserve<T>(items: &mut Vec<T>, count: usize) -> Result<(), IndexError> {
    items.try_reserve_exact(count).map_err(|_| IndexError::AllocationFailed)
}
fn allocation_bytes(segments: usize, grams: usize, scratch: usize) -> Result<u64, IndexError> {
    let candidates = CandidateIndex::allocation_bytes(segments, grams)?;
    let bytes = segments.checked_mul(size_of::<Segment>())
        .and_then(|n| grams.checked_add(scratch).and_then(|g| g.checked_mul(size_of::<u32>()))
            .and_then(|g| n.checked_add(g)))
        .and_then(|n| n.checked_add(candidates))
        .and_then(|n| n.checked_add(size_of::<EphemeralIndex<'_>>()))
        .ok_or(IndexError::LimitExceeded)?;
    u64::try_from(bytes).map_err(|_| IndexError::LimitExceeded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use fcb_core::{QueryGeneration, SourceRevision};
    use fcb_source::{CaptureRequest, CompleteCapture};

    fn owner() -> ArenaOwnerId { ArenaOwnerId::new(61).unwrap() }
    fn capture(number: u64, text: &[u8]) -> CompleteCapture {
        CompleteCapture::new(CaptureRequest::new(FileId::new(owner(), number).unwrap(),
            SourceRevision::new(owner(), number).unwrap()).unwrap(),
            ByteLength::new(text.len() as u64), Arc::from(text)).unwrap()
    }
    fn manifest<'a>(docs: &'a [SearchDocument<'a>]) -> SearchManifest<'a> {
        SearchManifest::new(SearchManifestId::new(owner(), 1).unwrap(), docs, &[],
            MembershipState::Closed, ManifestLimits::default()).unwrap()
    }
    fn budget() -> ResourceBudget { ResourceBudget::new(owner(), ByteLength::new(1_000_000)).unwrap() }
    fn allocation(id: u64) -> ResourceAllocationId { ResourceAllocationId::new(id).unwrap() }
    fn options() -> QueryOptions { QueryOptions::new(QueryGeneration::new(owner(), 3).unwrap()) }

    #[test]
    fn manifest_rejects_duplicates_wrong_captures_and_unavailable_overlap() {
        let c = capture(1, b"one");
        let d = SearchDocument::new(c.request().file(), "one.rs", &c);
        assert!(SearchManifest::new(SearchManifestId::new(owner(), 1).unwrap(),
            &[d.clone(), d.clone()], &[], MembershipState::Closed, ManifestLimits::default()).is_err());
        let wrong = SearchDocument::new(FileId::new(owner(), 2).unwrap(), "one.rs", &c);
        assert!(SearchManifest::new(SearchManifestId::new(owner(), 1).unwrap(), &[wrong], &[],
            MembershipState::Closed, ManifestLimits::default()).is_err());
        assert!(SearchManifest::new(SearchManifestId::new(owner(), 1).unwrap(), &[d],
            &[c.request().file()], MembershipState::Closed, ManifestLimits::default()).is_err());
    }

    #[test]
    fn substring_candidates_have_no_false_negatives_and_eliminate_absent_grams() {
        let c = capture(1, b"banana bandana");
        let docs = [SearchDocument::new(c.request().file(), "fruit.rs", &c)];
        let index = EphemeralIndex::build(manifest(&docs), IndexLimits::default(), &budget(), allocation(1), || false).unwrap();
        for start in 0..c.bytes().len() {
            for end in start + 1..=c.bytes().len() {
                let needle = std::str::from_utf8(&c.bytes()[start..end]).unwrap();
                // Parse a quoted phrase so spaces remain part of the needle.
                let query = ParsedQuery::parse(&format!("\"{needle}\"")).unwrap();
                assert!(index.may_match(0, &query, &options()).unwrap());
            }
        }
        assert!(!index.may_match(0, &ParsedQuery::parse("missing").unwrap(), &options()).unwrap());
    }

    #[test]
    fn every_quota_refusal_keeps_a_direct_scan_candidate() {
        let c = capture(1, b"abcdefghi");
        let docs = [SearchDocument::new(c.request().file(), "file.rs", &c)];
        let query = ParsedQuery::parse("abc").unwrap();
        for limits in [
            IndexLimits { max_source_bytes_per_file: 2, ..Default::default() },
            IndexLimits { max_scratch_bytes: 0, ..Default::default() },
            IndexLimits { max_grams_per_file: 0, ..Default::default() },
            IndexLimits { max_total_grams: 0, ..Default::default() },
            IndexLimits { max_source_bytes_total: 0, ..Default::default() },
        ] {
            let index = EphemeralIndex::build(manifest(&docs), limits, &budget(), allocation(1), || false).unwrap();
            assert_eq!(index.statistics().uncovered_files, 1);
            assert!(index.may_match(0, &query, &options()).unwrap());
        }
    }

    #[test]
    fn incompatible_semantics_never_use_raw_negative_certificates() {
        let c = capture(1, "Straße".as_bytes());
        let docs = [SearchDocument::new(c.request().file(), "file.rs", &c)];
        let index = EphemeralIndex::build(manifest(&docs), IndexLimits::default(), &budget(), allocation(1), || false).unwrap();
        let query = ParsedQuery::parse("STRASSE").unwrap();
        // Lowercase preserves ß, so the raw capture can reject "ss".
        let lower = options().with_mode(SearchMode::DecodedText {
            case_sensitive: false, normalization: UnicodeNormalization::Exact });
        assert!(!index.may_match(0, &query, &lower).unwrap());
        for normalization in [UnicodeNormalization::CaseFold, UnicodeNormalization::Canonical] {
            let opts = options().with_mode(SearchMode::DecodedText { case_sensitive: false, normalization });
            assert!(index.may_match(0, &query, &opts).unwrap());
        }
        assert!(index.may_match(0, &query, &options().with_encoding(DetectedEncoding::Utf16Le)).unwrap());
    }

    #[test]
    fn malformed_utf8_is_a_text_candidate_even_when_grams_are_absent() {
        let c = capture(1, b"ab\xffcd");
        let docs = [SearchDocument::new(c.request().file(), "file.rs", &c)];
        let index = EphemeralIndex::build(manifest(&docs), IndexLimits::default(), &budget(), allocation(1), || false).unwrap();
        let query = ParsedQuery::parse("missing").unwrap();
        assert!(index.may_match(0, &query, &options()).unwrap());
        assert!(!index.may_match(0, &query, &options().with_mode(SearchMode::RawBytes)).unwrap());
    }

    #[test]
    fn leases_cover_old_new_overlap_and_cancellation_releases_only_candidate() {
        let c = capture(1, b"abcdefghi");
        let docs = [SearchDocument::new(c.request().file(), "file.rs", &c)];
        let budget = budget();
        let first = EphemeralIndex::build(manifest(&docs), IndexLimits::default(), &budget, allocation(1), || false).unwrap();
        let retained = budget.accounting().reserved().get();
        assert_eq!(retained, first.statistics().retained_bytes);
        let second = EphemeralIndex::build(manifest(&docs), IndexLimits::default(), &budget, allocation(2), || false).unwrap();
        assert_eq!(budget.accounting().reserved().get(), retained * 2);
        drop(second);
        let mut checks = 0;
        let canceled = EphemeralIndex::build(manifest(&docs), IndexLimits::default(), &budget, allocation(3), || {
            checks += 1; checks == 4
        });
        assert!(matches!(canceled, Err(IndexError::Canceled)));
        assert_eq!(budget.accounting().reserved().get(), retained);
        drop(first);
        assert_eq!(budget.accounting().reserved().get(), 0);
    }

    #[test]
    fn insufficient_shared_budget_refuses_before_any_index_is_published() {
        let c = capture(1, b"abcdefghi");
        let docs = [SearchDocument::new(c.request().file(), "file.rs", &c)];
        let budget = ResourceBudget::new(owner(), ByteLength::new(1)).unwrap();
        assert!(matches!(EphemeralIndex::build(manifest(&docs), IndexLimits::default(), &budget,
            allocation(1), || false), Err(IndexError::ResourceDenied)));
        assert_eq!(budget.accounting().reserved().get(), 0);
    }
}
