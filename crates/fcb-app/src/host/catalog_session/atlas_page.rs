#![forbid(unsafe_code)]

//! Worker-only atlas geometry for one retained discovery page. The walker and
//! source readers are untouched: map preparation copies at most one bounded
//! metadata page, and a replay keeps the same file/path/observed-size binding.
//! Hosts can give the atlas its own CatalogSession so browsing or advancing
//! that atlas never evicts another browser's accepted file-reader selections.

use super::*;
use fcb::map::{AtlasBuildLimits, AtlasError, AtlasIndex, HierarchySpec,
    LayoutOptions, LayoutRevision, NodeKind, NodeSpec, commit_layout};
use fcb::Size2D;

impl CatalogSession {
    /// Prepare metadata-only geometry for an immutable retained page. This
    /// never advances discovery and never opens a file or reads source bytes.
    /// Use advance(after_page) explicitly, then prepare the returned page.
    ///
    /// The usual session header describes the WHOLE WALK. In particular its
    /// discovery_complete can become true after older pages have been evicted;
    /// it must never be interpreted as complete membership of this atlas.
    /// atlas_is_full_scope is always false and atlas_files counts this page.
    /// Session owner + page_id + file_id identify metadata, not a capture or a
    /// host-presented frame. Canceled/failed preparations leave the page intact.
    pub fn atlas_page(&mut self, page_id: u64, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, CatalogSessionError> {
        check(&mut canceled)?;
        let page_index = self.page_index(page_id)?;
        self.validate_active()?;

        // Count every ancestor for every file, allowing duplicates. This is a
        // conservative bound on the shared directory tree and all path copies;
        // the count requires no allocation or sorting of the retained rows.
        let (nodes, path_bytes) = measure_page(&self.pages[page_index], &mut canceled)?;
        let charge = nodes.checked_mul(1024)
            .and_then(|bytes| path_bytes.checked_mul(16).and_then(|paths| bytes.checked_add(paths)))
            .and_then(|bytes| bytes.checked_add(4096)).ok_or(AppError::Admission)?;
        let allocation = self.next_id()?;
        let _layout_lease = self.budget.try_reserve_managed(self.owner(), allocation,
            ByteLength::new(charge as u64)).map_err(|_| AppError::Admission)?;
        let index_allocation = self.next_id()?;
        // Admit the response before allocating hierarchy paths. Output and the
        // return/native-copy overlap have their ordinary independent leases.
        let mut out = self.output("atlas-page")?;

        let page = &self.pages[page_index];
        let mut specs = reserve(page.files.len())?;
        for file in &page.files {
            check(&mut canceled)?;
            if file.id.owner() != self.owner() { return Err(CatalogSessionError::ForeignOwner); }
            let path = file.path.as_bytes();
            let mut copied = reserve(path.len())?;
            copied.extend_from_slice(path);
            specs.push(NodeSpec::new(copied, NodeKind::File, Some(file.observed_bytes)));
        }
        let hierarchy = HierarchySpec::new(self.owner(), self.grant.root_id(), specs)?;
        let revision = LayoutRevision::new(self.owner(), page.id)
            .map_err(|_| CatalogSessionError::IdentityExhausted)?;
        let world = Size2D::new(4096.0, 4096.0).map_err(|_| CatalogSessionError::InvalidLimits)?;
        let layout = commit_layout(revision, world, &hierarchy, LayoutOptions::modest())?;
        check(&mut canceled)?;
        if layout.nodes().len() > nodes { return Err(AtlasError::InvalidHierarchy.into()); }
        let index = AtlasIndex::build(&layout, AtlasBuildLimits {
            max_nodes: nodes, max_depth: WALK_DEPTH as usize,
            max_path_bytes: MAX_CATALOG_PATH_BYTES, max_total_path_bytes: path_bytes,
        }, &self.budget, index_allocation, &mut canceled)?;

        out.literal(",\"page_id\":")?; out.integer(page.id)?;
        out.literal(",\"after_page\":")?; out.integer(page.id - 1)?;
        out.literal(",\"atlas_is_full_scope\":false,\"atlas_files\":")?;
        out.integer(page.files.len() as u64)?;
        out.literal(",\"source_payload_read\":false,\"payload_bytes_read\":\"0\",\"read_calls\":\"0\"")?;
        out.literal(",\"world\":{\"w\":4096,\"h\":4096},\"files\":[")?;
        for (ordinal, file) in page.files.iter().enumerate() {
            check(&mut canceled)?;
            let node = index.find_path(file.path.as_bytes()).ok_or(AtlasError::InvalidHierarchy)?;
            if index.node(node)?.kind() != NodeKind::File { return Err(AtlasError::InvalidHierarchy.into()); }
            let bounds = index.bounds_in(node, index.root_node())?;
            if ordinal != 0 { out.literal(",")?; }
            out.literal("{\"file_id\":")?; out.integer(file.id.get())?;
            out.literal(",\"path\":")?; out.path(&file.path.raw().to_path_buf())?;
            out.literal(",\"observed_bytes\":")?; out.integer(file.observed_bytes)?;
            for (key, value) in [("x", bounds.min_x()), ("y", bounds.min_y()),
                ("w", bounds.size().width()), ("h", bounds.size().height())] {
                if !value.is_finite() || value < 0.0 { return Err(AtlasError::InvalidHierarchy.into()); }
                out.literal(",")?; out.quoted(key)?; out.literal(":")?; out.literal(&value.to_string())?;
            }
            out.literal("}")?;
        }
        out.literal("]}\n")?;
        self.finish(out, &mut canceled)
    }
}

fn measure_page(page: &CatalogPage, canceled: &mut impl FnMut() -> bool)
    -> Result<(usize, usize), CatalogSessionError> {
    if page.files.len() > MAX_CATALOG_PAGE_ENTRIES || page.path_bytes > MAX_CATALOG_PAGE_PATH_BYTES {
        return Err(CatalogSessionError::InvalidLimits);
    }
    let (mut nodes, mut path_bytes) = (1usize, 0usize); // Root, including empty pages.
    for file in &page.files {
        check(canceled)?;
        let path = file.path.as_bytes();
        let depth = file.path.segments().len();
        if path.is_empty() || path.len() > MAX_CATALOG_PATH_BYTES || depth > WALK_DEPTH as usize {
            return Err(CatalogSessionError::InvalidLimits);
        }
        nodes = nodes.checked_add(depth).ok_or(AppError::Admission)?;
        path_bytes = path_bytes.checked_add(path.len()).ok_or(AppError::Admission)?;
        for (at, byte) in path.iter().enumerate() {
            if *byte == b'/' { path_bytes = path_bytes.checked_add(at).ok_or(AppError::Admission)?; }
        }
    }
    Ok((nodes, path_bytes))
}

fn reserve<T>(capacity: usize) -> Result<Vec<T>, CatalogSessionError> {
    let mut values = Vec::new();
    values.try_reserve_exact(capacity).map_err(|_| AppError::Admission)?;
    if values.capacity() > capacity { return Err(AppError::Admission.into()); }
    Ok(values)
}

#[cfg(all(test, unix))]
#[path = "atlas_page_tests.rs"]
mod tests;
