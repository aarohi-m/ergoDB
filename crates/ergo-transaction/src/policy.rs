//! Transaction modes, states, isolation levels, and manager configuration.

use std::time::Duration;

use ergo_core::{
    DEFAULT_MAX_FRAME_PAYLOAD_BYTES, DEFAULT_WAL_SEGMENT_BYTES, DbConfig, DurabilityPolicy,
    ErgoError, Result,
};
use serde::{Deserialize, Serialize};

/// Transaction access mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TxnMode {
    /// Read-only snapshot transaction; rejects all mutation attempts.
    ReadOnly,
    /// Read-write snapshot transaction buffering mutations until commit.
    #[default]
    ReadWrite,
}

/// Lifecycle state of a transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TxnState {
    /// Active and accepting reads (and buffered writes if `ReadWrite`).
    Active,
    /// Currently validating, forcing WAL, and applying mutations.
    Committing,
    /// Durably committed (under `DurabilityPolicy::Sync`) and published.
    Committed,
    /// Rolled back or aborted due to conflict, timeout, or validation failure.
    Aborted,
}

/// Transaction isolation level.
///
/// ErgoDB currently implements and verifies **Snapshot Isolation** (preventing dirty reads,
/// non-repeatable reads, and lost updates). Write skew across disjoint write sets remains
/// possible unless serializable predicate locking is added in a later phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IsolationLevel {
    /// First-committer-wins snapshot isolation backed by `VersionStore`.
    #[default]
    SnapshotIsolation,
}

/// Configuration for [`crate::TxnManager`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxnConfig {
    /// WAL durability policy applied on commit.
    pub durability: DurabilityPolicy,
    /// Group-commit window used only when `durability == DurabilityPolicy::BatchSync`.
    pub batch_sync_interval: Duration,
    /// Maximum WAL segment size before rotating to a new segment file.
    pub wal_segment_bytes: u64,
    /// Maximum WAL frame payload bytes accepted during decode/recovery.
    pub max_frame_payload_bytes: u32,
    /// Default timeout applied to transactions without an explicit override.
    pub default_timeout: Duration,
    /// Automatic checkpoint recommendation threshold in WAL bytes.
    pub checkpoint_threshold_bytes: u64,
}

impl Default for TxnConfig {
    fn default() -> Self {
        Self {
            durability: DurabilityPolicy::Sync,
            batch_sync_interval: Duration::from_millis(5),
            wal_segment_bytes: DEFAULT_WAL_SEGMENT_BYTES,
            max_frame_payload_bytes: DEFAULT_MAX_FRAME_PAYLOAD_BYTES,
            default_timeout: Duration::from_secs(30),
            checkpoint_threshold_bytes: 128 * 1024 * 1024,
        }
    }
}

impl TxnConfig {
    /// Builds a [`TxnConfig`] from the workspace [`DbConfig`].
    #[must_use]
    pub fn from_db_config(cfg: &DbConfig) -> Self {
        Self {
            durability: cfg.durability,
            batch_sync_interval: Duration::from_millis(cfg.batch_sync_ms),
            wal_segment_bytes: cfg.wal_segment_bytes,
            max_frame_payload_bytes: cfg.max_frame_payload_bytes,
            default_timeout: Duration::from_millis(cfg.query_timeout_ms),
            checkpoint_threshold_bytes: 128 * 1024 * 1024,
        }
    }

    /// Validates transaction configuration bounds.
    pub fn validate(&self) -> Result<()> {
        if self.wal_segment_bytes < 4096 {
            return Err(ErgoError::InvalidConfig(
                "wal_segment_bytes must be at least 4096".into(),
            ));
        }
        if self.max_frame_payload_bytes < 1024 {
            return Err(ErgoError::InvalidConfig(
                "max_frame_payload_bytes must be at least 1024".into(),
            ));
        }
        if self.default_timeout.is_zero() {
            return Err(ErgoError::InvalidConfig(
                "default_timeout must be greater than zero".into(),
            ));
        }
        Ok(())
    }
}
