#![forbid(unsafe_code)]

//! A frozen, source-specific reading-trail proposal. Existing facade engines
//! identify declaration evidence and qualified Markdown heading spans; the host
//! retains bounded metadata for explicit review. Saving re-verifies the exact
//! archive member and creates one immutable FCBT with the reviewed selections.
//! No live path, generic evidence planner, compiler claim or source export is
//! introduced. Optional suggestions never become saved visits without a mask.

use std::{mem::size_of, path::Path};
use fcb::{ArenaOwnerId, ByteLength, ByteRange, FileId, QueryGeneration, SourceRevision};
use fcb::search::paged_snapshot::{PagedCapture, PagedMemberData};
use fcb::search::trail::{append_selections, TrailBytes, TrailEntry, TrailError, TrailReadError,
    TrailView, MAX_TRAIL_ITEMS};
use fcb::search::trail::context::TrailContext;
use fcb::store::{Sha256Digest, trail::{MAX_RATIONALE_BYTES, MAX_TRAIL_PATH_BYTES, MAX_TRAIL_TITLE_BYTES}};
use fcb_core::ResourceLease;
use crate::{AppError, input};
use crate::host::HostResponse;
use crate::host::reader::MAX_READER_SOURCE_BYTES;
use crate::output::{Output, OutputError};
use super::{SavedRepositorySession, SavedRepositoryError, SavedTrailError, SavedTrailWriteParent, check};
use super::write::{MAX_RECEIPT_BYTES, encode_artifact, encode_parent, encode_policy,
    encode_receipt_identity, reply_storage};

pub const MAX_SAVED_TRAIL_CONTEXT_CANDIDATES: usize = fcb::search::trail::context::MAX_TRAIL_CONTEXT_CANDIDATES;
pub const MAX_SAVED_TRAIL_CONTEXT_REFERENCE_BYTES: u64 = 64 * 1024 * 1024;

/// The context generation, not its path or a caller-supplied range, owns each
/// reviewed item. Bit `id - 1` selects a frozen candidate; bit zero is required.
/// The selected passage receives the user's rationale, and additional reviewed
/// passages preserve the proposal's short evidence-qualified rationale.
#[derive(Clone, Copy)]
pub struct SavedTrailContextWriteRequest<'a> {
    pub operation: u64,
    pub parent: Option<SavedTrailWriteParent>,
    pub generation: u64,
    pub selected_mask: u64,
    pub title: &'a str,
    pub rationale: &'a str,
    pub destination: &'a Path,
}

pub(in crate::host::saved_repository) struct AcceptedTrailContext {
    owner: ArenaOwnerId,
    archive: Sha256Digest,
    member: usize,
    path: Vec<u8>,
    report: TrailContext,
    max_candidates: usize,
    max_source_bytes: u64,
    max_reference_bytes: u64,
    member_bytes_read: u64,
    member_read_calls: u64,
    _lease: ResourceLease,
}

impl AcceptedTrailContext {
    fn generation(&self) -> u64 { self.report.generation().get() }

    fn validate(&self, owner: ArenaOwnerId, archive: Sha256Digest, generation: u64)
        -> Result<(), SavedTrailError> {
        if owner != self.owner || archive != self.archive || generation != self.generation() {
            return Err(SavedTrailError::StaleContext);
        }
        Ok(())
    }

    fn reviewed_totals(&self, mask: u64) -> Result<(usize, u64), SavedTrailError> {
        let count = self.report.candidates().len();
        // The core admits at most 32 rows; the shift remains defined even for
        // a forged all-ones caller mask. The required selection is always id1.
        if count == 0 || count > MAX_SAVED_TRAIL_CONTEXT_CANDIDATES
            || mask & 1 == 0 || mask >> count != 0 {
            return Err(SavedTrailError::InvalidLimits);
        }
        let mut selected = 0usize;
        let mut bytes = 0u64;
        for (index, candidate) in self.report.candidates().iter().enumerate() {
            if mask & (1u64 << index) != 0 {
                selected += 1;
                bytes = bytes.checked_add(candidate.original_range().len().get())
                    .ok_or(SavedTrailError::ContextSelectionLimit)?;
            }
        }
        if bytes > self.max_reference_bytes { return Err(SavedTrailError::ContextSelectionLimit); }
        Ok((selected, bytes))
    }
}

