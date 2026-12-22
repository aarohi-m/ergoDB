//! Atomic versioned database manifest with CRC32 verification.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;

use bytes::{Buf, BufMut, BytesMut};
use ergo_core::{ErgoError, Lsn, PageId, Result, SUPPORTED_PAGE_SIZES, TxnId};

/// Manifest magic bytes (`"ERGO"`).
pub const MANIFEST_MAGIC: [u8; 4] = *b"ERGO";

/// Current manifest format version.
pub const MANIFEST_FORMAT_VERSION: u16 = 1;

/// Exact encoded manifest byte length (including trailing CRC32):
/// magic(4) + version(2) + page_size(4) + 14 * u64(112) + crc32(4) = 126 bytes.
const MANIFEST_BYTE_LEN: usize = 4 + 2 + 4 + (14 * 8) + 4;

/// Persistent database-level metadata stored atomically in `data/manifest`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// Binary format version.
    pub format_version: u16,
    /// Fixed page size in bytes.
    pub page_size: u32,
    /// Monotonic schema version.
    pub schema_version: u64,
    /// Latest checkpointed WAL LSN.
    pub checkpoint_lsn: Lsn,
    /// Next transaction ID to allocate (starts at 1).
    pub next_txn_id: TxnId,
    /// Next node ID to allocate (starts at 1).
    pub next_node_id: u64,
    /// Next edge ID to allocate (starts at 1).
    pub next_edge_id: u64,
    /// Next property/blob ID counter (starts at 1).
    pub next_prop_id: u64,
    /// Free-page list head for `nodes.dat`.
    pub node_free_head: Option<PageId>,
    /// Free-page list head for `edges.dat`.
    pub edge_free_head: Option<PageId>,
    /// Free-page list head for `properties.dat`.
    pub prop_free_head: Option<PageId>,
    /// Persisted live node count.
    pub live_node_count: u64,
    /// Persisted live edge count.
    pub live_edge_count: u64,
    /// Page count of `nodes.dat` at last flush.
    pub node_page_count: u64,
    /// Page count of `edges.dat` at last flush.
    pub edge_page_count: u64,
    /// Page count of `properties.dat` at last flush.
    pub prop_page_count: u64,
}

impl Manifest {
    /// Creates an initial empty manifest for a newly initialized database.
    #[must_use]
    pub fn new(page_size: usize) -> Self {
        Self {
            format_version: MANIFEST_FORMAT_VERSION,
            page_size: page_size as u32,
            schema_version: 1,
            checkpoint_lsn: Lsn(0),
            next_txn_id: TxnId(1),
            next_node_id: 1,
            next_edge_id: 1,
            next_prop_id: 1,
            node_free_head: None,
            edge_free_head: None,
            prop_free_head: None,
            live_node_count: 0,
            live_edge_count: 0,
            node_page_count: 0,
            edge_page_count: 0,
            prop_page_count: 0,
        }
    }

