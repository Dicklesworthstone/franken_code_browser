use super::*;
use std::{cell::Cell, collections::VecDeque, time::{Duration, UNIX_EPOCH}};

enum WriteStep { Bytes(usize), Interrupted, Failed, Zero }
struct Writer { steps: VecDeque<WriteStep>, accepted: Vec<u8> }
impl Writer {
    fn new(steps: impl IntoIterator<Item = WriteStep>) -> Self {
        Self { steps: steps.into_iter().collect(), accepted: Vec::new() }
    }
}
impl Write for Writer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self.steps.pop_front().unwrap_or(WriteStep::Bytes(bytes.len())) {
            WriteStep::Bytes(limit) => {
                let count = bytes.len().min(limit);
                self.accepted.extend_from_slice(&bytes[..count]); Ok(count)
            }
            WriteStep::Interrupted => Err(io::Error::from(io::ErrorKind::Interrupted)),
            WriteStep::Failed => Err(io::Error::from(io::ErrorKind::Other)),
            WriteStep::Zero => Ok(0),
        }
    }
    fn flush(&mut self) -> io::Result<()> { Ok(()) }
}

#[test]
fn short_writes_hash_only_the_successful_prefix_before_failure() {
    let source = b"abcdefgh";
    let mut buffer = [0; 4]; let mut stats = StreamStats::new();
    let mut writer = Writer::new([WriteStep::Bytes(1), WriteStep::Interrupted,
        WriteStep::Bytes(2), WriteStep::Failed]);
    let base = (1u64 << 53) + 17;
    let result = stream_to_writer(&mut writer, range(base, base + 8).unwrap(), &mut buffer,
        &mut stats, IoLimits::default(), &mut || false, &mut |output, offset| {
            let at = (offset - base) as usize;
            output.copy_from_slice(&source[at..at + output.len()]); Ok(output.len())
        });
    assert_eq!(result, Err(ExportError::Io));
    assert_eq!(stats.source_bytes_read, 4); assert_eq!(stats.read_calls, 1);
    assert_eq!(stats.bytes_written, 3); assert_eq!(stats.write_calls, 4);
    assert_eq!(writer.accepted, b"abc");
    assert_eq!(stats.hash.finalize(), Sha256::digest(b"abc"));
    assert_ne!(Sha256::digest(&writer.accepted), Sha256::digest(&source[..4]),
        "hashing the read buffer would falsely attest an unwritten byte");
}

#[test]
fn cancellation_after_a_read_accounts_for_unwritten_source_bytes() {
    let stopped = Cell::new(false);
    let mut buffer = [0; 4]; let mut stats = StreamStats::new();
    let mut writer = Writer::new([]);
    let result = stream_to_writer(&mut writer, range(91, 95).unwrap(), &mut buffer,
        &mut stats, IoLimits::default(), &mut || stopped.get(), &mut |bytes, offset| {
            assert_eq!(offset, 91); bytes.copy_from_slice(b"data"); stopped.set(true); Ok(4)
        });
    assert_eq!(result, Err(ExportError::Canceled));
    assert_eq!(stats.source_bytes_read, 4); assert_eq!(stats.read_calls, 1);
    assert_eq!(stats.bytes_written, 0); assert_eq!(stats.write_calls, 0);
    assert!(writer.accepted.is_empty()); assert_eq!(stats.hash.finalize(), Sha256::digest(b""));
}

#[test]
fn interrupted_reads_and_writes_consume_independent_global_call_limits() {
    let mut buffer = [0; 4]; let mut stats = StreamStats::new();
    let mut writer = Writer::new([]);
    let result = stream_to_writer(&mut writer, range(0, 4).unwrap(), &mut buffer, &mut stats,
        IoLimits { reads: 3, writes: 2 }, &mut || false,
        &mut |_, _| Err(io::Error::from(io::ErrorKind::Interrupted)));
    assert_eq!(result, Err(ExportError::ReadCallLimit));
    assert_eq!(stats.read_calls, 3); assert_eq!(stats.write_calls, 0);
    assert_eq!(stats.source_bytes_read, 0);

    let mut stats = StreamStats::new();
    let mut writer = Writer::new([WriteStep::Interrupted, WriteStep::Interrupted, WriteStep::Interrupted]);
    let result = stream_to_writer(&mut writer, range(0, 4).unwrap(), &mut buffer, &mut stats,
        IoLimits { reads: 3, writes: 2 }, &mut || false, &mut |bytes, _| {
            bytes.copy_from_slice(b"data"); Ok(4)
        });
    assert_eq!(result, Err(ExportError::WriteCallLimit));
    assert_eq!(stats.read_calls, 1); assert_eq!(stats.write_calls, 2);
    assert_eq!(stats.source_bytes_read, 4); assert_eq!(stats.bytes_written, 0);
}

