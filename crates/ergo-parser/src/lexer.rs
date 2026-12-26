//! Span-tracked UTF-8 lexer for ErgoQL.

use ergo_core::{ErgoError, Result, SourceSpan};

/// Token variant produced by [`lex`].
#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    /// Unquoted identifier.
    Ident(String),
    /// Case-insensitive language keyword normalized to uppercase.
    Keyword(String),
    /// Signed 64-bit integer literal.
    Int(i64),
    /// 64-bit floating-point literal.
    Float(f64),
    /// Decoded string literal (`"..."` or `'...'`).
    Str(String),
    /// Query parameter name (without leading `$`).
    Param(String),
    /// `:`
    Colon,
    /// `,`
    Comma,
    /// `.`
    Dot,
    /// `..` (range separator for variable-length path bounds).
    DotDot,
    /// `;`
    Semicolon,
    /// `(`
    LParen,
    /// `)`
    RParen,
    /// `[`
    LBracket,
    /// `]`
    RBracket,
    /// `{`
    LBrace,
    /// `}`
    RBrace,
    /// `+`
    Plus,
    /// `-`
    Minus,
    /// `*`
    Star,
    /// `/`
    Slash,
    /// `%`
    Percent,
    /// `=`
    Eq,
    /// `<>` or `!=`
    NotEq,
    /// `<`
    Lt,
    /// `<=`
    Le,
    /// `>`
    Gt,
    /// `>=`
    Ge,
    /// Synthetic end-of-input marker.
    Eof,
}

/// A token paired with its [`SourceSpan`].
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    /// Token variant and payload.
    pub kind: TokenKind,
    /// Source byte offsets and 1-based line/column position.
    pub span: SourceSpan,
}

const KEYWORDS: &[&str] = &[
    "ALL",
    "AND",
    "AS",
    "ASC",
    "BEGIN",
    "BY",
    "CALL",
    "COMMIT",
    "CONSTRAINT",
    "CONSTRAINTS",
    "CONTAINS",
    "CREATE",
    "DELETE",
    "DESC",
    "DETACH",
    "DISTINCT",
    "DROP",
    "ENDS",
    "EXPLAIN",
    "FALSE",
    "IN",
    "INDEX",
    "INDEXES",
    "IS",
    "LIMIT",
    "MATCH",
    "MERGE",
    "NOT",
    "NULL",
    "ON",
    "OPTIONAL",
    "OR",
    "ORDER",
    "PROFILE",
    "REMOVE",
    "RETURN",
    "ROLLBACK",
    "SCHEMA",
    "SET",
    "SHOW",
    "SKIP",
    "STARTS",
    "TRUE",
    "UNION",
    "UNIQUE",
    "UNWIND",
    "WHERE",
    "WITH",
    "XOR",
];

fn is_keyword(upper: &str) -> bool {
    KEYWORDS.binary_search(&upper).is_ok()
}

struct Lexer<'a> {
    src: &'a str,
    pos: usize,
    line: usize,
    col: usize,
}

impl<'a> Lexer<'a> {
    const fn new(src: &'a str) -> Self {
        Self {
            src,
            pos: 0,
            line: 1,
            col: 1,
        }
    }

