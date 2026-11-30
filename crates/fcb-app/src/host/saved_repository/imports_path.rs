#![forbid(unsafe_code)]

//! Ordered evidence for a shortest directed import path in an accepted saved
//! inventory. Every hop selects an original occurrence; the shared graph
//! projection supplies the path, and no archive payload is loaded here.

use super::*;
use fcb::search::imports::graph::{ImportPathWitness, IMPORT_PATH_POLICY};

impl SavedRepositorySession {
    /// Return a bounded page of the shortest captured import witness from one
    /// saved member to another. Endpoints and page offsets are zero-based.
    /// Hop order is authoritative; original occurrence IDs can decrease.
    ///
    /// Equal endpoints produce a zero-hop path. A missing route is qualified
    /// by the accepted inventory's extraction coverage and omitted targets.
    /// Cancellation and invalid requests leave accepted imports unchanged.
    pub fn import_path(&mut self, generation: u64, source_member: usize, target_member: usize,
        start: usize, limit: usize, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, SavedImportError> {
        check(&mut canceled)?;
        self.accepted_imports(generation)?;
        if source_member >= self.archive.directory().len()
            || target_member >= self.archive.directory().len()
            || !(1..=MAX_SAVED_PAGE).contains(&limit) {
            return Err(SavedImportError::InvalidLimits);
        }
        let source_id = member_id(source_member)?;
        let target_id = member_id(target_member)?;
        let [allocation] = self.allocations()?;
        let _lease = self.budget.try_reserve_managed(self.owner(), allocation,
            ByteLength::new(IMPORT_GRAPH_MAX_BYTES as u64)).map_err(|_| AppError::Admission)?;
        let (path, ordinals, omitted) = {
            let index = self.accepted_imports(generation)?;
            let mut edges = Vec::new();
            let mut ordinals = Vec::new();
            edges.try_reserve_exact(index.links.len()).map_err(|_| AppError::Admission)?;
            ordinals.try_reserve_exact(index.links.len()).map_err(|_| AppError::Admission)?;
            if edges.capacity() > index.links.len() || ordinals.capacity() > index.links.len() {
                return Err(AppError::Admission.into());
            }
            for (ordinal, link) in index.links.iter().enumerate() {
                check(&mut canceled)?;
                if let Some(target) = link.target.filter(|_| link.resolution == Resolution::Captured) {
                    edges.push((link.source.file.get(), target.file.get()));
                    ordinals.push(ordinal);
                }
            }
            let omitted = index.links.len() - edges.len();
            let path = ImportPathWitness::build(source_id, target_id, &edges, &mut canceled)?;
            (path, ordinals, omitted)
        };
        let count = path.hop_count().unwrap_or(0);
        if start > count { return Err(SavedImportError::InvalidLimits); }
        let mut out = self.output("imports-path")?;
        let index = self.accepted_imports(generation)?;
        import_summary(&mut out, index)?;
        out.literal(",\"retained_source_payload_bytes\":\"0\",\"direction\":\"path\",\"path_policy\":")?;
        out.quoted(IMPORT_PATH_POLICY)?;
        out.literal(",\"graph_projection\":\"captured-import-candidates-v1\"")?;
        for (key, value) in [("graph_nodes", path.node_count() as u64),
            ("graph_edges", path.edge_count() as u64), ("graph_omitted_links", omitted as u64),
            ("path_source_member", source_member as u64), ("path_target_member", target_member as u64),
            ("path_source_file_id", source_id), ("path_target_file_id", target_id)] {
            out.literal(",")?; out.quoted(key)?; out.literal(":")?; out.integer(value)?;
        }
        for (key, member) in [("path_source_path", source_member), ("path_target_path", target_member)] {
            let member = self.archive.directory().member(member).ok_or(SavedImportError::MissingImport)?;
            out.literal(",")?; out.quoted(key)?; out.literal(":")?;
            out.path(&RawPath::from_bytes(member.path).to_path_buf())?;
        }
        out.literal(",\"path_found\":")?; out.boolean(path.found())?;
        out.literal(",\"path_hops\":")?; optional(&mut out, path.hop_count().map(|n| n as u64))?;
        for (key, value) in [("offset", start), ("limit", limit), ("matching_links", count)] {
            out.literal(",")?; out.quoted(key)?; out.literal(":")?; out.integer(value as u64)?;
        }
        out.literal(",\"links\":[")?;
        let mut emitted = 0;
        for occurrence in path.occurrences().iter().skip(start).take(limit) {
            check(&mut canceled)?;
            let ordinal = *ordinals.get(*occurrence).ok_or(ImportError::InvalidEvidence)?;
            let link = index.links.get(ordinal).ok_or(ImportError::InvalidEvidence)?;
            let checkpoint = out.checkpoint();
            let encoded = (|| {
                if emitted != 0 { out.literal(",")?; }
                self.encode_import(&mut out, ordinal as u64 + 1, link, None)?;
                if out.remaining_bytes() < 128 { return Err(SavedImportError::from(OutputError::Limit)); }
                Ok(())
            })();
            match encoded {
                Ok(()) => emitted += 1,
                Err(SavedImportError::Saved(SavedRepositoryError::App(AppError::Output(OutputError::Limit))))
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
