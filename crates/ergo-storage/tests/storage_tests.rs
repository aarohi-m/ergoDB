#![allow(missing_docs, clippy::unwrap_used, clippy::expect_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::process::Command;

use chrono::{NaiveDate, TimeZone, Utc};
use ergo_core::{
    DbConfig, DeleteMode, Direction, EdgeId, EdgePatch, ErrorCode, LabelId, NodeId, NodePatch,
    PropKeyId, RelTypeId, StorageMode, TxnId, Value,
};
use ergo_storage::manifest::Manifest;
use ergo_storage::{InMemoryStorage, PagedStorage, StorageBackend};
use proptest::prelude::*;
use tempfile::TempDir;

fn run_shared_backend_contract(db: &dyn StorageBackend) {
    assert!(!db.is_read_only());

    let person = db.get_or_create_label("Person").unwrap();
    let dev = db.get_or_create_label("Developer").unwrap();
    assert_eq!(db.get_or_create_label("Person").unwrap(), person);
    assert_eq!(db.label_name(person).as_deref(), Some("Person"));
    assert_eq!(db.label_id("Developer"), Some(dev));
    assert!(db.get_or_create_label("   ").is_err());

    let knows = db.get_or_create_rel_type("KNOWS").unwrap();
    let follows = db.get_or_create_rel_type("FOLLOWS").unwrap();
    let k_name = db.get_or_create_prop_key("name").unwrap();
    let k_age = db.get_or_create_prop_key("age").unwrap();
    let k_vec = db.get_or_create_prop_key("embedding").unwrap();
    let k_date = db.get_or_create_prop_key("joined").unwrap();
    let k_dt = db.get_or_create_prop_key("seen_at").unwrap();
    let k_dur = db.get_or_create_prop_key("tenure").unwrap();
    let k_bytes = db.get_or_create_prop_key("avatar").unwrap();
    let k_active = db.get_or_create_prop_key("active").unwrap();
    let k_score = db.get_or_create_prop_key("score").unwrap();

    // Reject sentinel zero IDs.
    assert_eq!(
        db.get_node(NodeId::NONE).unwrap_err().code(),
        ErrorCode::InvalidInput
    );
    assert_eq!(
        db.get_edge(EdgeId::NONE).unwrap_err().code(),
        ErrorCode::InvalidInput
    );
    assert_eq!(
        db.create_node(vec![LabelId::NONE], BTreeMap::new(), TxnId(1))
            .unwrap_err()
            .code(),
        ErrorCode::InvalidInput
    );

    // Create nodes with all native value types + duplicate labels normalized.
    let mut alice_props = BTreeMap::new();
    alice_props.insert(k_name, Value::string("Alice"));
    alice_props.insert(k_age, Value::Int(24));
    alice_props.insert(k_active, Value::Bool(true));
    alice_props.insert(k_score, Value::Float(-0.0));
    alice_props.insert(k_vec, Value::vector(vec![0.1f32, 0.2, 0.3]));
    alice_props.insert(
        k_date,
        Value::Date(NaiveDate::from_ymd_opt(2024, 2, 29).unwrap()),
    );
    alice_props.insert(
        k_dt,
        Value::DateTime(Utc.with_ymd_and_hms(2026, 1, 1, 12, 0, 0).unwrap()),
    );
    alice_props.insert(k_dur, Value::Duration(3_600_000_000_000));
    alice_props.insert(k_bytes, Value::bytes(vec![1u8, 2, 3, 254, 255]));
    let alice = db
        .create_node(vec![dev, person, dev], alice_props, TxnId(1))
        .unwrap();
    assert_eq!(alice.labels, vec![person, dev]);
    assert_eq!(alice.meta.version, 1);

    let mut bob_props = BTreeMap::new();
    bob_props.insert(k_name, Value::string("Bob"));
    bob_props.insert(k_age, Value::Int(30));
    let bob = db.create_node(vec![person], bob_props, TxnId(1)).unwrap();

    let carol = db
        .create_node(vec![person], BTreeMap::new(), TxnId(1))
        .unwrap();

    // Duplicate explicit ID rejected.
    assert_eq!(
        db.create_node_with_id(alice.id, vec![person], BTreeMap::new(), TxnId(1))
            .unwrap_err()
            .code(),
        ErrorCode::DuplicateId
    );

    // Reject non-finite vector property and non-finite edge weights.
    let mut bad_props = BTreeMap::new();
    bad_props.insert(k_vec, Value::vector(vec![1.0, f32::NAN]));
    assert_eq!(
        db.create_node(vec![person], bad_props, TxnId(1))
            .unwrap_err()
            .code(),
        ErrorCode::InvalidValue
    );
    assert_eq!(
        db.create_edge(
            alice.id,
            bob.id,
            knows,
            Some(f64::NAN),
            BTreeMap::new(),
            TxnId(1)
        )
        .unwrap_err()
        .code(),
        ErrorCode::InvalidInput
    );
    assert_eq!(
        db.create_edge(
            alice.id,
            bob.id,
            knows,
            Some(f64::INFINITY),
            BTreeMap::new(),
            TxnId(1)
        )
        .unwrap_err()
        .code(),
        ErrorCode::InvalidInput
    );

    // Referential integrity violations.
    assert_eq!(
        db.create_edge(NodeId(999), bob.id, knows, None, BTreeMap::new(), TxnId(1))
            .unwrap_err()
            .code(),
        ErrorCode::ReferentialIntegrity
    );
    assert_eq!(
        db.create_edge(
            alice.id,
            NodeId(999),
            knows,
            None,
            BTreeMap::new(),
            TxnId(1)
        )
        .unwrap_err()
        .code(),
        ErrorCode::ReferentialIntegrity
    );

    // Self-loop + parallel edges + negative weight stored verbatim.
    let e_self = db
        .create_edge(
            alice.id,
            alice.id,
            follows,
            Some(1.0),
            BTreeMap::new(),
            TxnId(1),
        )
        .unwrap();
    let e_par1 = db
        .create_edge(
            alice.id,
            bob.id,
            knows,
            Some(2.5),
            BTreeMap::new(),
            TxnId(1),
        )
        .unwrap();
    let e_par2 = db
        .create_edge(
            alice.id,
            bob.id,
            knows,
            Some(-3.0),
            BTreeMap::new(),
            TxnId(1),
        )
        .unwrap();
    let e_back = db
        .create_edge(bob.id, alice.id, follows, None, BTreeMap::new(), TxnId(1))
        .unwrap();

    // Direction::Both emits self-loop exactly once!
    let out_a: Vec<EdgeId> = db
        .incident_edges(alice.id, Direction::Outgoing, None)
        .unwrap()
        .into_iter()
        .map(|e| e.id)
        .collect();
    assert_eq!(out_a, vec![e_self.id, e_par1.id, e_par2.id]);

    let in_a: Vec<EdgeId> = db
        .incident_edges(alice.id, Direction::Incoming, None)
        .unwrap()
        .into_iter()
        .map(|e| e.id)
        .collect();
    assert_eq!(in_a, vec![e_self.id, e_back.id]);

    let both_a: Vec<EdgeId> = db
        .incident_edges(alice.id, Direction::Both, None)
        .unwrap()
        .into_iter()
        .map(|e| e.id)
        .collect();
    assert_eq!(both_a, vec![e_self.id, e_par1.id, e_par2.id, e_back.id]);

    let only_knows: Vec<EdgeId> = db
        .incident_edges(alice.id, Direction::Outgoing, Some(knows))
        .unwrap()
        .into_iter()
        .map(|e| e.id)
        .collect();
    assert_eq!(only_knows, vec![e_par1.id, e_par2.id]);

    // Update node & edge bump versions.
    let updated_alice = db
        .update_node(
            alice.id,
            NodePatch {
                remove_labels: vec![dev],
                set_properties: BTreeMap::from([(k_age, Value::Int(25))]),
                remove_properties: vec![k_bytes],
                ..NodePatch::default()
            },
        )
        .unwrap();
    assert_eq!(updated_alice.meta.version, 2);
    assert_eq!(updated_alice.labels, vec![person]);
    assert_eq!(updated_alice.properties.get(&k_age), Some(&Value::Int(25)));
    assert!(!updated_alice.properties.contains_key(&k_bytes));

    let updated_edge = db
        .update_edge(
            e_par1.id,
            EdgePatch {
                weight: Some(Some(9.5)),
                set_properties: BTreeMap::from([(k_name, Value::string("close"))]),
                remove_properties: vec![],
            },
        )
        .unwrap();
    assert_eq!(updated_edge.weight, Some(9.5));
    assert_eq!(updated_edge.meta.version, 2);

    // Restrict delete rejects Alice while incident edges exist; allows Carol (isolated).
    assert_eq!(
        db.delete_node(alice.id, DeleteMode::Restrict)
            .unwrap_err()
            .code(),
        ErrorCode::NodeHasEdges
    );
    assert!(
        db.delete_node(carol.id, DeleteMode::Restrict)
            .unwrap()
            .is_empty()
    );
    assert!(db.get_node(carol.id).unwrap().is_none());

    // Delete self-loop directly and verify both chains remain intact.
    db.delete_edge(e_self.id).unwrap();
    assert_eq!(db.edge_count().unwrap(), 3);
    assert!(db.verify_integrity().unwrap().ok);

    // Re-add a self-loop and detach-delete Alice.
    let e_self2 = db
        .create_edge(
            alice.id,
            alice.id,
            follows,
            Some(4.0),
            BTreeMap::new(),
            TxnId(1),
        )
        .unwrap();
    let detached = db.delete_node(alice.id, DeleteMode::Detach).unwrap();
    assert_eq!(detached.len(), 4);
    assert!(detached.contains(&e_self2.id));
    assert!(detached.contains(&e_par1.id));
    assert!(detached.contains(&e_par2.id));
    assert!(detached.contains(&e_back.id));
    assert_eq!(db.node_count().unwrap(), 1);
    assert_eq!(db.edge_count().unwrap(), 0);
    assert!(
        db.incident_edges(bob.id, Direction::Both, None)
            .unwrap()
            .is_empty()
    );

    // Cannot create edge referencing deleted Alice.
    assert_eq!(
        db.create_edge(alice.id, bob.id, knows, None, BTreeMap::new(), TxnId(1))
            .unwrap_err()
            .code(),
        ErrorCode::ReferentialIntegrity
    );
    assert!(db.verify_integrity().unwrap().ok);
}