    fn peek(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn peek_next(&self) -> Option<char> {
        let mut it = self.src[self.pos..].chars();
        it.next()?;
        it.next()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += ch.len_utf8();
        if ch == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(ch)
    }

    fn syntax_err(
        &self,
        start: usize,
        line: usize,
        col: usize,
        msg: impl Into<String>,
    ) -> ErgoError {
        ErgoError::Syntax {
            message: msg.into(),
            span: Some(SourceSpan::new(start, self.pos.max(start), line, col)),
        }
    }

    fn skip_ws_and_comments(&mut self) -> Result<()> {
        loop {
            match self.peek() {
                Some(c) if c.is_whitespace() => {
                    self.bump();
                }
                Some('-') if self.peek_next() == Some('-') => {
                    self.skip_line_comment();
                }
                Some('/') if self.peek_next() == Some('/') => {
                    self.skip_line_comment();
                }
                Some('/') if self.peek_next() == Some('*') => {
                    let (start, line, col) = (self.pos, self.line, self.col);
                    self.bump();
                    self.bump();
                    let mut closed = false;
                    while let Some(c) = self.bump() {
                        if c == '*' && self.peek() == Some('/') {
                            self.bump();
                            closed = true;
                            break;
                        }
                    }
                    if !closed {
                        return Err(self.syntax_err(
                            start,
                            line,
                            col,
                            "unterminated block comment",
                        ));
                    }
                }
                _ => break,
            }
        }
        Ok(())
    }

    fn skip_line_comment(&mut self) {
        self.bump();
        self.bump();
        while let Some(c) = self.peek() {
            if c == '\n' {
                break;
            }
            self.bump();
        }
    }

    fn read_ident_like(&mut self) -> String {
        let start = self.pos;
        while let Some(c) = self.peek() {
            if c.is_ascii_alphanumeric() || c == '_' {
                self.bump();
            } else {
                break;
            }
        }
        self.src[start..self.pos].to_owned()
    }

    fn read_string(&mut self, quote: char) -> Result<String> {
        let (start, line, col) = (self.pos, self.line, self.col);
        self.bump(); // opening quote
        let mut out = String::new();
        while let Some(c) = self.bump() {
            if c == quote {
                return Ok(out);
            }
            if c == '\\' {
                let esc = self.bump().ok_or_else(|| {
                    self.syntax_err(start, line, col, "unterminated escape sequence in string")
                })?;
                match esc {
                    '\\' => out.push('\\'),
                    '"' => out.push('"'),
                    '\'' => out.push('\''),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    '0' => out.push('\0'),
                    'u' => out.push(self.read_unicode_escape(start, line, col)?),
                    other => {
                        return Err(self.syntax_err(
                            self.pos.saturating_sub(other.len_utf8()),
                            self.line,
                            self.col.saturating_sub(1),
                            format!("unknown string escape '\\{other}'"),
                        ));
                    }
                }
            } else {
                out.push(c);
            }
        }
        Err(self.syntax_err(start, line, col, "unterminated string literal"))
    }

    fn read_unicode_escape(&mut self, start: usize, line: usize, col: usize) -> Result<char> {
        if self.bump() != Some('{') {
            return Err(self.syntax_err(start, line, col, "expected '{' after '\\u'"));
        }
        let hex_start = self.pos;
        while let Some(c) = self.peek() {
            if c == '}' {
                break;
            }
            self.bump();
        }
        let hex = &self.src[hex_start..self.pos];
        if self.bump() != Some('}') {
            return Err(self.syntax_err(start, line, col, "unterminated '\\u{...}' escape"));
        }
        let code = u32::from_str_radix(hex, 16).map_err(|_| {
            self.syntax_err(
                start,
                line,
                col,
                format!("invalid unicode escape '\\u{{{hex}}}'"),
            )
        })?;
        char::from_u32(code).ok_or_else(|| {
            self.syntax_err(
                start,
                line,
                col,
                format!("out-of-range unicode scalar '\\u{{{hex}}}'"),
            )
        })
    }

    fn read_number(&mut self) -> Result<TokenKind> {
        let (start, line, col) = (self.pos, self.line, self.col);
        let mut is_float = false;

        while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
            self.bump();
        }

        // Distinguish decimal point `3.14` from range operator `1..3`.
        if self.peek() == Some('.')
            && self.peek_next() != Some('.')
            && matches!(self.peek_next(), Some(c) if c.is_ascii_digit())
        {
            is_float = true;
            self.bump(); // '.'
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.bump();
            }
        }

