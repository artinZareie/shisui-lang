use std::fmt;

use super::token::Span;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LexErrorKind {
    UnexpectedChar(char),
    UnexpectedSinglePipe,
    UnexpectedSingleAmpersand,
    UnexpectedSingleBracket(char),
    InvalidNumberLiteral(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LexError {
    pub kind: LexErrorKind,
    pub span: Span,
}

impl LexError {
    pub fn new(kind: LexErrorKind, span: Span) -> Self {
        Self { kind, span }
    }
}

impl fmt::Display for LexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Lex error at {}:{}: ", self.span.line, self.span.column)?;
        match &self.kind {
            LexErrorKind::UnexpectedChar(ch) => write!(f, "unexpected character {:?}", ch),
            LexErrorKind::UnexpectedSinglePipe => {
                write!(f, "unexpected '|'; did you mean '||'?")
            }
            LexErrorKind::UnexpectedSingleAmpersand => {
                write!(f, "unexpected '&'; did you mean '&&'?")
            }
            LexErrorKind::UnexpectedSingleBracket(ch) => {
                write!(f, "unexpected '{}'; specifiers use '[[' and ']]'", ch)
            }
            LexErrorKind::InvalidNumberLiteral(lit) => {
                write!(f, "invalid numeric literal {:?}", lit)
            }
        }
    }
}

impl std::error::Error for LexError {}
