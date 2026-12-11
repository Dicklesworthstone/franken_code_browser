#![forbid(unsafe_code)]

//! Durable passages from bounded observations. Complete-source panes and their
//! navigation remain separate. Every displayed byte comes from retained data;
//! original offsets and observation evidence survive live changes and restore.

use fcb::search::{DetectedEncoding, ExtentConsistency};
use fcb::ui::reading_panes::desk::{DeskObservation, DeskObservedPassage, DeskObservationChange,
    DeskObservedPassageKind};
use super::{DeskSession, DeskSessionError, DeskError, DeskChange, ReadingDesk, ByteRange,
    HostResponse, Output, OutputError, RawPath, check, optional};
use crate::EXIT_OK;
use crate::host::observed_reader::ObservedReaderSession;

impl DeskSession {
    /// Keep a bounded passage from a complete retained reader. The source's
    /// original owner/file/revision, path bytes and encoding remain evidence;
    /// the desk stores only the selected bytes and decoder context, never an
    /// invented complete file. Existing notes, checkpoints and exports apply.
    pub fn import_reader_passage(&mut self, expected: u64, attempt: u64,
        passage: &crate::host::reader::ReaderRetainedPassage<'_>, canceled: impl FnMut() -> bool)
        -> Result<DeskObservationChange, DeskSessionError> {
        self.import_reader_passage_kind(expected, attempt, passage, DeskObservedPassageKind::DecodedText, canceled)
    }

    /// Keep exact original bytes from a complete retained reader, including
    /// selections inside BOMs, scalars and malformed units. The source owns
    /// the immutable excerpt and its provenance; the desk neither decodes it
    /// nor retains the whole file. Notes, recovery and export preserve its kind.
    pub fn import_reader_byte_passage(&mut self, expected: u64, attempt: u64,
        passage: &crate::host::reader::ReaderRetainedPassage<'_>, canceled: impl FnMut() -> bool)
        -> Result<DeskObservationChange, DeskSessionError> {
        self.import_reader_passage_kind(expected, attempt, passage, DeskObservedPassageKind::OriginalBytes, canceled)
    }

    fn import_reader_passage_kind(&mut self, expected: u64, attempt: u64,
        passage: &crate::host::reader::ReaderRetainedPassage<'_>, kind: DeskObservedPassageKind,
        mut canceled: impl FnMut() -> bool) -> Result<DeskObservationChange, DeskSessionError> {
        self.validate_mutation(expected, attempt)?;
        check(&mut canceled)?;
        let allocation = self.next_id()?;
        let first_source_identity = self.claim_source_identity()?;
        #[cfg(unix)] {
            use std::os::unix::ffi::OsStrExt;
            let changed = match kind {
                DeskObservedPassageKind::DecodedText => self.desk.import_observation(expected, attempt, &passage.extent,
                    passage.path.as_os_str().as_bytes(), passage.encoding, passage.selection,
                    first_source_identity, allocation, canceled)?,
                DeskObservedPassageKind::OriginalBytes => self.desk.import_observation_bytes(expected, attempt, &passage.extent,
                    passage.path.as_os_str().as_bytes(), passage.encoding, passage.selection,
                    first_source_identity, allocation, canceled)?,
            };
            self.next_source = self.next_source.max(changed.next_source_identity);
            Ok(changed)
        }
        #[cfg(not(unix))] {
            let _ = (allocation, first_source_identity, passage, kind);
            Err(crate::AppError::UnsupportedPlatform.into())
        }
    }

    /// Import the exact selection admitted by a retained observed reader. The
    /// provider owns the path, encoding and immutable bytes; a display string or
    /// a pathname cannot substitute for that authority. No source I/O occurs.
    pub fn import_observation(&mut self, expected: u64, attempt: u64,
        reader: &mut ObservedReaderSession, observation: u64, selection: ByteRange,
        canceled: impl FnMut() -> bool) -> Result<DeskObservationChange, DeskSessionError> {
        self.import_observation_selection(expected, attempt, reader, observation, selection, false, canceled)
    }

