#![allow(missing_docs, clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use chrono::Utc;
use ergo_core::{
    DeleteMode, DurabilityPolicy, EdgeId, EdgeRecord, EntityMeta, ErgoError, ErrorCode, LabelId,
    Lsn, NodeId, NodeRecord, PropKeyId, RelTypeId, Result, TxnId, Value,
};
use ergo_transaction::wal::{list_segments, parse_segment_id, segment_file_name};
use ergo_transaction::{
    CatalogEntryKind, CatalogWalEntry, CheckpointMeta, CommitListener, CommittedBatch, IndexWalOp,
    PreCommitValidator, RecoveryTarget, TxnApplier, TxnConfig, TxnManager, TxnMode, TxnState,
    TxnWriteSet, WAL_FRAME_HEADER_SIZE, WAL_MAGIC, WalFrame, WalPayload, WalWriter, recover_wal,
};
use tempfile::TempDir;

#[derive(Default)]
struct MockStore {
    nodes: Mutex<BTreeMap<NodeId, NodeRecord>>,
    edges: Mutex<BTreeMap<EdgeId, EdgeRecord>>,
    catalog: Mutex<Vec<CatalogWalEntry>>,
    index_ops: Mutex<Vec<IndexWalOp>>,
    synced_ckpt: Mutex<Option<(Lsn, TxnId)>>,
}

impl TxnApplier for MockStore {
    fn apply_batch(&self, _txn_id: TxnId, _commit_lsn: Lsn, ws: &TxnWriteSet) -> Result<()> {
        let mut nodes = self.nodes.lock().unwrap();
        let mut edges = self.edges.lock().unwrap();
        for c in &ws.catalog_entries {
            self.catalog.lock().unwrap().push(c.clone());
        }
        for (id, n) in &ws.nodes_created {
            nodes.insert(*id, n.clone());
        }
        for (id, (_, n)) in &ws.nodes_updated {
            nodes.insert(*id, n.clone());
        }
        for (id, e) in &ws.edges_created {
            edges.insert(*id, e.clone());
        }
        for (id, (_, e)) in &ws.edges_updated {
            edges.insert(*id, e.clone());
        }
        for id in ws.edges_deleted.keys() {
            edges.remove(id);
        }
        for (id, (_, mode)) in &ws.nodes_deleted {
            if *mode == DeleteMode::Detach {
                edges.retain(|_, e| e.src != *id && e.dst != *id);
            }
            nodes.remove(id);
        }
        for op in &ws.index_ops {
            self.index_ops.lock().unwrap().push(op.clone());
        }
        Ok(())
    }
}

impl RecoveryTarget for MockStore {
    fn apply_catalog_entry(&mut self, entry: &CatalogWalEntry, _lsn: Lsn) -> Result<()> {
        self.catalog.lock().unwrap().push(entry.clone());
        Ok(())
    }
    fn apply_insert_node(&mut self, record: &NodeRecord, _lsn: Lsn) -> Result<()> {
        self.nodes.lock().unwrap().insert(record.id, record.clone());
        Ok(())
    }
    fn apply_update_node(&mut self, record: &NodeRecord, _lsn: Lsn) -> Result<()> {
        self.nodes.lock().unwrap().insert(record.id, record.clone());
        Ok(())
    }
    fn apply_delete_node(&mut self, id: NodeId, mode: DeleteMode, _lsn: Lsn) -> Result<()> {
        if mode == DeleteMode::Detach {
            self.edges
                .lock()
                .unwrap()
                .retain(|_, e| e.src != id && e.dst != id);
        }
        self.nodes.lock().unwrap().remove(&id);
        Ok(())
    }
    fn apply_insert_edge(&mut self, record: &EdgeRecord, _lsn: Lsn) -> Result<()> {
        self.edges.lock().unwrap().insert(record.id, record.clone());
        Ok(())
    }
    fn apply_update_edge(&mut self, record: &EdgeRecord, _lsn: Lsn) -> Result<()> {
        self.edges.lock().unwrap().insert(record.id, record.clone());
        Ok(())
    }
    fn apply_delete_edge(&mut self, id: EdgeId, _lsn: Lsn) -> Result<()> {
        self.edges.lock().unwrap().remove(&id);
        Ok(())
    }
    fn apply_index_op(&mut self, op: &IndexWalOp, _lsn: Lsn) -> Result<()> {
        self.index_ops.lock().unwrap().push(op.clone());
        Ok(())
    }
    fn sync_after_recovery(&mut self, checkpoint_lsn: Lsn, next_txn_id: TxnId) -> Result<()> {
        *self.synced_ckpt.lock().unwrap() = Some((checkpoint_lsn, next_txn_id));
        Ok(())
    }
}

