use chumsky::prelude::*;
use std::{fmt, ops::Range};

/// Byte ranges are zero-based and end-exclusive. Lines and Unicode character
/// columns are one-based so callers can highlight a token in the original FIS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub span: Range<usize>,
    pub line: usize,
    pub column: usize,
    pub message: String,
    pub expected: Vec<String>,
    pub found: Option<String>,
}

impl Diagnostic {
    fn new(text: &str, span: Range<usize>, message: String) -> Self {
        let prefix = &text[..span.start];
        let line = prefix.bytes().filter(|&b| b == b'\n').count() + 1;
        let column = prefix
            .rsplit('\n')
            .next()
            .unwrap_or_default()
            .chars()
            .count()
            + 1;
        Self {
            span,
            line,
            column,
            message,
            expected: vec![],
            found: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub diagnostics: Vec<Diagnostic>,
}
impl ParseError {
    pub(super) fn too_large(text: &str) -> Self {
        let at = text.floor_char_boundary(crate::MAX_BYTES);
        Self {
            diagnostics: vec![Diagnostic::new(
                text,
                at..text.len(),
                format!("sheet exceeds {} bytes", crate::MAX_BYTES),
            )],
        }
    }

    pub(super) fn from_errors<T: fmt::Display>(text: &str, errors: Vec<Rich<'_, T>>) -> Self {
        // Bound diagnostic formatting work for intentionally malformed layers.
        let mut errors = errors;
        errors.sort_by_key(|e| e.span().start);
        let diagnostics = errors
            .into_iter()
            .take(8)
            .map(|e| {
                let mut issue = Diagnostic::new(text, e.span().into_range(), e.to_string());
                issue.expected = e.expected().map(ToString::to_string).collect();
                issue.found = e.found().map(ToString::to_string);
                issue
            })
            .collect();
        Self { diagnostics }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, d) in self.diagnostics.iter().enumerate() {
            if i != 0 {
                writeln!(f)?;
            }
            write!(
                f,
                "FIS {}:{} (byte {}) — {}",
                d.line, d.column, d.span.start, d.message
            )?;
        }
        Ok(())
    }
}
impl std::error::Error for ParseError {}
