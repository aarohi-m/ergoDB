//! Source span metadata for query parsing, semantic analysis, and diagnostics.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Byte offsets and 1-based line/column position inside a query string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SourceSpan {
    /// Inclusive starting byte offset.
    pub start: usize,
    /// Exclusive ending byte offset.
    pub end: usize,
    /// 1-based starting line number.
    pub line: usize,
    /// 1-based starting column number (in Unicode scalar values).
    pub column: usize,
}

impl SourceSpan {
    /// Constructs a new `SourceSpan`.
    #[must_use]
    pub const fn new(start: usize, end: usize, line: usize, column: usize) -> Self {
        Self {
            start,
            end,
            line,
            column,
        }
    }

    /// Renders a single-line source excerpt with a caret underline for terminal diagnostics.
    #[must_use]
    pub fn render_snippet(&self, source: &str) -> String {
        let target_line = self.line.saturating_sub(1);
        let Some(line_text) = source.lines().nth(target_line) else {
            return String::new();
        };
        let col_offset = self.column.saturating_sub(1).min(line_text.chars().count());
        let span_chars = if self.end > self.start && self.end <= source.len() {
            source[self.start..self.end]
                .chars()
                .take_while(|c| *c != '\n')
                .count()
                .max(1)
        } else {
            1
        };
        let max_caret = line_text.chars().count().saturating_sub(col_offset).max(1);
        let caret_len = span_chars.min(max_caret);
        let line_num = self.line.to_string();
        let pad = " ".repeat(line_num.len());
        let spaces = " ".repeat(col_offset);
        let carets = "^".repeat(caret_len);
        format!("{line_num} | {line_text}\n{pad} | {spaces}{carets}")
    }
}

impl fmt::Display for SourceSpan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.line, self.column)
    }
}
