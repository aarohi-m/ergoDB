//! ErgoQL semantic analysis and planning.
//!
//! [`prepare`] validates a parsed statement against the catalog, folds constants, chooses an
//! access path (hash-equality index seek, ordered range seek, or label scan), places each
//! predicate at the earliest operator that binds all of its variables, handles multi-hop,
//! variable-length paths, `OPTIONAL MATCH`, aggregations, and write clauses, and returns a
//! physical [`Plan`].

mod plan;

use std::collections::{HashMap, HashSet};

use ergo_core::{
    DEFAULT_MAX_PATH_HOPS, Direction, ErgoError, IndexKind, LabelId, PropKeyId, Result, SourceSpan,
    Value,
};
use ergo_index::IndexSet;
use ergo_parser::{
    BinaryOp, Clause, CreateClause, CreateIndex, DeleteClause, DropIndex, ExecutionMode, Expr,
    MatchClause, NodePattern, Query, RelationshipDirection, RemoveClause, SetClause, ShowKind,
    Statement, StatementBody, TxnCommand, UnaryOp,
};
use ergo_storage::StorageBackend;

pub use plan::{
    AggKind, AggSpec, BExpr, CreateEdgeSpec, CreateNodeSpec, Op, Plan, PlanCache, Slot,
    describe_op, op_estimate, op_index_used,
};

/// Heuristic average out-degree used to estimate `Expand` output cardinality.
pub const DEFAULT_AVG_DEGREE: f64 = 2.0;
/// Heuristic selectivity of a non-equality predicate.
pub const RANGE_SELECTIVITY: f64 = 0.33;
/// Heuristic selectivity of an equality predicate with no index statistics.
pub const EQUALITY_SELECTIVITY: f64 = 0.10;

/// Result of planning one statement.
#[derive(Debug, Clone, PartialEq)]
pub enum Prepared {
    /// A read or write query, ready for the executor.
    Query(Plan),
    /// Validated `CREATE [UNIQUE] INDEX` DDL.
    CreateIndex(CreateIndex),
    /// Validated `DROP INDEX` DDL.
    DropIndex(DropIndex),
    /// Introspection command (`SHOW INDEXES | CONSTRAINTS | SCHEMA`).
    Show(ShowKind),
    /// Explicit transaction control statement (`BEGIN | COMMIT | ROLLBACK`).
    Txn(TxnCommand),
}

/// Validates and plans `stmt` using [`DEFAULT_MAX_PATH_HOPS`] as the variable-length hop cap.
///
/// # Errors
/// Returns [`ErgoError::Semantic`] for unknown or repeated variables, duplicate output
/// aliases, invalid index DDL, invalid variable-length bounds, and other static errors.
pub fn prepare(
    stmt: &Statement,
    storage: &dyn StorageBackend,
    indexes: &IndexSet,
) -> Result<Prepared> {
    prepare_with_max_hops(stmt, storage, indexes, DEFAULT_MAX_PATH_HOPS)
}

/// Validates and plans `stmt` with an explicit `max_path_hops` safety ceiling.
///
/// # Errors
/// Returns [`ErgoError::Semantic`] on any static validation error.
pub fn prepare_with_max_hops(
    stmt: &Statement,
    storage: &dyn StorageBackend,
    indexes: &IndexSet,
    max_path_hops: usize,
) -> Result<Prepared> {
    match &stmt.body {
        StatementBody::CreateIndex(ci) => {
            validate_create_index(ci)?;
            Ok(Prepared::CreateIndex(ci.clone()))
        }
        StatementBody::DropIndex(di) => Ok(Prepared::DropIndex(di.clone())),
        StatementBody::Show(kind) => Ok(Prepared::Show(*kind)),
        StatementBody::Txn(cmd) => Ok(Prepared::Txn(*cmd)),
        StatementBody::Query(q) => {
            plan_query(stmt.mode, q, storage, indexes, max_path_hops).map(Prepared::Query)
        }
    }
}

fn semantic(message: impl Into<String>, span: Option<SourceSpan>) -> ErgoError {
    ErgoError::Semantic {
        message: message.into(),
        span,
    }
}

