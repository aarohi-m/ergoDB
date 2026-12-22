//! Persistent page-based storage engine (`PagedStorage`) backed by:
//! `LOCK`, `manifest`, `nodes.dat`, `edges.dat`, `properties.dat`, and `indexes/catalog.dat`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use chrono::Utc;
use ergo_core::{
    CompactionReport, DbConfig, DeleteMode, Direction, EdgeId, EdgePatch, EdgeRecord, ErgoError,
    IntegrityReport, LabelId, NodeId, NodePatch, NodeRecord, PropKeyId, RelTypeId, Result,
    SchemaSnapshot, StorageMode, StorageStats, TxnId, Value,
};
use parking_lot::Mutex;

use crate::buffer_pool::{BufferPool, FileKind};
use crate::catalog_store::CatalogStore;
use crate::codec::{decode_labels, decode_properties, encode_labels, encode_properties};
use crate::compaction::compact_properties;
use crate::edge_store::{
    EDGE_RECORD_SIZE, RawEdgeSlot, edges_per_page, read_edge_slot, write_edge_slot,
};
use crate::integrity::verify_paged_storage;
use crate::lock::DbFileLock;
use crate::manifest::Manifest;
use crate::node_store::{
    NODE_RECORD_SIZE, RawNodeSlot, SlotState, nodes_per_page, read_node_slot, write_node_slot,
};
use crate::page::{PAGE_HEADER_SIZE, PageType};
use crate::pager::Pager;
use crate::prop_store::{BlobRef, PropertyStore};
use crate::traits::StorageBackend;

struct PagedState {
    manifest: Manifest,
    catalog: CatalogStore,
    prop_store: PropertyStore,
    dedup_threshold: usize,
    read_only: bool,
}

impl PagedState {
    fn put_blob(&mut self, pool: &BufferPool, data: &[u8]) -> Result<BlobRef> {
        let mut dedup_dirty = false;
        let ptr = self.prop_store.put_blob(
            pool,
            &mut self.manifest.prop_free_head,
            &mut self.catalog.dedup,
            &mut dedup_dirty,
            data,
        )?;
        if dedup_dirty {
            self.catalog.mark_dirty();
        }
        Ok(ptr)
    }

    fn free_blob(&mut self, pool: &BufferPool, ptr: BlobRef) -> Result<()> {
        let mut dedup_dirty = false;
        self.prop_store.free_blob(
            pool,
            &mut self.manifest.prop_free_head,
            &mut self.catalog.dedup,
            &mut dedup_dirty,
            ptr,
        )?;
        if dedup_dirty {
            self.catalog.mark_dirty();
        }
        Ok(())
    }
}

/// Persistent graph storage engine with CRC32-verified pages, buffer pool eviction,
/// doubly-linked adjacency lists, overflow property chaining, and OS file locking.
pub struct PagedStorage {
    data_dir: PathBuf,
    _lock: DbFileLock,
    pool: BufferPool,
    state: Mutex<PagedState>,
}

struct NewEdgeArgs {
    id: EdgeId,
    src: NodeId,
    dst: NodeId,
    rel_type: RelTypeId,
    weight: Option<f64>,
    properties: BTreeMap<PropKeyId, Value>,
    txn_id: TxnId,
}

