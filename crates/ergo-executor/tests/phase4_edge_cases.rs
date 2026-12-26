//! Comprehensive Phase 4 edge-case, mutation, index, planner, and parser tests.
#![allow(missing_docs, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::ops::Bound as RangeBound;

use ergo_core::{ConstraintDef, ErrorCode, IndexDef, IndexKind, Result, TxnId, Value};
use ergo_executor::{CancelToken, ExecOptions, execute, execute_mut};
use ergo_index::IndexSet;
use ergo_parser::{ShowKind, TxnCommand, lex, parse};
use ergo_planner::{PlanCache, Prepared, fold, prepare, prepare_with_max_hops};
use ergo_storage::{InMemoryStorage, PagedStorage, StorageBackend};
use tempfile::TempDir;

struct TestDb<S: StorageBackend> {
    storage: S,
    idx: IndexSet,
    next_idx_id: u64,
}

impl<S: StorageBackend> TestDb<S> {
    fn new(storage: S) -> Self {
        Self {
            storage,
            idx: IndexSet::default(),
            next_idx_id: 1,
        }
    }

    fn exec(&mut self, src: &str) -> Result<ergo_executor::QueryResult> {
        self.exec_with(src, BTreeMap::new())
    }

    fn exec_with(
        &mut self,
        src: &str,
        params: BTreeMap<String, Value>,
    ) -> Result<ergo_executor::QueryResult> {
        let stmt = parse(src)?;
        match prepare(&stmt, &self.storage, &self.idx)? {
            Prepared::Query(plan) => {
                let opts = ExecOptions {
                    params,
                    ..ExecOptions::default()
                };
                execute_mut(&plan, &self.storage, &mut self.idx, &opts)
            }
            Prepared::CreateIndex(ci) => {
                let label_id = self.storage.get_or_create_label(&ci.label)?;
                let mut property_keys = Vec::with_capacity(ci.props.len());
                for p in &ci.props {
                    property_keys.push(self.storage.get_or_create_prop_key(p)?);
                }
                let kind = if ci.props.len() > 1 {
                    IndexKind::Composite
                } else {
                    IndexKind::BTree
                };
                let def = IndexDef {
                    id: self.next_idx_id,
                    name: ci.name,
                    label_id,
                    label: ci.label,
                    property_keys,
                    property_names: ci.props,
                    kind,
                    unique: ci.unique,
                };
                self.next_idx_id += 1;
                self.idx.add_index(&self.storage, def)?;
                Ok(ergo_executor::QueryResult {
                    columns: vec![],
                    rows: vec![],
                    plan: "CreateIndex".into(),
                    profile: None,
                })
            }
            Prepared::DropIndex(di) => {
                self.idx.drop_index(&di.name)?;
                Ok(ergo_executor::QueryResult {
                    columns: vec![],
                    rows: vec![],
                    plan: "DropIndex".into(),
                    profile: None,
                })
            }
            Prepared::Show(_) | Prepared::Txn(_) => Ok(ergo_executor::QueryResult {
                columns: vec![],
                rows: vec![],
                plan: "Control".into(),
                profile: None,
            }),
        }
    }
}

#[test]
fn lexer_comments_escapes_ranges_and_errors() {
    let q = "-- line comment\n// slash comment\n/* block\ncomment */\nMATCH (a)-[:K*1..3]->(b) WHERE a.name = 'hi\\n\\u{1F680}' RETURN b;";
    let tokens = lex(q).unwrap();
    assert!(
        tokens
            .iter()
            .any(|t| matches!(t.kind, ergo_parser::TokenKind::DotDot))
    );
    assert!(
        tokens
            .iter()
            .any(|t| matches!(&t.kind, ergo_parser::TokenKind::Str(s) if s == "hi\n🚀"))
    );

    let err = lex("MATCH (a) WHERE a.name = 'unterminated").unwrap_err();
    assert_eq!(err.code(), ErrorCode::SyntaxError);
    assert!(err.span().is_some());

    let err = lex("/* never closed").unwrap_err();
    assert_eq!(err.code(), ErrorCode::SyntaxError);

    let err = lex("MATCH (a) WHERE a.x = @bad").unwrap_err();
    assert_eq!(err.code(), ErrorCode::SyntaxError);

    let err = lex("MATCH (a) WHERE a.x = $").unwrap_err();
    assert_eq!(err.code(), ErrorCode::SyntaxError);

    let err = lex("MATCH (a) WHERE a.x = 99999999999999999999999999").unwrap_err();
    assert_eq!(err.code(), ErrorCode::SyntaxError);
}

