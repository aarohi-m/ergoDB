//! Physical plan representation, plan cache, and EXPLAIN rendering.

use std::collections::{HashMap, VecDeque};

use ergo_core::{Direction, LabelId, PropKeyId, RelTypeId, Value};
use ergo_parser::{BinaryOp, ExecutionMode, UnaryOp};
use parking_lot::Mutex;

/// Row slot index.
pub type Slot = usize;

/// Expression with variables resolved to row slots.
#[derive(Debug, Clone, PartialEq)]
pub enum BExpr {
    /// Literal constant.
    Const(Value),
    /// Query parameter, validated at execution time.
    Param(String),
    /// Node entity bound to a slot.
    Node(Slot),
    /// Relationship entity bound to a slot.
    Edge(Slot),
    /// Property read. `key` is `None` when the key was never interned, which yields `NULL`.
    Prop {
        /// Slot holding the entity.
        slot: Slot,
        /// Interned key, if any.
        key: Option<PropKeyId>,
        /// Key name, kept for rendering.
        name: String,
    },
    /// List literal expression.
    List(Vec<BExpr>),
    /// Map literal expression.
    Map(Vec<(String, BExpr)>),
    /// Scalar function call (aggregate calls are handled by [`Op::Aggregate`]).
    Func {
        /// Uppercase function name.
        name: String,
        /// Argument expressions.
        args: Vec<BExpr>,
    },
    /// Unary operator.
    Unary {
        /// Operator.
        op: UnaryOp,
        /// Operand.
        operand: Box<BExpr>,
    },
    /// Binary operator.
    Binary {
        /// Operator.
        op: BinaryOp,
        /// Left operand.
        left: Box<BExpr>,
        /// Right operand.
        right: Box<BExpr>,
    },
    /// `IS [NOT] NULL`.
    IsNull {
        /// Tested operand.
        operand: Box<BExpr>,
        /// `true` for `IS NOT NULL`.
        negated: bool,
    },
}

/// Aggregate function kind used inside [`Op::Aggregate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AggKind {
    /// `COUNT(*)` (counts all rows including `NULL`s).
    CountStar,
    /// `COUNT([DISTINCT] expr)` (ignores `NULL`s).
    Count,
    /// `SUM([DISTINCT] expr)`.
    Sum,
    /// `AVG([DISTINCT] expr)`.
    Avg,
    /// `MIN([DISTINCT] expr)`.
    Min,
    /// `MAX([DISTINCT] expr)`.
    Max,
    /// `COLLECT([DISTINCT] expr)`.
    Collect,
}

/// Specification for one aggregate computation.
#[derive(Debug, Clone, PartialEq)]
pub struct AggSpec {
    /// Aggregate function kind.
    pub kind: AggKind,
    /// Whether `DISTINCT` was specified inside the call.
    pub distinct: bool,
    /// Argument expression (`None` for `COUNT(*)`).
    pub arg: Option<BExpr>,
}

/// Planned property specification for `CREATE`.
#[derive(Debug, Clone, PartialEq)]
pub struct CreateNodeSpec {
    /// Slot assigned to the created node.
    pub slot: Slot,
    /// Label names (interned at execution time if new).
    pub labels: Vec<String>,
    /// Initial property expressions.
    pub props: Vec<(String, BExpr)>,
}

/// Planned relationship creation specification for `CREATE`.
#[derive(Debug, Clone, PartialEq)]
pub struct CreateEdgeSpec {
    /// Optional slot receiving the created relationship.
    pub slot: Option<Slot>,
    /// Source node slot.
    pub src: Slot,
    /// Destination node slot.
    pub dst: Slot,
    /// Relationship type name (interned at execution time if new).
    pub rel_type: String,
    /// Initial edge properties.
    pub props: Vec<(String, BExpr)>,
}