impl PagedStorage {
    /// Opens an existing persistent database directory or initializes a new one.
    pub fn open(data_dir: impl AsRef<Path>, config: &DbConfig) -> Result<Self> {
        config.validate()?;
        let data_dir = data_dir.as_ref().to_path_buf();
        let manifest_path = data_dir.join("manifest");
        let exists = manifest_path.exists();

        if !exists && config.read_only {
            return Err(ErgoError::InvalidInput(format!(
                "cannot open nonexistent database '{}' in read-only mode",
                data_dir.display()
            )));
        }

        if !exists {
            std::fs::create_dir_all(data_dir.join("indexes"))?;
            std::fs::create_dir_all(data_dir.join("wal"))?;
            std::fs::create_dir_all(data_dir.join("snapshots"))?;
        }

        let lock = DbFileLock::acquire(&data_dir, config.read_only)?;

        let (manifest, catalog) = if exists {
            let m = Manifest::load(&data_dir)?;
            if m.page_size as usize != config.page_size {
                return Err(ErgoError::InvalidConfig(format!(
                    "configured page_size {} does not match database manifest page_size {}",
                    config.page_size, m.page_size
                )));
            }
            let c = CatalogStore::load(&data_dir)?;
            (m, c)
        } else {
            let m = Manifest::new(config.page_size);
            let mut c = CatalogStore::new();
            c.save_atomic(&data_dir, true)?;
            m.save_atomic(&data_dir)?;
            (m, c)
        };

        let create_files = !exists && !config.read_only;
        let page_size = manifest.page_size as usize;
        let nodes_pager = Pager::open(
            &data_dir.join("nodes.dat"),
            page_size,
            create_files,
            config.read_only,
        )?;
        let edges_pager = Pager::open(
            &data_dir.join("edges.dat"),
            page_size,
            create_files,
            config.read_only,
        )?;
        let props_pager = Pager::open(
            &data_dir.join("properties.dat"),
            page_size,
            create_files,
            config.read_only,
        )?;

        let pool = BufferPool::new(
            config.buffer_pool_pages,
            page_size,
            config.read_only,
            nodes_pager,
            edges_pager,
            props_pager,
        );

        let mut prop_store = PropertyStore::new(page_size, config.blob_dedup_threshold_bytes);
        prop_store.scan_slotted_hints(&pool)?;

        Ok(Self {
            data_dir,
            _lock: lock,
            pool,
            state: Mutex::new(PagedState {
                manifest,
                catalog,
                prop_store,
                dedup_threshold: config.blob_dedup_threshold_bytes,
                read_only: config.read_only,
            }),
        })
    }

    /// Filesystem directory backing this storage engine.
    #[must_use]
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Returns a cloned copy of the current manifest (used by Phase 3 transaction recovery).
    #[must_use]
    pub fn manifest_snapshot(&self) -> Manifest {
        self.state.lock().manifest.clone()
    }

    /// Sets the ambient WAL LSN stamped onto pages modified during commit/redo.
    pub fn set_current_lsn(&self, lsn: ergo_core::Lsn) {
        self.pool.set_current_lsn(lsn);
    }

    /// Returns the `page_lsn` stored on the page backing `node_id`, if present on disk/pool.
    pub fn node_page_lsn(&self, id: NodeId) -> Result<Option<ergo_core::Lsn>> {
        let _state = self.state.lock();
        let (page_id, _) = crate::node_store::node_location(self.pool.page_size(), id)?;
        if page_id.get() >= self.pool.page_count(FileKind::Nodes) {
            return Ok(None);
        }
        let lsn = self
            .pool
            .with_page(FileKind::Nodes, page_id, |page| Ok(page.page_lsn()))?;
        Ok(Some(lsn))
    }

    /// Flushes and syncs all dirty data pages and atomically advances manifest checkpoint state.
    pub fn persist_checkpoint(
        &self,
        checkpoint_lsn: ergo_core::Lsn,
        next_txn_id: TxnId,
    ) -> Result<()> {
        let mut state = self.state.lock();
        if state.read_only {
            return Err(ErgoError::ReadOnly);
        }
        if checkpoint_lsn.get() > state.manifest.checkpoint_lsn.get() {
            state.manifest.checkpoint_lsn = checkpoint_lsn;
        }
        if next_txn_id.get() > state.manifest.next_txn_id.get() {
            state.manifest.next_txn_id = next_txn_id;
        }
        self.flush_inner(&mut state, true)
    }

    /// Helper to materialize a `NodeRecord` from a raw node slot.
    fn materialize_node(&self, state: &PagedState, slot: RawNodeSlot) -> Result<NodeRecord> {
        let label_bytes = state.prop_store.read_blob(&self.pool, slot.labels_ptr)?;
        let prop_bytes = state.prop_store.read_blob(&self.pool, slot.props_ptr)?;
        Ok(NodeRecord {
            id: slot.id,
            labels: decode_labels(&label_bytes)?,
            properties: decode_properties(&prop_bytes)?,
            meta: slot.meta(),
        })
    }

    /// Helper to materialize an `EdgeRecord` from a raw edge slot.
    fn materialize_edge(&self, state: &PagedState, slot: RawEdgeSlot) -> Result<EdgeRecord> {
        let prop_bytes = state.prop_store.read_blob(&self.pool, slot.props_ptr)?;
        Ok(EdgeRecord {
            id: slot.id,
            src: slot.src,
            dst: slot.dst,
            rel_type: slot.rel_type,
            weight: slot.weight,
            properties: decode_properties(&prop_bytes)?,
            meta: slot.meta(),
        })
    }

