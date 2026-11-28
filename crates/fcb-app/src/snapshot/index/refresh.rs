#![forbid(unsafe_code)]

//! Composition only: pinned prior segments + target snapshot -> new artifact.
//! The existing exact search engine, catalog opener and no-overwrite writer own
//! their respective contracts. No live roots, config discovery, or implicit pins.

use super::*;
use fcb::search::snapshot_index::{IndexArtifact, SnapshotPostings};
use fcb::search::snapshot_index::paged::{PagedIndexArtifact, PagedPostings, PostingPageIo};

enum RefreshArtifact { Resident(IndexArtifact), Paged(PagedIndexArtifact) }
impl RefreshArtifact {
    fn bytes(&self) -> &[u8] {
        match self { Self::Resident(value) => value.bytes(), Self::Paged(value) => value.bytes() }
    }
    fn digest(&self) -> Sha256Digest {
        match self { Self::Resident(value) => value.digest(), Self::Paged(value) => value.digest() }
    }
}

struct BaseIndexReceipt {
    bytes: u64,
    layout: &'static str,
    page_io: Option<PostingPageIo>,
    verified_page_bytes: u64,
}

fn load_prior(options: &Options, directory: &SnapshotDirectory, pin: Sha256Digest,
    budget: &ResourceBudget, canceled: &mut impl FnMut() -> bool)
    -> Result<(SnapshotIndex, BaseIndexReceipt), Failure> {
    let path = options.index.as_deref().ok_or_else(|| Failure::new("SAVED_INDEX_REQUIRED"))?;
    if options.base_paged {
        let path = input::absolute(path)?;
        let (file, _) = input::open_regular(&path)?;
        let mut prior = PagedPostings::open_pinned(file, pin, directory, 4,
            budget, allocation(152), &mut *canceled)?;
        // The manifest alone cannot certify complete reusable per-file gram
        // sets. Materialization verifies every posting page and row count under
        // the declared work allowance before publishing any reusable segment.
        let index = prior.materialize_segments(options.max_index_page_bytes,
            budget, allocation(175), &mut *canceled)?;
        let receipt = BaseIndexReceipt { bytes: prior.file_bytes(), layout: "demand-paged-postings-v1",
            page_io: Some(prior.io_stats()), verified_page_bytes: index.stats().unique_grams as u64 * 8 };
        Ok((index, receipt)) // The old page cache and file retire before refresh.
    } else {
        let loaded = load_index(path, budget, &mut *canceled)?;
        let layout = if SnapshotPostings::is_encoded(&loaded.bytes) { "global-postings-v1" }
            else { "per-member-grams-v1" };
        let index = SnapshotIndex::decode_pinned(&loaded.bytes, pin, directory,
            budget, allocation(152), &mut *canceled)?;
        Ok((index, BaseIndexReceipt { bytes: loaded.bytes.len() as u64, layout,
            page_io: None, verified_page_bytes: 0 }))
    }
}

