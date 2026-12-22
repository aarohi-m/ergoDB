//! Idempotent WAL crash recovery with torn-tail truncation and committed-only redo.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

use ergo_core::{Lsn, Result, TxnId};

use crate::checkpoint::CheckpointMeta;
use crate::hooks::RecoveryTarget;
use crate::wal::WalReader;
use crate::wal_record::WalPayload;

/// Detailed outcome of a WAL recovery pass (zero fabricated metrics).
#[derive(Debug, Clone)]
pub struct RecoveryReport {
    /// Number of WAL segment files scanned.
    pub segments_scanned: u64,
    /// Total valid frames decoded.
    pub frames_scanned: u64,
    /// Number of mutation records replayed into the recovery target.
    pub records_replayed: u64,
    /// Number of committed transactions replayed (with `commit_lsn > checkpoint_lsn`).
    pub committed_txns: u64,
    /// Number of incomplete/uncommitted transactions discarded.
    pub discarded_uncommitted_txns: u64,
    /// Number of explicitly aborted transactions skipped.
    pub aborted_txns: u64,
    /// Trailing corrupt/incomplete bytes truncated from the WAL.
    pub truncated_bytes: u64,
    /// Segment ID truncated, if any.
    pub truncated_segment: Option<u64>,
    /// Reason recovery stopped scanning early, if any.
    pub corruption_reason: Option<String>,
    /// Effective checkpoint LSN before replay.
    pub base_checkpoint_lsn: Lsn,
    /// Highest valid LSN retained after recovery.
    pub recovered_lsn: Lsn,
    /// Highest committed logical timestamp recovered.
    pub recovered_commit_ts: u64,
    /// Next transaction ID safe to allocate after recovery.
    pub recovered_next_txn_id: TxnId,
    /// Elapsed wall-clock duration of recovery.
    pub duration: Duration,
}