    fn link_and_write_edge(&self, state: &mut PagedState, args: NewEdgeArgs) -> Result<EdgeRecord> {
        let NewEdgeArgs {
            id,
            src,
            dst,
            rel_type,
            weight,
            properties,
            txn_id,
        } = args;
        let Some(mut src_slot) = read_node_slot(&self.pool, src)? else {
            return Err(ErgoError::ReferentialIntegrity(format!(
                "source node {src} does not exist"
            )));
        };
        if src_slot.state != SlotState::Live {
            return Err(ErgoError::ReferentialIntegrity(format!(
                "source node {src} is deleted"
            )));
        }
        let dst_slot_check = read_node_slot(&self.pool, dst)?.ok_or_else(|| {
            ErgoError::ReferentialIntegrity(format!("destination node {dst} does not exist"))
        })?;
        if dst_slot_check.state != SlotState::Live {
            return Err(ErgoError::ReferentialIntegrity(format!(
                "destination node {dst} is deleted"
            )));
        }

        let prop_bytes = encode_properties(&properties)?;
        let mut dedup_dirty = false;
        let props_ptr = state.prop_store.put_blob(
            &self.pool,
            &mut state.manifest.prop_free_head,
            &mut state.catalog.dedup,
            &mut dedup_dirty,
            &prop_bytes,
        )?;
        if dedup_dirty {
            state.catalog.mark_dirty();
        }

        let now = Utc::now();
        // Step 1: Link into src's outgoing chain.
        let old_out_head = src_slot.first_out_edge;
        let mut edge_slot = RawEdgeSlot {
            state: SlotState::Live,
            rel_type,
            id,
            src,
            dst,
            weight,
            props_ptr,
            out_prev: None,
            out_next: old_out_head,
            in_prev: None,
            in_next: None,
            created_at: now,
            updated_at: now,
            created_txn: txn_id,
            version: 1,
        };
        write_edge_slot(&self.pool, &mut state.manifest.edge_free_head, &edge_slot)?;
        if let Some(prev_head_id) = old_out_head
            && let Some(mut prev_head) = read_edge_slot(&self.pool, prev_head_id)?
        {
            prev_head.out_prev = Some(id);
            write_edge_slot(&self.pool, &mut state.manifest.edge_free_head, &prev_head)?;
        }
        src_slot.first_out_edge = Some(id);
        write_node_slot(&self.pool, &mut state.manifest.node_free_head, &src_slot)?;

        // Step 2: Reload dst freshly (handles self-loops where src == dst safely!).
        let mut dst_slot = read_node_slot(&self.pool, dst)?
            .ok_or_else(|| ErgoError::Corruption(format!("destination node {dst} vanished")))?;
        let old_in_head = dst_slot.first_in_edge;
        edge_slot.in_next = old_in_head;
        write_edge_slot(&self.pool, &mut state.manifest.edge_free_head, &edge_slot)?;
        if let Some(prev_in_id) = old_in_head
            && let Some(mut prev_in) = read_edge_slot(&self.pool, prev_in_id)?
        {
            prev_in.in_prev = Some(id);
            write_edge_slot(&self.pool, &mut state.manifest.edge_free_head, &prev_in)?;
        }
        dst_slot.first_in_edge = Some(id);
        write_node_slot(&self.pool, &mut state.manifest.node_free_head, &dst_slot)?;

        state.manifest.live_edge_count = state.manifest.live_edge_count.saturating_add(1);
        Ok(EdgeRecord {
            id,
            src,
            dst,
            rel_type,
            weight,
            properties,
            meta: edge_slot.meta(),
        })
    }