#[test]
fn in_memory_backend_contract() {
    let db = InMemoryStorage::new();
    run_shared_backend_contract(&db);
    assert_eq!(db.stats().unwrap().mode, StorageMode::InMemory);
}

#[test]
fn paged_backend_contract_with_small_buffer_pool() {
    let dir = TempDir::new().unwrap();
    let cfg = DbConfig {
        page_size: 4096,
        buffer_pool_pages: 16,
        ..DbConfig::default()
    };
    let db = PagedStorage::open(dir.path(), &cfg).unwrap();
    run_shared_backend_contract(&db);
    db.sync().unwrap();
    let stats = db.stats().unwrap();
    assert_eq!(stats.mode, StorageMode::Persistent);
    assert_eq!(stats.page_size, 4096);
    assert!(stats.disk_bytes > 0);
    drop(db);

    // Reopen and confirm persisted state matches.
    let reopened = PagedStorage::open(dir.path(), &cfg).unwrap();
    assert_eq!(reopened.node_count().unwrap(), 1);
    assert_eq!(reopened.edge_count().unwrap(), 0);
    let report = reopened.verify_integrity().unwrap();
    assert!(report.ok, "integrity issues: {:?}", report.issues);
}

#[test]
fn overflow_chaining_deduplication_and_compaction() {
    let dir = TempDir::new().unwrap();
    let cfg = DbConfig {
        page_size: 4096,
        buffer_pool_pages: 16, // Forces heavy Clock eviction across multi-page blobs.
        blob_dedup_threshold_bytes: 256,
        ..DbConfig::default()
    };
    let db = PagedStorage::open(dir.path(), &cfg).unwrap();
    let doc = db.get_or_create_label("Document").unwrap();
    let k_emb = db.get_or_create_prop_key("embedding").unwrap();
    let k_body = db.get_or_create_prop_key("body").unwrap();

    // Multi-page 40 KiB string (~11 overflow pages at 4 KiB page size).
    let huge_text = "ergodb-overflow-".repeat(2560);
    let shared_vec: Vec<f32> = (0..1024).map(|i| i as f32 * 0.001).collect();

    let mut ids = Vec::new();
    for i in 0..5 {
        let mut props = BTreeMap::new();
        props.insert(k_emb, Value::vector(shared_vec.clone()));
        if i == 0 {
            props.insert(k_body, Value::string(huge_text.clone()));
        }
        ids.push(db.create_node(vec![doc], props, TxnId(1)).unwrap().id);
    }

    // Nodes 1..=4 share the exact same serialized property map -> deduplicated to 1 entry!
    let stats_mid = db.stats().unwrap();
    assert_eq!(
        stats_mid.dedup_blob_count, 2,
        "expected 1 dedup blob for node 0 + 1 shared for nodes 1..=4"
    );
    assert!(db.verify_integrity().unwrap().ok);

    // Delete nodes 0..=3; node 4 must still read its exact shared vector intact.
    for &id in &ids[..4] {
        db.delete_node(id, DeleteMode::Detach).unwrap();
    }
    let survivor = db.get_node(ids[4]).unwrap().unwrap();
    assert_eq!(
        survivor.properties.get(&k_emb),
        Some(&Value::vector(shared_vec.clone()))
    );
    assert!(db.verify_integrity().unwrap().ok);

    // Compact and verify disk size shrank while exact NodeId(5) and vector remain intact.
    let compact = db.compact().unwrap();
    assert!(
        compact.pages_reclaimed > 0,
        "expected compaction to reclaim overflow pages"
    );
    assert!(compact.bytes_after < compact.bytes_before);
    drop(db);

    let reopened = PagedStorage::open(dir.path(), &cfg).unwrap();
    let survivor2 = reopened.get_node(ids[4]).unwrap().unwrap();
    assert_eq!(
        survivor2.properties.get(&k_emb),
        Some(&Value::vector(shared_vec))
    );
    let report = reopened.verify_integrity().unwrap();
    assert!(
        report.ok,
        "integrity issues after compaction: {:?}",
        report.issues
    );
}

