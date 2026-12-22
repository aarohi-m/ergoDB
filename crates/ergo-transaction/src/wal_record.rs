//! Versioned, CRC32-framed WAL binary record encoding and decoding.
//!
//! Frame layout (little-endian), matching `docs/storage-format.md`:
//! - `[0..4]`    magic: `"ERGW"`
//! - `[4..6]`    version: `u16` (`1`)
//! - `[6..8]`    record_type: `u16`
//! - `[8..16]`   lsn: `u64`
//! - `[16..24]`  txn_id: `u64`
//! - `[24..32]`  prev_lsn: `u64`
//! - `[32..36]`  payload_len: `u32` (bounded by `max_frame_payload_bytes`)
//! - `[36..N]`   payload bytes
//! - `[N..N+4]`  crc32 over `[0..N]`

use std::collections::BTreeMap;

use bytes::{Buf, BufMut, BytesMut};
use chrono::{DateTime, TimeZone, Utc};
use ergo_core::{
    DeleteMode, EdgeId, EntityMeta, ErgoError, LabelId, Lsn, NodeId, NodeRecord, PropKeyId,
    RelTypeId, Result, TxnId, Value,
};
use serde::{Deserialize, Serialize};

/// WAL frame magic bytes (`"ERGW"`).
pub const WAL_MAGIC: [u8; 4] = *b"ERGW";

/// Current WAL binary frame format version.
pub const WAL_VERSION: u16 = 1;

/// Fixed size of the WAL frame header preceding the payload (bytes).
pub const WAL_FRAME_HEADER_SIZE: usize = 36;

/// Size of the trailing CRC32 checksum field (bytes).
pub const WAL_FRAME_CRC_SIZE: usize = 4;

/// WAL frame record type tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum WalRecordType {
    /// Transaction boundary start.
    Begin = 1,
    /// Node insertion.
    InsertNode = 2,
    /// Node full-record post-image update.
    UpdateNode = 3,
    /// Node deletion with delete mode.
    DeleteNode = 4,
    /// Edge insertion.
    InsertEdge = 5,
    /// Edge full-record post-image update.
    UpdateEdge = 6,
    /// Edge deletion.
    DeleteEdge = 7,
    /// Reserved low-level property write.
    PutProp = 8,
    /// Reserved low-level property free.
    FreeProp = 9,
    /// Secondary index entry put.
    IndexPut = 10,
    /// Secondary index entry delete.
    IndexDelete = 11,
    /// Catalog interning entry creation.
    CatalogUpdate = 12,
    /// Transaction commit marker carrying monotonic `commit_ts`.
    Commit = 13,
    /// Explicit transaction abort marker.
    Abort = 14,
    /// Checkpoint started marker.
    CheckpointBegin = 15,
    /// Checkpoint completed marker carrying checkpoint LSN.
    CheckpointEnd = 16,
}

impl WalRecordType {
    /// Parses a raw `u16` tag into [`WalRecordType`].
    pub fn from_u16(raw: u16) -> Option<Self> {
        match raw {
            1 => Some(Self::Begin),
            2 => Some(Self::InsertNode),
            3 => Some(Self::UpdateNode),
            4 => Some(Self::DeleteNode),
            5 => Some(Self::InsertEdge),
            6 => Some(Self::UpdateEdge),
            7 => Some(Self::DeleteEdge),
            8 => Some(Self::PutProp),
            9 => Some(Self::FreeProp),
            10 => Some(Self::IndexPut),
            11 => Some(Self::IndexDelete),
            12 => Some(Self::CatalogUpdate),
            13 => Some(Self::Commit),
            14 => Some(Self::Abort),
            15 => Some(Self::CheckpointBegin),
            16 => Some(Self::CheckpointEnd),
            _ => None,
        }
    }
}

/// Kind of interned catalog entry logged inside WAL records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum CatalogEntryKind {
    /// Node label mapping.
    Label = 1,
    /// Relationship type mapping.
    RelType = 2,
    /// Property key mapping.
    PropKey = 3,
}

