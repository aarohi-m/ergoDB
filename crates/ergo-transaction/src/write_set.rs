//! No-steal transaction-local write-set buffering and committed mutation batches.

use std::collections::{BTreeMap, BTreeSet};

use ergo_core::{DeleteMode, EdgeId, EdgeRecord, Lsn, NodeId, NodeRecord, TxnId};

use crate::conflict::ConflictKey;
use crate::wal_record::{CatalogWalEntry, IndexWalOp};

/// Buffered mutations held in memory until a transaction commits.
///
/// Uncommitted changes never modify on-disk storage pages (no-steal protocol).
#[derive(Debug, Clone, Default)]
pub struct TxnWriteSet {
    /// Catalog entries interned during this transaction.
    pub catalog_entries: Vec<CatalogWalEntry>,
    /// Newly inserted nodes keyed by ID.
    pub nodes_created: BTreeMap<NodeId, NodeRecord>,
    /// Updated nodes storing `(pre_image, post_image)`.
    pub nodes_updated: BTreeMap<NodeId, (Option<NodeRecord>, NodeRecord)>,
    /// Deleted nodes storing `(pre_image, delete_mode)`.
    pub nodes_deleted: BTreeMap<NodeId, (Option<NodeRecord>, DeleteMode)>,
    /// Newly inserted edges keyed by ID.
    pub edges_created: BTreeMap<EdgeId, EdgeRecord>,
    /// Updated edges storing `(pre_image, post_image)`.
    pub edges_updated: BTreeMap<EdgeId, (Option<EdgeRecord>, EdgeRecord)>,
    /// Deleted edges storing optional `pre_image`.
    pub edges_deleted: BTreeMap<EdgeId, Option<EdgeRecord>>,
    /// Secondary index mutations emitted atomically with this transaction.
    pub index_ops: Vec<IndexWalOp>,
    /// Conflict keys checked under First-Committer-Wins at commit time.
    pub conflict_keys: BTreeSet<ConflictKey>,
}