fn make_node(id: u64, name: &str, txn: TxnId) -> NodeRecord {
    NodeRecord {
        id: NodeId(id),
        labels: vec![LabelId(1)],
        properties: BTreeMap::from([(PropKeyId(1), Value::string(name))]),
        meta: EntityMeta::new(Utc::now(), txn),
    }
}

struct RejectNamedValidator {
    forbidden: String,
}

impl PreCommitValidator for RejectNamedValidator {
    fn validate_commit(&self, _txn_id: TxnId, _read_ts: u64, ws: &TxnWriteSet) -> Result<()> {
        for n in ws.nodes_created.values() {
            if n.properties.get(&PropKeyId(1)) == Some(&Value::string(self.forbidden.as_str())) {
                return Err(ErgoError::InvalidInput("forbidden name".into()));
            }
        }
        Ok(())
    }
}

#[derive(Default)]
struct RecordingListener {
    batches: Mutex<Vec<(TxnId, u64, Lsn)>>,
}

impl CommitListener for RecordingListener {
    fn on_commit(&self, batch: &CommittedBatch) {
        self.batches
            .lock()
            .unwrap()
            .push((batch.txn_id, batch.commit_ts, batch.commit_lsn));
    }
}

#[test]
fn begin_commit_rollback_read_only_and_hooks() {
    let dir = TempDir::new().unwrap();
    let cfg = TxnConfig::default();
    let mgr = TxnManager::open_persistent(dir.path(), cfg, Lsn(0), Lsn(0), 0, TxnId(1)).unwrap();
    let store = MockStore::default();
    let listener = Arc::new(RecordingListener::default());
    mgr.add_commit_listener(listener.clone());
    mgr.add_pre_commit_validator(Arc::new(RejectNamedValidator {
        forbidden: "blocked".into(),
    }));

    // Read-only txn rejects writes and commits with Lsn(0) (no WAL append).
    let mut ro = mgr.begin(TxnMode::ReadOnly, None);
    assert_eq!(
        ro.ensure_writable().unwrap_err().code(),
        ErrorCode::ReadOnly
    );
    let ro_lsn = mgr.commit(&mut ro, &store).unwrap();
    assert_eq!(ro_lsn, Lsn(0));
    assert_eq!(mgr.stats().last_lsn, Lsn(0));

    // Rollback discards write-set with zero WAL or store side effects.
    let mut rolled = mgr.begin(TxnMode::ReadWrite, None);
    rolled
        .write_set
        .record_insert_node(make_node(1, "ghost", rolled.txn_id));
    mgr.rollback(&mut rolled).unwrap();
    assert_eq!(rolled.state, TxnState::Aborted);
    assert!(store.nodes.lock().unwrap().is_empty());
    assert_eq!(mgr.stats().last_lsn, Lsn(0));
    assert!(listener.batches.lock().unwrap().is_empty());

    // PreCommitValidator rejects commit BEFORE WAL write.
    let mut rejected = mgr.begin(TxnMode::ReadWrite, None);
    rejected
        .write_set
        .record_insert_node(make_node(1, "blocked", rejected.txn_id));
    assert_eq!(
        mgr.commit(&mut rejected, &store).unwrap_err().code(),
        ErrorCode::InvalidInput
    );
    assert_eq!(rejected.state, TxnState::Aborted);
    assert_eq!(mgr.stats().last_lsn, Lsn(0));
    assert!(listener.batches.lock().unwrap().is_empty());

    // Valid commit writes WAL, applies store, fires listener with monotonic commit_ts.
    let mut t1 = mgr.begin(TxnMode::ReadWrite, None);
    t1.write_set.record_catalog(CatalogWalEntry {
        kind: CatalogEntryKind::Label,
        id: 1,
        name: "Person".into(),
    });
    t1.write_set
        .record_insert_node(make_node(1, "Alice", t1.txn_id));
    t1.write_set.record_index_op(IndexWalOp::Put {
        index_id: 1,
        key: b"Alice".to_vec(),
        value: 1u64.to_le_bytes().to_vec(),
    });
    let lsn1 = mgr.commit(&mut t1, &store).unwrap();
    assert!(lsn1.get() > 0);
    assert_eq!(store.nodes.lock().unwrap().len(), 1);
    assert_eq!(listener.batches.lock().unwrap().len(), 1);
    assert_eq!(listener.batches.lock().unwrap()[0].1, 1);

    // Same-txn create then delete cancels cleanly out of write-set.
    let mut noop = mgr.begin(TxnMode::ReadWrite, None);
    noop.write_set
        .record_insert_node(make_node(99, "temp", noop.txn_id));
    noop.write_set
        .record_delete_node(NodeId(99), None, DeleteMode::Restrict);
    assert!(noop.write_set.is_empty());
    assert_eq!(mgr.commit(&mut noop, &store).unwrap(), Lsn(0));
}

