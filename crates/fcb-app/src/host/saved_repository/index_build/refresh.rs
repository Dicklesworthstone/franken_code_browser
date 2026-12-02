#![forbid(unsafe_code)]

//! Worker-side composition of the production FCBS/FCBD validators, verified
//! segment materializer and content-reuse engine. Prior paths are explicit
//! inputs; the target always remains the session's already-open archive.

use super::*;
use fcb::search::snapshot_index::RefreshStats;
use fcb::search::snapshot_index::paged::PostingPageIo;

/// An explicitly selected prior FCBS archive and its original trusted FCBD
/// manifest pin. The pin must come from the prior build receipt, not a checksum
/// freshly computed from an untrusted index. This operation verifies all prior
/// posting pages before allowing reuse. `max_page_bytes` bounds that complete
/// verification work separately from resident memory and new source reads.
#[derive(Clone, Copy, Debug)]
pub struct SavedIndexRefreshBase<'a> {
    pub archive: &'a Path,
    pub index: &'a Path,
    pub index_pin: Sha256Digest,
    pub max_page_bytes: u64,
}

#[derive(Default)]
struct RefreshReceipt {
    archive_digest: Option<Sha256Digest>,
    archive_validation_bytes: Option<u64>,
    archive_body_verified: bool,
    index_io: Option<PostingPageIo>,
    verified_page_bytes: Option<u64>,
    reuse: Option<RefreshStats>,
}