impl TxnWriteSet {
    /// Returns `true` when no mutations are buffered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.catalog_entries.is_empty()
            && self.nodes_created.is_empty()
            && self.nodes_updated.is_empty()
            && self.nodes_deleted.is_empty()
            && self.edges_created.is_empty()
            && self.edges_updated.is_empty()
            && self.edges_deleted.is_empty()
            && self.index_ops.is_empty()
    }

    /// Buffers a catalog entry creation.
    pub fn record_catalog(&mut self, entry: CatalogWalEntry) {
        self.catalog_entries.push(entry);
    }

    /// Buffers a node insertion and registers its conflict key.
    pub fn record_insert_node(&mut self, node: NodeRecord) {
        self.conflict_keys.insert(ConflictKey::Node(node.id));
        self.nodes_deleted.remove(&node.id);
        self.nodes_updated.remove(&node.id);
        self.nodes_created.insert(node.id, node);
    }

    /// Buffers a node update (folding into an existing buffered create if created in the same txn).
    pub fn record_update_node(&mut self, pre_image: Option<NodeRecord>, post_image: NodeRecord) {
        self.conflict_keys.insert(ConflictKey::Node(post_image.id));
        if let Some(created) = self.nodes_created.get_mut(&post_image.id) {
            *created = post_image;
            return;
        }
        let preserved_pre = self
            .nodes_updated
            .get(&post_image.id)
            .and_then(|(old_pre, _)| old_pre.clone())
            .or(pre_image);
        self.nodes_updated
            .insert(post_image.id, (preserved_pre, post_image));
    }

    /// Buffers a node deletion (cancelling out a create in the same transaction cleanly).
    pub fn record_delete_node(
        &mut self,
        id: NodeId,
        pre_image: Option<NodeRecord>,
        mode: DeleteMode,
    ) {
        self.conflict_keys.insert(ConflictKey::Node(id));
        if self.nodes_created.remove(&id).is_some() {
            return;
        }
        let preserved_pre = self
            .nodes_updated
            .remove(&id)
            .and_then(|(old_pre, _)| old_pre)
            .or(pre_image);
        self.nodes_deleted.insert(id, (preserved_pre, mode));
    }

    /// Buffers an edge insertion and registers its conflict key.
    pub fn record_insert_edge(&mut self, edge: EdgeRecord) {
        self.conflict_keys.insert(ConflictKey::Edge(edge.id));
        self.edges_deleted.remove(&edge.id);
        self.edges_updated.remove(&edge.id);
        self.edges_created.insert(edge.id, edge);
    }

    /// Buffers an edge update (folding into an existing buffered create if created in the same txn).
    pub fn record_update_edge(&mut self, pre_image: Option<EdgeRecord>, post_image: EdgeRecord) {
        self.conflict_keys.insert(ConflictKey::Edge(post_image.id));
        if let Some(created) = self.edges_created.get_mut(&post_image.id) {
            *created = post_image;
            return;
        }
        let preserved_pre = self
            .edges_updated
            .get(&post_image.id)
            .and_then(|(old_pre, _)| old_pre.clone())
            .or(pre_image);
        self.edges_updated
            .insert(post_image.id, (preserved_pre, post_image));
    }

    /// Buffers an edge deletion (cancelling out a create in the same transaction cleanly).
    pub fn record_delete_edge(&mut self, id: EdgeId, pre_image: Option<EdgeRecord>) {
        self.conflict_keys.insert(ConflictKey::Edge(id));
        if self.edges_created.remove(&id).is_some() {
            return;
        }
        let preserved_pre = self
            .edges_updated
            .remove(&id)
            .and_then(|(old_pre, _)| old_pre)
            .or(pre_image);
        self.edges_deleted.insert(id, preserved_pre);
    }

    /// Buffers a secondary index operation.
    pub fn record_index_op(&mut self, op: IndexWalOp) {
        self.index_ops.push(op);
    }

    /// Explicitly adds a unique-index conflict key for First-Committer-Wins checking.
    pub fn add_unique_conflict_key(&mut self, index_id: u64, key_bytes: Vec<u8>) {
        self.conflict_keys.insert(ConflictKey::UniqueIndex {
            index_id,
            key_bytes,
        });
    }

    /// Reads the buffered state of `id` inside this transaction:
    /// - `Some(Some(node))`: created or updated in this txn
    /// - `Some(None)`: deleted in this txn
    /// - `None`: untouched by this txn (fall back to snapshot)
    #[must_use]
    pub fn pending_node(&self, id: NodeId) -> Option<Option<&NodeRecord>> {
        if self.nodes_deleted.contains_key(&id) {
            return Some(None);
        }
        if let Some((_, after)) = self.nodes_updated.get(&id) {
            return Some(Some(after));
        }
        if let Some(created) = self.nodes_created.get(&id) {
            return Some(Some(created));
        }
        None
    }

    /// Reads the buffered state of edge `id` inside this transaction.
    #[must_use]
    pub fn pending_edge(&self, id: EdgeId) -> Option<Option<&EdgeRecord>> {
        if self.edges_deleted.contains_key(&id) {
            return Some(None);
        }
        if let Some((_, after)) = self.edges_updated.get(&id) {
            return Some(Some(after));
        }
        if let Some(created) = self.edges_created.get(&id) {
            return Some(Some(created));
        }
        None
    }
}

/// Commit-ordered mutation batch emitted to [`crate::CommitListener`] subscribers
/// (prerequisite hook for Phases 8, 11, 13, and 15).
#[derive(Debug, Clone)]
pub struct CommittedBatch {
    /// Committed transaction ID.
    pub txn_id: TxnId,
    /// Monotonic logical commit timestamp.
    pub commit_ts: u64,
    /// WAL LSN of the `Commit` frame (`Lsn(0)` in pure in-memory mode).
    pub commit_lsn: Lsn,
    /// Full committed write-set containing before/after records.
    pub write_set: TxnWriteSet,
}
