//! ErgoQL semantic analysis and planning.
//!
//! [`prepare`] validates a parsed statement against the catalog, folds constants, chooses an
//! access path (hash-equality index seek or label scan), places each predicate at the earliest
//! operator that binds all of its variables, and returns a linear physical [`Plan`].

mod plan;

use std::collections::{HashMap, HashSet};

use ergo_index::IndexSet;
use ergo_parser::{
    BinaryOp, CreateIndex, ExecutionMode, Expr, NodePattern, Pattern, Query, RelationshipDirection,
    Statement, StatementBody, UnaryOp,
};
use ergo_storage::StorageBackend;
use ergocore::{ErgoError, LabelId, PropKeyId, Result, SourceSpan, Value};

pub use plan::{BExpr, Op, Plan, Slot, describe_op, op_estimate};

/// Heuristic average out-degree used to estimate `Expand` output cardinality.
pub const DEFAULT_AVG_DEGREE: f64 = 2.0;
/// Heuristic selectivity of a non-equality predicate.
pub const RANGE_SELECTIVITY: f64 = 0.33;
/// Heuristic selectivity of an equality predicate with no index statistics.
pub const EQUALITY_SELECTIVITY: f64 = 0.10;

/// Result of planning one statement.
#[derive(Debug, Clone, PartialEq)]
pub enum Prepared {
    /// A read query, ready for the executor.
    Query(Plan),
    /// Validated index DDL, ready for the catalog owner to apply.
    CreateIndex(CreateIndex),
}

/// Validates and plans `stmt` against `storage`'s catalog and the current `indexes`.
///
/// # Errors
/// Returns [`ErgoError::Semantic`] for unknown or repeated variables, duplicate output
/// aliases, invalid index DDL, and other static errors. Unknown labels and relationship
/// types do not error; they produce an empty plan, matching graph semantics.
pub fn prepare(
    stmt: &Statement,
    storage: &dyn StorageBackend,
    indexes: &IndexSet,
) -> Result<Prepared> {
    match &stmt.body {
        StatementBody::CreateIndex(ci) => {
            validate_create_index(ci)?;
            Ok(Prepared::CreateIndex(ci.clone()))
        }
        StatementBody::Query(q) => plan_query(stmt.mode, q, storage, indexes).map(Prepared::Query),
    }
}

fn semantic(message: impl Into<String>, span: Option<SourceSpan>) -> ErgoError {
    ErgoError::Semantic {
        message: message.into(),
        span,
    }
}

fn validate_create_index(ci: &CreateIndex) -> Result<()> {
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
}

impl Scope {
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
}

