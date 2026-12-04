use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::runtime::Value;

static NEXT_TAG: AtomicUsize = AtomicUsize::new(1);

pub fn next_tag() -> usize {
    NEXT_TAG.fetch_add(1, Ordering::Relaxed)
}

#[derive(Debug, Clone)]
pub struct Dual {
    pub primal: Rc<Value>,
    pub tangent: Rc<Value>,
    pub tag: usize,
}

impl Dual {
    pub fn new(primal: Value, tangent: Value, tag: usize) -> Value {
        if is_zero_value(&tangent) {
            primal
        } else {
            Value::Dual(Rc::new(Self {
                primal: Rc::new(primal),
                tangent: Rc::new(tangent),
                tag,
            }))
        }
    }

    pub fn seed(primal: Value, tag: usize) -> Value {
        Self::new(primal, Value::Real(1.0), tag)
    }
}

pub fn is_zero_value(val: &Value) -> bool {
    match val {
        Value::Real(x) => *x == 0.0,
        Value::Dual(d) => is_zero_value(&d.primal) && is_zero_value(&d.tangent),
        _ => false,
    }
}

pub fn extract_primal(val: &Value, tag: usize) -> Value {
    match val {
        Value::Dual(d) if d.tag == tag => (*d.primal).clone(),
        Value::Dual(d) => Dual::new(
            extract_primal(&d.primal, tag),
            extract_primal(&d.tangent, tag),
            d.tag,
        ),
        other => other.clone(),
    }
}

pub fn extract_tangent(val: &Value, tag: usize) -> Value {
    match val {
        Value::Dual(d) if d.tag == tag => (*d.tangent).clone(),
        Value::Dual(d) if d.tag > tag => Dual::new(
            extract_tangent(&d.primal, tag),
            extract_tangent(&d.tangent, tag),
            d.tag,
        ),
        Value::Dual(_) | Value::Real(_) => Value::Real(0.0),
        other => other.clone(),
    }
}

pub fn scalar_primal(val: &Value) -> Option<f64> {
    match val {
        Value::Real(x) => Some(*x),
        Value::Dual(d) => scalar_primal(&d.primal),
        _ => None,
    }
}