impl SavedRepositorySession {
    pub fn trail_context_generation(&self) -> Option<u64> {
        self.trail_context.as_ref().map(AcceptedTrailContext::generation)
    }
    pub const fn last_trail_context_attempt(&self) -> u64 { self.last_trail_context_attempt }

    /// Verify one explicitly selected member before producing a bounded
    /// source-specific proposal. Its complete response is prepared before the
    /// old proposal is replaced. A failed attempt consumes its generation but
    /// leaves the previous accepted proposal, attached trail and queries intact.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_trail_context(&mut self, generation: u64, member: usize,
        selection: ByteRange, max_candidates: usize, max_source_bytes: u64,
        max_reference_bytes: u64, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, SavedTrailError> {
        if generation == 0 || generation <= self.last_trail_context_attempt {
            return Err(SavedTrailError::StaleContext);
        }
        self.last_trail_context_attempt = generation;
        check(&mut canceled)?;
        if !(1..=MAX_SAVED_TRAIL_CONTEXT_CANDIDATES).contains(&max_candidates)
            || max_source_bytes == 0 || max_source_bytes > MAX_READER_SOURCE_BYTES as u64
            || max_reference_bytes > MAX_SAVED_TRAIL_CONTEXT_REFERENCE_BYTES {
            return Err(SavedTrailError::InvalidLimits);
        }
        if selection.len().get() > max_reference_bytes { return Err(SavedTrailError::ContextSelectionLimit); }
        let source = self.archive.directory().member(member).ok_or(TrailReadError::MissingMember)?;
        let (source_bytes, source_digest) = match source.data {
            PagedMemberData::Captured { byte_length, digest, .. } => (byte_length as u64, digest),
            PagedMemberData::Unavailable(_) => return Err(TrailReadError::UnavailableMember.into()),
        };
        if selection.end().get() > source_bytes { return Err(TrailReadError::InvalidRange.into()); }
        if source_bytes > max_source_bytes { return Err(SavedTrailError::ContextSourceLimit); }
        if source.path.len() > MAX_TRAIL_PATH_BYTES { return Err(TrailError::Path.into()); }
        let path_len = source.path.len();
        let owner = self.owner();
        let archive = self.archive_digest();
        let [state_id, source_id, capture_id, metadata_id, scratch_id, document_id, extractor_id, headings_id] = self.allocations()?;
        let lease = self.budget.try_reserve_managed(owner, state_id,
            ByteLength::new((size_of::<AcceptedTrailContext>() + path_len) as u64))
            .map_err(|_| AppError::Admission)?;
        let mut path = Vec::new(); path.try_reserve_exact(path_len).map_err(|_| AppError::Admission)?;
        if path.capacity() > path_len { return Err(AppError::Admission.into()); }
        path.extend_from_slice(self.archive.directory().member(member).ok_or(TrailReadError::MissingMember)?.path);
        let value = u64::try_from(member).ok().and_then(|n| n.checked_add(1))
            .ok_or(SavedRepositoryError::IdentityExhausted)?;
        let file = FileId::new(owner, value).map_err(|_| SavedRepositoryError::IdentityExhausted)?;
        let revision = SourceRevision::new(owner, value).map_err(|_| SavedRepositoryError::IdentityExhausted)?;
        let qgen = QueryGeneration::new(owner, generation).map_err(|_| SavedTrailError::StaleContext)?;
        let before = self.archive.load_stats();
        let capture = PagedCapture::load(&mut self.archive, member, file, revision,
            &self.budget, [source_id, capture_id], &mut canceled).map_err(SavedRepositoryError::from)?;
        if capture.source_digest() != source_digest || capture.bytes().len() as u64 != source_bytes {
            return Err(TrailReadError::ChangedSource.into());
        }
        let report = TrailContext::build(&capture, &path, selection, qgen, max_candidates,
            &self.budget, [metadata_id, scratch_id, document_id, extractor_id, headings_id], &mut canceled)?;
        let after = self.archive.load_stats();
        // The proposal owns metadata only. Retire verified bytes on this worker
        // before admitting the result response and optional old/new overlap.
        drop(capture);
        let candidate = AcceptedTrailContext { owner, archive, member, path, report,
            max_candidates, max_source_bytes, max_reference_bytes,
            member_bytes_read: after.bytes_read - before.bytes_read,
            member_read_calls: after.read_calls - before.read_calls, _lease: lease };
        let mut out = self.output("trail-context")?;
        encode_context(&mut out, &candidate, generation, &mut canceled)?;
        let response = self.finish(out, !candidate.report.context_complete(), &mut canceled)?;
        self.trail_context = Some(candidate);
        Ok(response)
    }

