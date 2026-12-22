//! Snapshot-isolated transaction coordinator with WAL durability, conflict detection,
//! timeout enforcement, checkpointing, and commit hooks.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ergo_core::{EdgeId, EdgeRecord, ErgoError, Lsn, NodeId, NodeRecord, Result, TxnId};
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};

use crate::checkpoint::CheckpointMeta;
use crate::conflict::ConflictTracker;
use crate::hooks::{CommitListener, PreCommitValidator, TxnApplier};
use crate::policy::{TxnConfig, TxnMode, TxnState};
use crate::snapshot::{SnapshotGuard, SnapshotView, VersionStore};
use crate::wal::WalWriter;
use crate::wal_record::WalPayload;
use crate::write_set::{CommittedBatch, TxnWriteSet};

/// Live telemetry counters for active transactions, commits, conflicts, and WAL state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TxnStats {
    /// Currently open transactions.
    pub active_txns: u64,
    /// Total transactions committed since manager open.
    pub committed_txns: u64,
    /// Total explicit rollbacks and error aborts.
    pub aborted_txns: u64,
    /// Subset of aborts caused by write-write conflicts.
    pub conflict_aborts: u64,
    /// Subset of aborts caused by transaction timeouts.
    pub timeout_aborts: u64,
    /// Latest committed logical timestamp.
    pub last_commit_ts: u64,
    /// Latest WAL LSN written (`0` in pure in-memory mode).
    pub last_lsn: Lsn,
    /// Latest completed checkpoint LSN.
    pub last_checkpoint_lsn: Lsn,
    /// WAL bytes written since last checkpoint.
    pub bytes_since_checkpoint: u64,
    /// Active WAL segment count.
    pub wal_segments: u64,
}

impl Default for TxnStats {
    fn default() -> Self {
        Self {
            active_txns: 0,
            committed_txns: 0,
            aborted_txns: 0,
            conflict_aborts: 0,
            timeout_aborts: 0,
            last_commit_ts: 0,
            last_lsn: Lsn(0),
            last_checkpoint_lsn: Lsn(0),
            bytes_since_checkpoint: 0,
            wal_segments: 0,
        }
    }
}

/// Active transaction handle carrying snapshot timestamp, mode, timeout, and buffered write-set.
#[derive(Debug)]
pub struct TransactionHandle {
    /// Unique transaction identifier.
    pub txn_id: TxnId,
    /// Snapshot timestamp captured at `BEGIN`.
    pub read_ts: u64,
    /// Read-only or read-write mode.
    pub mode: TxnMode,
    /// Lifecycle state.
    pub state: TxnState,
    /// Start instant used for timeout checks.
    pub started_at: Instant,
    /// Maximum allowed transaction lifetime.
    pub timeout: Duration,
    /// Buffered local mutations (never applied to disk before commit).
    pub write_set: TxnWriteSet,
    snapshot_lease_id: u64,
}

impl TransactionHandle {
    /// Checks that this transaction is active, writable, and not timed out.
    pub fn ensure_writable(&self) -> Result<()> {
        if self.state != TxnState::Active {
            return Err(ErgoError::InvalidInput(format!(
                "transaction {} is not active (state: {:?})",
                self.txn_id, self.state
            )));
        }
        if self.mode == TxnMode::ReadOnly {
            return Err(ErgoError::ReadOnly);
        }
        self.check_timeout()
    }

    /// Checks whether this transaction has exceeded its configured timeout.
    pub fn check_timeout(&self) -> Result<()> {
        let elapsed = self.started_at.elapsed();
        if elapsed > self.timeout {
            return Err(ErgoError::TxnTimeout(self.timeout.as_millis() as u64));
        }
        Ok(())
    }

    /// Returns the captured snapshot metadata.
    #[must_use]
    pub const fn snapshot(&self) -> SnapshotView {
        SnapshotView {
            read_ts: self.read_ts,
        }
    }
}

struct CoordinatorState {
    next_txn_id: u64,
    next_lease_id: u64,
    last_commit_ts: u64,
    active_snapshots: BTreeMap<u64, u64>, // lease_id -> read_ts
    conflicts: ConflictTracker,
    versions: VersionStore,
    committed_txns: u64,
    aborted_txns: u64,
    conflict_aborts: u64,
    timeout_aborts: u64,
    last_checkpoint_lsn: Lsn,
}

