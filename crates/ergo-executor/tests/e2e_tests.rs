//! e2e tests.
#![allow(missing_docs, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;

use ergo_core::{ErgoError, IndexDef, IndexKind, NodeId, Result, TxnId, Value};
use ergo_executor::{CancelToken, ExecOptions, execute};
use ergo_index::IndexSet;
use ergo_parser::parse;
use ergo_planner::{Prepared, prepare};
use ergo_storage::{InMemoryStorage, StorageBackend};

struct Db {
    s: InMemoryStorage,
    defs: Vec<IndexDef>,
    idx: IndexSet,
}

impl Db {
    fn new(defs_spec: &[(&str, &str, &[&str], bool)]) -> Result<Self> {
        let s = InMemoryStorage::new();
        let mut defs = Vec::new();
        for (i, (name, label, props, unique)) in defs_spec.iter().enumerate() {
            let label_id = s.get_or_create_label(label)?;
            let mut keys = Vec::new();
            for p in *props {
                keys.push(s.get_or_create_prop_key(p)?);
            }
            defs.push(IndexDef {
                id: i as u64 + 1,
                name: (*name).to_owned(),
                label_id,
                label: (*label).to_owned(),
                property_keys: keys,
                property_names: props.iter().map(|p| (*p).to_owned()).collect(),
                kind: IndexKind::Hash,
                unique: *unique,
            });
        }
        let idx = IndexSet::rebuild(&s, &defs)?;
        Ok(Self { s, defs, idx })
    }

    fn node(&self, label: &str, props: &[(&str, Value)]) -> Result<NodeId> {
        let l = self.s.get_or_create_label(label)?;
        let mut map = BTreeMap::new();
        for (k, v) in props {
            map.insert(self.s.get_or_create_prop_key(k)?, v.clone());
        }
        Ok(self.s.create_node(vec![l], map, TxnId(1))?.id)
    }

    fn edge(&self, a: NodeId, b: NodeId, ty: &str) -> Result<()> {
        let t = self.s.get_or_create_rel_type(ty)?;
        self.s
            .create_edge(a, b, t, None, BTreeMap::new(), TxnId(1))?;
        Ok(())
    }

    fn refresh(&mut self) -> Result<()> {
        self.idx = IndexSet::rebuild(&self.s, &self.defs)?;
        Ok(())
    }

    fn run(&self, src: &str) -> Result<ergo_executor::QueryResult> {
        self.run_with(src, BTreeMap::new())
    }

    fn run_with(
        &self,
        src: &str,
        params: BTreeMap<String, Value>,
    ) -> Result<ergo_executor::QueryResult> {
        let stmt = parse(src)?;
        let Prepared::Query(plan) = prepare(&stmt, &self.s, &self.idx)? else {
            panic!("query expected");
        };
        let opts = ExecOptions {
            params,
            ..ExecOptions::default()
        };
        execute(&plan, &self.s, &self.idx, &opts)
    }
}

fn names(r: &ergo_executor::QueryResult, col: usize) -> Vec<String> {
    let mut v: Vec<String> = r
        .rows
        .iter()
        .map(|row| match &row[col] {
            Value::String(s) => s.to_string(),
            Value::Int(n) => n.to_string(),
            Value::Null => "NULL".to_owned(),
            other => format!("{other:?}"),
        })
        .collect();
    v.sort();
    v
}

fn people() -> Result<Db> {
    let db = Db::new(&[("person_name", "Person", &["name"], false)])?;
    db.node(
        "Person",
        &[("name", Value::string("Alice")), ("age", Value::Int(24))],
    )?;
    db.node(
        "Person",
        &[("name", Value::string("Bob")), ("age", Value::Int(31))],
    )?;
    db.node(
        "Person",
        &[("name", Value::string("Cy")), ("age", Value::Null)],
    )?;
    db.node("City", &[("name", Value::string("Alice"))])?;
    // The index was built before these writes; rebuild so it reflects storage.
    let mut db = db;
    db.refresh()?;
    Ok(db)
}

#[test]
fn scan_with_where_and_projection() -> Result<()> {
    let db = people()?;
    let r = db.run("MATCH (p:Person) WHERE p.age > 20 RETURN p.name")?;
    assert_eq!(names(&r, 0), vec!["Alice", "Bob"]);
    Ok(())
}

#[test]
fn null_predicate_drops_row_under_where() -> Result<()> {
    let db = people()?;
    // age is NULL for Cy: `NULL > 20` is NULL, so Cy is excluded, and so is `NOT (NULL > 20)`.
    assert!(
        db.run("MATCH (p:Person) WHERE NOT (p.age > 20) RETURN p.name")?
            .rows
            .is_empty()
    );
    let r = db.run("MATCH (p:Person) WHERE p.age IS NULL RETURN p.name")?;
    assert_eq!(names(&r, 0), vec!["Cy"]);
    Ok(())
}

