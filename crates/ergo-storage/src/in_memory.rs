//! In-memory storage backend implementing the exact same [`StorageBackend`] contract
//! as [`crate::PagedStorage`].

use std::collections::{BTreeMap, BTreeSet};

use chrono::Utc;
use ergo_core::{
    BufferPoolStats, CompactionReport, DeleteMode, Direction, EdgeId, EdgePatch, EdgeRecord,
    EntityMeta, ErgoError, IntegrityReport, LabelId, NodeId, NodePatch, NodeRecord, PropKeyId,
    RelTypeId, Result, SchemaSnapshot, StorageMode, StorageStats, TxnId, Value,
};
use parking_lot::RwLock;

use crate::catalog_store::CatalogStore;
use crate::traits::StorageBackend;

struct InMemState {
    read_only: bool,
    catalog: CatalogStore,
    next_node_id: u64,
    next_edge_id: u64,
    nodes: BTreeMap<NodeId, NodeRecord>,
    edges: BTreeMap<EdgeId, EdgeRecord>,
    out_adj: BTreeMap<NodeId, BTreeSet<EdgeId>>,
    in_adj: BTreeMap<NodeId, BTreeSet<EdgeId>>,
}

/// Volatile in-memory graph storage for tests and temporary graphs.
pub struct InMemoryStorage {
    state: RwLock<InMemState>,
}

impl Default for InMemoryStorage {
    fn default() -> Self {
        Self::new()
    }
}

impl InMemoryStorage {
    /// Creates an empty read-write in-memory storage backend.
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: RwLock::new(InMemState {
                read_only: false,
                catalog: CatalogStore::new(),
                next_node_id: 1,
                next_edge_id: 1,
                nodes: BTreeMap::new(),
                edges: BTreeMap::new(),
                out_adj: BTreeMap::new(),
                in_adj: BTreeMap::new(),
            }),
        }
    }

    /// Creates a read-only snapshot wrapper (used in tests for read-only enforcement).
    #[must_use]
    pub fn with_read_only(read_only: bool) -> Self {
        let storage = Self::new();
        storage.state.write().read_only = read_only;
        storage
    }
}

fn normalize_labels(mut labels: Vec<LabelId>) -> Result<Vec<LabelId>> {
    for &l in &labels {
        if !l.is_valid() {
            return Err(ErgoError::InvalidInput("LabelId(0) is invalid".into()));
        }
    }
    labels.sort_unstable();
    labels.dedup();
    Ok(labels)
}

fn validate_weight(weight: Option<f64>) -> Result<()> {
    if let Some(w) = weight
        && !w.is_finite()
    {
        return Err(ErgoError::InvalidInput(format!(
            "edge weight must be finite, got {w}"
        )));
    }
    Ok(())
}

fn validate_props(props: &BTreeMap<PropKeyId, Value>) -> Result<()> {
    for (&k, v) in props {
        if !k.is_valid() {
            return Err(ErgoError::InvalidInput("PropKeyId(0) is invalid".into()));
        }
        v.validate_finite_vector()?;
    }
    Ok(())
}

impl StorageBackend for InMemoryStorage {
    fn is_read_only(&self) -> bool {
        self.state.read().read_only
    }

    fn get_or_create_label(&self, name: &str) -> Result<LabelId> {
        let mut s = self.state.write();
        if s.read_only {
            return Err(ErgoError::ReadOnly);
        }
        s.catalog.get_or_create_label(name)
    }

    fn label_id(&self, name: &str) -> Option<LabelId> {
        self.state.read().catalog.label_id(name)
    }

    fn label_name(&self, id: LabelId) -> Option<String> {
        self.state.read().catalog.label_name(id)
    }

    fn get_or_create_rel_type(&self, name: &str) -> Result<RelTypeId> {
        let mut s = self.state.write();
        if s.read_only {
            return Err(ErgoError::ReadOnly);
        }
        s.catalog.get_or_create_rel_type(name)
    }

    fn rel_type_id(&self, name: &str) -> Option<RelTypeId> {
        self.state.read().catalog.rel_type_id(name)
    }

    fn rel_type_name(&self, id: RelTypeId) -> Option<String> {
        self.state.read().catalog.rel_type_name(id)
    }

    fn get_or_create_prop_key(&self, name: &str) -> Result<PropKeyId> {
        let mut s = self.state.write();
        if s.read_only {
            return Err(ErgoError::ReadOnly);
        }
        s.catalog.get_or_create_prop_key(name)
    }

