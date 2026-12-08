#![forbid(unsafe_code)]

//! Documentation links and reverse backlinks in one closed saved manifest.
//! The upstream Markdown parser supplies destination semantics. Evidence is
//! the WHOLE original Markdown capture, because the pinned upstream block-span
//! collector is not reliable for every AST shape. The archive alone supplies
//! membership and source identity.
//! No live path, network URL, package resolver or inferred source grant is used.
//! One source member is resident during extraction; the accepted index owns
//! bounded metadata only. Publication preserves the old index on failure.

use std::mem::size_of;
use fcb::ByteRange;
use fcb::document::links::{CapturedDocumentLinks, DocumentLinkError,
    MAX_DOCUMENT_LINK_DESTINATION_BYTES, MAX_DOCUMENT_LINK_SOURCE_BYTES,
    MAX_DOCUMENT_LINKS, resolve_document_destination};
use fcb::search::CaptureRequest;
use fcb::search::imports::graph::{ImportGraphError, ImportGraphFilter as LinkGraphFilter,
    ImportGraphMode as LinkGraphMode, IMPORT_GRAPH_MAX_BYTES};
use crate::host::document_fragment::markdown;
use super::{ArenaOwnerId, AppError, ByteLength, FileId, HostResponse, Output,
    OutputError, PagedCapture, PagedMemberData, PagedSearchError, QueryGeneration,
    RawPath, ReaderSession, ReaderSessionError, ResourceLease, SavedRepositoryError,
    SavedRepositorySession, Sha256Digest, SourceRevision, MAX_SAVED_PAGE, check, copy_text, optional};

mod fragments;
mod path;
pub(super) use fragments::FragmentResolution;
use fragments::{encode_fragment, prepare_fragment};

