use std::fmt;

use crate::lexer::Span;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SemanticErrorKind {
    UndefinedIdentifier(String),
    DuplicateDefinition {
        name: String,
        previous_span: Span,
    },
    DuplicateParameter {
        name: String,
    },
    CannotReassignImmutable {
        name: String,
        original_span: Span,
    },
    ArityMismatch {
        callee: String,
        expected: usize,
        found: usize,
    },
    NotCallable {
        found_type: String,
    },
    TypeMismatch {
        context: String,
        expected: String,
        found: String,
    },
    InfiniteType,
    InvalidDerivTarget {
        name: String,
        reason: String,
    },
    InvalidTrustMeRule {
        target: String,
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticError {
    pub kind: SemanticErrorKind,
    pub span: Span,
}

impl SemanticError {
    pub fn new(kind: SemanticErrorKind, span: Span) -> Self {
        Self { kind, span }
    }
}

impl fmt::Display for SemanticError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Semantic error at {}:{}: ",
            self.span.line, self.span.column
        )?;
        match &self.kind {
            SemanticErrorKind::UndefinedIdentifier(name) => {
                write!(f, "undefined identifier {:?}", name)
            }
            SemanticErrorKind::DuplicateDefinition {
                name,
                previous_span,
            } => write!(
                f,
                "duplicate definition of {:?} in the same scope (previously defined at {}:{})",
                name, previous_span.line, previous_span.column
            ),
            SemanticErrorKind::DuplicateParameter { name } => {
                write!(f, "duplicate parameter {:?} in function signature", name)
            }
            SemanticErrorKind::CannotReassignImmutable {
                name,
                original_span,
            } => write!(
                f,
                "cannot redefine immutable binding {:?} (defined at {}:{}); only 'output' may be reassigned",
                name, original_span.line, original_span.column
            ),
            SemanticErrorKind::ArityMismatch {
                callee,
                expected,
                found,
            } => write!(
                f,
                "arity mismatch calling {:?}: expected {} argument(s), got {}",
                callee, expected, found
            ),
            SemanticErrorKind::NotCallable { found_type } => {
                write!(f, "cannot call non-function value of type {}", found_type)
            }
            SemanticErrorKind::TypeMismatch {
                context,
                expected,
                found,
            } => write!(
                f,
                "type mismatch in {}: expected {}, found {}",
                context, expected, found
            ),
            SemanticErrorKind::InfiniteType => {
                write!(
                    f,
                    "cannot construct infinite recursive type during inference"
                )
            }
            SemanticErrorKind::InvalidDerivTarget { name, reason } => {
                write!(f, "invalid derivative target {:?}: {}", name, reason)
            }
            SemanticErrorKind::InvalidTrustMeRule { target, reason } => {
                write!(
                    f,
                    "invalid trust_me derivative rule for {:?}: {}",
                    target, reason
                )
            }
        }
    }
}

impl std::error::Error for SemanticError {}
