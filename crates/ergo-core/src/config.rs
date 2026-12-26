//! Engine configuration types and validation invariants.

use serde::{Deserialize, Serialize};

use crate::error::{ErgoError, Result};

/// Supported persistent page sizes (power of two).
pub const SUPPORTED_PAGE_SIZES: [usize; 4] = [4096, 8192, 16384, 32768];

/// Default page size in bytes (`8 KiB`).
pub const DEFAULT_PAGE_SIZE: usize = 8192;

/// Default buffer pool frame capacity (`16384` pages = `128 MiB` at `8 KiB` pages).
pub const DEFAULT_BUFFER_POOL_PAGES: usize = 16_384;

/// Default WAL segment rotation threshold (`64 MiB`).
pub const DEFAULT_WAL_SEGMENT_BYTES: u64 = 64 * 1024 * 1024;

/// Default maximum single WAL frame payload accepted during decode/recovery (`64 MiB`).
pub const DEFAULT_MAX_FRAME_PAYLOAD_BYTES: u32 = 64 * 1024 * 1024;

/// Default soft memory limit per executing query (`256 MiB`).
pub const DEFAULT_MAX_QUERY_MEMORY_BYTES: usize = 256 * 1024 * 1024;

/// Default query timeout (`30s`).
pub const DEFAULT_QUERY_TIMEOUT_MS: u64 = 30_000;

/// Default cap on variable-length path expansion depth.
pub const DEFAULT_MAX_PATH_HOPS: usize = 16;

/// Storage backend mode sharing the same logical engine interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StorageMode {
    /// Durable paged file storage on disk.
    #[default]
    Persistent,
    /// Volatile in-memory storage for tests and temporary graphs.
    InMemory,
}

/// Write-ahead log durability policy applied during transaction commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DurabilityPolicy {
    /// Call `sync_all()` before acknowledging `COMMIT` (default).
    #[default]
    Sync,
    /// Opt-in group commit window (bounded crash-loss window).
    BatchSync,
    /// Opt-in volatile mode with no `sync_all()` barrier (tests/benchmarks only).
    None,
}

/// Configuration for opening an ErgoDB storage backend or engine instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DbConfig {
    /// Storage mode (`persistent` or `in_memory`).
    pub storage_mode: StorageMode,
    /// Page size in bytes (must be one of `SUPPORTED_PAGE_SIZES`).
    pub page_size: usize,
    /// Maximum number of pages retained in the shared buffer pool.
    pub buffer_pool_pages: usize,
    /// Durability policy for WAL commits.
    pub durability: DurabilityPolicy,
    /// Group commit window in milliseconds (used only for `DurabilityPolicy::BatchSync`).
    pub batch_sync_ms: u64,
    /// WAL segment rotation threshold in bytes.
    pub wal_segment_bytes: u64,
    /// Maximum WAL frame payload bytes accepted during decode/recovery.
    pub max_frame_payload_bytes: u32,
    /// Soft memory budget per query in bytes.
    pub max_query_memory_bytes: usize,
    /// Query timeout in milliseconds.
    pub query_timeout_ms: u64,
    /// Safety cap for variable-length path hops.
    pub max_path_hops: usize,
    /// Open in read-only mode (rejects all mutations).
    pub read_only: bool,
    /// Minimum blob byte size eligible for content-addressed deduplication.
    pub blob_dedup_threshold_bytes: usize,
}

impl Default for DbConfig {
    fn default() -> Self {
        Self {
            storage_mode: StorageMode::Persistent,
            page_size: DEFAULT_PAGE_SIZE,
            buffer_pool_pages: DEFAULT_BUFFER_POOL_PAGES,
            durability: DurabilityPolicy::Sync,
            batch_sync_ms: 5,
            wal_segment_bytes: DEFAULT_WAL_SEGMENT_BYTES,
            max_frame_payload_bytes: DEFAULT_MAX_FRAME_PAYLOAD_BYTES,
            max_query_memory_bytes: DEFAULT_MAX_QUERY_MEMORY_BYTES,
            query_timeout_ms: DEFAULT_QUERY_TIMEOUT_MS,
            max_path_hops: DEFAULT_MAX_PATH_HOPS,
            read_only: false,
            blob_dedup_threshold_bytes: 256,
        }
    }
}

impl DbConfig {
    /// Returns a default configuration tailored for in-memory operation.
    #[must_use]
    pub fn in_memory() -> Self {
        Self {
            storage_mode: StorageMode::InMemory,
            durability: DurabilityPolicy::None,
            ..Self::default()
        }
    }

    /// Validates configuration invariants before opening storage.
    pub fn validate(&self) -> Result<()> {
        if !SUPPORTED_PAGE_SIZES.contains(&self.page_size) || !self.page_size.is_power_of_two() {
            return Err(ErgoError::InvalidConfig(format!(
                "unsupported page_size {}; expected one of {:?}",
                self.page_size, SUPPORTED_PAGE_SIZES
            )));
        }
        if self.buffer_pool_pages < 16 {
            return Err(ErgoError::InvalidConfig(format!(
                "buffer_pool_pages {} must be at least 16",
                self.buffer_pool_pages
            )));
        }
        if self.wal_segment_bytes < 4096 {
            return Err(ErgoError::InvalidConfig(
                "wal_segment_bytes must be at least 4096 bytes".into(),
            ));
        }
        if self.max_frame_payload_bytes < 1024 {
            return Err(ErgoError::InvalidConfig(
                "max_frame_payload_bytes must be at least 1024 bytes".into(),
            ));
        }
        if self.max_query_memory_bytes < 64 * 1024 {
            return Err(ErgoError::InvalidConfig(
                "max_query_memory_bytes must be at least 65536 bytes".into(),
            ));
        }
        if self.max_path_hops == 0 {
            return Err(ErgoError::InvalidConfig(
                "max_path_hops must be greater than zero".into(),
            ));
        }
        Ok(())
    }
}
