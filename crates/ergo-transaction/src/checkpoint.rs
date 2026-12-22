//! Atomic checkpoint descriptor stored at `<data_dir>/wal/checkpoint.meta`.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;

use bytes::{Buf, BufMut, BytesMut};
use ergo_core::{ErgoError, Lsn, Result, TxnId};

/// Magic bytes for `checkpoint.meta` (`"ERCK"`).
pub const CHECKPOINT_MAGIC: [u8; 4] = *b"ERCK";

/// Current checkpoint metadata binary format version.
pub const CHECKPOINT_FORMAT_VERSION: u16 = 1;

const CHECKPOINT_BYTE_LEN: usize = 4 + 2 + 2 + (5 * 8) + 4; // 52 bytes

/// Latest durably completed checkpoint metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckpointMeta {
    /// Highest WAL LSN whose dirty data pages are durably synced on disk.
    pub checkpoint_lsn: Lsn,
    /// WAL segment ID containing `checkpoint_lsn`.
    pub wal_segment_id: u64,
    /// Byte offset inside `wal_segment_id` immediately following the `CheckpointEnd` frame.
    pub wal_offset: u64,
    /// Highest `commit_ts` included in this checkpoint.
    pub last_committed_ts: u64,
    /// Next transaction ID to allocate after this checkpoint.
    pub next_txn_id: TxnId,
}

impl CheckpointMeta {
    /// Encodes with trailing CRC32 checksum.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut buf = BytesMut::with_capacity(CHECKPOINT_BYTE_LEN);
        buf.put_slice(&CHECKPOINT_MAGIC);
        buf.put_u16_le(CHECKPOINT_FORMAT_VERSION);
        buf.put_u16_le(0);
        buf.put_u64_le(self.checkpoint_lsn.get());
        buf.put_u64_le(self.wal_segment_id);
        buf.put_u64_le(self.wal_offset);
        buf.put_u64_le(self.last_committed_ts);
        buf.put_u64_le(self.next_txn_id.get());
        let crc = crc32fast::hash(&buf);
        buf.put_u32_le(crc);
        buf.to_vec()
    }

    /// Decodes and strictly validates magic, version, length, and CRC32.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() != CHECKPOINT_BYTE_LEN {
            return Err(ErgoError::Corruption(format!(
                "checkpoint.meta length mismatch: expected {CHECKPOINT_BYTE_LEN}, found {}",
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
                "checkpoint.meta CRC32 mismatch (stored={stored_crc:#010x}, computed={computed_crc:#010x})"
            )));
        }
        let mut cur = body;
        let mut magic = [0u8; 4];
        cur.copy_to_slice(&mut magic);
        if magic != CHECKPOINT_MAGIC {
            return Err(ErgoError::Corruption(
                "invalid checkpoint.meta magic bytes".into(),
            ));
        }
        let version = cur.get_u16_le();
        if version != CHECKPOINT_FORMAT_VERSION {
            return Err(ErgoError::FormatVersionMismatch {
                artifact: "checkpoint.meta".into(),
                found: version,
                supported: CHECKPOINT_FORMAT_VERSION,
            });
        }
        let _reserved = cur.get_u16_le();
        let checkpoint_lsn = Lsn(cur.get_u64_le());
        let wal_segment_id = cur.get_u64_le();
        let wal_offset = cur.get_u64_le();
        let last_committed_ts = cur.get_u64_le();
        let next_txn_id = TxnId(cur.get_u64_le());
        if next_txn_id.get() == 0 {
            return Err(ErgoError::Corruption(
                "checkpoint.meta next_txn_id must be >= 1".into(),
            ));
        }
        Ok(Self {
            checkpoint_lsn,
            wal_segment_id,
            wal_offset,
            last_committed_ts,
            next_txn_id,
        })
    }

    /// Loads `<wal_dir>/checkpoint.meta` if present; returns `Ok(None)` when absent.
    pub fn load_optional(wal_dir: &Path) -> Result<Option<Self>> {
        let path = wal_dir.join("checkpoint.meta");
        if !path.exists() {
            return Ok(None);
        }
        let mut file = File::open(&path)?;
        let mut bytes = Vec::with_capacity(CHECKPOINT_BYTE_LEN);
        file.read_to_end(&mut bytes)?;
        Ok(Some(Self::decode(&bytes)?))
    }

    /// Atomically persists `<wal_dir>/checkpoint.meta` via temp-write + `sync_all()` + rename.
    pub fn save_atomic(&self, wal_dir: &Path) -> Result<()> {
        std::fs::create_dir_all(wal_dir)?;
        let tmp_path = wal_dir.join("checkpoint.meta.tmp");
        let final_path = wal_dir.join("checkpoint.meta");
        let encoded = self.encode();
        {
            let mut file = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .open(&tmp_path)?;
            file.write_all(&encoded)?;
            file.flush()?;
            file.sync_all()?;
        }
        std::fs::rename(&tmp_path, &final_path)?;
        #[cfg(unix)]
        {
            if let Ok(dir) = File::open(wal_dir) {
                let _ = dir.sync_all();
            }
        }
        Ok(())
    }
}