impl SavedRepositorySession {
    /// Refresh a NEW FCBD artifact for the retained target archive by reusing
    /// compatible complete segments from an explicitly selected old capture.
    /// Full base archive validation uses exactly this session's archive limits;
    /// it does not load base source members to reconstruct posting segments.
    ///
    /// Reuse is by captured SHA-256, original length and encoding semantics,
    /// not path, ordinal or rename inference. The existing accepted index,
    /// results and independently opened readers survive every outcome. Output
    /// is never automatically attached. This shares the full-build operation
    /// high-water and one effect-aware retained receipt, including cancellation.
    pub fn refresh_index(&mut self, operation: u64, base: SavedIndexRefreshBase<'_>,
        destination: &Path, limits: SavedIndexBuildLimits, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, SavedRepositoryError> {
        if operation == 0 || operation <= self.last_index_build_attempt {
            return Err(SavedRepositoryError::StaleIndexBuild);
        }
        self.last_index_build_attempt = operation;
        check(&mut canceled)?;
        let engine_limits = limits.engine()?;
        if base.max_page_bytes > MAX_PAGED_POSTINGS_BYTES as u64
            || [destination, base.archive, base.index].iter().any(|path|
                path.as_os_str().is_empty() || path.as_os_str().len() > 16_384) {
            return Err(SavedRepositoryError::InvalidLimits);
        }
        if !input::NATIVE_FILE_SUPPORTED { return Err(AppError::UnsupportedPlatform.into()); }
        let [paths_id] = self.allocations()?;
        let _paths = self.budget.try_reserve_managed(self.owner(), paths_id,
            ByteLength::new((4 * 16_384 + 3 * std::mem::size_of::<PathBuf>()) as u64))
            .map_err(|_| AppError::Admission)?;
        let destination = input::absolute(destination)?;
        let base_archive_path = input::absolute(base.archive)?;
        let base_index_path = input::absolute(base.index)?;
        if destination == self.path || destination == base_archive_path || destination == base_index_path {
            return Err(SavedRepositoryError::InvalidLimits);
        }

        // Admission includes the old terminal receipt, accepted query/index and
        // every candidate owner while alive. Base and target use the SAME owner
        // with distinct allocation IDs; no separately opened session can lend
        // an index whose source identity belongs to an incompatible owner.
        let [output_id, reply_id, archive_id, pages_id, prior_id, index_id, member_id,
            capture_id, scratch_id, lookup_id, inverse_id, artifact_id] = self.allocations()?;
        let mut out = Output::new(self.owner(), MAX_BUILD_RECEIPT_BYTES, &self.budget, output_id)?;
        let (reply, reply_lease) = reply_storage(self.owner(), &self.budget, reply_id)?;
        encode_prefix(self, &mut out, operation, &destination, limits)?;
        out.literal(",\"build_kind\":\"incremental-refresh\",\"base_archive_path\":")?;
        out.path(&base_archive_path)?;
        out.literal(",\"base_index_path\":")?; out.path(&base_index_path)?;
        out.literal(",\"base_index_pin\":")?; out.quoted(&base.index_pin.to_hex())?;
        out.literal(",\"max_index_page_bytes\":")?; out.integer(base.max_page_bytes)?;

        let before = self.archive.load_stats();
        let mut details = RefreshReceipt::default();
        let mut stats = None;
        let built = (|| -> Result<PagedIndexArtifact, BuildFailure> {
            let (file, metadata) = input::open_regular(&base_archive_path)?;
            if metadata.len() > self.archive_limits.max_document_bytes as u64 {
                return Err(AppError::InputLimit.into());
            }
            let archive = PagedSnapshot::open(file, self.owner(), self.archive_limits,
                &self.budget, archive_id, &mut canceled)?;
            details.archive_digest = Some(archive.directory().digest());
            details.archive_validation_bytes = Some(archive.directory().validation_stats().bytes_read);
            details.archive_body_verified = archive.directory().fully_verified_on_open();
            let (file, _) = input::open_regular(&base_index_path)?;
            let mut pages = PagedPostings::open_pinned(file, base.index_pin, archive.directory(),
                INDEX_CACHE_PAGES, &self.budget, pages_id, &mut canceled)?;
            // Preserve actual page work on cancellation/corruption as well as
            // success. A verified manifest alone never authorizes partial reuse.
            let materialized = pages.materialize_segments(base.max_page_bytes,
                &self.budget, prior_id, &mut canceled);
            details.index_io = Some(pages.io_stats());
            let prior = materialized?;
            details.verified_page_bytes = Some(prior.stats().unique_grams as u64 * 8);
            drop(pages);
            drop(archive);
            let refreshed = prior.refresh(&mut self.archive, engine_limits, &self.budget,
                [index_id, member_id, capture_id, scratch_id, lookup_id], &mut canceled)?;
            details.reuse = Some(refreshed.stats());
            drop(prior);
            let forward = refreshed.into_index();
            stats = Some(forward.stats());
            let inverse = forward.invert(&self.budget, inverse_id, &mut canceled)?;
            drop(forward);
            let artifact = inverse.encode_paged(&self.budget, artifact_id, &mut canceled)?;
            drop(inverse);
            Ok(artifact)
        })();
        let after = self.archive.load_stats();
        let coverage_complete = stats.is_some_and(|s| self.archive.directory().discovery_complete()
            && s.uncovered_files == 0 && s.unavailable_files == 0);
        encode_build(&mut out, stats, built.as_ref().ok(), coverage_complete,
            after.bytes_read.saturating_sub(before.bytes_read), after.read_calls.saturating_sub(before.read_calls))?;
        encode_refresh(&mut out, details)?;
        self.publish_index_build(PreparedIndexBuild { operation, destination, receipt: out, reply, reply_lease },
            built, coverage_complete, &mut canceled)
    }
}

fn encode_refresh(out: &mut Output, details: RefreshReceipt) -> Result<(), OutputError> {
    out.literal(",\"base_archive_digest\":")?;
    match details.archive_digest { Some(digest) => out.quoted(&digest.to_hex())?, None => out.literal("null")? }
    out.literal(",\"base_archive_body_verified_on_open\":")?; out.boolean(details.archive_body_verified)?;
    out.literal(",\"base_index_all_pages_verified\":")?; out.boolean(details.verified_page_bytes.is_some())?;
    for (key, value) in [
        ("base_archive_validation_bytes", details.archive_validation_bytes),
        ("base_index_verified_page_bytes", details.verified_page_bytes),
        ("base_index_open_bytes_read", details.index_io.map(|io| io.manifest_bytes_read)),
        ("base_index_page_bytes_read", details.index_io.map(|io| io.page_bytes_read)),
        ("base_index_page_loads", details.index_io.map(|io| io.page_loads)),
        ("base_index_read_calls", details.index_io.map(|io| io.read_calls)),
        ("reused_files", details.reuse.map(|s| s.reused_files as u64)),
        ("reused_source_bytes", details.reuse.map(|s| s.reused_source_bytes)),
        ("reused_grams", details.reuse.map(|s| s.reused_grams as u64)),
        ("rebuilt_files", details.reuse.map(|s| s.rebuilt_files as u64)),
        ("attempted_files", details.reuse.map(|s| s.attempted_files as u64)),
        ("reuse_quota_refusals", details.reuse.map(|s| s.reuse_quota_refusals as u64)),
        ("new_segment_source_bytes_loaded", details.reuse.map(|s| s.loaded_source_bytes)),
    ] {
        out.literal(",")?; out.quoted(key)?; out.literal(":")?; optional(out, value)?;
    }
    Ok(())
}
