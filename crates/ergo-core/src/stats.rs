//! Runtime telemetry, buffer pool statistics, integrity reports, and compaction reports.

use serde::{Deserialize, Serialize};

use crate::config::StorageMode;
use crate::id::PageId;

/// Live buffer pool counters (zero fabricated values).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BufferPoolStats {
    /// Configured maximum frame capacity.
    pub capacity_pages: usize,
    /// Current number of resident frames.
    pub resident_pages: usize,
    /// Number of resident dirty frames awaiting flush.
    pub dirty_pages: usize,
    /// Total cache hits.
    pub hits: u64,
    /// Total cache misses (disk reads).
    pub misses: u64,
    /// Total page evictions.
    pub evictions: u64,
    /// Total dirty pages flushed to disk.
    pub flushes: u64,
}

impl BufferPoolStats {
    /// Computes hit rate in `[0.0, 1.0]`, or `0.0` when no lookups have occurred.
    #[must_use]
    pub fn hit_rate(&self) -> f64 {
        let total = self.hits.saturating_add(self.misses);
        if total == 0 {
            0.0
        } else {
            self.hits as f64 / total as f64
        }
    }
}

/// Real storage engine statistics.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageStats {
    /// Active storage backend mode.
    pub mode: StorageMode,
    /// Configured page size in bytes (`0` for pure in-memory mode).
    pub page_size: usize,
    /// Live node count.
    pub node_count: u64,
    /// Live edge count.
    pub edge_count: u64,
    /// Interned label count.
    pub label_count: u64,
    /// Interned relationship type count.
    pub rel_type_count: u64,
    /// Interned property key count.
    pub prop_key_count: u64,
    /// Total allocated bytes across data files (`0` for pure in-memory mode).
    pub disk_bytes: u64,
    /// Buffer pool telemetry.
    pub buffer_pool: BufferPoolStats,
    /// Number of deduplicated large property blobs currently referenced.
    pub dedup_blob_count: u64,
}

/// Single integrity finding reported by storage verification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntegrityIssue {
    /// Storage file or component where the issue occurred.
    pub component: String,
    /// Optional page ID associated with the issue.
    pub page_id: Option<PageId>,
    /// Human-readable description.
    pub message: String,
}

/// Result of running a full storage integrity verification pass.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntegrityReport {
    /// `true` when zero integrity issues were detected.
    pub ok: bool,
    /// Total pages inspected (including header & CRC32 checks).
    pub pages_checked: u64,
    /// Total live node records checked.
    pub nodes_checked: u64,
    /// Total live edge records checked.
    pub edges_checked: u64,
    /// Total property/overflow blobs checked.
    pub blobs_checked: u64,
    /// List of detected inconsistencies (empty when `ok == true`).
    pub issues: Vec<IntegrityIssue>,
}

/// Result of running storage compaction.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactionReport {
    /// Data bytes before compaction.
    pub bytes_before: u64,
    /// Data bytes after compaction.
    pub bytes_after: u64,
    /// Live property blobs rewritten.
    pub blobs_rewritten: u64,
    /// Dead/unreferenced pages reclaimed.
    pub pages_reclaimed: u64,
}

impl CompactionReport {
    /// Bytes reclaimed (`bytes_before.saturating_sub(bytes_after)`).
    #[must_use]
    pub const fn bytes_reclaimed(&self) -> u64 {
        self.bytes_before.saturating_sub(self.bytes_after)
    }
}