#[test]
fn three_valued_logic_truth_table() -> Result<()> {
    let db = people()?;
    // TRUE OR NULL = TRUE (row kept); FALSE AND NULL = FALSE (row dropped); NULL AND TRUE = NULL (dropped).
    let r = db.run("MATCH (p:Person) WHERE p.name = \"Cy\" OR p.age > 100 RETURN p.name")?;
    assert_eq!(names(&r, 0), vec!["Cy"]);
    let r = db.run("MATCH (p:Person) WHERE p.name = \"Cy\" AND p.age > 100 RETURN p.name")?;
    assert!(r.rows.is_empty());
    let r = db.run("MATCH (p:Person) WHERE p.age > 100 AND p.name = \"Cy\" RETURN p.name")?;
    assert!(r.rows.is_empty());
    Ok(())
}

#[test]
fn index_seek_matches_label_scan() -> Result<()> {
    let db = people()?;
    let via_index = db.run(r#"MATCH (p:Person {name: "Alice"}) RETURN p.age"#)?;
    let via_scan = db.run(r#"MATCH (p:Person) WHERE p.name = "Alice" RETURN p.age"#)?;
    assert_eq!(via_index.rows, via_scan.rows);
    assert_eq!(via_index.rows.len(), 1);
    Ok(())
}

#[test]
fn index_seek_matches_int_float_equivalence() -> Result<()> {
    let db = Db::new(&[("item_code", "Item", &["code"], false)])?;
    db.node("Item", &[("code", Value::Int(7))])?;
    db.node("Item", &[("code", Value::Float(7.0))])?;
    db.node("Item", &[("code", Value::Int(8))])?;
    let mut db = db;
    db.refresh()?;
    let r = db.run("MATCH (i:Item) WHERE i.code = 7.0 RETURN i.code")?;
    assert_eq!(r.rows.len(), 2, "7 and 7.0 are equal under `=`");
    let seek = db.run("MATCH (i:Item {code: 7}) RETURN i.code")?;
    assert_eq!(seek.rows.len(), 2);
    Ok(())
}

#[test]
fn null_key_never_matches_index() -> Result<()> {
    let db = people()?;
    let r = db.run("MATCH (p:Person {name: NULL}) RETURN p.name")?;
    assert!(r.rows.is_empty());
    Ok(())
}

#[test]
fn hop_directions_and_self_loops() -> Result<()> {
    let mut db = Db::new(&[])?;
    let a = db.node("P", &[("n", Value::string("a"))])?;
    let b = db.node("P", &[("n", Value::string("b"))])?;
    db.edge(a, b, "K")?;
    db.edge(a, a, "K")?; // self-loop
    db.refresh()?;
    let out = db.run("MATCH (x:P)-[:K]->(y:P) RETURN x.n, y.n")?;
    assert_eq!(out.rows.len(), 2);
    let inc = db.run("MATCH (x:P)<-[:K]-(y:P) RETURN x.n, y.n")?;
    assert_eq!(inc.rows.len(), 2);
    // Undirected: the non-loop edge matches from both ends, the self-loop once.
    let und = db.run("MATCH (x:P)-[:K]-(y:P) WHERE x.n = \"a\" RETURN y.n")?;
    assert_eq!(
        und.rows.len(),
        2,
        "b via a->b, and a via the self-loop (returned once)"
    );
    Ok(())
}

#[test]
fn parallel_edges_yield_one_row_each() -> Result<()> {
    let mut db = Db::new(&[])?;
    let a = db.node("P", &[("n", Value::string("a"))])?;
    let b = db.node("P", &[("n", Value::string("b"))])?;
    db.edge(a, b, "K")?;
    db.edge(a, b, "K")?;
    db.refresh()?;
    let r = db.run("MATCH (x:P)-[r:K]->(y:P) RETURN r")?;
    assert_eq!(r.rows.len(), 2);
    Ok(())
}

#[test]
fn order_by_nulls_last_then_desc_and_paging() -> Result<()> {
    let db = people()?;
    let asc = db.run("MATCH (p:Person) RETURN p.name ORDER BY p.age")?;
    let col: Vec<Value> = asc.rows.iter().map(|r| r[0].clone()).collect();
    assert_eq!(
        col.last(),
        Some(&Value::string("Cy")),
        "NULL age sorts last ascending"
    );
    let desc = db.run("MATCH (p:Person) RETURN p.name ORDER BY p.age DESC SKIP 1 LIMIT 1")?;
    // DESC puts NULL first (Cy), then Bob (31), then Alice (24); SKIP 1 LIMIT 1 yields Bob.
    assert_eq!(desc.rows, vec![vec![Value::string("Bob")]]);
    Ok(())
}

#[test]
fn distinct_removes_duplicates() -> Result<()> {
    let mut db = Db::new(&[])?;
    db.node("P", &[("c", Value::string("x"))])?;
    db.node("P", &[("c", Value::string("x"))])?;
    db.node("P", &[("c", Value::string("y"))])?;
    db.refresh()?;
    let r = db.run("MATCH (p:P) RETURN DISTINCT p.c ORDER BY p.c")?;
    assert_eq!(
        r.rows,
        vec![vec![Value::string("x")], vec![Value::string("y")]]
    );
    Ok(())
}

#[test]
fn parameters_required_and_bound() -> Result<()> {
    let db = people()?;
    let err = db
        .run(r#"MATCH (p:Person) WHERE p.name = $who RETURN p.name"#)
        .unwrap_err();
    assert!(matches!(err, ErgoError::InvalidInput(ref m) if m.contains("$who")));
    let mut params = BTreeMap::new();
    params.insert("who".to_owned(), Value::string("Bob"));
    let r = db.run_with(
        r#"MATCH (p:Person) WHERE p.name = $who RETURN p.name"#,
        params,
    )?;
    assert_eq!(names(&r, 0), vec!["Bob"]);
    Ok(())
}

#[test]
fn explain_does_not_execute_and_profile_reports_metrics() -> Result<()> {
    let db = people()?;
    let e = db.run(r#"EXPLAIN MATCH (p:Person {name: "Alice"}) RETURN p.age"#)?;
    assert!(e.rows.is_empty());
    assert!(e.plan.contains("IndexSeek"));
    let p = db.run(r#"PROFILE MATCH (p:Person) WHERE p.age > 20 RETURN p.name"#)?;
    let profile = p.profile.expect("profile present");
    assert_eq!(profile.last().map(|o| o.rows), Some(2));
    assert!(profile.iter().any(|o| o.operator.starts_with("NodeScan")));
    Ok(())
}

#[test]
fn unknown_label_returns_empty_result() -> Result<()> {
    let db = people()?;
    assert!(db.run("MATCH (x:Ghost) RETURN x")?.rows.is_empty());
    Ok(())
}

#[test]
fn division_by_zero_is_an_error() -> Result<()> {
    let db = people()?;
    let err = db
        .run("MATCH (p:Person) WHERE p.age / 0 > 1 RETURN p.name")
        .unwrap_err();
    assert!(matches!(err, ErgoError::InvalidInput(ref m) if m.contains("division by zero")));
    Ok(())
}

#[test]
fn cancellation_stops_execution() -> Result<()> {
    let db = people()?;
    let stmt = parse("MATCH (p:Person) RETURN p.name")?;
    let Prepared::Query(plan) = prepare(&stmt, &db.s, &db.idx)? else {
        panic!()
    };
    let cancel = CancelToken::new();
    cancel.cancel();
    let opts = ExecOptions {
        cancel,
        ..ExecOptions::default()
    };
    let err = execute(&plan, &db.s, &db.idx, &opts).unwrap_err();
    assert!(matches!(err, ErgoError::Cancelled));
    Ok(())
}

#[test]
fn memory_budget_limits_blocking_operators() -> Result<()> {
    let db = people()?;
    let stmt = parse("MATCH (p:Person) RETURN p.name ORDER BY p.name")?;
    let Prepared::Query(plan) = prepare(&stmt, &db.s, &db.idx)? else {
        panic!()
    };
    let opts = ExecOptions {
        max_memory_bytes: 8,
        ..ExecOptions::default()
    };
    let err = execute(&plan, &db.s, &db.idx, &opts).unwrap_err();
    assert!(matches!(err, ErgoError::CapacityExceeded(_)));
    Ok(())
}

#[test]
fn index_rebuild_reflects_new_writes() -> Result<()> {
    let mut db = people()?;
    db.node(
        "Person",
        &[("name", Value::string("Dee")), ("age", Value::Int(40))],
    )?;
    db.refresh()?;
    let r = db.run(r#"MATCH (p:Person {name: "Dee"}) RETURN p.age"#)?;
    assert_eq!(r.rows, vec![vec![Value::Int(40)]]);
    assert!(db.idx.verify(&db.s)?.is_empty());
    Ok(())
}