    /// Replay the frozen metadata without source I/O. A later rejected prepare
    /// attempt does not invalidate the accepted generation; the high-water mark
    /// remains visible so transports can reconcile uncertain replies safely.
    pub fn trail_context_page(&mut self, generation: u64, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, SavedTrailError> {
        check(&mut canceled)?;
        let mut out = self.output("trail-context-page")?;
        let context = self.trail_context.as_ref().ok_or(SavedTrailError::MissingContext)?;
        context.validate(self.owner(), self.archive_digest(), generation)?;
        encode_context(&mut out, context, self.last_trail_context_attempt, &mut canceled)?;
        let partial = !context.report.context_complete();
        Ok(self.finish(out, partial, &mut canceled)?)
    }

    /// Save exactly the reviewed candidate mask in one immutable artifact.
    /// Previous visits remain unchanged, including repeated and unavailable
    /// references. The new visits are explicit user selections, and optional
    /// proposals retain their qualified rationale rather than compiler claims.
    pub fn write_trail_context(&mut self, request: SavedTrailContextWriteRequest<'_>,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, SavedTrailError> {
        if request.operation == 0 || request.operation <= self.last_trail_write_attempt {
            return Err(SavedTrailError::StaleWrite);
        }
        self.last_trail_write_attempt = request.operation;
        check(&mut canceled)?;
        if request.title.len() > MAX_TRAIL_TITLE_BYTES || request.rationale.len() > MAX_RATIONALE_BYTES
            || request.destination.as_os_str().is_empty() || request.destination.as_os_str().len() > 16_384 {
            return Err(SavedTrailError::InvalidLimits);
        }
        if !input::NATIVE_FILE_SUPPORTED { return Err(AppError::UnsupportedPlatform.into()); }
        let owner = self.owner(); let archive = self.archive_digest();
        let (added_items, added_bytes) = {
            let context = self.trail_context.as_ref().ok_or(SavedTrailError::MissingContext)?;
            context.validate(owner, archive, request.generation)?;
            context.reviewed_totals(request.selected_mask)?
        };
        let [output_id, reply_id, path_id, source_id, selected_id, entries_id, artifact_id] = self.allocations()?;
        let _paths = self.budget.try_reserve_managed(owner, path_id, ByteLength::new(64 * 1024))
            .map_err(|_| AppError::Admission)?;
        let destination = input::absolute(request.destination)?;
        if destination.as_os_str().len() > 16_384 { return Err(SavedTrailError::InvalidLimits); }
        let parent = match request.parent {
            Some(expected) => {
                let trail = self.trail.as_ref().ok_or(SavedTrailError::MissingTrail)?;
                trail.validate(owner, archive, expected.generation)?;
                if trail.digest != expected.digest { return Err(SavedTrailError::ParentMismatch); }
                let view = TrailView::open(&trail.bytes, &mut canceled)?;
                if request.title != view.title() { return Err(SavedTrailError::ParentMismatch); }
                Some(view)
            }
            None => None,
        };
        let result_items = parent.map_or(0, |view| view.len()).checked_add(added_items).ok_or(TrailError::Limit)?;
        if result_items > MAX_TRAIL_ITEMS { return Err(TrailError::Limit.into()); }
        let result_bytes = parent.map_or(0, |view| view.reference_bytes()).checked_add(added_bytes).ok_or(TrailError::Limit)?;
        let context = self.trail_context.as_ref().ok_or(SavedTrailError::MissingContext)?;
        let charge = size_of::<Vec<TrailEntry<'_>>>() + added_items * size_of::<TrailEntry<'_>>();
        let _selected = self.budget.try_reserve_managed(owner, selected_id, ByteLength::new(charge as u64))
            .map_err(|_| AppError::Admission)?;
        let mut selections = Vec::new(); selections.try_reserve_exact(added_items).map_err(|_| AppError::Admission)?;
        if selections.capacity() > added_items { return Err(AppError::Admission.into()); }
        for (index, candidate) in context.report.candidates().iter().enumerate() {
            if request.selected_mask & (1u64 << index) != 0 {
                selections.push(TrailEntry { archive, source: context.report.source_digest(),
                    source_length: context.report.source_bytes(), path: &context.path,
                    range: candidate.original_range(),
                    rationale: if index == 0 { request.rationale } else { candidate.rationale() } });
            }
        }
        let mut out = Output::new(owner, MAX_RECEIPT_BYTES, &self.budget, output_id)?;
        let (reply, reply_lease) = reply_storage(owner, &self.budget, reply_id)?;
        encode_context_write(self, &mut out, context, request, &destination, parent, added_items, added_bytes)?;
        let before = self.archive.load_stats();
        let mut source_verified = false;
        // Borrow only the retained descriptor for I/O. The proposal and parent
        // remain immutable, and the source pathname is never authority.
        let built = (|| -> Result<TrailBytes, SavedTrailError> {
            let verified = self.archive.load(context.member, &self.budget, source_id, &mut canceled)
                .map_err(SavedRepositoryError::from)?;
            if verified.archive_digest() != archive || verified.source_digest() != context.report.source_digest()
                || verified.bytes().len() as u64 != context.report.source_bytes() {
                return Err(TrailReadError::ChangedSource.into());
            }
            source_verified = true;
            Ok(append_selections(owner, parent, request.title, &selections, &self.budget,
                [entries_id, artifact_id], &mut canceled)?)
        })();
        let after = self.archive.load_stats();
        encode_artifact(&mut out, built.as_ref().ok(), result_items as u64, result_bytes, source_verified,
            after.bytes_read.saturating_sub(before.bytes_read),
            after.read_calls.saturating_sub(before.read_calls))?;
        self.publish_trail_write(request.operation, &destination, built, out, reply, reply_lease, &mut canceled)
    }
}

fn encode_context(out: &mut Output, context: &AcceptedTrailContext, last_attempt: u64,
    canceled: &mut impl FnMut() -> bool) -> Result<(), SavedTrailError> {
    check(canceled)?;
    out.literal(",\"context_generation\":")?; out.integer(context.generation())?;
    out.literal(",\"accepted_trail_context_generation\":")?; out.integer(context.generation())?;
    out.literal(",\"last_trail_context_attempt\":")?; out.integer(last_attempt)?;
    source_fields(out, context)?;
    out.literal(",\"scope\":\"selected-saved-member\",\"readiness\":\"verified-capture\",\"source_verified\":true,\"archive_path_reopened\":false,\"live_source_reopened\":false,\"retained_source_payload_bytes\":\"0\",\"semantic_complete\":false,\"selection_policy\":\"explicit-review-required\",\"reference_byte_basis\":\"sum-of-original-ranges-including-overlap\",\"scalar_count\":null,\"token_count\":null")?;
    out.literal(",\"extraction_status\":")?; out.quoted(context.report.status().code())?;
    out.literal(",\"context_complete\":")?; out.boolean(context.report.context_complete())?;
    let stats = context.report.stats();
    for (key, value) in [
        ("max_candidates", context.max_candidates as u64), ("max_source_bytes", context.max_source_bytes),
        ("max_reference_bytes", context.max_reference_bytes), ("candidate_count", context.report.candidates().len() as u64),
        ("reference_bytes", context.report.reference_bytes()), ("member_bytes_read", context.member_bytes_read),
        ("member_read_calls", context.member_read_calls), ("extracted_candidates", stats.extracted_candidates as u64),
        ("duplicate_ranges", stats.duplicate_ranges as u64), ("omitted_candidate_limit", stats.omitted_candidate_limit as u64),
        ("omitted_label_limit", stats.omitted_label_limit as u64),
    ] { out.literal(",")?; out.quoted(key)?; out.literal(":")?; out.integer(value)?; }
    out.literal(",\"omitted_categories\":[\"cross-source-relationships\",\"markdown-section-bodies\"],\"candidates\":[")?;
    for (index, candidate) in context.report.candidates().iter().enumerate() {
        check(canceled)?;
        if index > 0 { out.literal(",")?; }
        out.literal("{\"id\":")?; out.integer(candidate.id())?;
        out.literal(",\"required\":")?; out.boolean(candidate.required())?;
        out.literal(",\"original_range\":")?; out.range(candidate.original_range())?;
        out.literal(",\"reference_bytes\":")?; out.integer(candidate.original_range().len().get())?;
        out.literal(",\"evidence_level\":")?; out.quoted(candidate.evidence().code())?;
        out.literal(",\"label\":")?; out.quoted(candidate.label())?;
        out.literal(",\"rationale\":")?; out.quoted(candidate.rationale())?;
        out.literal(",\"distance_bytes\":")?; out.integer(candidate.distance_bytes())?;
        out.literal("}")?;
    }
    out.literal("]}\n")?;
    Ok(())
}

fn source_fields(out: &mut Output, context: &AcceptedTrailContext) -> Result<(), OutputError> {
    out.literal(",\"member\":")?; out.integer(context.member as u64)?;
    out.literal(",\"file_id\":")?; out.integer(context.report.file().get())?;
    out.literal(",\"source_revision\":")?; out.integer(context.report.revision().get())?;
    out.literal(",\"source_digest\":")?; out.quoted(&context.report.source_digest().to_hex())?;
    out.literal(",\"source_bytes\":")?; out.integer(context.report.source_bytes())?;
    out.literal(",\"path\":")?; out.path(&fcb::search::RawPath::from_bytes(context.path.as_slice()).to_path_buf())?;
    out.literal(",\"selection\":")?; out.range(context.report.selection())?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn encode_context_write(session: &SavedRepositorySession, out: &mut Output, context: &AcceptedTrailContext,
    request: SavedTrailContextWriteRequest<'_>, destination: &Path, parent: Option<TrailView<'_>>,
    added_items: usize, added_bytes: u64) -> Result<(), OutputError> {
    encode_receipt_identity(session, out, "trail-context-write", request.operation, destination)?;
    out.literal(",\"mode\":")?; out.quoted(if parent.is_some() { "append" } else { "new" })?;
    encode_parent(out, request.parent.map(|p| p.generation), parent)?;
    source_fields(out, context)?;
    out.literal(",\"context_generation\":")?; out.integer(request.generation)?;
    out.literal(",\"selected_mask\":")?; out.integer(request.selected_mask)?;
    out.literal(",\"added_items\":")?; out.integer(added_items as u64)?;
    out.literal(",\"added_reference_bytes\":")?; out.integer(added_bytes)?;
    out.literal(",\"title\":")?; out.quoted(request.title)?;
    out.literal(",\"rationale\":")?; out.quoted(request.rationale)?;
    out.literal(",\"saved_evidence_level\":\"explicit-user-selection\",\"selection_policy\":\"explicit-reviewed-candidate-mask\",\"selected_candidates\":[")?;
    let mut emitted = false;
    for (index, candidate) in context.report.candidates().iter().enumerate() {
        if request.selected_mask & (1u64 << index) == 0 { continue; }
        if emitted { out.literal(",")?; } emitted = true;
        out.literal("{\"id\":")?; out.integer(candidate.id())?;
        out.literal(",\"original_range\":")?; out.range(candidate.original_range())?;
        out.literal(",\"evidence_level\":")?; out.quoted(candidate.evidence().code())?;
        out.literal(",\"rationale\":")?;
        out.quoted(if index == 0 { request.rationale } else { candidate.rationale() })?;
        out.literal("}")?;
    }
    out.literal("]")?;
    encode_policy(out)
}
