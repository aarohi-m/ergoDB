//! Snapshot-isolated transactions, CRC32-framed segmented WAL, checkpointing,
//! commit hooks, and crash recovery for ErgoDB.
//!
//! This crate depends only on `ergo-core` (keeping the workspace DAG strictly acyclic)
//! and binds to concrete storage/index engines through [`RecoveryTarget`] and
//! [`TxnApplier`].

pub mod checkpoint;
pub mod conflict;
pub mod hooks;
pub mod manager;
pub mod policy;
pub mod recovery;
pub mod snapshot;
pub mod wal;
pub mod wal_record;
pub mod write_set;

pub use checkpoint::{CHECKPOINT_FORMAT_VERSION, CHECKPOINT_MAGIC, CheckpointMeta};
pub use conflict::{ConflictKey, ConflictTracker};
pub use hooks::{CommitListener, PreCommitValidator, RecoveryTarget, TxnApplier};
pub use manager::{TransactionHandle, TxnManager, TxnStats};
pub use policy::{IsolationLevel, TxnConfig, TxnMode, TxnState};
pub use recovery::{RecoveryReport, recover_wal};
pub use snapshot::{SnapshotGuard, SnapshotView, VersionStore};
pub use wal::{WalReader, WalScanResult, WalWriter, segment_file_name};
pub use wal_record::{
    CatalogEntryKind, CatalogWalEntry, FrameDecodeError, IndexWalOp, WAL_FRAME_HEADER_SIZE,
    WAL_MAGIC, WAL_VERSION, WalFrame, WalPayload, WalRecordType,
};
pub use write_set::{CommittedBatch, TxnWriteSet};