pub const MAX_SAVED_RELATIONSHIPS: usize = MAX_DOCUMENT_LINKS;
pub const MAX_RELATIONSHIP_SOURCE_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RelationshipDirection { All, Outgoing, Incoming, Dependencies, Dependents, Cycle }
impl RelationshipDirection {
    pub const fn name(self) -> &'static str {
        match self { Self::All => "all", Self::Outgoing => "outgoing", Self::Incoming => "incoming",
            Self::Dependencies => "dependencies", Self::Dependents => "dependents", Self::Cycle => "cycle" }
    }
    const fn graph_mode(self) -> Option<LinkGraphMode> {
        match self { Self::Dependencies => Some(LinkGraphMode::Dependencies),
            Self::Dependents => Some(LinkGraphMode::Dependents), Self::Cycle => Some(LinkGraphMode::Cycle),
            _ => None }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RelationshipSide { Evidence, Target }
impl RelationshipSide {
    pub const fn name(self) -> &'static str { match self { Self::Evidence => "evidence", Self::Target => "target" } }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SavedRelationshipError {
    Saved(SavedRepositoryError), Document(DocumentLinkError), Graph(ImportGraphError), InvalidLimits,
    MissingRelationships, StaleGeneration, MissingLink, UnresolvedTarget,
    TargetUnavailable, OwnerMismatch,
}
impl std::fmt::Display for SavedRelationshipError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Saved(error) => write!(f, "{error}"), Self::Document(error) => write!(f, "{error}"),
            Self::Graph(error) => write!(f, "{error}"),
            Self::InvalidLimits => f.write_str("SAVED_RELATIONSHIP_INVALID_LIMITS"),
            Self::MissingRelationships => f.write_str("SAVED_RELATIONSHIP_NOT_PREPARED"),
            Self::StaleGeneration => f.write_str("SAVED_RELATIONSHIP_STALE_GENERATION"),
            Self::MissingLink => f.write_str("SAVED_RELATIONSHIP_NOT_FOUND"),
            Self::UnresolvedTarget => f.write_str("SAVED_RELATIONSHIP_TARGET_UNRESOLVED"),
            Self::TargetUnavailable => f.write_str("SAVED_RELATIONSHIP_TARGET_UNAVAILABLE"),
            Self::OwnerMismatch => f.write_str("SAVED_RELATIONSHIP_OWNER_MISMATCH"),
        }
    }
}
impl std::error::Error for SavedRelationshipError {}
impl From<SavedRepositoryError> for SavedRelationshipError { fn from(e: SavedRepositoryError) -> Self { Self::Saved(e) } }
impl From<DocumentLinkError> for SavedRelationshipError { fn from(e: DocumentLinkError) -> Self { Self::Document(e) } }
impl From<ImportGraphError> for SavedRelationshipError { fn from(e: ImportGraphError) -> Self { Self::Graph(e) } }
impl From<OutputError> for SavedRelationshipError { fn from(e: OutputError) -> Self { Self::Saved(e.into()) } }
impl From<AppError> for SavedRelationshipError { fn from(e: AppError) -> Self { Self::Saved(e.into()) } }
impl From<PagedSearchError> for SavedRelationshipError { fn from(e: PagedSearchError) -> Self { Self::Saved(e.into()) } }
impl From<ReaderSessionError> for SavedRelationshipError { fn from(e: ReaderSessionError) -> Self { Self::Saved(e.into()) } }
impl SavedRelationshipError {
    pub fn is_canceled(self) -> bool {
        match self { Self::Saved(e) => e.is_canceled(),
            Self::Document(DocumentLinkError::Canceled) | Self::Graph(ImportGraphError::Canceled) => true, _ => false }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Resolution { Captured, Unavailable, Missing, External, Unresolved }
impl Resolution {
    const fn name(self) -> &'static str {
        match self { Self::Captured => "captured", Self::Unavailable => "unavailable",
            Self::Missing => "missing", Self::External => "external", Self::Unresolved => "unresolved" }
    }
}
struct Link {
    source_member: usize, source_link_id: u64, block_index: usize,
    evidence: ByteRange, source_digest: Sha256Digest, destination: String,
    resolution: Resolution, target_member: Option<usize>, target_digest: Option<Sha256Digest>,
    suffix: String, fragment: FragmentResolution, fragment_slug: Option<String>, _text_lease: ResourceLease,
}
impl Link {
    fn matches(&self, member: Option<usize>, direction: RelationshipDirection,
        graph: Option<&LinkGraphFilter>) -> bool {
        if let Some(graph) = graph {
            if self.resolution != Resolution::Captured { return false; }
            let Some(target) = self.target_member else { return false; };
            let (Ok(source), Ok(target)) = (member_id(self.source_member), member_id(target)) else { return false; };
            return graph.includes(source, target);
        }
        match (member, direction) {
            (None, RelationshipDirection::All) => true,
            (Some(id), RelationshipDirection::All) => self.source_member == id || self.target_member == Some(id),
            (Some(id), RelationshipDirection::Outgoing) => self.source_member == id,
            (Some(id), RelationshipDirection::Incoming) => self.target_member == Some(id),
            _ => false,
        }
    }
}
pub(super) struct AcceptedRelationships {
    generation: u64, owner: ArenaOwnerId, archive: Sha256Digest, links: Vec<Link>,
    markdown: u64, scanned: u64, unavailable: u64, unsupported: u64,
    source_limited: u64, diagnostic: u64, links_seen: u64, truncated: bool,
    source_bytes: u64, read_calls: u64, complete: bool, _lease: ResourceLease,
}
struct RelationshipGraph { filter: LinkGraphFilter, omitted: usize, _lease: ResourceLease }

/// Internal identity obtained only from an accepted relationship occurrence.
/// A byte-equal member in another repository is not interchangeable authority.
#[derive(Clone, Copy)]
pub(super) struct RelationshipTarget {
    pub member: usize, pub file: FileId, pub revision: SourceRevision,
    pub digest: Sha256Digest, pub selection: Option<ByteRange>, pub fragment: FragmentResolution,
}

impl SavedRepositorySession {
    pub fn relationship_generation(&self) -> Option<u64> {
        self.relationships.as_ref().map(|index| index.generation)
    }

