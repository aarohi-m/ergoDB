//! Pull-based ErgoQL execution engine with 3-valued logic, mutations, aggregations,
//! cooperative cancellation, memory budgets, and real `PROFILE` counters.

mod eval;

use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::ops::Bound as RangeBound;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::time::Instant;

use ergo_core::{
    DEFAULT_MAX_QUERY_MEMORY_BYTES, DeleteMode, Direction, EdgeId, EdgePatch, EdgeRecord,
    ErgoError, NodeId, NodePatch, NodeRecord, PropKeyId, Result, TxnId, Value,
};
use ergo_index::IndexSet;
use ergo_planner::{AggKind, AggSpec, BExpr, CreateEdgeSpec, CreateNodeSpec, Op, Plan, Slot};
use ergo_storage::StorageBackend;

pub use eval::{edge_value, eval, node_value};

/// A row cell: an unbound slot, a bound entity, or a projected value.
#[derive(Debug, Clone)]
pub enum Bound {
    /// Slot not yet bound (or `NULL` from an unmatched `OPTIONAL MATCH`).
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

    /// Requests cancellation. Running queries stop at their next pull or inner loop step.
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
    /// Transaction identifier stamped onto mutations.
    pub txn_id: TxnId,
}

impl Default for ExecOptions {
    fn default() -> Self {
        Self {
            params: BTreeMap::new(),
            cancel: CancelToken::new(),
            max_memory_bytes: DEFAULT_MAX_QUERY_MEMORY_BYTES,
            txn_id: TxnId(1),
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
    /// Storage record lookups performed by this operator.
    pub storage_accesses: u64,
    /// Secondary index name used by this operator, if any.
    pub index_used: Option<String>,
}

/// Result of executing a query.
#[derive(Debug, Clone, PartialEq)]
pub struct QueryResult {
    /// Returned column names.
    pub columns: Vec<String>,
    /// Returned rows (empty for `EXPLAIN` or write queries without `RETURN`).
    pub rows: Vec<Vec<Value>>,
    /// Rendered plan tree.
    pub plan: String,
    /// Per-operator metrics, present only for `PROFILE`.
    pub profile: Option<Vec<OpProfile>>,
}

struct ExecCtx<'a> {
    storage: &'a dyn StorageBackend,
    indexes: &'a IndexSet,
    params: &'a BTreeMap<String, Value>,
    budget: usize,
    cancel: &'a CancelToken,
}

impl ExecCtx<'_> {
    fn eval_ctx(&self) -> eval::EvalCtx<'_> {
        eval::EvalCtx {
            storage: self.storage,
            params: self.params,
        }
    }
}

#[derive(Default)]
struct StageStats {
    rows: Cell<u64>,
    nanos: Cell<u64>,
    accesses: Cell<u64>,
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

/// Executes a read-only `plan` against `storage` using `indexes` for seeks.
///
/// `EXPLAIN` returns the rendered plan without running it or requiring parameter values.
/// `PROFILE` runs the query and returns real per-operator metrics.
///
/// # Errors
/// Returns [`ErgoError::InvalidInput`] for missing parameters or write plans passed to this
/// read-only entry point, [`ErgoError::Cancelled`] when cancelled, and
/// [`ErgoError::CapacityExceeded`] when the memory budget is exceeded.
pub fn execute(
    plan: &Plan,
    storage: &dyn StorageBackend,
    indexes: &IndexSet,
    opts: &ExecOptions,
) -> Result<QueryResult> {
    let rendered = plan.render();
    if plan.mode == ergo_parser::ExecutionMode::Explain {
        return Ok(QueryResult {
            columns: plan.columns.clone(),
            rows: Vec::new(),
            plan: rendered,
            profile: None,
        });
    }
    if plan.is_write {
        return Err(ErgoError::ReadOnly);
    }
    for name in required_params(plan) {
        if !opts.params.contains_key(&name) {
            return Err(ErgoError::InvalidInput(format!(
                "missing parameter ${name}"
            )));
        }
    }

    let stats: Vec<StageStats> = plan.ops.iter().map(|_| StageStats::default()).collect();
    let ctx = ExecCtx {
        storage,
        indexes,
        params: &opts.params,
        budget: opts.max_memory_bytes,
        cancel: &opts.cancel,
    };

    let seed: RowIter<'_> = Box::new(std::iter::once(Ok(vec![
        Bound::Unbound;
        plan.slot_names.len()
    ])));
    let mut it: RowIter<'_> = seed;
    for (op, stat) in plan.ops.iter().zip(&stats) {
        let stage_it = stage(op, it, &ctx, stat)?;
        it = Box::new(Timed {
            inner: stage_it,
            stats: stat,
            cancel: opts.cancel.clone(),
        });
    }

    collect_result(plan, rendered, it, &stats, opts.max_memory_bytes)
}

