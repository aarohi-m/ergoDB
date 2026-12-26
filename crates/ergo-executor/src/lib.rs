
mod eval;

use std::cell::Cell;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::time::Instant;

use ergo_index::IndexSet;
use ergo_planner::{BExpr, Op, Plan};
use ergo_storage::StorageBackend;
use ergocore::{
    DEFAULT_MAX_QUERY_MEMORY_BYTES, Direction, EdgeRecord, ErgoError, NodeId, NodeRecord,
    PropKeyId, Result, Value,
};

pub use eval::{edge_value, eval, node_value};

/// A row cell: an unbound slot, a bound entity, or a projected value.
#[derive(Debug, Clone)]
pub enum Bound {
    /// Slot not yet bound.
    Unbound,
    /// Bound node.
    Node(Box<NodeRecord>),
    /// Bound relationship.
    Edge(Box<EdgeRecord>),
    /// Projected value.
    Val(Value),
}

/// One row of slot cells.
pub type Row = Vec<Bound>;

type RowIter<'a> = Box<dyn Iterator<Item = Result<Row>> + 'a>;

/// Cooperative cancellation flag shared between a query and its caller.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    /// Creates an un-cancelled token.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests cancellation. Running queries stop at their next pull.
    pub fn cancel(&self) {
        self.0.store(true, AtomicOrdering::SeqCst);
    }

    /// Returns `true` once cancellation has been requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(AtomicOrdering::SeqCst)
    }
}

/// Execution options.
#[derive(Debug, Clone)]
pub struct ExecOptions {
    /// Values for `$param` references.
    pub params: BTreeMap<String, Value>,
    /// Cancellation token.
    pub cancel: CancelToken,
    /// Approximate memory budget for materialized rows.
    pub max_memory_bytes: usize,
}

impl Default for ExecOptions {
    fn default() -> Self {
        Self {
            params: BTreeMap::new(),
            cancel: CancelToken::new(),
            max_memory_bytes: DEFAULT_MAX_QUERY_MEMORY_BYTES,
        }
    }
}

/// Per-operator metrics collected by `PROFILE`.
#[derive(Debug, Clone, PartialEq)]
pub struct OpProfile {
    /// Operator description.
    pub operator: String,
    /// Planner estimate, if any.
    pub est_rows: Option<f64>,
    /// Rows this operator emitted.
    pub rows: u64,
    /// Inclusive wall-clock time in microseconds.
    pub elapsed_us: u64,
}

/// Result of executing a query.
#[derive(Debug, Clone, PartialEq)]
pub struct QueryResult {
    /// Returned column names.
    pub columns: Vec<String>,
    /// Returned rows (empty for `EXPLAIN`).
    pub rows: Vec<Vec<Value>>,
    /// Rendered plan tree.
    pub plan: String,
    /// Per-operator metrics, present only for `PROFILE`.
    pub profile: Option<Vec<OpProfile>>,
}

/// Shared execution context for operator stages.
pub struct Ctx<'a> {
    storage: &'a dyn StorageBackend,
    indexes: &'a IndexSet,
    params: &'a BTreeMap<String, Value>,
    budget: usize,
}

impl Ctx<'_> {
    fn eval_ctx(&self) -> eval::EvalCtx<'_> {
        eval::EvalCtx {
            storage: self.storage,
            params: self.params,
        }
    }
}

