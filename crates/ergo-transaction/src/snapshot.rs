//! Snapshot-isolated MVCC version chains with automatic garbage collection.
//!
//! When no active snapshot is older than a version entry, the version chain shrinks back
//! to empty so steady-state memory overhead is zero.

use std::collections::{BTreeMap, HashMap};

use ergo_core::{EdgeId, EdgeRecord, NodeId, NodeRecord};

/// In-memory multi-version store supporting repeatable reads under Snapshot Isolation.
///
/// Whenever an entity is mutated for the first time while version history is tracked,
/// its `pre_image` is anchored at `commit_ts = 0` so snapshots started before that mutation
/// never accidentally fall through to the newer live storage state.
#[derive(Debug, Default)]
pub struct VersionStore {
    nodes: HashMap<NodeId, BTreeMap<u64, Option<NodeRecord>>>,
    edges: HashMap<EdgeId, BTreeMap<u64, Option<EdgeRecord>>>,
}

impl VersionStore {
    /// Creates an empty version store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a committed node version transition at `commit_ts`.
    pub fn record_node(
        &mut self,
        id: NodeId,
        pre_image: Option<NodeRecord>,
        commit_ts: u64,
        post_image: Option<NodeRecord>,
    ) {
        let chain = self.nodes.entry(id).or_default();
        if chain.is_empty() {
            chain.insert(0, pre_image);
        }
        chain.insert(commit_ts, post_image);
    }

    /// Records a committed edge version transition at `commit_ts`.
    pub fn record_edge(
        &mut self,
        id: EdgeId,
        pre_image: Option<EdgeRecord>,
        commit_ts: u64,
        post_image: Option<EdgeRecord>,
    ) {
        let chain = self.edges.entry(id).or_default();
        if chain.is_empty() {
            chain.insert(0, pre_image);
        }
        chain.insert(commit_ts, post_image);
    }

    /// Looks up the visible version of node `id` as of `read_ts`.
    ///
    /// Returns:
    /// - `Some(Some(record))`: node existed with this version at `read_ts`
    /// - `Some(None)`: node did not exist (not yet created or already deleted) at `read_ts`
    /// - `None`: entity untouched in version store; caller should read live base storage
    #[must_use]
    pub fn node_at(&self, id: NodeId, read_ts: u64) -> Option<Option<&NodeRecord>> {
        let chain = self.nodes.get(&id)?;
        let (_, val) = chain.range(..=read_ts).next_back()?;
        Some(val.as_ref())
    }

    /// Looks up the visible version of edge `id` as of `read_ts`.
    #[must_use]
    pub fn edge_at(&self, id: EdgeId, read_ts: u64) -> Option<Option<&EdgeRecord>> {
        let chain = self.edges.get(&id)?;
        let (_, val) = chain.range(..=read_ts).next_back()?;
        Some(val.as_ref())
    }

    /// Prunes version entries no longer needed by any active snapshot.
    ///
    /// When `min_active_read_ts` is `None`, all version chains are cleared immediately.
    pub fn gc(&mut self, min_active_read_ts: Option<u64>) {
        let Some(oldest) = min_active_read_ts else {
            self.nodes.clear();
            self.edges.clear();
            return;
        };
        prune_map(&mut self.nodes, oldest);
        prune_map(&mut self.edges, oldest);
    }

    /// Total number of tracked node version entries.
    #[must_use]
    pub fn node_entry_count(&self) -> usize {
        self.nodes.values().map(BTreeMap::len).sum()
    }

    /// Total number of tracked edge version entries.
    #[must_use]
    pub fn edge_entry_count(&self) -> usize {
        self.edges.values().map(BTreeMap::len).sum()
    }
}

fn prune_map<K, V>(map: &mut HashMap<K, BTreeMap<u64, Option<V>>>, oldest: u64) {
    map.retain(|_, chain| {
        let keep_floor = chain.range(..=oldest).next_back().map(|(&ts, _)| ts);
        if let Some(floor_ts) = keep_floor {
            chain.retain(|&ts, _| ts >= floor_ts);
        }
        // If only a single entry remains and it is <= oldest, base storage already matches it.
        !(chain.len() <= 1 && chain.keys().next().is_none_or(|&ts| ts <= oldest))
    });
}

/// Immutable captured snapshot point-in-time view metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapshotView {
    /// Snapshot commit timestamp visible to this transaction.
    pub read_ts: u64,
}

/// RAII snapshot lease registered in [`crate::TxnManager`]; used when callers hold
/// long-lived read-only views (e.g. algorithms or query execution).
#[derive(Debug)]
pub struct SnapshotGuard {
    /// Logical snapshot timestamp.
    pub read_ts: u64,
    pub(crate) id: u64,
}