/// Persisted catalog name-to-ID entry emitted in WAL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogWalEntry {
    /// Catalog namespace.
    pub kind: CatalogEntryKind,
    /// Assigned numeric ID (`LabelId`/`RelTypeId`/`PropKeyId` raw `u32`).
    pub id: u32,
    /// Interned UTF-8 name.
    pub name: String,
}

/// Opaque secondary-index mutation recorded atomically inside the WAL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum IndexWalOp {
    /// Inserts or replaces `(key -> value)` inside `index_id`.
    Put {
        /// Index identifier.
        index_id: u64,
        /// Encoded index key bytes.
        key: Vec<u8>,
        /// Encoded index value bytes (e.g. `NodeId` / `EdgeId`).
        value: Vec<u8>,
    },
    /// Deletes `(key, optional value)` from `index_id`.
    Delete {
        /// Index identifier.
        index_id: u64,
        /// Encoded index key bytes.
        key: Vec<u8>,
        /// Encoded value bytes (if multi-valued index).
        value: Option<Vec<u8>>,
    },
}

/// Typed payload stored inside a [`WalFrame`].
#[derive(Debug, Clone, PartialEq)]
pub enum WalPayload {
    /// Begin marker for a transaction.
    Begin,
    /// Insert node record.
    InsertNode(NodeRecord),
    /// Replace node record with post-image.
    UpdateNode(NodeRecord),
    /// Delete node record.
    DeleteNode {
        /// Node ID to delete.
        id: NodeId,
        /// Restrict or Detach semantics.
        mode: DeleteMode,
    },
    /// Insert edge record.
    InsertEdge(ergo_core::EdgeRecord),
    /// Replace edge record with post-image.
    UpdateEdge(ergo_core::EdgeRecord),
    /// Delete edge record.
    DeleteEdge {
        /// Edge ID to delete.
        id: EdgeId,
    },
    /// Secondary index mutation.
    IndexOp(IndexWalOp),
    /// Catalog interning update.
    CatalogUpdate(CatalogWalEntry),
    /// Commit boundary with monotonic `commit_ts`.
    Commit {
        /// Logical commit timestamp assigned to this transaction.
        commit_ts: u64,
    },
    /// Abort boundary.
    Abort,
    /// Checkpoint started.
    CheckpointBegin {
        /// Target checkpoint LSN.
        target_lsn: Lsn,
    },
    /// Checkpoint completed cleanly.
    CheckpointEnd {
        /// Checkpointed LSN (all dirty pages with LSN `<=` this value are synced on disk).
        checkpoint_lsn: Lsn,
    },
}

impl WalPayload {
    /// Returns the matching [`WalRecordType`].
    #[must_use]
    pub const fn record_type(&self) -> WalRecordType {
        match self {
            Self::Begin => WalRecordType::Begin,
            Self::InsertNode(_) => WalRecordType::InsertNode,
            Self::UpdateNode(_) => WalRecordType::UpdateNode,
            Self::DeleteNode { .. } => WalRecordType::DeleteNode,
            Self::InsertEdge(_) => WalRecordType::InsertEdge,
            Self::UpdateEdge(_) => WalRecordType::UpdateEdge,
            Self::DeleteEdge { .. } => WalRecordType::DeleteEdge,
            Self::IndexOp(IndexWalOp::Put { .. }) => WalRecordType::IndexPut,
            Self::IndexOp(IndexWalOp::Delete { .. }) => WalRecordType::IndexDelete,
            Self::CatalogUpdate(_) => WalRecordType::CatalogUpdate,
            Self::Commit { .. } => WalRecordType::Commit,
            Self::Abort => WalRecordType::Abort,
            Self::CheckpointBegin { .. } => WalRecordType::CheckpointBegin,
            Self::CheckpointEnd { .. } => WalRecordType::CheckpointEnd,
        }
    }

