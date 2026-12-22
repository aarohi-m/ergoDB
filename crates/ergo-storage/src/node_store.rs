//! Fixed-size slot storage for node records in `nodes.dat`.

use chrono::{DateTime, TimeZone, Utc};
use ergo_core::{EdgeId, EntityMeta, ErgoError, Lsn, NodeId, PageId, Result, TxnId};

use crate::buffer_pool::{BufferPool, FileKind};
use crate::page::{PAGE_HEADER_SIZE, PageType};
use crate::prop_store::BlobRef;

/// Fixed byte size of every node slot in `nodes.dat`.
pub const NODE_RECORD_SIZE: usize = 96;

/// Maximum empty pages allowed to be allocated in a single explicit-ID gap jump.
const MAX_EXPLICIT_ID_GAP_PAGES: u64 = 16_384;

/// Slot lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum SlotState {
    /// Never written.
    Empty = 0,
    /// Active live record.
    Live = 1,
    /// Deleted tombstone (ID is never reused).
    Tombstone = 2,
}

impl SlotState {
    pub(crate) fn from_u8(raw: u8) -> Result<Self> {
        match raw {
            0 => Ok(Self::Empty),
            1 => Ok(Self::Live),
            2 => Ok(Self::Tombstone),
            other => Err(ErgoError::Corruption(format!(
                "invalid node slot state {other}"
            ))),
        }
    }
}

/// Raw fixed-size node slot persisted in `nodes.dat`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawNodeSlot {
    /// Slot lifecycle state.
    pub state: SlotState,
    /// Node ID.
    pub id: NodeId,
    /// Head of outgoing adjacency chain in `edges.dat`.
    pub first_out_edge: Option<EdgeId>,
    /// Head of incoming adjacency chain in `edges.dat`.
    pub first_in_edge: Option<EdgeId>,
    /// Pointer to encoded label IDs in `properties.dat`.
    pub labels_ptr: BlobRef,
    /// Pointer to encoded properties map in `properties.dat`.
    pub props_ptr: BlobRef,
    /// Creation timestamp (UTC).
    pub created_at: DateTime<Utc>,
    /// Last modification timestamp (UTC).
    pub updated_at: DateTime<Utc>,
    /// Originating transaction ID.
    pub created_txn: TxnId,
    /// Monotonic entity version.
    pub version: u64,
}

impl RawNodeSlot {
    /// Builds [`EntityMeta`] from this slot.
    #[must_use]
    pub const fn meta(&self) -> EntityMeta {
        EntityMeta {
            created_at: self.created_at,
            updated_at: self.updated_at,
            created_txn: self.created_txn,
            version: self.version,
        }
    }

    pub(crate) fn encode(&self, out: &mut [u8]) {
        out.fill(0);
        out[0] = self.state as u8;
        out[8..16].copy_from_slice(&self.id.get().to_le_bytes());
        out[16..24].copy_from_slice(&EdgeId::to_raw(self.first_out_edge).to_le_bytes());
        out[24..32].copy_from_slice(&EdgeId::to_raw(self.first_in_edge).to_le_bytes());
        out[32..40].copy_from_slice(&self.labels_ptr.raw().to_le_bytes());
        out[40..48].copy_from_slice(&self.props_ptr.raw().to_le_bytes());
        out[48..56].copy_from_slice(&self.created_at.timestamp().to_le_bytes());
        out[56..60].copy_from_slice(&self.created_at.timestamp_subsec_nanos().to_le_bytes());
        out[60..64].copy_from_slice(&self.updated_at.timestamp_subsec_nanos().to_le_bytes());
        out[64..72].copy_from_slice(&self.updated_at.timestamp().to_le_bytes());
        out[72..80].copy_from_slice(&self.created_txn.get().to_le_bytes());
        out[80..88].copy_from_slice(&self.version.to_le_bytes());
    }