    /// Keep an explicit original-byte selection from the accepted byte window.
    /// Its saved kind survives notes and checkpoint recovery; arbitrary byte
    /// endpoints never acquire a decoded-text claim. No source I/O occurs.
    pub fn import_observation_bytes(&mut self, expected: u64, attempt: u64,
        reader: &mut ObservedReaderSession, observation: u64, selection: ByteRange,
        canceled: impl FnMut() -> bool) -> Result<DeskObservationChange, DeskSessionError> {
        self.import_observation_selection(expected, attempt, reader, observation, selection, true, canceled)
    }

    fn import_observation_selection(&mut self, expected: u64, attempt: u64,
        reader: &mut ObservedReaderSession, observation: u64, selection: ByteRange, original_bytes: bool,
        mut canceled: impl FnMut() -> bool) -> Result<DeskObservationChange, DeskSessionError> {
        self.validate_mutation(expected, attempt)?;
        check(&mut canceled)?;
        let allocation = self.next_id()?;
        let first_source_identity = self.claim_source_identity()?;
        let retained = if original_bytes {
            reader.retained_byte_selection(observation, selection, &mut canceled)?
        } else {
            reader.retained_selection(observation, selection, &mut canceled)?
        };
        #[cfg(unix)] {
            use std::os::unix::ffi::OsStrExt;
            let changed = if original_bytes {
                self.desk.import_observation_bytes(expected, attempt, &retained.extent,
                    retained.path.as_os_str().as_bytes(), retained.encoding, retained.selection,
                    first_source_identity, allocation, canceled)?
            } else {
                self.desk.import_observation(expected, attempt, &retained.extent,
                    retained.path.as_os_str().as_bytes(), retained.encoding, retained.selection,
                    first_source_identity, allocation, canceled)?
            };
            self.next_source = self.next_source.max(changed.next_source_identity);
            Ok(changed)
        }
        #[cfg(not(unix))] {
            let _ = (allocation, first_source_identity, retained);
            Err(crate::AppError::UnsupportedPlatform.into())
        }
    }

    /// Keep an engine-resolved search excerpt with its real origin observation.
    /// The source owns the bytes and path provenance; neither a rendered string
    /// nor a current pathname can substitute for this retained capability.
    pub fn import_search_excerpt(&mut self, expected: u64, attempt: u64,
        excerpt: &crate::host::RetainedSearchExcerpt<'_>, canceled: impl FnMut() -> bool)
        -> Result<DeskObservationChange, DeskSessionError> {
        self.import_search_excerpt_kind(expected, attempt, excerpt, false, canceled)
    }

    /// Keep a retained original-byte context without invoking a text decoder.
    pub fn import_search_byte_excerpt(&mut self, expected: u64, attempt: u64,
        excerpt: &crate::host::RetainedSearchExcerpt<'_>, canceled: impl FnMut() -> bool)
        -> Result<DeskObservationChange, DeskSessionError> {
        self.import_search_excerpt_kind(expected, attempt, excerpt, true, canceled)
    }

    fn import_search_excerpt_kind(&mut self, expected: u64, attempt: u64,
        excerpt: &crate::host::RetainedSearchExcerpt<'_>, original_bytes: bool, mut canceled: impl FnMut() -> bool)
        -> Result<DeskObservationChange, DeskSessionError> {
        self.validate_mutation(expected, attempt)?;
        check(&mut canceled)?;
        let allocation = self.next_id()?;
        let first_source_identity = self.claim_source_identity()?;
        let changed = if original_bytes {
            self.desk.import_observation_bytes(expected, attempt, &excerpt.extent,
                excerpt.path, excerpt.encoding, excerpt.selection, first_source_identity, allocation, canceled)?
        } else {
            self.desk.import_observation(expected, attempt, &excerpt.extent,
                excerpt.path, excerpt.encoding, excerpt.selection, first_source_identity, allocation, canceled)?
        };
        self.next_source = self.next_source.max(changed.next_source_identity);
        Ok(changed)
    }

    /// Read a saved passage, including after its source reader has closed or
    /// its checkpoint has been restored. There is no live-path fallback.
    pub fn observed_passage(&mut self, expected: u64, passage: u64,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskSessionError> {
        check(&mut canceled)?;
        let text = match self.desk.observed_passage(expected, passage)?.kind() {
            DeskObservedPassageKind::DecodedText => {
                let allocation = self.next_id()?;
                Some(self.desk.read_observed_passage(expected, passage, allocation, &mut canceled)?)
            }
            DeskObservedPassageKind::OriginalBytes => None,
        };
        let mut out = self.output("observed-passage")?;
        let saved = self.desk.observed_passage(expected, passage)?;
        if text.as_ref().is_some_and(|text| text.range() != saved.selection()) {
            return Err(DeskError::InvalidLocation.into());
        }
        let observation = self.desk.observation(expected, saved.observation())?;
        out.literal(",\"capture_kind\":\"observed-extent\",\"whole_file_immutable\":false,\"source_reopened\":false,\"observation\":")?;
        encode_observation(&mut out, observation)?;
        out.literal(",\"passage\":")?; encode_passage(&mut out, saved)?;
        out.literal(",\"passage_kind\":")?; out.quoted(passage_kind(saved.kind()))?;
        out.literal(",\"text\":")?;
        if let Some(text) = &text { out.quoted(text.text())?; } else { out.literal("null")?; }
        out.literal(",\"original_hex\":")?;
        let bytes = observation.extent().range_bytes(saved.selection())
            .map_err(super::ObservedReaderError::from)?;
        out.hex(bytes)?;
        out.literal(",\"contains_replacements\":")?;
        if let Some(text) = &text { out.boolean(text.has_replacements())?; } else { out.literal("null")?; }
        out.literal(",\"text_unavailable_reason\":")?;
        if text.is_some() { out.literal("null")?; } else { out.quoted("original-bytes")?; }
        out.literal("}\n")?;
        self.finish(out, EXIT_OK, &mut canceled)
    }

    /// Confirm a previously reviewed exact observed-passage destination. The
    /// core rechecks both immutable byte ranges, text semantics and identities
    /// inside one note-only transaction; no pane navigation or path access is
    /// implied. A lost acceptance receipt is recovered by state(), not replay.
    pub fn reattach_observed_passage_range(&mut self, expected: u64, attempt: u64,
        passage: u64, sequence: u64, pane: super::DeskPaneId, file: super::FileId,
        revision: super::SourceRevision, selection: ByteRange, mut canceled: impl FnMut() -> bool)
        -> Result<DeskObservationChange, DeskSessionError> {
        self.validate_mutation(expected, attempt)?;
        check(&mut canceled)?;
        let allocations = self.ids()?;
        let first_source_identity = self.claim_source_identity()?;
        let changed = self.desk.reattach_observed_passage_range(expected, attempt, passage, sequence,
            pane, file, revision, selection, first_source_identity, allocations, canceled)?;
        self.next_source = self.next_source.max(changed.next_source_identity);
        Ok(changed)
    }

    pub fn edit_observed_passage(&mut self, expected: u64, attempt: u64, passage: u64,
        sequence: u64, label: &str, body: &str, canceled: impl FnMut() -> bool)
        -> Result<DeskChange, DeskSessionError> {
        Ok(self.desk.edit_observed_passage(expected, attempt, passage, sequence, label, body, canceled)?)
    }
    pub fn forget_observed_passage(&mut self, expected: u64, attempt: u64, passage: u64,
        sequence: u64, canceled: impl FnMut() -> bool) -> Result<DeskChange, DeskSessionError> {
        Ok(self.desk.forget_observed_passage(expected, attempt, passage, sequence, canceled)?)
    }
}

pub(super) fn encode_state(out: &mut Output, desk: &ReadingDesk,
    canceled: &mut impl FnMut() -> bool) -> Result<(), DeskSessionError> {
    out.literal(",\"retained_observations\":")?; out.integer(desk.observations().len() as u64)?;
    out.literal(",\"observations\":[")?;
    for (position, observation) in desk.observations().enumerate() {
        check(canceled)?;
        if position > 0 { out.literal(",")?; }
        encode_observation(out, observation)?;
    }
    out.literal("],\"observed_passages\":[")?;
    for (position, passage) in desk.observed_passages().iter().enumerate() {
        check(canceled)?;
        if position > 0 { out.literal(",")?; }
        encode_passage(out, passage)?;
    }
    out.literal("]")?;
    Ok(())
}

pub(super) fn encode_observation(out: &mut Output, observation: &DeskObservation) -> Result<(), OutputError> {
    let extent = observation.extent();
    let path = RawPath::from_bytes(observation.path_bytes());
    out.literal("{\"observation\":")?; out.integer(observation.id())?;
    out.literal(",\"origin_owner\":")?; out.integer(observation.origin_owner().get())?;
    out.literal(",\"origin_file\":")?; out.integer(observation.origin_file())?;
    out.literal(",\"origin_observation\":")?; out.integer(observation.origin_observation())?;
    out.literal(",\"path\":")?; out.quoted(&path.display_escaped().to_string())?;
    out.literal(",\"path_hex\":")?; out.hex(path.as_bytes())?;
    out.literal(",\"encoding\":")?;
    out.quoted(match observation.encoding() {
        DetectedEncoding::Utf8 { .. } => "utf8", DetectedEncoding::Utf16Le => "utf16le",
        DetectedEncoding::Utf16Be => "utf16be", DetectedEncoding::Unsupported => "unselected",
    })?;
    out.literal(",\"captured_range\":")?; out.range(extent.range())?;
    out.literal(",\"observed_length\":")?; out.integer(extent.observed_length().get())?;
    out.literal(",\"final_observed_length\":")?; optional(out, extent.final_length().map(|length| length.get()))?;
    out.literal(",\"consistency\":")?;
    out.quoted(match extent.consistency() {
        ExtentConsistency::HostSupplied => "host-supplied-sequence",
        ExtentConsistency::UnchangedMetadata => "unchanged-metadata-not-atomic",
        ExtentConsistency::ChangedDuringRead => "changed-during-read",
        ExtentConsistency::ShortRead => "short-read",
        ExtentConsistency::MetadataUnavailable => "metadata-unavailable",
    })?;
    out.literal(",\"extent_sha256\":")?; out.quoted(&observation.extent_sha256().to_hex())?;
    out.literal(",\"requested_capture_range\":")?;
    match extent.request().range() { Some(range) => out.range(range)?, None => out.literal("null")? }
    out.literal(",\"requested_capture_filled\":")?; out.boolean(extent.request_filled())?;
    out.literal(",\"capture_kind\":\"observed-extent\",\"whole_file_immutable\":false,\"source_reopened\":false}")
}
pub(super) fn encode_passage(out: &mut Output, passage: &DeskObservedPassage) -> Result<(), OutputError> {
    out.literal("{\"passage\":")?; out.integer(passage.id())?;
    out.literal(",\"passage_kind\":")?; out.quoted(passage_kind(passage.kind()))?;
    out.literal(",\"observation\":")?; out.integer(passage.observation())?;
    out.literal(",\"update_sequence\":")?; out.integer(passage.update_sequence())?;
    out.literal(",\"label\":")?; out.quoted(passage.label())?;
    out.literal(",\"body\":")?; out.quoted(passage.body())?;
    out.literal(",\"selection\":")?; out.range(passage.selection())?;
    out.literal("}")
}

pub(super) const fn passage_kind(kind: DeskObservedPassageKind) -> &'static str {
    match kind { DeskObservedPassageKind::DecodedText => "decoded-text",
        DeskObservedPassageKind::OriginalBytes => "original-bytes" }
}