#[test]
fn corruption_version_mismatch_and_config_guards() {
    let dir = TempDir::new().unwrap();
    let cfg = DbConfig {
        page_size: 4096,
        buffer_pool_pages: 16,
        ..DbConfig::default()
    };
    {
        let db = PagedStorage::open(dir.path(), &cfg).unwrap();
        let lbl = db.get_or_create_label("Item").unwrap();
        let key = db.get_or_create_prop_key("name").unwrap();
        db.create_node(
            vec![lbl],
            BTreeMap::from([(key, Value::string("widget"))]),
            TxnId(1),
        )
        .unwrap();
        db.sync().unwrap();
    }

    // Wrong page_size rejected.
    let wrong_ps = DbConfig {
        page_size: 8192,
        ..cfg.clone()
    };
    assert_eq!(
        PagedStorage::open(dir.path(), &wrong_ps)
            .err()
            .unwrap()
            .code(),
        ErrorCode::InvalidConfig
    );

    // Flip a byte in nodes.dat payload -> CRC32 caught by integrity check and read.
    let nodes_path = dir.path().join("nodes.dat");
    let orig_nodes = std::fs::read(&nodes_path).unwrap();
    {
        let mut f = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&nodes_path)
            .unwrap();
        f.seek(SeekFrom::Start(64)).unwrap();
        let mut b = [0u8; 1];
        f.read_exact(&mut b).unwrap();
        b[0] ^= 0x55;
        f.seek(SeekFrom::Start(64)).unwrap();
        f.write_all(&b).unwrap();
        f.sync_all().unwrap();
    }
    {
        let db = PagedStorage::open(dir.path(), &cfg).unwrap();
        assert_eq!(
            db.get_node(NodeId(1)).unwrap_err().code(),
            ErrorCode::Corruption
        );
        let report = db.verify_integrity().unwrap();
        assert!(!report.ok);
    }
    // Restore nodes.dat, corrupt length to non-multiple of page_size.
    std::fs::write(&nodes_path, &orig_nodes).unwrap();
    {
        let f = OpenOptions::new().write(true).open(&nodes_path).unwrap();
        f.set_len(orig_nodes.len() as u64 - 13).unwrap();
    }
    assert_eq!(
        PagedStorage::open(dir.path(), &cfg).err().unwrap().code(),
        ErrorCode::Corruption
    );
    std::fs::write(&nodes_path, &orig_nodes).unwrap();

    // Corrupt manifest CRC32.
    let manifest_path = dir.path().join("manifest");
    let orig_manifest = std::fs::read(&manifest_path).unwrap();
    let mut bad_manifest = orig_manifest.clone();
    bad_manifest[10] ^= 0xFF;
    std::fs::write(&manifest_path, &bad_manifest).unwrap();
    assert_eq!(
        PagedStorage::open(dir.path(), &cfg).err().unwrap().code(),
        ErrorCode::Corruption
    );

    // Incompatible manifest format_version with VALID CRC32 -> FormatVersionMismatch.
    let mut v2 = Manifest::decode(&orig_manifest).unwrap();
    v2.format_version = 99;
    std::fs::write(&manifest_path, v2.encode()).unwrap();
    assert_eq!(
        PagedStorage::open(dir.path(), &cfg).err().unwrap().code(),
        ErrorCode::FormatVersionMismatch
    );
    std::fs::write(&manifest_path, &orig_manifest).unwrap();

    // Corrupt catalog.dat CRC32.
    let cat_path = dir.path().join("indexes").join("catalog.dat");
    let orig_cat = std::fs::read(&cat_path).unwrap();
    let mut bad_cat = orig_cat.clone();
    bad_cat[12] ^= 0x01;
    std::fs::write(&cat_path, &bad_cat).unwrap();
    assert_eq!(
        PagedStorage::open(dir.path(), &cfg).err().unwrap().code(),
        ErrorCode::Corruption
    );
    std::fs::write(&cat_path, &orig_cat).unwrap();
}