/// One physical operator. Operators form a pipeline; each consumes rows from the prior stage.
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    /// Produces no rows (for example, an unknown label or relationship type).
    Empty {
        /// Why the pipeline is empty.
        reason: String,
    },
    /// Scans nodes carrying all `labels`, or all nodes when `labels` is empty.
    NodeScan {
        /// Output slot.
        slot: Slot,
        /// Variable name, for rendering.
        var: String,
        /// Required label IDs (first label drives the label index scan).
        labels: Vec<LabelId>,
        /// Label names, for rendering.
        label_names: Vec<String>,
        /// Estimated output rows.
        est: f64,
    },
    /// Point lookup through a hash-equality index.
    IndexSeek {
        /// Output slot.
        slot: Slot,
        /// Variable name, for rendering.
        var: String,
        /// Index name.
        index: String,
        /// All required label IDs for the node.
        labels: Vec<LabelId>,
        /// Key expressions, in index key order.
        keys: Vec<(PropKeyId, BExpr, String)>,
        /// Estimated output rows.
        est: f64,
    },
    /// Ordered range scan through a `BTree` or `Composite` index.
    RangeSeek {
        /// Output slot.
        slot: Slot,
        /// Variable name, for rendering.
        var: String,
        /// Index name.
        index: String,
        /// All required label IDs for the node.
        labels: Vec<LabelId>,
        /// Indexed property key name (for rendering).
        key_name: String,
        /// Optional lower bound `(value_expr, inclusive)`.
        lower: Option<(BExpr, bool)>,
        /// Optional upper bound `(value_expr, inclusive)`.
        upper: Option<(BExpr, bool)>,
        /// Estimated output rows.
        est: f64,
    },
    /// Single-hop expansion from a bound node.
    Expand {
        /// Slot of the node being expanded from.
        from: Slot,
        /// Slot receiving the neighbour node.
        to: Slot,
        /// Optional slot receiving the relationship.
        rel: Option<Slot>,
        /// Relationship type filter.
        edge_type: Option<RelTypeId>,
        /// Relationship type name, for rendering.
        rel_type_name: Option<String>,
        /// Traversal direction relative to `from`.
        direction: Direction,
        /// Required labels of the neighbour node.
        to_labels: Vec<LabelId>,
        /// Label names of the neighbour, for rendering.
        to_label_names: Vec<String>,
        /// Inline relationship property predicates evaluated per edge.
        edge_preds: Vec<BExpr>,
        /// Variable name of the neighbour, for rendering.
        to_var: String,
        /// Estimated output rows.
        est: f64,
    },
    /// Bounded variable-length expansion `[:TYPE*min..max]`.
    VarLenExpand {
        /// Slot of the node being expanded from.
        from: Slot,
        /// Slot receiving the reached target node.
        to: Slot,
        /// Relationship type filter.
        edge_type: Option<RelTypeId>,
        /// Relationship type name, for rendering.
        rel_type_name: Option<String>,
        /// Traversal direction relative to `from`.
        direction: Direction,
        /// Minimum hop count.
        min_hops: u64,
        /// Maximum hop count (clamped to `max_path_hops`).
        max_hops: u64,
        /// Required labels of the reached target node.
        to_labels: Vec<LabelId>,
        /// Label names of the target node, for rendering.
        to_label_names: Vec<String>,
        /// Variable name of the target node, for rendering.
        to_var: String,
        /// Estimated output rows.
        est: f64,
    },
    /// Left-outer-join wrapper for `OPTIONAL MATCH` sub-steps.
    Optional {
        /// Sub-pipeline evaluated once per incoming row.
        steps: Vec<Op>,
        /// Slots populated by `steps` (set to `Bound::Unbound` when no match succeeds).
        optional_slots: Vec<Slot>,
    },
    /// Keeps rows where `predicate` is `TRUE` (`NULL` and `FALSE` drop the row).
    Filter {
        /// Predicate.
        predicate: BExpr,
        /// Estimated output rows.
        est: f64,
    },
    /// Creates a node and binds it to `spec.slot`.
    CreateNode(CreateNodeSpec),
    /// Creates a relationship between two already-bound node slots.
    CreateEdge(CreateEdgeSpec),
    /// Sets a property on a bound entity (`NULL` removes the property).
    SetProp {
        /// Entity slot.
        slot: Slot,
        /// Property key name (interned at execution time if new).
        key: String,
        /// New value expression.
        value: BExpr,
    },
    /// Removes a property from a bound entity.
    RemoveProp {
        /// Entity slot.
        slot: Slot,
        /// Property key name.
        key: String,
    },
    /// Deletes bound nodes or relationships.
    Delete {
        /// Target slots to delete.
        slots: Vec<Slot>,
        /// Whether incident edges of deleted nodes are removed automatically.
        detach: bool,
    },
    /// Computes grouped aggregates over incoming rows.
    Aggregate {
        /// Grouping key expressions.
        group_by: Vec<BExpr>,
        /// Aggregate specifications.
        aggs: Vec<AggSpec>,
        /// Output column mapping: `(is_agg, index_within_group_or_aggs)` in `RETURN` order.
        output_order: Vec<(bool, usize)>,
    },
    /// Computes output columns. Only the first `visible` columns are returned to the caller.
    Project {
        /// Column expressions, visible first, then hidden sort keys.
        exprs: Vec<BExpr>,
        /// Number of returned columns.
        visible: usize,
    },
    /// Removes duplicate rows over the visible columns.
    Distinct,
    /// Sorts by column index.
    Sort {
        /// `(column, descending)` keys.
        keys: Vec<(usize, bool)>,
    },
    /// Skips leading rows.
    Skip(u64),
    /// Stops after `n` rows.
    Limit(u64),
}

