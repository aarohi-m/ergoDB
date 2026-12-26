//! Abstract syntax tree (AST) types for ErgoQL.

use ergo_core::{SourceSpan, Value};

/// Diagnostic execution mode prefix for a statement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionMode {
    /// Execute normally and return result rows.
    Normal,
    /// Return the planned physical operator tree without executing.
    Explain,
    /// Execute and record per-operator profiling metrics.
    Profile,
}

/// Root node of a parsed ErgoQL statement.
#[derive(Debug, Clone, PartialEq)]
pub struct Statement {
    /// Normal, `EXPLAIN`, or `PROFILE`.
    pub mode: ExecutionMode,
    /// Statement body.
    pub body: StatementBody,
}

/// Top-level ErgoQL statement variants.
#[derive(Debug, Clone, PartialEq)]
pub enum StatementBody {
    /// Graph read or mutation query.
    Query(Box<Query>),
    /// `CREATE [UNIQUE] INDEX` DDL.
    CreateIndex(CreateIndex),
    /// `DROP INDEX` DDL.
    DropIndex(DropIndex),
    /// `SHOW INDEXES | CONSTRAINTS | SCHEMA`.
    Show(ShowKind),
    /// Explicit transaction control statement.
    Txn(TxnCommand),
}

/// Metadata introspection target for `SHOW`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShowKind {
    /// `SHOW INDEXES`.
    Indexes,
    /// `SHOW CONSTRAINTS`.
    Constraints,
    /// `SHOW SCHEMA`.
    Schema,
}

/// Explicit transaction control keywords.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxnCommand {
    /// `BEGIN`.
    Begin,
    /// `COMMIT`.
    Commit,
    /// `ROLLBACK`.
    Rollback,
}

/// A sequence of query clauses optionally terminated by `RETURN`.
#[derive(Debug, Clone, PartialEq)]
pub struct Query {
    /// Ordered query clauses (`MATCH`, `OPTIONAL MATCH`, `CREATE`, `SET`, `REMOVE`, `DELETE`).
    pub clauses: Vec<Clause>,
    /// Optional trailing `RETURN` clause.
    pub return_clause: Option<ReturnClause>,
}

/// One clause inside a [`Query`].
#[derive(Debug, Clone, PartialEq)]
pub enum Clause {
    /// `[OPTIONAL] MATCH <patterns> [WHERE <expr>]`.
    Match(MatchClause),
    /// `CREATE <patterns>`.
    Create(CreateClause),
    /// `SET <assignments>`.
    Set(SetClause),
    /// `REMOVE <targets>`.
    Remove(RemoveClause),
    /// `[DETACH] DELETE <vars>`.
    Delete(DeleteClause),
}

/// `[OPTIONAL] MATCH` clause with one or more comma-separated graph patterns.
#[derive(Debug, Clone, PartialEq)]
pub struct MatchClause {
    /// `true` for `OPTIONAL MATCH` (left outer join semantics).
    pub optional: bool,
    /// Comma-separated graph patterns.
    pub patterns: Vec<Pattern>,
    /// Optional filter predicate attached to this match.
    pub where_clause: Option<Expr>,
}

/// `CREATE` clause containing node and/or relationship patterns.
#[derive(Debug, Clone, PartialEq)]
pub struct CreateClause {
    /// Comma-separated patterns to materialize.
    pub patterns: Vec<Pattern>,
}

/// One property assignment inside `SET`.
#[derive(Debug, Clone, PartialEq)]
pub struct SetItem {
    /// Target entity variable name.
    pub var: String,
    /// Target property key name.
    pub key: String,
    /// Value expression to assign (`NULL` deletes the property).
    pub value: Expr,
    /// Source span of the assignment.
    pub span: SourceSpan,
}

/// `SET` mutation clause.
#[derive(Debug, Clone, PartialEq)]
pub struct SetClause {
    /// Assignments to apply.
    pub items: Vec<SetItem>,
}

/// One property removal inside `REMOVE`.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoveItem {
    /// Target entity variable name.
    pub var: String,
    /// Property key to remove.
    pub key: String,
    /// Source span of the target.
    pub span: SourceSpan,
}

/// `REMOVE` mutation clause.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoveClause {
    /// Properties to remove.
    pub items: Vec<RemoveItem>,
}

/// `[DETACH] DELETE` mutation clause.
#[derive(Debug, Clone, PartialEq)]
pub struct DeleteClause {
    /// When `true`, incident edges of deleted nodes are removed automatically.
    pub detach: bool,
    /// Variable names and spans to delete.
    pub targets: Vec<(String, SourceSpan)>,
}

/// Projection, deduplication, sorting, and paging clause.
#[derive(Debug, Clone, PartialEq)]
pub struct ReturnClause {
    /// `true` when `DISTINCT` is specified.
    pub distinct: bool,
    /// Returned column expressions and aliases.
    pub items: Vec<ProjectionItem>,
    /// Optional sort keys.
    pub order_by: Vec<OrderByItem>,
    /// Optional leading row count to skip.
    pub skip: Option<u64>,
    /// Optional maximum row count to emit.
    pub limit: Option<u64>,
}

/// One projected column expression and its output alias.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectionItem {
    /// Value expression.
    pub expr: Expr,
    /// Column alias (explicit via `AS` or derived default).
    pub alias: String,
}

/// One `ORDER BY` sort key.
#[derive(Debug, Clone, PartialEq)]
pub struct OrderByItem {
    /// Sort key expression.
    pub expr: Expr,
    /// `true` for `DESC`, `false` for `ASC`.
    pub descending: bool,
}