/// Scans WAL segments under `wal_dir`, truncates any torn/corrupt tail, and idempotently
/// replays all committed transactions strictly newer than the latest durable checkpoint.
pub fn recover_wal(
    wal_dir: &Path,
    manifest_checkpoint_lsn: Lsn,
    manifest_next_txn_id: TxnId,
    max_frame_payload_bytes: u32,
    target: &mut dyn RecoveryTarget,
) -> Result<RecoveryReport> {
    let start = Instant::now();
    let ckpt_meta = CheckpointMeta::load_optional(wal_dir)?;
    // Choose the lower of manifest & checkpoint.meta only if they disagree on safety,
    // actually choose `manifest_checkpoint_lsn` when `checkpoint.meta` is absent or ahead
    // of manifest (in case crash occurred between checkpoint.meta rename and manifest rename!).
    let base_checkpoint_lsn = match ckpt_meta {
        Some(meta) if meta.checkpoint_lsn.get() <= manifest_checkpoint_lsn.get() => {
            meta.checkpoint_lsn
        }
        _ => manifest_checkpoint_lsn,
    };

    let scan = WalReader::scan(wal_dir, max_frame_payload_bytes)?;
    if let (Some(seg), Some(off)) = (scan.truncated_segment, scan.truncated_offset) {
        WalReader::truncate_tail(wal_dir, seg, off)?;
    }

    let mut committed_info: BTreeMap<TxnId, (Lsn, u64)> = BTreeMap::new();
    let mut aborted_txns: HashSet<TxnId> = HashSet::new();
    let mut seen_txns: HashSet<TxnId> = HashSet::new();
    let mut max_txn_id = manifest_next_txn_id.get().saturating_sub(1);
    let mut max_commit_ts = ckpt_meta.map_or(0, |m| m.last_committed_ts);
    let mut highest_ckpt_lsn = base_checkpoint_lsn;

    if let Some(meta) = ckpt_meta {
        max_txn_id = max_txn_id.max(meta.next_txn_id.get().saturating_sub(1));
    }

    for frame in &scan.frames {
        if frame.txn_id.is_valid() {
            seen_txns.insert(frame.txn_id);
            max_txn_id = max_txn_id.max(frame.txn_id.get());
        }
        match &frame.payload {
            WalPayload::Commit { commit_ts } => {
                if !aborted_txns.contains(&frame.txn_id) {
                    committed_info.insert(frame.txn_id, (frame.lsn, *commit_ts));
                    max_commit_ts = max_commit_ts.max(*commit_ts);
                }
            }
            WalPayload::Abort => {
                aborted_txns.insert(frame.txn_id);
                committed_info.remove(&frame.txn_id);
            }
            WalPayload::CheckpointEnd { checkpoint_lsn }
                if checkpoint_lsn.get() > highest_ckpt_lsn.get() =>
            {
                highest_ckpt_lsn = *checkpoint_lsn;
            }
            _ => {}
        }
    }

    let mut records_replayed = 0u64;
    let mut replayed_txns: HashSet<TxnId> = HashSet::new();

    for frame in &scan.frames {
        if frame.lsn.get() <= base_checkpoint_lsn.get() {
            continue;
        }
        let Some(&(commit_lsn, _)) = committed_info.get(&frame.txn_id) else {
            continue;
        };
        if commit_lsn.get() <= base_checkpoint_lsn.get() {
            continue;
        }

        match &frame.payload {
            WalPayload::CatalogUpdate(entry) => {
                target.apply_catalog_entry(entry, frame.lsn)?;
                records_replayed += 1;
            }
            WalPayload::InsertNode(node) => {
                target.apply_insert_node(node, frame.lsn)?;
                records_replayed += 1;
            }
            WalPayload::UpdateNode(node) => {
                target.apply_update_node(node, frame.lsn)?;
                records_replayed += 1;
            }
            WalPayload::DeleteNode { id, mode } => {
                target.apply_delete_node(*id, *mode, frame.lsn)?;
                records_replayed += 1;
            }
            WalPayload::InsertEdge(edge) => {
                target.apply_insert_edge(edge, frame.lsn)?;
                records_replayed += 1;
            }
            WalPayload::UpdateEdge(edge) => {
                target.apply_update_edge(edge, frame.lsn)?;
                records_replayed += 1;
            }
            WalPayload::DeleteEdge { id } => {
                target.apply_delete_edge(*id, frame.lsn)?;
                records_replayed += 1;
            }
            WalPayload::IndexOp(op) => {
                target.apply_index_op(op, frame.lsn)?;
                records_replayed += 1;
            }
            WalPayload::Commit { .. } => {
                replayed_txns.insert(frame.txn_id);
            }
            WalPayload::Begin
            | WalPayload::Abort
            | WalPayload::CheckpointBegin { .. }
            | WalPayload::CheckpointEnd { .. } => {}
        }
    }

    let next_txn_id = TxnId(max_txn_id.saturating_add(1).max(1));
    if records_replayed > 0 || scan.truncated_bytes > 0 {
        target.sync_after_recovery(base_checkpoint_lsn, next_txn_id)?;
    }

    let discarded_uncommitted_txns = seen_txns
        .iter()
        .filter(|id| !committed_info.contains_key(id) && !aborted_txns.contains(id))
        .count() as u64;

    Ok(RecoveryReport {
        segments_scanned: scan.segments_scanned,
        frames_scanned: scan.frames.len() as u64,
        records_replayed,
        committed_txns: replayed_txns.len() as u64,
        discarded_uncommitted_txns,
        aborted_txns: aborted_txns.len() as u64,
        truncated_bytes: scan.truncated_bytes,
        truncated_segment: scan.truncated_segment,
        corruption_reason: scan.corruption_reason,
        base_checkpoint_lsn: highest_ckpt_lsn.min(base_checkpoint_lsn),
        recovered_lsn: scan.max_lsn,
        recovered_commit_ts: max_commit_ts,
        recovered_next_txn_id: next_txn_id,
        duration: start.elapsed(),
    })
}