impl CoordinatorState {
    fn min_active_read_ts(&self) -> Option<u64> {
        self.active_snapshots.values().copied().min()
    }

    fn gc(&mut self) {
        let oldest = self.min_active_read_ts();
        self.conflicts.gc(oldest);
        self.versions.gc(oldest);
    }
}

/// Central snapshot-isolation & WAL coordinator.
///
/// Supports both persistent mode (with segmented CRC32 WAL + checkpointing) and pure
/// in-memory mode using the exact same commit, conflict, and snapshot logic.
pub struct TxnManager {
    config: TxnConfig,
    wal_dir: Option<PathBuf>,
    wal: Option<Mutex<WalWriter>>,
    state: RwLock<CoordinatorState>,
    commit_gate: Mutex<()>,
    validators: RwLock<Vec<Arc<dyn PreCommitValidator>>>,
    listeners: RwLock<Vec<Arc<dyn CommitListener>>>,
}

impl TxnManager {
    /// Creates an in-memory transaction manager (no WAL files on disk).
    pub fn new_in_memory(config: TxnConfig) -> Result<Self> {
        config.validate()?;
        Ok(Self {
            config,
            wal_dir: None,
            wal: None,
            state: RwLock::new(CoordinatorState {
                next_txn_id: 1,
                next_lease_id: 1,
                last_commit_ts: 0,
                active_snapshots: BTreeMap::new(),
                conflicts: ConflictTracker::new(),
                versions: VersionStore::new(),
                committed_txns: 0,
                aborted_txns: 0,
                conflict_aborts: 0,
                timeout_aborts: 0,
                last_checkpoint_lsn: Lsn(0),
            }),
            commit_gate: Mutex::new(()),
            validators: RwLock::new(Vec::new()),
            listeners: RwLock::new(Vec::new()),
        })
    }

    /// Opens a persistent transaction manager resuming from recovered WAL coordinates.
    pub fn open_persistent(
        wal_dir: impl AsRef<Path>,
        config: TxnConfig,
        last_lsn: Lsn,
        checkpoint_lsn: Lsn,
        last_commit_ts: u64,
        next_txn_id: TxnId,
    ) -> Result<Self> {
        config.validate()?;
        let wal_dir = wal_dir.as_ref().to_path_buf();
        let writer = WalWriter::open(
            &wal_dir,
            config.wal_segment_bytes,
            config.max_frame_payload_bytes,
            last_lsn,
        )?;
        Ok(Self {
            config,
            wal_dir: Some(wal_dir),
            wal: Some(Mutex::new(writer)),
            state: RwLock::new(CoordinatorState {
                next_txn_id: next_txn_id.get().max(1),
                next_lease_id: 1,
                last_commit_ts,
                active_snapshots: BTreeMap::new(),
                conflicts: ConflictTracker::new(),
                versions: VersionStore::new(),
                committed_txns: 0,
                aborted_txns: 0,
                conflict_aborts: 0,
                timeout_aborts: 0,
                last_checkpoint_lsn: checkpoint_lsn,
            }),
            commit_gate: Mutex::new(()),
            validators: RwLock::new(Vec::new()),
            listeners: RwLock::new(Vec::new()),
        })
    }

    /// Registers a pre-commit validator executed atomically before WAL append.
    pub fn add_pre_commit_validator(&self, validator: Arc<dyn PreCommitValidator>) {
        self.validators.write().push(validator);
    }

    /// Registers a post-commit observer receiving commit-ordered batches.
    pub fn add_commit_listener(&self, listener: Arc<dyn CommitListener>) {
        self.listeners.write().push(listener);
    }

    /// Begins a new snapshot-isolated transaction.
    pub fn begin(&self, mode: TxnMode, timeout_override: Option<Duration>) -> TransactionHandle {
        let mut s = self.state.write();
        let txn_id = TxnId(s.next_txn_id);
        s.next_txn_id = s.next_txn_id.saturating_add(1);
        let lease_id = s.next_lease_id;
        s.next_lease_id = s.next_lease_id.saturating_add(1);
        let read_ts = s.last_commit_ts;
        s.active_snapshots.insert(lease_id, read_ts);
        TransactionHandle {
            txn_id,
            read_ts,
            mode,
            state: TxnState::Active,
            started_at: Instant::now(),
            timeout: timeout_override.unwrap_or(self.config.default_timeout),
            write_set: TxnWriteSet::default(),
            snapshot_lease_id: lease_id,
        }
    }

