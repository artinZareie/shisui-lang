use crate::lexer::Span;

#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub defs: Vec<FuncDef>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Specifier {
    pub name: String,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FuncDef {
    pub kind: FuncDefKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FuncDefKind {
    Function {
        specifiers: Vec<Specifier>,
        name: String,
        params: Vec<String>,
        body: Block,
    },
    TrustMeDeriv {
        target: String,
        wrt: String,
        body: Block,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Let {
        bindings: Vec<FuncDef>,
        body: Box<Block>,
        span: Span,
    },
    Expr(Box<Expr>),
}

impl Block {
    pub fn span(&self) -> Span {
        match self {
            Block::Let { span, .. } => *span,
            Block::Expr(expr) => expr.span,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

impl Expr {
    pub fn new(kind: ExprKind, span: Span) -> Self {
        Self { kind, span }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    IntLit(i64),
    FloatLit(f64),
    Ident(String),

    Deriv {
        expr: Box<Expr>,
        wrt: String,
    },

    Call {
        callee: Box<Expr>,
        args: Vec<Expr>,
    },

    Unary {
        op: UnaryOp,
        operand: Box<Expr>,
    },

    Binary {
        op: BinaryOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },

    If {
        specifiers: Vec<Specifier>,
        cond: Box<Expr>,
        then_branch: Box<Block>,
        else_branch: Box<Block>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Neg, // -
    Pos, // +
    Not, // !
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Or,   // ||
    And,  // &&
    Eq,   // ==
    Neq,  // !=
    Lt,   // <
    LtEq, // <=
    Gt,   // >
    GtEq, // >=
    Add,  // +
    Sub,  // -
    Mul,  // *
    Div,  // /
    Pow,  // ^
}