    fn unlink_and_delete_edge(&self, state: &mut PagedState, id: EdgeId) -> Result<()> {
        let Some(mut edge) = read_edge_slot(&self.pool, id)? else {
            return Err(ErgoError::EdgeNotFound(id));
        };
        if edge.state != SlotState::Live {
            return Err(ErgoError::EdgeNotFound(id));
        }

        // Step 1: Unlink from src outgoing chain.
        if let Some(prev_id) = edge.out_prev {
            if let Some(mut prev) = read_edge_slot(&self.pool, prev_id)? {
                prev.out_next = edge.out_next;
                write_edge_slot(&self.pool, &mut state.manifest.edge_free_head, &prev)?;
            }
        } else if let Some(mut src_node) = read_node_slot(&self.pool, edge.src)? {
            src_node.first_out_edge = edge.out_next;
            write_node_slot(&self.pool, &mut state.manifest.node_free_head, &src_node)?;
        }
        if let Some(next_id) = edge.out_next
            && let Some(mut next) = read_edge_slot(&self.pool, next_id)?
        {
            next.out_prev = edge.out_prev;
            write_edge_slot(&self.pool, &mut state.manifest.edge_free_head, &next)?;
        }

        // Reload edge in case next/prev updates touched nothing else, and reload dst freshly
        // so self-loops (`src == dst`) never lose the updated `first_out_edge`!
        let fresh_edge = read_edge_slot(&self.pool, id)?
            .ok_or_else(|| ErgoError::Corruption(format!("edge {id} vanished during unlink")))?;
        if let Some(prev_id) = fresh_edge.in_prev {
            if let Some(mut prev) = read_edge_slot(&self.pool, prev_id)? {
                prev.in_next = fresh_edge.in_next;
                write_edge_slot(&self.pool, &mut state.manifest.edge_free_head, &prev)?;
            }
        } else if let Some(mut dst_node) = read_node_slot(&self.pool, fresh_edge.dst)? {
            dst_node.first_in_edge = fresh_edge.in_next;
            write_node_slot(&self.pool, &mut state.manifest.node_free_head, &dst_node)?;
        }
        if let Some(next_id) = fresh_edge.in_next
            && let Some(mut next) = read_edge_slot(&self.pool, next_id)?
        {
            next.in_prev = fresh_edge.in_prev;
            write_edge_slot(&self.pool, &mut state.manifest.edge_free_head, &next)?;
        }

        // Free property blob and tombstone edge slot.
        let mut dedup_dirty = false;
        state.prop_store.free_blob(
            &self.pool,
            &mut state.manifest.prop_free_head,
            &mut state.catalog.dedup,
            &mut dedup_dirty,
            fresh_edge.props_ptr,
        )?;
        if dedup_dirty {
            state.catalog.mark_dirty();
        }
        edge.state = SlotState::Tombstone;
        edge.props_ptr = BlobRef::NONE;
        edge.out_prev = None;
        edge.out_next = None;
        edge.in_prev = None;
        edge.in_next = None;
        write_edge_slot(&self.pool, &mut state.manifest.edge_free_head, &edge)?;
        state.manifest.live_edge_count = state.manifest.live_edge_count.saturating_sub(1);
        Ok(())
    }

    fn collect_chain_ids(&self, head: Option<EdgeId>, is_out: bool) -> Result<Vec<EdgeId>> {
        let mut ids = Vec::new();
        let mut cur = head;
        let max_steps = self
            .pool
            .page_count(FileKind::Edges)
            .saturating_mul(edges_per_page(self.pool.page_size()) as u64)
            .saturating_add(1);
        let mut steps = 0u64;
        while let Some(eid) = cur {
            steps += 1;
            if steps > max_steps {
                return Err(ErgoError::Corruption(format!(
                    "cycle detected traversing adjacency chain at edge {eid}"
                )));
            }
            let slot = read_edge_slot(&self.pool, eid)?
                .ok_or_else(|| ErgoError::Corruption(format!("dangling adjacency edge {eid}")))?;
            if slot.state != SlotState::Live {
                return Err(ErgoError::Corruption(format!(
                    "adjacency chain references deleted edge {eid}"
                )));
            }
            ids.push(eid);
            cur = if is_out { slot.out_next } else { slot.in_next };
        }
        Ok(ids)
    }

    fn flush_inner(&self, state: &mut PagedState, sync: bool) -> Result<()> {
        if state.read_only {
            return Ok(());
        }
        self.pool.flush_all(sync)?;
        state.manifest.node_page_count = self.pool.page_count(FileKind::Nodes);
        state.manifest.edge_page_count = self.pool.page_count(FileKind::Edges);
        state.manifest.prop_page_count = self.pool.page_count(FileKind::Properties);
        state.catalog.save_atomic(&self.data_dir, sync)?;
        state.manifest.save_atomic(&self.data_dir)?;
        Ok(())
    }
}