/// A planned query (read or write).
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// Diagnostic mode.
    pub mode: ExecutionMode,
    /// `true` when the plan contains any mutation operator (`CREATE`, `SET`, `REMOVE`, `DELETE`).
    pub is_write: bool,
    /// Operator pipeline.
    pub ops: Vec<Op>,
    /// Names of variables in slot order.
    pub slot_names: Vec<String>,
    /// Returned column names.
    pub columns: Vec<String>,
    /// Number of returned columns.
    pub visible: usize,
    /// Estimated result rows.
    pub est_rows: f64,
}

impl Plan {
    /// Renders the pipeline as an indented, human-readable tree (used by `EXPLAIN` and `PROFILE`).
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::new();
        for (i, op) in self.ops.iter().enumerate().rev() {
            out.push_str(&describe_op(op));
            out.push('\n');
            if i > 0 {
                out.push_str("  |\n");
            }
        }
        out.push_str(&format!("estimated rows: {:.1}\n", self.est_rows));
        out
    }
}

/// Bounded FIFO plan cache keyed by `(schema_epoch, query_text)`.
#[derive(Debug)]
pub struct PlanCache {
    capacity: usize,
    inner: Mutex<PlanCacheInner>,
}

#[derive(Debug)]
struct PlanCacheInner {
    epoch: u64,
    map: HashMap<String, Plan>,
    order: VecDeque<String>,
}

impl PlanCache {
    /// Creates a new bounded plan cache holding at most `capacity` plans.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            inner: Mutex::new(PlanCacheInner {
                epoch: 0,
                map: HashMap::new(),
                order: VecDeque::new(),
            }),
        }
    }

    /// Looks up a cached plan if the caller's `schema_epoch` matches the cache epoch.
    #[must_use]
    pub fn get(&self, schema_epoch: u64, query: &str) -> Option<Plan> {
        let guard = self.inner.lock();
        if guard.epoch != schema_epoch {
            return None;
        }
        guard.map.get(query).cloned()
    }

    /// Inserts `plan` for `(schema_epoch, query)`, clearing stale entries when the epoch changes.
    pub fn insert(&self, schema_epoch: u64, query: String, plan: Plan) {
        let mut guard = self.inner.lock();
        if guard.epoch != schema_epoch {
            guard.map.clear();
            guard.order.clear();
            guard.epoch = schema_epoch;
        }
        if !guard.map.contains_key(&query) {
            while guard.order.len() >= self.capacity {
                if let Some(evicted) = guard.order.pop_front() {
                    guard.map.remove(&evicted);
                }
            }
            guard.order.push_back(query.clone());
        }
        guard.map.insert(query, plan);
    }

    /// Drops all cached entries.
    pub fn clear(&self) {
        let mut guard = self.inner.lock();
        guard.map.clear();
        guard.order.clear();
    }

    /// Number of currently cached plans.
    #[must_use]
    pub fn len(&self) -> usize {
        self.inner.lock().map.len()
    }

    /// Returns `true` when the cache holds no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.inner.lock().map.is_empty()
    }
}