/// Executes a read or write `plan`, updating `storage` and keeping `indexes` synchronized.
///
/// Write operators run eagerly against a materialized input batch (avoiding Halloween-problem
/// anomalies where a mutation feeds back into an active scan on the same storage).
///
/// # Errors
/// Propagates storage, constraint, parameter, cancellation, and budget errors.
pub fn execute_mut(
    plan: &Plan,
    storage: &dyn StorageBackend,
    indexes: &mut IndexSet,
    opts: &ExecOptions,
) -> Result<QueryResult> {
    if !plan.is_write || plan.mode == ergo_parser::ExecutionMode::Explain {
        return execute(plan, storage, indexes, opts);
    }
    if storage.is_read_only() {
        return Err(ErgoError::ReadOnly);
    }
    for name in required_params(plan) {
        if !opts.params.contains_key(&name) {
            return Err(ErgoError::InvalidInput(format!(
                "missing parameter ${name}"
            )));
        }
    }

    let rendered = plan.render();
    let stats: Vec<StageStats> = plan.ops.iter().map(|_| StageStats::default()).collect();
    let mut rows: Vec<Row> = vec![vec![Bound::Unbound; plan.slot_names.len()]];
    let mut deleted_nodes: HashSet<NodeId> = HashSet::new();
    let mut deleted_edges: HashSet<EdgeId> = HashSet::new();

    for (op, stat) in plan.ops.iter().zip(&stats) {
        if opts.cancel.is_cancelled() {
            return Err(ErgoError::Cancelled);
        }
        let start = Instant::now();
        rows = match op {
            Op::CreateNode(spec) => apply_create_node(
                spec,
                rows,
                storage,
                indexes,
                &opts.params,
                opts.txn_id,
                stat,
            )?,
            Op::CreateEdge(spec) => apply_create_edge(
                spec,
                rows,
                storage,
                indexes,
                &opts.params,
                opts.txn_id,
                stat,
            )?,
            Op::SetProp { slot, key, value } => apply_set_prop(
                *slot,
                key,
                value,
                rows,
                storage,
                indexes,
                &opts.params,
                stat,
            )?,
            Op::RemoveProp { slot, key } => {
                apply_remove_prop(*slot, key, rows, storage, indexes, stat)?
            }
            Op::Delete { slots, detach } => apply_delete(
                slots,
                *detach,
                rows,
                storage,
                indexes,
                &mut deleted_nodes,
                &mut deleted_edges,
                stat,
            )?,
            read_op => {
                let ctx = ExecCtx {
                    storage,
                    indexes,
                    params: &opts.params,
                    budget: opts.max_memory_bytes,
                    cancel: &opts.cancel,
                };
                let seed: RowIter<'_> = Box::new(rows.into_iter().map(Ok));
                let out_it = stage(read_op, seed, &ctx, stat)?;
                materialize(out_it, opts.max_memory_bytes, &opts.cancel)?
            }
        };
        let elapsed = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
        stat.nanos.set(stat.nanos.get().saturating_add(elapsed));
        stat.rows.set(rows.len() as u64);
    }

    let mut out_rows = Vec::with_capacity(rows.len());
    let mut used = 0usize;
    for row in rows {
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
        out_rows.push(out);
    }

    let profile =
        (plan.mode == ergo_parser::ExecutionMode::Profile).then(|| build_profile(plan, &stats));

    Ok(QueryResult {
        columns: plan.columns.clone(),
        rows: out_rows,
        plan: rendered,
        profile,
    })
}

fn collect_result(
    plan: &Plan,
    rendered: String,
    it: RowIter<'_>,
    stats: &[StageStats],
    budget: usize,
) -> Result<QueryResult> {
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
        if used > budget {
            return Err(ErgoError::CapacityExceeded(
                "query result exceeds memory budget".into(),
            ));
        }
        rows.push(out);
    }

    let profile =
        (plan.mode == ergo_parser::ExecutionMode::Profile).then(|| build_profile(plan, stats));

    Ok(QueryResult {
        columns: plan.columns.clone(),
        rows,
        plan: rendered,
        profile,
    })
}

fn build_profile(plan: &Plan, stats: &[StageStats]) -> Vec<OpProfile> {
    plan.ops
        .iter()
        .zip(stats)
        .map(|(op, s)| OpProfile {
            operator: ergo_planner::describe_op(op),
            est_rows: ergo_planner::op_estimate(op),
            rows: s.rows.get(),
            elapsed_us: s.nanos.get() / 1_000,
            storage_accesses: s.accesses.get(),
            index_used: ergo_planner::op_index_used(op).map(str::to_owned),
        })
        .collect()
}

fn bump_access(stat: &StageStats) {
    stat.accesses.set(stat.accesses.get() + 1);
}

