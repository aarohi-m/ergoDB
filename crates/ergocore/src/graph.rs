//! Core labeled property graph entities, patch types, and read-only snapshot traits.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::id::{EdgeId, LabelId, NodeId, PropKeyId, RelTypeId, TxnId};
use crate::value::Value;

/// Traversal direction relative to an anchor node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// Edges leaving the node (`node -> other`).
    Outgoing,
    /// Edges entering the node (`other -> node`).
    Incoming,
    /// Edges in either direction (self-loops returned once).
    Both,
}

/// Node deletion semantics when incident relationships exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeleteMode {
    /// Reject deletion if the node still has any incident edges.
    #[default]
    Restrict,
    /// Delete all incident edges (including self-loops and parallel edges) and the node.
    Detach,
}

/// Creation and modification metadata carried by every node and edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityMeta {
    /// Creation timestamp (UTC).
    pub created_at: DateTime<Utc>,
    /// Last modification timestamp (UTC).
    pub updated_at: DateTime<Utc>,
    /// Transaction that created this entity (or `TxnId(1)` for auto-committed direct storage calls).
    pub created_txn: TxnId,
    /// Monotonic per-entity modification version starting at `1`.
    pub version: u64,
}

impl EntityMeta {
    /// Creates metadata for a newly inserted entity.
    #[must_use]
    pub fn new(now: DateTime<Utc>, created_txn: TxnId) -> Self {
        Self {
            created_at: now,
            updated_at: now,
            created_txn,
            version: 1,
        }
    }

    /// Advances modification timestamp and version in place.
    pub fn bump(&mut self, now: DateTime<Utc>) {
        self.updated_at = now;
        self.version = self.version.saturating_add(1);
    }
}

/// Materialized labeled property graph node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeRecord {
    /// Stable unique node identifier.
    pub id: NodeId,
    /// Deduplicated, sorted label IDs assigned to this node.
    pub labels: Vec<LabelId>,
    /// Typed properties keyed by interned property key ID.
    pub properties: BTreeMap<PropKeyId, Value>,
    /// Creation/modification metadata.
    pub meta: EntityMeta,
}

/// Materialized directed property graph relationship (edge).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EdgeRecord {
    /// Stable unique edge identifier.
    pub id: EdgeId,
    /// Source node ID.
    pub src: NodeId,
    /// Destination node ID.
    pub dst: NodeId,
    /// Relationship type ID.
    pub rel_type: RelTypeId,
    /// Optional numeric edge weight.
    pub weight: Option<f64>,
    /// Typed properties keyed by interned property key ID.
    pub properties: BTreeMap<PropKeyId, Value>,
    /// Creation/modification metadata.
    pub meta: EntityMeta,
}

/// Patch applied to an existing node.
#[derive(Debug, Clone, Default)]
pub struct NodePatch {
    /// Label IDs to add.
    pub add_labels: Vec<LabelId>,
    /// Label IDs to remove.
    pub remove_labels: Vec<LabelId>,
    /// Properties to set or overwrite.
    pub set_properties: BTreeMap<PropKeyId, Value>,
    /// Property keys to remove.
    pub remove_properties: Vec<PropKeyId>,
}

/// Patch applied to an existing edge.
#[derive(Debug, Clone, Default)]
pub struct EdgePatch {
    /// Optional weight update (`Some(None)` clears weight, `Some(Some(w))` sets weight).
    pub weight: Option<Option<f64>>,
    /// Properties to set or overwrite.
    pub set_properties: BTreeMap<PropKeyId, Value>,
    /// Property keys to remove.
    pub remove_properties: Vec<PropKeyId>,
}

/// Read-only snapshot-consistent graph view consumed by native graph algorithms,
/// overlays, constraint validators, and proof builders.
pub trait GraphSnapshotView {
    /// Returns all live node IDs visible in this snapshot.
    fn all_node_ids(&self) -> Result<Vec<NodeId>>;

    /// Returns all live edge IDs visible in this snapshot.
    fn all_edge_ids(&self) -> Result<Vec<EdgeId>>;

    /// Returns `true` if the node exists in this snapshot.
    fn contains_node(&self, id: NodeId) -> Result<bool>;

    /// Fetches a live node record in this snapshot, or `Ok(None)` if absent.
    fn get_node(&self, id: NodeId) -> Result<Option<NodeRecord>>;

    /// Fetches a live edge record in this snapshot, or `Ok(None)` if absent.
    fn get_edge(&self, id: EdgeId) -> Result<Option<EdgeRecord>>;

    /// Returns incident edges for `node_id` matching `direction` and optional relationship type.
    fn incident_edges(
        &self,
        node_id: NodeId,
        direction: Direction,
        rel_type: Option<RelTypeId>,
    ) -> Result<Vec<EdgeRecord>>;

    /// Returns the total live node count.
    fn node_count(&self) -> Result<u64>;

    /// Returns the total live edge count.
    fn edge_count(&self) -> Result<u64>;
}