    fn prop_key_id(&self, name: &str) -> Option<PropKeyId> {
        self.state.read().catalog.prop_key_id(name)
    }

    fn prop_key_name(&self, id: PropKeyId) -> Option<String> {
        self.state.read().catalog.prop_key_name(id)
    }

    fn schema_snapshot(&self) -> SchemaSnapshot {
        self.state.read().catalog.schema_snapshot()
    }

    fn create_node(
        &self,
        labels: Vec<LabelId>,
        properties: BTreeMap<PropKeyId, Value>,
        txn_id: TxnId,
    ) -> Result<NodeRecord> {
        let labels = normalize_labels(labels)?;
        validate_props(&properties)?;
        let mut s = self.state.write();
        if s.read_only {
            return Err(ErgoError::ReadOnly);
        }
        let id = NodeId(s.next_node_id);
        s.next_node_id = s
            .next_node_id
            .checked_add(1)
            .ok_or_else(|| ErgoError::CapacityExceeded("NodeId space exhausted".into()))?;
        let record = NodeRecord {
            id,
            labels,
            properties,
            meta: EntityMeta::new(Utc::now(), txn_id),
        };
        s.nodes.insert(id, record.clone());
        Ok(record)
    }

    fn create_node_with_id(
        &self,
        id: NodeId,
        labels: Vec<LabelId>,
        properties: BTreeMap<PropKeyId, Value>,
        txn_id: TxnId,
    ) -> Result<NodeRecord> {
        if !id.is_valid() {
            return Err(ErgoError::InvalidInput("NodeId(0) is invalid".into()));
        }
        let labels = normalize_labels(labels)?;
        validate_props(&properties)?;
        let mut s = self.state.write();
        if s.read_only {
            return Err(ErgoError::ReadOnly);
        }
        if s.nodes.contains_key(&id) {
            return Err(ErgoError::DuplicateNodeId(id));
        }
        let record = NodeRecord {
            id,
            labels,
            properties,
            meta: EntityMeta::new(Utc::now(), txn_id),
        };
        s.nodes.insert(id, record.clone());
        if id.get() >= s.next_node_id {
            s.next_node_id = id.get().saturating_add(1);
        }
        Ok(record)
    }

    fn get_node(&self, id: NodeId) -> Result<Option<NodeRecord>> {
        if !id.is_valid() {
            return Err(ErgoError::InvalidInput("NodeId(0) is invalid".into()));
        }
        Ok(self.state.read().nodes.get(&id).cloned())
    }

    fn node_exists(&self, id: NodeId) -> Result<bool> {
        if !id.is_valid() {
            return Err(ErgoError::InvalidInput("NodeId(0) is invalid".into()));
        }
        Ok(self.state.read().nodes.contains_key(&id))
    }

    fn update_node(&self, id: NodeId, patch: NodePatch) -> Result<NodeRecord> {
        validate_props(&patch.set_properties)?;
        for &l in &patch.add_labels {
            if !l.is_valid() {
                return Err(ErgoError::InvalidInput("LabelId(0) is invalid".into()));
            }
        }
        let mut s = self.state.write();
        if s.read_only {
            return Err(ErgoError::ReadOnly);
        }
        let node = s.nodes.get_mut(&id).ok_or(ErgoError::NodeNotFound(id))?;
        if !patch.remove_labels.is_empty() {
            node.labels.retain(|l| !patch.remove_labels.contains(l));
        }
        if !patch.add_labels.is_empty() {
            node.labels.extend(patch.add_labels);
            node.labels.sort_unstable();
            node.labels.dedup();
        }
        for k in patch.remove_properties {
            node.properties.remove(&k);
        }
        for (k, v) in patch.set_properties {
            node.properties.insert(k, v);
        }
        node.meta.bump(Utc::now());
        Ok(node.clone())
    }

