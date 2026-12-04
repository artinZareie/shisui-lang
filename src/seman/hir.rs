use num_bigint::BigInt;

use crate::lexer::Span;
use crate::parser::{BinaryOp, UnaryOp};

use super::symbol::{DerivOrigin, DerivativeTable, ScopeId, SymbolId, SymbolTable};
use super::types::Type;

#[derive(Debug, Clone)]
pub enum FuncBodyKind {
    Explicit(HirBlock),
    AutoDeriv {
        target: SymbolId,
        wrt: String,
    },
}

#[derive(Debug, Clone)]
pub struct HirProgram {
    pub defs: Vec<HirFuncDef>,
    pub symbols: SymbolTable,
    pub derivatives: DerivativeTable,
    pub top_scope: ScopeId,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct HirFuncDef {
    pub symbol: SymbolId,
    pub specifiers: Vec<String>,
    pub params: Vec<SymbolId>,
    pub body: FuncBodyKind,
    pub origin: Option<DerivOrigin>,
    pub ty: Type,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum HirBlock {
    Let {
        scope: ScopeId,
        bindings: Vec<HirFuncDef>,
        body: Box<HirBlock>,
        ty: Type,
        span: Span,
    },
    Expr(Box<HirExpr>),
}

impl HirBlock {
    pub fn ty(&self) -> &Type {
        match self {
            HirBlock::Let { ty, .. } => ty,
            HirBlock::Expr(expr) => &expr.ty,
        }
    }

    pub fn span(&self) -> Span {
        match self {
            HirBlock::Let { span, .. } => *span,
            HirBlock::Expr(expr) => expr.span,
        }
    }
}

#[derive(Debug, Clone)]
pub struct HirExpr {
    pub kind: HirExprKind,
    pub ty: Type,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum HirExprKind {
    IntLit(BigInt),
    FloatLit(f64),
    SymbolRef(SymbolId),

    DerivExpr {
        expr: Box<HirExpr>,
        wrt: SymbolId,
    },

    Call {
        callee: Box<HirExpr>,
        args: Vec<HirExpr>,
    },

    Unary {
        op: UnaryOp,
        operand: Box<HirExpr>,
    },

    Binary {
        op: BinaryOp,
        left: Box<HirExpr>,
        right: Box<HirExpr>,
    },

    If {
        specifiers: Vec<String>,
        cond: Box<HirExpr>,
        then_branch: Box<HirBlock>,
        else_branch: Box<HirBlock>,
    },
}