fn stage<'a>(
    op: &'a Op,
    input: RowIter<'a>,
    ctx: &'a ExecCtx<'a>,
    stat: &'a StageStats,
) -> Result<RowIter<'a>> {
    Ok(match op {
        Op::Empty { .. } => Box::new(std::iter::empty()),
        Op::NodeScan { slot, labels, .. } => {
            let slot = *slot;
            let labels = labels.clone();
            fan_out(input, move |row| {
                let ids = match labels.first() {
                    Some(primary) => ctx.indexes.labels().nodes(*primary),
                    None => ctx.storage.all_node_ids()?,
                };
                let mut out = Vec::new();
                for id in ids {
                    if ctx.cancel.is_cancelled() {
                        return Err(ErgoError::Cancelled);
                    }
                    bump_access(stat);
                    let Some(node) = ctx.storage.get_node(id)? else {
                        continue;
                    };
                    if !labels.iter().all(|l| node.labels.contains(l)) {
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
            labels,
            index,
            keys,
            ..
        } => {
            let slot = *slot;
            let labels = labels.clone();
            fan_out(input, move |row| {
                let mut out = Vec::new();
                for id in index_candidates(ctx, &row, index, keys)? {
                    if ctx.cancel.is_cancelled() {
                        return Err(ErgoError::Cancelled);
                    }
                    bump_access(stat);
                    let Some(node) = ctx.storage.get_node(id)? else {
                        continue;
                    };
                    if !labels.iter().all(|l| node.labels.contains(l)) {
                        continue;
                    }
                    let mut r = row.clone();
                    r[slot] = Bound::Node(Box::new(node));
                    out.push(r);
                }
                Ok(out)
            })
        }
        Op::RangeSeek {
            slot,
            labels,
            index,
            lower,
            upper,
            ..
        } => {
            let slot = *slot;
            let labels = labels.clone();
            fan_out(input, move |row| {
                let ids = range_candidates(ctx, &row, index, lower.as_ref(), upper.as_ref())?;
                let mut out = Vec::new();
                for id in ids {
                    if ctx.cancel.is_cancelled() {
                        return Err(ErgoError::Cancelled);
                    }
                    bump_access(stat);
                    let Some(node) = ctx.storage.get_node(id)? else {
                        continue;
                    };
                    if !labels.iter().all(|l| node.labels.contains(l)) {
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
            to_labels,
            ..
        } => {
            let (from, to, rel, edge_type, direction) = (*from, *to, *rel, *edge_type, *direction);
            let to_labels = to_labels.clone();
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
                    if ctx.cancel.is_cancelled() {
                        return Err(ErgoError::Cancelled);
                    }
                    let other = other_endpoint(&edge, origin_id, direction);
                    bump_access(stat);
                    let Some(node) = ctx.storage.get_node(other)? else {
                        continue;
                    };
                    if !to_labels.iter().all(|l| node.labels.contains(l)) {
                        continue;
                    }
                    let mut r = row.clone();
                    r[to] = Bound::Node(Box::new(node));
                    if let Some(rs) = rel {
                        r[rs] = Bound::Edge(Box::new(edge));
                    }
                    out.push(r);
                }
                Ok(out)
            })
        }
        Op::VarLenExpand {
            from,
            to,
            edge_type,
            direction,
            min_hops,
            max_hops,
            to_labels,
            ..
        } => {
            let (from, to, edge_type, direction, min_hops, max_hops) =
                (*from, *to, *edge_type, *direction, *min_hops, *max_hops);
            let to_labels = to_labels.clone();
            fan_out(input, move |row| {
                let Some(Bound::Node(origin)) = row.get(from) else {
                    return Ok(Vec::new());
                };
                let origin_id = origin.id;
                let mut visited: HashSet<NodeId> = HashSet::new();
                let mut queue: VecDeque<(NodeId, u64)> = VecDeque::new();
                visited.insert(origin_id);
                queue.push_back((origin_id, 0));

                let mut out = Vec::new();
                while let Some((curr, dist)) = queue.pop_front() {
                    if ctx.cancel.is_cancelled() {
                        return Err(ErgoError::Cancelled);
                    }
                    if dist >= min_hops && dist <= max_hops {
                        bump_access(stat);
                        if let Some(node) = ctx.storage.get_node(curr)?
                            && to_labels.iter().all(|l| node.labels.contains(l))
                        {
                            let mut r = row.clone();
                            r[to] = Bound::Node(Box::new(node));
                            out.push(r);
                        }
                    }
                    if dist == max_hops {
                        continue;
                    }
                    for edge in ctx.storage.incident_edges(curr, direction, edge_type)? {
                        let next = other_endpoint(&edge, curr, direction);
                        if visited.insert(next) {
                            queue.push_back((next, dist + 1));
                        }
                    }
                }
                Ok(out)
            })
        }
        Op::Optional {
            steps,
            optional_slots,
        } => {
            let steps = steps.clone();
            let optional_slots = optional_slots.clone();
            let dummy_stats: Vec<StageStats> =
                steps.iter().map(|_| StageStats::default()).collect();
            let dummy_stats = RefCell::new(dummy_stats);
            fan_out(input, move |row| {
                let stats_ref = dummy_stats.borrow();
                let mut sub_it: RowIter<'_> = Box::new(std::iter::once(Ok(row.clone())));
                for (sub_op, st) in steps.iter().zip(stats_ref.iter()) {
                    let s = stage(sub_op, sub_it, ctx, st)?;
                    sub_it = s;
                }
                let matched = materialize(sub_it, ctx.budget, ctx.cancel)?;
                if matched.is_empty() {
                    let mut fallback = row;
                    for slot in &optional_slots {
                        if let Some(cell) = fallback.get_mut(*slot) {
                            *cell = Bound::Unbound;
                        }
                    }
                    Ok(vec![fallback])
                } else {
                    Ok(matched)
                }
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
        Op::Aggregate {
            group_by,
            aggs,
            output_order,
        } => {
            let rows = materialize(input, ctx.budget, ctx.cancel)?;
            let out = eval_aggregate(&rows, group_by, aggs, output_order, &ctx.eval_ctx())?;
            Box::new(out.into_iter().map(Ok))
        }
        Op::Project { exprs, .. } => Box::new(input.map(move |item| {
            let row = item?;
            let mut out = Vec::with_capacity(exprs.len());
            for e in exprs {
                out.push(Bound::Val(eval(e, &row, &ctx.eval_ctx())?));
            }
            Ok(out)
        })),
        Op::Distinct => {
            let rows = materialize(input, ctx.budget, ctx.cancel)?;
            let mut seen: HashSet<Vec<Value>> = HashSet::new();
            let mut out = Vec::new();
            for row in rows {
                let key: Vec<Value> = values_of(&row)
                    .iter()
                    .map(eval::canonical_distinct_key)
                    .collect();
                if seen.insert(key) {
                    out.push(Ok(row));
                }
            }
            Box::new(out.into_iter())
        }
        Op::Sort { keys } => {
            let mut rows = materialize(input, ctx.budget, ctx.cancel)?;
            rows.sort_by(|a, b| {
                for (col, desc) in keys {
                    let ord = cmp_cells(&cell_value(a, *col), &cell_value(b, *col));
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
        Op::CreateNode(_)
        | Op::CreateEdge(_)
        | Op::SetProp { .. }
        | Op::RemoveProp { .. }
        | Op::Delete { .. } => return Err(ErgoError::ReadOnly),
    })
}

fn eval_aggregate(
    rows: &[Row],
    group_by: &[BExpr],
    aggs: &[AggSpec],
    output_order: &[(bool, usize)],
    ectx: &eval::EvalCtx<'_>,
) -> Result<Vec<Row>> {
    struct GroupState {
        raw_keys: Vec<Value>,
        accs: Vec<AggAcc>,
    }

    let mut groups: Vec<GroupState> = Vec::new();
    let mut index: BTreeMap<Vec<Value>, usize> = BTreeMap::new();

    if rows.is_empty() && group_by.is_empty() {
        // Pure global aggregate over 0 rows emits one row (e.g. COUNT(*) = 0, SUM = NULL).
        let accs: Vec<AggAcc> = aggs
            .iter()
            .map(|s| AggAcc::new(s.kind, s.distinct))
            .collect();
        groups.push(GroupState {
            raw_keys: Vec::new(),
            accs,
        });
    } else {
        for row in rows {
            let mut raw_keys = Vec::with_capacity(group_by.len());
            let mut canon_keys = Vec::with_capacity(group_by.len());
            for g in group_by {
                let v = eval(g, row, ectx)?;
                canon_keys.push(eval::canonical_distinct_key(&v));
                raw_keys.push(v);
            }
            let gi = if let Some(&pos) = index.get(&canon_keys) {
                pos
            } else {
                let pos = groups.len();
                index.insert(canon_keys, pos);
                groups.push(GroupState {
                    raw_keys,
                    accs: aggs
                        .iter()
                        .map(|s| AggAcc::new(s.kind, s.distinct))
                        .collect(),
                });
                pos
            };
            for (acc, spec) in groups[gi].accs.iter_mut().zip(aggs) {
                match &spec.arg {
                    None => acc.feed(&Value::Null)?,
                    Some(arg) => {
                        let v = eval(arg, row, ectx)?;
                        acc.feed(&v)?;
                    }
                }
            }
        }
    }

    let mut out = Vec::with_capacity(groups.len());
    for g in groups {
        let agg_vals: Vec<Value> = g.accs.into_iter().map(AggAcc::finish).collect();
        let mut out_row = Vec::with_capacity(output_order.len());
        for &(is_agg, idx) in output_order {
            let v = if is_agg {
                agg_vals[idx].clone()
            } else {
                g.raw_keys[idx].clone()
            };
            out_row.push(Bound::Val(v));
        }
        out.push(out_row);
    }
    Ok(out)
}

enum AggAcc {
    CountStar(i64),
    Count {
        n: i64,
        seen: Option<HashSet<Value>>,
    },
    Sum {
        int_sum: i64,
        float_sum: f64,
        is_float: bool,
        has_any: bool,
        seen: Option<HashSet<Value>>,
    },
    Avg {
        sum: f64,
        count: u64,
        seen: Option<HashSet<Value>>,
    },
    Min {
        cur: Option<Value>,
        seen: Option<HashSet<Value>>,
    },
    Max {
        cur: Option<Value>,
        seen: Option<HashSet<Value>>,
    },
    Collect {
        items: Vec<Value>,
        seen: Option<HashSet<Value>>,
    },
}

impl AggAcc {
    fn new(kind: AggKind, distinct: bool) -> Self {
        let seen = distinct.then(HashSet::new);
        match kind {
            AggKind::CountStar => Self::CountStar(0),
            AggKind::Count => Self::Count { n: 0, seen },
            AggKind::Sum => Self::Sum {
                int_sum: 0,
                float_sum: 0.0,
                is_float: false,
                has_any: false,
                seen,
            },
            AggKind::Avg => Self::Avg {
                sum: 0.0,
                count: 0,
                seen,
            },
            AggKind::Min => Self::Min { cur: None, seen },
            AggKind::Max => Self::Max { cur: None, seen },
            AggKind::Collect => Self::Collect {
                items: Vec::new(),
                seen,
            },
        }
    }

    fn dedup(seen: &mut Option<HashSet<Value>>, v: &Value) -> bool {
        if let Some(set) = seen {
            set.insert(eval::canonical_distinct_key(v))
        } else {
            true
        }
    }

    fn feed(&mut self, v: &Value) -> Result<()> {
        if let Self::CountStar(n) = self {
            *n += 1;
            return Ok(());
        }
        if matches!(v, Value::Null) {
            return Ok(());
        }
        match self {
            Self::CountStar(_) => Ok(()),
            Self::Count { n, seen } => {
                if Self::dedup(seen, v) {
                    *n += 1;
                }
                Ok(())
            }
            Self::Sum {
                int_sum,
                float_sum,
                is_float,
                has_any,
                seen,
            } => {
                if !Self::dedup(seen, v) {
                    return Ok(());
                }
                match v {
                    Value::Int(i) => {
                        *has_any = true;
                        if *is_float {
                            *float_sum += *i as f64;
                        } else if let Some(s) = int_sum.checked_add(*i) {
                            *int_sum = s;
                        } else {
                            *is_float = true;
                            *float_sum = *int_sum as f64 + *i as f64;
                        }
                        Ok(())
                    }
                    Value::Float(f) => {
                        *has_any = true;
                        if !*is_float {
                            *is_float = true;
                            *float_sum = *int_sum as f64;
                        }
                        *float_sum += *f;
                        Ok(())
                    }
                    other => Err(ErgoError::InvalidInput(format!(
                        "SUM() expects numeric value, got {}",
                        other.type_name()
                    ))),
                }
            }
            Self::Avg { sum, count, seen } => {
                if !Self::dedup(seen, v) {
                    return Ok(());
                }
                match v {
                    Value::Int(i) => {
                        *sum += *i as f64;
                        *count += 1;
                        Ok(())
                    }
                    Value::Float(f) => {
                        *sum += *f;
                        *count += 1;
                        Ok(())
                    }
                    other => Err(ErgoError::InvalidInput(format!(
                        "AVG() expects numeric value, got {}",
                        other.type_name()
                    ))),
                }
            }
            Self::Min { cur, seen } => {
                if !Self::dedup(seen, v) {
                    return Ok(());
                }
                let replace = match cur {
                    None => true,
                    Some(prev) => cmp_cells(v, prev) == Ordering::Less,
                };
                if replace {
                    *cur = Some(v.clone());
                }
                Ok(())
            }
            Self::Max { cur, seen } => {
                if !Self::dedup(seen, v) {
                    return Ok(());
                }
                let replace = match cur {
                    None => true,
                    Some(prev) => cmp_cells(v, prev) == Ordering::Greater,
                };
                if replace {
                    *cur = Some(v.clone());
                }
                Ok(())
            }
            Self::Collect { items, seen } => {
                if Self::dedup(seen, v) {
                    items.push(v.clone());
                }
                Ok(())
            }
        }
    }

    fn finish(self) -> Value {
        match self {
            Self::CountStar(n) | Self::Count { n, .. } => Value::Int(n),
            Self::Sum {
                int_sum,
                float_sum,
                is_float,
                has_any,
                ..
            } => {
                if !has_any {
                    Value::Null
                } else if is_float {
                    Value::Float(float_sum)
                } else {
                    Value::Int(int_sum)
                }
            }
            Self::Avg { sum, count, .. } => {
                if count == 0 {
                    Value::Null
                } else {
                    Value::Float(sum / count as f64)
                }
            }
            Self::Min { cur, .. } | Self::Max { cur, .. } => cur.unwrap_or(Value::Null),
            Self::Collect { items, .. } => Value::List(items),
        }
    }
}

fn apply_create_node(
    spec: &CreateNodeSpec,
    rows: Vec<Row>,
    storage: &dyn StorageBackend,
    indexes: &mut IndexSet,
    params: &BTreeMap<String, Value>,
    txn_id: TxnId,
    stat: &StageStats,
) -> Result<Vec<Row>> {
    let ectx = eval::EvalCtx { storage, params };
    let mut out = Vec::with_capacity(rows.len());
    for mut row in rows {
        let mut label_ids = Vec::with_capacity(spec.labels.len());
        for l in &spec.labels {
            label_ids.push(storage.get_or_create_label(l)?);
        }
        let mut props = BTreeMap::new();
        for (k, expr) in &spec.props {
            let val = eval(expr, &row, &ectx)?;
            if !matches!(val, Value::Null) {
                props.insert(storage.get_or_create_prop_key(k)?, val);
            }
        }
        indexes.validate_node(storage, None, &label_ids, &props)?;
        bump_access(stat);
        let node = storage.create_node(label_ids, props, txn_id)?;
        indexes.on_node_inserted(&node);
        row[spec.slot] = Bound::Node(Box::new(node));
        out.push(row);
    }
    Ok(out)
}

fn apply_create_edge(
    spec: &CreateEdgeSpec,
    rows: Vec<Row>,
    storage: &dyn StorageBackend,
    indexes: &mut IndexSet,
    params: &BTreeMap<String, Value>,
    txn_id: TxnId,
    stat: &StageStats,
) -> Result<Vec<Row>> {
    let ectx = eval::EvalCtx { storage, params };
    let mut out = Vec::with_capacity(rows.len());
    for mut row in rows {
        let Some(Bound::Node(src_node)) = row.get(spec.src) else {
            continue;
        };
        let Some(Bound::Node(dst_node)) = row.get(spec.dst) else {
            continue;
        };
        let (src_id, dst_id) = (src_node.id, dst_node.id);
        let rel_type = storage.get_or_create_rel_type(&spec.rel_type)?;
        let mut props = BTreeMap::new();
        for (k, expr) in &spec.props {
            let val = eval(expr, &row, &ectx)?;
            if !matches!(val, Value::Null) {
                props.insert(storage.get_or_create_prop_key(k)?, val);
            }
        }
        bump_access(stat);
        let edge = storage.create_edge(src_id, dst_id, rel_type, None, props, txn_id)?;
        indexes.on_edge_inserted(&edge);
        if let Some(rs) = spec.slot {
            row[rs] = Bound::Edge(Box::new(edge));
        }
        out.push(row);
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn apply_set_prop(
    slot: Slot,
    key: &str,
    value_expr: &BExpr,
    rows: Vec<Row>,
    storage: &dyn StorageBackend,
    indexes: &mut IndexSet,
    params: &BTreeMap<String, Value>,
    stat: &StageStats,
) -> Result<Vec<Row>> {
    let ectx = eval::EvalCtx { storage, params };
    let key_id = storage.get_or_create_prop_key(key)?;
    let mut out = Vec::with_capacity(rows.len());
    for mut row in rows {
        let val = eval(value_expr, &row, &ectx)?;
        match row.get(slot).cloned() {
            Some(Bound::Node(n)) => {
                bump_access(stat);
                let Some(current) = storage.get_node(n.id)? else {
                    out.push(row);
                    continue;
                };
                let mut new_props = current.properties.clone();
                let mut set_map = BTreeMap::new();
                let mut remove_keys = Vec::new();
                if matches!(val, Value::Null) {
                    new_props.remove(&key_id);
                    remove_keys.push(key_id);
                } else {
                    new_props.insert(key_id, val.clone());
                    set_map.insert(key_id, val);
                }
                indexes.validate_node(storage, Some(current.id), &current.labels, &new_props)?;
                let updated = storage.update_node(
                    current.id,
                    NodePatch {
                        add_labels: Vec::new(),
                        remove_labels: Vec::new(),
                        set_properties: set_map,
                        remove_properties: remove_keys,
                    },
                )?;
                indexes.on_node_updated(&current, &updated);
                row[slot] = Bound::Node(Box::new(updated));
            }
            Some(Bound::Edge(e)) => {
                bump_access(stat);
                let Some(current) = storage.get_edge(e.id)? else {
                    out.push(row);
                    continue;
                };
                let mut set_map = BTreeMap::new();
                let mut remove_keys = Vec::new();
                if matches!(val, Value::Null) {
                    remove_keys.push(key_id);
                } else {
                    set_map.insert(key_id, val);
                }
                let updated = storage.update_edge(
                    current.id,
                    EdgePatch {
                        weight: None,
                        set_properties: set_map,
                        remove_properties: remove_keys,
                    },
                )?;
                row[slot] = Bound::Edge(Box::new(updated));
            }
            _ => {}
        }
        out.push(row);
    }
    Ok(out)
}

fn apply_remove_prop(
    slot: Slot,
    key: &str,
    rows: Vec<Row>,
    storage: &dyn StorageBackend,
    indexes: &mut IndexSet,
    stat: &StageStats,
) -> Result<Vec<Row>> {
    let Some(key_id) = storage.prop_key_id(key) else {
        return Ok(rows);
    };
    let mut out = Vec::with_capacity(rows.len());
    for mut row in rows {
        match row.get(slot).cloned() {
            Some(Bound::Node(n)) => {
                bump_access(stat);
                let Some(current) = storage.get_node(n.id)? else {
                    out.push(row);
                    continue;
                };
                let mut new_props = current.properties.clone();
                new_props.remove(&key_id);
                indexes.validate_node(storage, Some(current.id), &current.labels, &new_props)?;
                let updated = storage.update_node(
                    current.id,
                    NodePatch {
                        add_labels: Vec::new(),
                        remove_labels: Vec::new(),
                        set_properties: BTreeMap::new(),
                        remove_properties: vec![key_id],
                    },
                )?;
                indexes.on_node_updated(&current, &updated);
                row[slot] = Bound::Node(Box::new(updated));
            }
            Some(Bound::Edge(e)) => {
                bump_access(stat);
                let Some(current) = storage.get_edge(e.id)? else {
                    out.push(row);
                    continue;
                };
                let updated = storage.update_edge(
                    current.id,
                    EdgePatch {
                        weight: None,
                        set_properties: BTreeMap::new(),
                        remove_properties: vec![key_id],
                    },
                )?;
                row[slot] = Bound::Edge(Box::new(updated));
            }
            _ => {}
        }
        out.push(row);
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn apply_delete(
    slots: &[Slot],
    detach: bool,
    rows: Vec<Row>,
    storage: &dyn StorageBackend,
    indexes: &mut IndexSet,
    deleted_nodes: &mut HashSet<NodeId>,
    deleted_edges: &mut HashSet<EdgeId>,
    stat: &StageStats,
) -> Result<Vec<Row>> {
    let mode = if detach {
        DeleteMode::Detach
    } else {
        DeleteMode::Restrict
    };
    for row in &rows {
        for &slot in slots {
            match row.get(slot) {
                Some(Bound::Edge(e)) => {
                    if deleted_edges.contains(&e.id) {
                        continue;
                    }
                    bump_access(stat);
                    if let Some(old) = storage.get_edge(e.id)? {
                        storage.delete_edge(e.id)?;
                        indexes.on_edge_deleted(&old);
                        deleted_edges.insert(e.id);
                    }
                }
                Some(Bound::Node(n)) => {
                    if deleted_nodes.contains(&n.id) {
                        continue;
                    }
                    bump_access(stat);
                    let Some(old_node) = storage.get_node(n.id)? else {
                        continue;
                    };
                    let incident = if detach {
                        storage.incident_edges(n.id, Direction::Both, None)?
                    } else {
                        Vec::new()
                    };
                    let removed_edges = storage.delete_node(n.id, mode)?;
                    for e in &incident {
                        if removed_edges.contains(&e.id) {
                            indexes.on_edge_deleted(e);
                            deleted_edges.insert(e.id);
                        }
                    }
                    indexes.on_node_deleted(&old_node);
                    deleted_nodes.insert(n.id);
                }
                _ => {}
            }
        }
    }
    Ok(rows)
}

const fn other_endpoint(edge: &EdgeRecord, origin_id: NodeId, direction: Direction) -> NodeId {
    match direction {
        Direction::Outgoing => edge.dst,
        Direction::Incoming => edge.src,
        Direction::Both => {
            if edge.src.get() == origin_id.get() {
                edge.dst
            } else {
                edge.src
            }
        }
    }
}

fn fan_out<'a>(input: RowIter<'a>, f: impl Fn(Row) -> Result<Vec<Row>> + 'a) -> RowIter<'a> {
    Box::new(input.flat_map(move |item| -> RowIter<'a> {
        match item.and_then(&f) {
            Ok(rows) => Box::new(rows.into_iter().map(Ok)),
            Err(e) => Box::new(std::iter::once(Err(e))),
        }
    }))
}

fn materialize(input: RowIter<'_>, budget: usize, cancel: &CancelToken) -> Result<Vec<Row>> {
    let mut rows = Vec::new();
    let mut used = 0usize;
    for item in input {
        if cancel.is_cancelled() {
            return Err(ErgoError::Cancelled);
        }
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

/// Ascending order with `NULL` sorting last and exact `Int`/`Float` cross-type numeric order.
fn cmp_cells(a: &Value, b: &Value) -> Ordering {
    match (matches!(a, Value::Null), matches!(b, Value::Null)) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => {
            if let Some(o) = eval::numeric_cmp(a, b) {
                if o == Ordering::Equal {
                    a.type_rank().cmp(&b.type_rank())
                } else {
                    o
                }
            } else {
                a.total_cmp(b)
            }
        }
    }
}

fn index_candidates(
    ctx: &ExecCtx<'_>,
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

fn range_candidates(
    ctx: &ExecCtx<'_>,
    row: &Row,
    index: &str,
    lower: Option<&(BExpr, bool)>,
    upper: Option<&(BExpr, bool)>,
) -> Result<Vec<NodeId>> {
    let ectx = ctx.eval_ctx();
    let lo_val = match lower {
        Some((e, inc)) => {
            let v = eval(e, row, &ectx)?;
            if matches!(v, Value::Null) {
                return Ok(Vec::new());
            }
            Some((v, *inc))
        }
        None => None,
    };
    let hi_val = match upper {
        Some((e, inc)) => {
            let v = eval(e, row, &ectx)?;
            if matches!(v, Value::Null) {
                return Ok(Vec::new());
            }
            Some((v, *inc))
        }
        None => None,
    };
    let Some(range_idx) = ctx.indexes.range_by_name(index) else {
        return ctx.storage.all_node_ids();
    };
    let lo = match &lo_val {
        Some((v, true)) => RangeBound::Included(v),
        Some((v, false)) => RangeBound::Excluded(v),
        None => RangeBound::Unbounded,
    };
    let hi = match &hi_val {
        Some((v, true)) => RangeBound::Included(v),
        Some((v, false)) => RangeBound::Excluded(v),
        None => RangeBound::Unbounded,
    };
    Ok(range_idx.lookup_range(lo, hi))
}

fn numeric_equivalent(v: &Value) -> Option<Value> {
    const EXACT: f64 = 9_007_199_254_740_992.0; // 2^53
    match v {
        Value::Int(n) if (n.unsigned_abs() as f64) < EXACT => Some(Value::Float(*n as f64)),
        Value::Float(f) if f.is_finite() && f.fract() == 0.0 && f.abs() < EXACT => {
            Some(Value::Int(*f as i64))
        }
        _ => None,
    }
}

fn required_params(plan: &Plan) -> Vec<String> {
    let mut names = BTreeSet::new();
    for op in &plan.ops {
        collect_op_params(op, &mut names);
    }
    names.into_iter().collect()
}

fn collect_op_params(op: &Op, names: &mut BTreeSet<String>) {
    match op {
        Op::Filter { predicate, .. } => param_names(predicate, names),
        Op::Project { exprs, .. } => exprs.iter().for_each(|e| param_names(e, names)),
        Op::IndexSeek { keys, .. } => keys.iter().for_each(|(_, e, _)| param_names(e, names)),
        Op::RangeSeek { lower, upper, .. } => {
            if let Some((e, _)) = lower {
                param_names(e, names);
            }
            if let Some((e, _)) = upper {
                param_names(e, names);
            }
        }
        Op::Optional { steps, .. } => steps.iter().for_each(|s| collect_op_params(s, names)),
        Op::CreateNode(spec) => spec.props.iter().for_each(|(_, e)| param_names(e, names)),
        Op::CreateEdge(spec) => spec.props.iter().for_each(|(_, e)| param_names(e, names)),
        Op::SetProp { value, .. } => param_names(value, names),
        Op::Aggregate { group_by, aggs, .. } => {
            group_by.iter().for_each(|e| param_names(e, names));
            aggs.iter().for_each(|a| {
                if let Some(arg) = &a.arg {
                    param_names(arg, names);
                }
            });
        }
        _ => {}
    }
}

fn param_names(e: &BExpr, out: &mut BTreeSet<String>) {
    match e {
        BExpr::Param(n) => {
            out.insert(n.clone());
        }
        BExpr::List(es) => es.iter().for_each(|x| param_names(x, out)),
        BExpr::Map(entries) => entries.iter().for_each(|(_, x)| param_names(x, out)),
        BExpr::Func { args, .. } => args.iter().for_each(|x| param_names(x, out)),
        BExpr::Unary { operand, .. } | BExpr::IsNull { operand, .. } => param_names(operand, out),
        BExpr::Binary { left, right, .. } => {
            param_names(left, out);
            param_names(right, out);
        }
        _ => {}
    }
}