    /// Extract every admitted Markdown member, with a total source-read quota.
    /// Missing/unsupported/oversized members and parser diagnostics are visible
    /// partial coverage; corrupt archive reads and cancellation fail replacement.
    /// Zero source bytes is a valid metadata-only partial probe.
    pub fn prepare_relationships(&mut self, generation: u64, max_links: usize,
        max_source_bytes: u64, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, SavedRelationshipError> {
        relationship_attempt(&mut self.last_relationship_attempt, generation)?;
        check(&mut canceled)?;
        if !(1..=MAX_SAVED_RELATIONSHIPS).contains(&max_links)
            || max_source_bytes > MAX_RELATIONSHIP_SOURCE_BYTES { return Err(SavedRelationshipError::InvalidLimits); }
        let owner = self.owner();
        let qgen = QueryGeneration::new(owner, generation).map_err(|_| SavedRelationshipError::StaleGeneration)?;
        let [index_id] = self.allocations()?;
        let charge = max_links.checked_mul(size_of::<Link>())
            .and_then(|n| n.checked_add(size_of::<AcceptedRelationships>() + 4096)).ok_or(AppError::Admission)?;
        let lease = self.budget.try_reserve_managed(owner, index_id, ByteLength::new(charge as u64))
            .map_err(|_| AppError::Admission)?;
        let mut links = Vec::new(); links.try_reserve_exact(max_links).map_err(|_| AppError::Admission)?;
        if links.capacity() > max_links { return Err(AppError::Admission.into()); }
        let mut candidate = AcceptedRelationships { generation, owner, archive: self.archive_digest(), links,
            markdown: 0, scanned: 0, unavailable: 0, unsupported: 0, source_limited: 0,
            diagnostic: 0, links_seen: 0, truncated: false, source_bytes: 0, read_calls: 0,
            complete: false, _lease: lease };
        let before = self.archive.load_stats();
        let mut admitted_source_bytes = 0u64;
        for ordinal in 0..self.archive.directory().len() {
            check(&mut canceled)?;
            let member = self.archive.directory().member(ordinal).ok_or(SavedRelationshipError::MissingLink)?;
            if !markdown(member.path) { continue; }
            candidate.markdown += 1;
            let (length, digest) = match member.data {
                PagedMemberData::Captured { byte_length, digest, .. } => (byte_length, digest),
                PagedMemberData::Unavailable(_) => { candidate.unavailable += 1; continue; }
            };
            if length > MAX_DOCUMENT_LINK_SOURCE_BYTES
                || length as u64 > max_source_bytes.saturating_sub(admitted_source_bytes) {
                candidate.source_limited += 1; continue;
            }
            // FMD treats backslashes as separators in source paths. A raw FCBS
            // member can instead contain a literal backslash, so this adapter
            // refuses that context rather than silently changing its meaning.
            if !std::str::from_utf8(member.path).is_ok_and(valid_source_path) {
                candidate.unsupported += 1; continue;
            }
            let path_len = member.path.len();
            let [load_id, pin_id, document_id, path_id] = self.allocations()?;
            // This transient envelope admits upstream path resolution scratch,
            // which may include a long parent path; it is released per source.
            let path_charge = path_len.checked_mul(16).and_then(|n| n.checked_add(
                16 * MAX_DOCUMENT_LINK_DESTINATION_BYTES + 4096)).ok_or(AppError::Admission)?;
            let _path_lease = self.budget.try_reserve_managed(owner, path_id, ByteLength::new(path_charge as u64))
                .map_err(|_| AppError::Admission)?;
            let path = copy_text(std::str::from_utf8(self.archive.directory().member(ordinal)
                .ok_or(SavedRelationshipError::MissingLink)?.path).map_err(|_| AppError::InvalidRange)?)?;
            let value = member_id(ordinal)?;
            let file = FileId::new(owner, value).map_err(|_| SavedRepositoryError::IdentityExhausted)?;
            let revision = SourceRevision::new(owner, value).map_err(|_| SavedRepositoryError::IdentityExhausted)?;
            admitted_source_bytes += length as u64;
            let capture = PagedCapture::load(&mut self.archive, ordinal, file, revision,
                &self.budget, [load_id, pin_id], &mut canceled)?;
            let request = CaptureRequest::new(file, revision).map_err(|_| AppError::InvalidRange)?;
            let document = match CapturedDocumentLinks::build(capture.bytes(), request, qgen,
                max_links - candidate.links.len(), &self.budget, document_id, &mut canceled) {
                Ok(document) => document,
                Err(DocumentLinkError::SourceLimit) => { candidate.source_limited += 1; continue; }
                Err(DocumentLinkError::InvalidUtf8 | DocumentLinkError::InvalidEvidence
                    | DocumentLinkError::ComplexityLimit) => { candidate.unsupported += 1; continue; }
                Err(error) => return Err(error.into()),
            };
            candidate.scanned += 1;
            if document.diagnostics() > 0 { candidate.diagnostic += 1; }
            candidate.links_seen += document.links_seen();
            candidate.truncated |= document.truncated();
            for link in document.links() {
                check(&mut canceled)?;
                let [text_id] = self.allocations()?;
                let charge = link.destination().len().checked_mul(4).and_then(|n| n.checked_add(512))
                    .ok_or(AppError::Admission)?;
                let text_lease = self.budget.try_reserve_managed(owner, text_id, ByteLength::new(charge as u64))
                    .map_err(|_| AppError::Admission)?;
                let destination = copy_text(link.destination())?;
                let (resolution, target_member, target_digest, suffix) = self.resolve_relationship(&path, ordinal, &destination)?;
                if suffix.capacity() > destination.len() { return Err(AppError::Admission.into()); }
                let (fragment, fragment_slug) = prepare_fragment(resolution, &suffix)?;
                candidate.links.push(Link { source_member: ordinal, source_link_id: link.id(),
                    block_index: link.block_index(), evidence: link.original_document_range(),
                    source_digest: digest, destination, resolution, target_member, target_digest,
                    suffix, fragment, fragment_slug, _text_lease: text_lease });
            }
        }
        self.qualify_relationship_fragments(&mut candidate, max_source_bytes, &mut admitted_source_bytes, &mut canceled)?;
        let after = self.archive.load_stats();
        candidate.source_bytes = after.bytes_read - before.bytes_read;
        candidate.read_calls = after.read_calls - before.read_calls;
        candidate.complete = self.archive.directory().discovery_complete()
            && candidate.scanned == candidate.markdown && candidate.diagnostic == 0 && !candidate.truncated;
        let mut out = self.output("relationships-prepare")?;
        self.encode_relationship_page(&mut out, &candidate, None, RelationshipDirection::All,
            0, 64.min(MAX_SAVED_PAGE), None, &mut canceled)?;
        let response = self.finish(out, !candidate.complete, &mut canceled)?;
        self.relationships = Some(candidate);
        Ok(response)
    }

    /// Paginates filtered occurrence identities without rereading or reparsing.
    /// All+member includes either endpoint. Incoming/outgoing require a member;
    /// transitive modes require a captured member and follow captured links only.
    pub fn relationship_page(&mut self, generation: u64, member: Option<usize>,
        direction: RelationshipDirection, start: usize, limit: usize,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, SavedRelationshipError> {
        check(&mut canceled)?;
        self.accepted_relationships(generation)?;
        if member.is_some_and(|id| id >= self.archive.directory().len())
            || (member.is_none() && direction != RelationshipDirection::All)
            || !(1..=MAX_SAVED_PAGE).contains(&limit) { return Err(SavedRelationshipError::InvalidLimits); }
        let graph = self.relationship_graph(generation, member, direction, &mut canceled)?;
        let mut out = self.output("relationships")?;
        let index = self.accepted_relationships(generation)?;
        self.encode_relationship_page(&mut out, index, member, direction, start, limit, graph.as_ref(), &mut canceled)?;
        let partial = !index.complete;
        Ok(self.finish(out, partial, &mut canceled)?)
    }

    /// The archive's accepted link table supplies endpoint authority. The
    /// shared fnx adapter computes topology without rereading source payloads.
    fn relationship_graph(&mut self, generation: u64, member: Option<usize>, direction: RelationshipDirection,
        canceled: &mut impl FnMut() -> bool) -> Result<Option<RelationshipGraph>, SavedRelationshipError> {
        let Some(mode) = direction.graph_mode() else { return Ok(None); };
        let root = self.captured_relationship_member(member.ok_or(SavedRelationshipError::InvalidLimits)?)?;
        let [allocation] = self.allocations()?;
        let lease = self.budget.try_reserve_managed(self.owner(), allocation,
            ByteLength::new(IMPORT_GRAPH_MAX_BYTES as u64)).map_err(|_| AppError::Admission)?;
        let index = self.accepted_relationships(generation)?;
        let (edges, _) = captured_edges(index, canceled)?;
        let omitted = index.links.len() - edges.len();
        let filter = LinkGraphFilter::build(root, &edges, mode, &mut *canceled)?;
        Ok(Some(RelationshipGraph { filter, omitted, _lease: lease }))
    }

    /// A saved catalog entry without payload is not a captured graph vertex,
    /// including when a path request names it as both endpoints.
    fn captured_relationship_member(&self, member: usize) -> Result<u64, SavedRelationshipError> {
        let entry = self.archive.directory().member(member).ok_or(SavedRelationshipError::InvalidLimits)?;
        if !matches!(entry.data, PagedMemberData::Captured { .. }) {
            return Err(SavedRelationshipError::TargetUnavailable);
        }
        member_id(member)
    }

    pub fn clear_relationships(&mut self, generation: u64, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, SavedRelationshipError> {
        relationship_attempt(&mut self.last_relationship_attempt, generation)?;
        check(&mut canceled)?;
        let mut out = self.output("relationships-clear")?;
        out.literal(",\"accepted_relationship_generation\":null,\"retained_links\":\"0\"}\n")?;
        let response = self.finish(out, false, &mut canceled)?;
        self.relationships = None;
        Ok(response)
    }

    pub fn open_relationship_reader(&mut self, owner: ArenaOwnerId, generation: u64,
        link_id: u64, side: RelationshipSide, mut canceled: impl FnMut() -> bool)
        -> Result<(ReaderSession, HostResponse), SavedRelationshipError> {
        if owner == self.owner() { return Err(SavedRelationshipError::OwnerMismatch); }
        check(&mut canceled)?;
        let target = self.relationship_target(generation, link_id, side)?;
        let before = self.archive.load_stats();
        let capture = self.load_relationship_target(target, &mut canceled)?;
        let member = self.archive.directory().member(target.member).ok_or(SavedRelationshipError::MissingLink)?;
        let label = RawPath::from_bytes(member.path).to_path_buf();
        let mut reader = ReaderSession::from_bytes(owner, &label, capture.bytes(), &mut canceled)?;
        let info = reader.info(&mut canceled)?;
        let offset = target.selection.map_or(0, |range| range.start().get());
        let window = reader.read_window(offset.saturating_sub(128), 16 * 1024, &mut canceled)?;
        let after = self.archive.load_stats();
        let mut out = self.output("relationships-open-reader")?;
        out.literal(",\"relationship_generation\":")?; out.integer(generation)?;
        out.literal(",\"link_id\":")?; out.integer(link_id)?;
        out.literal(",\"side\":")?; out.quoted(side.name())?;
        out.literal(",\"member\":")?; out.integer(target.member as u64)?;
        out.literal(",\"file_id\":")?; out.integer(target.file.get())?;
        out.literal(",\"source_revision\":")?; out.integer(target.revision.get())?;
        out.literal(",\"source_digest\":")?; out.quoted(&target.digest.to_hex())?;
        out.literal(",\"source_observation\":\"verified-saved-member\",\"live_source_reopened\":false,\"offset\":")?;
        out.integer(offset)?;
        out.literal(",\"selection\":")?;
        match target.selection { Some(range) => out.range(range)?, None => out.literal("null")? }
        out.literal(",\"evidence_precision\":\"whole-captured-markdown-document\"")?;
        let link = &self.accepted_relationships(generation)?.links[(link_id - 1) as usize];
        encode_fragment(&mut out, link)?;
        out.literal(",\"member_bytes_read\":")?; out.integer(after.bytes_read - before.bytes_read)?;
        out.literal(",\"member_read_calls\":")?; out.integer(after.read_calls - before.read_calls)?;
        out.literal(",\"reader\":")?; out.literal(info.as_str().trim_end())?;
        out.literal(",\"window\":")?; out.literal(window.as_str().trim_end())?;
        out.literal("}\n")?;
        let response = self.finish(out, false, &mut canceled)?;
        Ok((reader, response))
    }

    fn accepted_relationships(&self, generation: u64) -> Result<&AcceptedRelationships, SavedRelationshipError> {
        let index = self.relationships.as_ref().ok_or(SavedRelationshipError::MissingRelationships)?;
        if index.owner != self.owner() || index.archive != self.archive_digest() || index.generation != generation {
            return Err(SavedRelationshipError::StaleGeneration);
        }
        Ok(index)
    }
    pub(super) fn relationship_target(&self, generation: u64, id: u64, side: RelationshipSide)
        -> Result<RelationshipTarget, SavedRelationshipError> {
        let position = id.checked_sub(1).and_then(|n| usize::try_from(n).ok()).ok_or(SavedRelationshipError::MissingLink)?;
        let link = self.accepted_relationships(generation)?.links.get(position).ok_or(SavedRelationshipError::MissingLink)?;
        let (member, digest, selection) = match side {
            RelationshipSide::Evidence => (link.source_member, link.source_digest, Some(link.evidence)),
            RelationshipSide::Target => match link.resolution {
                Resolution::Captured => (link.target_member.ok_or(SavedRelationshipError::UnresolvedTarget)?,
                    link.target_digest.ok_or(SavedRelationshipError::UnresolvedTarget)?, link.fragment.range()),
                Resolution::Unavailable => return Err(SavedRelationshipError::TargetUnavailable),
                _ => return Err(SavedRelationshipError::UnresolvedTarget),
            },
        };
        let value = member_id(member)?;
        let file = FileId::new(self.owner(), value).map_err(|_| SavedRepositoryError::IdentityExhausted)?;
        let revision = SourceRevision::new(self.owner(), value).map_err(|_| SavedRepositoryError::IdentityExhausted)?;
        Ok(RelationshipTarget { member, file, revision, digest, selection, fragment: link.fragment })
    }
    pub(super) fn load_relationship_target(&mut self, target: RelationshipTarget,
        canceled: &mut impl FnMut() -> bool) -> Result<PagedCapture, SavedRelationshipError> {
        check(canceled)?;
        let ids = self.allocations()?;
        let capture = PagedCapture::load(&mut self.archive, target.member, target.file, target.revision,
            &self.budget, ids, &mut *canceled)?;
        if capture.source_digest() != target.digest { return Err(PagedSearchError::InvalidHit.into()); }
        if let Some(range) = target.selection {
            let (start, end) = range.as_usize_bounds().map_err(|_| AppError::InvalidRange)?;
            capture.bytes().get(start..end).ok_or(AppError::InvalidRange)?;
        }
        Ok(capture)
    }

    fn resolve_relationship(&self, source_path: &str, source_member: usize, destination: &str)
        -> Result<(Resolution, Option<usize>, Option<Sha256Digest>, String), SavedRelationshipError> {
        let trimmed = destination.trim();
        let (member, suffix) = if trimmed.starts_with('#') || trimmed.starts_with('?') {
            (Some(source_member), copy_text(trimmed)?)
        } else if let Some((path, suffix)) = resolve_document_destination(source_path, destination) {
            (self.archive.directory().find_path(path.as_bytes()), suffix)
        } else {
            return Ok((if external(trimmed) { Resolution::External } else { Resolution::Unresolved },
                None, None, String::new()));
        };
        let Some(ordinal) = member else { return Ok((Resolution::Missing, None, None, suffix)); };
        let entry = self.archive.directory().member(ordinal).ok_or(SavedRelationshipError::MissingLink)?;
        Ok(match entry.data {
            PagedMemberData::Captured { digest, .. } => (Resolution::Captured, Some(ordinal), Some(digest), suffix),
            PagedMemberData::Unavailable(_) => (Resolution::Unavailable, Some(ordinal), None, suffix),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn encode_relationship_page(&self, out: &mut Output, index: &AcceptedRelationships,
        member: Option<usize>, direction: RelationshipDirection, start: usize, limit: usize,
        graph: Option<&RelationshipGraph>,
        canceled: &mut impl FnMut() -> bool) -> Result<(), SavedRelationshipError> {
        let filter = graph.map(|graph| &graph.filter);
        let count = index.links.iter().filter(|link| link.matches(member, direction, filter)).count();
        if start > count { return Err(SavedRelationshipError::InvalidLimits); }
        relationship_summary(out, index)?;
        for (key, value) in [("offset", start as u64), ("limit", limit as u64), ("matching_links", count as u64)] {
            out.literal(",")?; out.quoted(key)?; out.literal(":")?; out.integer(value)?;
        }
        out.literal(",\"retained_source_payload_bytes\":\"0\",\"direction\":")?; out.quoted(direction.name())?;
        out.literal(",\"filter_member\":")?; optional(out, member.map(|n| n as u64))?;
        if let Some(graph) = graph {
            out.literal(",\"graph_projection\":\"captured-document-links-v1\"")?;
            for (key, value) in [("graph_nodes", graph.filter.node_count()), ("graph_edges", graph.filter.edge_count()),
                ("graph_omitted_links", graph.omitted), ("graph_reachable_files", graph.filter.reachable_files())] {
                out.literal(",")?; out.quoted(key)?; out.literal(":")?; out.integer(value as u64)?;
            }
            out.literal(",\"graph_has_cycle\":")?; out.boolean(graph.filter.has_cycle())?;
        }
        out.literal(",\"links\":[")?;
        let mut emitted = 0usize;
        for (id, link) in index.links.iter().enumerate()
            .filter(|(_, link)| link.matches(member, direction, filter)).skip(start).take(limit) {
            check(canceled)?;
            let checkpoint = out.checkpoint();
            let encoded = (|| {
                if emitted != 0 { out.literal(",")?; }
                self.encode_relationship(out, id as u64 + 1, link, filter)?;
                if out.remaining_bytes() < 128 { return Err(SavedRelationshipError::from(OutputError::Limit)); }
                Ok(())
            })();
            match encoded {
                Ok(()) => emitted += 1,
                Err(SavedRelationshipError::Saved(SavedRepositoryError::App(AppError::Output(OutputError::Limit))))
                    if emitted > 0 => { out.restore(checkpoint)?; break; }
                Err(error) => return Err(error),
            }
        }
        let next = start.checked_add(emitted).ok_or(AppError::Admission)?;
        out.literal("],\"next_offset\":")?; optional(out, (next < count).then_some(next as u64))?;
        out.literal("}\n")?;
        Ok(())
    }
    fn encode_relationship(&self, out: &mut Output, id: u64, link: &Link,
        graph: Option<&LinkGraphFilter>) -> Result<(), SavedRelationshipError> {
        let source = self.archive.directory().member(link.source_member).ok_or(SavedRelationshipError::MissingLink)?;
        out.literal("{\"link_id\":")?; out.integer(id)?;
        out.literal(",\"source_member\":")?; out.integer(link.source_member as u64)?;
        out.literal(",\"source_file_id\":")?; out.integer(member_id(link.source_member)?)?;
        out.literal(",\"source_revision\":")?; out.integer(member_id(link.source_member)?)?;
        out.literal(",\"source_digest\":")?; out.quoted(&link.source_digest.to_hex())?;
        out.literal(",\"source_path\":")?; out.path(&RawPath::from_bytes(source.path).to_path_buf())?;
        out.literal(",\"evidence_range\":")?; out.range(link.evidence)?;
        out.literal(",\"block_index\":")?; out.integer(link.block_index as u64)?;
        out.literal(",\"source_link_id\":")?; out.integer(link.source_link_id)?;
        out.literal(",\"destination\":")?; out.quoted(&link.destination)?;
        out.literal(",\"resolution\":")?; out.quoted(link.resolution.name())?;
        out.literal(",\"target_member\":")?; optional(out, link.target_member.map(|n| n as u64))?;
        out.literal(",\"target_path\":")?;
        if let Some(ordinal) = link.target_member {
            let target = self.archive.directory().member(ordinal).ok_or(SavedRelationshipError::MissingLink)?;
            out.path(&RawPath::from_bytes(target.path).to_path_buf())?;
        } else { out.literal("null")?; }
        out.literal(",\"target_suffix\":")?; out.quoted(&link.suffix)?;
        encode_fragment(out, link)?;
        if let Some(graph) = graph {
            let depth = graph.source_depth(member_id(link.source_member)?).ok_or(ImportGraphError::InvalidNode)?;
            out.literal(",\"graph_depth\":")?; out.integer(depth as u64)?;
        }
        out.literal("}")?;
        Ok(())
    }
}

fn relationship_summary(out: &mut Output, index: &AcceptedRelationships) -> Result<(), SavedRelationshipError> {
    out.literal(",\"relationship_generation\":")?; out.integer(index.generation)?;
    out.literal(",\"projection\":\"markdown-document-links\",\"evidence_precision\":\"whole-captured-markdown-document\",\"resolver\":\"fmd-exact-member-v1\",\"extractor\":\"franken-markdown-d6fbd1d5/document-evidence-v1\",\"completeness_scope\":\"parsed-document-links-in-saved-manifest\",\"relationships_complete\":")?;
    out.boolean(index.complete)?;
    out.literal(",\"truncated\":")?; out.boolean(index.truncated)?;
    for (key, value) in [("markdown_members", index.markdown), ("scanned_markdown_members", index.scanned),
        ("unavailable_markdown_members", index.unavailable), ("unsupported_markdown_members", index.unsupported),
        ("source_limited_members", index.source_limited), ("diagnostic_markdown_members", index.diagnostic),
        ("retained_links", index.links.len() as u64), ("links_seen", index.links_seen),
        ("member_bytes_read", index.source_bytes), ("member_read_calls", index.read_calls)] {
        out.literal(",")?; out.quoted(key)?; out.literal(":")?; out.integer(value)?;
    }
    Ok(())
}

/// Each projected pair retains its original occurrence ordinal. Parallel links
/// may collapse in topology, but never in the evidence table or its pagination.
fn captured_edges(index: &AcceptedRelationships, canceled: &mut impl FnMut() -> bool)
    -> Result<(Vec<(u64, u64)>, Vec<usize>), SavedRelationshipError> {
    let mut edges = Vec::new();
    let mut ordinals = Vec::new();
    edges.try_reserve_exact(index.links.len()).map_err(|_| AppError::Admission)?;
    ordinals.try_reserve_exact(index.links.len()).map_err(|_| AppError::Admission)?;
    if edges.capacity() > index.links.len() || ordinals.capacity() > index.links.len() {
        return Err(AppError::Admission.into());
    }
    for (ordinal, link) in index.links.iter().enumerate() {
        check(canceled)?;
        if link.resolution == Resolution::Captured {
            let target = link.target_member.ok_or(SavedRelationshipError::UnresolvedTarget)?;
            if link.target_digest.is_none() { return Err(SavedRelationshipError::UnresolvedTarget); }
            edges.push((member_id(link.source_member)?, member_id(target)?));
            ordinals.push(ordinal);
        }
    }
    Ok((edges, ordinals))
}

fn relationship_attempt(last: &mut u64, next: u64) -> Result<(), SavedRelationshipError> {
    if next == 0 || next <= *last { return Err(SavedRelationshipError::StaleGeneration); }
    *last = next; Ok(())
}
fn member_id(ordinal: usize) -> Result<u64, SavedRelationshipError> {
    u64::try_from(ordinal).ok().and_then(|n| n.checked_add(1))
        .ok_or(SavedRepositoryError::IdentityExhausted.into())
}
fn valid_source_path(path: &str) -> bool {
    !path.is_empty() && path.len() <= 16_384 && !path.contains('\\')
        && !path.chars().any(char::is_control) && !external(path)
}
fn external(destination: &str) -> bool {
    destination.starts_with("//") || destination.split_once(':').is_some_and(|(scheme, _)| {
        scheme.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
            && scheme.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    })
}