/// One-line human-readable description of an operator.
#[must_use]
pub fn describe_op(op: &Op) -> String {
    match op {
        Op::Empty { reason } => format!("Empty ({reason})"),
        Op::NodeScan {
            var,
            label_names,
            est,
            ..
        } => {
            if label_names.is_empty() {
                format!("NodeScan {var} [est {est:.1}]")
            } else {
                format!("NodeScan {var}:{} [est {est:.1}]", label_names.join(":"))
            }
        }
        Op::IndexSeek {
            var,
            index,
            keys,
            est,
            ..
        } => {
            let cols: Vec<String> = keys.iter().map(|(_, _, n)| n.clone()).collect();
            format!(
                "IndexSeek {var} via {index} on ({}) [est {est:.1}]",
                cols.join(", ")
            )
        }
        Op::RangeSeek {
            var,
            index,
            key_name,
            est,
            ..
        } => format!("RangeSeek {var} via {index} on ({key_name}) [est {est:.1}]"),
        Op::Expand {
            to_var,
            rel_type_name,
            to_label_names,
            direction,
            est,
            ..
        } => {
            let arrow = match direction {
                Direction::Outgoing => "->",
                Direction::Incoming => "<-",
                Direction::Both => "--",
            };
            let ty = rel_type_name
                .as_deref()
                .map_or(String::new(), |t| format!(":{t}"));
            let target = if to_label_names.is_empty() {
                to_var.clone()
            } else {
                format!("{to_var}:{}", to_label_names.join(":"))
            };
            format!("Expand [{arrow}{ty}] to {target} [est {est:.1}]")
        }
        Op::VarLenExpand {
            to_var,
            rel_type_name,
            to_label_names,
            direction,
            min_hops,
            max_hops,
            est,
            ..
        } => {
            let arrow = match direction {
                Direction::Outgoing => "->",
                Direction::Incoming => "<-",
                Direction::Both => "--",
            };
            let ty = rel_type_name
                .as_deref()
                .map_or(String::new(), |t| format!(":{t}"));
            let target = if to_label_names.is_empty() {
                to_var.clone()
            } else {
                format!("{to_var}:{}", to_label_names.join(":"))
            };
            format!("VarLenExpand [{arrow}{ty}*{min_hops}..{max_hops}] to {target} [est {est:.1}]")
        }
        Op::Optional { steps, .. } => format!("OptionalMatch ({} steps)", steps.len()),
        Op::Filter { est, .. } => format!("Filter [est {est:.1}]"),
        Op::CreateNode(spec) => {
            if spec.labels.is_empty() {
                "CreateNode".to_owned()
            } else {
                format!("CreateNode (:{} )", spec.labels.join(":"))
            }
        }
        Op::CreateEdge(spec) => format!("CreateEdge [:{0}]", spec.rel_type),
        Op::SetProp { key, .. } => format!("SetProp ({key})"),
        Op::RemoveProp { key, .. } => format!("RemoveProp ({key})"),
        Op::Delete { slots, detach } => {
            if *detach {
                format!("DetachDelete ({} targets)", slots.len())
            } else {
                format!("Delete ({} targets)", slots.len())
            }
        }
        Op::Aggregate { group_by, aggs, .. } => {
            format!("Aggregate ({} keys, {} aggs)", group_by.len(), aggs.len())
        }
        Op::Project { visible, .. } => format!("Project ({visible} columns)"),
        Op::Distinct => "Distinct".to_owned(),
        Op::Sort { keys } => format!("Sort ({} keys)", keys.len()),
        Op::Skip(n) => format!("Skip {n}"),
        Op::Limit(n) => format!("Limit {n}"),
    }
}

/// Estimated output rows for an operator, when the planner produced one.
#[must_use]
pub fn op_estimate(op: &Op) -> Option<f64> {
    match op {
        Op::NodeScan { est, .. }
        | Op::IndexSeek { est, .. }
        | Op::RangeSeek { est, .. }
        | Op::Expand { est, .. }
        | Op::VarLenExpand { est, .. }
        | Op::Filter { est, .. } => Some(*est),
        _ => None,
    }
}

/// Name of the index used by an operator, when applicable.
#[must_use]
pub fn op_index_used(op: &Op) -> Option<&str> {
    match op {
        Op::IndexSeek { index, .. } | Op::RangeSeek { index, .. } => Some(index.as_str()),
        _ => None,
    }
}
