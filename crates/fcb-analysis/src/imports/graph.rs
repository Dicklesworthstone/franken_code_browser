#![forbid(unsafe_code)]

//! Bounded source-import projections over one accepted capture inventory.
//!
//! The caller validates the inventory owner/generation and supplies only links
//! whose source and uniquely selected target both have retained captures. Raw
//! identifiers are local to that inventory; this value never resolves files or
//! joins independent inventories. Every original import occurrence remains in
//! the caller's evidence table, even when the topology collapses parallel edges.
//! Generic traversal and cycle membership are owned by FrankenNetworkX.

use fnx_kernel::{DirectedGraph, Direction, Limits, Reachability};

/// Includes the caller's input edge vector, identifier maps, immutable directed
/// topology, traversal scratch/results and cycle membership at the limits below.
/// Hosts reserve this managed allowance before constructing a page projection.
pub const IMPORT_GRAPH_MAX_BYTES: usize = 4 * 1024 * 1024;
pub const IMPORT_GRAPH_MAX_EDGES: usize = super::MAX_IMPORT_ITEMS;
pub const IMPORT_GRAPH_MAX_NODES: usize = IMPORT_GRAPH_MAX_EDGES * 2 + 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImportGraphMode { Dependencies, Dependents, Cycle }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImportGraphError { InvalidNode, EdgeLimit, AllocationFailed, Canceled }

impl std::fmt::Display for ImportGraphError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidNode => "invalid captured import node",
            Self::EdgeLimit => "captured import graph limit exceeded",
            Self::AllocationFailed => "captured import graph allocation refused",
            Self::Canceled => "captured import graph canceled",
        })
    }
}
impl std::error::Error for ImportGraphError {}

/// A bounded mask for original evidence rows. This is a graph of captured
/// filename candidates, never a compiler dependency or runtime call graph.
pub struct ImportGraphFilter {
    nodes: Vec<u64>,
    edges: Vec<(u64, u64)>,
    distances: Reachability,
    component: Vec<bool>,
    mode: ImportGraphMode,
    reachable: usize,
    cycle: bool,
}

impl ImportGraphFilter {
    pub fn build(root: u64, edges: &[(u64, u64)], mode: ImportGraphMode,
        mut canceled: impl FnMut() -> bool) -> Result<Self, ImportGraphError> {
        if root == 0 { return Err(ImportGraphError::InvalidNode); }
        if edges.len() > IMPORT_GRAPH_MAX_EDGES { return Err(ImportGraphError::EdgeLimit); }
        check(&mut canceled)?;
        let mut nodes = reserve(edges.len() * 2 + 1)?;
        let mut retained = reserve(edges.len())?;
        nodes.push(root);
        for &(source, target) in edges {
            check(&mut canceled)?;
            if source == 0 || target == 0 { return Err(ImportGraphError::InvalidNode); }
            nodes.extend([source, target]);
            retained.push((source, target));
        }
        nodes.sort_unstable(); nodes.dedup();
        retained.sort_unstable(); retained.dedup();
        check(&mut canceled)?;
        let mut indexed = reserve(retained.len())?;
        for &(source, target) in &retained {
            check(&mut canceled)?;
            indexed.push((nodes.binary_search(&source).map_err(|_| ImportGraphError::InvalidNode)?,
                nodes.binary_search(&target).map_err(|_| ImportGraphError::InvalidNode)?));
        }
        let graph = DirectedGraph::new_cancellable(nodes.len(), &indexed,
            Limits { max_nodes: IMPORT_GRAPH_MAX_NODES, max_edges: IMPORT_GRAPH_MAX_EDGES }, &mut canceled)
            .map_err(kernel_error)?;
        let root_index = nodes.binary_search(&root).map_err(|_| ImportGraphError::InvalidNode)?;
        let direction = if mode == ImportGraphMode::Dependents { Direction::Incoming } else { Direction::Outgoing };
        let distances = graph.reachable(root_index, direction, &mut canceled).map_err(kernel_error)?;
        let component = graph.strong_component(root_index, &mut canceled).map_err(kernel_error)?;
        let cycle = component.iter().filter(|&&member| member).count() > 1
            || retained.binary_search(&(root, root)).is_ok();
        let reachable = if mode == ImportGraphMode::Cycle {
            if cycle { component.iter().filter(|&&member| member).count().saturating_sub(1) } else { 0 }
        } else {
            (0..nodes.len()).filter(|&node| distances.depth(node).is_some()).count().saturating_sub(1)
        };
        check(&mut canceled)?;
        Ok(Self { nodes, edges: retained, distances, component, mode, reachable, cycle })
    }

    /// Keeps original occurrence IDs, multiplicity, ordering and evidence.
    pub fn includes(&self, source: u64, target: u64) -> bool {
        if self.edges.binary_search(&(source, target)).is_err() { return false; }
        let (Ok(source), Ok(target)) = (self.nodes.binary_search(&source), self.nodes.binary_search(&target)) else {
            return false;
        };
        match self.mode {
            ImportGraphMode::Dependencies => self.distances.depth(source).is_some(),
            ImportGraphMode::Dependents => self.distances.depth(target).is_some(),
            ImportGraphMode::Cycle => self.cycle && self.component[source] && self.component[target],
        }
    }