#[test]
fn file_locking_and_read_only_mode() {
    // Subprocess helper path for testing cross-process exclusive OS lock.
    if let Ok(target) = std::env::var("ERGO_LOCK_PROBE_DIR") {
        let cfg = DbConfig {
            page_size: 4096,
            buffer_pool_pages: 16,
            ..DbConfig::default()
        };
        match PagedStorage::open(&target, &cfg) {
            Err(e) if e.code() == ErrorCode::DatabaseLocked => std::process::exit(42),
            Ok(_) => std::process::exit(0),
            Err(_) => std::process::exit(99),
        }
    }

    let missing = TempDir::new().unwrap();
    let ro_missing = DbConfig {
        read_only: true,
        ..DbConfig::default()
    };
    assert_eq!(
        PagedStorage::open(missing.path().join("nope"), &ro_missing)
            .err()
            .unwrap()
            .code(),
        ErrorCode::InvalidInput
    );

    let dir = TempDir::new().unwrap();
    let cfg = DbConfig {
        page_size: 4096,
        buffer_pool_pages: 16,
        ..DbConfig::default()
    };
    {
        let db1 = PagedStorage::open(dir.path(), &cfg).unwrap();
        let lbl = db1.get_or_create_label("Node").unwrap();
        db1.create_node(vec![lbl], BTreeMap::new(), TxnId(1))
            .unwrap();
        db1.sync().unwrap();

        // Same-process dual open must fail with DatabaseLocked.
        assert_eq!(
            PagedStorage::open(dir.path(), &cfg).err().unwrap().code(),
            ErrorCode::DatabaseLocked
        );

        // Separate-process dual open must also fail with DatabaseLocked (exit code 42).
        let exe = std::env::current_exe().unwrap();
        let status = Command::new(exe)
            .arg("--exact")
            .arg("file_locking_and_read_only_mode")
            .env("ERGO_LOCK_PROBE_DIR", dir.path())
            .status()
            .unwrap();
        assert_eq!(
            status.code(),
            Some(42),
            "child process should see DatabaseLocked"
        );
    }

    // Reopen read-only after lock released.
    let ro_cfg = DbConfig {
        read_only: true,
        ..cfg
    };
    let ro = PagedStorage::open(dir.path(), &ro_cfg).unwrap();
    assert!(ro.is_read_only());
    assert_eq!(ro.node_count().unwrap(), 1);
    assert_eq!(
        ro.create_node(vec![], BTreeMap::new(), TxnId(1))
            .unwrap_err()
            .code(),
        ErrorCode::ReadOnly
    );
    assert_eq!(
        ro.delete_node(NodeId(1), DeleteMode::Detach)
            .unwrap_err()
            .code(),
        ErrorCode::ReadOnly
    );
    assert_eq!(ro.compact().unwrap_err().code(), ErrorCode::ReadOnly);
    assert!(ro.verify_integrity().unwrap().ok);
}

