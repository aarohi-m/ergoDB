//! Recursive-descent and Pratt parser for ErgoQL.

use ergo_core::{ErgoError, Result, SourceSpan, Value};

use crate::ast::{
    BinaryOp, Clause, CreateClause, CreateIndex, DeleteClause, DropIndex, ExecutionMode, Expr,
    MatchClause, NodePattern, OrderByItem, Pattern, ProjectionItem, Query, RelationshipDirection,
    RelationshipPattern, RemoveClause, RemoveItem, ReturnClause, SetClause, SetItem, ShowKind,
    Statement, StatementBody, TxnCommand, UnaryOp, VarLenBounds,
};
use crate::lexer::{Token, TokenKind, lex};

/// Parses one ErgoQL statement (an optional trailing `;` is allowed).
///
/// # Errors
/// Returns [`ErgoError::Syntax`] with the offending [`SourceSpan`] on any grammar violation.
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

    fn check_next(&self, kind: &TokenKind) -> bool {
        self.tokens
            .get(self.pos + 1)
            .is_some_and(|t| &t.kind == kind)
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
        ErgoError::Syntax {
            message: format!("{msg} (found {})", describe(self.kind())),
            span: Some(self.span()),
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

        let body = if self.eat_kw("BEGIN") {
            StatementBody::Txn(TxnCommand::Begin)
        } else if self.eat_kw("COMMIT") {
            StatementBody::Txn(TxnCommand::Commit)
        } else if self.eat_kw("ROLLBACK") {
            StatementBody::Txn(TxnCommand::Rollback)
        } else if self.check_kw("DROP") {
            StatementBody::DropIndex(self.drop_index()?)
        } else if self.check_kw("SHOW") {
            StatementBody::Show(self.show_stmt()?)
        } else if self.check_kw("CREATE") {
            if self.is_create_index() {
                StatementBody::CreateIndex(self.create_index()?)
            } else {
                StatementBody::Query(Box::new(self.query()?))
            }
        } else if self.check_kw("MATCH") || self.check_kw("OPTIONAL") {
            StatementBody::Query(Box::new(self.query()?))
        } else {
            return Err(self.error_here(
                "expected MATCH, OPTIONAL MATCH, CREATE, DROP INDEX, SHOW, BEGIN, COMMIT, or ROLLBACK",
            ));
        };

        Ok(Statement { mode, body })
    }

    fn is_create_index(&self) -> bool {
        matches!(
            self.tokens.get(self.pos + 1).map(|t| &t.kind),
            Some(TokenKind::Keyword(k)) if k == "INDEX" || k == "UNIQUE"
        )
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
        let mut props = vec![self.prop_key()?];
        while self.eat(&TokenKind::Comma) {
            props.push(self.prop_key()?);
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

    fn drop_index(&mut self) -> Result<DropIndex> {
        let start = self.span();
        self.expect_kw("DROP")?;
        self.expect_kw("INDEX")?;
        let (name, end) = self.ident("index name")?;
        Ok(DropIndex {
            name,
            span: SourceSpan::new(start.start, end.end, start.line, start.column),
        })
    }

    fn show_stmt(&mut self) -> Result<ShowKind> {
        self.expect_kw("SHOW")?;
        if self.eat_kw("INDEXES") {
            Ok(ShowKind::Indexes)
        } else if self.eat_kw("CONSTRAINTS") {
            Ok(ShowKind::Constraints)
        } else if self.eat_kw("SCHEMA") {
            Ok(ShowKind::Schema)
        } else {
            Err(self.error_here("expected INDEXES, CONSTRAINTS, or SCHEMA after SHOW"))
        }
    }

    fn query(&mut self) -> Result<Query> {
        let mut clauses = Vec::new();
        let mut has_write = false;

        loop {
            if self.check_kw("OPTIONAL") {
                self.advance();
                clauses.push(Clause::Match(self.match_clause(true)?));
            } else if self.check_kw("MATCH") {
                clauses.push(Clause::Match(self.match_clause(false)?));
            } else if self.check_kw("CREATE") {
                has_write = true;
                clauses.push(Clause::Create(self.create_clause()?));
            } else if self.check_kw("SET") {
                has_write = true;
                clauses.push(Clause::Set(self.set_clause()?));
            } else if self.check_kw("REMOVE") {
                has_write = true;
                clauses.push(Clause::Remove(self.remove_clause()?));
            } else if self.check_kw("DETACH") || self.check_kw("DELETE") {
                has_write = true;
                clauses.push(Clause::Delete(self.delete_clause()?));
            } else {
                break;
            }
        }

        let return_clause = if self.check_kw("RETURN") {
            Some(self.return_clause()?)
        } else if has_write {
            None
        } else {
            return Err(self.error_here("expected RETURN clause for read query"));
        };

        Ok(Query {
            clauses,
            return_clause,
        })
    }

    fn match_clause(&mut self, optional: bool) -> Result<MatchClause> {
        self.expect_kw("MATCH")?;
        let patterns = self.pattern_list()?;
        let where_clause = if self.eat_kw("WHERE") {
            Some(self.expr(0)?)
        } else {
            None
        };
        Ok(MatchClause {
            optional,
            patterns,
            where_clause,
        })
    }

    fn create_clause(&mut self) -> Result<CreateClause> {
        self.expect_kw("CREATE")?;
        let patterns = self.pattern_list()?;
        Ok(CreateClause { patterns })
    }

    fn set_clause(&mut self) -> Result<SetClause> {
        self.expect_kw("SET")?;
        let mut items = Vec::new();
        loop {
            let (var, start) = self.ident("variable name")?;
            self.expect(&TokenKind::Dot, "'.' in SET assignment")?;
            let key = self.prop_key()?;
            self.expect(&TokenKind::Eq, "'=' in SET assignment")?;
            let value = self.expr(0)?;
            let end = self.span();
            items.push(SetItem {
                var,
                key,
                value,
                span: SourceSpan::new(
                    start.start,
                    end.start.max(start.end),
                    start.line,
                    start.column,
                ),
            });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        Ok(SetClause { items })
    }

    fn remove_clause(&mut self) -> Result<RemoveClause> {
        self.expect_kw("REMOVE")?;
        let mut items = Vec::new();
        loop {
            let (var, start) = self.ident("variable name")?;
            self.expect(&TokenKind::Dot, "'.' in REMOVE item")?;
            let key = self.prop_key()?;
            let end = self.span();
            items.push(RemoveItem {
                var,
                key,
                span: SourceSpan::new(
                    start.start,
                    end.start.max(start.end),
                    start.line,
                    start.column,
                ),
            });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        Ok(RemoveClause { items })
    }

    fn delete_clause(&mut self) -> Result<DeleteClause> {
        let detach = self.eat_kw("DETACH");
        self.expect_kw("DELETE")?;
        let mut targets = vec![self.ident("variable to delete")?];
        while self.eat(&TokenKind::Comma) {
            targets.push(self.ident("variable to delete")?);
        }
        Ok(DeleteClause { detach, targets })
    }

    fn pattern_list(&mut self) -> Result<Vec<Pattern>> {
        let mut patterns = vec![self.pattern()?];
        while self.eat(&TokenKind::Comma) {
            patterns.push(self.pattern()?);
        }
        Ok(patterns)
    }

    fn pattern(&mut self) -> Result<Pattern> {
        let start = self.node_pattern()?;
        let mut hops = Vec::new();
        while matches!(self.kind(), TokenKind::Minus | TokenKind::Lt) {
            let rel = self.rel_pattern()?;
            let next = self.node_pattern()?;
            hops.push((rel, next));
        }
        Ok(Pattern { start, hops })
    }

    fn node_pattern(&mut self) -> Result<NodePattern> {
        let start = self
            .expect(&TokenKind::LParen, "'(' to start node pattern")?
            .span;
        let var = if matches!(self.kind(), TokenKind::Ident(_)) {
            Some(self.ident("variable")?.0)
        } else {
            None
        };
        let mut labels = Vec::new();
        while self.eat(&TokenKind::Colon) {
            labels.push(self.ident("label name")?.0);
        }
        let props = if self.check(&TokenKind::LBrace) {
            self.prop_map()?
        } else {
            Vec::new()
        };
        let end = self
            .expect(&TokenKind::RParen, "')' to close node pattern")?
            .span;
        Ok(NodePattern {
            var,
            labels,
            props,
            span: SourceSpan::new(start.start, end.end, start.line, start.column),
        })
    }

    fn prop_map(&mut self) -> Result<Vec<(String, Expr)>> {
        self.expect(&TokenKind::LBrace, "'{' to start property map")?;
        let mut props = Vec::new();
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
        Ok(props)
    }

    fn prop_key(&mut self) -> Result<String> {
        match self.kind().clone() {
            TokenKind::Ident(name) | TokenKind::Str(name) => {
                self.advance();
                Ok(name)
            }
            // Allow keywords as property keys (e.g. `{type: "doc"}` or `n.order`).
            TokenKind::Keyword(kw) => {
                self.advance();
                Ok(kw.to_ascii_lowercase())
            }
            _ => Err(self.error_here("expected property key")),
        }
    }

    fn rel_pattern(&mut self) -> Result<RelationshipPattern> {
        let start = self.span();
        let left_arrow = self.eat(&TokenKind::Lt);
        self.expect(&TokenKind::Minus, "'-' in relationship pattern")?;
        self.expect(&TokenKind::LBracket, "'[' in relationship pattern")?;

        let var = if matches!(self.kind(), TokenKind::Ident(_)) {
            Some(self.ident("relationship variable")?.0)
        } else {
            None
        };
        let edge_type = if self.eat(&TokenKind::Colon) {
            Some(self.ident("relationship type")?.0)
        } else {
            None
        };
        let var_len = if self.eat(&TokenKind::Star) {
            Some(self.var_len_bounds()?)
        } else {
            None
        };
        let props = if self.check(&TokenKind::LBrace) {
            self.prop_map()?
        } else {
            Vec::new()
        };

        self.expect(&TokenKind::RBracket, "']' in relationship pattern")?;
        let end_dash = self
            .expect(&TokenKind::Minus, "'-' after relationship")?
            .span;

        let (direction, end) = if left_arrow {
            if self.check(&TokenKind::Gt) {
                return Err(self.error_here(
                    "double-headed arrow '<-[...]->' is invalid; use '<-', '->', or undirected '-'",
                ));
            }
            (RelationshipDirection::Left, end_dash)
        } else if self.check(&TokenKind::Gt) {
            let gt = self.advance().span;
            (RelationshipDirection::Right, gt)
        } else {
            (RelationshipDirection::Undirected, end_dash)
        };

        Ok(RelationshipPattern {
            var,
            edge_type,
            var_len,
            props,
            direction,
            span: SourceSpan::new(start.start, end.end, start.line, start.column),
        })
    }

    fn var_len_bounds(&mut self) -> Result<VarLenBounds> {
        let span = self.span();
        if self.eat(&TokenKind::DotDot) {
            let max = if matches!(self.kind(), TokenKind::Int(_)) {
                Some(self.unsigned("maximum path length")?)
            } else {
                None
            };
            return Ok(VarLenBounds { min: 1, max });
        }
        if matches!(self.kind(), TokenKind::Int(_)) {
            let first = self.unsigned("minimum path length")?;
            if self.eat(&TokenKind::DotDot) {
                let max = if matches!(self.kind(), TokenKind::Int(_)) {
                    Some(self.unsigned("maximum path length")?)
                } else {
                    None
                };
                if let Some(m) = max
                    && first > m
                {
                    return Err(ErgoError::Syntax {
                        message: format!(
                            "invalid path range *{first}..{m}: minimum exceeds maximum"
                        ),
                        span: Some(span),
                    });
                }
                Ok(VarLenBounds { min: first, max })
            } else {
                Ok(VarLenBounds {
                    min: first,
                    max: Some(first),
                })
            }
        } else {
            Ok(VarLenBounds { min: 1, max: None })
        }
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
            if self.check_kw("STARTS") {
                if BP_CMP < min_bp {
                    break;
                }
                self.advance();
                self.expect_kw("WITH")?;
                let right = self.expr(BP_CMP + 1)?;
                left = Expr::Binary {
                    op: BinaryOp::StartsWith,
                    left: Box::new(left),
                    right: Box::new(right),
                };
                continue;
            }
            if self.check_kw("ENDS") {
                if BP_CMP < min_bp {
                    break;
                }
                self.advance();
                self.expect_kw("WITH")?;
                let right = self.expr(BP_CMP + 1)?;
                left = Expr::Binary {
                    op: BinaryOp::EndsWith,
                    left: Box::new(left),
                    right: Box::new(right),
                };
                continue;
            }
            let (op, bp) = match self.kind() {
                TokenKind::Keyword(k) if k == "OR" => (BinaryOp::Or, BP_OR),
                TokenKind::Keyword(k) if k == "XOR" => (BinaryOp::Xor, BP_XOR),
                TokenKind::Keyword(k) if k == "AND" => (BinaryOp::And, BP_AND),
                TokenKind::Keyword(k) if k == "IN" => (BinaryOp::In, BP_CMP),
                TokenKind::Keyword(k) if k == "CONTAINS" => (BinaryOp::Contains, BP_CMP),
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
            TokenKind::LBracket => {
                self.advance();
                let mut elems = Vec::new();
                if !self.check(&TokenKind::RBracket) {
                    loop {
                        elems.push(self.expr(0)?);
                        if !self.eat(&TokenKind::Comma) {
                            break;
                        }
                    }
                }
                self.expect(&TokenKind::RBracket, "']' to close list literal")?;
                Ok(Expr::List(elems))
            }
            TokenKind::LBrace => Ok(Expr::Map(self.prop_map()?)),
            TokenKind::LParen => {
                self.advance();
                let inner = self.expr(0)?;
                self.expect(&TokenKind::RParen, "')' to close expression")?;
                self.postfix(inner)
            }
            TokenKind::Ident(name) => {
                if self.check_next(&TokenKind::LParen) {
                    self.advance();
                    self.func_call(name, tok.span)
                } else {
                    self.advance();
                    let base = Expr::Var {
                        name,
                        span: tok.span,
                    };
                    self.postfix(base)
                }
            }
            _ => Err(self.error_here("expected expression")),
        }
    }

    fn func_call(&mut self, name: String, start: SourceSpan) -> Result<Expr> {
        self.expect(&TokenKind::LParen, "'(' in function call")?;
        let upper = name.to_ascii_uppercase();
        if self.eat(&TokenKind::Star) {
            let end = self.expect(&TokenKind::RParen, "')' after '*'")?.span;
            return self.postfix(Expr::FuncCall {
                name: upper,
                distinct: false,
                args: Vec::new(),
                star: true,
                span: SourceSpan::new(start.start, end.end, start.line, start.column),
            });
        }
        let distinct = self.eat_kw("DISTINCT");
        let mut args = Vec::new();
        if !self.check(&TokenKind::RParen) {
            loop {
                args.push(self.expr(0)?);
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
        }
        let end = self
            .expect(&TokenKind::RParen, "')' to close function call")?
            .span;
        self.postfix(Expr::FuncCall {
            name: upper,
            distinct,
            args,
            star: false,
            span: SourceSpan::new(start.start, end.end, start.line, start.column),
        })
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
        Expr::FuncCall {
            name,
            distinct,
            star,
            args,
            ..
        } => {
            if *star {
                format!("{name}(*)")
            } else if *distinct && let Some(a) = args.first() {
                format!("{name}(DISTINCT {})", default_alias(a, index))
            } else if args.len() == 1 {
                format!("{name}({})", default_alias(&args[0], index))
            } else {
                format!("{name}()")
            }
        }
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
