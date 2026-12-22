//! Extension hooks decoupling `ergo-transaction` from concrete storage, index,
//! constraint, versioning, reactive, and cryptographic proof crates.

use ergo_core::{DeleteMode, EdgeId, EdgeRecord, Lsn, NodeId, NodeRecord, Result, TxnId};

use crate::wal_record::{CatalogWalEntry, IndexWalOp};
use crate::write_set::{CommittedBatch, TxnWriteSet};

/// Applies a validated, WAL-synced transaction batch atomically to storage and indexes.
pub trait TxnApplier {
    /// Applies every buffered mutation in `write_set` stamped with `commit_lsn`.
    fn apply_batch(&self, txn_id: TxnId, commit_lsn: Lsn, write_set: &TxnWriteSet) -> Result<()>;
}

/// Idempotent redo target driven by [`crate::recover_wal`].
pub trait RecoveryTarget {
    /// Applies an interned catalog entry idempotently.
    fn apply_catalog_entry(&mut self, entry: &CatalogWalEntry, lsn: Lsn) -> Result<()>;
    /// Applies a node insertion idempotently.
    fn apply_insert_node(&mut self, record: &NodeRecord, lsn: Lsn) -> Result<()>;
    /// Applies a node update post-image idempotently.
    fn apply_update_node(&mut self, record: &NodeRecord, lsn: Lsn) -> Result<()>;
    /// Applies a node deletion idempotently.
    fn apply_delete_node(&mut self, id: NodeId, mode: DeleteMode, lsn: Lsn) -> Result<()>;
    /// Applies an edge insertion idempotently.
    fn apply_insert_edge(&mut self, record: &EdgeRecord, lsn: Lsn) -> Result<()>;
    /// Applies an edge update post-image idempotently.
    fn apply_update_edge(&mut self, record: &EdgeRecord, lsn: Lsn) -> Result<()>;
    /// Applies an edge deletion idempotently.
    fn apply_delete_edge(&mut self, id: EdgeId, lsn: Lsn) -> Result<()>;
    /// Applies a secondary index mutation idempotently.
    fn apply_index_op(&mut self, op: &IndexWalOp, lsn: Lsn) -> Result<()>;
    /// Flushes recovered state and persists updated manifest counters.
    fn sync_after_recovery(&mut self, checkpoint_lsn: Lsn, next_txn_id: TxnId) -> Result<()>;
}

/// Pre-commit validation hook invoked inside the commit critical section before WAL append
/// (prerequisite for Phase 4 uniqueness/required constraints and Phase 14 ErgoGuard).
pub trait PreCommitValidator: Send + Sync {
    /// Rejects a transaction commit before WAL write if invariants would be violated.
    fn validate_commit(&self, txn_id: TxnId, read_ts: u64, write_set: &TxnWriteSet) -> Result<()>;
}

/// Post-commit observer receiving commit-ordered mutation batches
/// (prerequisite for Phase 8 change streams, Phase 11 ErgoVersion, Phase 13 ErgoLive, and Phase 15 ErgoProof).
pub trait CommitListener: Send + Sync {
    /// Called immediately after a batch is durably logged and applied, in strict `commit_ts` order.
    fn on_commit(&self, batch: &CommittedBatch);
}