#[test]
fn snapshot_isolation_and_write_conflict_detection() {
    let mgr = Arc::new(TxnManager::new_in_memory(TxnConfig::default()).unwrap());
    let store = Arc::new(MockStore::default());

    // Seed node 1 = "v1".
    let n1_v1 = make_node(1, "v1", TxnId(1));
    let mut seed = mgr.begin(TxnMode::ReadWrite, None);
    seed.write_set.record_insert_node(n1_v1.clone());
    mgr.commit(&mut seed, store.as_ref()).unwrap();

    // Reader begins at commit_ts = 1.
    let reader = mgr.acquire_snapshot();
    assert_eq!(reader.read_ts, 1);

    // Two concurrent writers start from commit_ts = 1 and modify Node(1).
    let mut w1 = mgr.begin(TxnMode::ReadWrite, None);
    let mut w2 = mgr.begin(TxnMode::ReadWrite, None);
    let n1_v2 = make_node(1, "v2", w1.txn_id);
    let n1_v3 = make_node(1, "v3", w2.txn_id);
    w1.write_set
        .record_update_node(Some(n1_v1.clone()), n1_v2.clone());
    w2.write_set
        .record_update_node(Some(n1_v1.clone()), n1_v3.clone());

    // Writer 3 inserts disjoint Node(2) -> must NOT conflict with w1!
    let mut w3 = mgr.begin(TxnMode::ReadWrite, None);
    let n2 = make_node(2, "disjoint", w3.txn_id);
    w3.write_set.record_insert_node(n2);

    mgr.commit(&mut w1, store.as_ref()).unwrap();
    mgr.commit(&mut w3, store.as_ref()).unwrap();
    assert_eq!(
        mgr.commit(&mut w2, store.as_ref()).unwrap_err().code(),
        ErrorCode::WriteConflict
    );
    assert_eq!(mgr.stats().conflict_aborts, 1);

    // Reader at read_ts=1 STILL sees Node(1) == "v1" and Node(2) == None (absent)!
    assert_eq!(
        mgr.snapshot_node(NodeId(1), reader.read_ts),
        Some(Some(n1_v1))
    );
    assert_eq!(mgr.snapshot_node(NodeId(2), reader.read_ts), Some(None));

    // Delete Node(1) at commit_ts=4; reader at read_ts=1 STILL sees "v1"!
    let mut del = mgr.begin(TxnMode::ReadWrite, None);
    del.write_set
        .record_delete_node(NodeId(1), Some(n1_v2), DeleteMode::Detach);
    mgr.commit(&mut del, store.as_ref()).unwrap();
    assert_eq!(
        mgr.snapshot_node(NodeId(1), reader.read_ts)
            .unwrap()
            .unwrap()
            .properties
            .get(&PropKeyId(1)),
        Some(&Value::string("v1"))
    );

    // Releasing reader drains MVCC versions via GC.
    mgr.release_snapshot(reader);
    assert_eq!(mgr.stats().active_txns, 0);
    assert!(mgr.snapshot_node(NodeId(1), 4).is_none());

    // Unique index key conflict detection test.
    let mut u1 = mgr.begin(TxnMode::ReadWrite, None);
    let mut u2 = mgr.begin(TxnMode::ReadWrite, None);
    u1.write_set
        .record_insert_node(make_node(10, "alice1", u1.txn_id));
    u1.write_set
        .add_unique_conflict_key(7, b"email:a@b".to_vec());
    u2.write_set
        .record_insert_node(make_node(11, "alice2", u2.txn_id));
    u2.write_set
        .add_unique_conflict_key(7, b"email:a@b".to_vec());
    mgr.commit(&mut u1, store.as_ref()).unwrap();
    assert_eq!(
        mgr.commit(&mut u2, store.as_ref()).unwrap_err().code(),
        ErrorCode::WriteConflict
    );

    // Parallel stress: 8 threads racing to update Node(50); exactly 1 wins at same snapshot.
    let mut s2 = mgr.begin(TxnMode::ReadWrite, None);
    let base50 = make_node(50, "init", s2.txn_id);
    s2.write_set.record_insert_node(base50.clone());
    mgr.commit(&mut s2, store.as_ref()).unwrap();

    // Parallel stress: collect all 8 snapshots at the exact same read_ts, then release via
    // Barrier so all 8 truly race simultaneously inside commit(); exactly 1 must win FCW!
    let barrier = Arc::new(std::sync::Barrier::new(8));
    let expected_read_ts = mgr.stats().last_commit_ts;
    let txs: Vec<_> = (0..8)
        .map(|i| {
            let mut tx = mgr.begin(TxnMode::ReadWrite, None);
            assert_eq!(tx.read_ts, expected_read_ts);
            tx.write_set.record_update_node(
                Some(base50.clone()),
                make_node(50, &format!("t{i}"), tx.txn_id),
            );
            tx
        })
        .collect();
    let handles: Vec<_> = txs
        .into_iter()
        .map(|mut tx| {
            let mgr = mgr.clone();
            let store = store.clone();
            let barrier = barrier.clone();
            thread::spawn(move || {
                barrier.wait();
                mgr.commit(&mut tx, store.as_ref()).is_ok()
            })
        })
        .collect();
    let wins = handles
        .into_iter()
        .map(|h| h.join().unwrap())
        .filter(|&ok| ok)
        .count();
    assert_eq!(wins, 1, "exactly one concurrent writer should win FCW");
}

