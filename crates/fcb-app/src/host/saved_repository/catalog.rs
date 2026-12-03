#![forbid(unsafe_code)]

//! Explicit separately trusted FCBC opening and create-only export. The source
//! and catalog paths are user selections; neither is discovered or repaired.
//! Member verification and catalog parsing remain in the production store.

use std::{borrow::Cow, io::{self, Read}};
use super::*;
use fcb::search::snapshot_catalog::PinnedCatalog;
pub use fcb::search::snapshot_catalog::MAX_CATALOG_BYTES;
use crate::{EXIT_CANCELED, EXIT_ERROR};
use crate::host::desk::persistence::{publish_new_bytes, CheckpointIoError, CheckpointSaveEffect};

pub const MAX_CATALOG_READ_CALLS: u64 = 131_072;
pub const MAX_CATALOG_RECEIPT_BYTES: usize = 256 * 1024;
const READ_CHUNK_BYTES: usize = 64 * 1024;

/// Catalog I/O is separate from the source archive's boundary validation. The
/// decoded directory itself retains the independently supplied trusted pin.
pub(super) struct CatalogOpen { path: PathBuf, bytes_read: u64, read_calls: u64 }
struct LoadedCatalog { bytes: Vec<u8>, read_calls: u64, _lease: ResourceLease }

pub(super) fn decode_for_open(path: PathBuf, pin: Sha256Digest, owner: ArenaOwnerId,
    limits: SnapshotLimits, budget: &ResourceBudget, allocations: [ResourceAllocationId; 2],
    canceled: &mut impl FnMut() -> bool) -> Result<(PinnedCatalog, CatalogOpen), SavedRepositoryError> {
    let loaded = load_catalog(&path, owner, budget, allocations[1], canceled)?;
    // The loaded bytes and independently allocated decoded directory overlap
    // under the same budget. The temporary file/bytes retire before source open.
    let catalog = PinnedCatalog::decode_pinned(&loaded.bytes, pin, owner, limits,
        budget, allocations[0], &mut *canceled)?;
    let proof = CatalogOpen { path, bytes_read: loaded.bytes.len() as u64, read_calls: loaded.read_calls };
    Ok((catalog, proof))
}

fn load_catalog(path: &Path, owner: ArenaOwnerId, budget: &ResourceBudget,
    allocation: ResourceAllocationId, canceled: &mut impl FnMut() -> bool)
    -> Result<LoadedCatalog, SavedRepositoryError> {
    check(canceled)?;
    let (mut file, metadata) = input::open_regular(path)?;
    let length = usize::try_from(metadata.len()).map_err(|_| CatalogError::Limits)?;
    if length > MAX_CATALOG_BYTES { return Err(CatalogError::Limits.into()); }
    let lease = budget.try_reserve_managed(owner, allocation,
        ByteLength::new((length + size_of::<LoadedCatalog>()) as u64)).map_err(|_| CatalogError::ResourceDenied)?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(length).map_err(|_| CatalogError::ResourceDenied)?;
    if bytes.capacity() > length { return Err(CatalogError::ResourceDenied.into()); }
    bytes.resize(length, 0);
    let mut offset = 0;
    for calls in 1..=MAX_CATALOG_READ_CALLS {
        check(canceled)?;
        let end = length.min(offset + READ_CHUNK_BYTES);
        let mut extra = [0u8; 1];
        let target = if offset == length { &mut extra[..] } else { &mut bytes[offset..end] };
        match file.read(target) {
            Ok(0) if offset == length => return Ok(LoadedCatalog { bytes, read_calls: calls, _lease: lease }),
            Ok(n) if offset < length && n > 0 && n <= end - offset => offset += n,
            Ok(_) => return Err(AppError::SourceChanged.into()),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {},
            Err(_) => return Err(AppError::Io.into()),
        }
    }
    Err(AppError::IoCallLimit.into())
}

