#![allow(missing_docs, clippy::unwrap_used, clippy::expect_used)]

//! End-to-end crash-recovery integration test combining real `PagedStorage` files
//! (`LOCK`, `manifest`, `nodes.dat`, `edges.dat`, `properties.dat`, `catalog.dat`)
//! with real `TxnManager` WAL + **actual OS process termination** (`Child::kill()`).

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use ergo_core::{
    DbConfig, DeleteMode, Direction, DurabilityPolicy, EdgeId, EdgeRecord, LabelId, Lsn, NodeId,
    NodePatch, NodeRecord, PropKeyId, RelTypeId, Result, TxnId, Value,
};
use ergo_storage::{PagedStorage, StorageBackend};
use ergo_transaction::{
    CatalogEntryKind, CatalogWalEntry, IndexWalOp, RecoveryTarget, TxnApplier, TxnConfig,
    TxnManager, TxnMode, TxnWriteSet, WAL_MAGIC, recover_wal, wal::segment_file_name,
};
use tempfile::TempDir;

struct PagedApplier<'a>(&'a PagedStorage);

impl TxnApplier for PagedApplier<'_> {
    fn apply_batch(&self, _txn_id: TxnId, commit_lsn: Lsn, ws: &TxnWriteSet) -> Result<()> {
        self.0.set_current_lsn(commit_lsn);
        for c in &ws.catalog_entries {
            match c.kind {
                CatalogEntryKind::Label => {
                    self.0.get_or_create_label(&c.name)?;
                }
                CatalogEntryKind::RelType => {
                    self.0.get_or_create_rel_type(&c.name)?;
                }
                CatalogEntryKind::PropKey => {
                    self.0.get_or_create_prop_key(&c.name)?;
                }
            }
        }
        for node in ws.nodes_created.values() {
            self.0.create_node_with_id(
                node.id,
                node.labels.clone(),
                node.properties.clone(),
                node.meta.created_txn,
            )?;
        }
        for (_, post) in ws.nodes_updated.values() {
            apply_node_post_image(self.0, post)?;
        }
        for edge in ws.edges_created.values() {
            self.0.create_edge_with_id(
                edge.id,
                edge.src,
                edge.dst,
                edge.rel_type,
                edge.weight,
                edge.properties.clone(),
                edge.meta.created_txn,
            )?;
        }
        for &id in ws.edges_deleted.keys() {
            if self.0.edge_exists(id)? {
                self.0.delete_edge(id)?;
            }
        }
        for (&id, &(_, mode)) in &ws.nodes_deleted {
            if self.0.node_exists(id)? {
                self.0.delete_node(id, mode)?;
            }
        }
        Ok(())
    }
}

struct PagedRecoveryTarget<'a>(&'a PagedStorage);