        if matches!(self.peek(), Some('e' | 'E')) {
            is_float = true;
            self.bump();
            if matches!(self.peek(), Some('+' | '-')) {
                self.bump();
            }
            let exp_start = self.pos;
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.bump();
            }
            if self.pos == exp_start {
                return Err(self.syntax_err(start, line, col, "expected digits in exponent"));
            }
        }

        let raw = &self.src[start..self.pos];
        if is_float {
            let val = raw.parse::<f64>().map_err(|_| {
                self.syntax_err(start, line, col, format!("invalid float literal '{raw}'"))
            })?;
            Ok(TokenKind::Float(val))
        } else {
            let val = raw.parse::<i64>().map_err(|_| {
                self.syntax_err(
                    start,
                    line,
                    col,
                    format!("integer literal '{raw}' out of 64-bit signed range"),
                )
            })?;
            Ok(TokenKind::Int(val))
        }
    }

    fn next_token(&mut self) -> Result<Token> {
        self.skip_ws_and_comments()?;
        let (start, line, col) = (self.pos, self.line, self.col);
        let Some(c) = self.peek() else {
            return Ok(Token {
                kind: TokenKind::Eof,
                span: SourceSpan::new(start, start, line, col),
            });
        };

        let kind = match c {
            ':' => {
                self.bump();
                TokenKind::Colon
            }
            ',' => {
                self.bump();
                TokenKind::Comma
            }
            '.' => {
                self.bump();
                if self.peek() == Some('.') {
                    self.bump();
                    TokenKind::DotDot
                } else {
                    TokenKind::Dot
                }
            }
            ';' => {
                self.bump();
                TokenKind::Semicolon
            }
            '(' => {
                self.bump();
                TokenKind::LParen
            }
            ')' => {
                self.bump();
                TokenKind::RParen
            }
            '[' => {
                self.bump();
                TokenKind::LBracket
            }
            ']' => {
                self.bump();
                TokenKind::RBracket
            }
            '{' => {
                self.bump();
                TokenKind::LBrace
            }
            '}' => {
                self.bump();
                TokenKind::RBrace
            }
            '+' => {
                self.bump();
                TokenKind::Plus
            }
            '-' => {
                self.bump();
                TokenKind::Minus
            }
            '*' => {
                self.bump();
                TokenKind::Star
            }
            '/' => {
                self.bump();
                TokenKind::Slash
            }
            '%' => {
                self.bump();
                TokenKind::Percent
            }
            '=' => {
                self.bump();
                TokenKind::Eq
            }
            '<' => {
                self.bump();
                match self.peek() {
                    Some('=') => {
                        self.bump();
                        TokenKind::Le
                    }
                    Some('>') => {
                        self.bump();
                        TokenKind::NotEq
                    }
                    _ => TokenKind::Lt,
                }
            }
            '>' => {
                self.bump();
                if self.peek() == Some('=') {
                    self.bump();
                    TokenKind::Ge
                } else {
                    TokenKind::Gt
                }
            }
            '!' if self.peek_next() == Some('=') => {
                self.bump();
                self.bump();
                TokenKind::NotEq
            }
            '"' | '\'' => TokenKind::Str(self.read_string(c)?),
            '$' => {
                self.bump();
                match self.peek() {
                    Some(ch) if ch.is_ascii_alphabetic() || ch == '_' => {
                        TokenKind::Param(self.read_ident_like())
                    }
                    _ => {
                        return Err(self.syntax_err(
                            start,
                            line,
                            col,
                            "expected parameter name after '$'",
                        ));
                    }
                }
            }
            ch if ch.is_ascii_digit() => self.read_number()?,
            ch if ch.is_ascii_alphabetic() || ch == '_' => {
                let ident = self.read_ident_like();
                let upper = ident.to_ascii_uppercase();
                if is_keyword(&upper) {
                    TokenKind::Keyword(upper)
                } else {
                    TokenKind::Ident(ident)
                }
            }
            other => {
                self.bump();
                return Err(self.syntax_err(
                    start,
                    line,
                    col,
                    format!("unexpected character '{other}'"),
                ));
            }
        };

        Ok(Token {
            kind,
            span: SourceSpan::new(start, self.pos, line, col),
        })
    }
}

/// Tokenizes an ErgoQL query string into a vector of [`Token`] ending with [`TokenKind::Eof`].
///
/// # Errors
/// Returns [`ErgoError::Syntax`] with an exact [`SourceSpan`] for unexpected characters,
/// unterminated strings/comments, invalid escapes, or out-of-range numeric literals.
pub fn lex(src: &str) -> Result<Vec<Token>> {
    let mut lexer = Lexer::new(src);
    let mut tokens = Vec::new();
    loop {
        let tok = lexer.next_token()?;
        let done = matches!(tok.kind, TokenKind::Eof);
        tokens.push(tok);
        if done {
            break;
        }
    }
    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use super::KEYWORDS;

    #[test]
    fn keywords_are_strictly_sorted_for_binary_search() {
        assert!(KEYWORDS.windows(2).all(|w| w[0] < w[1]));
    }
}