pub(super) fn execute(options: &Options, out: &mut Output, budget: &ResourceBudget,
    effect: &mut Effect, canceled: &mut impl FnMut() -> bool) -> Result<u8, Failure> {
    if canceled() { return Err(Failure::canceled()); }
    let base_path = options.base.as_deref().ok_or_else(|| Failure::new("SAVED_INDEX_BASE_REQUIRED"))?;
    let base = catalog::open(base_path, options.base_catalog.as_deref(), options.base_catalog_pin,
        budget, [allocation(151), allocation(161)], &mut *canceled)?;
    let base_digest = base.directory().digest();
    let base_validation = base.directory().validation_stats();
    let base_fully_verified = base.directory().fully_verified_on_open();
    let old_pin = options.pin.ok_or_else(|| Failure::new("SAVED_INDEX_PIN_REQUIRED"))?;
    let (old, prior) = load_prior(options, base.directory(), old_pin, budget, canceled)?;
    drop(base); // All reusable source keys and semantics are owned by `old`.
    let target_path = options.archive.as_deref().ok_or_else(|| Failure::new("CLI_MISSING_SOURCE"))?;
    let mut target = catalog::open(target_path, options.catalog.as_deref(), options.catalog_pin,
        budget, [allocation(151), allocation(161)], &mut *canceled)?;
    let refreshed = old.refresh(&mut target, options.build, budget,
        [allocation(170), allocation(171), allocation(172), allocation(173), allocation(174)], &mut *canceled)?;
    let counters = refreshed.stats();
    drop(old); // New segments are independent; this never changes old disk files.
    let next = refreshed.into_index();
    let stats = next.stats();
    let artifact = if options.paged {
        let postings = next.invert(budget, allocation(162), &mut *canceled)?;
        drop(next);
        RefreshArtifact::Paged(postings.encode_paged(budget, allocation(156), &mut *canceled)?)
    } else {
        RefreshArtifact::Resident(inverted::encode(&next, options.inverted, budget, canceled)?)
    };
    let destination = input::absolute(options.output.as_deref().ok_or_else(|| Failure::new("SNAPSHOT_OUTPUT_REQUIRED"))?)?;
    write_new(&destination, artifact.bytes(), effect, canceled)?;
    // Once written, use the parent command's effect-aware receipt delivery.
    if options.json {
        begin(out, "snapshot-index-refresh")?;
        summary(out, target.directory(), stats, artifact.digest())?;
        if let RefreshArtifact::Paged(value) = &artifact {
            paging::fields(out)?;
            out.literal(",\"index_manifest_bytes\":")?; out.integer(value.manifest_bytes() as u64)?;
        } else {
            inverted::fields(out, options.inverted)?;
            out.literal(",\"index_pin_scope\":\"full-artifact-sha256\"")?;
        }
        out.literal(",\"effect\":")?; out.quoted(effect.name())?;
        out.literal(",\"destination\":")?; out.path(&destination)?;
        out.literal(",\"index_bytes\":")?; out.integer(artifact.bytes().len() as u64)?;
        out.literal(",\"base_snapshot_digest\":")?; out.quoted(&base_digest.to_hex())?;
        out.literal(",\"base_index_digest\":")?; out.quoted(&old_pin.to_hex())?;
        out.literal(",\"base_index_bytes\":")?; out.integer(prior.bytes)?;
        out.literal(",\"base_index_layout\":")?; out.quoted(prior.layout)?;
        out.literal(",\"base_index_pin_scope\":")?;
        out.quoted(if options.base_paged { "page-manifest-envelope-sha256" } else { "full-artifact-sha256" })?;
        if let Some(io) = prior.page_io {
            out.literal(",\"base_index_all_pages_verified\":true,\"base_index_verified_page_bytes\":")?;
            out.integer(prior.verified_page_bytes)?;
            out.literal(",\"base_index_open_bytes_read\":")?; out.integer(io.manifest_bytes_read)?;
            out.literal(",\"base_index_page_bytes_read\":")?; out.integer(io.page_bytes_read)?;
            out.literal(",\"base_index_page_loads\":")?; out.integer(io.page_loads)?;
            out.literal(",\"base_index_read_calls\":")?; out.integer(io.read_calls)?;
            out.literal(",\"max_index_page_bytes\":")?; out.integer(options.max_index_page_bytes)?;
        }
        out.literal(",\"base_archive_validation_bytes\":")?; out.integer(base_validation.bytes_read)?;
        out.literal(",\"base_archive_body_verified_on_open\":")?; out.boolean(base_fully_verified)?;
        out.literal(",\"reused_files\":")?; out.integer(counters.reused_files as u64)?;
        out.literal(",\"reused_source_bytes\":")?; out.integer(counters.reused_source_bytes)?;
        out.literal(",\"reused_grams\":")?; out.integer(counters.reused_grams as u64)?;
        out.literal(",\"rebuilt_files\":")?; out.integer(counters.rebuilt_files as u64)?;
        out.literal(",\"attempted_files\":")?; out.integer(counters.attempted_files as u64)?;
        out.literal(",\"reuse_quota_refusals\":")?; out.integer(counters.reuse_quota_refusals as u64)?;
        out.literal(",\"member_payload_bytes_loaded\":")?; out.integer(target.load_stats().bytes_read)?;
        out.literal(",\"loaded_members\":")?; out.integer(target.load_stats().loaded_members)?;
        out.literal(",\"new_segment_source_bytes_loaded\":")?; out.integer(counters.loaded_source_bytes)?;
        out.literal(",\"reuse_identity\":\"source-sha256-length-and-semantics\",\"rename_inferred\":false")?;
        out.literal(",\"source_derived_sensitive\":true,\"power_loss_qualified\":false}\n")?;
    } else {
        out.literal(if options.paged { "Saved refreshed demand-paged index. Retain its new manifest pin separately:\n" }
            else if options.inverted { "Saved refreshed global posting index. Retain its new trusted digest separately:\n" }
            else { "Saved refreshed substring index. Retain its new trusted digest separately:\n" })?;
        out.literal(&artifact.digest().to_hex())?; out.literal("\nReused files: ")?;
        out.literal(&counters.reused_files.to_string())?; out.literal("; newly indexed files: ")?;
        out.literal(&counters.rebuilt_files.to_string())?; out.literal("; uncovered files: ")?;
        out.literal(&stats.uncovered_files.to_string())?; out.literal("\n")?;
        if options.base_paged {
            out.literal("Every prior posting page was verified before reuse; source members were not loaded to reconstruct segments.\n")?;
        }
        if options.paged {
            out.literal("The new pin covers the metadata envelope and page digests; it is not a full-file checksum.\n")?;
        }
        if !base_fully_verified || !target.directory().fully_verified_on_open() {
            out.literal("Pinned catalogs skipped body validation. Unread backing integrity remains unchecked; every newly loaded member was digest-verified.\n")?;
        }
        out.literal("Reuse concerns exact saved content, not rename identity or live freshness. Prior artifacts are unchanged.\n")?;
    }
    Ok(if !target.directory().discovery_complete() || stats.unavailable_files > 0 || stats.uncovered_files > 0 {
        EXIT_PARTIAL
    } else { EXIT_OK })
}