impl RecoveryTarget for PagedRecoveryTarget<'_> {
    fn apply_catalog_entry(&mut self, entry: &CatalogWalEntry, lsn: Lsn) -> Result<()> {
        self.0.set_current_lsn(lsn);
        match entry.kind {
            CatalogEntryKind::Label => {
                self.0.get_or_create_label(&entry.name)?;
            }
            CatalogEntryKind::RelType => {
                self.0.get_or_create_rel_type(&entry.name)?;
            }
            CatalogEntryKind::PropKey => {
                self.0.get_or_create_prop_key(&entry.name)?;
            }
        }
        Ok(())
    }

    fn apply_insert_node(&mut self, record: &NodeRecord, lsn: Lsn) -> Result<()> {
        self.0.set_current_lsn(lsn);
        if self.0.node_exists(record.id)? {
            apply_node_post_image(self.0, record)?;
        } else {
            self.0.create_node_with_id(
                record.id,
                record.labels.clone(),
                record.properties.clone(),
                record.meta.created_txn,
            )?;
        }
        Ok(())
    }

    fn apply_update_node(&mut self, record: &NodeRecord, lsn: Lsn) -> Result<()> {
        self.0.set_current_lsn(lsn);
        if self.0.node_exists(record.id)? {
            apply_node_post_image(self.0, record)?;
        } else {
            self.0.create_node_with_id(
                record.id,
                record.labels.clone(),
                record.properties.clone(),
                record.meta.created_txn,
            )?;
        }
        Ok(())
    }

    fn apply_delete_node(&mut self, id: NodeId, mode: DeleteMode, lsn: Lsn) -> Result<()> {
        self.0.set_current_lsn(lsn);
        if self.0.node_exists(id)? {
            self.0.delete_node(id, mode)?;
        }
        Ok(())
    }

    fn apply_insert_edge(&mut self, record: &EdgeRecord, lsn: Lsn) -> Result<()> {
        self.0.set_current_lsn(lsn);
        if !self.0.edge_exists(record.id)? {
            self.0.create_edge_with_id(
                record.id,
                record.src,
                record.dst,
                record.rel_type,
                record.weight,
                record.properties.clone(),
                record.meta.created_txn,
            )?;
        }
        Ok(())
    }

    fn apply_update_edge(&mut self, record: &EdgeRecord, lsn: Lsn) -> Result<()> {
        self.0.set_current_lsn(lsn);
        if let Some(existing) = self.0.get_edge(record.id)? {
            let remove_props: Vec<PropKeyId> = existing
                .properties
                .keys()
                .filter(|k| !record.properties.contains_key(k))
                .copied()
                .collect();
            self.0.update_edge(
                record.id,
                ergo_core::EdgePatch {
                    weight: Some(record.weight),
                    set_properties: record.properties.clone(),
                    remove_properties: remove_props,
                },
            )?;
        }
        Ok(())
    }

    fn apply_delete_edge(&mut self, id: EdgeId, lsn: Lsn) -> Result<()> {
        self.0.set_current_lsn(lsn);
        if self.0.edge_exists(id)? {
            self.0.delete_edge(id)?;
        }
        Ok(())
    }

    fn apply_index_op(&mut self, _op: &IndexWalOp, _lsn: Lsn) -> Result<()> {
        Ok(())
    }

    fn sync_after_recovery(&mut self, checkpoint_lsn: Lsn, next_txn_id: TxnId) -> Result<()> {
        self.0.persist_checkpoint(checkpoint_lsn, next_txn_id)
    }
}

fn apply_node_post_image(storage: &PagedStorage, post: &NodeRecord) -> Result<()> {
    let Some(existing) = storage.get_node(post.id)? else {
        return Ok(());
    };
    let remove_labels: Vec<LabelId> = existing
        .labels
        .iter()
        .filter(|l| !post.labels.contains(l))
        .copied()
        .collect();
    let add_labels: Vec<LabelId> = post
        .labels
        .iter()
        .filter(|l| !existing.labels.contains(l))
        .copied()
        .collect();
    let remove_properties: Vec<PropKeyId> = existing
        .properties
        .keys()
        .filter(|k| !post.properties.contains_key(k))
        .copied()
        .collect();
    storage.update_node(
        post.id,
        NodePatch {
            add_labels,
            remove_labels,
            set_properties: post.properties.clone(),
            remove_properties,
        },
    )?;
    Ok(())
}

fn db_config() -> DbConfig {
    DbConfig {
        page_size: 4096,
        buffer_pool_pages: 64, // Large enough so dirty pages stay unflushed until crash!
        durability: DurabilityPolicy::Sync,
        ..DbConfig::default()
    }
}

