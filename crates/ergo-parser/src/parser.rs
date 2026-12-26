
use ergo_core::{ErgoError, Result, SourceSpan, Value};

use crate::ast::{
    BinaryOp, CreateIndex, ExecutionMode, Expr, NodePattern, OrderByItem, Pattern, ProjectionItem,
    Query, RelationshipDirection, RelationshipPattern, ReturnClause, Statement, StatementBody,
    UnaryOp,
};
use crate::lexer::{Token, TokenKind, lex};

// Parses one ErgoQL statement (an optional trailing `;` is allowed).

// Returns [`ErgoError::Syntax`] with the offending span on any grammar violation.
pub fn parse(src: &str) -> Result<Statement> {
    let tokens = lex(src)?;
    let mut p = Parser { tokens, pos: 0 };
    let stmt = p.statement()?;
    if p.check(&TokenKind::Semicolon) {
        p.advance();
    }
    if !p.check(&TokenKind::Eof) {
        return Err(p.error_here("unexpected input after end of statement"));
    }
    Ok(stmt)
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

const BP_OR: u8 = 1;
const BP_XOR: u8 = 2;
const BP_AND: u8 = 3;
const BP_NOT: u8 = 4;
const BP_CMP: u8 = 5;
const BP_ADD: u8 = 6;
const BP_MUL: u8 = 7;
const BP_UNARY: u8 = 8;

impl Parser {
    fn peek(&self) -> &Token {
        &self.tokens[self.pos]
    }

    fn kind(&self) -> &TokenKind {
        &self.tokens[self.pos].kind
    }

    fn span(&self) -> SourceSpan {
        self.peek().span
    }

    fn advance(&mut self) -> Token {
        let tok = self.tokens[self.pos].clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn check(&self, kind: &TokenKind) -> bool {
        self.kind() == kind
    }

    fn check_kw(&self, kw: &str) -> bool {
        matches!(self.kind(), TokenKind::Keyword(k) if k == kw)
    }

    fn eat(&mut self, kind: &TokenKind) -> bool {
        if self.check(kind) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn eat_kw(&mut self, kw: &str) -> bool {
        if self.check_kw(kw) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn error_here(&self, msg: &str) -> ErgoError {
        let span = self.span();
        ErgoError::Syntax {
            message: format!("{msg} (found {})", describe(self.kind())),
            span: Some(span),
        }
    }

    fn expect(&mut self, kind: &TokenKind, what: &str) -> Result<Token> {
        if self.check(kind) {
            Ok(self.advance())
        } else {
            Err(self.error_here(&format!("expected {what}")))
        }
    }

    fn expect_kw(&mut self, kw: &str) -> Result<()> {
        if self.eat_kw(kw) {
            Ok(())
        } else {
            Err(self.error_here(&format!("expected keyword {kw}")))
        }
    }

    fn ident(&mut self, what: &str) -> Result<(String, SourceSpan)> {
        match self.kind().clone() {
            TokenKind::Ident(name) => {
                let span = self.advance().span;
                Ok((name, span))
            }
            _ => Err(self.error_here(&format!("expected {what}"))),
        }
    }

    fn unsigned(&mut self, what: &str) -> Result<u64> {
        match *self.kind() {
            TokenKind::Int(n) if n >= 0 => {
                self.advance();
                // Non-negative i64 always fits in u64.
                Ok(u64::try_from(n).unwrap_or(0))
            }
            _ => Err(self.error_here(&format!("expected non-negative integer for {what}"))),
        }
    }

    fn statement(&mut self) -> Result<Statement> {
        let mode = if self.eat_kw("EXPLAIN") {
            ExecutionMode::Explain
        } else if self.eat_kw("PROFILE") {
            ExecutionMode::Profile
        } else {
            ExecutionMode::Normal
        };
        let body = if self.check_kw("CREATE") {
            StatementBody::CreateIndex(self.create_index()?)
        } else if self.check_kw("MATCH") {
            StatementBody::Query(Box::new(self.query()?))
        } else {
            return Err(self.error_here("expected MATCH or CREATE"));
        };
        Ok(Statement { mode, body })
    }

    fn create_index(&mut self) -> Result<CreateIndex> {
        let start = self.span();
        self.expect_kw("CREATE")?;
        let unique = self.eat_kw("UNIQUE");
        self.expect_kw("INDEX")?;
        let (name, _) = self.ident("index name")?;
        self.expect_kw("ON")?;
        self.expect(&TokenKind::Colon, "':' before label")?;
        let (label, _) = self.ident("label name")?;
        self.expect(&TokenKind::LParen, "'(' before property list")?;
        let mut props = vec![self.ident("property name")?.0];
        while self.eat(&TokenKind::Comma) {
            props.push(self.ident("property name")?.0);
        }
        let end = self
            .expect(&TokenKind::RParen, "')' after property list")?
            .span;
        Ok(CreateIndex {
            unique,
            name,
            label,
            props,
            span: SourceSpan::new(start.start, end.end, start.line, start.column),
        })
    }

    fn query(&mut self) -> Result<Query> {
        self.expect_kw("MATCH")?;
        let match_clause = self.pattern()?;
        let where_clause = if self.eat_kw("WHERE") {
            Some(self.expr(0)?)
        } else {
            None
        };
        let return_clause = self.return_clause()?;
        Ok(Query {
            match_clause,
            where_clause,
            return_clause,
        })
    }

    fn pattern(&mut self) -> Result<Pattern> {
        let left = self.node_pattern()?;
        if !matches!(self.kind(), TokenKind::Minus | TokenKind::Lt) {
            return Ok(Pattern::Node(left));
        }
        let rel = self.rel_pattern()?;
        let right = self.node_pattern()?;
        Ok(Pattern::Hop { left, rel, right })
    }

    fn node_pattern(&mut self) -> Result<NodePattern> {
        let start = self
            .expect(&TokenKind::LParen, "'(' to start node pattern")?
            .span;
        let var = if let TokenKind::Ident(_) = self.kind() {
            Some(self.ident("variable")?.0)
        } else {
            None
        };
        let label = if self.eat(&TokenKind::Colon) {
            Some(self.ident("label name")?.0)
        } else {
            None
        };
        let mut props = Vec::new();
        if self.eat(&TokenKind::LBrace) {
            if !self.check(&TokenKind::RBrace) {
                loop {
                    let key = self.prop_key()?;
                    self.expect(&TokenKind::Colon, "':' in property map")?;
                    props.push((key, self.expr(0)?));
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
            }
            self.expect(&TokenKind::RBrace, "'}' to close property map")?;
        }
        let end = self
            .expect(&TokenKind::RParen, "')' to close node pattern")?
            .span;
        Ok(NodePattern {
            var,
            label,
            props,
            span: SourceSpan::new(start.start, end.end, start.line, start.column),
        })
    }

    fn prop_key(&mut self) -> Result<String> {
        match self.kind().clone() {
            TokenKind::Ident(name) => {
                self.advance();
                Ok(name)
            }
            TokenKind::Str(name) => {
                self.advance();
                Ok(name)
            }
            _ => Err(self.error_here("expected property key")),
        }
    }

    fn rel_pattern(&mut self) -> Result<RelationshipPattern> {
        let left_arrow = self.eat(&TokenKind::Lt);
        let start = self
            .expect(&TokenKind::Minus, "'-' in relationship pattern")?
            .span;
        self.expect(&TokenKind::LBracket, "'[' in relationship pattern")?;
        let var = if let TokenKind::Ident(_) = self.kind() {
            Some(self.ident("relationship variable")?.0)
        } else {
            None
        };
        let edge_type = if self.eat(&TokenKind::Colon) {
            Some(self.ident("relationship type")?.0)
        } else {
            None
        };
        self.expect(&TokenKind::RBracket, "']' in relationship pattern")?;
        self.expect(&TokenKind::Minus, "'-' after relationship")?;
        let (direction, end) = if left_arrow {
            (RelationshipDirection::Left, start)
        } else if self.check(&TokenKind::Gt) {
            let end = self.advance().span;
            (RelationshipDirection::Right, end)
        } else {
            (RelationshipDirection::Undirected, start)
        };
        Ok(RelationshipPattern {
            var,
            edge_type,
            direction,
            span: SourceSpan::new(start.start, end.end, start.line, start.column),
        })
    }

    fn return_clause(&mut self) -> Result<ReturnClause> {
        self.expect_kw("RETURN")?;
        let distinct = self.eat_kw("DISTINCT");
        let mut items = Vec::new();
        loop {
            let expr = self.expr(0)?;
            let alias = if self.eat_kw("AS") {
                self.ident("alias")?.0
            } else {
                default_alias(&expr, items.len())
            };
            items.push(ProjectionItem { expr, alias });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        let mut order_by = Vec::new();
        if self.eat_kw("ORDER") {
            self.expect_kw("BY")?;
            loop {
                let expr = self.expr(0)?;
                let descending = if self.eat_kw("DESC") {
                    true
                } else {
                    self.eat_kw("ASC");
                    false
                };
                order_by.push(OrderByItem { expr, descending });
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
        }
        let skip = if self.eat_kw("SKIP") {
            Some(self.unsigned("SKIP")?)
        } else {
            None
        };
        let limit = if self.eat_kw("LIMIT") {
            Some(self.unsigned("LIMIT")?)
        } else {
            None
        };
        Ok(ReturnClause {
            distinct,
            items,
            order_by,
            skip,
            limit,
        })
    }

    /// Pratt expression parser.
    fn expr(&mut self, min_bp: u8) -> Result<Expr> {
        let mut left = self.prefix()?;
        loop {
            if self.check_kw("IS") {
                if BP_CMP < min_bp {
                    break;
                }
                self.advance();
                let negated = self.eat_kw("NOT");
                self.expect_kw("NULL")?;
                left = Expr::IsNull {
                    operand: Box::new(left),
                    is_not_null: negated,
                };
                continue;
            }
            let (op, bp) = match self.kind() {
                TokenKind::Keyword(k) if k == "OR" => (BinaryOp::Or, BP_OR),
                TokenKind::Keyword(k) if k == "XOR" => (BinaryOp::Xor, BP_XOR),
                TokenKind::Keyword(k) if k == "AND" => (BinaryOp::And, BP_AND),
                TokenKind::Eq => (BinaryOp::Eq, BP_CMP),
                TokenKind::NotEq => (BinaryOp::NotEq, BP_CMP),
                TokenKind::Lt => (BinaryOp::Lt, BP_CMP),
                TokenKind::Le => (BinaryOp::Le, BP_CMP),
                TokenKind::Gt => (BinaryOp::Gt, BP_CMP),
                TokenKind::Ge => (BinaryOp::Ge, BP_CMP),
                TokenKind::Plus => (BinaryOp::Add, BP_ADD),
                TokenKind::Minus => (BinaryOp::Sub, BP_ADD),
                TokenKind::Star => (BinaryOp::Mul, BP_MUL),
                TokenKind::Slash => (BinaryOp::Div, BP_MUL),
                TokenKind::Percent => (BinaryOp::Mod, BP_MUL),
                _ => break,
            };
            if bp < min_bp {
                break;
            }
            self.advance();
            // Left-associative: right operand binds strictly tighter.
            let right = self.expr(bp + 1)?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn prefix(&mut self) -> Result<Expr> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Int(n) => {
                self.advance();
                Ok(Expr::Literal(Value::Int(n)))
            }
            TokenKind::Float(f) => {
                self.advance();
                Ok(Expr::Literal(Value::Float(f)))
            }
            TokenKind::Str(s) => {
                self.advance();
                Ok(Expr::Literal(Value::string(s)))
            }
            TokenKind::Param(name) => {
                self.advance();
                Ok(Expr::Param(name))
            }
            TokenKind::Keyword(ref k) if k == "NULL" => {
                self.advance();
                Ok(Expr::Literal(Value::Null))
            }
            TokenKind::Keyword(ref k) if k == "TRUE" => {
                self.advance();
                Ok(Expr::Literal(Value::Bool(true)))
            }
            TokenKind::Keyword(ref k) if k == "FALSE" => {
                self.advance();
                Ok(Expr::Literal(Value::Bool(false)))
            }
            TokenKind::Keyword(ref k) if k == "NOT" => {
                self.advance();
                let operand = self.expr(BP_NOT)?;
                Ok(Expr::Unary {
                    op: UnaryOp::Not,
                    operand: Box::new(operand),
                })
            }
            TokenKind::Minus => {
                self.advance();
                let operand = self.expr(BP_UNARY)?;
                Ok(Expr::Unary {
                    op: UnaryOp::Neg,
                    operand: Box::new(operand),
                })
            }
            TokenKind::LParen => {
                self.advance();
                let inner = self.expr(0)?;
                self.expect(&TokenKind::RParen, "')' to close expression")?;
                self.postfix(inner)
            }
            TokenKind::Ident(name) => {
                self.advance();
                let base = Expr::Var {
                    name,
                    span: tok.span,
                };
                self.postfix(base)
            }
            _ => Err(self.error_here("expected expression")),
        }
    }

    fn postfix(&mut self, mut base: Expr) -> Result<Expr> {
        while self.check(&TokenKind::Dot) {
            self.advance();
            let key = self.prop_key()?;
            base = Expr::Prop {
                base: Box::new(base),
                key,
            };
        }
        Ok(base)
    }
}

fn default_alias(expr: &Expr, index: usize) -> String {
    match expr {
        Expr::Var { name, .. } => name.clone(),
        Expr::Prop { base, key } => match base.as_ref() {
            Expr::Var { name, .. } => format!("{name}.{key}"),
            _ => key.clone(),
        },
        _ => format!("col{}", index + 1),
    }
}

fn describe(kind: &TokenKind) -> String {
    match kind {
        TokenKind::Ident(s) => format!("identifier '{s}'"),
        TokenKind::Keyword(s) => format!("keyword {s}"),
        TokenKind::Eof => "end of input".to_owned(),
        other => format!("{other:?}"),
    }
}