fn plan_query(
    mode: ExecutionMode,
    q: &Query,
    storage: &dyn StorageBackend,
    indexes: &IndexSet,
) -> Result<Plan> {
    let mut anon = 0usize;
    let mut fresh = |prefix: &str| {
        anon += 1;
        format!("__{prefix}{anon}")
    };

    // 1. Pattern: name every element and bind slots.
    let mut scope = Scope {
        vars: HashMap::new(),
        names: Vec::new(),
    };
    let (left, hop) = match &q.match_clause {
        Pattern::Node(n) => (n.clone(), None),
        Pattern::Hop { left, rel, right } => (left.clone(), Some((rel.clone(), right.clone()))),
    };
    let left_name = left.var.clone().unwrap_or_else(|| fresh("n"));
    let left_slot = scope.bind(&left_name, VarKind::Node, Some(left.span))?;
    debug_assert_eq!(left_slot, 0);

    let mut hop_info = None;
    if let Some((rel, right)) = &hop {
        let rel_name = rel.var.clone().unwrap_or_else(|| fresh("r"));
        let rel_slot = scope.bind(&rel_name, VarKind::Edge, Some(rel.span))?;
        let right_name = right.var.clone().unwrap_or_else(|| fresh("n"));
        let right_slot = scope.bind(&right_name, VarKind::Node, Some(right.span))?;
        hop_info = Some((rel_slot, right_slot, right_name, rel, right));
    }

    // 2. Conjuncts: WHERE (folded) plus inline property maps, all as equality/boolean terms.
    let mut conjuncts: Vec<Expr> = Vec::new();
    if let Some(w) = &q.where_clause {
        split_and(&fold(w), &mut conjuncts);
    }
    let mut inline: Vec<(String, &NodePattern)> = vec![(left_name.clone(), &left)];
    if let Some((_, _, right_name, _, right)) = &hop_info {
        inline.push((right_name.clone(), right));
    }
    for (name, node) in inline {
        for (key, value) in &node.props {
            let eq = Expr::Binary {
                op: BinaryOp::Eq,
                left: Box::new(Expr::Prop {
                    base: Box::new(Expr::Var {
                        name: name.clone(),
                        span: node.span,
                    }),
                    key: key.clone(),
                }),
                right: Box::new(fold(value)),
            };
            split_and(&eq, &mut conjuncts);
        }
    }

    // 3. Access path for the left node.
    let mut empty_reason: Option<String> = None;
    let label_id = match &left.label {
        Some(name) => match storage.label_id(name) {
            Some(id) => Some(id),
            None => {
                empty_reason = Some(format!("label '{name}' does not exist"));
                None
            }
        },
        None => None,
    };
    let access = if empty_reason.is_some() {
        Access::Empty
    } else {
        choose_access(&left_name, label_id, &conjuncts, storage, indexes)?
    };

    let mut est = match (label_id, &access) {
        (_, Access::Empty) => 0.0,
        (Some(l), _) => indexes.labels().count(l) as f64,
        (None, _) => storage.node_count()? as f64,
    };
    let mut ops: Vec<Op> = Vec::new();
    let mut bound_at: HashMap<Slot, usize> = HashMap::new();
    bound_at.insert(0, 0);
    match access {
        Access::Empty => ops.push(Op::Empty {
            reason: empty_reason.unwrap_or_else(|| "no matching data".to_owned()),
        }),
        Access::Scan => ops.push(Op::NodeScan {
            slot: 0,
            var: left_name.clone(),
            label: label_id,
            label_name: left.label.clone(),
            est,
        }),
        Access::Seek { index, keys } => {
            let label = label_id.unwrap_or(LabelId(0));
            est = indexes.equality_by_name(&index).map_or(est, |i| {
                let d = i.distinct_keys().max(1) as f64;
                (est / d).max(1.0)
            });
            ops.push(Op::IndexSeek {
                slot: 0,
                var: left_name.clone(),
                index,
                label,
                keys,
                est,
            });
        }
    }

    if let Some((rel_slot, right_slot, right_name, rel, right)) = &hop_info {
        let edge_type = match &rel.edge_type {
            Some(name) => match storage.rel_type_id(name) {
                Some(id) => Some(Some(id)),
                None => {
                    ops.clear();
                    ops.push(Op::Empty {
                        reason: format!("relationship type '{name}' does not exist"),
                    });
                    Some(None)
                }
            },
            None => Some(None),
        };
        let to_label = match &right.label {
            Some(name) => match storage.label_id(name) {
                Some(id) => Some(Some(id)),
                None => {
                    ops.clear();
                    ops.push(Op::Empty {
                        reason: format!("label '{name}' does not exist"),
                    });
                    Some(None)
                }
            },
            None => Some(None),
        };
        let (edge_type, to_label) = (edge_type.flatten(), to_label.flatten());
        let direction = match rel.direction {
            RelationshipDirection::Right => ergocore::Direction::Outgoing,
            RelationshipDirection::Left => ergocore::Direction::Incoming,
            RelationshipDirection::Undirected => ergocore::Direction::Both,
        };
        let is_empty = matches!(ops.first(), Some(Op::Empty { .. }));
        est = if is_empty {
            0.0
        } else {
            est * DEFAULT_AVG_DEGREE
        };
        bound_at.insert(*rel_slot, 1);
        bound_at.insert(*right_slot, 1);
        ops.push(Op::Expand {
            from: 0,
            to: *right_slot,
            rel: Some(*rel_slot),
            edge_type,
            rel_type_name: rel.edge_type.clone(),
            direction,
            to_label,
            to_label_name: right.label.clone(),
            to_var: right_name.clone(),
            est,
        });
    }

    // 4. Bind predicates and place each at the earliest operator that binds its variables.
    let mut after: HashMap<usize, Vec<BExpr>> = HashMap::new();
    for c in &conjuncts {
        let bound = bind(c, &scope, storage)?;
        let mut slots = Vec::new();
        collect_slots(&bound, &mut slots);
        let pos = slots
            .iter()
            .filter_map(|s| bound_at.get(s).copied())
            .max()
            .unwrap_or(0);
        after.entry(pos).or_default().push(bound);
    }
    let mut pipeline: Vec<Op> = Vec::new();
    let mut running = est;
    for (i, op) in ops.into_iter().enumerate() {
        pipeline.push(op);
        for pred in after.remove(&i).unwrap_or_default() {
            running *= predicate_selectivity(&pred);
            pipeline.push(Op::Filter {
                predicate: pred,
                est: running,
            });
        }
    }

    // 5. Projection, distinct, sort, paging.
    let ret = &q.return_clause;
    let mut seen_alias = HashSet::new();
    let mut exprs: Vec<BExpr> = Vec::new();
    let mut columns = Vec::new();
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
    let visible = exprs.len();

    let mut sort_keys: Vec<(usize, bool)> = Vec::new();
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
    if ret.distinct {
        pipeline.push(Op::Distinct);
        running *= 0.5;
    }
    if !sort_keys.is_empty() {
        pipeline.push(Op::Sort { keys: sort_keys });
    }
    if let Some(n) = ret.skip {
        pipeline.push(Op::Skip(n));
        running = (running - n as f64).max(0.0);
    }
    if let Some(n) = ret.limit {
        pipeline.push(Op::Limit(n));
        running = running.min(n as f64);
    }

    Ok(Plan {
        mode,
        ops: pipeline,
        slot_names: scope.names,
        columns,
        visible,
        est_rows: running,
    })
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

enum Access {
    Empty,
    Scan,
    Seek {
        index: String,
        keys: Vec<(PropKeyId, BExpr, String)>,
    },
}

/// Seek keys before binding: key ID, value expression, and key name.
type SeekKeys = Vec<(PropKeyId, Expr, String)>;

fn choose_access(
    source: &str,
    label: Option<LabelId>,
    conjuncts: &[Expr],
    storage: &dyn StorageBackend,
    indexes: &IndexSet,
) -> Result<Access> {
    let Some(label) = label else {
        return Ok(Access::Scan);
    };
    // Collect equality terms on the source node: key name -> (conjunct position, value expr).
    let mut eq: HashMap<String, (usize, Expr)> = HashMap::new();
    for (i, c) in conjuncts.iter().enumerate() {
        if let Some((key, value)) = source_equality(c, source) {
            eq.entry(key).or_insert((i, value));
        }
    }
    let mut best: Option<(usize, SeekKeys, String)> = None;
    for def in indexes.defs() {
        if def.label_id != label || def.property_names.is_empty() {
            continue;
        }
        if !matches!(
            def.kind,
            ergocore::IndexKind::Hash | ergocore::IndexKind::BTree | ergocore::IndexKind::Composite
        ) {
            continue;
        }
        if !def.property_names.iter().all(|n| eq.contains_key(n)) {
            continue;
        }
        let mut keys = Vec::new();
        let mut ok = true;
        for (name, key_id) in def.property_names.iter().zip(&def.property_keys) {
            let (_, value) = &eq[name];
            // Use the interned key from the index definition so lookups match stored keys.
            if storage.prop_key_id(name) != Some(*key_id) {
                ok = false;
                break;
            }
            keys.push((*key_id, value.clone(), name.clone()));
        }
        if !ok {
            continue;
        }
        let width = keys.len();
        if best.as_ref().is_none_or(|b| width > b.0) {
            best = Some((width, keys, def.name.clone()));
        }
    }
    let Some((_, keys, index)) = best else {
        return Ok(Access::Scan);
    };
    let mut seek_keys = Vec::new();
    for (key_id, value_expr, name) in keys {
        seek_keys.push((key_id, bind_const(&value_expr, storage)?, name));
    }
    Ok(Access::Seek {
        index,
        keys: seek_keys,
    })
}

/// Recognizes `source.key = value` (either side) where `value` references no variables.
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

/// Structural equality that ignores source spans, so the same expression written in two clauses
/// is recognized as one.
fn same_expr(a: &Expr, b: &Expr) -> bool {
    match (a, b) {
        (Expr::Literal(x), Expr::Literal(y)) => x == y,
        (Expr::Param(x), Expr::Param(y)) => x == y,
        (Expr::Var { name: x, .. }, Expr::Var { name: y, .. }) => x == y,
        (Expr::Prop { base: bx, key: kx }, Expr::Prop { base: by, key: ky }) => {
            kx == ky && same_expr(bx, by)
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
        Expr::Unary { operand, .. } | Expr::IsNull { operand, .. } => has_var(operand),
        Expr::Binary { left, right, .. } => has_var(left) || has_var(right),
    }
}

fn bind_const(e: &Expr, storage: &dyn StorageBackend) -> Result<BExpr> {
    let scope = Scope {
        vars: HashMap::new(),
        names: Vec::new(),
    };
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

/// Binds an expression against the scope, resolving variables to slots.
fn bind(e: &Expr, scope: &Scope, storage: &dyn StorageBackend) -> Result<BExpr> {
    Ok(match e {
        Expr::Literal(v) => BExpr::Const(v.clone()),
        Expr::Param(name) => BExpr::Param(name.clone()),
        Expr::Var { name, span } => match scope.vars.get(name) {
            Some((slot, VarKind::Node)) => BExpr::Node(*slot),
            Some((slot, VarKind::Edge)) => BExpr::Edge(*slot),
            None => return Err(semantic(format!("unknown variable '{name}'"), Some(*span))),
        },
        Expr::Prop { base, key } => {
            let Expr::Var { name, span } = base.as_ref() else {
                return Err(semantic("property access requires a variable", None));
            };
            let slot = match scope.vars.get(name) {
                Some((slot, _)) => *slot,
                None => return Err(semantic(format!("unknown variable '{name}'"), Some(*span))),
            };
            BExpr::Prop {
                slot,
                key: storage.prop_key_id(key),
                name: key.clone(),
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

/// Constant folding for literal integer arithmetic and comparisons, plus boolean literals.
/// Operations that would overflow, divide by zero, or mix types are left for execution.
#[must_use]
pub fn fold(e: &Expr) -> Expr {
    match e {
        Expr::Unary { op, operand } => {
            let inner = fold(operand);
            if let (UnaryOp::Neg, Expr::Literal(Value::Int(n))) = (op, &inner)
                && let Some(v) = n.checked_neg()
            {
                return Expr::Literal(Value::Int(v));
            }
            Expr::Unary {
                op: *op,
                operand: Box::new(inner),
            }
        }
        Expr::Binary { op, left, right } => {
            let (l, r) = (fold(left), fold(right));
            if let (Expr::Literal(Value::Int(a)), Expr::Literal(Value::Int(b))) = (&l, &r) {
                let folded = match op {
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
                };
                if let Some(v) = folded {
                    return Expr::Literal(v);
                }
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
        Expr::IsNull {
            operand,
            is_not_null,
        } => Expr::IsNull {
            operand: Box::new(fold(operand)),
            is_not_null: *is_not_null,
        },
        other => other.clone(),
    }
}