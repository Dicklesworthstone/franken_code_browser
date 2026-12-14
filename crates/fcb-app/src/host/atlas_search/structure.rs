#![forbid(unsafe_code)]

//! Workspace declaration, Markdown-heading and identifier-occurrence navigation.
//! The supported public symbol/document/reference engines own extraction; this module owns only frozen scope,
//! bounded scheduling and retained-capture result publication. One step examines
//! at most one admitted file. Legacy extraction is bounded synchronous worker
//! work, bracketed by cancellation, rather than a fixed-duration UI callback.

use fcb::document::reader::{DocumentReadError, HeadingCatalog, MAX_HEADING_SEARCH_SOURCE_BYTES};
use fcb::search::index::export::LiteralCandidate;
use fcb::search::{CaptureRequest, CapturedSymbols, QueryGeneration, QueryOptions, SearchMode, UnicodeNormalization, SymbolError,
    SymbolLanguage, SymbolNameMode, MAX_SYMBOL_ITEMS, MAX_SYMBOL_SOURCE_BYTES};
use fcb::search::symbols::{CapturedReferences, ReferenceError, MAX_REFERENCE_ITEMS,
    OwnedQualifiedSymbolName, QualifiedSymbolName, symbol_name_matches, symbol_name_match_scratch_bytes,
    MAX_REFERENCE_SOURCE_BYTES, validate_reference_name};
use crate::workspace;
use super::*;
use super::progressive::SearchExecution;
use super::indexed::IndexedStructureWork;

pub const MAX_ATLAS_STRUCTURE_NAME_BYTES: usize = 4096;
pub const MAX_ATLAS_STRUCTURE_METADATA_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AtlasStructureMode { Symbols, Headings, Occurrences }
impl AtlasStructureMode {
    pub const fn requested(self) -> &'static str {
        match self { Self::Symbols => "symbols", Self::Headings => "headings",
            Self::Occurrences => "occurrences" }
    }
    pub const fn realized(self) -> &'static str {
        match self { Self::Symbols => "heuristic-outline-candidate", Self::Headings => "fmd-heading",
            Self::Occurrences => "whole-token-text-candidate" }
    }
    pub const fn source_limit(self) -> usize {
        match self { Self::Symbols => MAX_SYMBOL_SOURCE_BYTES, Self::Headings => MAX_HEADING_SEARCH_SOURCE_BYTES,
            Self::Occurrences => MAX_REFERENCE_SOURCE_BYTES }
    }
}

/// Symbol and heading matching uses extracted names or upstream titles, with
/// lexical named-ancestor qualification for symbols. All modes honor the frozen
/// scope's case policy. Occurrences compare one complete token, optionally
/// through Unicode scalar lowercase selected by the query scope, under
/// the shared reference engine's declared text policy, including comments and
/// literals. Scope is frozen before source or match quotas. The file-byte limit
/// is intersected with the owning extractor's source cap.
#[derive(Clone, Copy, Debug)]
pub struct AtlasStructureOptions {
    pub mode: AtlasStructureMode,
    pub name_mode: SymbolNameMode,
    pub limits: AtlasSearchOptions,
}
impl AtlasStructureOptions {
    pub fn new(mode: AtlasStructureMode) -> Self {
        Self { mode, name_mode: if mode == AtlasStructureMode::Occurrences { SymbolNameMode::Exact }
            else { SymbolNameMode::Contains }, limits: AtlasSearchOptions::default() }
    }
}

/// Structural extraction over an already retained index capture set. The
/// byte budget charges complete extraction inputs, never source I/O, and may
/// be zero. Row storage is bounded independently from captured-source residency.
#[derive(Clone, Copy, Debug)]
pub struct AtlasIndexedStructureOptions {
    pub mode: AtlasStructureMode,
    pub name_mode: SymbolNameMode,
    pub max_matches: usize,
    pub max_scan_bytes: u64,
}
impl AtlasIndexedStructureOptions {
    pub fn new(mode: AtlasStructureMode) -> Self {
        let live = AtlasStructureOptions::new(mode);
        Self { mode, name_mode: live.name_mode, max_matches: live.limits.max_matches,
            max_scan_bytes: MAX_ATLAS_SEARCH_SOURCE_BYTES as u64 }
    }
}

/// A bounded occurrence window within an unchanged captured query scope.
/// Offsets count matches, independently of the metadata rows retained here.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AtlasResultWindow {
    pub result_offset: u64,
    pub count_all_matches: bool,
}

pub(super) struct StructureQuery {
    mode: AtlasStructureMode,
    name_mode: SymbolNameMode,
    case_sensitive: bool,
    source_limit: usize,
    metadata_limit: usize,
    metadata_bytes: usize,
    metadata_omitted: usize,
    unsupported_files: usize,
    extraction_limited_files: usize,
    window: Option<AtlasResultWindow>,
    window_capacity: usize,
}
impl StructureQuery {
    pub(super) fn encode_window(&self, out: &mut Output, matches: u64)
        -> Result<(), AtlasSearchError> {
        let Some(window) = self.window else { return Ok(()); };
        // Metadata omissions consume their occurrence position. Advancing only
        // by retained rows would repeat hits or strand an all-omitted window.
        let covered = matches.saturating_sub(window.result_offset).min(self.window_capacity as u64);
        let end = window.result_offset.checked_add(covered).ok_or(AtlasSearchError::IdentityExhausted)?;
        let more = matches > end;
        out.literal(",\"result_offset\":")?; out.integer(window.result_offset)?;
        out.literal(",\"skipped_matches\":")?; out.integer(matches.min(window.result_offset))?;
        out.literal(",\"window_matches\":")?; out.integer(covered)?;
        out.literal(",\"has_more_matches\":")?; out.boolean(more)?;
        out.literal(",\"next_match_offset\":")?;
        if more && covered != 0 { out.integer(end)?; } else { out.literal("null")?; }
        Ok(())
    }