/// Executes `plan` against `storage` using `indexes` for seeks.
///
/// `EXPLAIN` returns the rendered plan without running it. `PROFILE` runs the query and
/// returns metrics. Callers must keep `indexes` in step with storage; see [`IndexSet`].
///
/// # Errors
/// Returns [`ErgoError::InvalidInput`] for missing parameters, [`ErgoError::Cancelled`] when
/// cancelled, [`ErgoError::CapacityExceeded`] when the memory budget is exceeded, and
/// evaluation errors such as type mismatches and division by zero.
pub fn execute(
    plan: &Plan,
    storage: &dyn StorageBackend,
    indexes: &IndexSet,
    opts: &ExecOptions,
) -> Result<QueryResult> {
    for name in required_params(plan) {
        if !opts.params.contains_key(&name) {
            return Err(ErgoError::InvalidInput(format!(
                "missing parameter ${name}"
            )));
        }
    }
    let rendered = plan.render();
    if plan.mode == ergo_parser::ExecutionMode::Explain {
        return Ok(QueryResult {
            columns: plan.columns.clone(),
            rows: Vec::new(),
            plan: rendered,
            profile: None,
        });
    }

    let stats: Vec<StageStats> = plan.ops.iter().map(|_| StageStats::default()).collect();
    let ctx = Ctx {
        storage,
        indexes,
        params: &opts.params,
        budget: opts.max_memory_bytes,
    };
    let seed: RowIter<'_> = Box::new(std::iter::once(Ok(vec![
        Bound::Unbound;
        plan.slot_names.len()
    ])));
    let mut it: RowIter<'_> = seed;
    for (op, stat) in plan.ops.iter().zip(&stats) {
        let stage = stage(op, it, &ctx)?;
        it = Box::new(Timed {
            inner: stage,
            stats: stat,
            cancel: opts.cancel.clone(),
        });
    }

    let mut rows = Vec::new();
    let mut used = 0usize;
    for item in it {
        let row = item?;
        let mut out = Vec::with_capacity(plan.visible);
        for cell in row.iter().take(plan.visible) {
            out.push(match cell {
                Bound::Val(v) => v.clone(),
                _ => Value::Null,
            });
        }
        used = used.saturating_add(out.iter().map(Value::approx_size_bytes).sum::<usize>());
        if used > opts.max_memory_bytes {
            return Err(ErgoError::CapacityExceeded(
                "query result exceeds memory budget".into(),
            ));
        }
        rows.push(out);
    }

    let profile = (plan.mode == ergo_parser::ExecutionMode::Profile).then(|| {
        plan.ops
            .iter()
            .zip(&stats)
            .map(|(op, s)| OpProfile {
                operator: ergo_planner::describe_op(op),
                est_rows: ergo_planner::op_estimate(op),
                rows: s.rows.get(),
                elapsed_us: s.nanos.get() / 1_000,
            })
            .collect()
    });

    Ok(QueryResult {
        columns: plan.columns.clone(),
        rows,
        plan: rendered,
        profile,
    })
}

#[derive(Default)]
struct StageStats {
    rows: Cell<u64>,
    nanos: Cell<u64>,
}

struct Timed<'a> {
    inner: RowIter<'a>,
    stats: &'a StageStats,
    cancel: CancelToken,
}

impl Iterator for Timed<'_> {
    type Item = Result<Row>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.cancel.is_cancelled() {
            return Some(Err(ErgoError::Cancelled));
        }
        let start = Instant::now();
        let item = self.inner.next();
        let elapsed = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.stats
            .nanos
            .set(self.stats.nanos.get().saturating_add(elapsed));
        if matches!(item, Some(Ok(_))) {
            self.stats.rows.set(self.stats.rows.get() + 1);
        }
        item
    }
}