    /// Encodes the payload into binary bytes.
    pub fn encode(&self) -> Result<Vec<u8>> {
        let mut buf = BytesMut::new();
        match self {
            Self::Begin | Self::Abort => {}
            Self::InsertNode(node) | Self::UpdateNode(node) => encode_node(node, &mut buf)?,
            Self::DeleteNode { id, mode } => {
                buf.put_u64_le(id.get());
                buf.put_u8(match mode {
                    DeleteMode::Restrict => 0,
                    DeleteMode::Detach => 1,
                });
            }
            Self::InsertEdge(edge) | Self::UpdateEdge(edge) => encode_edge(edge, &mut buf)?,
            Self::DeleteEdge { id } => buf.put_u64_le(id.get()),
            Self::IndexOp(IndexWalOp::Put {
                index_id,
                key,
                value,
            }) => {
                buf.put_u64_le(*index_id);
                put_bytes(&mut buf, key)?;
                put_bytes(&mut buf, value)?;
            }
            Self::IndexOp(IndexWalOp::Delete {
                index_id,
                key,
                value,
            }) => {
                buf.put_u64_le(*index_id);
                put_bytes(&mut buf, key)?;
                match value {
                    Some(v) => {
                        buf.put_u8(1);
                        put_bytes(&mut buf, v)?;
                    }
                    None => buf.put_u8(0),
                }
            }
            Self::CatalogUpdate(entry) => {
                buf.put_u8(entry.kind as u8);
                buf.put_u32_le(entry.id);
                put_bytes(&mut buf, entry.name.as_bytes())?;
            }
            Self::Commit { commit_ts } => buf.put_u64_le(*commit_ts),
            Self::CheckpointBegin { target_lsn } => buf.put_u64_le(target_lsn.get()),
            Self::CheckpointEnd { checkpoint_lsn } => buf.put_u64_le(checkpoint_lsn.get()),
        }
        Ok(buf.to_vec())
    }

    /// Decodes a payload matching `record_type`.
    pub fn decode(record_type: WalRecordType, bytes: &[u8]) -> Result<Self> {
        let mut cur = bytes;
        let payload = match record_type {
            WalRecordType::Begin => Self::Begin,
            WalRecordType::Abort => Self::Abort,
            WalRecordType::InsertNode => Self::InsertNode(decode_node(&mut cur)?),
            WalRecordType::UpdateNode => Self::UpdateNode(decode_node(&mut cur)?),
            WalRecordType::DeleteNode => {
                let id = NodeId::from_raw(take_u64(&mut cur, "delete node id")?)
                    .ok_or_else(|| ErgoError::Corruption("WAL delete node has id 0".into()))?;
                let mode = match take_u8(&mut cur, "delete node mode")? {
                    0 => DeleteMode::Restrict,
                    1 => DeleteMode::Detach,
                    other => {
                        return Err(ErgoError::Corruption(format!(
                            "invalid WAL DeleteMode tag {other}"
                        )));
                    }
                };
                Self::DeleteNode { id, mode }
            }
            WalRecordType::InsertEdge => Self::InsertEdge(decode_edge(&mut cur)?),
            WalRecordType::UpdateEdge => Self::UpdateEdge(decode_edge(&mut cur)?),
            WalRecordType::DeleteEdge => {
                let id = EdgeId::from_raw(take_u64(&mut cur, "delete edge id")?)
                    .ok_or_else(|| ErgoError::Corruption("WAL delete edge has id 0".into()))?;
                Self::DeleteEdge { id }
            }
            WalRecordType::IndexPut => {
                let index_id = take_u64(&mut cur, "index_id")?;
                let key = take_bytes(&mut cur, "index key")?;
                let value = take_bytes(&mut cur, "index value")?;
                Self::IndexOp(IndexWalOp::Put {
                    index_id,
                    key,
                    value,
                })
            }
            WalRecordType::IndexDelete => {
                let index_id = take_u64(&mut cur, "index_id")?;
                let key = take_bytes(&mut cur, "index key")?;
                let has_val = take_u8(&mut cur, "index delete has_val")?;
                let value = match has_val {
                    0 => None,
                    1 => Some(take_bytes(&mut cur, "index value")?),
                    other => {
                        return Err(ErgoError::Corruption(format!(
                            "invalid WAL index delete flag {other}"
                        )));
                    }
                };
                Self::IndexOp(IndexWalOp::Delete {
                    index_id,
                    key,
                    value,
                })
            }
            WalRecordType::CatalogUpdate => {
                let kind = match take_u8(&mut cur, "catalog entry kind")? {
                    1 => CatalogEntryKind::Label,
                    2 => CatalogEntryKind::RelType,
                    3 => CatalogEntryKind::PropKey,
                    other => {
                        return Err(ErgoError::Corruption(format!(
                            "invalid WAL catalog entry kind {other}"
                        )));
                    }
                };
                let id = take_u32(&mut cur, "catalog entry id")?;
                if id == 0 {
                    return Err(ErgoError::Corruption("WAL catalog entry has id 0".into()));
                }
                let raw_name = take_bytes(&mut cur, "catalog entry name")?;
                let name = String::from_utf8(raw_name).map_err(|e| {
                    ErgoError::Corruption(format!("invalid UTF-8 in WAL catalog name: {e}"))
                })?;
                Self::CatalogUpdate(CatalogWalEntry { kind, id, name })
            }
            WalRecordType::Commit => Self::Commit {
                commit_ts: take_u64(&mut cur, "commit_ts")?,
            },
            WalRecordType::CheckpointBegin => Self::CheckpointBegin {
                target_lsn: Lsn(take_u64(&mut cur, "checkpoint target_lsn")?),
            },
            WalRecordType::CheckpointEnd => Self::CheckpointEnd {
                checkpoint_lsn: Lsn(take_u64(&mut cur, "checkpoint_lsn")?),
            },
            WalRecordType::PutProp | WalRecordType::FreeProp => {
                return Err(ErgoError::Corruption(
                    "unsupported raw property WAL record type".into(),
                ));
            }
        };
        if cur.has_remaining() {
            return Err(ErgoError::Corruption(format!(
                "trailing {} bytes in WAL payload {:?}",
                cur.remaining(),
                record_type
            )));
        }
        Ok(payload)
    }
}

