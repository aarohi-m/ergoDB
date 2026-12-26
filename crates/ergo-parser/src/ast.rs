use ergocore::{SourceSpan, Value};

//if query is complete,planning or wrong
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionMode {
    Normal,
    Explain,
    Profile,
}

//top of the tree 
#[derive(Debug, Clone, PartialEq )]
pub struct Statement{
    pub mode: ExecutionMode,
    pub mode: StatementBody,
}

//decicde btwn read or index
#[derive(Debug, Clone, PartialEq)]
    pub enum Statementbody{
        Query(Box<Query>),
        CreateIndex(CreateIndex),
    }

//match return statement
#[derive(Debug, Clone, PartialEq)]
    pub struct Query{
        pub match_clause: Pattern,
        pub where_clause: Option<Expr>,
        pub return_clause: ReturnClause,
    }

//sorts keys and paging,output
#[derive(Debug, Clone, PartialEq)]
   pub struct ReturnClause {
    pub distinct: bool,
    pub items: Vec<ProjectionItem>,
    pub order_by: Vec<OrderByItem>,
    pub skip: Option<u64>,
    pub limit: Option<u64>,
} 

//expr n name
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectionItem {
    pub expr: Expr,
    pub alias: String,
}


//sort key if its asc desc
#[derive(Debug, Clone, PartialEq)]
pub struct OrderByItem {
    pub expr: Expr,
    pub descending: bool,
}


#[derive(Debug, Clone, PartialEq)]
pub enum Pattern {
    Node(NodePattern),
    Hop {
        left: NodePattern,
        rel: RelationshipPattern,
        right: NodePattern,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct NodePattern {
    pub var: Option<String>,
    pub label: Option<String>,
    pub props: Vec<(String, Expr)>,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelationshipDirection {
    Right,
    Left,
    Undirected,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RelationshipPattern {
    pub var: Option<String>,
    pub edge_type: Option<String>,
    pub direction: RelationshipDirection,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CreateIndex {
    pub unique: bool,
    pub name: String,
    pub label: String,
    pub props: Vec<String>,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Not,
    Neg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    And, Or, Xor,Eq,NotEq,Lt,Le,Gt,Ge, Add,Sub,Mul,Div, Mod,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Literal(Value),
    Param(String),
    Var { name: String, span: SourceSpan },
    Prop { base: Box<Expr>, key: String },
    Unary { op: UnaryOp, operand: Box<Expr> },
    Binary { op: BinaryOp, left: Box<Expr>, right: Box<Expr> },
    IsNull { operand: Box<Expr>, is_not_null: bool },
}