    pub(super) fn encode(&self, out: &mut Output) -> Result<(), AtlasSearchError> {
        out.literal(",\"mode\":")?;
        out.quoted(match self.mode { AtlasStructureMode::Symbols => "symbol-name",
            AtlasStructureMode::Headings => "markdown-heading",
            AtlasStructureMode::Occurrences => "identifier-occurrence" })?;
        out.literal(",\"requested_mode\":")?; out.quoted(self.mode.requested())?;
        out.literal(",\"realized_mode\":")?; out.quoted(self.mode.realized())?;
        out.literal(",\"evidence_level\":")?; out.quoted(self.mode.realized())?;
        out.literal(",\"semantic_complete\":false,\"name_case\":")?;
        out.quoted(if self.case_sensitive { "sensitive" } else { "unicode-lowercase" })?;
        out.literal(",\"name_mode\":")?;
        out.quoted(match self.name_mode { SymbolNameMode::Exact => "exact",
            SymbolNameMode::Prefix => "prefix", SymbolNameMode::Contains => "contains" })?;
        // Complete means all admitted extraction work finished. It never says
        // this heuristic extractor found every compiler definition/reference.
        out.literal(",\"completeness_basis\":\"admitted-extraction-processing\"")?;
        if self.mode == AtlasStructureMode::Occurrences {
            out.literal(",\"includes_comments_and_literals\":true,\"compiler_resolved\":false")?;
            out.literal(",\"token_policy\":\"ascii-alphanumeric-underscore-dollar-plus-nonascii-nonwhitespace-noncontrol-v1\"")?;
            out.literal(",\"name_syntax\":\"single-token-no-leading-ascii-digit\",\"unicode_normalization\":\"none\"")?;
        }
        for (key, value) in [("structure_file_byte_limit", self.source_limit),
            ("unsupported_structure_files", self.unsupported_files),
            ("extraction_limited_files", self.extraction_limited_files),
            ("structure_metadata_bytes", self.metadata_bytes),
            ("structure_metadata_omitted", self.metadata_omitted)] {
            out.literal(",")?; out.quoted(key)?; out.literal(":")?; out.integer(value as u64)?;
        }
        Ok(())
    }
}

pub(super) struct StructureRow {
    name: String,
    qualified_name: Option<OwnedQualifiedSymbolName>,
    kind: &'static str,
    language: &'static str,
    candidate_id: u64,
    occurrence_id: Option<u64>,
    heading_slug: Option<String>,
    evidence: ByteRange,
    level: &'static str,
}
impl StructureRow {
    pub(super) fn encode(&self, out: &mut Output) -> Result<(), AtlasSearchError> {
        out.literal(",\"structure\":{\"name\":")?; out.quoted(&self.name)?;
        if let Some(name) = &self.qualified_name {
            out.literal(",\"qualified_name\":")?; out.quoted(name.text())?;
            out.literal(",\"qualification_basis\":")?; out.quoted(name.basis())?;
        }
        out.literal(",\"kind\":")?; out.quoted(self.kind)?;
        out.literal(",\"language\":")?; out.quoted(self.language)?;
        out.literal(",\"candidate_id\":")?; out.integer(self.candidate_id)?;
        if let Some(id) = self.occurrence_id {
            out.literal(",\"occurrence_id\":")?; out.integer(id)?;
        }
        out.literal(",\"heading_slug\":")?;
        match &self.heading_slug { Some(slug) => out.quoted(slug)?, None => out.literal("null")? }
        out.literal(",\"evidence_range\":")?; out.range(self.evidence)?;
        out.literal(",\"evidence_level\":")?; out.quoted(self.level)?;
        out.literal("}")?;
        Ok(())
    }
}
pub(super) struct StructureWork {
    options: AtlasStructureOptions,
    extract_id: ResourceAllocationId,
    io: workspace::IoCounts,
    indexed: Option<IndexedStructureWork>,
}