#[test]
fn real_subprocess_kill_and_wal_recovery() {
    // Child worker branch: commit 25 durable txns, leave dirty pages unflushed, append a torn
    // WAL tail frame, print READY, and wait to be killed via Child::kill().
    if let Ok(target_dir) = std::env::var("ERGO_CRASH_CHILD_DIR") {
        let cfg = db_config();
        let storage = PagedStorage::open(&target_dir, &cfg).unwrap();
        let wal_dir = std::path::PathBuf::from(&target_dir).join("wal");
        let mgr = TxnManager::open_persistent(
            &wal_dir,
            TxnConfig::from_db_config(&cfg),
            Lsn(0),
            Lsn(0),
            0,
            TxnId(1),
        )
        .unwrap();
        let applier = PagedApplier(&storage);

        // Txn 1: catalog entries + nodes 1..=20 (with large vector property on node 1).
        let mut t1 = mgr.begin(TxnMode::ReadWrite, None);
        t1.write_set.record_catalog(CatalogWalEntry {
            kind: CatalogEntryKind::Label,
            id: 1,
            name: "Person".into(),
        });
        t1.write_set.record_catalog(CatalogWalEntry {
            kind: CatalogEntryKind::RelType,
            id: 1,
            name: "KNOWS".into(),
        });
        t1.write_set.record_catalog(CatalogWalEntry {
            kind: CatalogEntryKind::PropKey,
            id: 1,
            name: "name".into(),
        });
        t1.write_set.record_catalog(CatalogWalEntry {
            kind: CatalogEntryKind::PropKey,
            id: 2,
            name: "vec".into(),
        });
        for i in 1..=20u64 {
            let mut props = BTreeMap::from([(PropKeyId(1), Value::string(format!("user-{i}")))]);
            if i == 1 {
                props.insert(PropKeyId(2), Value::vector(vec![0.25f32; 512]));
            }
            t1.write_set.record_insert_node(NodeRecord {
                id: NodeId(i),
                labels: vec![LabelId(1)],
                properties: props,
                meta: ergo_core::EntityMeta::new(chrono::Utc::now(), t1.txn_id),
            });
        }
        mgr.commit(&mut t1, &applier).unwrap();

        // Txn 2..=11: add chain edges + self-loop on node 1 + parallel edge 1->2.
        for i in 1..=10u64 {
            let mut tx = mgr.begin(TxnMode::ReadWrite, None);
            tx.write_set.record_insert_edge(EdgeRecord {
                id: EdgeId(i),
                src: NodeId(i),
                dst: NodeId(i + 1),
                rel_type: RelTypeId(1),
                weight: Some(i as f64 * 0.5),
                properties: BTreeMap::new(),
                meta: ergo_core::EntityMeta::new(chrono::Utc::now(), tx.txn_id),
            });
            mgr.commit(&mut tx, &applier).unwrap();
        }
        let mut t_special = mgr.begin(TxnMode::ReadWrite, None);
        t_special.write_set.record_insert_edge(EdgeRecord {
            id: EdgeId(11),
            src: NodeId(1),
            dst: NodeId(1), // Self-loop
            rel_type: RelTypeId(1),
            weight: Some(1.0),
            properties: BTreeMap::new(),
            meta: ergo_core::EntityMeta::new(chrono::Utc::now(), t_special.txn_id),
        });
        t_special.write_set.record_insert_edge(EdgeRecord {
            id: EdgeId(12),
            src: NodeId(1),
            dst: NodeId(2), // Parallel edge
            rel_type: RelTypeId(1),
            weight: Some(2.0),
            properties: BTreeMap::new(),
            meta: ergo_core::EntityMeta::new(chrono::Utc::now(), t_special.txn_id),
        });
        mgr.commit(&mut t_special, &applier).unwrap();

        // Txn: update node 1 name -> "user-1-updated", delete node 20.
        let mut t_mut = mgr.begin(TxnMode::ReadWrite, None);
        let mut updated = storage.get_node(NodeId(1)).unwrap().unwrap();
        updated
            .properties
            .insert(PropKeyId(1), Value::string("user-1-updated"));
        t_mut.write_set.record_update_node(None, updated);
        t_mut
            .write_set
            .record_delete_node(NodeId(20), None, DeleteMode::Restrict);
        mgr.commit(&mut t_mut, &applier).unwrap();

        // Deliberately do NOT flush storage pages or update manifest!
        // Also simulate a torn half-written WAL frame tail directly on the active segment.
        let seg_path = wal_dir.join(segment_file_name(0));
        let mut f = OpenOptions::new().append(true).open(&seg_path).unwrap();
        f.write_all(&WAL_MAGIC).unwrap();
        f.write_all(&[1, 0, 2, 0, 99, 0]).unwrap();
        f.sync_all().unwrap();

        // Signal parent to kill us immediately (`Drop` will NOT execute!).
        println!("READY");
        std::io::stdout().flush().unwrap();
        thread::sleep(Duration::from_secs(60));
        return;
    }

    // Parent verifier branch: spawn child, wait for READY, kill brutally, recover & assert.
    let dir = TempDir::new().unwrap();
    let cfg = db_config();
    let exe = std::env::current_exe().unwrap();
    let mut child = Command::new(exe)
        .arg("--exact")
        .arg("real_subprocess_kill_and_wal_recovery")
        .arg("--nocapture")
        .env("ERGO_CRASH_CHILD_DIR", dir.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut ready = false;
    let mut line = String::new();
    while reader.read_line(&mut line).unwrap() > 0 {
        if line.trim() == "READY" {
            ready = true;
            break;
        }
        line.clear();
    }
    if !ready {
        let output = child.wait_with_output().unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            ready,
            "child failed to reach READY state (status={:?}, stderr={stderr})",
            output.status
        );
        return;
    }

    // Hard OS kill (TerminateProcess on Windows / SIGKILL on Unix).
    child.kill().unwrap();
    let _ = child.wait().unwrap();

    // Reopen storage and run real WAL crash recovery.
    let storage = PagedStorage::open(dir.path(), &cfg).unwrap();
    // Dirty pages were never flushed before kill -> base manifest still shows 0 nodes!
    assert_eq!(storage.manifest_snapshot().live_node_count, 0);

    let wal_dir = dir.path().join("wal");
    let manifest = storage.manifest_snapshot();
    let mut target = PagedRecoveryTarget(&storage);
    let report = recover_wal(
        &wal_dir,
        manifest.checkpoint_lsn,
        manifest.next_txn_id,
        cfg.max_frame_payload_bytes,
        &mut target,
    )
    .unwrap();

    assert_eq!(report.committed_txns, 13);
    assert_eq!(report.truncated_bytes, 10, "torn tail should be truncated");
    assert!(report.records_replayed >= 36);

    // Every single committed entity, update, vector blob, self-loop, parallel edge, and delete survived!
    assert_eq!(storage.node_count().unwrap(), 19);
    assert_eq!(storage.edge_count().unwrap(), 12);
    assert!(storage.get_node(NodeId(20)).unwrap().is_none());
    let n1 = storage.get_node(NodeId(1)).unwrap().unwrap();
    assert_eq!(
        n1.properties.get(&PropKeyId(1)),
        Some(&Value::string("user-1-updated"))
    );
    assert_eq!(
        n1.properties.get(&PropKeyId(2)),
        Some(&Value::vector(vec![0.25f32; 512]))
    );
    assert_eq!(
        storage
            .incident_edges(NodeId(1), Direction::Both, None)
            .unwrap()
            .len(),
        3, // edge 1 (1->2), edge 11 (1->1 self-loop counted once), edge 12 (1->2 parallel)
    );
    assert!(storage.verify_integrity().unwrap().ok);

    // Open TxnManager post-recovery, commit a new txn + checkpoint, close, and reopen cleanly!
    let mgr = TxnManager::open_persistent(
        &wal_dir,
        TxnConfig::from_db_config(&cfg),
        report.recovered_lsn,
        report.base_checkpoint_lsn,
        report.recovered_commit_ts,
        report.recovered_next_txn_id,
    )
    .unwrap();
    let mut post_tx = mgr.begin(TxnMode::ReadWrite, None);
    post_tx.write_set.record_insert_node(NodeRecord {
        id: NodeId(21),
        labels: vec![LabelId(1)],
        properties: BTreeMap::from([(PropKeyId(1), Value::string("post-recovery"))]),
        meta: ergo_core::EntityMeta::new(chrono::Utc::now(), post_tx.txn_id),
    });
    mgr.commit(&mut post_tx, &PagedApplier(&storage)).unwrap();
    mgr.checkpoint(|lsn, next_txn| storage.persist_checkpoint(lsn, next_txn))
        .unwrap();
    drop(mgr);
    drop(storage);

    // Reopen cleanly after checkpoint and verify zero corruption and all 20 live nodes.
    let reopened = PagedStorage::open(dir.path(), &cfg).unwrap();
    assert_eq!(reopened.node_count().unwrap(), 20);
    assert_eq!(reopened.edge_count().unwrap(), 12);
    assert!(reopened.verify_integrity().unwrap().ok);
}
