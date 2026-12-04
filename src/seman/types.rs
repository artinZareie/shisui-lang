use std::collections::HashMap;
use std::fmt;

use crate::lexer::Span;

use super::error::{SemanticError, SemanticErrorKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TypeVarId(pub usize);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeScheme {
    pub vars: Vec<TypeVarId>,
    pub ty: Type,
}

impl TypeScheme {
    pub fn monomorphic(ty: Type) -> Self {
        Self {
            vars: Vec::new(),
            ty,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Type {
    Real,

    Int,

    Bool,

    Func { params: Vec<Type>, ret: Box<Type> },

    Var(TypeVarId),
}

impl Type {
    pub fn func(params: Vec<Type>, ret: Type) -> Self {
        Type::Func {
            params,
            ret: Box::new(ret),
        }
    }

    pub fn is_numeric(&self) -> bool {
        matches!(self, Type::Real | Type::Int)
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Type::Real => write!(f, "Real"),
            Type::Int => write!(f, "Int"),
            Type::Bool => write!(f, "Bool"),
            Type::Func { params, ret } => {
                let param_strs: Vec<String> = params.iter().map(|p| p.to_string()).collect();
                if param_strs.len() == 1 {
                    write!(f, "({} -> {})", param_strs[0], ret)
                } else {
                    write!(f, "(({}) -> {})", param_strs.join(", "), ret)
                }
            }
            Type::Var(id) => write!(f, "T{}", id.0),
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct TypeEnv {
    next_var: usize,
    substitutions: HashMap<TypeVarId, Type>,
}

impl TypeEnv {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn fresh_var(&mut self) -> Type {
        let id = TypeVarId(self.next_var);
        self.next_var += 1;
        Type::Var(id)
    }

    pub fn free_vars(&self, ty: &Type, out: &mut Vec<TypeVarId>) {
        match self.prune(ty) {
            Type::Var(id) => {
                if !out.contains(&id) {
                    out.push(id);
                }
            }
            Type::Func { params, ret } => {
                for p in &params {
                    self.free_vars(p, out);
                }
                self.free_vars(&ret, out);
            }
            Type::Real | Type::Int | Type::Bool => {}
        }
    }

    pub fn generalize(&self, ty: &Type, env_vars: &[TypeVarId]) -> TypeScheme {
        let resolved = self.resolve(ty);
        let mut free = Vec::new();
        self.free_vars(&resolved, &mut free);
        let quantified: Vec<TypeVarId> =
            free.into_iter().filter(|v| !env_vars.contains(v)).collect();
        TypeScheme {
            vars: quantified,
            ty: resolved,
        }
    }

    pub fn instantiate(&mut self, scheme: &TypeScheme) -> Type {
        if scheme.vars.is_empty() {
            return scheme.ty.clone();
        }
        let mut mapping = HashMap::with_capacity(scheme.vars.len());
        for &v in &scheme.vars {
            mapping.insert(v, self.fresh_var());
        }
        self.substitute_vars(&scheme.ty, &mapping)
    }

    fn substitute_vars(&self, ty: &Type, mapping: &HashMap<TypeVarId, Type>) -> Type {
        match self.prune(ty) {
            Type::Var(id) => mapping.get(&id).cloned().unwrap_or(Type::Var(id)),
            Type::Func { params, ret } => Type::Func {
                params: params
                    .into_iter()
                    .map(|p| self.substitute_vars(&p, mapping))
                    .collect(),
                ret: Box::new(self.substitute_vars(&ret, mapping)),
            },
            other => other,
        }
    }

    pub fn prune(&self, ty: &Type) -> Type {
        match ty {
            Type::Var(id) => {
                if let Some(bound) = self.substitutions.get(id) {
                    self.prune(bound)
                } else {
                    ty.clone()
                }
            }
            other => other.clone(),
        }
    }

    pub fn resolve(&self, ty: &Type) -> Type {
        match self.prune(ty) {
            Type::Func { params, ret } => Type::Func {
                params: params.into_iter().map(|p| self.resolve(&p)).collect(),
                ret: Box::new(self.resolve(&ret)),
            },
            other => other,
        }
    }

    pub fn finalize(&self, ty: &Type) -> Type {
        match self.prune(ty) {
            Type::Var(_) => Type::Real,
            Type::Func { params, ret } => Type::Func {
                params: params.into_iter().map(|p| self.finalize(&p)).collect(),
                ret: Box::new(self.finalize(&ret)),
            },
            other => other,
        }
    }

    fn occurs_in(&self, var: TypeVarId, ty: &Type) -> bool {
        match self.prune(ty) {
            Type::Var(other) => var == other,
            Type::Func { params, ret } => {
                params.iter().any(|p| self.occurs_in(var, p)) || self.occurs_in(var, &ret)
            }
            Type::Real | Type::Int | Type::Bool => false,
        }
    }

    pub fn unify(
        &mut self,
        expected: &Type,
        actual: &Type,
        context: &str,
        span: Span,
    ) -> Result<Type, SemanticError> {
        let t1 = self.prune(expected);
        let t2 = self.prune(actual);

        match (&t1, &t2) {
            (a, b) if a == b => Ok(t1),

            (Type::Var(id), _) => {
                if self.occurs_in(*id, &t2) {
                    return Err(SemanticError::new(SemanticErrorKind::InfiniteType, span));
                }
                self.substitutions.insert(*id, t2.clone());
                Ok(t2)
            }
            (_, Type::Var(id)) => {
                if self.occurs_in(*id, &t1) {
                    return Err(SemanticError::new(SemanticErrorKind::InfiniteType, span));
                }
                self.substitutions.insert(*id, t1.clone());
                Ok(t1)
            }

            (Type::Real, Type::Int) | (Type::Int, Type::Real) => Ok(Type::Real),

            (
                Type::Func {
                    params: p1,
                    ret: r1,
                },
                Type::Func {
                    params: p2,
                    ret: r2,
                },
            ) => {
                if p1.len() != p2.len() {
                    return Err(SemanticError::new(
                        SemanticErrorKind::TypeMismatch {
                            context: context.to_string(),
                            expected: self.resolve(&t1).to_string(),
                            found: self.resolve(&t2).to_string(),
                        },
                        span,
                    ));
                }
                let mut unified_params = Vec::with_capacity(p1.len());
                for (a, b) in p1.iter().zip(p2.iter()) {
                    unified_params.push(self.unify(a, b, context, span)?);
                }
                let unified_ret = self.unify(r1, r2, context, span)?;
                Ok(Type::func(unified_params, unified_ret))
            }

            _ => Err(SemanticError::new(
                SemanticErrorKind::TypeMismatch {
                    context: context.to_string(),
                    expected: self.resolve(&t1).to_string(),
                    found: self.resolve(&t2).to_string(),
                },
                span,
            )),
        }
    }
}