#[test]
fn transaction_timeout_enforcement() {
    let mgr = TxnManager::new_in_memory(TxnConfig::default()).unwrap();
    let store = MockStore::default();
    let mut tx = mgr.begin(TxnMode::ReadWrite, Some(Duration::from_millis(20)));
    tx.write_set
        .record_insert_node(make_node(1, "late", tx.txn_id));
    thread::sleep(Duration::from_millis(35));
    assert_eq!(
        mgr.commit(&mut tx, &store).unwrap_err().code(),
        ErrorCode::TxnTimeout
    );
    assert_eq!(mgr.stats().timeout_aborts, 1);
    assert!(store.nodes.lock().unwrap().is_empty());
}

#[test]
fn wal_rotation_oversized_frame_and_checkpoint_purge() {
    let dir = TempDir::new().unwrap();
    let cfg = TxnConfig {
        durability: DurabilityPolicy::Sync,
        wal_segment_bytes: 4096, // Tiny segment size to force multiple rotations.
        max_frame_payload_bytes: 1024 * 1024,
        ..TxnConfig::default()
    };
    let mgr = TxnManager::open_persistent(dir.path(), cfg, Lsn(0), Lsn(0), 0, TxnId(1)).unwrap();
    let store = MockStore::default();

    // Commit 30 nodes with 1 KiB property payloads -> forces several segment rotations.
    let big = "x".repeat(1024);
    for i in 1..=30u64 {
        let mut tx = mgr.begin(TxnMode::ReadWrite, None);
        tx.write_set
            .record_insert_node(make_node(i, &big, tx.txn_id));
        mgr.commit(&mut tx, &store).unwrap();
    }
    assert!(mgr.stats().wal_segments >= 4);

    // Single frame larger than wal_segment_bytes (8 KiB > 4 KiB) must NOT spin infinitely!
    let mut huge_tx = mgr.begin(TxnMode::ReadWrite, None);
    huge_tx
        .write_set
        .record_insert_node(make_node(31, &"H".repeat(8192), huge_tx.txn_id));
    mgr.commit(&mut huge_tx, &store).unwrap();

    // Checkpoint purges superseded WAL segments cleanly.
    let ckpt = mgr
        .checkpoint(|_lsn, _next_txn| Ok(()))
        .unwrap()
        .expect("persistent checkpoint returns meta");
    assert!(ckpt.checkpoint_lsn.get() > 0);
    assert_eq!(list_segments(dir.path()).unwrap().len(), 1);
    assert_eq!(parse_segment_id(&segment_file_name(7)), Some(7));
}

