#![forbid(unsafe_code)]

//! Shortest directed documentation paths through one accepted saved inventory.
//! The graph kernel selects a first original link occurrence for each hop; the
//! archive and existing reader handoff retain all source and target authority.

use super::*;
use fcb::search::imports::graph::{ImportPathWitness, IMPORT_PATH_POLICY};

impl SavedRepositorySession {
    /// Page a minimum-hop documentation path between two captured members.
    /// Member and hop offsets are zero-based. Occurrence IDs retain their
    /// original extraction order, which need not be the path's traversal order.
    ///
    /// A zero-hop path requires a captured endpoint. Missing routes remain
    /// qualified by extraction coverage and omitted uncaptured destinations.
    /// No source payload is loaded, and accepted relationships never change.
    pub fn relationship_path(&mut self, generation: u64, source_member: usize, target_member: usize,
        start: usize, limit: usize, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, SavedRelationshipError> {
        check(&mut canceled)?;
        self.accepted_relationships(generation)?;
        if !(1..=MAX_SAVED_PAGE).contains(&limit) { return Err(SavedRelationshipError::InvalidLimits); }
        let source_id = self.captured_relationship_member(source_member)?;
        let target_id = self.captured_relationship_member(target_member)?;
        let [allocation] = self.allocations()?;
        let _lease = self.budget.try_reserve_managed(self.owner(), allocation,
            ByteLength::new(IMPORT_GRAPH_MAX_BYTES as u64)).map_err(|_| AppError::Admission)?;
        let (path, ordinals, omitted) = {
            let index = self.accepted_relationships(generation)?;
            let (edges, ordinals) = captured_edges(index, &mut canceled)?;
            let omitted = index.links.len() - edges.len();
            let path = ImportPathWitness::build(source_id, target_id, &edges, &mut canceled)?;
            (path, ordinals, omitted)
        };
        let count = path.hop_count().unwrap_or(0);
        if start > count { return Err(SavedRelationshipError::InvalidLimits); }
        let mut out = self.output("relationships-path")?;
        let index = self.accepted_relationships(generation)?;
        relationship_summary(&mut out, index)?;
        out.literal(",\"retained_source_payload_bytes\":\"0\",\"direction\":\"path\",\"path_policy\":")?;
        out.quoted(IMPORT_PATH_POLICY)?;
        out.literal(",\"graph_projection\":\"captured-document-links-v1\"")?;
        for (key, value) in [("graph_nodes", path.node_count() as u64),
            ("graph_edges", path.edge_count() as u64), ("graph_omitted_links", omitted as u64),
            ("path_source_member", source_member as u64), ("path_target_member", target_member as u64),
            ("path_source_file_id", source_id), ("path_target_file_id", target_id)] {
            out.literal(",")?; out.quoted(key)?; out.literal(":")?; out.integer(value)?;
        }
        for (key, member) in [("path_source_path", source_member), ("path_target_path", target_member)] {
            let member = self.archive.directory().member(member).ok_or(SavedRelationshipError::MissingLink)?;
            out.literal(",")?; out.quoted(key)?; out.literal(":")?;
            out.path(&RawPath::from_bytes(member.path).to_path_buf())?;
        }
        out.literal(",\"path_found\":")?; out.boolean(path.found())?;
        out.literal(",\"path_hops\":")?; optional(&mut out, path.hop_count().map(|n| n as u64))?;
        for (key, value) in [("offset", start), ("limit", limit), ("matching_links", count)] {
            out.literal(",")?; out.quoted(key)?; out.literal(":")?; out.integer(value as u64)?;
        }
        out.literal(",\"links\":[")?;
        let mut emitted = 0usize;
        for (step, &occurrence) in path.occurrences().iter().enumerate().skip(start).take(limit) {
            check(&mut canceled)?;
            let ordinal = *ordinals.get(occurrence).ok_or(ImportGraphError::InvalidNode)?;
            let link = index.links.get(ordinal).ok_or(ImportGraphError::InvalidNode)?;
            let source = member_id(link.source_member)?;
            let target = member_id(link.target_member.ok_or(ImportGraphError::InvalidNode)?)?;
            if path.nodes().get(step).copied() != Some(source)
                || path.nodes().get(step + 1).copied() != Some(target) {
                return Err(ImportGraphError::InvalidNode.into());
            }
            let checkpoint = out.checkpoint();
            let encoded = (|| {
                if emitted != 0 { out.literal(",")?; }
                self.encode_relationship(&mut out, ordinal as u64 + 1, link, None)?;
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
        out.literal("],\"next_offset\":")?; optional(&mut out, (next < count).then_some(next as u64))?;
        out.literal("}\n")?;
        let partial = !index.complete;
        Ok(self.finish(out, partial, &mut canceled)?)
    }
}
