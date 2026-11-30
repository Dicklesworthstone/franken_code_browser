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
/// topology, traversal scratch/results, cycle membership and path occurrence
/// witnesses at the limits below.
/// Hosts reserve this managed allowance before constructing a page projection.
pub const IMPORT_GRAPH_MAX_BYTES: usize = 4 * 1024 * 1024;
pub const IMPORT_GRAPH_MAX_EDGES: usize = super::MAX_IMPORT_ITEMS;
pub const IMPORT_GRAPH_MAX_NODES: usize = IMPORT_GRAPH_MAX_EDGES * 2 + 1;
/// Each captured candidate edge costs one hop. BFS visits neighbors in ascending
/// file-ID order; each selected pair uses its first original input occurrence.
pub const IMPORT_PATH_POLICY: &str = "unit-hop-bfs-ascending-file-id-first-occurrence-v1";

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

/// One shortest directed path through captured filename candidates, with the
/// original input occurrence for every hop. The caller maps these zero-based
/// indices back to its retained evidence IDs; path order need not be ID order.
/// A witness does not resolve imports or establish compiler/runtime behavior.
pub struct ImportPathWitness {
    nodes: Vec<u64>,
    occurrences: Vec<usize>,
    node_count: usize,
    edge_count: usize,
}

impl ImportPathWitness {
    pub fn build(source: u64, target: u64, edges: &[(u64, u64)],
        mut canceled: impl FnMut() -> bool) -> Result<Self, ImportGraphError> {
        if target == 0 { return Err(ImportGraphError::InvalidNode); }
        // Reuse the upstream traversal and its deterministic parent witnesses.
        // The same input limits and source-ID validation apply even to a
        // zero-hop path, so that it cannot hide a malformed inventory.
        let graph = ImportGraphFilter::build(source, edges, ImportGraphMode::Dependencies, &mut canceled)?;
        check(&mut canceled)?;
        let mut result = Self { nodes: Vec::new(), occurrences: Vec::new(),
            node_count: graph.node_count(), edge_count: graph.edge_count() };
        let target_index = graph.nodes.binary_search(&target).ok();
        let Some((target_index, hops)) = target_index.and_then(|node|
            graph.distances.depth(node).map(|depth| (node, depth))) else {
            check(&mut canceled)?;
            return Ok(result);
        };
        if hops >= graph.nodes.len() || hops > edges.len() { return Err(ImportGraphError::InvalidNode); }
        result.nodes = reserve(hops + 1)?;
        result.occurrences = reserve(hops)?;

        // Sorting by pair and then original ordinal lets each hop find its
        // first evidence occurrence in logarithmic time, without rescanning
        // the entire inventory for every parent. All input occurrences remain
        // intact in the caller. This scratch is bounded by 4096 triples.
        let mut evidence = reserve(if hops == 0 { 0 } else { edges.len() })?;
        if hops != 0 {
            for (ordinal, &(from, to)) in edges.iter().enumerate() {
                check(&mut canceled)?;
                evidence.push((from, to, ordinal));
            }
            check(&mut canceled)?;
            evidence.sort_unstable();
        }
        check(&mut canceled)?;
        let mut current = target_index;
        for depth in (0..=hops).rev() {
            check(&mut canceled)?;
            let file = *graph.nodes.get(current).ok_or(ImportGraphError::InvalidNode)?;
            if graph.distances.depth(current) != Some(depth) { return Err(ImportGraphError::InvalidNode); }
            result.nodes.push(file);
            if depth == 0 {
                if file != source { return Err(ImportGraphError::InvalidNode); }
                break;
            }
            let parent = graph.distances.parent(current).ok_or(ImportGraphError::InvalidNode)?;
            let from = *graph.nodes.get(parent).ok_or(ImportGraphError::InvalidNode)?;
            let first = evidence.partition_point(|&(s, t, _)| (s, t) < (from, file));
            let &(s, t, ordinal) = evidence.get(first).ok_or(ImportGraphError::InvalidNode)?;
            if (s, t) != (from, file) { return Err(ImportGraphError::InvalidNode); }
            result.occurrences.push(ordinal);
            current = parent;
        }
        check(&mut canceled)?;
        result.nodes.reverse();
        result.occurrences.reverse();
        check(&mut canceled)?;
        Ok(result)
    }

    pub fn found(&self) -> bool { !self.nodes.is_empty() }
    pub fn hop_count(&self) -> Option<usize> { self.found().then_some(self.occurrences.len()) }
    /// File IDs in source-to-target order; one source for a zero-hop path and
    /// no nodes for an unreachable destination.
    pub fn nodes(&self) -> &[u64] { &self.nodes }
    /// Zero-based input-edge indices in hop order, which may be non-monotonic.
    pub fn occurrences(&self) -> &[usize] { &self.occurrences }
    /// All captured-edge endpoints plus the source, including unrelated edges.
    /// An isolated different target is not added to the graph's node table.
    pub const fn node_count(&self) -> usize { self.node_count }
    /// Distinct directed pairs in the whole supplied captured-edge inventory.
    pub const fn edge_count(&self) -> usize { self.edge_count }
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

    #[test]
    fn path_ties_use_file_ids_and_first_original_occurrence_in_hop_order() {
        let edges = [(20, 9), (50, 40), (40, 9), (50, 20), (50, 20), (20, 9)];
        let path = ImportPathWitness::build(50, 9, &edges, || false).unwrap();
        assert!(path.found());
        assert_eq!(path.hop_count(), Some(2));
        assert_eq!(path.nodes(), [50, 20, 9]);
        assert_eq!(path.occurrences(), [3, 0], "path order is not evidence ordinal order");
        assert_eq!(path.node_count(), 4);
        assert_eq!(path.edge_count(), 4);
        let reversed: Vec<_> = edges.into_iter().rev().collect();
        let reordered = ImportPathWitness::build(50, 9, &reversed, || false).unwrap();
        assert_eq!(reordered.nodes(), path.nodes(), "edge order cannot change equal-cost path ties");
        assert_eq!(reordered.occurrences(), [1, 0], "each pair retains its first input occurrence");
        for (hop, &ordinal) in path.occurrences().iter().enumerate() {
            assert_eq!(edges[ordinal], (path.nodes()[hop], path.nodes()[hop + 1]));
        }
    }