#[derive(Debug, Clone)]
enum Op {
    AddNode(u8, i64),
    UpdateNode(usize, i64),
    DeleteNode(usize, bool), // bool = detach
    AddEdge(usize, usize, u8, Option<i32>),
    DeleteEdge(usize),
    Compact,
}

fn arb_op() -> impl Strategy<Value = Op> {
    prop_oneof![
        (0u8..3, -1000i64..1000).prop_map(|(l, v)| Op::AddNode(l, v)),
        (0usize..16, -1000i64..1000).prop_map(|(i, v)| Op::UpdateNode(i, v)),
        (0usize..16, any::<bool>()).prop_map(|(i, d)| Op::DeleteNode(i, d)),
        (0usize..16, 0usize..16, 0u8..2, prop::option::of(-50i32..50))
            .prop_map(|(s, d, t, w)| Op::AddEdge(s, d, t, w)),
        (0usize..24).prop_map(Op::DeleteEdge),
        Just(Op::Compact),
    ]
}

#[derive(Default)]
struct ReferenceGraph {
    nodes: BTreeMap<NodeId, (Vec<LabelId>, BTreeMap<PropKeyId, Value>)>,
    edges: BTreeMap<EdgeId, (NodeId, NodeId, RelTypeId, Option<f64>)>,
}