impl Drop for PagedStorage {
    fn drop(&mut self) {
        let mut state = self.state.lock();
        if !state.read_only {
            let _ = self.flush_inner(&mut state, true);
        }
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

impl StorageBackend for PagedStorage {
    fn is_read_only(&self) -> bool {
        self.state.lock().read_only
    }

    fn get_or_create_label(&self, name: &str) -> Result<LabelId> {
        let mut state = self.state.lock();
        if state.read_only {
            return Err(ErgoError::ReadOnly);
        }
        state.catalog.get_or_create_label(name)
    }

    fn label_id(&self, name: &str) -> Option<LabelId> {
        self.state.lock().catalog.label_id(name)
    }

    fn label_name(&self, id: LabelId) -> Option<String> {
        self.state.lock().catalog.label_name(id)
    }

    fn get_or_create_rel_type(&self, name: &str) -> Result<RelTypeId> {
        let mut state = self.state.lock();
        if state.read_only {
            return Err(ErgoError::ReadOnly);
        }
        state.catalog.get_or_create_rel_type(name)
    }

    fn rel_type_id(&self, name: &str) -> Option<RelTypeId> {
        self.state.lock().catalog.rel_type_id(name)
    }

    fn rel_type_name(&self, id: RelTypeId) -> Option<String> {
        self.state.lock().catalog.rel_type_name(id)
    }

    fn get_or_create_prop_key(&self, name: &str) -> Result<PropKeyId> {
        let mut state = self.state.lock();
        if state.read_only {
            return Err(ErgoError::ReadOnly);
        }
        state.catalog.get_or_create_prop_key(name)
    }

    fn prop_key_id(&self, name: &str) -> Option<PropKeyId> {
        self.state.lock().catalog.prop_key_id(name)
    }

    fn prop_key_name(&self, id: PropKeyId) -> Option<String> {
        self.state.lock().catalog.prop_key_name(id)
    }

    fn schema_snapshot(&self) -> SchemaSnapshot {
        self.state.lock().catalog.schema_snapshot()
    }

    fn create_node(
        &self,
        labels: Vec<LabelId>,
        properties: BTreeMap<PropKeyId, Value>,
        txn_id: TxnId,
    ) -> Result<NodeRecord> {
        let labels = normalize_labels(labels)?;
        validate_props(&properties)?;
        let mut state = self.state.lock();
        if state.read_only {
            return Err(ErgoError::ReadOnly);
        }
        let id = NodeId(state.manifest.next_node_id);
        let label_bytes = encode_labels(&labels);
        let prop_bytes = encode_properties(&properties)?;
        let labels_ptr = state.put_blob(&self.pool, &label_bytes)?;
        let props_ptr = state.put_blob(&self.pool, &prop_bytes)?;
        let now = Utc::now();
        let slot = RawNodeSlot {
            state: SlotState::Live,
            id,
            first_out_edge: None,
            first_in_edge: None,
            labels_ptr,
            props_ptr,
            created_at: now,
            updated_at: now,
            created_txn: txn_id,
            version: 1,
        };
        write_node_slot(&self.pool, &mut state.manifest.node_free_head, &slot)?;
        state.manifest.next_node_id = id.get().saturating_add(1);
        state.manifest.live_node_count = state.manifest.live_node_count.saturating_add(1);
        Ok(NodeRecord {
            id,
            labels,
            properties,
            meta: slot.meta(),
        })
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
        let mut state = self.state.lock();
        if state.read_only {
            return Err(ErgoError::ReadOnly);
        }
        if let Some(existing) = read_node_slot(&self.pool, id)?
            && existing.state == SlotState::Live
        {
            return Err(ErgoError::DuplicateNodeId(id));
        }
        let label_bytes = encode_labels(&labels);
        let prop_bytes = encode_properties(&properties)?;
        let labels_ptr = state.put_blob(&self.pool, &label_bytes)?;
        let props_ptr = state.put_blob(&self.pool, &prop_bytes)?;
        let now = Utc::now();
        let slot = RawNodeSlot {
            state: SlotState::Live,
            id,
            first_out_edge: None,
            first_in_edge: None,
            labels_ptr,
            props_ptr,
            created_at: now,
            updated_at: now,
            created_txn: txn_id,
            version: 1,
        };
        write_node_slot(&self.pool, &mut state.manifest.node_free_head, &slot)?;
        if id.get() >= state.manifest.next_node_id {
            state.manifest.next_node_id = id.get().saturating_add(1);
        }
        state.manifest.live_node_count = state.manifest.live_node_count.saturating_add(1);
        Ok(NodeRecord {
            id,
            labels,
            properties,
            meta: slot.meta(),
        })
    }

    fn get_node(&self, id: NodeId) -> Result<Option<NodeRecord>> {
        if !id.is_valid() {
            return Err(ErgoError::InvalidInput("NodeId(0) is invalid".into()));
        }
        let state = self.state.lock();
        let Some(slot) = read_node_slot(&self.pool, id)? else {
            return Ok(None);
        };
        if slot.state != SlotState::Live {
            return Ok(None);
        }
        Ok(Some(self.materialize_node(&state, slot)?))
    }

    fn node_exists(&self, id: NodeId) -> Result<bool> {
        if !id.is_valid() {
            return Err(ErgoError::InvalidInput("NodeId(0) is invalid".into()));
        }
        let _state = self.state.lock();
        Ok(matches!(
            read_node_slot(&self.pool, id)?,
            Some(slot) if slot.state == SlotState::Live
        ))
    }

    fn update_node(&self, id: NodeId, patch: NodePatch) -> Result<NodeRecord> {
        validate_props(&patch.set_properties)?;
        for &l in &patch.add_labels {
            if !l.is_valid() {
                return Err(ErgoError::InvalidInput("LabelId(0) is invalid".into()));
            }
        }
        let mut state = self.state.lock();
        if state.read_only {
            return Err(ErgoError::ReadOnly);
        }
        let Some(mut slot) = read_node_slot(&self.pool, id)? else {
            return Err(ErgoError::NodeNotFound(id));
        };
        if slot.state != SlotState::Live {
            return Err(ErgoError::NodeNotFound(id));
        }

        let mut node = self.materialize_node(&state, slot)?;
        let old_labels_ptr = slot.labels_ptr;
        let old_props_ptr = slot.props_ptr;
        let mut labels_changed = false;
        let mut props_changed = false;

        if !patch.remove_labels.is_empty() {
            let before = node.labels.len();
            node.labels.retain(|l| !patch.remove_labels.contains(l));
            if node.labels.len() != before {
                labels_changed = true;
            }
        }
        if !patch.add_labels.is_empty() {
            node.labels.extend(patch.add_labels);
            node.labels.sort_unstable();
            node.labels.dedup();
            labels_changed = true;
        }
        for k in patch.remove_properties {
            if node.properties.remove(&k).is_some() {
                props_changed = true;
            }
        }
        if !patch.set_properties.is_empty() {
            for (k, v) in patch.set_properties {
                node.properties.insert(k, v);
            }
            props_changed = true;
        }

        if labels_changed {
            let label_bytes = encode_labels(&node.labels);
            slot.labels_ptr = state.put_blob(&self.pool, &label_bytes)?;
            state.free_blob(&self.pool, old_labels_ptr)?;
        }
        if props_changed {
            let prop_bytes = encode_properties(&node.properties)?;
            slot.props_ptr = state.put_blob(&self.pool, &prop_bytes)?;
            state.free_blob(&self.pool, old_props_ptr)?;
        }
        let now = Utc::now();
        slot.updated_at = now;
        slot.version = slot.version.saturating_add(1);
        write_node_slot(&self.pool, &mut state.manifest.node_free_head, &slot)?;
        node.meta = slot.meta();
        Ok(node)
    }

    fn delete_node(&self, id: NodeId, mode: DeleteMode) -> Result<Vec<EdgeId>> {
        let mut state = self.state.lock();
        if state.read_only {
            return Err(ErgoError::ReadOnly);
        }
        let Some(mut slot) = read_node_slot(&self.pool, id)? else {
            return Err(ErgoError::NodeNotFound(id));
        };
        if slot.state != SlotState::Live {
            return Err(ErgoError::NodeNotFound(id));
        }

        let mut incident = self.collect_chain_ids(slot.first_out_edge, true)?;
        let in_ids = self.collect_chain_ids(slot.first_in_edge, false)?;
        for eid in in_ids {
            if !incident.contains(&eid) {
                incident.push(eid);
            }
        }
        if !incident.is_empty() && mode == DeleteMode::Restrict {
            return Err(ErgoError::NodeHasEdges(id));
        }

        for &eid in &incident {
            self.unlink_and_delete_edge(&mut state, eid)?;
        }

        // Reload node slot after unlinking incident edges.
        slot = read_node_slot(&self.pool, id)?
            .ok_or_else(|| ErgoError::Corruption(format!("node {id} vanished during delete")))?;
        state.free_blob(&self.pool, slot.labels_ptr)?;
        state.free_blob(&self.pool, slot.props_ptr)?;
        slot.state = SlotState::Tombstone;
        slot.first_out_edge = None;
        slot.first_in_edge = None;
        slot.labels_ptr = BlobRef::NONE;
        slot.props_ptr = BlobRef::NONE;
        write_node_slot(&self.pool, &mut state.manifest.node_free_head, &slot)?;
        state.manifest.live_node_count = state.manifest.live_node_count.saturating_sub(1);
        Ok(incident)
    }

    fn all_node_ids(&self) -> Result<Vec<NodeId>> {
        let _state = self.state.lock();
        let page_size = self.pool.page_size();
        let per_page = nodes_per_page(page_size);
        let mut ids = Vec::new();
        for raw in 0..self.pool.page_count(FileKind::Nodes) {
            let pid = ergo_core::PageId(raw);
            self.pool.with_page(FileKind::Nodes, pid, |page| {
                if page.page_type()? != PageType::Node {
                    return Ok(());
                }
                for s in 0..per_page {
                    let off = PAGE_HEADER_SIZE + s * NODE_RECORD_SIZE;
                    if let Some(slot) =
                        RawNodeSlot::decode(&page.as_bytes()[off..off + NODE_RECORD_SIZE])?
                        && slot.state == SlotState::Live
                    {
                        ids.push(slot.id);
                    }
                }
                Ok(())
            })?;
        }
        ids.sort_unstable();
        Ok(ids)
    }

    fn node_count(&self) -> Result<u64> {
        Ok(self.state.lock().manifest.live_node_count)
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
        let mut state = self.state.lock();
        if state.read_only {
            return Err(ErgoError::ReadOnly);
        }
        let id = EdgeId(state.manifest.next_edge_id);
        let edge = self.link_and_write_edge(
            &mut state,
            NewEdgeArgs {
                id,
                src,
                dst,
                rel_type,
                weight,
                properties,
                txn_id,
            },
        )?;
        state.manifest.next_edge_id = id.get().saturating_add(1);
        Ok(edge)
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
        let mut state = self.state.lock();
        if state.read_only {
            return Err(ErgoError::ReadOnly);
        }
        if let Some(existing) = read_edge_slot(&self.pool, id)?
            && existing.state == SlotState::Live
        {
            return Err(ErgoError::DuplicateEdgeId(id));
        }
        let edge = self.link_and_write_edge(
            &mut state,
            NewEdgeArgs {
                id,
                src,
                dst,
                rel_type,
                weight,
                properties,
                txn_id,
            },
        )?;
        if id.get() >= state.manifest.next_edge_id {
            state.manifest.next_edge_id = id.get().saturating_add(1);
        }
        Ok(edge)
    }

    fn get_edge(&self, id: EdgeId) -> Result<Option<EdgeRecord>> {
        if !id.is_valid() {
            return Err(ErgoError::InvalidInput("EdgeId(0) is invalid".into()));
        }
        let state = self.state.lock();
        let Some(slot) = read_edge_slot(&self.pool, id)? else {
            return Ok(None);
        };
        if slot.state != SlotState::Live {
            return Ok(None);
        }
        Ok(Some(self.materialize_edge(&state, slot)?))
    }

    fn edge_exists(&self, id: EdgeId) -> Result<bool> {
        if !id.is_valid() {
            return Err(ErgoError::InvalidInput("EdgeId(0) is invalid".into()));
        }
        let _state = self.state.lock();
        Ok(matches!(
            read_edge_slot(&self.pool, id)?,
            Some(slot) if slot.state == SlotState::Live
        ))
    }

    fn update_edge(&self, id: EdgeId, patch: EdgePatch) -> Result<EdgeRecord> {
        if let Some(w) = patch.weight {
            validate_weight(w)?;
        }
        validate_props(&patch.set_properties)?;
        let mut state = self.state.lock();
        if state.read_only {
            return Err(ErgoError::ReadOnly);
        }
        let Some(mut slot) = read_edge_slot(&self.pool, id)? else {
            return Err(ErgoError::EdgeNotFound(id));
        };
        if slot.state != SlotState::Live {
            return Err(ErgoError::EdgeNotFound(id));
        }

        let mut edge = self.materialize_edge(&state, slot)?;
        let old_props_ptr = slot.props_ptr;
        let mut props_changed = false;

        if let Some(w) = patch.weight {
            slot.weight = w;
            edge.weight = w;
        }
        for k in patch.remove_properties {
            if edge.properties.remove(&k).is_some() {
                props_changed = true;
            }
        }
        if !patch.set_properties.is_empty() {
            for (k, v) in patch.set_properties {
                edge.properties.insert(k, v);
            }
            props_changed = true;
        }

        if props_changed {
            let prop_bytes = encode_properties(&edge.properties)?;
            slot.props_ptr = state.put_blob(&self.pool, &prop_bytes)?;
            state.free_blob(&self.pool, old_props_ptr)?;
        }
        slot.updated_at = Utc::now();
        slot.version = slot.version.saturating_add(1);
        write_edge_slot(&self.pool, &mut state.manifest.edge_free_head, &slot)?;
        edge.meta = slot.meta();
        Ok(edge)
    }

    fn delete_edge(&self, id: EdgeId) -> Result<()> {
        let mut state = self.state.lock();
        if state.read_only {
            return Err(ErgoError::ReadOnly);
        }
        self.unlink_and_delete_edge(&mut state, id)
    }

    fn incident_edges(
        &self,
        node_id: NodeId,
        direction: Direction,
        rel_type: Option<RelTypeId>,
    ) -> Result<Vec<EdgeRecord>> {
        let state = self.state.lock();
        let Some(node_slot) = read_node_slot(&self.pool, node_id)? else {
            return Err(ErgoError::NodeNotFound(node_id));
        };
        if node_slot.state != SlotState::Live {
            return Err(ErgoError::NodeNotFound(node_id));
        }
        let mut out = Vec::new();
        if matches!(direction, Direction::Outgoing | Direction::Both) {
            for eid in self.collect_chain_ids(node_slot.first_out_edge, true)? {
                if let Some(eslot) = read_edge_slot(&self.pool, eid)?
                    && rel_type.is_none_or(|rt| rt == eslot.rel_type)
                {
                    out.push(self.materialize_edge(&state, eslot)?);
                }
            }
        }
        if matches!(direction, Direction::Incoming | Direction::Both) {
            for eid in self.collect_chain_ids(node_slot.first_in_edge, false)? {
                if let Some(eslot) = read_edge_slot(&self.pool, eid)? {
                    if direction == Direction::Both && eslot.src == eslot.dst {
                        continue; // Self-loop already emitted in outgoing pass.
                    }
                    if rel_type.is_none_or(|rt| rt == eslot.rel_type) {
                        out.push(self.materialize_edge(&state, eslot)?);
                    }
                }
            }
        }
        out.sort_by_key(|e| e.id);
        Ok(out)
    }

    fn all_edge_ids(&self) -> Result<Vec<EdgeId>> {
        let _state = self.state.lock();
        let page_size = self.pool.page_size();
        let per_page = edges_per_page(page_size);
        let mut ids = Vec::new();
        for raw in 0..self.pool.page_count(FileKind::Edges) {
            let pid = ergo_core::PageId(raw);
            self.pool.with_page(FileKind::Edges, pid, |page| {
                if page.page_type()? != PageType::Edge {
                    return Ok(());
                }
                for s in 0..per_page {
                    let off = PAGE_HEADER_SIZE + s * EDGE_RECORD_SIZE;
                    if let Some(slot) =
                        RawEdgeSlot::decode(&page.as_bytes()[off..off + EDGE_RECORD_SIZE])?
                        && slot.state == SlotState::Live
                    {
                        ids.push(slot.id);
                    }
                }
                Ok(())
            })?;
        }
        ids.sort_unstable();
        Ok(ids)
    }

    fn edge_count(&self) -> Result<u64> {
        Ok(self.state.lock().manifest.live_edge_count)
    }

    fn flush(&self) -> Result<()> {
        let mut state = self.state.lock();
        self.flush_inner(&mut state, false)
    }

    fn sync(&self) -> Result<()> {
        let mut state = self.state.lock();
        self.flush_inner(&mut state, true)
    }

    fn stats(&self) -> Result<StorageStats> {
        let state = self.state.lock();
        Ok(StorageStats {
            mode: StorageMode::Persistent,
            page_size: self.pool.page_size(),
            node_count: state.manifest.live_node_count,
            edge_count: state.manifest.live_edge_count,
            label_count: state.catalog.label_count(),
            rel_type_count: state.catalog.rel_type_count(),
            prop_key_count: state.catalog.prop_key_count(),
            disk_bytes: self.pool.total_disk_bytes(),
            buffer_pool: self.pool.stats(),
            dedup_blob_count: state.catalog.dedup_blob_count(),
        })
    }

    fn verify_integrity(&self) -> Result<IntegrityReport> {
        let state = self.state.lock();
        Ok(verify_paged_storage(
            &self.pool,
            &state.manifest,
            &state.prop_store,
        ))
    }

    fn compact(&self) -> Result<CompactionReport> {
        let mut state = self.state.lock();
        if state.read_only {
            return Err(ErgoError::ReadOnly);
        }
        let threshold = state.dedup_threshold;
        let PagedState {
            manifest,
            catalog,
            prop_store,
            ..
        } = &mut *state;
        let report = compact_properties(
            &self.data_dir,
            &self.pool,
            manifest,
            catalog,
            prop_store,
            threshold,
        )?;
        self.flush_inner(&mut state, true)?;
        Ok(report)
    }
}
