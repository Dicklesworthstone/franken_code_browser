#![forbid(unsafe_code)]

//! Explicit streamed export of a NEW observation from the already opened file.
//! Older windows, selections and search witnesses never authorize these bytes.
//! One fixed buffer, the terminal response and all source/write accounting are
//! admitted before destination creation. Entered writers retain their terminal
//! effect even when cancellation, source mutation or synchronization fails.

use std::{fs::{File, Metadata}, io::{self, Write}, mem::size_of, path::Path,
    time::SystemTime};
use super::{AppError, ByteLength, ByteRange, HostResponse, ObservedReaderError,
    ObservedReaderSession, Output, Sha256, range, validate_file_path};
use crate::{EXIT_CANCELED, EXIT_ERROR, EXIT_OK};
use crate::host::desk::persistence::{CheckpointIoError, CheckpointSaveEffect, publish_new_stream};

pub const MAX_OBSERVED_READER_EXPORT_BYTES: u64 = 4 * 1024 * 1024 * 1024;
pub const MAX_OBSERVED_READER_EXPORT_CHUNK_BYTES: usize = 64 * 1024;
pub const MAX_OBSERVED_READER_EXPORT_READ_CALLS: u64 = 1_048_576;
pub const MAX_OBSERVED_READER_EXPORT_WRITE_CALLS: u64 = 1_048_576;
const MAX_RECEIPT_BYTES: usize = 256 * 1024;
const RECEIPT_TAIL_BYTES: usize = 4096;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ExportError {
    DestinationExists, DestinationPath, ReadCallLimit, WriteCallLimit, SourceIo,
    ShortRead, SourceChanged, MetadataUnavailable, Canceled, Io,
}
impl ExportError {
    const fn code(self) -> &'static str {
        match self {
            Self::DestinationExists => "OBSERVED_READER_EXPORT_DESTINATION_EXISTS",
            Self::DestinationPath => "OBSERVED_READER_EXPORT_DESTINATION_PATH",
            Self::ReadCallLimit => "OBSERVED_READER_EXPORT_READ_CALL_LIMIT",
            Self::WriteCallLimit => "OBSERVED_READER_EXPORT_WRITE_CALL_LIMIT",
            Self::SourceIo => "OBSERVED_READER_EXPORT_SOURCE_IO",
            Self::ShortRead => "OBSERVED_READER_EXPORT_SHORT_READ",
            Self::SourceChanged => "OBSERVED_READER_EXPORT_SOURCE_CHANGED",
            Self::MetadataUnavailable => "OBSERVED_READER_EXPORT_METADATA_UNAVAILABLE",
            Self::Canceled => "OBSERVED_READER_EXPORT_CANCELED",
            Self::Io => "OBSERVED_READER_EXPORT_IO",
        }
    }
}
impl From<CheckpointIoError> for ExportError {
    fn from(error: CheckpointIoError) -> Self {
        match error {
            CheckpointIoError::DestinationExists => Self::DestinationExists,
            CheckpointIoError::InvalidPath => Self::DestinationPath,
            CheckpointIoError::IoCallLimit => Self::WriteCallLimit,
            CheckpointIoError::Canceled => Self::Canceled,
            _ => Self::Io,
        }
    }
}

#[derive(Clone, Copy)]
struct Stamp { length: u64, modified: Option<SystemTime> }
impl Stamp {
    fn from_metadata(metadata: &Metadata) -> Option<Self> {
        metadata.is_file().then(|| Self { length: metadata.len(), modified: metadata.modified().ok() })
    }
    fn consistency(self, after: Option<Self>, short: bool) -> &'static str {
        if short { return "short-read"; }
        let Some(after) = after else { return "metadata-unavailable"; };
        if self.length != after.length
            || matches!((self.modified, after.modified), (Some(a), Some(b)) if a != b) {
            "changed-during-read"
        } else if self.modified.is_none() || after.modified.is_none() {
            "metadata-unavailable"
        } else { "unchanged-metadata-not-atomic" }
    }
}

#[derive(Clone, Copy)]
struct IoLimits { reads: u64, writes: u64 }
impl Default for IoLimits {
    fn default() -> Self {
        Self { reads: MAX_OBSERVED_READER_EXPORT_READ_CALLS,
            writes: MAX_OBSERVED_READER_EXPORT_WRITE_CALLS }
    }
}
struct StreamStats {
    source_bytes_read: u64, read_calls: u64, bytes_written: u64, write_calls: u64,
    short_read: bool, hash: Sha256,
}
impl StreamStats {
    fn new() -> Self {
        Self { source_bytes_read: 0, read_calls: 0, bytes_written: 0, write_calls: 0,
            short_read: false, hash: Sha256::new() }
    }
}