/// A connected node/relationship path pattern (single node, 1-hop, or multi-hop chain).
#[derive(Debug, Clone, PartialEq)]
pub struct Pattern {
    /// Starting node pattern.
    pub start: NodePattern,
    /// Zero or more `(relationship, target_node)` steps chained after `start`.
    pub hops: Vec<(RelationshipPattern, NodePattern)>,
}

impl Pattern {
    /// Returns `true` when this pattern consists of a single node with no hops.
    #[must_use]
    pub fn is_single_node(&self) -> bool {
        self.hops.is_empty()
    }
}

/// Node pattern `(var:Label1:Label2 {k: v, ...})`.
#[derive(Debug, Clone, PartialEq)]
pub struct NodePattern {
    /// Optional bound variable name.
    pub var: Option<String>,
    /// Zero or more required labels.
    pub labels: Vec<String>,
    /// Inline property equality constraints (or initial properties in `CREATE`).
    pub props: Vec<(String, Expr)>,
    /// Source span covering `(...)`.
    pub span: SourceSpan,
}

/// Arrow direction for a relationship pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelationshipDirection {
    /// Outgoing `-[...]->`.
    Right,
    /// Incoming `<-[...]-`.
    Left,
    /// Undirected `-[...]-`.
    Undirected,
}

/// Bounds for a variable-length relationship pattern `[:TYPE*min..max]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VarLenBounds {
    /// Minimum hop count (defaults to `1`).
    pub min: u64,
    /// Maximum hop count (`None` uses the configured `max_path_hops` ceiling).
    pub max: Option<u64>,
}

/// Relationship pattern inside a path.
#[derive(Debug, Clone, PartialEq)]
pub struct RelationshipPattern {
    /// Optional bound relationship variable name.
    pub var: Option<String>,
    /// Optional relationship type filter (required in `CREATE`).
    pub edge_type: Option<String>,
    /// Optional variable-length hop bounds.
    pub var_len: Option<VarLenBounds>,
    /// Inline edge properties (used in `MATCH` filters and `CREATE`).
    pub props: Vec<(String, Expr)>,
    /// Traversal direction.
    pub direction: RelationshipDirection,
    /// Source span covering the arrow.
    pub span: SourceSpan,
}

/// `CREATE [UNIQUE] INDEX <name> ON :<label>(<prop1>, ...)` DDL statement.
#[derive(Debug, Clone, PartialEq)]
pub struct CreateIndex {
    /// Whether uniqueness is enforced on indexed key tuples.
    pub unique: bool,
    /// Index name.
    pub name: String,
    /// Target node label.
    pub label: String,
    /// Ordered property names.
    pub props: Vec<String>,
    /// Source span covering the statement.
    pub span: SourceSpan,
}

/// `DROP INDEX <name>` DDL statement.
#[derive(Debug, Clone, PartialEq)]
pub struct DropIndex {
    /// Index name to remove.
    pub name: String,
    /// Source span covering the statement.
    pub span: SourceSpan,
}

/// Prefix unary operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    /// Logical `NOT`.
    Not,
    /// Arithmetic negation `-`.
    Neg,
}

/// Infix binary operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    /// Logical `AND`.
    And,
    /// Logical `OR`.
    Or,
    /// Logical `XOR`.
    Xor,
    /// Equality `=`.
    Eq,
    /// Inequality `<>` / `!=`.
    NotEq,
    /// Less than `<`.
    Lt,
    /// Less than or equal `<=`.
    Le,
    /// Greater than `>`.
    Gt,
    /// Greater than or equal `>=`.
    Ge,
    /// Membership test `IN`.
    In,
    /// String prefix test `STARTS WITH`.
    StartsWith,
    /// String suffix test `ENDS WITH`.
    EndsWith,
    /// String substring test `CONTAINS`.
    Contains,
    /// Addition or string concatenation `+`.
    Add,
    /// Subtraction `-`.
    Sub,
    /// Multiplication `*`.
    Mul,
    /// Division `/`.
    Div,
    /// Remainder `%`.
    Mod,
}

/// Parsed expression tree node.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    /// Constant value literal.
    Literal(Value),
    /// Named query parameter (`$name`).
    Param(String),
    /// Variable reference.
    Var {
        /// Variable name.
        name: String,
        /// Source span of the identifier.
        span: SourceSpan,
    },
    /// Property lookup `base.key`.
    Prop {
        /// Target expression.
        base: Box<Expr>,
        /// Property key name.
        key: String,
    },
    /// List literal `[e1, e2, ...]`.
    List(Vec<Expr>),
    /// Map literal `{k1: v1, ...}`.
    Map(Vec<(String, Expr)>),
    /// Function or aggregate call (`COUNT(*)`, `COUNT(DISTINCT x)`, `SUM(x)`, ...).
    FuncCall {
        /// Function name normalized to uppercase.
        name: String,
        /// Whether `DISTINCT` was specified inside the call.
        distinct: bool,
        /// Argument expressions.
        args: Vec<Expr>,
        /// `true` for `COUNT(*)`.
        star: bool,
        /// Source span of the call.
        span: SourceSpan,
    },
    /// Unary prefix operation.
    Unary {
        /// Operator.
        op: UnaryOp,
        /// Operand expression.
        operand: Box<Expr>,
    },
    /// Binary infix operation.
    Binary {
        /// Operator.
        op: BinaryOp,
        /// Left operand.
        left: Box<Expr>,
        /// Right operand.
        right: Box<Expr>,
    },
    /// `IS NULL` or `IS NOT NULL` test.
    IsNull {
        /// Tested operand.
        operand: Box<Expr>,
        /// `true` for `IS NOT NULL`.
        is_not_null: bool,
    },
}