    /// Encodes the manifest with a trailing CRC32 checksum.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut buf = BytesMut::with_capacity(MANIFEST_BYTE_LEN);
        buf.put_slice(&MANIFEST_MAGIC);
        buf.put_u16_le(self.format_version);
        buf.put_u32_le(self.page_size);
        buf.put_u64_le(self.schema_version);
        buf.put_u64_le(self.checkpoint_lsn.get());
        buf.put_u64_le(self.next_txn_id.get());
        buf.put_u64_le(self.next_node_id);
        buf.put_u64_le(self.next_edge_id);
        buf.put_u64_le(self.next_prop_id);
        buf.put_u64_le(PageId::to_raw(self.node_free_head));
        buf.put_u64_le(PageId::to_raw(self.edge_free_head));
        buf.put_u64_le(PageId::to_raw(self.prop_free_head));
        buf.put_u64_le(self.live_node_count);
        buf.put_u64_le(self.live_edge_count);
        buf.put_u64_le(self.node_page_count);
        buf.put_u64_le(self.edge_page_count);
        buf.put_u64_le(self.prop_page_count);
        let crc = crc32fast::hash(&buf);
        buf.put_u32_le(crc);
        buf.to_vec()
    }

    /// Decodes and strictly validates magic, version, length, page size, and CRC32.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() != MANIFEST_BYTE_LEN {
            return Err(ErgoError::Corruption(format!(
                "manifest length mismatch: expected {MANIFEST_BYTE_LEN}, found {}",
                bytes.len()
            )));
        }
        let body = &bytes[..bytes.len() - 4];
        let stored_crc = u32::from_le_bytes([
            bytes[bytes.len() - 4],
            bytes[bytes.len() - 3],
            bytes[bytes.len() - 2],
            bytes[bytes.len() - 1],
        ]);
        let computed_crc = crc32fast::hash(body);
        if stored_crc != computed_crc {
            return Err(ErgoError::Corruption(format!(
                "manifest CRC32 mismatch (stored={stored_crc:#010x}, computed={computed_crc:#010x})"
            )));
        }
        let mut cursor = body;
        let mut magic = [0u8; 4];
        cursor.copy_to_slice(&mut magic);
        if magic != MANIFEST_MAGIC {
            return Err(ErgoError::Corruption("invalid manifest magic bytes".into()));
        }
        let format_version = cursor.get_u16_le();
        if format_version != MANIFEST_FORMAT_VERSION {
            return Err(ErgoError::FormatVersionMismatch {
                artifact: "manifest".into(),
                found: format_version,
                supported: MANIFEST_FORMAT_VERSION,
            });
        }
        let page_size = cursor.get_u32_le();
        if !SUPPORTED_PAGE_SIZES.contains(&(page_size as usize)) {
            return Err(ErgoError::Corruption(format!(
                "manifest contains unsupported page_size {page_size}"
            )));
        }
        let schema_version = cursor.get_u64_le();
        let checkpoint_lsn = Lsn(cursor.get_u64_le());
        let next_txn_id = TxnId(cursor.get_u64_le());
        let next_node_id = cursor.get_u64_le();
        let next_edge_id = cursor.get_u64_le();
        let next_prop_id = cursor.get_u64_le();
        let node_free_head = PageId::from_raw(cursor.get_u64_le());
        let edge_free_head = PageId::from_raw(cursor.get_u64_le());
        let prop_free_head = PageId::from_raw(cursor.get_u64_le());
        let live_node_count = cursor.get_u64_le();
        let live_edge_count = cursor.get_u64_le();
        let node_page_count = cursor.get_u64_le();
        let edge_page_count = cursor.get_u64_le();
        let prop_page_count = cursor.get_u64_le();
        if next_node_id == 0 || next_edge_id == 0 || next_txn_id.get() == 0 {
            return Err(ErgoError::Corruption(
                "manifest ID counters must be >= 1".into(),
            ));
        }
        Ok(Self {
            format_version,
            page_size,
            schema_version,
            checkpoint_lsn,
            next_txn_id,
            next_node_id,
            next_edge_id,
            next_prop_id,
            node_free_head,
            edge_free_head,
            prop_free_head,
            live_node_count,
            live_edge_count,
            node_page_count,
            edge_page_count,
            prop_page_count,
        })
    }

    /// Reads and validates `<data_dir>/manifest`.
    pub fn load(data_dir: &Path) -> Result<Self> {
        let path = data_dir.join("manifest");
        let mut file = File::open(&path)?;
        let mut bytes = Vec::with_capacity(MANIFEST_BYTE_LEN);
        file.read_to_end(&mut bytes)?;
        Self::decode(&bytes)
    }

    /// Atomically writes `<data_dir>/manifest` via temp-file write + `sync_all()` + rename.
    pub fn save_atomic(&self, data_dir: &Path) -> Result<()> {
        let tmp_path = data_dir.join("manifest.tmp");
        let final_path = data_dir.join("manifest");
        let encoded = self.encode();
        {
            let mut tmp = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .open(&tmp_path)?;
            tmp.write_all(&encoded)?;
            tmp.flush()?;
            tmp.sync_all()?;
        }
        std::fs::rename(&tmp_path, &final_path)?;
        sync_parent_dir_best_effort(data_dir);
        Ok(())
    }
}

/// Syncs parent directory metadata on Unix (best-effort no-op on Windows where dirs cannot be opened read-write).
pub(crate) fn sync_parent_dir_best_effort(dir: &Path) {
    #[cfg(unix)]
    {
        if let Ok(handle) = File::open(dir) {
            let _ = handle.sync_all();
        }
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
}