#[test]
fn wal_fault_injection_truncation_crc_oversize_version_and_checkpoint() {
    let dir = TempDir::new().unwrap();
    let max_payload = 64 * 1024u32;

    // Write 2 committed txns and 1 uncommitted txn directly via WalWriter.
    let valid_end_len: u64;
    {
        let mut w = WalWriter::open(dir.path(), 1024 * 1024, max_payload, Lsn(0)).unwrap();
        let b1 = w.append(TxnId(1), Lsn(0), WalPayload::Begin).unwrap();
        let n1 = w
            .append(
                TxnId(1),
                b1,
                WalPayload::InsertNode(make_node(1, "committed1", TxnId(1))),
            )
            .unwrap();
        w.append(TxnId(1), n1, WalPayload::Commit { commit_ts: 1 })
            .unwrap();

        let b2 = w.append(TxnId(2), Lsn(0), WalPayload::Begin).unwrap();
        let e1 = EdgeRecord {
            id: EdgeId(1),
            src: NodeId(1),
            dst: NodeId(1),
            rel_type: RelTypeId(1),
            weight: Some(2.5),
            properties: BTreeMap::new(),
            meta: EntityMeta::new(Utc::now(), TxnId(2)),
        };
        let r2 = w.append(TxnId(2), b2, WalPayload::InsertEdge(e1)).unwrap();
        w.append(TxnId(2), r2, WalPayload::Commit { commit_ts: 2 })
            .unwrap();

        // Explicit abort record (must be skipped).
        let ba = w.append(TxnId(3), Lsn(0), WalPayload::Begin).unwrap();
        let na = w
            .append(
                TxnId(3),
                ba,
                WalPayload::InsertNode(make_node(3, "aborted", TxnId(3))),
            )
            .unwrap();
        w.append(TxnId(3), na, WalPayload::Abort).unwrap();

        // Uncommitted txn without Commit record (must be discarded).
        let bu = w.append(TxnId(4), Lsn(0), WalPayload::Begin).unwrap();
        w.append(
            TxnId(4),
            bu,
            WalPayload::InsertNode(make_node(4, "uncommitted", TxnId(4))),
        )
        .unwrap();
        w.sync_all().unwrap();
        valid_end_len = w.current_offset();
    }

    let seg_path = dir.path().join(segment_file_name(0));
    let clean_bytes = std::fs::read(&seg_path).unwrap();
    assert_eq!(clean_bytes.len() as u64, valid_end_len);

    // Case 1: Truncated mid-header tail appended.
    {
        let mut f = OpenOptions::new().append(true).open(&seg_path).unwrap();
        f.write_all(&WAL_MAGIC).unwrap();
        f.write_all(&[1, 0, 2, 0]).unwrap();
    }
    let mut target = MockStore::default();
    let rep = recover_wal(dir.path(), Lsn(0), TxnId(1), max_payload, &mut target).unwrap();
    assert_eq!(rep.committed_txns, 2);
    assert_eq!(rep.aborted_txns, 1);
    assert_eq!(rep.discarded_uncommitted_txns, 1);
    assert_eq!(rep.truncated_bytes, 8);
    assert_eq!(target.nodes.lock().unwrap().len(), 1);
    assert_eq!(target.edges.lock().unwrap().len(), 1);
    assert_eq!(std::fs::metadata(&seg_path).unwrap().len(), valid_end_len);

    // Case 2: Corrupt forged oversized payload_len frame appended (no OOM!).
    {
        let mut bad = vec![0u8; WAL_FRAME_HEADER_SIZE];
        bad[0..4].copy_from_slice(&WAL_MAGIC);
        bad[4..6].copy_from_slice(&1u16.to_le_bytes()); // version 1
        bad[6..8].copy_from_slice(&2u16.to_le_bytes()); // InsertNode
        bad[8..16].copy_from_slice(&999u64.to_le_bytes());
        bad[32..36].copy_from_slice(&u32::MAX.to_le_bytes());
        let mut f = OpenOptions::new().append(true).open(&seg_path).unwrap();
        f.write_all(&bad).unwrap();
    }
    let mut target2 = MockStore::default();
    let rep2 = recover_wal(dir.path(), Lsn(0), TxnId(1), max_payload, &mut target2).unwrap();
    assert_eq!(rep2.committed_txns, 2);
    assert_eq!(rep2.truncated_bytes, WAL_FRAME_HEADER_SIZE as u64);

    // Case 3: Bit-flipped byte in a valid appended commit frame -> rejected by CRC32.
    let bad_frame = WalFrame {
        lsn: Lsn(500),
        txn_id: TxnId(5),
        prev_lsn: Lsn(0),
        payload: WalPayload::InsertNode(make_node(5, "corrupted", TxnId(5))),
    }
    .encode(max_payload)
    .unwrap();
    let mut flipped = bad_frame;
    flipped[WAL_FRAME_HEADER_SIZE + 2] ^= 0xFF;
    {
        let mut f = OpenOptions::new().append(true).open(&seg_path).unwrap();
        f.write_all(&flipped).unwrap();
    }
    let mut target3 = MockStore::default();
    let rep3 = recover_wal(dir.path(), Lsn(0), TxnId(1), max_payload, &mut target3).unwrap();
    assert!(!target3.nodes.lock().unwrap().contains_key(&NodeId(5)));
    assert_eq!(rep3.truncated_bytes, flipped.len() as u64);

    // Case 4: Incompatible WAL version MUST return FormatVersionMismatch, NOT truncate!
    let mut future_frame = vec![0u8; WAL_FRAME_HEADER_SIZE];
    future_frame[0..4].copy_from_slice(&WAL_MAGIC);
    future_frame[4..6].copy_from_slice(&99u16.to_le_bytes());
    {
        let mut f = OpenOptions::new().append(true).open(&seg_path).unwrap();
        f.write_all(&future_frame).unwrap();
    }
    let mut target4 = MockStore::default();
    assert_eq!(
        recover_wal(dir.path(), Lsn(0), TxnId(1), max_payload, &mut target4)
            .unwrap_err()
            .code(),
        ErrorCode::FormatVersionMismatch
    );
    // File was NOT truncated!
    assert_eq!(
        std::fs::metadata(&seg_path).unwrap().len(),
        valid_end_len + future_frame.len() as u64
    );

    // Case 5: CheckpointMeta CRC32 and version verification.
    let ckpt = CheckpointMeta {
        checkpoint_lsn: Lsn(10),
        wal_segment_id: 0,
        wal_offset: 128,
        last_committed_ts: 2,
        next_txn_id: TxnId(5),
    };
    let enc = ckpt.encode();
    assert_eq!(CheckpointMeta::decode(&enc).unwrap(), ckpt);
    let mut bad_ckpt = enc.clone();
    bad_ckpt[8] ^= 0x01;
    assert_eq!(
        CheckpointMeta::decode(&bad_ckpt).unwrap_err().code(),
        ErrorCode::Corruption
    );

    // Save corrupt checkpoint.meta and confirm recover_wal surfaces Corruption.
    let ckpt_path = dir.path().join("checkpoint.meta");
    let mut f = File::create(&ckpt_path).unwrap();
    f.write_all(&bad_ckpt).unwrap();
    let mut buf = Vec::new();
    File::open(&ckpt_path)
        .unwrap()
        .read_to_end(&mut buf)
        .unwrap();
    assert_eq!(
        recover_wal(dir.path(), Lsn(0), TxnId(1), max_payload, &mut target4)
            .unwrap_err()
            .code(),
        ErrorCode::Corruption
    );
}