fn stage<'a>(op: &'a Op, input: RowIter<'a>, ctx: &'a Ctx<'a>) -> Result<RowIter<'a>> {
    Ok(match op {
        Op::Empty { .. } => Box::new(std::iter::empty()),
        Op::NodeScan { slot, label, .. } => {
            let slot = *slot;
            let label = *label;
            fan_out(input, move |row| {
                let mut out = Vec::new();
                for id in ctx.storage.all_node_ids()? {
                    let Some(node) = ctx.storage.get_node(id)? else {
                        continue;
                    };
                    if label.is_some_and(|l| !node.labels.contains(&l)) {
                        continue;
                    }
                    let mut r = row.clone();
                    r[slot] = Bound::Node(Box::new(node));
                    out.push(r);
                }
                Ok(out)
            })
        }
        Op::IndexSeek {
            slot,
            label,
            index,
            keys,
            ..
        } => {
            let slot = *slot;
            let label = *label;
            fan_out(input, move |row| {
                let mut out = Vec::new();
                for id in index_candidates(ctx, &row, index, keys)? {
                    let Some(node) = ctx.storage.get_node(id)? else {
                        continue;
                    };
                    if !node.labels.contains(&label) {
                        continue;
                    }
                    let mut r = row.clone();
                    r[slot] = Bound::Node(Box::new(node));
                    out.push(r);
                }
                Ok(out)
            })
        }
        Op::Expand {
            from,
            to,
            rel,
            edge_type,
            direction,
            to_label,
            ..
        } => {
            let (from, to, rel, edge_type, direction, to_label) =
                (*from, *to, *rel, *edge_type, *direction, *to_label);
            fan_out(input, move |row| {
                let Some(Bound::Node(origin)) = row.get(from) else {
                    return Ok(Vec::new());
                };
                let origin_id = origin.id;
                let mut out = Vec::new();
                for edge in ctx
                    .storage
                    .incident_edges(origin_id, direction, edge_type)?
                {
                    let other = match direction {
                        Direction::Outgoing => edge.dst,
                        Direction::Incoming => edge.src,
                        Direction::Both => {
                            if edge.src == origin_id {
                                edge.dst
                            } else {
                                edge.src
                            }
                        }
                    };
                    let Some(node) = ctx.storage.get_node(other)? else {
                        continue;
                    };
                    if to_label.is_some_and(|l| !node.labels.contains(&l)) {
                        continue;
                    }
                    let mut r = row.clone();
                    r[to] = Bound::Node(Box::new(node));
                    if let Some(rs) = rel {
                        r[rs] = Bound::Edge(Box::new(edge.clone()));
                    }
                    out.push(r);
                }
                Ok(out)
            })
        }
        Op::Filter { predicate, .. } => Box::new(input.filter_map(move |item| match item {
            Err(e) => Some(Err(e)),
            Ok(row) => match eval(predicate, &row, &ctx.eval_ctx()).and_then(|v| eval::tri(&v)) {
                Ok(Some(true)) => Some(Ok(row)),
                Ok(_) => None,
                Err(e) => Some(Err(e)),
            },
        })),
        Op::Project { exprs, .. } => Box::new(input.map(move |item| {
            let row = item?;
            let mut out = Vec::with_capacity(exprs.len());
            for e in exprs {
                out.push(Bound::Val(eval(e, &row, &ctx.eval_ctx())?));
            }
            Ok(out)
        })),
        Op::Distinct => {
            let rows = materialize(input, ctx.budget)?;
            let mut seen: HashSet<Vec<Value>> = HashSet::new();
            let mut out = Vec::new();
            for row in rows {
                let key = values_of(&row);
                if seen.insert(key) {
                    out.push(Ok(row));
                }
            }
            Box::new(out.into_iter())
        }
        Op::Sort { keys } => {
            let mut rows = materialize(input, ctx.budget)?;
            rows.sort_by(|a, b| {
                for (col, desc) in keys {
                    let ord = cmp_cells(cell_value(a, *col), cell_value(b, *col));
                    let ord = if *desc { ord.reverse() } else { ord };
                    if ord != Ordering::Equal {
                        return ord;
                    }
                }
                Ordering::Equal
            });
            Box::new(rows.into_iter().map(Ok))
        }
        Op::Skip(n) => Box::new(input.skip(usize::try_from(*n).unwrap_or(usize::MAX))),
        Op::Limit(n) => Box::new(input.take(usize::try_from(*n).unwrap_or(usize::MAX))),
    })
}

/// Expands each input row into zero or more output rows.
fn fan_out<'a>(input: RowIter<'a>, f: impl Fn(Row) -> Result<Vec<Row>> + 'a) -> RowIter<'a> {
    Box::new(input.flat_map(move |item| -> RowIter<'a> {
        match item.and_then(&f) {
            Ok(rows) => Box::new(rows.into_iter().map(Ok)),
            Err(e) => Box::new(std::iter::once(Err(e))),
        }
    }))
}

fn materialize(input: RowIter<'_>, budget: usize) -> Result<Vec<Row>> {
    let mut rows = Vec::new();
    let mut used = 0usize;
    for item in input {
        let row = item?;
        used = used.saturating_add(row_bytes(&row));
        if used > budget {
            return Err(ErgoError::CapacityExceeded(
                "blocking operator exceeds query memory budget".into(),
            ));
        }
        rows.push(row);
    }
    Ok(rows)
}