    #[test]
    fn path_uses_shortest_hops_before_ascending_id_ties() {
        let edges = [(1, 2), (2, 3), (3, 9), (1, 8), (8, 9)];
        let path = ImportPathWitness::build(1, 9, &edges, || false).unwrap();
        assert_eq!(path.nodes(), [1, 8, 9]);
        assert_eq!(path.occurrences(), [3, 4]);
        assert_eq!(path.hop_count(), Some(2));
    }

    #[test]
    fn paths_keep_direction_through_cycles_and_full_width_ids() {
        let edges = [(10, 20), (20, 10), (20, 30), (30, 40), (40, 20), (40, 50), (10, 10)];
        let forward = ImportPathWitness::build(10, 50, &edges, || false).unwrap();
        assert_eq!(forward.nodes(), [10, 20, 30, 40, 50]);
        assert_eq!(forward.occurrences(), [0, 2, 3, 5]);
        let reverse = ImportPathWitness::build(50, 10, &edges, || false).unwrap();
        assert!(!reverse.found());
        assert_eq!(reverse.hop_count(), None);
        let return_path = ImportPathWitness::build(40, 10, &edges, || false).unwrap();
        assert_eq!(return_path.nodes(), [40, 20, 10]);
        assert_eq!(return_path.occurrences(), [4, 1]);
        let source = u64::MAX - 3;
        let full = [(u64::MAX - 1, u64::MAX), (source, u64::MAX - 1), (source, 2), (2, u64::MAX)];
        let path = ImportPathWitness::build(source, u64::MAX, &full, || false).unwrap();
        assert_eq!(path.nodes(), [source, 2, u64::MAX]);
        assert_eq!(path.occurrences(), [2, 3]);
    }

    #[test]
    fn paths_distinguish_zero_hops_absent_targets_and_disconnected_components() {
        for edges in [&[][..], &[(7, 7)][..], &[(1, 2)][..]] {
            let same = ImportPathWitness::build(7, 7, edges, || false).unwrap();
            assert!(same.found());
            assert_eq!(same.hop_count(), Some(0));
            assert_eq!(same.nodes(), [7]);
            assert!(same.occurrences().is_empty());
        }
        let edges = [(1, 2), (3, 4)];
        for (source, target, nodes) in [(1, 99, 4), (1, 4, 4), (2, 1, 4), (7, 2, 5)] {
            let path = ImportPathWitness::build(source, target, &edges, || false).unwrap();
            assert!(!path.found());
            assert_eq!(path.hop_count(), None);
            assert!(path.nodes().is_empty() && path.occurrences().is_empty());
            assert_eq!(path.node_count(), nodes);
            assert_eq!(path.edge_count(), 2);
        }
        let empty = ImportPathWitness::build(7, 9, &[], || false).unwrap();
        assert!(!empty.found());
        assert_eq!(empty.node_count(), 1);
        assert_eq!(empty.edge_count(), 0);
    }

    #[test]
    fn path_validation_and_every_cancellation_checkpoint_refuse_publication() {
        for (source, target, edges) in [(0, 1, &[][..]), (1, 0, &[][..]),
            (1, 1, &[(0, 1)][..]), (1, 1, &[(1, 0)][..])] {
            assert!(matches!(ImportPathWitness::build(source, target, edges, || false), Err(ImportGraphError::InvalidNode)));
        }
        let oversized = vec![(1, 1); IMPORT_GRAPH_MAX_EDGES + 1];
        assert!(matches!(ImportPathWitness::build(1, 1, &oversized, || false), Err(ImportGraphError::EdgeLimit)));
        let edges = [(20, 9), (50, 40), (40, 9), (50, 20), (50, 20), (20, 9)];
        for target in [9, 50, 99] {
            let mut polls = 0;
            ImportPathWitness::build(50, target, &edges, || { polls += 1; false }).unwrap();
            for cancel_at in 1..=polls {
                let mut calls = 0;
                assert!(matches!(ImportPathWitness::build(50, target, &edges,
                    || { calls += 1; calls == cancel_at }), Err(ImportGraphError::Canceled)));
                assert_eq!(calls, cancel_at);
            }
        }
    }

    #[test]
    fn maximum_chain_reconstructs_without_recursion_or_quadratic_edge_scans() {
        let edges: Vec<_> = (1..=IMPORT_GRAPH_MAX_EDGES as u64).rev().map(|from| (from, from + 1)).collect();
        let path = ImportPathWitness::build(1, IMPORT_GRAPH_MAX_EDGES as u64 + 1, &edges, || false).unwrap();
        assert_eq!(path.hop_count(), Some(IMPORT_GRAPH_MAX_EDGES));
        assert_eq!(path.node_count(), IMPORT_GRAPH_MAX_EDGES + 1);
        assert_eq!(path.edge_count(), IMPORT_GRAPH_MAX_EDGES);
        assert_eq!(path.nodes().len(), IMPORT_GRAPH_MAX_EDGES + 1);
        for (at, &file) in path.nodes().iter().enumerate() { assert_eq!(file, at as u64 + 1); }
        for (at, &ordinal) in path.occurrences().iter().enumerate() { assert_eq!(ordinal, IMPORT_GRAPH_MAX_EDGES - at - 1); }
    }
}