/// Complete decoded WAL frame.
#[derive(Debug, Clone, PartialEq)]
pub struct WalFrame {
    /// Monotonic log sequence number.
    pub lsn: Lsn,
    /// Owning transaction ID (`TxnId(0)` for checkpoint markers).
    pub txn_id: TxnId,
    /// Previous LSN emitted by the same transaction (`Lsn(0)` if first).
    pub prev_lsn: Lsn,
    /// Decoded typed payload.
    pub payload: WalPayload,
}

/// Classification of frame decoding failures during WAL recovery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameDecodeError {
    /// Incomplete frame header, payload, or trailing CRC at end of file (torn write).
    TruncatedTail(String),
    /// Invalid frame magic bytes.
    InvalidMagic,
    /// Unsupported binary WAL version — must **not** be silently truncated.
    InvalidVersion {
        /// Version found on disk.
        found: u16,
        /// Version supported by this build.
        supported: u16,
    },
    /// Unknown record type tag.
    InvalidRecordType(u16),
    /// Declared payload length exceeds configured cap.
    OversizedPayload {
        /// Declared length in header.
        found: u32,
        /// Configured cap.
        max: u32,
    },
    /// CRC32 verification failed.
    CrcMismatch {
        /// Stored CRC32.
        stored: u32,
        /// Computed CRC32.
        computed: u32,
    },
    /// Payload decoding failed even though frame CRC matched.
    CorruptPayload(String),
}