impl SavedRepositorySession {
    /// Open explicitly selected source through a separately trusted full FCBC
    /// artifact pin. Catalog authentication/decoding completes BEFORE archive
    /// access. This route reads only FCBS boundaries, not its body checksum;
    /// unread backing integrity stays unknown. Every selected member is still
    /// digest-verified by the ordinary source/search/reader engines.
    pub fn open_with_catalog(owner: ArenaOwnerId, path: &Path, catalog_path: &Path,
        trusted_pin: Sha256Digest, limits: SnapshotLimits, canceled: impl FnMut() -> bool)
        -> Result<Self, SavedRepositoryError> {
        Self::open_source(owner, path, limits, Some((catalog_path, trusted_pin)), canceled)
    }

    pub const fn last_catalog_write_attempt(&self) -> u64 { self.last_catalog_write_attempt }
    pub fn last_catalog_write_operation(&self) -> Option<u64> { self.catalog_write.as_ref().map(|r| r.operation) }

    /// Export metadata from the already-held, fully validated archive directory.
    /// No pathname or source payload is reread. The pin describes that original
    /// verified observation, not a fresh audit of externally mutable backing.
    /// Catalog-opened sessions refuse to mint a full-validation receipt.
    ///
    /// Publication creates one new file without attaching/replacing any state.
    /// Every admitted terminal outcome has an independent operation receipt;
    /// recover that receipt after a lost reply, never replay the write.
    pub fn write_catalog(&mut self, operation: u64, destination: &Path,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, SavedRepositoryError> {
        if operation == 0 || operation <= self.last_catalog_write_attempt {
            return Err(SavedRepositoryError::StaleCatalogWrite);
        }
        self.last_catalog_write_attempt = operation;
        check(&mut canceled)?;
        if destination.as_os_str().is_empty() || destination.as_os_str().len() > 16_384 {
            return Err(SavedRepositoryError::InvalidLimits);
        }
        if !input::NATIVE_FILE_SUPPORTED { return Err(AppError::UnsupportedPlatform.into()); }
        let [path_id] = self.allocations()?;
        let _path = self.budget.try_reserve_managed(self.owner(), path_id,
            ByteLength::new((4 * 16_384 + size_of::<PathBuf>()) as u64)).map_err(|_| AppError::Admission)?;
        let destination = input::absolute(destination)?;
        let [output_id, reply_id, artifact_id] = self.allocations()?;
        // Receipt plus physical reply capacity are admitted while the old
        // receipt and accepted query/index remain retained. No allocation or
        // cancellation check may hide an effect after the writer returns.
        let mut out = Output::new(self.owner(), MAX_CATALOG_RECEIPT_BYTES, &self.budget, output_id)?;
        let (reply, reply_lease) = reply_storage(self.owner(), &self.budget, reply_id)?;
        encode_write_prefix(self, &mut out, operation, &destination)?;
        let artifact = self.archive.directory().encode_catalog(&self.budget, artifact_id, &mut canceled);
        out.literal(",\"catalog_digest\":")?;
        match &artifact { Ok(a) => out.quoted(&a.digest().to_hex())?, Err(_) => out.literal("null")? }
        out.literal(",\"catalog_bytes\":")?; out.integer(artifact.as_ref().map_or(0, |a| a.bytes().len() as u64))?;
        if out.remaining_bytes() < 4096 { return Err(AppError::Admission.into()); }
        let tail_start = out.checkpoint();
        let mut retained = RetainedCatalogWrite { operation, receipt: out, tail_start, tail_complete: false,
            effect: CheckpointSaveEffect::None, bytes_written: 0, complete_artifact: artifact.is_ok(),
            partial: !self.archive.directory().discovery_complete()
                || self.archive.directory().captured_files() != self.archive.directory().len(), failure: None };
        match artifact {
            Ok(artifact) => retained.failure = publish_new_bytes(&destination, artifact.bytes(), &mut retained.effect,
                &mut retained.bytes_written, &mut canceled).err().map(WriteFailure::Write),
            Err(error) => retained.failure = Some(WriteFailure::Catalog(error)),
        }
        self.catalog_write = Some(retained);
        self.catalog_response(reply, reply_lease)
    }

    /// Return only the immutable retained outcome, without opening source,
    /// inspecting the destination, producing another artifact or writing again.
    pub fn catalog_receipt(&mut self, operation: u64, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, SavedRepositoryError> {
        check(&mut canceled)?;
        let retained = self.catalog_write.as_ref().ok_or(SavedRepositoryError::MissingCatalogWrite)?;
        if operation != retained.operation { return Err(SavedRepositoryError::StaleCatalogWrite); }
        let [reply_id] = self.allocations()?;
        let (reply, reply_lease) = reply_storage(self.owner(), &self.budget, reply_id)?;
        check(&mut canceled)?;
        self.catalog_response(reply, reply_lease)
    }

    fn catalog_response(&mut self, mut text: String, lease: ResourceLease) -> Result<HostResponse, SavedRepositoryError> {
        let retained = self.catalog_write.as_mut().ok_or(SavedRepositoryError::MissingCatalogWrite)?;
        retained.encode_tail()?;
        let bytes = retained.receipt.as_bytes();
        if bytes.len() > text.capacity() { return Err(AppError::Admission.into()); }
        text.push_str(std::str::from_utf8(bytes).map_err(|_| AppError::InvalidRange)?);
        Ok(HostResponse { text, exit_code: retained.exit_code(), _lease: lease })
    }
}

#[derive(Clone, Copy)]
enum WriteFailure { Catalog(CatalogError), Write(CheckpointIoError) }
impl WriteFailure {
    fn is_canceled(self) -> bool {
        match self {
            Self::Catalog(CatalogError::Canceled | CatalogError::Archive(PagedSnapshotError::Canceled)) => true,
            Self::Write(error) => error.is_canceled(), _ => false,
        }
    }
    fn code(self) -> Cow<'static, str> {
        match self {
            // Catalog failures precede every possible filesystem effect.
            Self::Catalog(error) => Cow::Owned(error.to_string()),
            Self::Write(error) => Cow::Borrowed(match error {
                CheckpointIoError::DestinationExists => "SAVED_CATALOG_DESTINATION_EXISTS",
                CheckpointIoError::InvalidPath => "SAVED_CATALOG_DESTINATION_PATH",
                CheckpointIoError::IoCallLimit => "SAVED_CATALOG_WRITE_CALL_LIMIT",
                CheckpointIoError::Canceled => "SAVED_CATALOG_WRITE_CANCELED",
                _ => "SAVED_CATALOG_WRITE_IO",
            }),
        }
    }
}

pub(super) struct RetainedCatalogWrite {
    operation: u64, receipt: Output, tail_start: usize, tail_complete: bool,
    effect: CheckpointSaveEffect, bytes_written: u64, complete_artifact: bool,
    partial: bool, failure: Option<WriteFailure>,
}
impl RetainedCatalogWrite {
    fn exit_code(&self) -> u8 {
        match self.failure {
            Some(error) if error.is_canceled() => EXIT_CANCELED, Some(_) => EXIT_ERROR,
            None if self.partial => EXIT_PARTIAL, None => EXIT_OK,
        }
    }
    fn encode_tail(&mut self) -> Result<(), SavedRepositoryError> {
        if self.tail_complete { return Ok(()); }
        self.receipt.restore(self.tail_start)?;
        self.receipt.literal(",\"status\":")?; self.receipt.quoted(if self.failure.is_some() { "error" } else { "ok" })?;
        self.receipt.literal(",\"effect\":")?; self.receipt.quoted(self.effect.code())?;
        self.receipt.literal(",\"bytes_written\":")?; self.receipt.integer(self.bytes_written)?;
        self.receipt.literal(",\"open_eligible\":")?;
        self.receipt.boolean(self.complete_artifact && matches!(self.effect,
            CheckpointSaveEffect::Written | CheckpointSaveEffect::FileSynced | CheckpointSaveEffect::DirectorySynced))?;
        self.receipt.literal(",\"error\":")?;
        match self.failure {
            Some(error) => {
                self.receipt.literal("{\"code\":")?; self.receipt.quoted(&error.code())?;
                self.receipt.literal(",\"next_action\":\"Inspect the retained effect and any created destination before an explicit new operation; never replay a lost catalog reply.\"}")?;
            }
            None => self.receipt.literal("null")?,
        }
        self.receipt.literal("}\n")?; self.tail_complete = true;
        Ok(())
    }
}

fn reply_storage(owner: ArenaOwnerId, budget: &ResourceBudget, id: ResourceAllocationId)
    -> Result<(String, ResourceLease), SavedRepositoryError> {
    let lease = budget.try_reserve_managed(owner, id,
        ByteLength::new((MAX_CATALOG_RECEIPT_BYTES * 3 + 4096) as u64)).map_err(|_| AppError::Admission)?;
    let mut text = String::new(); text.try_reserve_exact(MAX_CATALOG_RECEIPT_BYTES).map_err(|_| AppError::Admission)?;
    if text.capacity() > MAX_CATALOG_RECEIPT_BYTES { return Err(AppError::Admission.into()); }
    Ok((text, lease))
}

fn encode_open_proof(session: &SavedRepositorySession, out: &mut Output) -> Result<(), OutputError> {
    let verified = session.archive.directory().fully_verified_on_open();
    out.literal(",\"archive_open_validation\":")?;
    out.quoted(if verified { "full-archive" } else { "trusted-catalog-and-boundaries" })?;
    out.literal(",\"archive_body_verified_on_open\":")?; out.boolean(verified)?;
    out.literal(",\"member_verification\":\"digest-before-publication\"")
}

pub(super) fn encode_open_info(session: &SavedRepositorySession, out: &mut Output) -> Result<(), OutputError> {
    encode_open_proof(session, out)?;
    out.literal(",\"catalog_digest\":")?;
    match session.archive.directory().catalog_pin() { Some(pin) => out.quoted(&pin.to_hex())?, None => out.literal("null")? }
    out.literal(",\"catalog_path\":")?;
    match &session.catalog_open { Some(proof) => out.path(&proof.path)?, None => out.literal("null")? }
    out.literal(",\"catalog_bytes_read\":")?; out.integer(session.catalog_open.as_ref().map_or(0, |proof| proof.bytes_read))?;
    out.literal(",\"catalog_read_calls\":")?; out.integer(session.catalog_open.as_ref().map_or(0, |proof| proof.read_calls))?;
    out.literal(",\"can_write_catalog\":")?; out.boolean(session.archive.directory().fully_verified_on_open())
}

fn encode_write_prefix(session: &SavedRepositorySession, out: &mut Output, operation: u64,
    destination: &Path) -> Result<(), OutputError> {
    out.literal("{\"schema\":\"fcb.saved-repository/1\",\"command\":\"catalog-write\",\"owner\":")?;
    out.integer(session.owner().get())?;
    out.literal(",\"archive_digest\":")?; out.quoted(&session.archive_digest().to_hex())?;
    out.literal(",\"members_total\":")?; out.integer(session.archive.directory().len() as u64)?;
    out.literal(",\"captured_members\":")?; out.integer(session.archive.directory().captured_files() as u64)?;
    out.literal(",\"discovery_complete\":")?; out.boolean(session.archive.directory().discovery_complete())?;
    out.literal(",\"live_root_authority\":false,\"native_presented\":false,\"operation\":")?; out.integer(operation)?;
    out.literal(",\"last_catalog_write_attempt\":")?; out.integer(operation)?;
    out.literal(",\"destination\":")?; out.path(destination)?;
    out.literal(",\"catalog_kind\":\"saved-source-catalog-v1\",\"catalog_pin_scope\":\"full-artifact-sha256\",\"max_catalog_bytes\":")?;
    out.integer(MAX_CATALOG_BYTES as u64)?;
    encode_open_proof(session, out)?;
    out.literal(",\"archive_validation_bytes\":")?; out.integer(session.archive.directory().validation_stats().bytes_read)?;
    out.literal(",\"archive_path_reopened\":false,\"member_bytes_read\":\"0\",\"member_read_calls\":\"0\",\"accepted_index_unchanged\":true,\"accepted_query_unchanged\":true,\"source_payload_in_catalog\":false,\"source_derived_sensitive\":true,\"encrypted\":false,\"overwritten\":false,\"power_loss_qualified\":false")
}
