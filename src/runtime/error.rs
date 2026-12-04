use std::fmt;

use crate::lexer::Span;

#[derive(Debug, Clone, PartialEq)]
pub enum RuntimeErrorKind {
    DivisionByZero,
    UnboundSymbol(String),
    NotCallable(String),
    ArityMismatch {
        callee: String,
        expected: usize,
        found: usize,
    },
    TypeMismatch {
        expected: &'static str,
        found: String,
    },
    InputExhausted,
    InvalidInput(String),
    UnimplementedAutoDeriv {
        target: String,
        wrt: String,
    },
    StackOverflow,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeError {
    pub kind: RuntimeErrorKind,
    pub span: Option<Span>,
}

impl RuntimeError {
    pub fn new(kind: RuntimeErrorKind, span: Option<Span>) -> Self {
        Self { kind, span }
    }
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(span) = self.span {
            write!(f, "Runtime error at {}:{}: ", span.line, span.column)?;
        } else {
            write!(f, "Runtime error: ")?;
        }
        match &self.kind {
            RuntimeErrorKind::DivisionByZero => write!(f, "division by zero"),
            RuntimeErrorKind::UnboundSymbol(name) => write!(f, "unbound symbol {:?}", name),
            RuntimeErrorKind::NotCallable(ty) => write!(f, "value of type {} is not callable", ty),
            RuntimeErrorKind::ArityMismatch {
                callee,
                expected,
                found,
            } => write!(
                f,
                "arity mismatch calling {:?}: expected {} argument(s), got {}",
                callee, expected, found
            ),
            RuntimeErrorKind::TypeMismatch { expected, found } => {
                write!(f, "expected {}, got {}", expected, found)
            }
            RuntimeErrorKind::InputExhausted => write!(f, "no more input values available"),
            RuntimeErrorKind::InvalidInput(raw) => {
                write!(f, "failed to parse input {:?} as Real", raw)
            }
            RuntimeErrorKind::UnimplementedAutoDeriv { target, wrt } => write!(
                f,
                "automatic differentiation hook for df({}, {}) is not connected yet",
                target, wrt
            ),
            RuntimeErrorKind::StackOverflow => write!(f, "maximum recursion depth exceeded"),
        }
    }
}

impl std::error::Error for RuntimeError {}