    /// Acquires a standalone read-only snapshot lease (released via [`Self::release_snapshot`]).
    pub fn acquire_snapshot(&self) -> SnapshotGuard {
        let mut s = self.state.write();
        let id = s.next_lease_id;
        s.next_lease_id = s.next_lease_id.saturating_add(1);
        let read_ts = s.last_commit_ts;
        s.active_snapshots.insert(id, read_ts);
        SnapshotGuard { read_ts, id }
    }

    /// Releases a standalone snapshot lease and runs version/conflict GC.
    pub fn release_snapshot(&self, guard: SnapshotGuard) {
        let mut s = self.state.write();
        s.active_snapshots.remove(&guard.id);
        s.gc();
    }

    /// Reads a node's visibility in the version store at `read_ts`.
    ///
    /// Returns:
    /// - `Some(Some(node))`: visible version at `read_ts`
    /// - `Some(None)`: absent/deleted at `read_ts`
    /// - `None`: untouched since oldest snapshot; fall back to base storage
    #[must_use]
    pub fn snapshot_node(&self, id: NodeId, read_ts: u64) -> Option<Option<NodeRecord>> {
        self.state
            .read()
            .versions
            .node_at(id, read_ts)
            .map(|o| o.cloned())
    }

    /// Reads an edge's visibility in the version store at `read_ts`.
    #[must_use]
    pub fn snapshot_edge(&self, id: EdgeId, read_ts: u64) -> Option<Option<EdgeRecord>> {
        self.state
            .read()
            .versions
            .edge_at(id, read_ts)
            .map(|o| o.cloned())
    }

    /// Commits a transaction atomically:
    /// 1. Validates active state & timeout.
    /// 2. Acquires commit gate (only during validation + WAL append + apply + publish).
    /// 3. Checks First-Committer-Wins conflicts & `PreCommitValidator` hooks.
    /// 4. Appends all mutation frames + `Commit` to WAL and enforces durability barrier
    ///    (`sync_all()` under `Sync` BEFORE acknowledging `Ok`).
    /// 5. Applies batch via `applier`, publishes MVCC versions & conflict keys, notifies listeners.
    pub fn commit(&self, txn: &mut TransactionHandle, applier: &dyn TxnApplier) -> Result<Lsn> {
        if txn.state != TxnState::Active {
            return Err(ErgoError::InvalidInput(format!(
                "cannot commit transaction {} in state {:?}",
                txn.txn_id, txn.state
            )));
        }
        if let Err(timeout_err) = txn.check_timeout() {
            self.abort_internal(txn, false, true);
            return Err(timeout_err);
        }

        // Read-only or empty transactions commit immediately with zero WAL I/O.
        if txn.mode == TxnMode::ReadOnly || txn.write_set.is_empty() {
            txn.state = TxnState::Committed;
            let mut s = self.state.write();
            s.active_snapshots.remove(&txn.snapshot_lease_id);
            s.committed_txns = s.committed_txns.saturating_add(1);
            s.gc();
            return Ok(Lsn(0));
        }

        txn.state = TxnState::Committing;
        let _gate = self.commit_gate.lock();

        if let Err(timeout_err) = txn.check_timeout() {
            self.abort_internal(txn, false, true);
            return Err(timeout_err);
        }

        // First-Committer-Wins conflict detection.
        {
            let s = self.state.read();
            if let Err(conflict_err) = s
                .conflicts
                .validate(txn.read_ts, &txn.write_set.conflict_keys)
            {
                drop(s);
                self.abort_internal(txn, true, false);
                return Err(conflict_err);
            }
        }

        // Pre-commit structural/schema validators (Phase 4 & Phase 14 ErgoGuard).
        {
            let validators = self.validators.read();
            for validator in validators.iter() {
                if let Err(err) = validator.validate_commit(txn.txn_id, txn.read_ts, &txn.write_set)
                {
                    drop(validators);
                    self.abort_internal(txn, false, false);
                    return Err(err);
                }
            }
        }

        let commit_ts = self.state.read().last_commit_ts.saturating_add(1);
        let commit_lsn = if let Some(wal_mutex) = &self.wal {
            let mut wal = wal_mutex.lock();
            self.append_txn_to_wal(&mut wal, txn.txn_id, commit_ts, &txn.write_set)?
        } else {
            Lsn(0)
        };

        // Apply mutations atomically to storage + indexes while holding commit_gate.
        applier.apply_batch(txn.txn_id, commit_lsn, &txn.write_set)?;

        // Publish MVCC versions, conflict keys, and commit timestamp together.
        let batch = {
            let mut s = self.state.write();
            for (id, node) in &txn.write_set.nodes_created {
                s.versions
                    .record_node(*id, None, commit_ts, Some(node.clone()));
            }
            for (id, (pre, post)) in &txn.write_set.nodes_updated {
                s.versions
                    .record_node(*id, pre.clone(), commit_ts, Some(post.clone()));
            }
            for (id, (pre, _)) in &txn.write_set.nodes_deleted {
                s.versions.record_node(*id, pre.clone(), commit_ts, None);
            }
            for (id, edge) in &txn.write_set.edges_created {
                s.versions
                    .record_edge(*id, None, commit_ts, Some(edge.clone()));
            }
            for (id, (pre, post)) in &txn.write_set.edges_updated {
                s.versions
                    .record_edge(*id, pre.clone(), commit_ts, Some(post.clone()));
            }
            for (id, pre) in &txn.write_set.edges_deleted {
                s.versions.record_edge(*id, pre.clone(), commit_ts, None);
            }
            s.conflicts
                .record_commit(commit_ts, &txn.write_set.conflict_keys);
            s.last_commit_ts = commit_ts;
            s.committed_txns = s.committed_txns.saturating_add(1);
            s.active_snapshots.remove(&txn.snapshot_lease_id);
            s.gc();

            CommittedBatch {
                txn_id: txn.txn_id,
                commit_ts,
                commit_lsn,
                write_set: std::mem::take(&mut txn.write_set),
            }
        };

        txn.state = TxnState::Committed;

        let listeners = self.listeners.read();
        for listener in listeners.iter() {
            listener.on_commit(&batch);
        }

        Ok(commit_lsn)
    }

