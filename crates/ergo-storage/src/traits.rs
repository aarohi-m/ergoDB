//! Shared logical storage backend interface for persistent and in-memory modes.

use std::collections::BTreeMap;

use ergo_core::{
    CompactionReport, DeleteMode, Direction, EdgeId, EdgePatch, EdgeRecord, IntegrityReport,
    LabelId, NodeId, NodePatch, NodeRecord, PropKeyId, RelTypeId, Result, SchemaSnapshot,
    StorageStats, TxnId, Value,
};

/// Logical storage interface implemented identically by both persistent and in-memory backends.
pub trait StorageBackend: Send + Sync {
    /// Returns `true` if this backend rejects write operations.
    fn is_read_only(&self) -> bool;

    /// Returns or assigns a persistent [`LabelId`] for `name`.
    fn get_or_create_label(&self, name: &str) -> Result<LabelId>;
    /// Looks up a [`LabelId`] by name without creating one.
    fn label_id(&self, name: &str) -> Option<LabelId>;
    /// Resolves a [`LabelId`] to its string name.
    fn label_name(&self, id: LabelId) -> Option<String>;

    /// Returns or assigns a persistent [`RelTypeId`] for `name`.
    fn get_or_create_rel_type(&self, name: &str) -> Result<RelTypeId>;
    /// Looks up a [`RelTypeId`] by name without creating one.
    fn rel_type_id(&self, name: &str) -> Option<RelTypeId>;
    /// Resolves a [`RelTypeId`] to its string name.
    fn rel_type_name(&self, id: RelTypeId) -> Option<String>;

    /// Returns or assigns a persistent [`PropKeyId`] for `name`.
    fn get_or_create_prop_key(&self, name: &str) -> Result<PropKeyId>;
    /// Looks up a [`PropKeyId`] by name without creating one.
    fn prop_key_id(&self, name: &str) -> Option<PropKeyId>;
    /// Resolves a [`PropKeyId`] to its string name.
    fn prop_key_name(&self, id: PropKeyId) -> Option<String>;

    /// Returns a snapshot of the interned catalog names and definitions.
    fn schema_snapshot(&self) -> SchemaSnapshot;

    /// Creates a new node with a freshly allocated [`NodeId`].
    fn create_node(
        &self,
        labels: Vec<LabelId>,
        properties: BTreeMap<PropKeyId, Value>,
        txn_id: TxnId,
    ) -> Result<NodeRecord>;

    /// Creates a node with an explicit [`NodeId`] (used for recovery and explicit imports).
    fn create_node_with_id(
        &self,
        id: NodeId,
        labels: Vec<LabelId>,
        properties: BTreeMap<PropKeyId, Value>,
        txn_id: TxnId,
    ) -> Result<NodeRecord>;

    /// Fetches a live node by ID, or `Ok(None)` if absent/deleted.
    fn get_node(&self, id: NodeId) -> Result<Option<NodeRecord>>;

    /// Returns `true` if `id` refers to a live node.
    fn node_exists(&self, id: NodeId) -> Result<bool>;

    /// Applies `patch` to an existing live node and returns the updated record.
    fn update_node(&self, id: NodeId, patch: NodePatch) -> Result<NodeRecord>;

    /// Deletes a node according to `mode`.
    ///
    /// Under [`DeleteMode::Detach`], returns the list of incident edge IDs deleted along with it.
    fn delete_node(&self, id: NodeId, mode: DeleteMode) -> Result<Vec<EdgeId>>;

    /// Returns all live node IDs in ascending order.
    fn all_node_ids(&self) -> Result<Vec<NodeId>>;

    /// Returns the live node count.
    fn node_count(&self) -> Result<u64>;

    /// Creates a directed edge with a freshly allocated [`EdgeId`].
    fn create_edge(
        &self,
        src: NodeId,
        dst: NodeId,
        rel_type: RelTypeId,
        weight: Option<f64>,
        properties: BTreeMap<PropKeyId, Value>,
        txn_id: TxnId,
    ) -> Result<EdgeRecord>;

    /// Creates a directed edge with an explicit [`EdgeId`].
    #[allow(clippy::too_many_arguments)]
    fn create_edge_with_id(
        &self,
        id: EdgeId,
        src: NodeId,
        dst: NodeId,
        rel_type: RelTypeId,
        weight: Option<f64>,
        properties: BTreeMap<PropKeyId, Value>,
        txn_id: TxnId,
    ) -> Result<EdgeRecord>;

    /// Fetches a live edge by ID, or `Ok(None)` if absent/deleted.
    fn get_edge(&self, id: EdgeId) -> Result<Option<EdgeRecord>>;

    /// Returns `true` if `id` refers to a live edge.
    fn edge_exists(&self, id: EdgeId) -> Result<bool>;

    /// Applies `patch` to an existing live edge and returns the updated record.
    fn update_edge(&self, id: EdgeId, patch: EdgePatch) -> Result<EdgeRecord>;

    /// Deletes an existing live edge, unlinking both outgoing and incoming adjacency chains.
    fn delete_edge(&self, id: EdgeId) -> Result<()>;

    /// Traverses incident edges of `node_id` using adjacency lists (no full-edge scan).
    ///
    /// Under [`Direction::Both`], self-loops are returned exactly once.
    fn incident_edges(
        &self,
        node_id: NodeId,
        direction: Direction,
        rel_type: Option<RelTypeId>,
    ) -> Result<Vec<EdgeRecord>>;

    /// Returns all live edge IDs in ascending order.
    fn all_edge_ids(&self) -> Result<Vec<EdgeId>>;

    /// Returns the live edge count.
    fn edge_count(&self) -> Result<u64>;

    /// Flushes dirty state to OS buffers (and updates metadata files).
    fn flush(&self) -> Result<()>;

    /// Flushes and calls `sync_all()` on all modified persistent files.
    fn sync(&self) -> Result<()>;

    /// Returns live storage and buffer pool telemetry.
    fn stats(&self) -> Result<StorageStats>;

    /// Runs a full structural and checksum integrity verification pass.
    fn verify_integrity(&self) -> Result<IntegrityReport>;

    /// Compacts dead space in storage files without altering entity IDs.
    fn compact(&self) -> Result<CompactionReport>;
}