    fn delete_node(&self, id: NodeId, mode: DeleteMode) -> Result<Vec<EdgeId>> {
        let mut s = self.state.write();
        if s.read_only {
            return Err(ErgoError::ReadOnly);
        }
        if !s.nodes.contains_key(&id) {
            return Err(ErgoError::NodeNotFound(id));
        }
        let mut incident: BTreeSet<EdgeId> = BTreeSet::new();
        if let Some(outs) = s.out_adj.get(&id) {
            incident.extend(outs.iter().copied());
        }
        if let Some(ins) = s.in_adj.get(&id) {
            incident.extend(ins.iter().copied());
        }
        if !incident.is_empty() && mode == DeleteMode::Restrict {
            return Err(ErgoError::NodeHasEdges(id));
        }
        let deleted: Vec<EdgeId> = incident.into_iter().collect();
        for eid in &deleted {
            if let Some(edge) = s.edges.remove(eid) {
                if let Some(outs) = s.out_adj.get_mut(&edge.src) {
                    outs.remove(eid);
                }
                if let Some(ins) = s.in_adj.get_mut(&edge.dst) {
                    ins.remove(eid);
                }
            }
        }
        s.out_adj.remove(&id);
        s.in_adj.remove(&id);
        s.nodes.remove(&id);
        Ok(deleted)
    }

    fn all_node_ids(&self) -> Result<Vec<NodeId>> {
        Ok(self.state.read().nodes.keys().copied().collect())
    }

    fn node_count(&self) -> Result<u64> {
        Ok(self.state.read().nodes.len() as u64)
    }

    fn create_edge(
        &self,
        src: NodeId,
        dst: NodeId,
        rel_type: RelTypeId,
        weight: Option<f64>,
        properties: BTreeMap<PropKeyId, Value>,
        txn_id: TxnId,
    ) -> Result<EdgeRecord> {
        if !rel_type.is_valid() {
            return Err(ErgoError::InvalidInput("RelTypeId(0) is invalid".into()));
        }
        validate_weight(weight)?;
        validate_props(&properties)?;
        let mut s = self.state.write();
        if s.read_only {
            return Err(ErgoError::ReadOnly);
        }
        if !s.nodes.contains_key(&src) {
            return Err(ErgoError::ReferentialIntegrity(format!(
                "source node {src} does not exist"
            )));
        }
        if !s.nodes.contains_key(&dst) {
            return Err(ErgoError::ReferentialIntegrity(format!(
                "destination node {dst} does not exist"
            )));
        }
        let id = EdgeId(s.next_edge_id);
        s.next_edge_id = s
            .next_edge_id
            .checked_add(1)
            .ok_or_else(|| ErgoError::CapacityExceeded("EdgeId space exhausted".into()))?;
        let record = EdgeRecord {
            id,
            src,
            dst,
            rel_type,
            weight,
            properties,
            meta: EntityMeta::new(Utc::now(), txn_id),
        };
        s.edges.insert(id, record.clone());
        s.out_adj.entry(src).or_default().insert(id);
        s.in_adj.entry(dst).or_default().insert(id);
        Ok(record)
    }

    fn create_edge_with_id(
        &self,
        id: EdgeId,
        src: NodeId,
        dst: NodeId,
        rel_type: RelTypeId,
        weight: Option<f64>,
        properties: BTreeMap<PropKeyId, Value>,
        txn_id: TxnId,
    ) -> Result<EdgeRecord> {
        if !id.is_valid() || !rel_type.is_valid() {
            return Err(ErgoError::InvalidInput(
                "EdgeId and RelTypeId must be non-zero".into(),
            ));
        }
        validate_weight(weight)?;
        validate_props(&properties)?;
        let mut s = self.state.write();
        if s.read_only {
            return Err(ErgoError::ReadOnly);
        }
        if s.edges.contains_key(&id) {
            return Err(ErgoError::DuplicateEdgeId(id));
        }
        if !s.nodes.contains_key(&src) {
            return Err(ErgoError::ReferentialIntegrity(format!(
                "source node {src} does not exist"
            )));
        }
        if !s.nodes.contains_key(&dst) {
            return Err(ErgoError::ReferentialIntegrity(format!(
                "destination node {dst} does not exist"
            )));
        }
        let record = EdgeRecord {
            id,
            src,
            dst,
            rel_type,
            weight,
            properties,
            meta: EntityMeta::new(Utc::now(), txn_id),
        };
        s.edges.insert(id, record.clone());
        s.out_adj.entry(src).or_default().insert(id);
        s.in_adj.entry(dst).or_default().insert(id);
        if id.get() >= s.next_edge_id {
            s.next_edge_id = id.get().saturating_add(1);
        }
        Ok(record)
    }

    fn get_edge(&self, id: EdgeId) -> Result<Option<EdgeRecord>> {
        if !id.is_valid() {
            return Err(ErgoError::InvalidInput("EdgeId(0) is invalid".into()));
        }
        Ok(self.state.read().edges.get(&id).cloned())
    }

