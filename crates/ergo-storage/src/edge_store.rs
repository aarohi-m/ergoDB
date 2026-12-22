//! Fixed-size slot storage for directed edge records with doubly-linked
//! outgoing and incoming adjacency lists in `edges.dat`.

use chrono::{DateTime, TimeZone, Utc};
use ergo_core::{EdgeId, EntityMeta, ErgoError, Lsn, NodeId, PageId, RelTypeId, Result, TxnId};

use crate::buffer_pool::{BufferPool, FileKind};
use crate::node_store::SlotState;
use crate::page::{PAGE_HEADER_SIZE, PageType};
use crate::prop_store::BlobRef;

/// Fixed byte size of every edge slot in `edges.dat`.
pub const EDGE_RECORD_SIZE: usize = 128;

const FLAG_HAS_WEIGHT: u8 = 0x10;
const STATE_MASK: u8 = 0x0F;
const MAX_EXPLICIT_ID_GAP_PAGES: u64 = 16_384;

/// Raw fixed-size edge slot persisted in `edges.dat`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RawEdgeSlot {
    /// Slot lifecycle state.
    pub state: SlotState,
    /// Relationship type ID.
    pub rel_type: RelTypeId,
    /// Edge ID.
    pub id: EdgeId,
    /// Source node ID.
    pub src: NodeId,
    /// Destination node ID.
    pub dst: NodeId,
    /// Optional finite numeric weight.
    pub weight: Option<f64>,
    /// Pointer to encoded properties map in `properties.dat`.
    pub props_ptr: BlobRef,
    /// Previous edge in `src`'s outgoing chain.
    pub out_prev: Option<EdgeId>,
    /// Next edge in `src`'s outgoing chain.
    pub out_next: Option<EdgeId>,
    /// Previous edge in `dst`'s incoming chain.
    pub in_prev: Option<EdgeId>,
    /// Next edge in `dst`'s incoming chain.
    pub in_next: Option<EdgeId>,
    /// Creation timestamp (UTC).
    pub created_at: DateTime<Utc>,
    /// Last modification timestamp (UTC).
    pub updated_at: DateTime<Utc>,
    /// Originating transaction ID.
    pub created_txn: TxnId,
    /// Monotonic entity version.
    pub version: u64,
}

impl RawEdgeSlot {
    /// Builds [`EntityMeta`] from this edge slot.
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
        let mut flags = self.state as u8;
        if self.weight.is_some() {
            flags |= FLAG_HAS_WEIGHT;
        }
        out[0] = flags;
        out[4..8].copy_from_slice(&self.rel_type.get().to_le_bytes());
        out[8..16].copy_from_slice(&self.id.get().to_le_bytes());
        out[16..24].copy_from_slice(&self.src.get().to_le_bytes());
        out[24..32].copy_from_slice(&self.dst.get().to_le_bytes());
        let wbits = self.weight.unwrap_or(0.0).to_bits();
        out[32..40].copy_from_slice(&wbits.to_le_bytes());
        out[40..48].copy_from_slice(&self.props_ptr.raw().to_le_bytes());
        out[48..56].copy_from_slice(&EdgeId::to_raw(self.out_prev).to_le_bytes());
        out[56..64].copy_from_slice(&EdgeId::to_raw(self.out_next).to_le_bytes());
        out[64..72].copy_from_slice(&EdgeId::to_raw(self.in_prev).to_le_bytes());
        out[72..80].copy_from_slice(&EdgeId::to_raw(self.in_next).to_le_bytes());
        out[80..88].copy_from_slice(&self.created_at.timestamp().to_le_bytes());
        out[88..92].copy_from_slice(&self.created_at.timestamp_subsec_nanos().to_le_bytes());
        out[92..96].copy_from_slice(&self.updated_at.timestamp_subsec_nanos().to_le_bytes());
        out[96..104].copy_from_slice(&self.updated_at.timestamp().to_le_bytes());
        out[104..112].copy_from_slice(&self.created_txn.get().to_le_bytes());
        out[112..120].copy_from_slice(&self.version.to_le_bytes());
    }

    pub(crate) fn decode(bytes: &[u8]) -> Result<Option<Self>> {
        let flags = bytes[0];
        let state = SlotState::from_u8(flags & STATE_MASK)?;
        if state == SlotState::Empty {
            return Ok(None);
        }
        let rel_type = RelTypeId(read_u32(bytes, 4));
        let id = EdgeId(read_u64(bytes, 8));
        let src = NodeId(read_u64(bytes, 16));
        let dst = NodeId(read_u64(bytes, 24));
        let weight = if flags & FLAG_HAS_WEIGHT != 0 {
            Some(f64::from_bits(read_u64(bytes, 32)))
        } else {
            None
        };
        let props_ptr = BlobRef(read_u64(bytes, 40));
        let out_prev = EdgeId::from_raw(read_u64(bytes, 48));
        let out_next = EdgeId::from_raw(read_u64(bytes, 56));
        let in_prev = EdgeId::from_raw(read_u64(bytes, 64));
        let in_next = EdgeId::from_raw(read_u64(bytes, 72));
        let c_secs = read_i64(bytes, 80);
        let c_nanos = read_u32(bytes, 88);
        let u_nanos = read_u32(bytes, 92);
        let u_secs = read_i64(bytes, 96);
        let created_txn = TxnId(read_u64(bytes, 104));
        let version = read_u64(bytes, 112);
        let created_at = Utc.timestamp_opt(c_secs, c_nanos).single().ok_or_else(|| {
            ErgoError::Corruption(format!("invalid edge created_at ({c_secs}, {c_nanos})"))
        })?;
        let updated_at = Utc.timestamp_opt(u_secs, u_nanos).single().ok_or_else(|| {
            ErgoError::Corruption(format!("invalid edge updated_at ({u_secs}, {u_nanos})"))
        })?;
        Ok(Some(Self {
            state,
            rel_type,
            id,
            src,
            dst,
            weight,
            props_ptr,
            out_prev,
            out_next,
            in_prev,
            in_next,
            created_at,
            updated_at,
            created_txn,
            version,
        }))
    }
}