impl RetainedAtlasSearch {
    /// Admit a heading, symbol-name or whole-token occurrence query against the
    /// existing atlas catalog.
    /// No source reads or extraction occur until step(). Ordinary page, overlay,
    /// focus and open_reader operations work on the same retained hit identities.
    /// Symbols/headings reject unsupported languages explicitly. Occurrences
    /// use the declared whole-token text policy for every admitted source type.
    pub fn begin_structure(&mut self, atlas: &AtlasSession, generation: u64, needle: &str,
        scope: AtlasSearchScope, options: AtlasStructureOptions,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, AtlasSearchError> {
        self.begin_structure_inner(atlas, generation, needle, scope, options, None, None, canceled)
    }

    /// Search selected captured sources without reopening any live path. Name
    /// extraction is the same qualified engine used by begin_structure. Only
    /// whole tokens have a literal necessary condition. Uncaptured scope members
    /// remain pending and failed captures remain unavailable. Existing captured
    /// result activation survives later index replacement or clearing.
    pub fn begin_indexed_structure(&mut self, atlas: &AtlasSession, generation: u64,
        index_generation: u64, needle: &str, scope: AtlasSearchScope,
        options: AtlasIndexedStructureOptions, canceled: impl FnMut() -> bool)
        -> Result<HostResponse, AtlasSearchError> {
        let limits = AtlasSearchOptions { max_matches: options.max_matches,
            max_files: MAX_ATLAS_SEARCH_FILES,
            max_file_bytes: options.mode.source_limit().min(AtlasSearchOptions::default().max_file_bytes),
            max_source_bytes: MAX_ATLAS_SEARCH_SOURCE_BYTES };
        self.begin_structure_inner(atlas, generation, needle, scope,
            AtlasStructureOptions { mode: options.mode, name_mode: options.name_mode, limits },
            Some((index_generation, options.max_scan_bytes)), None, canceled)
    }

    /// Retain a later structural result window over the same immutable captured
    /// sources. Skips do not allocate rows or source witnesses. Counting may
    /// finish over all admitted captures while this window remains truncated;
    /// extractor limits and missing captures still prevent complete coverage.
    /// Admission and replacement preserve the existing accepted query until
    /// ordinary step() calls publish a successful terminal candidate.
    #[allow(clippy::too_many_arguments)]
    pub fn begin_indexed_structure_window(&mut self, atlas: &AtlasSession, generation: u64,
        index_generation: u64, needle: &str, scope: AtlasSearchScope,
        options: AtlasIndexedStructureOptions, window: AtlasResultWindow,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, AtlasSearchError> {
        let limits = AtlasSearchOptions { max_matches: options.max_matches,
            max_files: MAX_ATLAS_SEARCH_FILES,
            max_file_bytes: options.mode.source_limit().min(AtlasSearchOptions::default().max_file_bytes),
            max_source_bytes: MAX_ATLAS_SEARCH_SOURCE_BYTES };
        self.begin_structure_inner(atlas, generation, needle, scope,
            AtlasStructureOptions { mode: options.mode, name_mode: options.name_mode, limits },
            Some((index_generation, options.max_scan_bytes)), Some(window), canceled)
    }

    #[allow(clippy::too_many_arguments)]
    fn begin_structure_inner(&mut self, atlas: &AtlasSession, generation: u64, needle: &str,
        scope: AtlasSearchScope, mut options: AtlasStructureOptions,
        indexed: Option<(u64, u64)>, window: Option<AtlasResultWindow>, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, AtlasSearchError> {
        self.validate(atlas)?;
        self.record_attempt(generation)?;
        let count_all_matches = window.is_some_and(|window| window.count_all_matches);
        if count_all_matches { options.limits.validate_counted()?; } else { options.limits.validate()?; }
        if window.is_some() && indexed.is_none() {
            return Err(AtlasSearchError::InvalidLimits);
        }
        if let Some((index_generation, max_scan_bytes)) = indexed {
            if max_scan_bytes > MAX_ATLAS_SEARCH_SOURCE_BYTES as u64 { return Err(AtlasSearchError::InvalidLimits); }
            match self.index_generation() {
                None => return Err(AtlasSearchError::MissingIndex),
                Some(current) if current != index_generation => return Err(AtlasSearchError::StaleIndex),
                Some(_) => {}
            }
        }
        if options.mode == AtlasStructureMode::Occurrences {
            if options.name_mode != SymbolNameMode::Exact { return Err(AtlasSearchError::InvalidLimits); }
            validate_reference_name(needle).map_err(ReaderSessionError::from)?;
        }
        if needle.is_empty() || needle.len() > MAX_ATLAS_SEARCH_NEEDLE_BYTES {
            return Err(AtlasSearchError::InvalidLimits);
        }
        check(&mut canceled)?;
        options.limits.max_file_bytes = options.limits.max_file_bytes.min(options.mode.source_limit());
        let (eligible_files, scope_region) = scope.admission_counts(atlas, &mut canceled)?;
        let scope_bytes = if scope.is_all() { 0 } else {
            eligible_files.checked_mul(size_of::<FileId>()).ok_or(AppError::Admission)?
        };
        let scope_bytes = scope_bytes.checked_add(if indexed.is_some() {
            MAX_ATLAS_SEARCH_FILES * size_of::<FileId>()
        } else { 0 }).ok_or(AppError::Admission)?;
        let capacity = options.limits.max_matches.min(options.limits.max_files);
        // Occurrence rows retain the exact SOURCE spelling and no slug. A
        // lowercase-equivalent token can be wider than the query (K / Kelvin
        // sign), so reserve that bound and reusable decoding scratch first. One
        // source is captured at a time, so the source budget plus one file
        // covers retained captures and the in-flight capture copy. The extent
        // and reference decoder keep their own separate managed reservations.
        // Preserve the existing symbol/heading envelopes unchanged.
        let name_capacity = if options.mode == AtlasStructureMode::Occurrences {
            matched_text_capacity(needle, &scope)?.max(needle.len())
        } else { 0 };
        let matching_charge = symbol_name_match_scratch_bytes(needle, options.name_mode, scope.case_sensitive())
            .map_err(symbol_query_error)?;
        let (live_source_charge, mut metadata_limit) = if options.mode == AtlasStructureMode::Occurrences {
            (options.limits.max_source_bytes.checked_add(options.limits.max_file_bytes)
                .ok_or(AppError::Admission)?,
             options.limits.max_matches.checked_mul(name_capacity).ok_or(AppError::Admission)?)
        } else { (2 * options.limits.max_source_bytes, MAX_ATLAS_STRUCTURE_METADATA_BYTES) };
        metadata_limit = metadata_limit.min(MAX_ATLAS_STRUCTURE_METADATA_BYTES);
        if window.is_some() {
            metadata_limit = metadata_limit.min(options.limits.max_matches
                .checked_mul(2 * MAX_ATLAS_STRUCTURE_NAME_BYTES).ok_or(AppError::Admission)?);
        }
        // Shared capture pins are charged to the snapshot too, so retiring or
        // replacing the index cannot release the accepted reader's admission.
        let source_charge = if indexed.is_some() { usize::try_from(self.indexed_source_bytes())
            .map_err(|_| AppError::Admission)? } else { live_source_charge };
        let charge = source_charge
            .checked_add(capacity * (size_of::<RetainedFile>() + 64))
            .and_then(|n| n.checked_add(options.limits.max_matches
                * (size_of::<AtlasSearchHit>() + size_of::<StructureRow>())))
            .and_then(|n| n.checked_add(metadata_limit))
            .and_then(|n| n.checked_add(name_capacity))
            .and_then(|n| n.checked_add(matching_charge))
            .and_then(|n| n.checked_add(MAX_DIAGNOSTICS * size_of::<Unavailable>()
                + needle.len() + size_of::<SearchWork>() + scope_bytes)).ok_or(AppError::Admission)?;
        // Burn rejected generation IDs, but keep the pending query until the
        // replacement passes input, index, matching-policy and size validation.
        // Retire its leases before reserving the new working set.
        self.pending = None;
        let state_id = self.next_id()?;
        let extract_id = self.next_id()?;
        let lease = self.budget.try_reserve_managed(self.manifest.owner(), state_id, ByteLength::new(charge as u64))
            .map_err(|_| AppError::Admission)?;
        let scope_files = scope.freeze(atlas, eligible_files, &mut canceled)?;
        let (indexed, index_usage, diagnostics) = match indexed {
            Some((index_generation, max_scan_bytes)) => {
                let (work, usage, diagnostics) = self.prepare_structure_sources(atlas, index_generation,
                    &scope, &scope_files, max_scan_bytes, &mut canceled)?;
                (Some(work), Some(usage), diagnostics)
            }
            None => (None, None, reserve(MAX_DIAGNOSTICS)?),
        };
        let unavailable = index_usage.as_ref().map_or(0, IndexQueryUsage::capture_unavailable);
        let pending = eligible_files.checked_sub(unavailable).ok_or(AtlasSearchError::WrongAtlas)?;
        let snapshot = Snapshot { generation, needle: copy_text(needle)?, expression: None, regex: None,
            structure: Some(StructureQuery { mode: options.mode, name_mode: options.name_mode,
                case_sensitive: scope.case_sensitive(),
                source_limit: options.limits.max_file_bytes, metadata_limit, metadata_bytes: 0, metadata_omitted: 0,
                unsupported_files: 0, extraction_limited_files: 0, window,
                window_capacity: options.limits.max_matches }),
            structure_rows: reserve(options.limits.max_matches)?, files: reserve(capacity)?,
            scope, scope_files, scope_region, eligible_files,
            hits: reserve(options.limits.max_matches)?, diagnostics,
            matched_texts: Vec::new(), matched_text_capacity: 0,
            examined: unavailable, scanned: 0, unavailable, pending,
            matches_seen: 0, matching_files: 0, source_bytes_read: 0, read_calls: 0, retained_bytes: 0, count_all_matches,
            truncated: false, complete: false, stop_reason: None, step_count: 0,
            last_step_files: 0, last_step_bytes: 0, last_step_calls: 0, index_usage, live_window: None, _lease: lease };
        let command = if indexed.is_some() { "begin-indexed-structure" } else { "begin-structure" };
        let work = SearchWork { snapshot, execution: SearchExecution::Structure(StructureWork {
            options, extract_id, io: workspace::IoCounts::default(), indexed }) };
        let response = self.work_response(atlas, &work, command, &mut canceled)?;
        self.validate(atlas)?; check(&mut canceled)?;
        self.pending = Some(work);
        Ok(response)
    }

    pub(super) fn advance_structure_work(&self, atlas: &AtlasSession, candidate: &mut Snapshot,
        work: &mut StructureWork, canceled: &mut impl FnMut() -> bool) -> Result<(), AtlasSearchError> {
        if let Some(indexed) = &work.indexed {
            match self.index_generation() {
                None => return Err(AtlasSearchError::MissingIndex),
                Some(current) if current != indexed.generation => return Err(AtlasSearchError::StaleIndex),
                Some(_) => {}
            }
        }
        update_coverage(atlas, candidate, work);
        if candidate.stop_reason.is_none() { self.structure_one_file(atlas, candidate, work, canceled)?; }
        update_coverage(atlas, candidate, work);
        Ok(())
    }

    fn structure_one_file(&self, atlas: &AtlasSession, candidate: &mut Snapshot,
        work: &mut StructureWork, canceled: &mut impl FnMut() -> bool) -> Result<(), AtlasSearchError> {
        let catalog = atlas.atlas().catalog();
        let file = if let Some(indexed) = &work.indexed {
            indexed.files.get(indexed.cursor).copied()
        } else {
            match &candidate.scope_files {
                Some(files) => files.get(candidate.examined).copied(),
                None => catalog.file_id(candidate.examined),
            }
        }.ok_or(AtlasSearchError::WrongAtlas)?;
        let entry = catalog.entry(file).ok_or(AtlasSearchError::WrongAtlas)?;
        let language = SymbolLanguage::from_path(entry.path().raw().as_bytes());
        let supported = match work.options.mode {
            AtlasStructureMode::Symbols => language.is_some(),
            AtlasStructureMode::Headings => is_markdown(entry.path().raw().as_bytes()),
            AtlasStructureMode::Occurrences => true,
        };
        if !supported {
            examine_file(candidate, work);
            candidate.structure.as_mut().ok_or(AtlasSearchError::WrongAtlas)?.unsupported_files += 1;
            candidate.unavailable(file, "STRUCTURE_UNSUPPORTED_LANGUAGE"); return Ok(());
        }
        if work.indexed.is_none() && entry.observed_bytes() > work.options.limits.max_file_bytes as u64 {
            examine_file(candidate, work);
            candidate.unavailable(file, "STRUCTURE_FILE_BYTE_LIMIT"); return Ok(());
        }
        let owner = self.manifest.owner();
        let mut occurrence_fallback = false;
        let capture = if let Some(indexed) = work.indexed.as_mut() {
            let index = self.structure_index(indexed.generation)?;
            let capture = index.capture(file).ok_or(AtlasSearchError::WrongAtlas)?;
            if capture.bytes().len() > work.options.limits.max_file_bytes {
                candidate.examined += 1; indexed.cursor += 1;
                candidate.unavailable(file, "STRUCTURE_FILE_BYTE_LIMIT"); return Ok(());
            }
            if work.options.mode == AtlasStructureMode::Occurrences {
                // A whole-token hit must first be a decoded substring under
                // this same case policy. Always run the token extractor for
                // positive probes and for data without a compatible index.
                let generation = QueryGeneration::new(owner, candidate.generation)
                    .map_err(|_| AtlasSearchError::IdentityExhausted)?;
                let options = QueryOptions::new(generation).with_mode(SearchMode::DecodedText {
                    case_sensitive: candidate.scope.case_sensitive(), normalization: UnicodeNormalization::Exact,
                });
                match index.literal_candidate(file, &candidate.needle, &options)? {
                    LiteralCandidate::Absent => {
                        indexed.cursor += 1;
                        candidate.examined += 1;
                        candidate.index_usage.as_mut().ok_or(AtlasSearchError::WrongAtlas)?.record_structure_skip();
                        return Ok(());
                    }
                    LiteralCandidate::Verify => {}
                    LiteralCandidate::Fallback => occurrence_fallback = true,
                }
            }
            let next_bytes = indexed.scanned_bytes.checked_add(capture.bytes().len() as u64)
                .ok_or(AppError::Admission)?;
            if next_bytes > indexed.max_scan_bytes {
                // Extraction consumes whole captures. Leave this member pending
                // when its complete input cannot be admitted, without parsing
                // a prefix and falsely reporting an empty name inventory.
                candidate.stop_reason = Some(AtlasSearchStop::VerificationByteLimit);
                return Ok(());
            }
            indexed.scanned_bytes = next_bytes;
            indexed.cursor += 1; candidate.examined += 1;
            capture.clone()
        } else {
            examine_file(candidate, work);
            let revision = SourceRevision::new(owner, candidate.generation)
                .map_err(|_| AtlasSearchError::IdentityExhausted)?;
            let request = CaptureRequest::new(file, revision).map_err(|_| AtlasSearchError::WrongAtlas)?;
            let root = catalog.grant().root_path().to_path_buf();
            let captured = workspace::read_capture(&root, request, entry.path(), work.options.limits.max_file_bytes,
                work.options.limits.max_source_bytes as u64, &mut work.io, &self.budget,
                &mut || canceled() || atlas.validate_active().is_err());
            self.validate(atlas)?; check(canceled)?;
            match captured {
                Ok(capture) => capture,
                Err(fcb::source::SourceError::Canceled) => return Err(AtlasSearchError::Canceled),
                Err(error) => { candidate.unavailable(file, error.code()); return Ok(()); }
            }
        };
        // Query generations can differ from the frozen index generation. Every
        // row and reader must preserve its actual captured source revision.
        let revision = capture.request().revision();
        let node = atlas.atlas().node_for_file(file).map_err(AtlasSessionError::from)?;
        let before_hits = candidate.hits.len();
        let before_unavailable = candidate.unavailable;
        let before_omitted = candidate.structure.as_ref().ok_or(AtlasSearchError::WrongAtlas)?.metadata_omitted;
        match work.options.mode {
            AtlasStructureMode::Symbols => {
                let language = language.ok_or(AtlasSearchError::WrongAtlas)?;
                let generation = QueryGeneration::new(owner, candidate.generation)
                    .map_err(|_| AtlasSearchError::IdentityExhausted)?;
                let before = candidate.matches_seen;
                let window = candidate.structure.as_ref().ok_or(AtlasSearchError::WrongAtlas)?.window;
                let mut skip = window.map_or(0, |window| window.result_offset.saturating_sub(before));
                let mut first_batch = true;
                loop {
                    let capacity = if let Some(window) = window {
                        let used = before.saturating_sub(window.result_offset)
                            .min(work.options.limits.max_matches as u64) as usize;
                        work.options.limits.max_matches - used
                    } else if candidate.hits.len() < work.options.limits.max_matches { MAX_SYMBOL_ITEMS } else { 0 };
                    let symbols = match CapturedSymbols::build_matching_window(capture.bytes(), *capture.request(),
                        generation, language, None, &candidate.needle, work.options.name_mode,
                        candidate.scope.case_sensitive(), capacity, skip, &self.budget, work.extract_id,
                        || canceled() || atlas.validate_active().is_err()) {
                        Ok(symbols) => symbols,
                        Err(SymbolError::Canceled) => return Err(AtlasSearchError::Canceled),
                        // Preserve the accepted query when its replacement
                        // cannot overlap the retained capture/result leases.
                        Err(SymbolError::ResourceDenied) => return Err(AppError::Admission.into()),
                        Err(error) => { candidate.unavailable(file, error.code()); return Ok(()); }
                    };
                    if first_batch {
                        candidate.scanned += 1;
                        if !symbols.scan_complete() {
                            candidate.structure.as_mut().ok_or(AtlasSearchError::WrongAtlas)?.extraction_limited_files += 1;
                            candidate.unavailable(file, "STRUCTURE_EXTRACTION_ITEM_LIMIT");
                        }
                        first_batch = false;
                    }
                    let counted = symbols.total_matches_counted();
                    let skipped = skip.min(counted);
                    candidate.matches_seen = before.checked_add(skipped).ok_or(AtlasSearchError::IdentityExhausted)?;
                    for symbol in symbols.candidates() {
                        check(canceled)?;
                        let qualification_required = !symbol_name_matches(symbol.name(), &candidate.needle,
                            work.options.name_mode, candidate.scope.case_sensitive(), &mut *canceled).map_err(symbol_query_error)?;
                        let qualified = symbols.qualified_name(symbol.id(), &mut *canceled).map_err(symbol_query_error)?;
                        let selection = symbol.name_range().unwrap_or(symbol.original_range());
                        if !append_row(candidate, work, file, revision, node, capture.bytes().len(), selection,
                            symbol.original_range(), symbol.name(), symbol.kind().label(), language.name(),
                            symbol.id(), None, qualified.as_ref(), qualification_required)? { break; }
                    }
                    if window.is_some() {
                        // Source-global declaration IDs and matching-window
                        // ordinals are different. append_row assigned the latter
                        // only to returned matches; count the discarded tail
                        // without materializing it or changing source identity.
                        let observed = if candidate.count_all_matches { counted }
                            else { counted.min(skip.saturating_add(capacity as u64).saturating_add(1)) };
                        candidate.matches_seen = before.checked_add(observed).ok_or(AtlasSearchError::IdentityExhausted)?;
                        if counted.saturating_sub(skipped) > capacity as u64 { candidate.truncated = true; }
                        break;
                    }
                    if candidate.truncated { break; }
                    let consumed = candidate.matches_seen.checked_sub(before).ok_or(AtlasSearchError::WrongAtlas)?;
                    let later = counted.checked_sub(consumed).ok_or(AtlasSearchError::WrongAtlas)?;
                    if later == 0 { break; }
                    if candidate.hits.len() < work.options.limits.max_matches && !symbols.candidates().is_empty() {
                        // Rare metadata omissions may exhaust this batch before
                        // the retained row cap. Refill from matching ordinals in
                        // the same immutable capture, with no additional I/O.
                        skip = consumed;
                        continue;
                    }
                    candidate.matches_seen = candidate.matches_seen.checked_add(1).ok_or(AtlasSearchError::IdentityExhausted)?;
                    candidate.truncated = true;
                    break;
                }
            }
            AtlasStructureMode::Occurrences => {
                let generation = QueryGeneration::new(owner, candidate.generation)
                    .map_err(|_| AtlasSearchError::IdentityExhausted)?;
                // Count and skip in the shared engine, without allocating the
                // discarded prefix or imposing its row cap on observed totals.
                // A non-counting query still probes one real later occurrence.
                let before_matches = candidate.matches_seen;
                let window = candidate.structure.as_ref().ok_or(AtlasSearchError::WrongAtlas)?.window;
                let (skip, used) = match window {
                    Some(window) => (window.result_offset.saturating_sub(before_matches),
                        before_matches.saturating_sub(window.result_offset)
                            .min(work.options.limits.max_matches as u64) as usize),
                    None => (0, candidate.hits.len()),
                };
                let remaining = work.options.limits.max_matches.checked_sub(used)
                    .ok_or(AtlasSearchError::WrongAtlas)?;
                let references = match CapturedReferences::build_matching_window(capture.bytes(), *capture.request(),
                    generation, &candidate.needle, None, remaining, skip, candidate.count_all_matches,
                    candidate.scope.case_sensitive(), &self.budget, work.extract_id,
                    || canceled() || atlas.validate_active().is_err()) {
                    Ok(references) => references,
                    Err(ReferenceError::Canceled) => return Err(AtlasSearchError::Canceled),
                    // A replacement may overlap the old accepted snapshot's
                    // reservation. Refuse it transactionally; do not replace
                    // accepted evidence with a resource-starved partial result.
                    Err(error @ ReferenceError::ResourceDenied) => return Err(ReaderSessionError::from(error).into()),
                    Err(error) => { candidate.unavailable(file, error.code()); return Ok(()); }
                };
                candidate.scanned += 1;
                if occurrence_fallback {
                    candidate.index_usage.as_mut().ok_or(AtlasSearchError::WrongAtlas)?.record_structure_fallback();
                }
                let name_capacity = matched_text_capacity(&candidate.needle, &candidate.scope)?
                    .max(candidate.needle.len());
                let mut source_name = String::new();
                source_name.try_reserve_exact(name_capacity).map_err(|_| AppError::Admission)?;
                if source_name.capacity() > name_capacity { return Err(AppError::Admission.into()); }
                for occurrence in references.candidates() {
                    check(canceled)?;
                    references.write_source_text(occurrence.id(), &mut source_name)
                        .map_err(ReaderSessionError::from)?;
                    let selected = occurrence.original_range();
                    let occurrence_id = before_matches.checked_add(skip)
                        .and_then(|n| n.checked_add(occurrence.id())).ok_or(AtlasSearchError::IdentityExhausted)?;
                    if !retain_row(candidate, work, file, revision, node, capture.bytes().len(), selected,
                        selected, &source_name, "identifier-occurrence", "text", occurrence.id(),
                        occurrence_id, None, None, false)? { break; }
                }
                candidate.matches_seen = before_matches.checked_add(references.total_matches_counted() as u64)
                    .ok_or(AtlasSearchError::IdentityExhausted)?;
                if references.output_limited() { candidate.truncated = true; }
            }
            AtlasStructureMode::Headings => {
                let scratch = crate::budget::heading_budget(owner)?;
                let prepared = HeadingCatalog::prepare_with_limit(&capture, work.options.limits.max_file_bytes,
                    &scratch, work.extract_id,
                    || canceled() || atlas.validate_active().is_err());
                self.validate(atlas)?; check(canceled)?;
                let document = match prepared {
                    Ok(document) => document,
                    Err(DocumentReadError::Canceled) => return Err(AtlasSearchError::Canceled),
                    Err(error) => {
                        let query = candidate.structure.as_mut().ok_or(AtlasSearchError::WrongAtlas)?;
                        match error {
                            DocumentReadError::EngineBudget | DocumentReadError::ResourceDenied
                                | DocumentReadError::SourceLimit => query.extraction_limited_files += 1,
                            _ => query.unsupported_files += 1,
                        }
                        candidate.unavailable(file, error.code());
                        return Ok(());
                    }
                };
                candidate.scanned += 1;
                for (ordinal, heading) in document.headings().iter().enumerate() {
                    check(canceled)?;
                    if !symbol_name_matches(&heading.title, &candidate.needle, work.options.name_mode,
                        candidate.scope.case_sensitive(), &mut *canceled).map_err(symbol_query_error)? { continue; }
                    let range = document.original_span(heading.source_span)
                        .map_err(|_| AtlasSearchError::WrongAtlas)?;
                    if !append_row(candidate, work, file, revision, node, capture.bytes().len(), range,
                        range, &heading.title, "heading", "markdown", ordinal as u64 + 1, Some(&heading.slug), None, false)? { break; }
                }
            }
        }
        self.validate(atlas)?; check(canceled)?;
        let metadata_omitted = candidate.structure.as_ref().ok_or(AtlasSearchError::WrongAtlas)?.metadata_omitted;
        if metadata_omitted > before_omitted {
            // Count a file once even when extraction and metadata both lost work.
            if candidate.unavailable == before_unavailable {
                candidate.unavailable(file, "STRUCTURE_METADATA_LIMIT");
            }
        }
        let hits = candidate.hits.len() - before_hits;
        if hits != 0 {
            candidate.retained_bytes += capture.bytes().len();
            let witness = CaptureWitness::new(capture.bytes(),
                &mut || canceled() || atlas.validate_active().is_err())?;
            candidate.files.push(RetainedFile { capture, node, hits, witness, matches_seen: 0, verification_bytes: 0 });
        }
        Ok(())
    }
}

// Metadata admission precedes copying either variable-size field. The total
// metadata envelope was reserved with the query before any source is read.
#[allow(clippy::too_many_arguments)]
fn append_row(candidate: &mut Snapshot, work: &StructureWork, file: FileId,
    revision: SourceRevision, node: AtlasNodeId, source_bytes: usize, selected: ByteRange,
    evidence: ByteRange, name: &str, kind: &'static str, language: &'static str,
    candidate_id: u64, slug: Option<&str>, qualified: Option<&QualifiedSymbolName<'_>>,
    qualification_required: bool) -> Result<bool, AtlasSearchError> {
    candidate.matches_seen = candidate.matches_seen.checked_add(1).ok_or(AtlasSearchError::IdentityExhausted)?;
    let occurrence_id = candidate.matches_seen;
    retain_row(candidate, work, file, revision, node, source_bytes, selected, evidence,
        name, kind, language, candidate_id, occurrence_id, slug, qualified, qualification_required)
}

#[allow(clippy::too_many_arguments)]
fn retain_row(candidate: &mut Snapshot, work: &StructureWork, file: FileId,
    revision: SourceRevision, node: AtlasNodeId, source_bytes: usize, selected: ByteRange,
    evidence: ByteRange, name: &str, kind: &'static str, language: &'static str,
    candidate_id: u64, occurrence_id: u64, slug: Option<&str>,
    qualified: Option<&QualifiedSymbolName<'_>>, qualification_required: bool) -> Result<bool, AtlasSearchError> {
    let window = candidate.structure.as_ref().ok_or(AtlasSearchError::WrongAtlas)?.window;
    if let Some(window) = window {
        if occurrence_id <= window.result_offset { return Ok(true); }
        // Subtraction also admits a full-width offset without offset + cap
        // overflow. No retained row can ever have an overflowing global ID.
        if occurrence_id - window.result_offset > work.options.limits.max_matches as u64 {
            candidate.truncated = true; return Ok(candidate.count_all_matches);
        }
    } else if candidate.hits.len() == work.options.limits.max_matches {
        candidate.truncated = true; return Ok(false);
    }
    let query = candidate.structure.as_mut().ok_or(AtlasSearchError::WrongAtlas)?;
    // Qualified-only rows require a bounded ancestry receipt; bare leaf rows
    // can survive without this optional display metadata.
    if qualification_required && qualified.is_none_or(|name| name.byte_len() > MAX_ATLAS_STRUCTURE_NAME_BYTES) {
        query.metadata_omitted += 1; return Ok(true);
    }
    let qualified = qualified.filter(|name| name.byte_len() <= MAX_ATLAS_STRUCTURE_NAME_BYTES);
    let bytes = name.len().checked_add(slug.map_or(0, str::len))
        .and_then(|bytes| bytes.checked_add(qualified.map_or(0, QualifiedSymbolName::byte_len)))
        .ok_or(AppError::Admission)?;
    let candidate_limit = match work.options.mode {
        // Query-aware symbols retain a bounded matching window, while IDs
        // remain declaration ordinals in the complete captured source.
        AtlasStructureMode::Symbols => source_bytes,
        AtlasStructureMode::Occurrences => MAX_REFERENCE_ITEMS,
        AtlasStructureMode::Headings => MAX_SYMBOL_ITEMS,
    };
    if name.len() > MAX_ATLAS_STRUCTURE_NAME_BYTES || slug.is_some_and(|slug| slug.len() > MAX_ATLAS_STRUCTURE_NAME_BYTES)
        || query.metadata_bytes.checked_add(bytes).is_none_or(|n| n > query.metadata_limit)
        || selected.is_empty() || selected.end().get() > source_bytes as u64
        || evidence.is_empty() || evidence.end().get() > source_bytes as u64
        || evidence.start() > selected.start() || evidence.end() < selected.end()
        || candidate_id == 0 || candidate_id > candidate_limit as u64 {
        query.metadata_omitted += 1; return Ok(true);
    }
    let row = StructureRow { name: copy_text(name)?, kind, language, candidate_id,
        occurrence_id: window.map(|_| occurrence_id),
        heading_slug: slug.map(copy_text).transpose()?, qualified_name: qualified.map(QualifiedSymbolName::try_to_owned).transpose().map_err(symbol_query_error)?,
        evidence, level: work.options.mode.realized() };
    query.metadata_bytes += bytes;
    candidate.structure_rows.push(row);
    candidate.hits.push(AtlasSearchHit { id: candidate.hits.len() as u64 + 1,
        file, revision, node, original_range: selected, source_slot: candidate.files.len() });
    Ok(true)
}
fn symbol_query_error(error: SymbolError) -> AtlasSearchError {
    match error {
        SymbolError::Canceled => AtlasSearchError::Canceled,
        SymbolError::ResourceDenied => AppError::Admission.into(),
        SymbolError::InvalidLimits => AtlasSearchError::InvalidLimits,
        _ => AtlasSearchError::WrongAtlas,
    }
}
fn is_markdown(path: &[u8]) -> bool {
    let basename = path.rsplit(|&byte| byte == b'/').next().unwrap_or(path);
    let Some(dot) = basename.iter().rposition(|&byte| byte == b'.') else { return false; };
    let extension = &basename[dot + 1..];
    [b"md".as_slice(), b"markdown", b"mdown", b"mkd"].iter().any(|suffix| extension.eq_ignore_ascii_case(suffix))
}
fn examine_file(query: &mut Snapshot, work: &mut StructureWork) {
    query.examined += 1;
    if let Some(indexed) = work.indexed.as_mut() { indexed.cursor += 1; }
}
fn update_coverage(atlas: &AtlasSession, query: &mut Snapshot, work: &StructureWork) {
    query.pending = query.eligible_files - query.examined;
    query.source_bytes_read = work.io.bytes; query.read_calls = work.io.calls;
    // Skipped rows and omitted metadata make the retained window truncated,
    // without proving that extraction stopped early. Only a genuine lookahead
    // beyond this window stops bounded non-counting extraction.
    let window = query.structure.as_ref().and_then(|structure| structure.window);
    let window_limited = window.map_or(query.truncated, |window|
        query.matches_seen.saturating_sub(window.result_offset) > work.options.limits.max_matches as u64);
    let stop_on_matches = window_limited && !query.count_all_matches;
    if window.is_some() { query.truncated = query.matches_seen > query.hits.len() as u64; }
    query.stop_reason = if let Some(indexed) = &work.indexed {
        if let Some(usage) = query.index_usage.as_mut() {
            usage.record_structure_work(query.scanned, indexed.scanned_bytes);
        }
        if query.stop_reason == Some(AtlasSearchStop::VerificationByteLimit) {
            query.stop_reason
        } else if stop_on_matches { Some(AtlasSearchStop::MatchLimit) }
        else if indexed.cursor == indexed.files.len() {
            Some(if query.pending == 0 { AtlasSearchStop::AllFilesExamined }
                else if query.pending == indexed.outside_capture_scope { AtlasSearchStop::CaptureScope }
                else { indexed.capture_stop })
        } else { None }
    } else if query.pending == 0 {
        Some(if stop_on_matches { AtlasSearchStop::MatchLimit } else { AtlasSearchStop::AllFilesExamined })
    } else if stop_on_matches {
        // Reaching capacity alone is not evidence of another match. Continue
        // bounded extraction through later negative files until append_row
        // observes a real extra result, just as occurrence mode does.
        Some(AtlasSearchStop::MatchLimit)
    } else if query.examined == work.options.limits.max_files { Some(AtlasSearchStop::FileLimit) }
    else if work.io.bytes >= work.options.limits.max_source_bytes as u64 { Some(AtlasSearchStop::SourceByteLimit) }
    else { None };
    query.complete = query.stop_reason.is_some() && atlas.atlas().discovery_complete()
        && query.scope_region.is_none_or(|region| region.missing == 0) && query.pending == 0 && query.unavailable == 0
        && !stop_on_matches;
}
