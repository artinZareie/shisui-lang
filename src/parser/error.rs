use std::fmt;

use crate::lexer::{Span, TokenKind};

#[derive(Debug, Clone, PartialEq)]
pub enum ParseErrorKind {
    UnexpectedToken {
        expected: String,
        found: TokenKind,
        lexeme: String,
    },
    UnexpectedEof {
        expected: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParseError {
    pub kind: ParseErrorKind,
    pub span: Span,
}

impl ParseError {
    pub fn unexpected(
        expected: impl Into<String>,
        found: TokenKind,
        lexeme: impl Into<String>,
        span: Span,
    ) -> Self {
        Self {
            kind: ParseErrorKind::UnexpectedToken {
                expected: expected.into(),
                found,
                lexeme: lexeme.into(),
            },
            span,
        }
    }

    pub fn unexpected_eof(expected: impl Into<String>, span: Span) -> Self {
        Self {
            kind: ParseErrorKind::UnexpectedEof {
                expected: expected.into(),
            },
            span,
        }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Parse error at {}:{}: ",
            self.span.line, self.span.column
        )?;
        match &self.kind {
            ParseErrorKind::UnexpectedToken {
                expected,
                found,
                lexeme,
            } => {
                if *found == TokenKind::Eof {
                    write!(f, "expected {}, found end of file", expected)
                } else {
                    write!(f, "expected {}, found {:?} ({:?})", expected, found, lexeme)
                }
            }
            ParseErrorKind::UnexpectedEof { expected } => {
                write!(f, "unexpected end of file; expected {}", expected)
            }
        }
    }
}

impl std::error::Error for ParseError {}