impl ReferenceGraph {
    fn incident(&self, id: NodeId, dir: Direction) -> BTreeSet<EdgeId> {
        let mut out = BTreeSet::new();
        for (&eid, &(src, dst, _, _)) in &self.edges {
            match dir {
                Direction::Outgoing if src == id => {
                    out.insert(eid);
                }
                Direction::Incoming if dst == id => {
                    out.insert(eid);
                }
                Direction::Both if src == id || dst == id => {
                    out.insert(eid);
                }
                _ => {}
            }
        }
        out
    }
}

fn assert_matches_ref(label: &str, db: &dyn StorageBackend, r: &ReferenceGraph) {
    assert_eq!(
        db.node_count().unwrap(),
        r.nodes.len() as u64,
        "{label} node_count"
    );
    assert_eq!(
        db.edge_count().unwrap(),
        r.edges.len() as u64,
        "{label} edge_count"
    );
    let nids = db.all_node_ids().unwrap();
    assert_eq!(
        nids,
        r.nodes.keys().copied().collect::<Vec<_>>(),
        "{label} node ids"
    );
    for (&nid, (labels, props)) in &r.nodes {
        let got = db.get_node(nid).unwrap().expect("node present");
        assert_eq!(&got.labels, labels, "{label} node {nid} labels");
        assert_eq!(&got.properties, props, "{label} node {nid} props");
        for dir in [Direction::Outgoing, Direction::Incoming, Direction::Both] {
            let got_adj: BTreeSet<EdgeId> = db
                .incident_edges(nid, dir, None)
                .unwrap()
                .into_iter()
                .map(|e| e.id)
                .collect();
            assert_eq!(
                got_adj,
                r.incident(nid, dir),
                "{label} node {nid} adj {dir:?}"
            );
        }
    }
    let eids = db.all_edge_ids().unwrap();
    assert_eq!(
        eids,
        r.edges.keys().copied().collect::<Vec<_>>(),
        "{label} edge ids"
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(30))]
    #[test]
    fn reference_model_equivalence_in_memory_and_paged(ops in prop::collection::vec(arb_op(), 1..40)) {
        let dir = TempDir::new().unwrap();
        let cfg = DbConfig {
            page_size: 4096,
            buffer_pool_pages: 16,
            ..DbConfig::default()
        };
        let mem = InMemoryStorage::new();
        let disk = PagedStorage::open(dir.path(), &cfg).unwrap();

        let labels = [
            mem.get_or_create_label("A").unwrap(),
            mem.get_or_create_label("B").unwrap(),
            mem.get_or_create_label("C").unwrap(),
        ];
        assert_eq!(labels[0], disk.get_or_create_label("A").unwrap());
        assert_eq!(labels[1], disk.get_or_create_label("B").unwrap());
        assert_eq!(labels[2], disk.get_or_create_label("C").unwrap());

        let rels = [
            mem.get_or_create_rel_type("R1").unwrap(),
            mem.get_or_create_rel_type("R2").unwrap(),
        ];
        assert_eq!(rels[0], disk.get_or_create_rel_type("R1").unwrap());
        assert_eq!(rels[1], disk.get_or_create_rel_type("R2").unwrap());

        let k_val = mem.get_or_create_prop_key("val").unwrap();
        assert_eq!(k_val, disk.get_or_create_prop_key("val").unwrap());

        let mut model = ReferenceGraph::default();
        for op in ops {
            match op {
                Op::AddNode(l_idx, v) => {
                    let lbl = labels[l_idx as usize];
                    let props = BTreeMap::from([(k_val, Value::Int(v))]);
                    let mn = mem.create_node(vec![lbl], props.clone(), TxnId(1)).unwrap();
                    let dn = disk.create_node(vec![lbl], props.clone(), TxnId(1)).unwrap();
                    prop_assert_eq!(mn.id, dn.id);
                    model.nodes.insert(mn.id, (vec![lbl], props));
                }
                Op::UpdateNode(idx, v) => {
                    if !model.nodes.is_empty() {
                        let nid = *model.nodes.keys().nth(idx % model.nodes.len()).unwrap();
                        let patch = NodePatch {
                            set_properties: BTreeMap::from([(k_val, Value::Int(v))]),
                            ..NodePatch::default()
                        };
                        mem.update_node(nid, patch.clone()).unwrap();
                        disk.update_node(nid, patch).unwrap();
                        model.nodes.get_mut(&nid).unwrap().1.insert(k_val, Value::Int(v));
                    }
                }
                Op::DeleteNode(idx, detach) => {
                    if !model.nodes.is_empty() {
                        let nid = *model.nodes.keys().nth(idx % model.nodes.len()).unwrap();
                        let mode = if detach { DeleteMode::Detach } else { DeleteMode::Restrict };
                        let has_edges = !model.incident(nid, Direction::Both).is_empty();
                        let mr = mem.delete_node(nid, mode);
                        let dr = disk.delete_node(nid, mode);
                        if has_edges && !detach {
                            prop_assert_eq!(mr.unwrap_err().code(), ErrorCode::NodeHasEdges);
                            prop_assert_eq!(dr.unwrap_err().code(), ErrorCode::NodeHasEdges);
                        } else {
                            let md: BTreeSet<_> = mr.unwrap().into_iter().collect();
                            let dd: BTreeSet<_> = dr.unwrap().into_iter().collect();
                            prop_assert_eq!(&md, &dd);
                            for eid in md {
                                model.edges.remove(&eid);
                            }
                            model.nodes.remove(&nid);
                        }
                    }
                }
                Op::AddEdge(si, di, ti, w) => {
                    if !model.nodes.is_empty() {
                        let src = *model.nodes.keys().nth(si % model.nodes.len()).unwrap();
                        let dst = *model.nodes.keys().nth(di % model.nodes.len()).unwrap();
                        let rt = rels[ti as usize];
                        let wf = w.map(f64::from);
                        let me = mem.create_edge(src, dst, rt, wf, BTreeMap::new(), TxnId(1)).unwrap();
                        let de = disk.create_edge(src, dst, rt, wf, BTreeMap::new(), TxnId(1)).unwrap();
                        prop_assert_eq!(me.id, de.id);
                        model.edges.insert(me.id, (src, dst, rt, wf));
                    }
                }
                Op::DeleteEdge(idx) => {
                    if !model.edges.is_empty() {
                        let eid = *model.edges.keys().nth(idx % model.edges.len()).unwrap();
                        mem.delete_edge(eid).unwrap();
                        disk.delete_edge(eid).unwrap();
                        model.edges.remove(&eid);
                    }
                }
                Op::Compact => {
                    disk.compact().unwrap();
                }
            }
        }

        assert_matches_ref("mem", &mem, &model);
        assert_matches_ref("disk", &disk, &model);
        let report = disk.verify_integrity().unwrap();
        prop_assert!(report.ok, "integrity issues: {:?}", report.issues);
        disk.sync().unwrap();
        drop(disk);

        // Reopen and verify exact match after persistence.
        let reopened = PagedStorage::open(dir.path(), &cfg).unwrap();
        assert_matches_ref("reopened", &reopened, &model);
        prop_assert!(reopened.verify_integrity().unwrap().ok);
    }
}
