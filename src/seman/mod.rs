pub mod analyzer;
pub mod error;
pub mod hir;
pub mod symbol;
pub mod types;

pub use analyzer::{SemanticAnalyzer, analyze};
pub use error::{SemanticError, SemanticErrorKind};
pub use hir::{FuncBodyKind, HirBlock, HirExpr, HirExprKind, HirFuncDef, HirProgram};
pub use symbol::{
    DerivEntry, DerivOrigin, DerivativeTable, Scope, ScopeId, SymbolId, SymbolInfo, SymbolKind,
    SymbolTable,
};
pub use types::{Type, TypeEnv, TypeScheme, TypeVarId};
