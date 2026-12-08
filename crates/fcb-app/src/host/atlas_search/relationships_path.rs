#![forbid(unsafe_code)]

//! Ordered explanations use the upstream shortest-path witness and original
//! captured Markdown link evidence. Endpoint labels never grant live-file access.

use super::*;

impl RetainedAtlasSearch {
    /// Explain one directed source-to-target relationship using unit document-link
    /// hops. Rows are ordered by hop, with their original occurrence IDs intact.
    /// Both endpoints must retain captured bytes. A same-file query is a zero-hop
    /// path, not evidence of a link cycle.
    pub fn relationships_path(&mut self, atlas: &AtlasSession, generation: u64,
        source_path: &[u8], target_path: &[u8], start: usize, limit: usize,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, AtlasSearchError> {
        self.validate(atlas)?; check(&mut canceled)?;
        if !(1..=MAX_ATLAS_SEARCH_PAGE).contains(&limit) { return Err(AtlasSearchError::InvalidLimits); }
        let source = endpoint(atlas, source_path)?;
        let target = endpoint(atlas, target_path)?;
        let mut out = self.relationship_output(atlas, "links-path")?;
        let allocation = self.next_id()?;
        let snapshot = self.relationship_snapshot(generation)?;
        let index = self.relationship_index(snapshot)?;
        if snapshot.stop.is_none() { return Err(AtlasSearchError::InvalidLimits); }
        if index.engine.capture(source).is_none() || index.engine.capture(target).is_none() {
            return Err(AtlasSearchError::RelationshipTargetUnavailable);
        }
        let lease = self.budget.try_reserve_managed(self.manifest.owner(), allocation,
            ByteLength::new(IMPORT_GRAPH_MAX_BYTES as u64)).map_err(|_| AppError::Admission)?;
        let mut edges = reserve(snapshot.links.len())?;
        let mut ordinals = reserve(snapshot.links.len())?;
        for (ordinal, link) in snapshot.links.iter().enumerate() {
            check(&mut canceled)?;
            if let Some(target) = link.target {
                edges.push((link.source.file.get(), target.file.get()));
                ordinals.push(ordinal);
            }
        }
        let omitted_links = snapshot.links.len() - edges.len();
        let witness = LinkPathWitness::build(source.get(), target.get(), &edges, &mut canceled)?;
        let path = LinkPathPage { witness, ordinals, omitted_links, _lease: lease };
        wire::path_page(&mut out, atlas, index, snapshot, source, target, start, limit, &path, &mut canceled)?;
        self.finish(atlas, out, !snapshot.complete, &mut canceled)
    }
}

fn endpoint(atlas: &AtlasSession, path: &[u8]) -> Result<FileId, AtlasSearchError> {
    if path.is_empty() || path.len() > MAX_SEARCH_SCOPE_PATH_BYTES || path.contains(&0) {
        return Err(AtlasSearchError::InvalidScope);
    }
    find_file(atlas, path).ok_or(AtlasSearchError::MissingRelationshipPath)
}
