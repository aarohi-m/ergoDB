//! Physical plan representation and EXPLAIN rendering.

use ergo_parser::{BinaryOp, ExecutionMode, UnaryOp};
use ergocore::{Direction, LabelId, PropKeyId, RelTypeId, Value};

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

/// One physical operator. Operators form a linear pipeline; each consumes the rows produced
/// by the operator before it.
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    /// Produces no rows (for example, an unknown label or relationship type).
    Empty {
        /// Why the pipeline is empty.
        reason: String,
    },
    /// Scans nodes carrying `label`, or all nodes when `label` is `None`.
    NodeScan {
        /// Output slot.
        slot: Slot,
        /// Variable name, for rendering.
        var: String,
        /// Label filter.
        label: Option<LabelId>,
        /// Label name, for rendering.
        label_name: Option<String>,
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
        /// Indexed label.
        label: LabelId,
        /// Key values, in index key order.
        keys: Vec<(PropKeyId, BExpr, String)>,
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
        /// Required label of the neighbour node.
        to_label: Option<LabelId>,
        /// Label name of the neighbour, for rendering.
        to_label_name: Option<String>,
        /// Variable name of the neighbour, for rendering.
        to_var: String,
        /// Estimated output rows.
        est: f64,
    },
    /// Keeps rows where `predicate` is `TRUE` (`NULL` and `FALSE` drop the row).
    Filter {
        /// Predicate.
        predicate: BExpr,
        /// Estimated output rows.
        est: f64,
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

/// A planned read query.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// Diagnostic mode.
    pub mode: ExecutionMode,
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

/// One-line human-readable description of an operator.
#[must_use]
pub fn describe_op(op: &Op) -> String {
    match op {
        Op::Empty { reason } => format!("Empty ({reason})"),
        Op::NodeScan {
            var,
            label_name,
            est,
            ..
        } => match label_name {
            Some(l) => format!("NodeScan {var}:{l} [est {est:.1}]"),
            None => format!("NodeScan {var} [est {est:.1}]"),
        },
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
        Op::Expand {
            to_var,
            rel_type_name,
            to_label_name,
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
            let target = to_label_name
                .as_deref()
                .map_or(to_var.clone(), |l| format!("{to_var}:{l}"));
            format!("Expand [{arrow}{ty}] to {target} [est {est:.1}]")
        }
        Op::Filter { est, .. } => format!("Filter [est {est:.1}]"),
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
        | Op::Expand { est, .. }
        | Op::Filter { est, .. } => Some(*est),
        _ => None,
    }
}