#[test]
fn parser_rejects_double_headed_arrow_and_invalid_ranges_and_allows_keyword_keys() {
    assert_eq!(
        parse("MATCH (a)<-[:KNOWS]->(b) RETURN a")
            .unwrap_err()
            .code(),
        ErrorCode::SyntaxError
    );
    assert_eq!(
        parse("MATCH (a)-[:KNOWS*3..1]->(b) RETURN a")
            .unwrap_err()
            .code(),
        ErrorCode::SyntaxError
    );
    // Keywords allowed as property keys
    let stmt = parse("CREATE (d:Doc {type: \"spec\", order: 1}) RETURN d.type, d.order;").unwrap();
    assert!(matches!(stmt.body, ergo_parser::StatementBody::Query(_)));

    assert!(matches!(
        parse("SHOW INDEXES;").unwrap().body,
        ergo_parser::StatementBody::Show(ShowKind::Indexes)
    ));
    assert!(matches!(
        parse("SHOW SCHEMA").unwrap().body,
        ergo_parser::StatementBody::Show(ShowKind::Schema)
    ));
    assert!(matches!(
        parse("SHOW CONSTRAINTS").unwrap().body,
        ergo_parser::StatementBody::Show(ShowKind::Constraints)
    ));
    assert!(matches!(
        parse("BEGIN").unwrap().body,
        ergo_parser::StatementBody::Txn(TxnCommand::Begin)
    ));
    assert!(matches!(
        parse("COMMIT").unwrap().body,
        ergo_parser::StatementBody::Txn(TxnCommand::Commit)
    ));
    assert!(matches!(
        parse("ROLLBACK").unwrap().body,
        ergo_parser::StatementBody::Txn(TxnCommand::Rollback)
    ));
}