    /// Minimum hops from the selected file (or to it for Dependents).
    pub fn source_depth(&self, file: u64) -> Option<usize> {
        self.nodes.binary_search(&file).ok().and_then(|node| self.distances.depth(node))
    }
    pub fn node_count(&self) -> usize { self.nodes.len() }
    pub fn edge_count(&self) -> usize { self.edges.len() }
    /// Number of reachable files other than the selected root.
    pub const fn reachable_files(&self) -> usize { self.reachable }
    /// Whether the selected file belongs to a cycle, including a self import.
    pub const fn has_cycle(&self) -> bool { self.cycle }
}

fn reserve<T>(capacity: usize) -> Result<Vec<T>, ImportGraphError> {
    let mut result = Vec::new();
    result.try_reserve_exact(capacity).map_err(|_| ImportGraphError::AllocationFailed)?;
    if result.capacity() > capacity { return Err(ImportGraphError::AllocationFailed); }
    Ok(result)
}
fn check(canceled: &mut impl FnMut() -> bool) -> Result<(), ImportGraphError> {
    if canceled() { Err(ImportGraphError::Canceled) } else { Ok(()) }
}
fn kernel_error(error: fnx_kernel::Error) -> ImportGraphError {
    match error {
        fnx_kernel::Error::Canceled => ImportGraphError::Canceled,
        fnx_kernel::Error::AllocationFailed => ImportGraphError::AllocationFailed,
        fnx_kernel::Error::NodeLimit { .. } | fnx_kernel::Error::EdgeLimit { .. } => ImportGraphError::EdgeLimit,
        fnx_kernel::Error::InvalidNode { .. } => ImportGraphError::InvalidNode,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captured_diamond_cycle_and_parallel_occurrences_keep_their_meaning() {
        let edges = [(1, 2), (1, 3), (1, 2), (2, 4), (3, 4), (4, 2), (7, 8)];
        let dependencies = ImportGraphFilter::build(1, &edges, ImportGraphMode::Dependencies, || false).unwrap();
        assert_eq!(dependencies.node_count(), 6);
        assert_eq!(dependencies.edge_count(), 6);
        assert_eq!(dependencies.reachable_files(), 3);
        assert!(!dependencies.has_cycle());
        assert_eq!(dependencies.source_depth(4), Some(2));
        assert_eq!(edges.iter().filter(|&&(s, t)| dependencies.includes(s, t)).count(), 6);
        assert!(!dependencies.includes(7, 8));
        assert!(!dependencies.includes(1, 4));

        let dependents = ImportGraphFilter::build(4, &edges, ImportGraphMode::Dependents, || false).unwrap();
        assert_eq!(dependents.reachable_files(), 3);
        assert_eq!(dependents.source_depth(1), Some(2));
        assert!(dependents.has_cycle());
        assert!(dependents.includes(1, 3));
        let cycle = ImportGraphFilter::build(2, &edges, ImportGraphMode::Cycle, || false).unwrap();
        assert_eq!(cycle.reachable_files(), 1);
        assert!(cycle.includes(2, 4) && cycle.includes(4, 2));
        assert!(!cycle.includes(3, 4));
    }

    #[test]
    fn isolated_roots_self_imports_and_full_width_identifiers() {
        let root = u64::MAX;
        let isolated = ImportGraphFilter::build(root, &[], ImportGraphMode::Cycle, || false).unwrap();
        assert_eq!(isolated.node_count(), 1);
        assert!(!isolated.has_cycle());
        assert_eq!(isolated.source_depth(root), Some(0));
        let cycle = ImportGraphFilter::build(root, &[(root, root)], ImportGraphMode::Cycle, || false).unwrap();
        assert!(cycle.has_cycle() && cycle.includes(root, root));
        assert_eq!(cycle.reachable_files(), 0);
        let other = ImportGraphFilter::build(root, &[(1, root)], ImportGraphMode::Dependencies, || false).unwrap();
        assert!(!other.has_cycle());
        assert!(!other.includes(1, root));
    }

    #[test]
    fn invalid_inputs_and_cancellation_never_publish_a_filter() {
        assert!(matches!(ImportGraphFilter::build(0, &[], ImportGraphMode::Cycle, || false), Err(ImportGraphError::InvalidNode)));
        assert!(matches!(ImportGraphFilter::build(1, &[(1, 0)], ImportGraphMode::Cycle, || false), Err(ImportGraphError::InvalidNode)));
        let oversized = vec![(1, 2); IMPORT_GRAPH_MAX_EDGES + 1];
        assert!(matches!(ImportGraphFilter::build(1, &oversized, ImportGraphMode::Dependencies, || false), Err(ImportGraphError::EdgeLimit)));
        for after in [0, 3, 12] {
            let mut calls = 0;
            assert!(matches!(ImportGraphFilter::build(1, &[(1, 2), (2, 3), (3, 1)], ImportGraphMode::Cycle,
                || { calls += 1; calls > after }), Err(ImportGraphError::Canceled)));
        }
    }
}