fn row_bytes(row: &Row) -> usize {
    row.iter()
        .map(|c| match c {
            Bound::Unbound => 8,
            Bound::Node(n) => {
                64 + n
                    .properties
                    .values()
                    .map(Value::approx_size_bytes)
                    .sum::<usize>()
            }
            Bound::Edge(e) => {
                64 + e
                    .properties
                    .values()
                    .map(Value::approx_size_bytes)
                    .sum::<usize>()
            }
            Bound::Val(v) => v.approx_size_bytes(),
        })
        .sum()
}

fn values_of(row: &Row) -> Vec<Value> {
    row.iter().map(cell_value_owned).collect()
}

fn cell_value(row: &Row, col: usize) -> Value {
    row.get(col).map_or(Value::Null, cell_value_owned)
}

fn cell_value_owned(c: &Bound) -> Value {
    match c {
        Bound::Val(v) => v.clone(),
        _ => Value::Null,
    }
}

/// Ascending order with `NULL` sorting last. Callers reverse for descending order.
fn cmp_cells(a: Value, b: Value) -> Ordering {
    match (matches!(a, Value::Null), matches!(b, Value::Null)) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => a.total_cmp(&b),
    }
}

/// Candidate node IDs for an index seek. Falls back to a full ID list when the index is missing.
///
/// Numeric keys are matched across `Int` and `Float` so the seek agrees with the `=` operator;
/// the planner keeps the equality predicate as a filter, so results stay exact.
fn index_candidates(
    ctx: &Ctx<'_>,
    row: &Row,
    index: &str,
    keys: &[(PropKeyId, BExpr, String)],
) -> Result<Vec<NodeId>> {
    let ectx = ctx.eval_ctx();
    let mut values = Vec::with_capacity(keys.len());
    for (_, expr, _) in keys {
        let v = eval(expr, row, &ectx)?;
        if matches!(v, Value::Null) {
            return Ok(Vec::new());
        }
        values.push(v);
    }
    let Some(eq) = ctx.indexes.equality_by_name(index) else {
        return ctx.storage.all_node_ids();
    };
    let mut combos: Vec<Vec<Value>> = vec![Vec::new()];
    for v in values {
        let mut alts = vec![v.clone()];
        if let Some(alt) = numeric_equivalent(&v) {
            alts.push(alt);
        }
        let mut next = Vec::new();
        for c in &combos {
            for a in &alts {
                let mut n = c.clone();
                n.push(a.clone());
                next.push(n);
            }
        }
        combos = next;
    }
    let mut found = BTreeSet::new();
    for key in &combos {
        found.extend(eq.lookup(key));
    }
    Ok(found.into_iter().collect())
}

/// The exact cross-type numeric counterpart of a value, if one exists.
fn numeric_equivalent(v: &Value) -> Option<Value> {
    const EXACT: f64 = 9_007_199_254_740_992.0; // 2^53: every integer below this is exact in f64
    match v {
        Value::Int(n) if (n.unsigned_abs() as f64) < EXACT => Some(Value::Float(*n as f64)),
        Value::Float(f) if f.is_finite() && f.fract() == 0.0 && f.abs() < EXACT => {
            Some(Value::Int(*f as i64))
        }
        _ => None,
    }
}

/// Collects every parameter name referenced by the plan.
fn required_params(plan: &Plan) -> Vec<String> {
    let mut names = BTreeSet::new();
    for op in &plan.ops {
        match op {
            Op::Filter { predicate, .. } => param_names(predicate, &mut names),
            Op::Project { exprs, .. } => exprs.iter().for_each(|e| param_names(e, &mut names)),
            Op::IndexSeek { keys, .. } => {
                keys.iter().for_each(|(_, e, _)| param_names(e, &mut names))
            }
            _ => {}
        }
    }
    names.into_iter().collect()
}

fn param_names(e: &BExpr, out: &mut BTreeSet<String>) {
    match e {
        BExpr::Param(n) => {
            out.insert(n.clone());
        }
        BExpr::Unary { operand, .. } | BExpr::IsNull { operand, .. } => param_names(operand, out),
        BExpr::Binary { left, right, .. } => {
            param_names(left, out);
            param_names(right, out);
        }
        _ => {}
    }
}