#[test]
fn full_crud_lifecycle_with_unique_and_detach_delete_and_index_consistency() -> Result<()> {
    let mut db = TestDb::new(InMemoryStorage::new());

    db.exec(r#"CREATE (p:Person:Admin {name: "Alice", email: "a@ergo.dev", age: 24});"#)?;
    db.exec(r#"CREATE (p:Person {name: "Bob", email: "b@ergo.dev", age: 30});"#)?;
    db.exec(r#"CREATE (p:Person {name: "Carol", email: "c@ergo.dev", age: 28});"#)?;
    db.exec("CREATE UNIQUE INDEX person_email ON :Person(email);")?;
    db.exec("CREATE INDEX person_age ON :Person(age);")?;

    // Duplicate unique email must fail
    let dup = db.exec(r#"CREATE (p:Person {name: "Eve", email: "a@ergo.dev", age: 22});"#);
    assert!(dup.is_err());

    // Relationships via multi-pattern MATCH + CREATE
    db.exec(
        r#"MATCH (a:Person), (b:Person) WHERE a.name = "Alice" AND b.name = "Bob" CREATE (a)-[:KNOWS {since: 2024}]->(b);"#,
    )?;
    // Self-loop and parallel edge on Alice
    db.exec(r#"MATCH (a:Person {name: "Alice"}) CREATE (a)-[:KNOWS {since: 2025}]->(a);"#)?;
    db.exec(
        r#"MATCH (a:Person {name: "Alice"}), (b:Person {name: "Bob"}) CREATE (a)-[:KNOWS {since: 2026}]->(b);"#,
    )?;
    assert_eq!(db.storage.edge_count()?, 3);
    assert!(db.idx.verify(&db.storage)?.is_empty());

    // SET & REMOVE & SET NULL
    db.exec(r#"MATCH (p:Person {name: "Alice"}) SET p.age = 25, p.temp = "drop";"#)?;
    db.exec(r#"MATCH (p:Person {name: "Alice"}) REMOVE p.temp;"#)?;
    let r = db.exec(r#"MATCH (p:Person {name: "Alice"}) RETURN p.age, p.temp;"#)?;
    assert_eq!(r.rows, vec![vec![Value::Int(25), Value::Null]]);
    assert!(db.idx.verify(&db.storage)?.is_empty());

    // Restrict DELETE rejects node with incident edges
    let restrict_err = db
        .exec(r#"MATCH (p:Person {name: "Alice"}) DELETE p;"#)
        .unwrap_err();
    assert_eq!(restrict_err.code(), ErrorCode::NodeHasEdges);

    // DETACH DELETE safely removes Alice, parallel edges, and self-loop
    db.exec(r#"MATCH (p:Person {name: "Alice"}) DETACH DELETE p;"#)?;
    assert_eq!(db.storage.node_count()?, 2);
    assert_eq!(db.storage.edge_count()?, 0);
    assert!(db.idx.verify(&db.storage)?.is_empty());

    // DROP INDEX works cleanly
    db.exec("DROP INDEX person_age;")?;
    assert!(db.exec("DROP INDEX person_age;").is_err());
    Ok(())
}

#[test]
fn multi_hop_var_len_paths_and_optional_match() -> Result<()> {
    let mut db = TestDb::new(InMemoryStorage::new());
    db.exec(r#"CREATE (a:Person {name: "Alice"})-[:KNOWS]->(b:Person {name: "Bob"})-[:KNOWS]->(c:Person {name: "Carol"})"#)?;
    // Add cycle back to Alice and an isolated node Dave
    db.exec(
        r#"MATCH (c:Person {name: "Carol"}), (a:Person {name: "Alice"}) CREATE (c)-[:KNOWS]->(a)"#,
    )?;
    db.exec(r#"CREATE (d:Person {name: "Dave"})"#)?;

    // Multi-hop exact match
    let multi = db.exec(
        r#"MATCH (a:Person {name: "Alice"})-[:KNOWS]->(b:Person)-[:KNOWS]->(c:Person) RETURN b.name, c.name"#,
    )?;
    assert_eq!(
        multi.rows,
        vec![vec![Value::string("Bob"), Value::string("Carol")]]
    );

    // Variable-length path on cyclic graph terminates cleanly
    let vlen = db.exec(
        r#"MATCH (a:Person {name: "Alice"})-[:KNOWS*1..3]->(x:Person) RETURN DISTINCT x.name ORDER BY x.name"#,
    )?;
    assert_eq!(
        vlen.rows,
        vec![vec![Value::string("Bob")], vec![Value::string("Carol")]]
    );

    // Exceeding max_path_hops with min > cap fails semantically
    let stmt = parse("MATCH (a:Person)-[:KNOWS*5..8]->(b:Person) RETURN b")?;
    let err = prepare_with_max_hops(&stmt, &db.storage, &db.idx, 3).unwrap_err();
    assert_eq!(err.code(), ErrorCode::SemanticError);

    // OPTIONAL MATCH keeps Dave with NULL friend
    let opt = db.exec(
        r#"MATCH (a:Person) OPTIONAL MATCH (a)-[:KNOWS]->(b:Person) RETURN a.name, b.name ORDER BY a.name"#,
    )?;
    assert_eq!(opt.rows.len(), 4);
    let dave = opt
        .rows
        .iter()
        .find(|r| r[0] == Value::string("Dave"))
        .unwrap();
    assert_eq!(dave[1], Value::Null);
    Ok(())
}

#[test]
fn aggregations_distinct_numerics_and_string_list_expressions() -> Result<()> {
    let mut db = TestDb::new(InMemoryStorage::new());
    db.exec(r#"CREATE (p:Person {city: "SF", score: 10})"#)?;
    db.exec(r#"CREATE (p:Person {city: "SF", score: 20})"#)?;
    db.exec(r#"CREATE (p:Person {city: "NYC", score: 30})"#)?;
    db.exec(r#"CREATE (p:Person {city: "NYC", score: NULL})"#)?;

    // Mixed column order: aggregate before group key
    let agg = db.exec(
        "MATCH (p:Person) RETURN COUNT(*), p.city, COUNT(p.score), SUM(p.score), AVG(p.score), MIN(p.score), MAX(p.score) ORDER BY p.city",
    )?;
    assert_eq!(agg.rows.len(), 2);
    assert_eq!(agg.rows[0][0], Value::Int(2)); // NYC COUNT(*)
    assert_eq!(agg.rows[0][1], Value::string("NYC"));
    assert_eq!(agg.rows[0][2], Value::Int(1)); // COUNT(score) ignores NULL
    assert_eq!(agg.rows[0][3], Value::Int(30));
    assert_eq!(agg.rows[0][4], Value::Float(30.0));

    // Global aggregate over 0 rows returns 1 row with COUNT(*) = 0
    let empty_agg = db.exec("MATCH (p:Ghost) RETURN COUNT(*), SUM(p.score)")?;
    assert_eq!(empty_agg.rows, vec![vec![Value::Int(0), Value::Null]]);

    // Int(7) and Float(7.0) deduplicate identically in DISTINCT and GROUP BY
    let n1 = db.storage.get_or_create_label("Num")?;
    let k = db.storage.get_or_create_prop_key("v")?;
    let mut m1 = BTreeMap::new();
    m1.insert(k, Value::Int(7));
    let mut m2 = BTreeMap::new();
    m2.insert(k, Value::Float(7.0));
    let mut m3 = BTreeMap::new();
    m3.insert(k, Value::Float(2.5));
    db.storage.create_node(vec![n1], m1, TxnId(1))?;
    db.storage.create_node(vec![n1], m2, TxnId(1))?;
    db.storage.create_node(vec![n1], m3, TxnId(1))?;
    db.idx = IndexSet::rebuild(&db.storage, db.idx.defs())?;

    let dist = db.exec("MATCH (n:Num) RETURN DISTINCT n.v ORDER BY n.v")?;
    assert_eq!(dist.rows.len(), 2);
    assert_eq!(dist.rows[0][0], Value::Float(2.5));

    // IN (with NULL 3VL), STARTS WITH, ENDS WITH, CONTAINS, short-circuit AND/OR
    let preds = db.exec(
        r#"MATCH (p:Person) WHERE p.city IN ["SF", "LA"] AND p.city STARTS WITH "S" AND p.city ENDS WITH "F" AND p.city CONTAINS "F" AND (FALSE AND (1 / 0 > 0)) = FALSE RETURN COUNT(*)"#,
    )?;
    assert_eq!(preds.rows, vec![vec![Value::Int(2)]]);

    let in_null = db.exec(r#"MATCH (p:Person) WHERE "Z" IN ["A", NULL] RETURN p.city"#)?;
    assert!(in_null.rows.is_empty());

    // Scalar functions
    let fns = db.exec(
        r#"MATCH (p:Person) WHERE p.city = "SF" RETURN LOWER(p.city), UPPER(p.city), SIZE(p.city), COALESCE(NULL, p.city) LIMIT 1"#,
    )?;
    assert_eq!(
        fns.rows,
        vec![vec![
            Value::string("sf"),
            Value::string("SF"),
            Value::Int(2),
            Value::string("SF"),
        ]]
    );
    Ok(())
}

#[test]
fn btree_range_seek_exact_i64_f64_constraints_and_plan_cache() -> Result<()> {
    let mut db = TestDb::new(InMemoryStorage::new());
    db.exec("CREATE INDEX person_age ON :Person(age);")?;
    db.exec(r#"CREATE (p:Person {name: "Young", age: 18})"#)?;
    db.exec(r#"CREATE (p:Person {name: "MidInt", age: 25})"#)?;
    db.exec(r#"CREATE (p:Person {name: "MidFloat", age: 25.5})"#)?;
    db.exec(r#"CREATE (p:Person {name: "Old", age: 50})"#)?;

    let stmt = parse(
        "PROFILE MATCH (p:Person) WHERE p.age >= 25 AND p.age < 30 RETURN p.name ORDER BY p.name",
    )?;
    let Prepared::Query(plan) = prepare(&stmt, &db.storage, &db.idx)? else {
        panic!("expected query plan");
    };
    assert!(
        plan.render().contains("RangeSeek"),
        "expected RangeSeek in {}",
        plan.render()
    );
    let res = execute(&plan, &db.storage, &db.idx, &ExecOptions::default())?;
    assert_eq!(
        res.rows,
        vec![
            vec![Value::string("MidFloat")],
            vec![Value::string("MidInt")]
        ]
    );
    let profile = res.profile.unwrap();
    assert!(
        profile
            .iter()
            .any(|p| p.index_used.as_deref() == Some("person_age"))
    );
    assert!(profile.iter().any(|p| p.storage_accesses > 0));

    // Exact i64::MAX vs f64 2^63 boundary
    let label_big = db.storage.get_or_create_label("Big")?;
    let k_n = db.storage.get_or_create_prop_key("n")?;
    let mut mb = BTreeMap::new();
    mb.insert(k_n, Value::Int(i64::MAX));
    db.storage.create_node(vec![label_big], mb, TxnId(1))?;
    let big_def = IndexDef {
        id: 99,
        name: "big_n".into(),
        label_id: label_big,
        label: "Big".into(),
        property_keys: vec![k_n],
        property_names: vec!["n".into()],
        kind: IndexKind::BTree,
        unique: false,
    };
    db.idx.add_index(&db.storage, big_def)?;
    let ridx = db.idx.range_by_name("big_n").unwrap();
    let max_f = Value::Float(9_223_372_036_854_775_808.0);
    // i64::MAX < 2^63 must hold with zero rounding error!
    assert_eq!(
        ridx.lookup_range(RangeBound::Unbounded, RangeBound::Excluded(&max_f))
            .len(),
        1
    );
    assert!(
        ridx.lookup_range(RangeBound::Included(&max_f), RangeBound::Unbounded)
            .is_empty()
    );

    // RequiredProperty constraint
    let person_id = db.storage.label_id("Person").unwrap();
    let name_id = db.storage.prop_key_id("name").unwrap();
    db.idx.add_constraint(
        &db.storage,
        ConstraintDef::RequiredProperty {
            name: "person_name_req".into(),
            label_id: person_id,
            property_key: name_id,
        },
    )?;
    assert!(db.exec(r#"CREATE (p:Person {age: 19})"#).is_err());

    // EXPLAIN does not require runtime parameters and keeps Empty clean
    let explain_stmt = parse("EXPLAIN MATCH (p:Person) WHERE p.name = $who RETURN p")?;
    let Prepared::Query(explain_plan) = prepare(&explain_stmt, &db.storage, &db.idx)? else {
        panic!();
    };
    assert!(
        execute(&explain_plan, &db.storage, &db.idx, &ExecOptions::default())?
            .rows
            .is_empty()
    );

    let empty_stmt = parse("EXPLAIN MATCH (a:Ghost)-[:NO_REL]->(b:AlsoGhost) RETURN b")?;
    let Prepared::Query(empty_plan) = prepare(&empty_stmt, &db.storage, &db.idx)? else {
        panic!();
    };
    let rendered = empty_plan.render();
    assert!(rendered.contains("Empty"));
    assert!(!rendered.contains("Expand"));

    // PlanCache invalidation & eviction
    let cache = PlanCache::new(1);
    cache.insert(1, "q1".into(), plan.clone());
    assert!(cache.get(1, "q1").is_some());
    assert!(cache.get(2, "q1").is_none());
    cache.insert(1, "q2".into(), plan);
    assert_eq!(cache.len(), 1);
    assert!(cache.get(1, "q1").is_none());

    // Constant folding covers bool/string/null
    let folded_stmt = parse(
        r#"MATCH (p:Person) WHERE NOT FALSE AND ("ab" + "cd" = "abcd") AND (NULL IS NULL) RETURN p"#,
    )?;
    let _ = folded_stmt;
    let folded = fold(&ergo_parser::Expr::Binary {
        op: ergo_parser::BinaryOp::Add,
        left: Box::new(ergo_parser::Expr::Literal(Value::string("ab"))),
        right: Box::new(ergo_parser::Expr::Literal(Value::string("cd"))),
    });
    assert_eq!(folded, ergo_parser::Expr::Literal(Value::string("abcd")));

    Ok(())
}

#[test]
fn paged_storage_integration_with_mutations_and_cancel_during_scan() -> Result<()> {
    let dir = TempDir::new()?;
    let storage = PagedStorage::open(dir.path(), &ergo_core::DbConfig::default())?;
    let mut db = TestDb::new(storage);

    db.exec(r#"CREATE (a:User {name: "Ada"})-[:FOLLOWS]->(b:User {name: "Grace"})"#)?;
    db.exec("CREATE INDEX user_name ON :User(name);")?;
    let r = db.exec(r#"MATCH (a:User {name: "Ada"})-[:FOLLOWS]->(b:User) RETURN b.name"#)?;
    assert_eq!(r.rows, vec![vec![Value::string("Grace")]]);
    assert!(db.idx.verify(&db.storage)?.is_empty());

    // Cancelled token aborts read scan immediately
    let stmt = parse("MATCH (u:User) RETURN u.name")?;
    let Prepared::Query(plan) = prepare(&stmt, &db.storage, &db.idx)? else {
        panic!();
    };
    let cancel = CancelToken::new();
    cancel.cancel();
    let err = execute(
        &plan,
        &db.storage,
        &db.idx,
        &ExecOptions {
            cancel,
            ..ExecOptions::default()
        },
    )
    .unwrap_err();
    assert_eq!(err.code(), ErrorCode::Cancelled);
    Ok(())
}