    /// Explicitly rolls back an active transaction without modifying disk pages.
    pub fn rollback(&self, txn: &mut TransactionHandle) -> Result<()> {
        if txn.state != TxnState::Active {
            return Err(ErgoError::InvalidInput(format!(
                "cannot rollback transaction {} in state {:?}",
                txn.txn_id, txn.state
            )));
        }
        self.abort_internal(txn, false, false);
        Ok(())
    }

    /// Creates a durable checkpoint:
    /// 1. Acquires commit gate so no new commits race checkpoint LSN.
    /// 2. Writes `CheckpointBegin` marker.
    /// 3. Flushes & syncs all dirty data/index files via `flush_data`.
    /// 4. Writes `CheckpointEnd` and calls `sync_all()` on WAL.
    /// 5. Atomically updates `wal/checkpoint.meta` and purges superseded WAL segments.
    pub fn checkpoint(
        &self,
        flush_data: impl FnOnce(Lsn, TxnId) -> Result<()>,
    ) -> Result<Option<CheckpointMeta>> {
        let (Some(wal_dir), Some(wal_mutex)) = (&self.wal_dir, &self.wal) else {
            flush_data(Lsn(0), TxnId(self.state.read().next_txn_id))?;
            return Ok(None);
        };

        let _gate = self.commit_gate.lock();
        let (last_commit_ts, next_txn_id) = {
            let s = self.state.read();
            (s.last_commit_ts, TxnId(s.next_txn_id))
        };

        let mut wal = wal_mutex.lock();
        let target_lsn = wal.last_lsn();
        let begin_lsn = wal.append(
            TxnId::NONE,
            Lsn(0),
            WalPayload::CheckpointBegin { target_lsn },
        )?;
        wal.sync_all()?;

        // Caller flushes and syncs nodes.dat, edges.dat, properties.dat, catalog.dat, and manifest.
        flush_data(target_lsn, next_txn_id)?;

        let end_lsn = wal.append(
            TxnId::NONE,
            begin_lsn,
            WalPayload::CheckpointEnd {
                checkpoint_lsn: target_lsn,
            },
        )?;
        wal.sync_all()?;

        let meta = CheckpointMeta {
            checkpoint_lsn: target_lsn,
            wal_segment_id: wal.current_segment_id(),
            wal_offset: wal.current_offset(),
            last_committed_ts: last_commit_ts,
            next_txn_id,
        };
        meta.save_atomic(wal_dir)?;
        wal.reset_checkpoint_counter();
        let _ = end_lsn;
        let _ = wal.purge_segments_before(meta.wal_segment_id);
        self.state.write().last_checkpoint_lsn = target_lsn;

        Ok(Some(meta))
    }