fn validate_create_index(ci: &CreateIndex) -> Result<()> {
    if ci.props.is_empty() {
        return Err(semantic(
            "index must cover at least one property",
            Some(ci.span),
        ));
    }
    let mut seen = HashSet::new();
    for p in &ci.props {
        if !seen.insert(p.as_str()) {
            return Err(semantic(
                format!("property '{p}' listed twice in index"),
                Some(ci.span),
            ));
        }
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VarKind {
    Node,
    Edge,
}

struct Scope {
    vars: HashMap<String, (Slot, VarKind)>,
    names: Vec<String>,
    anon: usize,
}

impl Scope {
    fn new() -> Self {
        Self {
            vars: HashMap::new(),
            names: Vec::new(),
            anon: 0,
        }
    }

    fn fresh(&mut self, prefix: &str) -> String {
        self.anon += 1;
        format!("__{prefix}{}", self.anon)
    }

    fn bind(&mut self, name: &str, kind: VarKind, span: Option<SourceSpan>) -> Result<Slot> {
        if self.vars.contains_key(name) {
            return Err(semantic(
                format!("variable '{name}' is already bound"),
                span,
            ));
        }
        let slot = self.names.len();
        self.names.push(name.to_owned());
        self.vars.insert(name.to_owned(), (slot, kind));
        Ok(slot)
    }

    fn get(&self, name: &str) -> Option<(Slot, VarKind)> {
        self.vars.get(name).copied()
    }
}

fn plan_query(
    mode: ExecutionMode,
    q: &Query,
    storage: &dyn StorageBackend,
    indexes: &IndexSet,
    max_path_hops: usize,
) -> Result<Plan> {
    let mut scope = Scope::new();
    let mut pipeline: Vec<Op> = Vec::new();
    let mut running_est = 1.0_f64;
    let mut is_write = false;
    let mut has_empty = false;

    for clause in &q.clauses {
        match clause {
            Clause::Match(mc) => {
                let (ops, est, empty) = plan_match_clause(
                    mc,
                    &mut scope,
                    storage,
                    indexes,
                    max_path_hops,
                    running_est,
                )?;
                if mc.optional {
                    let optional_slots = collect_new_slots_from_ops(&ops);
                    pipeline.push(Op::Optional {
                        steps: ops,
                        optional_slots,
                    });
                } else {
                    if empty {
                        pipeline.clear();
                        pipeline.extend(ops);
                        running_est = 0.0;
                        has_empty = true;
                        continue;
                    }
                    pipeline.extend(ops);
                    running_est = est;
                }
            }
            Clause::Create(cc) => {
                is_write = true;
                let ops = plan_create_clause(cc, &mut scope, storage)?;
                pipeline.extend(ops);
            }
            Clause::Set(sc) => {
                is_write = true;
                let ops = plan_set_clause(sc, &scope, storage)?;
                pipeline.extend(ops);
            }
            Clause::Remove(rc) => {
                is_write = true;
                let ops = plan_remove_clause(rc, &scope)?;
                pipeline.extend(ops);
            }
            Clause::Delete(dc) => {
                is_write = true;
                let op = plan_delete_clause(dc, &scope)?;
                pipeline.push(op);
            }
        }
    }

    // If a mandatory match proved empty on a pure read query, skip dangling write ops only when not write.
    let _ = has_empty;

    let Some(ret) = &q.return_clause else {
        return Ok(Plan {
            mode,
            is_write,
            ops: pipeline,
            slot_names: scope.names,
            columns: Vec::new(),
            visible: 0,
            est_rows: if is_write { running_est } else { 0.0 },
        });
    };

    // Projection / Aggregation / Distinct / Sort / Skip / Limit.
    let mut seen_alias = HashSet::new();
    let mut columns = Vec::with_capacity(ret.items.len());
    let has_agg = ret.items.iter().any(|it| expr_has_agg(&it.expr));

    let visible = ret.items.len();
    let mut sort_keys: Vec<(usize, bool)> = Vec::new();

    if has_agg {
        let mut group_by: Vec<BExpr> = Vec::new();
        let mut aggs: Vec<AggSpec> = Vec::new();
        let mut output_order: Vec<(bool, usize)> = Vec::with_capacity(ret.items.len());

        for item in &ret.items {
            if !seen_alias.insert(item.alias.clone()) {
                return Err(semantic(
                    format!("duplicate output column '{}'", item.alias),
                    None,
                ));
            }
            columns.push(item.alias.clone());
            let folded = fold(&item.expr);
            if let Expr::FuncCall {
                name,
                distinct,
                args,
                star,
                span,
            } = &folded
                && is_agg_name(name)
            {
                let spec = build_agg_spec(name, *distinct, args, *star, *span, &scope, storage)?;
                output_order.push((true, aggs.len()));
                aggs.push(spec);
            } else {
                if expr_has_agg(&folded) {
                    return Err(semantic(
                        "aggregate expressions must appear at top level of RETURN items",
                        None,
                    ));
                }
                let bound = bind(&folded, &scope, storage)?;
                output_order.push((false, group_by.len()));
                group_by.push(bound);
            }
        }

        for key in &ret.order_by {
            let folded = fold(&key.expr);
            let idx = ret
                .items
                .iter()
                .position(|it| same_expr(&fold(&it.expr), &folded))
                .or_else(|| match &folded {
                    Expr::Var { name, .. } => columns.iter().position(|c| c == name),
                    _ => None,
                })
                .ok_or_else(|| {
                    semantic(
                        "ORDER BY expression must appear in RETURN when aggregating",
                        None,
                    )
                })?;
            sort_keys.push((idx, key.descending));
        }

        pipeline.push(Op::Aggregate {
            group_by,
            aggs,
            output_order,
        });
    } else {
        let mut exprs: Vec<BExpr> = Vec::new();
        for item in &ret.items {
            if !seen_alias.insert(item.alias.clone()) {
                return Err(semantic(
                    format!("duplicate output column '{}'", item.alias),
                    None,
                ));
            }
            exprs.push(bind(&fold(&item.expr), &scope, storage)?);
            columns.push(item.alias.clone());
        }

        for key in &ret.order_by {
            let folded = fold(&key.expr);
            let col = if let Some(idx) = ret
                .items
                .iter()
                .position(|it| same_expr(&fold(&it.expr), &folded))
            {
                idx
            } else if let Expr::Var { name, .. } = &folded {
                if let Some(idx) = columns.iter().position(|c| c == name) {
                    idx
                } else {
                    push_hidden(&mut exprs, &folded, &scope, storage, ret.distinct)?
                }
            } else {
                push_hidden(&mut exprs, &folded, &scope, storage, ret.distinct)?
            };
            sort_keys.push((col, key.descending));
        }

        pipeline.push(Op::Project { exprs, visible });
    }

    if ret.distinct {
        pipeline.push(Op::Distinct);
        running_est *= 0.5;
    }
    if !sort_keys.is_empty() {
        pipeline.push(Op::Sort { keys: sort_keys });
    }
    if let Some(n) = ret.skip {
        pipeline.push(Op::Skip(n));
        running_est = (running_est - n as f64).max(0.0);
    }
    if let Some(n) = ret.limit {
        pipeline.push(Op::Limit(n));
        running_est = running_est.min(n as f64);
    }

    Ok(Plan {
        mode,
        is_write,
        ops: pipeline,
        slot_names: scope.names,
        columns,
        visible,
        est_rows: running_est,
    })
}

fn collect_new_slots_from_ops(ops: &[Op]) -> Vec<Slot> {
    let mut slots = Vec::new();
    for op in ops {
        match op {
            Op::NodeScan { slot, .. } | Op::IndexSeek { slot, .. } | Op::RangeSeek { slot, .. } => {
                slots.push(*slot)
            }
            Op::Expand { to, rel, .. } => {
                slots.push(*to);
                if let Some(r) = rel {
                    slots.push(*r);
                }
            }
            Op::VarLenExpand { to, .. } => slots.push(*to),
            _ => {}
        }
    }
    slots
}

fn plan_match_clause(
    mc: &MatchClause,
    scope: &mut Scope,
    storage: &dyn StorageBackend,
    indexes: &IndexSet,
    max_path_hops: usize,
    incoming_est: f64,
) -> Result<(Vec<Op>, f64, bool)> {
    // 1. Pre-bind pattern nodes and relationships, collecting inline property conjuncts.
    let mut conjuncts: Vec<Expr> = Vec::new();
    if let Some(w) = &mc.where_clause {
        split_and(&fold(w), &mut conjuncts);
    }

    struct PlannedPat {
        start_name: String,
        start_slot: Slot,
        start_was_bound: bool,
        start_node: NodePattern,
        hops: Vec<(
            Option<Slot>,
            String,
            Slot,
            ergo_parser::RelationshipPattern,
            NodePattern,
        )>,
    }

    let mut patterns = Vec::with_capacity(mc.patterns.len());
    for pat in &mc.patterns {
        let start_was_bound = pat
            .start
            .var
            .as_deref()
            .is_some_and(|v| scope.get(v).is_some());
        let (start_name, start_slot) = if let Some(v) = &pat.start.var
            && let Some((slot, kind)) = scope.get(v)
        {
            if kind != VarKind::Node {
                return Err(semantic(
                    format!("variable '{v}' is already bound as a relationship"),
                    Some(pat.start.span),
                ));
            }
            (v.clone(), slot)
        } else {
            let name = pat.start.var.clone().unwrap_or_else(|| scope.fresh("n"));
            let slot = scope.bind(&name, VarKind::Node, Some(pat.start.span))?;
            (name, slot)
        };

        for (k, v) in &pat.start.props {
            conjuncts.push(eq_prop(&start_name, pat.start.span, k, fold(v)));
        }

        let mut hops = Vec::with_capacity(pat.hops.len());
        for (rel, node) in &pat.hops {
            let rel_slot = if rel.var_len.is_some() {
                if rel.var.is_some() {
                    return Err(semantic(
                        "relationship variables are not supported on variable-length paths",
                        Some(rel.span),
                    ));
                }
                None
            } else {
                let rname = rel.var.clone().unwrap_or_else(|| scope.fresh("r"));
                let slot = scope.bind(&rname, VarKind::Edge, Some(rel.span))?;
                for (k, v) in &rel.props {
                    conjuncts.push(eq_prop(&rname, rel.span, k, fold(v)));
                }
                Some(slot)
            };

            let nname = node.var.clone().unwrap_or_else(|| scope.fresh("n"));
            let nslot = scope.bind(&nname, VarKind::Node, Some(node.span))?;
            for (k, v) in &node.props {
                conjuncts.push(eq_prop(&nname, node.span, k, fold(v)));
            }
            hops.push((rel_slot, nname, nslot, rel.clone(), node.clone()));
        }

        patterns.push(PlannedPat {
            start_name,
            start_slot,
            start_was_bound,
            start_node: pat.start.clone(),
            hops,
        });
    }

    // 2. Build operators and record which step index first binds each slot.
    let mut ops: Vec<Op> = Vec::new();
    let mut bound_at: HashMap<Slot, usize> = HashMap::new();
    let mut covered_conjuncts: HashSet<usize> = HashSet::new();
    let mut running = incoming_est;

    for pat in &patterns {
        if !pat.start_was_bound {
            let Some((label_ids, label_names)) = resolve_labels(&pat.start_node.labels, storage)
            else {
                return Ok((
                    vec![Op::Empty {
                        reason: format!("one of labels {:?} does not exist", pat.start_node.labels),
                    }],
                    0.0,
                    true,
                ));
            };
            let primary_label = label_ids.first().copied();
            let (access, used_idx) =
                choose_access(&pat.start_name, primary_label, &conjuncts, storage, indexes)?;
            for u in used_idx {
                covered_conjuncts.insert(u);
            }
            let base_count = match primary_label {
                Some(l) => indexes.labels().count(l) as f64,
                None => storage.node_count()? as f64,
            };
            let step_idx = ops.len();
            bound_at.insert(pat.start_slot, step_idx);
            match access {
                Access::Scan => {
                    running = if step_idx == 0 {
                        base_count
                    } else {
                        running * base_count
                    };
                    ops.push(Op::NodeScan {
                        slot: pat.start_slot,
                        var: pat.start_name.clone(),
                        labels: label_ids,
                        label_names,
                        est: running,
                    });
                }
                Access::Seek { index, keys } => {
                    let est = indexes.equality_by_name(&index).map_or(base_count, |i| {
                        let d = i.distinct_keys().max(1) as f64;
                        (base_count / d).max(1.0)
                    });
                    running = if step_idx == 0 { est } else { running * est };
                    ops.push(Op::IndexSeek {
                        slot: pat.start_slot,
                        var: pat.start_name.clone(),
                        index,
                        labels: label_ids,
                        keys,
                        est: running,
                    });
                }
                Access::Range {
                    index,
                    key_name,
                    lower,
                    upper,
                } => {
                    let est = (base_count * RANGE_SELECTIVITY).max(1.0);
                    running = if step_idx == 0 { est } else { running * est };
                    ops.push(Op::RangeSeek {
                        slot: pat.start_slot,
                        var: pat.start_name.clone(),
                        index,
                        labels: label_ids,
                        key_name,
                        lower,
                        upper,
                        est: running,
                    });
                }
            }
        }

        let mut from_slot = pat.start_slot;
        for (rel_slot, nname, nslot, rel, node) in &pat.hops {
            let edge_type = match &rel.edge_type {
                Some(name) => match storage.rel_type_id(name) {
                    Some(id) => Some(id),
                    None => {
                        return Ok((
                            vec![Op::Empty {
                                reason: format!("relationship type '{name}' does not exist"),
                            }],
                            0.0,
                            true,
                        ));
                    }
                },
                None => None,
            };
            let Some((to_labels, to_label_names)) = resolve_labels(&node.labels, storage) else {
                return Ok((
                    vec![Op::Empty {
                        reason: format!("one of labels {:?} does not exist", node.labels),
                    }],
                    0.0,
                    true,
                ));
            };
            let direction = match rel.direction {
                RelationshipDirection::Right => Direction::Outgoing,
                RelationshipDirection::Left => Direction::Incoming,
                RelationshipDirection::Undirected => Direction::Both,
            };

            let step_idx = ops.len();
            bound_at.insert(*nslot, step_idx);
            if let Some(rs) = rel_slot {
                bound_at.insert(*rs, step_idx);
            }

            if let Some(bounds) = rel.var_len {
                let cap = max_path_hops as u64;
                let max_hops = bounds.max.unwrap_or(cap).min(cap);
                if bounds.min > max_hops {
                    return Err(semantic(
                        format!(
                            "variable-length path *{min}..{max} exceeds max_path_hops ({cap})",
                            min = bounds.min,
                            max = bounds.max.unwrap_or(cap),
                        ),
                        Some(rel.span),
                    ));
                }
                running *= DEFAULT_AVG_DEGREE.powi(i32::try_from(max_hops).unwrap_or(1));
                ops.push(Op::VarLenExpand {
                    from: from_slot,
                    to: *nslot,
                    edge_type,
                    rel_type_name: rel.edge_type.clone(),
                    direction,
                    min_hops: bounds.min,
                    max_hops,
                    to_labels,
                    to_label_names,
                    to_var: nname.clone(),
                    est: running,
                });
            } else {
                running *= DEFAULT_AVG_DEGREE;
                ops.push(Op::Expand {
                    from: from_slot,
                    to: *nslot,
                    rel: *rel_slot,
                    edge_type,
                    rel_type_name: rel.edge_type.clone(),
                    direction,
                    to_labels,
                    to_label_names,
                    edge_preds: Vec::new(),
                    to_var: nname.clone(),
                    est: running,
                });
            }
            from_slot = *nslot;
        }
    }

    // 3. Push each predicate down to the earliest operator that binds all of its variables.
    let mut after: HashMap<usize, Vec<(BExpr, bool)>> = HashMap::new();
    for (ci, c) in conjuncts.iter().enumerate() {
        let bound = bind(c, scope, storage)?;
        let mut slots = Vec::new();
        collect_slots(&bound, &mut slots);
        let pos = slots
            .iter()
            .filter_map(|s| bound_at.get(s).copied())
            .max()
            .unwrap_or(0);
        let already_counted = covered_conjuncts.contains(&ci);
        after.entry(pos).or_default().push((bound, already_counted));
    }

    let mut pipeline = Vec::new();
    let mut est_now = running;
    for (i, op) in ops.into_iter().enumerate() {
        pipeline.push(op);
        for (pred, already_counted) in after.remove(&i).unwrap_or_default() {
            if !already_counted {
                est_now *= predicate_selectivity(&pred);
            }
            pipeline.push(Op::Filter {
                predicate: pred,
                est: est_now,
            });
        }
    }

    Ok((pipeline, est_now, false))
}

fn plan_create_clause(
    cc: &CreateClause,
    scope: &mut Scope,
    storage: &dyn StorageBackend,
) -> Result<Vec<Op>> {
    let mut ops = Vec::new();
    for pat in &cc.patterns {
        let mut prev_slot = bind_or_create_node(&pat.start, scope, storage, &mut ops)?;
        for (rel, next) in &pat.hops {
            if rel.var_len.is_some() {
                return Err(semantic(
                    "variable-length paths cannot be used in CREATE",
                    Some(rel.span),
                ));
            }
            let Some(rel_type) = rel.edge_type.clone() else {
                return Err(semantic(
                    "relationship in CREATE must specify a type (e.g. [:KNOWS])",
                    Some(rel.span),
                ));
            };
            let next_slot = bind_or_create_node(next, scope, storage, &mut ops)?;
            let rslot = if let Some(v) = &rel.var {
                Some(scope.bind(v, VarKind::Edge, Some(rel.span))?)
            } else {
                None
            };
            let mut props = Vec::with_capacity(rel.props.len());
            for (k, v) in &rel.props {
                props.push((k.clone(), bind(&fold(v), scope, storage)?));
            }
            let (src, dst) = match rel.direction {
                RelationshipDirection::Right => (prev_slot, next_slot),
                RelationshipDirection::Left => (next_slot, prev_slot),
                RelationshipDirection::Undirected => {
                    return Err(semantic(
                        "relationships in CREATE must be directed ('->' or '<-')",
                        Some(rel.span),
                    ));
                }
            };
            ops.push(Op::CreateEdge(CreateEdgeSpec {
                slot: rslot,
                src,
                dst,
                rel_type,
                props,
            }));
            prev_slot = next_slot;
        }
    }
    Ok(ops)
}

fn bind_or_create_node(
    node: &NodePattern,
    scope: &mut Scope,
    storage: &dyn StorageBackend,
    ops: &mut Vec<Op>,
) -> Result<Slot> {
    if let Some(v) = &node.var
        && let Some((slot, kind)) = scope.get(v)
    {
        if kind != VarKind::Node {
            return Err(semantic(
                format!("variable '{v}' is a relationship, not a node"),
                Some(node.span),
            ));
        }
        return Ok(slot);
    }
    let name = node.var.clone().unwrap_or_else(|| scope.fresh("n"));
    let slot = scope.bind(&name, VarKind::Node, Some(node.span))?;
    let mut props = Vec::with_capacity(node.props.len());
    for (k, v) in &node.props {
        props.push((k.clone(), bind(&fold(v), scope, storage)?));
    }
    ops.push(Op::CreateNode(CreateNodeSpec {
        slot,
        labels: node.labels.clone(),
        props,
    }));
    Ok(slot)
}

fn plan_set_clause(sc: &SetClause, scope: &Scope, storage: &dyn StorageBackend) -> Result<Vec<Op>> {
    let mut ops = Vec::with_capacity(sc.items.len());
    for item in &sc.items {
        let Some((slot, _)) = scope.get(&item.var) else {
            return Err(semantic(
                format!("unknown variable '{}' in SET", item.var),
                Some(item.span),
            ));
        };
        let value = bind(&fold(&item.value), scope, storage)?;
        ops.push(Op::SetProp {
            slot,
            key: item.key.clone(),
            value,
        });
    }
    Ok(ops)
}

fn plan_remove_clause(rc: &RemoveClause, scope: &Scope) -> Result<Vec<Op>> {
    let mut ops = Vec::with_capacity(rc.items.len());
    for item in &rc.items {
        let Some((slot, _)) = scope.get(&item.var) else {
            return Err(semantic(
                format!("unknown variable '{}' in REMOVE", item.var),
                Some(item.span),
            ));
        };
        ops.push(Op::RemoveProp {
            slot,
            key: item.key.clone(),
        });
    }
    Ok(ops)
}

fn plan_delete_clause(dc: &DeleteClause, scope: &Scope) -> Result<Op> {
    let mut slots = Vec::with_capacity(dc.targets.len());
    for (name, span) in &dc.targets {
        let Some((slot, _)) = scope.get(name) else {
            return Err(semantic(
                format!("unknown variable '{name}' in DELETE"),
                Some(*span),
            ));
        };
        slots.push(slot);
    }
    Ok(Op::Delete {
        slots,
        detach: dc.detach,
    })
}

fn resolve_labels(
    names: &[String],
    storage: &dyn StorageBackend,
) -> Option<(Vec<LabelId>, Vec<String>)> {
    let mut ids = Vec::with_capacity(names.len());
    for n in names {
        ids.push(storage.label_id(n)?);
    }
    Some((ids, names.to_vec()))
}

fn eq_prop(var: &str, span: SourceSpan, key: &str, value: Expr) -> Expr {
    Expr::Binary {
        op: BinaryOp::Eq,
        left: Box::new(Expr::Prop {
            base: Box::new(Expr::Var {
                name: var.to_owned(),
                span,
            }),
            key: key.to_owned(),
        }),
        right: Box::new(value),
    }
}

fn push_hidden(
    exprs: &mut Vec<BExpr>,
    expr: &Expr,
    scope: &Scope,
    storage: &dyn StorageBackend,
    distinct: bool,
) -> Result<usize> {
    if distinct {
        return Err(semantic(
            "ORDER BY expressions must appear in RETURN when DISTINCT is used",
            None,
        ));
    }
    exprs.push(bind(expr, scope, storage)?);
    Ok(exprs.len() - 1)
}

fn is_agg_name(name: &str) -> bool {
    matches!(name, "COUNT" | "SUM" | "AVG" | "MIN" | "MAX" | "COLLECT")
}

fn expr_has_agg(e: &Expr) -> bool {
    match e {
        Expr::FuncCall { name, args, .. } => is_agg_name(name) || args.iter().any(expr_has_agg),
        Expr::Prop { base, .. } => expr_has_agg(base),
        Expr::Unary { operand, .. } | Expr::IsNull { operand, .. } => expr_has_agg(operand),
        Expr::Binary { left, right, .. } => expr_has_agg(left) || expr_has_agg(right),
        Expr::List(es) => es.iter().any(expr_has_agg),
        Expr::Map(entries) => entries.iter().any(|(_, v)| expr_has_agg(v)),
        _ => false,
    }
}

fn build_agg_spec(
    name: &str,
    distinct: bool,
    args: &[Expr],
    star: bool,
    span: SourceSpan,
    scope: &Scope,
    storage: &dyn StorageBackend,
) -> Result<AggSpec> {
    if star {
        if name != "COUNT" {
            return Err(semantic(
                format!("'{name}(*)' is not supported; only COUNT(*) allows '*'"),
                Some(span),
            ));
        }
        return Ok(AggSpec {
            kind: AggKind::CountStar,
            distinct: false,
            arg: None,
        });
    }
    if args.len() != 1 {
        return Err(semantic(
            format!("aggregate '{name}' expects exactly 1 argument"),
            Some(span),
        ));
    }
    if expr_has_agg(&args[0]) {
        return Err(semantic(
            "nested aggregate calls are not allowed",
            Some(span),
        ));
    }
    let kind = match name {
        "COUNT" => AggKind::Count,
        "SUM" => AggKind::Sum,
        "AVG" => AggKind::Avg,
        "MIN" => AggKind::Min,
        "MAX" => AggKind::Max,
        "COLLECT" => AggKind::Collect,
        _ => return Err(semantic(format!("unknown aggregate '{name}'"), Some(span))),
    };
    Ok(AggSpec {
        kind,
        distinct,
        arg: Some(bind(&args[0], scope, storage)?),
    })
}

enum Access {
    Scan,
    Seek {
        index: String,
        keys: Vec<(PropKeyId, BExpr, String)>,
    },
    Range {
        index: String,
        key_name: String,
        lower: Option<(BExpr, bool)>,
        upper: Option<(BExpr, bool)>,
    },
}

type SeekKeys = Vec<(PropKeyId, Expr, String)>;
type RangeBoundSpec = (usize, Expr, bool);

fn choose_access(
    source: &str,
    label: Option<LabelId>,
    conjuncts: &[Expr],
    storage: &dyn StorageBackend,
    indexes: &IndexSet,
) -> Result<(Access, Vec<usize>)> {
    let Some(label) = label else {
        return Ok((Access::Scan, Vec::new()));
    };

    let mut eq: HashMap<String, (usize, Expr)> = HashMap::new();
    let mut ranges: HashMap<String, (Option<RangeBoundSpec>, Option<RangeBoundSpec>)> =
        HashMap::new();

    for (i, c) in conjuncts.iter().enumerate() {
        if let Some((key, value)) = source_equality(c, source) {
            eq.entry(key).or_insert((i, value));
        } else if let Some((key, op, value)) = source_range(c, source) {
            let entry = ranges.entry(key).or_insert((None, None));
            match op {
                BinaryOp::Gt => entry.0 = Some((i, value, false)),
                BinaryOp::Ge => entry.0 = Some((i, value, true)),
                BinaryOp::Lt => entry.1 = Some((i, value, false)),
                BinaryOp::Le => entry.1 = Some((i, value, true)),
                _ => {}
            }
        }
    }

    // Prefer widest exact equality index first.
    let mut best: Option<(usize, SeekKeys, String, Vec<usize>)> = None;
    for def in indexes.defs() {
        if def.label_id != label || def.property_names.is_empty() {
            continue;
        }
        if !matches!(
            def.kind,
            IndexKind::Hash | IndexKind::BTree | IndexKind::Composite
        ) {
            continue;
        }
        if !def.property_names.iter().all(|n| eq.contains_key(n)) {
            continue;
        }
        let mut keys = Vec::new();
        let mut used = Vec::new();
        let mut ok = true;
        for (name, key_id) in def.property_names.iter().zip(&def.property_keys) {
            let (ci, value) = &eq[name];
            if storage.prop_key_id(name) != Some(*key_id) {
                ok = false;
                break;
            }
            keys.push((*key_id, value.clone(), name.clone()));
            used.push(*ci);
        }
        if !ok {
            continue;
        }
        let width = keys.len();
        if best.as_ref().is_none_or(|b| width > b.0) {
            best = Some((width, keys, def.name.clone(), used));
        }
    }

    if let Some((_, keys, index, used)) = best {
        let mut seek_keys = Vec::with_capacity(keys.len());
        for (key_id, value_expr, name) in keys {
            seek_keys.push((key_id, bind_const(&value_expr, storage)?, name));
        }
        return Ok((
            Access::Seek {
                index,
                keys: seek_keys,
            },
            used,
        ));
    }

    // Otherwise check for an ordered BTree / Composite range seek on the leading key.
    for (key_name, (lo, hi)) in ranges {
        let Some(key_id) = storage.prop_key_id(&key_name) else {
            continue;
        };
        let Some(range_idx) = indexes.range_for(label, key_id) else {
            continue;
        };
        let mut used = Vec::new();
        let lower = match lo {
            Some((ci, e, inc)) => {
                used.push(ci);
                Some((bind_const(&e, storage)?, inc))
            }
            None => None,
        };
        let upper = match hi {
            Some((ci, e, inc)) => {
                used.push(ci);
                Some((bind_const(&e, storage)?, inc))
            }
            None => None,
        };
        return Ok((
            Access::Range {
                index: range_idx.def().name.clone(),
                key_name,
                lower,
                upper,
            },
            used,
        ));
    }

    Ok((Access::Scan, Vec::new()))
}

fn source_equality(expr: &Expr, source: &str) -> Option<(String, Expr)> {
    let Expr::Binary {
        op: BinaryOp::Eq,
        left,
        right,
    } = expr
    else {
        return None;
    };
    for (a, b) in [(left, right), (right, left)] {
        if let Expr::Prop { base, key } = a.as_ref()
            && let Expr::Var { name, .. } = base.as_ref()
            && name == source
            && !has_var(b)
        {
            return Some((key.clone(), (**b).clone()));
        }
    }
    None
}

fn source_range(expr: &Expr, source: &str) -> Option<(String, BinaryOp, Expr)> {
    let Expr::Binary { op, left, right } = expr else {
        return None;
    };
    if !matches!(
        op,
        BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge
    ) {
        return None;
    }
    if let Expr::Prop { base, key } = left.as_ref()
        && let Expr::Var { name, .. } = base.as_ref()
        && name == source
        && !has_var(right)
    {
        return Some((key.clone(), *op, (**right).clone()));
    }
    if let Expr::Prop { base, key } = right.as_ref()
        && let Expr::Var { name, .. } = base.as_ref()
        && name == source
        && !has_var(left)
    {
        let flipped = match op {
            BinaryOp::Lt => BinaryOp::Gt,
            BinaryOp::Le => BinaryOp::Ge,
            BinaryOp::Gt => BinaryOp::Lt,
            BinaryOp::Ge => BinaryOp::Le,
            _ => return None,
        };
        return Some((key.clone(), flipped, (**left).clone()));
    }
    None
}

fn same_expr(a: &Expr, b: &Expr) -> bool {
    match (a, b) {
        (Expr::Literal(x), Expr::Literal(y)) => x == y,
        (Expr::Param(x), Expr::Param(y)) => x == y,
        (Expr::Var { name: x, .. }, Expr::Var { name: y, .. }) => x == y,
        (Expr::Prop { base: bx, key: kx }, Expr::Prop { base: by, key: ky }) => {
            kx == ky && same_expr(bx, by)
        }
        (Expr::List(xs), Expr::List(ys)) => {
            xs.len() == ys.len() && xs.iter().zip(ys).all(|(x, y)| same_expr(x, y))
        }
        (Expr::Map(xs), Expr::Map(ys)) => {
            xs.len() == ys.len()
                && xs
                    .iter()
                    .zip(ys)
                    .all(|((kx, vx), (ky, vy))| kx == ky && same_expr(vx, vy))
        }
        (
            Expr::FuncCall {
                name: nx,
                distinct: dx,
                args: ax,
                star: sx,
                ..
            },
            Expr::FuncCall {
                name: ny,
                distinct: dy,
                args: ay,
                star: sy,
                ..
            },
        ) => {
            nx == ny
                && dx == dy
                && sx == sy
                && ax.len() == ay.len()
                && ax.iter().zip(ay).all(|(x, y)| same_expr(x, y))
        }
        (Expr::Unary { op: ox, operand: x }, Expr::Unary { op: oy, operand: y }) => {
            ox == oy && same_expr(x, y)
        }
        (
            Expr::Binary {
                op: ox,
                left: lx,
                right: rx,
            },
            Expr::Binary {
                op: oy,
                left: ly,
                right: ry,
            },
        ) => ox == oy && same_expr(lx, ly) && same_expr(rx, ry),
        (
            Expr::IsNull {
                operand: x,
                is_not_null: nx,
            },
            Expr::IsNull {
                operand: y,
                is_not_null: ny,
            },
        ) => nx == ny && same_expr(x, y),
        _ => false,
    }
}

fn has_var(e: &Expr) -> bool {
    match e {
        Expr::Literal(_) | Expr::Param(_) => false,
        Expr::Var { .. } => true,
        Expr::Prop { base, .. } => has_var(base),
        Expr::List(es) => es.iter().any(has_var),
        Expr::Map(entries) => entries.iter().any(|(_, v)| has_var(v)),
        Expr::FuncCall { args, .. } => args.iter().any(has_var),
        Expr::Unary { operand, .. } | Expr::IsNull { operand, .. } => has_var(operand),
        Expr::Binary { left, right, .. } => has_var(left) || has_var(right),
    }
}

fn bind_const(e: &Expr, storage: &dyn StorageBackend) -> Result<BExpr> {
    let scope = Scope::new();
    bind(e, &scope, storage)
}

fn split_and(e: &Expr, out: &mut Vec<Expr>) {
    if let Expr::Binary {
        op: BinaryOp::And,
        left,
        right,
    } = e
    {
        split_and(left, out);
        split_and(right, out);
    } else {
        out.push(e.clone());
    }
}

fn bind(e: &Expr, scope: &Scope, storage: &dyn StorageBackend) -> Result<BExpr> {
    Ok(match e {
        Expr::Literal(v) => BExpr::Const(v.clone()),
        Expr::Param(name) => BExpr::Param(name.clone()),
        Expr::Var { name, span } => match scope.get(name) {
            Some((slot, VarKind::Node)) => BExpr::Node(slot),
            Some((slot, VarKind::Edge)) => BExpr::Edge(slot),
            None => return Err(semantic(format!("unknown variable '{name}'"), Some(*span))),
        },
        Expr::Prop { base, key } => {
            let Expr::Var { name, span } = base.as_ref() else {
                return Err(semantic("property access requires a variable", None));
            };
            let Some((slot, _)) = scope.get(name) else {
                return Err(semantic(format!("unknown variable '{name}'"), Some(*span)));
            };
            BExpr::Prop {
                slot,
                key: storage.prop_key_id(key),
                name: key.clone(),
            }
        }
        Expr::List(es) => {
            let mut out = Vec::with_capacity(es.len());
            for item in es {
                out.push(bind(item, scope, storage)?);
            }
            BExpr::List(out)
        }
        Expr::Map(entries) => {
            let mut out = Vec::with_capacity(entries.len());
            for (k, v) in entries {
                out.push((k.clone(), bind(v, scope, storage)?));
            }
            BExpr::Map(out)
        }
        Expr::FuncCall {
            name, args, span, ..
        } => {
            if is_agg_name(name) {
                return Err(semantic(
                    format!("aggregate '{name}' is only allowed in top-level RETURN items"),
                    Some(*span),
                ));
            }
            let mut bound_args = Vec::with_capacity(args.len());
            for a in args {
                bound_args.push(bind(a, scope, storage)?);
            }
            BExpr::Func {
                name: name.clone(),
                args: bound_args,
            }
        }
        Expr::Unary { op, operand } => BExpr::Unary {
            op: *op,
            operand: Box::new(bind(operand, scope, storage)?),
        },
        Expr::Binary { op, left, right } => BExpr::Binary {
            op: *op,
            left: Box::new(bind(left, scope, storage)?),
            right: Box::new(bind(right, scope, storage)?),
        },
        Expr::IsNull {
            operand,
            is_not_null,
        } => BExpr::IsNull {
            operand: Box::new(bind(operand, scope, storage)?),
            negated: *is_not_null,
        },
    })
}

fn collect_slots(e: &BExpr, out: &mut Vec<Slot>) {
    match e {
        BExpr::Const(_) | BExpr::Param(_) => {}
        BExpr::Node(s) | BExpr::Edge(s) => out.push(*s),
        BExpr::Prop { slot, .. } => out.push(*slot),
        BExpr::List(es) => es.iter().for_each(|x| collect_slots(x, out)),
        BExpr::Map(entries) => entries.iter().for_each(|(_, x)| collect_slots(x, out)),
        BExpr::Func { args, .. } => args.iter().for_each(|x| collect_slots(x, out)),
        BExpr::Unary { operand, .. } | BExpr::IsNull { operand, .. } => collect_slots(operand, out),
        BExpr::Binary { left, right, .. } => {
            collect_slots(left, out);
            collect_slots(right, out);
        }
    }
}

fn predicate_selectivity(p: &BExpr) -> f64 {
    match p {
        BExpr::Binary {
            op: BinaryOp::Eq, ..
        } => EQUALITY_SELECTIVITY,
        _ => RANGE_SELECTIVITY,
    }
}

/// Constant folding for literal arithmetic, booleans (3VL), string operations, and `IS [NOT] NULL`.
/// Operations that would overflow, divide by zero, or mix incompatible types are left for execution.
#[must_use]
pub fn fold(e: &Expr) -> Expr {
    match e {
        Expr::Unary { op, operand } => {
            let inner = fold(operand);
            match (op, &inner) {
                (UnaryOp::Neg, Expr::Literal(Value::Int(n))) => {
                    if let Some(v) = n.checked_neg() {
                        return Expr::Literal(Value::Int(v));
                    }
                }
                (UnaryOp::Neg, Expr::Literal(Value::Float(f))) => {
                    return Expr::Literal(Value::Float(-f));
                }
                (UnaryOp::Not, Expr::Literal(Value::Bool(b))) => {
                    return Expr::Literal(Value::Bool(!b));
                }
                (UnaryOp::Not, Expr::Literal(Value::Null)) => {
                    return Expr::Literal(Value::Null);
                }
                _ => {}
            }
            Expr::Unary {
                op: *op,
                operand: Box::new(inner),
            }
        }
        Expr::Binary { op, left, right } => {
            let (l, r) = (fold(left), fold(right));
            if let Some(folded) = fold_binary(*op, &l, &r) {
                return Expr::Literal(folded);
            }
            Expr::Binary {
                op: *op,
                left: Box::new(l),
                right: Box::new(r),
            }
        }
        Expr::Prop { base, key } => Expr::Prop {
            base: Box::new(fold(base)),
            key: key.clone(),
        },
        Expr::List(es) => Expr::List(es.iter().map(fold).collect()),
        Expr::Map(entries) => {
            Expr::Map(entries.iter().map(|(k, v)| (k.clone(), fold(v))).collect())
        }
        Expr::FuncCall {
            name,
            distinct,
            args,
            star,
            span,
        } => Expr::FuncCall {
            name: name.clone(),
            distinct: *distinct,
            args: args.iter().map(fold).collect(),
            star: *star,
            span: *span,
        },
        Expr::IsNull {
            operand,
            is_not_null,
        } => {
            let inner = fold(operand);
            if let Expr::Literal(v) = &inner {
                return Expr::Literal(Value::Bool(matches!(v, Value::Null) != *is_not_null));
            }
            Expr::IsNull {
                operand: Box::new(inner),
                is_not_null: *is_not_null,
            }
        }
        other => other.clone(),
    }
}

fn fold_binary(op: BinaryOp, l: &Expr, r: &Expr) -> Option<Value> {
    match (l, r) {
        (Expr::Literal(Value::Int(a)), Expr::Literal(Value::Int(b))) => match op {
            BinaryOp::Add => a.checked_add(*b).map(Value::Int),
            BinaryOp::Sub => a.checked_sub(*b).map(Value::Int),
            BinaryOp::Mul => a.checked_mul(*b).map(Value::Int),
            BinaryOp::Div => a.checked_div(*b).map(Value::Int),
            BinaryOp::Mod => a.checked_rem(*b).map(Value::Int),
            BinaryOp::Eq => Some(Value::Bool(a == b)),
            BinaryOp::NotEq => Some(Value::Bool(a != b)),
            BinaryOp::Lt => Some(Value::Bool(a < b)),
            BinaryOp::Le => Some(Value::Bool(a <= b)),
            BinaryOp::Gt => Some(Value::Bool(a > b)),
            BinaryOp::Ge => Some(Value::Bool(a >= b)),
            _ => None,
        },
        (Expr::Literal(Value::Float(a)), Expr::Literal(Value::Float(b))) => match op {
            BinaryOp::Add => Some(Value::Float(a + b)),
            BinaryOp::Sub => Some(Value::Float(a - b)),
            BinaryOp::Mul => Some(Value::Float(a * b)),
            BinaryOp::Div => Some(Value::Float(a / b)),
            BinaryOp::Mod => Some(Value::Float(a % b)),
            _ => None,
        },
        (Expr::Literal(Value::Bool(a)), Expr::Literal(Value::Bool(b))) => match op {
            BinaryOp::And => Some(Value::Bool(*a && *b)),
            BinaryOp::Or => Some(Value::Bool(*a || *b)),
            BinaryOp::Xor => Some(Value::Bool(*a != *b)),
            BinaryOp::Eq => Some(Value::Bool(a == b)),
            BinaryOp::NotEq => Some(Value::Bool(a != b)),
            _ => None,
        },
        (Expr::Literal(Value::String(a)), Expr::Literal(Value::String(b))) => match op {
            BinaryOp::Add => {
                let mut s = String::with_capacity(a.len() + b.len());
                s.push_str(a);
                s.push_str(b);
                Some(Value::string(s))
            }
            BinaryOp::StartsWith => Some(Value::Bool(a.starts_with(b.as_ref()))),
            BinaryOp::EndsWith => Some(Value::Bool(a.ends_with(b.as_ref()))),
            BinaryOp::Contains => Some(Value::Bool(a.contains(b.as_ref()))),
            BinaryOp::Eq => Some(Value::Bool(a == b)),
            BinaryOp::NotEq => Some(Value::Bool(a != b)),
            _ => None,
        },
        _ => None,
    }
}