impl WalFrame {
    /// Encodes a single WAL frame including header, payload, and trailing CRC32.
    pub fn encode(&self, max_frame_payload_bytes: u32) -> Result<Vec<u8>> {
        let payload_bytes = self.payload.encode()?;
        let payload_len = u32::try_from(payload_bytes.len())
            .map_err(|_| ErgoError::CapacityExceeded("WAL frame payload exceeds u32".into()))?;
        if payload_len > max_frame_payload_bytes {
            return Err(ErgoError::CapacityExceeded(format!(
                "WAL frame payload {payload_len} exceeds limit {max_frame_payload_bytes}"
            )));
        }

        let mut buf = BytesMut::with_capacity(
            WAL_FRAME_HEADER_SIZE + payload_bytes.len() + WAL_FRAME_CRC_SIZE,
        );
        buf.put_slice(&WAL_MAGIC);
        buf.put_u16_le(WAL_VERSION);
        buf.put_u16_le(self.payload.record_type() as u16);
        buf.put_u64_le(self.lsn.get());
        buf.put_u64_le(self.txn_id.get());
        buf.put_u64_le(self.prev_lsn.get());
        buf.put_u32_le(payload_len);
        buf.put_slice(&payload_bytes);
        let crc = crc32fast::hash(&buf);
        buf.put_u32_le(crc);
        Ok(buf.to_vec())
    }

    /// Decodes a single frame from `input`, returning `(frame, bytes_consumed)` on success.
    pub fn decode(
        input: &[u8],
        max_frame_payload_bytes: u32,
    ) -> std::result::Result<(Self, usize), FrameDecodeError> {
        if input.len() < WAL_FRAME_HEADER_SIZE {
            return Err(FrameDecodeError::TruncatedTail(format!(
                "incomplete header ({} < {WAL_FRAME_HEADER_SIZE} bytes)",
                input.len()
            )));
        }
        if input[0..4] != WAL_MAGIC {
            return Err(FrameDecodeError::InvalidMagic);
        }
        let version = u16::from_le_bytes([input[4], input[5]]);
        if version != WAL_VERSION {
            return Err(FrameDecodeError::InvalidVersion {
                found: version,
                supported: WAL_VERSION,
            });
        }
        let raw_type = u16::from_le_bytes([input[6], input[7]]);
        let record_type = WalRecordType::from_u16(raw_type)
            .ok_or(FrameDecodeError::InvalidRecordType(raw_type))?;
        let lsn = Lsn(read_u64(input, 8));
        let txn_id = TxnId(read_u64(input, 16));
        let prev_lsn = Lsn(read_u64(input, 24));
        let payload_len = u32::from_le_bytes([input[32], input[33], input[34], input[35]]);
        if payload_len > max_frame_payload_bytes {
            return Err(FrameDecodeError::OversizedPayload {
                found: payload_len,
                max: max_frame_payload_bytes,
            });
        }
        let total_len = WAL_FRAME_HEADER_SIZE
            .checked_add(payload_len as usize)
            .and_then(|v| v.checked_add(WAL_FRAME_CRC_SIZE))
            .ok_or(FrameDecodeError::OversizedPayload {
                found: payload_len,
                max: max_frame_payload_bytes,
            })?;
        if input.len() < total_len {
            return Err(FrameDecodeError::TruncatedTail(format!(
                "incomplete frame ({} < {total_len} bytes)",
                input.len()
            )));
        }
        let crc_off = total_len - WAL_FRAME_CRC_SIZE;
        let stored_crc = u32::from_le_bytes([
            input[crc_off],
            input[crc_off + 1],
            input[crc_off + 2],
            input[crc_off + 3],
        ]);
        let computed_crc = crc32fast::hash(&input[..crc_off]);
        if stored_crc != computed_crc {
            return Err(FrameDecodeError::CrcMismatch {
                stored: stored_crc,
                computed: computed_crc,
            });
        }
        let payload_slice = &input[WAL_FRAME_HEADER_SIZE..crc_off];
        let payload = WalPayload::decode(record_type, payload_slice)
            .map_err(|e| FrameDecodeError::CorruptPayload(e.to_string()))?;
        Ok((
            Self {
                lsn,
                txn_id,
                prev_lsn,
                payload,
            },
            total_len,
        ))
    }
}