#[test]
fn non_monotonic_lsn_interrupted_checkpoint_and_durability_modes() {
    let dir = TempDir::new().unwrap();
    let max_payload = 64 * 1024u32;
    let valid_end: u64;
    {
        let mut w = WalWriter::open(dir.path(), 1024 * 1024, max_payload, Lsn(0)).unwrap();
        let b1 = w.append(TxnId(1), Lsn(0), WalPayload::Begin).unwrap();
        let n1 = w
            .append(
                TxnId(1),
                b1,
                WalPayload::InsertNode(make_node(1, "pre-ckpt", TxnId(1))),
            )
            .unwrap();
        let c1 = w
            .append(TxnId(1), n1, WalPayload::Commit { commit_ts: 1 })
            .unwrap();
        // Simulated interrupted checkpoint: CheckpointBegin written with no CheckpointEnd.
        w.append(
            TxnId::NONE,
            Lsn(0),
            WalPayload::CheckpointBegin { target_lsn: c1 },
        )
        .unwrap();
        // Subsequent committed txn after interrupted checkpoint must survive recovery.
        let b2 = w.append(TxnId(2), Lsn(0), WalPayload::Begin).unwrap();
        let n2 = w
            .append(
                TxnId(2),
                b2,
                WalPayload::InsertNode(make_node(2, "post-ckpt", TxnId(2))),
            )
            .unwrap();
        w.append(TxnId(2), n2, WalPayload::Commit { commit_ts: 2 })
            .unwrap();
        w.enforce_durability(DurabilityPolicy::BatchSync, Duration::from_millis(0))
            .unwrap();
        w.enforce_durability(DurabilityPolicy::None, Duration::from_millis(0))
            .unwrap();
        valid_end = w.current_offset();
    }

    // Append a syntactically valid CRC32 frame whose LSN goes backwards -> truncated cleanly!
    let seg_path = dir.path().join(segment_file_name(0));
    let backwards = WalFrame {
        lsn: Lsn(1), // Non-monotonic (<= previous max_lsn)!
        txn_id: TxnId(9),
        prev_lsn: Lsn(0),
        payload: WalPayload::InsertNode(make_node(9, "rewound", TxnId(9))),
    }
    .encode(max_payload)
    .unwrap();
    {
        let mut f = OpenOptions::new().append(true).open(&seg_path).unwrap();
        f.write_all(&backwards).unwrap();
    }

    let mut target = MockStore::default();
    let rep = recover_wal(dir.path(), Lsn(0), TxnId(1), max_payload, &mut target).unwrap();
    assert_eq!(rep.committed_txns, 2);
    assert_eq!(rep.truncated_bytes, backwards.len() as u64);
    assert_eq!(std::fs::metadata(&seg_path).unwrap().len(), valid_end);
    assert!(target.nodes.lock().unwrap().contains_key(&NodeId(1)));
    assert!(target.nodes.lock().unwrap().contains_key(&NodeId(2)));
    assert!(!target.nodes.lock().unwrap().contains_key(&NodeId(9)));
}