    /// Returns live transaction & WAL telemetry.
    #[must_use]
    pub fn stats(&self) -> TxnStats {
        let s = self.state.read();
        let (last_lsn, bytes_since_checkpoint, wal_segments) = match &self.wal {
            Some(wal_mutex) => {
                let wal = wal_mutex.lock();
                (
                    wal.last_lsn(),
                    wal.bytes_since_checkpoint(),
                    wal.segment_count().unwrap_or(0),
                )
            }
            None => (Lsn(0), 0, 0),
        };
        TxnStats {
            active_txns: s.active_snapshots.len() as u64,
            committed_txns: s.committed_txns,
            aborted_txns: s.aborted_txns,
            conflict_aborts: s.conflict_aborts,
            timeout_aborts: s.timeout_aborts,
            last_commit_ts: s.last_commit_ts,
            last_lsn,
            last_checkpoint_lsn: s.last_checkpoint_lsn,
            bytes_since_checkpoint,
            wal_segments,
        }
    }

    /// Indicates whether WAL bytes since the last checkpoint reached the configured threshold.
    #[must_use]
    pub fn needs_checkpoint(&self) -> bool {
        match &self.wal {
            Some(wal_mutex) => {
                wal_mutex.lock().bytes_since_checkpoint() >= self.config.checkpoint_threshold_bytes
            }
            None => false,
        }
    }

    /// Forces a WAL `sync_all()` barrier (useful for flushing `BatchSync` windows cleanly).
    pub fn sync_wal(&self) -> Result<()> {
        if let Some(wal_mutex) = &self.wal {
            wal_mutex.lock().sync_all()?;
        }
        Ok(())
    }

    fn append_txn_to_wal(
        &self,
        wal: &mut WalWriter,
        txn_id: TxnId,
        commit_ts: u64,
        ws: &TxnWriteSet,
    ) -> Result<Lsn> {
        let mut prev = wal.append(txn_id, Lsn(0), WalPayload::Begin)?;
        for entry in &ws.catalog_entries {
            prev = wal.append(txn_id, prev, WalPayload::CatalogUpdate(entry.clone()))?;
        }
        for node in ws.nodes_created.values() {
            prev = wal.append(txn_id, prev, WalPayload::InsertNode(node.clone()))?;
        }
        for (_, post) in ws.nodes_updated.values() {
            prev = wal.append(txn_id, prev, WalPayload::UpdateNode(post.clone()))?;
        }
        for edge in ws.edges_created.values() {
            prev = wal.append(txn_id, prev, WalPayload::InsertEdge(edge.clone()))?;
        }
        for (_, post) in ws.edges_updated.values() {
            prev = wal.append(txn_id, prev, WalPayload::UpdateEdge(post.clone()))?;
        }
        for &id in ws.edges_deleted.keys() {
            prev = wal.append(txn_id, prev, WalPayload::DeleteEdge { id })?;
        }
        for (&id, &(_, mode)) in &ws.nodes_deleted {
            prev = wal.append(txn_id, prev, WalPayload::DeleteNode { id, mode })?;
        }
        for op in &ws.index_ops {
            prev = wal.append(txn_id, prev, WalPayload::IndexOp(op.clone()))?;
        }
        let commit_lsn = wal.append(txn_id, prev, WalPayload::Commit { commit_ts })?;
        wal.enforce_durability(self.config.durability, self.config.batch_sync_interval)?;
        Ok(commit_lsn)
    }

    fn abort_internal(&self, txn: &mut TransactionHandle, conflict: bool, timeout: bool) {
        txn.write_set = TxnWriteSet::default();
        txn.state = TxnState::Aborted;
        let mut s = self.state.write();
        s.active_snapshots.remove(&txn.snapshot_lease_id);
        s.aborted_txns = s.aborted_txns.saturating_add(1);
        if conflict {
            s.conflict_aborts = s.conflict_aborts.saturating_add(1);
        }
        if timeout {
            s.timeout_aborts = s.timeout_aborts.saturating_add(1);
        }
        s.gc();
    }
}