#[test]
fn short_reads_and_partial_writes_keep_exact_contiguous_offsets_across_chunks() {
    let source = b"\xef\xbb\xbf\0\xff\r\nabcdefgh";
    let mut buffer = [0; 5]; let mut stats = StreamStats::new();
    let mut writer = Writer::new((0..source.len()).map(|_| WriteStep::Bytes(1)));
    let base = (1u64 << 32) + 3;
    let mut offsets = Vec::new();
    stream_to_writer(&mut writer, range(base, base + source.len() as u64).unwrap(),
        &mut buffer, &mut stats, IoLimits::default(), &mut || false, &mut |bytes, offset| {
            offsets.push(offset);
            let count = bytes.len().min(2); let at = (offset - base) as usize;
            bytes[..count].copy_from_slice(&source[at..at + count]); Ok(count)
        }).unwrap();
    assert_eq!(writer.accepted, source);
    assert_eq!(stats.bytes_written, source.len() as u64);
    assert_eq!(stats.source_bytes_read, source.len() as u64);
    assert_eq!(stats.hash.finalize(), Sha256::digest(source));
    assert_eq!(offsets, (0..source.len()).step_by(2).map(|at| base + at as u64).collect::<Vec<_>>());
}

#[test]
fn early_eof_and_zero_writes_never_invent_success_or_hash_unwritten_data() {
    let mut buffer = [0; 4]; let mut stats = StreamStats::new();
    let mut writer = Writer::new([]);
    let result = stream_to_writer(&mut writer, range(0, 9).unwrap(), &mut buffer,
        &mut stats, IoLimits::default(), &mut || false, &mut |bytes, offset| {
            if offset >= 4 { return Ok(0); }
            bytes.copy_from_slice(b"live"); Ok(4)
        });
    assert_eq!(result, Err(ExportError::ShortRead)); assert!(stats.short_read);
    assert_eq!(stats.read_calls, 2); assert_eq!(stats.source_bytes_read, 4);
    assert_eq!(stats.bytes_written, 4); assert_eq!(stats.hash.finalize(), Sha256::digest(b"live"));

    let mut stats = StreamStats::new(); let mut writer = Writer::new([WriteStep::Zero]);
    let result = stream_to_writer(&mut writer, range(0, 4).unwrap(), &mut buffer,
        &mut stats, IoLimits::default(), &mut || false, &mut |bytes, _| { bytes.fill(7); Ok(4) });
    assert_eq!(result, Err(ExportError::Io)); assert_eq!(stats.source_bytes_read, 4);
    assert_eq!(stats.bytes_written, 0); assert_eq!(stats.hash.finalize(), Sha256::digest(b""));
}

#[test]
fn metadata_evidence_never_upgrades_unknown_or_changed_source_to_atomicity() {
    let before = Stamp { length: 10, modified: Some(UNIX_EPOCH) };
    assert_eq!(before.consistency(Some(before), false), "unchanged-metadata-not-atomic");
    assert_eq!(before.consistency(Some(Stamp { length: 11, ..before }), false), "changed-during-read");
    assert_eq!(before.consistency(Some(Stamp { modified: Some(UNIX_EPOCH + Duration::from_secs(1)), ..before }), false),
        "changed-during-read");
    assert_eq!(before.consistency(None, false), "metadata-unavailable");
    assert_eq!(before.consistency(Some(Stamp { modified: None, ..before }), false), "metadata-unavailable");
    assert_eq!(before.consistency(Some(Stamp { length: 1, ..before }), true), "short-read");
}

#[test]
#[cfg(unix)]
fn resource_and_identity_exhaustion_refuse_before_creating_a_destination() {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let owner = fcb::ArenaOwnerId::new(98_117).unwrap();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("fcb-observed-export-admission-{}-{now}-{}",
        std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir(&root).unwrap();
    let source = root.join("source"); let destination = root.join("must-not-exist");
    std::fs::write(&source, b"bytes").unwrap();
    let mut reader = ObservedReaderSession::open_file(owner, &source, || false).unwrap();
    // Force receipt admission to fail independently of the source buffer.
    reader.budget = fcb::search::ResourceBudget::new(owner, ByteLength::new(1024)).unwrap();
    assert!(reader.export_range(0, 5, &destination, || false).is_err());
    assert!(!destination.exists()); assert_eq!(reader.source_bytes_read, 0);
    assert_eq!(reader.read_calls, 0);
    reader.budget = fcb::search::ResourceBudget::new(owner, ByteLength::new(64 * 1024 * 1024)).unwrap();
    reader.next_allocation = u64::MAX;
    assert_eq!(reader.export_range(0, 5, &destination, || false).err(), Some(ObservedReaderError::IdentityExhausted));
    assert!(!destination.exists()); assert_eq!(reader.source_bytes_read, 0);
    reader.next_allocation = 50;
    reader.source_bytes_read = u64::MAX;
    assert_eq!(reader.export_range(0, 5, &destination, || false).err(), Some(ObservedReaderError::IdentityExhausted));
    assert!(!destination.exists()); assert_eq!(reader.read_calls, 0);
}
