#![forbid(unsafe_code)]

//! Comparison of two explicitly retained observed passages. The caller keeps
//! both original readers alive throughout the bounded worker operation. The
//! core borrows their immutable extents without source rebinding, rereading,
//! decoding, or inventing a complete capture. Observation receipts retain their
//! original SHA-256, requested/observed ranges and consistency evidence.

use fcb::analysis::comparison::{ObservedComparison, ComparisonError,
    ComparisonQuality, ComparisonRelation, CorrespondenceKind, MAX_DIFF_EDITS, MAX_DIFF_WORK};
pub use fcb::analysis::comparison::ComparisonLimits as ObservedReaderComparisonLimits;
use super::{ObservedReaderSession, ObservedReaderError, Observation, ArenaOwnerId,
    ByteRange, ByteLength, QueryGeneration, ResourceBudget, ResourceAllocationId,
    Output, HostResponse, MANAGED_BYTES, EXIT_OK, EXIT_PARTIAL,
    MAX_OBSERVED_READER_WINDOW_BYTES, check, encode_observation};

impl ObservedReaderSession {
    /// Compare only the selected original bytes in two retained observations.
    /// Every nonempty input must be inside its accepted byte window; an empty
    /// input must name a point in that same observed interval. Unknown holes
    /// and evicted IDs fail instead of obtaining a new source observation.
    ///
    /// Reader owners and the fresh private analysis owner must all be distinct.
    /// Generation strictly increases across admitted attempts on the before
    /// reader, including canceled attempts; it is independent of search IDs.
    /// No source bytes, metadata, path or decoder are consulted during comparison.
    ///
    /// The entire bounded partition is returned in absolute original-byte
    /// coordinates (at most 1029 spans). Exactness concerns these two passages
    /// only. Raw intervals may split encoded text and imply no history or file
    /// continuity. Navigate/copy only through the matching original observations,
    /// or an explicitly frozen host copy of their already delivered bytes.
    pub fn compare_retained_ranges(&mut self, before_observation: u64, before_range: ByteRange,
        after: &Self, after_observation: u64, after_range: ByteRange,
        analysis_owner: ArenaOwnerId, generation: u64, limits: ObservedReaderComparisonLimits,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, ObservedReaderError> {
        if self.owner() == after.owner() || analysis_owner == self.owner()
            || analysis_owner == after.owner() {
            return Err(ComparisonError::OwnerMismatch.into());
        }
        if generation == 0 || generation <= self.last_comparison_attempt {
            return Err(ComparisonError::Stale.into());
        }
        if limits.max_source_bytes > MAX_OBSERVED_READER_WINDOW_BYTES
            || before_range.len().get() > limits.max_source_bytes as u64
            || after_range.len().get() > limits.max_source_bytes as u64
            || limits.max_edit_distance > MAX_DIFF_EDITS || limits.max_work > MAX_DIFF_WORK {
            return Err(ComparisonError::Limits.into());
        }
        // Identity/range admission is bounded by the fixed observation slots.
        // Poll only after admission so even immediate cancellation consumes this
        // generation. Cloning an Observation shares its existing payload lease.
        let before_page = self.comparison_input(before_observation, before_range)?;
        let after_page = after.comparison_input(after_observation, after_range)?;
        self.last_comparison_attempt = generation;
        check(&mut canceled)?;
        let pool = self.budget.pool().ok_or(ComparisonError::ResourceDenied)?;
        let budget = ResourceBudget::new_in_pool(analysis_owner, ByteLength::new(MANAGED_BYTES), &pool)
            .map_err(|_| ComparisonError::ResourceDenied)?;
        let query = QueryGeneration::new(analysis_owner, generation)
            .map_err(|_| ObservedReaderError::IdentityExhausted)?;
        let allocation = ResourceAllocationId::new(1)
            .map_err(|_| ObservedReaderError::IdentityExhausted)?;
        let comparison = ObservedComparison::build_ranges(&before_page.extent, &after_page.extent,
            before_range, after_range, query, limits, &budget, allocation, &mut canceled)?;
        comparison.validate_delivery(&before_page.extent, &after_page.extent, query)?;
        let exact = comparison.quality() == ComparisonQuality::Exact;
        let stats = comparison.stats();
        let mut out = self.output("compare-ranges")?;
        out.literal(",\"comparison_scope\":\"retained-observed-ranges\",\"before_input_range\":")?;
        out.range(before_range)?;
        out.literal(",\"after_input_range\":")?; out.range(after_range)?;
        out.literal(",\"comparison_owner\":")?; out.integer(analysis_owner.get())?;
        out.literal(",\"comparison_generation\":")?; out.integer(generation)?;
        out.literal(",\"comparison_complete\":")?; out.boolean(exact)?;
        out.literal(",\"comparison_quality\":")?;
        out.quoted(match comparison.quality() {
            ComparisonQuality::Exact => "exact", ComparisonQuality::WorkLimit => "work-limit",
            ComparisonQuality::EditLimit => "edit-limit",
        })?;
        out.literal(",\"relation\":")?;
        out.quoted(match comparison.relation() {
            ComparisonRelation::Identical => "identical", ComparisonRelation::Different => "different",
            ComparisonRelation::Undetermined => "undetermined",
        })?;
        out.literal(",\"coordinate_domain\":\"original-bytes-may-split-text\",\"alignment_semantics\":\"deterministic-not-identity-proof\",\"source_reopened\":false,\"whole_file_comparison\":false,\"additional_source_bytes_read\":\"0\",\"additional_read_calls\":\"0\"")?;
        out.literal(",\"max_source_bytes\":")?; out.integer(limits.max_source_bytes as u64)?;
        out.literal(",\"max_edit_distance\":")?; out.integer(limits.max_edit_distance as u64)?;
        out.literal(",\"max_work\":")?; out.integer(limits.max_work)?;
        out.literal(",\"work_units\":")?; out.integer(stats.work_units)?;
        out.literal(",\"edit_distance\":")?;
        match stats.edit_distance { Some(value) => out.integer(value as u64)?, None => out.literal("null")? }
        out.literal(",\"before_source\":")?; source(&mut out, self, &before_page)?;
        out.literal(",\"after_source\":")?; source(&mut out, after, &after_page)?;
        out.literal(",\"total_spans\":")?; out.integer(comparison.spans().len() as u64)?;
        out.literal(",\"spans\":[")?;
        for (index, span) in comparison.spans().iter().enumerate() {
            check(&mut canceled)?;
            if index > 0 { out.literal(",")?; }
            out.literal("{\"span\":")?; out.integer(index as u64)?;
            out.literal(",\"kind\":")?;
            out.quoted(match span.kind() {
                CorrespondenceKind::Equal => "equal", CorrespondenceKind::Changed => "changed",
                CorrespondenceKind::Unresolved => "unresolved",
            })?;
            out.literal(",\"before_range\":")?; out.range(span.before())?;
            out.literal(",\"after_range\":")?; out.range(span.after())?;
            out.literal("}")?;
        }
        out.literal("]}\n")?;
        check(&mut canceled)?;
        comparison.validate_delivery(&before_page.extent, &after_page.extent, query)?;
        self.finish_output(out, if exact { EXIT_OK } else { EXIT_PARTIAL }, &mut canceled)
    }

    fn comparison_input(&self, observation: u64, selected: ByteRange)
        -> Result<Observation, ObservedReaderError> {
        if !selected.is_empty() {
            // Use the same original-byte authority as retained transfer/copy:
            // decoder-only lookbehind/lookahead does not become selected input.
            self.retained_byte_selection(observation, selected, || false)?;
        } else {
            let page = self.observation(observation)?;
            let available = page.extent.range();
            if selected.start() < page.plan.visible.start().max(available.start())
                || selected.end() > page.plan.visible.end().min(available.end()) {
                return Err(ObservedReaderError::InvalidRange);
            }
            page.extent.range_bytes(selected)?;
        }
        Ok(self.observation(observation)?.clone())
    }
}

fn source(out: &mut Output, reader: &ObservedReaderSession, page: &Observation)
    -> Result<(), ObservedReaderError> {
    out.literal("{\"owner\":")?; out.integer(reader.owner().get())?;
    out.literal(",\"file_id\":")?; out.integer(page.extent.request().file().get())?;
    out.literal(",\"source_revision\":")?; out.integer(page.extent.request().revision().get())?;
    out.literal(",\"path\":")?; out.path(&reader.path)?;
    out.literal(",\"capture_kind\":\"observed-extent\",\"source_observation\":\"open-file-ranges-not-atomic\",\"whole_file_immutable\":false")?;
    encode_observation(out, page, false)?;
    out.literal("}")?;
    Ok(())
}