fn encode_meta(meta: &EntityMeta, buf: &mut BytesMut) {
    buf.put_i64_le(meta.created_at.timestamp());
    buf.put_u32_le(meta.created_at.timestamp_subsec_nanos());
    buf.put_i64_le(meta.updated_at.timestamp());
    buf.put_u32_le(meta.updated_at.timestamp_subsec_nanos());
    buf.put_u64_le(meta.created_txn.get());
    buf.put_u64_le(meta.version);
}

fn decode_meta(cur: &mut &[u8]) -> Result<EntityMeta> {
    let cs = take_i64(cur, "created_at secs")?;
    let cn = take_u32(cur, "created_at nanos")?;
    let us = take_i64(cur, "updated_at secs")?;
    let un = take_u32(cur, "updated_at nanos")?;
    let created_txn = TxnId(take_u64(cur, "created_txn")?);
    let version = take_u64(cur, "version")?;
    let created_at = ts_from_parts(cs, cn, "created_at")?;
    let updated_at = ts_from_parts(us, un, "updated_at")?;
    Ok(EntityMeta {
        created_at,
        updated_at,
        created_txn,
        version,
    })
}

fn ts_from_parts(secs: i64, nanos: u32, field: &str) -> Result<DateTime<Utc>> {
    if nanos >= 1_000_000_000 {
        return Err(ErgoError::Corruption(format!(
            "invalid WAL {field} nanos {nanos}"
        )));
    }
    Utc.timestamp_opt(secs, nanos)
        .single()
        .ok_or_else(|| ErgoError::Corruption(format!("invalid WAL {field} ({secs}, {nanos})")))
}

fn encode_props(props: &BTreeMap<PropKeyId, Value>, buf: &mut BytesMut) -> Result<()> {
    let len = u32::try_from(props.len())
        .map_err(|_| ErgoError::InvalidValue("property map exceeds u32".into()))?;
    buf.put_u32_le(len);
    for (k, v) in props {
        buf.put_u32_le(k.get());
        v.encode(buf)?;
    }
    Ok(())
}

fn decode_props(cur: &mut &[u8]) -> Result<BTreeMap<PropKeyId, Value>> {
    let count = take_u32(cur, "prop count")? as usize;
    if count > cur.remaining() / 5 {
        return Err(ErgoError::Corruption(
            "WAL property count exceeds buffer".into(),
        ));
    }
    let mut map = BTreeMap::new();
    for _ in 0..count {
        let key = PropKeyId::from_raw(take_u32(cur, "prop key")?)
            .ok_or_else(|| ErgoError::Corruption("WAL contains PropKeyId(0)".into()))?;
        let val = Value::decode(cur)?;
        map.insert(key, val);
    }
    Ok(map)
}

fn encode_node(node: &NodeRecord, buf: &mut BytesMut) -> Result<()> {
    buf.put_u64_le(node.id.get());
    let lcount = u32::try_from(node.labels.len())
        .map_err(|_| ErgoError::InvalidValue("label count exceeds u32".into()))?;
    buf.put_u32_le(lcount);
    for l in &node.labels {
        buf.put_u32_le(l.get());
    }
    encode_props(&node.properties, buf)?;
    encode_meta(&node.meta, buf);
    Ok(())
}

fn decode_node(cur: &mut &[u8]) -> Result<NodeRecord> {
    let id = NodeId::from_raw(take_u64(cur, "node id")?)
        .ok_or_else(|| ErgoError::Corruption("WAL node has id 0".into()))?;
    let lcount = take_u32(cur, "label count")? as usize;
    if lcount > cur.remaining() / 4 {
        return Err(ErgoError::Corruption(
            "WAL label count exceeds buffer".into(),
        ));
    }
    let mut labels = Vec::with_capacity(lcount);
    for _ in 0..lcount {
        let lid = LabelId::from_raw(take_u32(cur, "label id")?)
            .ok_or_else(|| ErgoError::Corruption("WAL node has LabelId(0)".into()))?;
        labels.push(lid);
    }
    let properties = decode_props(cur)?;
    let meta = decode_meta(cur)?;
    Ok(NodeRecord {
        id,
        labels,
        properties,
        meta,
    })
}