/// Number of fixed-size edge slots per page.
#[must_use]
pub const fn edges_per_page(page_size: usize) -> usize {
    (page_size - PAGE_HEADER_SIZE) / EDGE_RECORD_SIZE
}

/// Maps `EdgeId` (1-based) to `(PageId, byte_offset)`.
pub fn edge_location(page_size: usize, id: EdgeId) -> Result<(PageId, usize)> {
    if !id.is_valid() {
        return Err(ErgoError::InvalidInput("EdgeId(0) is invalid".into()));
    }
    let per_page = edges_per_page(page_size) as u64;
    let slot_index = id.get() - 1;
    let page_id = PageId(slot_index / per_page);
    let slot_in_page = (slot_index % per_page) as usize;
    let byte_offset = PAGE_HEADER_SIZE + slot_in_page * EDGE_RECORD_SIZE;
    Ok((page_id, byte_offset))
}

/// Ensures `edges.dat` has pages allocated through `target_page`.
pub fn ensure_edge_page(
    pool: &BufferPool,
    free_head: &mut Option<PageId>,
    target_page: PageId,
) -> Result<()> {
    let current = pool.page_count(FileKind::Edges);
    if target_page.get() < current {
        return Ok(());
    }
    let needed = target_page.get() + 1 - current;
    if needed > MAX_EXPLICIT_ID_GAP_PAGES {
        return Err(ErgoError::InvalidInput(format!(
            "explicit EdgeId would require allocating {needed} empty pages (max {MAX_EXPLICIT_ID_GAP_PAGES})"
        )));
    }
    for _ in 0..needed {
        pool.allocate_page(FileKind::Edges, PageType::Edge, free_head)?;
    }
    Ok(())
}

/// Reads an edge slot (returning `Ok(None)` if beyond EOF or `Empty`).
pub fn read_edge_slot(pool: &BufferPool, id: EdgeId) -> Result<Option<RawEdgeSlot>> {
    let page_size = pool.page_size();
    let (page_id, off) = edge_location(page_size, id)?;
    if page_id.get() >= pool.page_count(FileKind::Edges) {
        return Ok(None);
    }
    pool.with_page(FileKind::Edges, page_id, |page| {
        if page.page_type()? != PageType::Edge {
            return Err(ErgoError::CorruptPage {
                file: "edges.dat".into(),
                page_id,
                reason: "expected Edge page".into(),
            });
        }
        RawEdgeSlot::decode(&page.as_bytes()[off..off + EDGE_RECORD_SIZE])
    })
}

/// Writes an edge slot, allocating missing pages up to its location.
pub fn write_edge_slot(
    pool: &BufferPool,
    free_head: &mut Option<PageId>,
    slot: &RawEdgeSlot,
) -> Result<()> {
    let page_size = pool.page_size();
    let (page_id, off) = edge_location(page_size, slot.id)?;
    ensure_edge_page(pool, free_head, page_id)?;
    pool.with_page_mut(FileKind::Edges, page_id, Lsn(0), |page| {
        if page.page_type()? != PageType::Edge {
            return Err(ErgoError::CorruptPage {
                file: "edges.dat".into(),
                page_id,
                reason: "expected Edge page".into(),
            });
        }
        slot.encode(&mut page.as_bytes_mut()[off..off + EDGE_RECORD_SIZE]);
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
