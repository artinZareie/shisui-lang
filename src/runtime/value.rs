use std::fmt;
use std::rc::{Rc, Weak};

use num_bigint::BigInt;
use num_traits::ToPrimitive;

use crate::ad::Dual;
use crate::seman::{HirBlock, SymbolId};

use super::env::Env;

#[derive(Debug, Clone)]
pub struct Closure {
    pub symbol: SymbolId,
    pub name: String,
    pub params: Vec<SymbolId>,
    pub body: HirBlock,
    pub env: Weak<Env>,
}

#[derive(Debug, Clone)]
pub struct Thunk {
    pub symbol: SymbolId,
    pub name: String,
    pub body: HirBlock,
    pub env: Weak<Env>,
}

#[derive(Debug, Clone)]
pub enum Value {
    Int(BigInt),
    Real(f64),
    Bool(bool),
    Dual(Rc<Dual>),
    BuiltinFn {
        symbol: SymbolId,
        name: String,
    },
    Closure(Rc<Closure>),
    AutoDerivFn {
        deriv_symbol: SymbolId,
        target: SymbolId,
        wrt: String,
    },
    Thunk(Rc<Thunk>),
}

impl Value {
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Int(_) => "Int",
            Value::Real(_) | Value::Dual(_) => "Real",
            Value::Bool(_) => "Bool",
            Value::BuiltinFn { .. } | Value::Closure(_) | Value::AutoDerivFn { .. } => "Func",
            Value::Thunk(_) => "Thunk",
        }
    }

    pub fn as_real(&self) -> Option<f64> {
        match self {
            Value::Real(v) => Some(*v),
            Value::Int(i) => i.to_f64(),
            Value::Dual(d) => d.primal.as_real(),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Int(i) => write!(f, "{}", i),
            Value::Real(v) => write!(f, "{}", v),
            Value::Bool(b) => write!(f, "{}", b),
            Value::Dual(d) => write!(f, "({} + {}ε{})", d.primal, d.tangent, d.tag),
            Value::BuiltinFn { name, .. } => write!(f, "<builtin {}>", name),
            Value::Closure(c) => write!(f, "<fn {}>", c.name),
            Value::AutoDerivFn { target, wrt, .. } => {
                write!(f, "<auto_deriv #{:?}/{}>", target, wrt)
            }
            Value::Thunk(t) => write!(f, "<thunk {}>", t.name),
        }
    }
}