    pub(crate) fn decode(bytes: &[u8]) -> Result<Option<Self>> {
        let state = SlotState::from_u8(bytes[0])?;
        if state == SlotState::Empty {
            return Ok(None);
        }
        let id = read_u64(bytes, 8);
        let first_out_edge = EdgeId::from_raw(read_u64(bytes, 16));
        let first_in_edge = EdgeId::from_raw(read_u64(bytes, 24));
        let labels_ptr = BlobRef(read_u64(bytes, 32));
        let props_ptr = BlobRef(read_u64(bytes, 40));
        let c_secs = read_i64(bytes, 48);
        let c_nanos = read_u32(bytes, 56);
        let u_nanos = read_u32(bytes, 60);
        let u_secs = read_i64(bytes, 64);
        let created_txn = TxnId(read_u64(bytes, 72));
        let version = read_u64(bytes, 80);
        let created_at = Utc.timestamp_opt(c_secs, c_nanos).single().ok_or_else(|| {
            ErgoError::Corruption(format!("invalid node created_at ({c_secs}, {c_nanos})"))
        })?;
        let updated_at = Utc.timestamp_opt(u_secs, u_nanos).single().ok_or_else(|| {
            ErgoError::Corruption(format!("invalid node updated_at ({u_secs}, {u_nanos})"))
        })?;
        Ok(Some(Self {
            state,
            id: NodeId(id),
            first_out_edge,
            first_in_edge,
            labels_ptr,
            props_ptr,
            created_at,
            updated_at,
            created_txn,
            version,
        }))
    }
}

/// Number of fixed-size node slots per page.
#[must_use]
pub const fn nodes_per_page(page_size: usize) -> usize {
    (page_size - PAGE_HEADER_SIZE) / NODE_RECORD_SIZE
}

/// Maps `NodeId` (1-based) to `(PageId, byte_offset)`.
pub fn node_location(page_size: usize, id: NodeId) -> Result<(PageId, usize)> {
    if !id.is_valid() {
        return Err(ErgoError::InvalidInput("NodeId(0) is invalid".into()));
    }
    let per_page = nodes_per_page(page_size) as u64;
    let slot_index = id.get() - 1;
    let page_id = PageId(slot_index / per_page);
    let slot_in_page = (slot_index % per_page) as usize;
    let byte_offset = PAGE_HEADER_SIZE + slot_in_page * NODE_RECORD_SIZE;
    Ok((page_id, byte_offset))
}

/// Ensures `nodes.dat` has pages allocated through `target_page`.
pub fn ensure_node_page(
    pool: &BufferPool,
    free_head: &mut Option<PageId>,
    target_page: PageId,
) -> Result<()> {
    let current = pool.page_count(FileKind::Nodes);
    if target_page.get() < current {
        return Ok(());
    }
    let needed = target_page.get() + 1 - current;
    if needed > MAX_EXPLICIT_ID_GAP_PAGES {
        return Err(ErgoError::InvalidInput(format!(
            "explicit NodeId would require allocating {needed} empty pages (max {MAX_EXPLICIT_ID_GAP_PAGES})"
        )));
    }
    for _ in 0..needed {
        pool.allocate_page(FileKind::Nodes, PageType::Node, free_head)?;
    }
    Ok(())
}

/// Reads a node slot (returning `Ok(None)` if beyond EOF or `Empty`).
pub fn read_node_slot(pool: &BufferPool, id: NodeId) -> Result<Option<RawNodeSlot>> {
    let page_size = pool.page_size();
    let (page_id, off) = node_location(page_size, id)?;
    if page_id.get() >= pool.page_count(FileKind::Nodes) {
        return Ok(None);
    }
    pool.with_page(FileKind::Nodes, page_id, |page| {
        if page.page_type()? != PageType::Node {
            return Err(ErgoError::CorruptPage {
                file: "nodes.dat".into(),
                page_id,
                reason: "expected Node page".into(),
            });
        }
        RawNodeSlot::decode(&page.as_bytes()[off..off + NODE_RECORD_SIZE])
    })
}

/// Writes a node slot, allocating missing pages up to its location.
pub fn write_node_slot(
    pool: &BufferPool,
    free_head: &mut Option<PageId>,
    slot: &RawNodeSlot,
) -> Result<()> {
    let page_size = pool.page_size();
    let (page_id, off) = node_location(page_size, slot.id)?;
    ensure_node_page(pool, free_head, page_id)?;
    pool.with_page_mut(FileKind::Nodes, page_id, Lsn(0), |page| {
        if page.page_type()? != PageType::Node {
            return Err(ErgoError::CorruptPage {
                file: "nodes.dat".into(),
                page_id,
                reason: "expected Node page".into(),
            });
        }
        slot.encode(&mut page.as_bytes_mut()[off..off + NODE_RECORD_SIZE]);
        Ok(())
    })
}

#[inline]
fn read_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

#[inline]
fn read_u64(b: &[u8], off: usize) -> u64 {
    let mut arr = [0u8; 8];
    arr.copy_from_slice(&b[off..off + 8]);
    u64::from_le_bytes(arr)
}

#[inline]
fn read_i64(b: &[u8], off: usize) -> i64 {
    let mut arr = [0u8; 8];
    arr.copy_from_slice(&b[off..off + 8]);
    i64::from_le_bytes(arr)
}