    fn edge_exists(&self, id: EdgeId) -> Result<bool> {
        if !id.is_valid() {
            return Err(ErgoError::InvalidInput("EdgeId(0) is invalid".into()));
        }
        Ok(self.state.read().edges.contains_key(&id))
    }

    fn update_edge(&self, id: EdgeId, patch: EdgePatch) -> Result<EdgeRecord> {
        if let Some(w) = patch.weight {
            validate_weight(w)?;
        }
        validate_props(&patch.set_properties)?;
        let mut s = self.state.write();
        if s.read_only {
            return Err(ErgoError::ReadOnly);
        }
        let edge = s.edges.get_mut(&id).ok_or(ErgoError::EdgeNotFound(id))?;
        if let Some(w) = patch.weight {
            edge.weight = w;
        }
        for k in patch.remove_properties {
            edge.properties.remove(&k);
        }
        for (k, v) in patch.set_properties {
            edge.properties.insert(k, v);
        }
        edge.meta.bump(Utc::now());
        Ok(edge.clone())
    }

    fn delete_edge(&self, id: EdgeId) -> Result<()> {
        let mut s = self.state.write();
        if s.read_only {
            return Err(ErgoError::ReadOnly);
        }
        let edge = s.edges.remove(&id).ok_or(ErgoError::EdgeNotFound(id))?;
        if let Some(outs) = s.out_adj.get_mut(&edge.src) {
            outs.remove(&id);
        }
        if let Some(ins) = s.in_adj.get_mut(&edge.dst) {
            ins.remove(&id);
        }
        Ok(())
    }

    fn incident_edges(
        &self,
        node_id: NodeId,
        direction: Direction,
        rel_type: Option<RelTypeId>,
    ) -> Result<Vec<EdgeRecord>> {
        let s = self.state.read();
        if !s.nodes.contains_key(&node_id) {
            return Err(ErgoError::NodeNotFound(node_id));
        }
        let mut out = Vec::new();
        if matches!(direction, Direction::Outgoing | Direction::Both)
            && let Some(eids) = s.out_adj.get(&node_id)
        {
            for eid in eids {
                if let Some(edge) = s.edges.get(eid)
                    && rel_type.is_none_or(|rt| rt == edge.rel_type)
                {
                    out.push(edge.clone());
                }
            }
        }
        if matches!(direction, Direction::Incoming | Direction::Both)
            && let Some(eids) = s.in_adj.get(&node_id)
        {
            for eid in eids {
                if let Some(edge) = s.edges.get(eid) {
                    if direction == Direction::Both && edge.src == edge.dst {
                        continue; // Self-loop already emitted in outgoing pass.
                    }
                    if rel_type.is_none_or(|rt| rt == edge.rel_type) {
                        out.push(edge.clone());
                    }
                }
            }
        }
        Ok(out)
    }

    fn all_edge_ids(&self) -> Result<Vec<EdgeId>> {
        Ok(self.state.read().edges.keys().copied().collect())
    }

    fn edge_count(&self) -> Result<u64> {
        Ok(self.state.read().edges.len() as u64)
    }

    fn flush(&self) -> Result<()> {
        Ok(())
    }

    fn sync(&self) -> Result<()> {
        Ok(())
    }

    fn stats(&self) -> Result<StorageStats> {
        let s = self.state.read();
        Ok(StorageStats {
            mode: StorageMode::InMemory,
            page_size: 0,
            node_count: s.nodes.len() as u64,
            edge_count: s.edges.len() as u64,
            label_count: s.catalog.label_count(),
            rel_type_count: s.catalog.rel_type_count(),
            prop_key_count: s.catalog.prop_key_count(),
            disk_bytes: 0,
            buffer_pool: BufferPoolStats::default(),
            dedup_blob_count: 0,
        })
    }

    fn verify_integrity(&self) -> Result<IntegrityReport> {
        let s = self.state.read();
        Ok(IntegrityReport {
            ok: true,
            pages_checked: 0,
            nodes_checked: s.nodes.len() as u64,
            edges_checked: s.edges.len() as u64,
            blobs_checked: 0,
            issues: Vec::new(),
        })
    }

    fn compact(&self) -> Result<CompactionReport> {
        Ok(CompactionReport::default())
    }
}