fn encode_edge(edge: &ergo_core::EdgeRecord, buf: &mut BytesMut) -> Result<()> {
    buf.put_u64_le(edge.id.get());
    buf.put_u64_le(edge.src.get());
    buf.put_u64_le(edge.dst.get());
    buf.put_u32_le(edge.rel_type.get());
    match edge.weight {
        Some(w) => {
            buf.put_u8(1);
            buf.put_u64_le(w.to_bits());
        }
        None => buf.put_u8(0),
    }
    encode_props(&edge.properties, buf)?;
    encode_meta(&edge.meta, buf);
    Ok(())
}

fn decode_edge(cur: &mut &[u8]) -> Result<ergo_core::EdgeRecord> {
    let id = EdgeId::from_raw(take_u64(cur, "edge id")?)
        .ok_or_else(|| ErgoError::Corruption("WAL edge has id 0".into()))?;
    let src = NodeId::from_raw(take_u64(cur, "edge src")?)
        .ok_or_else(|| ErgoError::Corruption("WAL edge has src 0".into()))?;
    let dst = NodeId::from_raw(take_u64(cur, "edge dst")?)
        .ok_or_else(|| ErgoError::Corruption("WAL edge has dst 0".into()))?;
    let rel_type = RelTypeId::from_raw(take_u32(cur, "edge rel_type")?)
        .ok_or_else(|| ErgoError::Corruption("WAL edge has rel_type 0".into()))?;
    let weight = match take_u8(cur, "edge weight flag")? {
        0 => None,
        1 => Some(f64::from_bits(take_u64(cur, "edge weight")?)),
        other => {
            return Err(ErgoError::Corruption(format!(
                "invalid WAL edge weight flag {other}"
            )));
        }
    };
    let properties = decode_props(cur)?;
    let meta = decode_meta(cur)?;
    Ok(ergo_core::EdgeRecord {
        id,
        src,
        dst,
        rel_type,
        weight,
        properties,
        meta,
    })
}

fn put_bytes(buf: &mut BytesMut, bytes: &[u8]) -> Result<()> {
    let len = u32::try_from(bytes.len())
        .map_err(|_| ErgoError::InvalidValue("WAL byte slice exceeds u32".into()))?;
    buf.put_u32_le(len);
    buf.put_slice(bytes);
    Ok(())
}

fn take_bytes(cur: &mut &[u8], ctx: &str) -> Result<Vec<u8>> {
    let len = take_u32(cur, ctx)? as usize;
    if len > cur.remaining() {
        return Err(ErgoError::Corruption(format!(
            "WAL {ctx} length {len} exceeds remaining {}",
            cur.remaining()
        )));
    }
    let (head, tail) = cur.split_at(len);
    *cur = tail;
    Ok(head.to_vec())
}

fn take_u8(cur: &mut &[u8], ctx: &str) -> Result<u8> {
    if cur.remaining() < 1 {
        return Err(ErgoError::Corruption(format!("truncated WAL {ctx}")));
    }
    Ok(cur.get_u8())
}

fn take_u32(cur: &mut &[u8], ctx: &str) -> Result<u32> {
    if cur.remaining() < 4 {
        return Err(ErgoError::Corruption(format!("truncated WAL {ctx}")));
    }
    Ok(cur.get_u32_le())
}

fn take_u64(cur: &mut &[u8], ctx: &str) -> Result<u64> {
    if cur.remaining() < 8 {
        return Err(ErgoError::Corruption(format!("truncated WAL {ctx}")));
    }
    Ok(cur.get_u64_le())
}

fn take_i64(cur: &mut &[u8], ctx: &str) -> Result<i64> {
    if cur.remaining() < 8 {
        return Err(ErgoError::Corruption(format!("truncated WAL {ctx}")));
    }
    Ok(cur.get_i64_le())
}

#[inline]
fn read_u64(b: &[u8], off: usize) -> u64 {
    let mut arr = [0u8; 8];
    arr.copy_from_slice(&b[off..off + 8]);
    u64::from_le_bytes(arr)
}