impl ObservedReaderSession {
    /// Read a fresh original-byte range and stream it to an explicitly chosen
    /// NEW absolute destination. This operation does not export an older saved
    /// observation: mutation can change any byte not yet read. The digest names
    /// only the sequence actually written, never an atomic source snapshot.
    ///
    /// The range is cheap and may cross arbitrarily many reader pages, including
    /// offsets above 4 GiB; its length is independently bounded to 4 GiB. Empty
    /// ranges produce an empty file. Invalid ranges, paths and failed admission
    /// return before creation. After admission every terminal outcome has an
    /// fcb.observed-reader-export/1 receipt, including cancellation and partial
    /// writes. The caller MUST deliver it without a later cancellation filter.
    ///
    /// Source and destination grants remain owned by the host until this worker
    /// call returns. A blocked filesystem syscall is not forcibly interruptible.
    /// Missing transport delivery is uncertain; never automatically retry or
    /// delete a destination. Matching metadata does not prove atomicity, and
    /// sync requests do not constitute power-loss qualification.
    pub fn export_range(&mut self, start: u64, end: u64, destination: &Path,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, ObservedReaderError> {
        let selected = range(start, end)?;
        if selected.len().get() > MAX_OBSERVED_READER_EXPORT_BYTES {
            return Err(ObservedReaderError::InvalidLimits);
        }
        validate_file_path(destination)?;
        let before = self.search_file.metadata().ok().as_ref().and_then(Stamp::from_metadata)
            .ok_or(AppError::Io)?;
        if end > before.length { return Err(ObservedReaderError::InvalidRange); }
        self.source_bytes_read.checked_add(selected.len().get()).ok_or(ObservedReaderError::IdentityExhausted)?;
        self.read_calls.checked_add(MAX_OBSERVED_READER_EXPORT_READ_CALLS)
            .ok_or(ObservedReaderError::IdentityExhausted)?;
        let observation = self.next_revision()?;
        let [output_id, reply_id, buffer_id] = self.allocations()?;
        let mut out = Output::new(self.owner(), MAX_RECEIPT_BYTES, &self.budget, output_id)?;
        let reply_lease = self.budget.try_reserve_managed(self.owner(), reply_id,
            ByteLength::new((2 * MAX_RECEIPT_BYTES + size_of::<HostResponse>() + 16) as u64))
            .map_err(|_| AppError::Admission)?;
        let _buffer_lease = self.budget.try_reserve_managed(self.owner(), buffer_id,
            ByteLength::new((MAX_OBSERVED_READER_EXPORT_CHUNK_BYTES + size_of::<StreamStats>()
                + size_of::<Vec<u8>>() + 2 * size_of::<Stamp>() + 2 * size_of::<File>()) as u64))
            .map_err(|_| AppError::Admission)?;
        let mut buffer = Vec::new();
        buffer.try_reserve_exact(MAX_OBSERVED_READER_EXPORT_CHUNK_BYTES).map_err(|_| AppError::Admission)?;
        if buffer.capacity() > MAX_OBSERVED_READER_EXPORT_CHUNK_BYTES { return Err(AppError::Admission.into()); }
        buffer.resize(MAX_OBSERVED_READER_EXPORT_CHUNK_BYTES, 0);
        let mut text = String::new(); text.try_reserve_exact(MAX_RECEIPT_BYTES).map_err(|_| AppError::Admission)?;
        if text.capacity() > MAX_RECEIPT_BYTES { return Err(AppError::Admission.into()); }

        // Path conversion, caller-controlled metadata and all fallible resource
        // admission precede the first destination effect. The reserved tail is
        // fixed-size numeric/boolean/enum data, with allocation-free digest hex.
        out.literal("{\"schema\":\"fcb.observed-reader-export/1\",\"command\":\"export-range\",\"owner\":")?;
        out.integer(self.owner().get())?;
        out.literal(",\"file_id\":")?; out.integer(self.reader.file_id().get())?;
        out.literal(",\"export_observation\":")?; out.integer(observation.get())?;
        out.literal(",\"path\":")?; out.path(&self.path)?;
        out.literal(",\"original_range\":")?; out.range(selected)?;
        out.literal(",\"export_bytes\":")?; out.integer(selected.len().get())?;
        out.literal(",\"destination\":")?; out.path(destination)?;
        out.literal(",\"observed_length\":")?; out.integer(before.length)?;
        out.literal(",\"export_domain\":\"original-bytes\",\"source_reopened\":false,\"whole_file_immutable\":false,\"overwritten\":false,\"power_loss_qualified\":false")?;
        if out.remaining_bytes() < RECEIPT_TAIL_BYTES { return Err(AppError::Admission.into()); }

        let mut stats = StreamStats::new();
        let mut effect = CheckpointSaveEffect::None;
        let file = &self.search_file;
        let mut error = if canceled() { Some(ExportError::Canceled) } else {
            publish_new_stream(destination, &mut effect, &mut canceled, |writer, stop| {
                stream_to_writer(writer, selected, &mut buffer, &mut stats, IoLimits::default(), stop,
                    &mut |bytes, offset| positioned_read(file, bytes, offset))
            }).err()
        };
        // Every successful native read and attempted read call is spent, even
        // when its buffer was never written or the terminal outcome was cancel.
        self.source_bytes_read += stats.source_bytes_read;
        self.read_calls += stats.read_calls;
        let after = self.search_file.metadata().ok().as_ref().and_then(Stamp::from_metadata);
        let consistency = before.consistency(after, stats.short_read);
        if error.is_none() {
            error = match consistency {
                "changed-during-read" => Some(ExportError::SourceChanged),
                "metadata-unavailable" => Some(ExportError::MetadataUnavailable),
                "short-read" => Some(ExportError::ShortRead),
                _ => None,
            };
        }
        let complete = matches!(effect, CheckpointSaveEffect::Written
            | CheckpointSaveEffect::FileSynced | CheckpointSaveEffect::DirectorySynced);
        let digest = if effect == CheckpointSaveEffect::None { None } else { Some(stats.hash.finalize()) };
        let exit_code = match error {
            None => EXIT_OK, Some(ExportError::Canceled) => EXIT_CANCELED, Some(_) => EXIT_ERROR,
        };
        out.literal(",\"final_observed_length\":")?;
        if let Some(after) = after { out.integer(after.length)?; } else { out.literal("null")?; }
        out.literal(",\"consistency\":")?; out.quoted(consistency)?;
        out.literal(",\"source_bytes_read\":")?; out.integer(stats.source_bytes_read)?;
        out.literal(",\"read_calls\":")?; out.integer(stats.read_calls)?;
        out.literal(",\"write_calls\":")?; out.integer(stats.write_calls)?;
        out.literal(",\"bytes_written\":")?; out.integer(stats.bytes_written)?;
        out.literal(",\"written_sha256\":")?;
        if let Some(digest) = digest { out.hex(digest.as_bytes())?; } else { out.literal("null")?; }
        out.literal(",\"effect\":")?; out.quoted(effect.code())?;
        out.literal(",\"complete\":")?; out.boolean(complete)?;
        out.literal(",\"status\":")?; out.quoted(if error.is_none() { "ok" } else { "error" })?;
        out.literal(",\"error\":")?;
        if let Some(error) = error {
            out.literal("{\"code\":")?; out.quoted(error.code())?;
            out.literal(",\"next_action\":\"Inspect the selected destination and its actual written prefix before choosing a new filename; never automatically retry a missing receipt.\"}")?;
        } else { out.literal("null")?; }
        out.literal("}\n")?;
        text.push_str(std::str::from_utf8(out.as_bytes()).map_err(|_| AppError::InvalidRange)?);
        Ok(HostResponse { text, exit_code, _lease: reply_lease })
    }
}

fn stream_to_writer<W, C, R>(writer: &mut W, selected: ByteRange, buffer: &mut [u8],
    stats: &mut StreamStats, limits: IoLimits, canceled: &mut C, read: &mut R) -> Result<(), ExportError>
where W: Write, C: FnMut() -> bool, R: FnMut(&mut [u8], u64) -> io::Result<usize> {
    while stats.bytes_written < selected.len().get() {
        if canceled() { return Err(ExportError::Canceled); }
        if stats.read_calls == limits.reads { return Err(ExportError::ReadCallLimit); }
        let count = (selected.len().get() - stats.source_bytes_read).min(buffer.len() as u64) as usize;
        let offset = selected.start().get() + stats.source_bytes_read; // Validated range, bounded prefix.
        stats.read_calls += 1;
        let read = match read(&mut buffer[..count], offset) {
            Ok(0) => { stats.short_read = true; return Err(ExportError::ShortRead); }
            Ok(read) if read <= count => { stats.source_bytes_read += read as u64; read }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            _ => return Err(ExportError::SourceIo),
        };
        let mut at = 0;
        while at < read {
            if canceled() { return Err(ExportError::Canceled); }
            if stats.write_calls == limits.writes { return Err(ExportError::WriteCallLimit); }
            stats.write_calls += 1;
            match writer.write(&buffer[at..read]) {
                Ok(written) if written > 0 && written <= read - at => {
                    stats.hash.update(&buffer[at..at + written]);
                    stats.bytes_written += written as u64; at += written;
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                _ => return Err(ExportError::Io),
            }
        }
    }
    Ok(())
}

fn positioned_read(file: &File, bytes: &mut [u8], offset: u64) -> io::Result<usize> {
    #[cfg(unix)] { use std::os::unix::fs::FileExt; file.read_at(bytes, offset) }
    #[cfg(not(unix))] { let _ = (file, bytes, offset); Err(io::Error::from(io::ErrorKind::Unsupported)) }
}

#[cfg(test)]
mod tests;
