use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use crate::seman::SymbolId;

use super::value::Value;

#[derive(Debug)]
pub struct Env {
    parent: Option<Rc<Env>>,
    bindings: RefCell<HashMap<SymbolId, Value>>,
}

impl Env {
    pub fn new_root() -> Rc<Self> {
        Rc::new(Self {
            parent: None,
            bindings: RefCell::new(HashMap::new()),
        })
    }

    pub fn extend(parent: &Rc<Env>) -> Rc<Self> {
        Rc::new(Self {
            parent: Some(Rc::clone(parent)),
            bindings: RefCell::new(HashMap::new()),
        })
    }

    pub fn downgrade(env: &Rc<Env>) -> Weak<Self> {
        Rc::downgrade(env)
    }

    pub fn get_parent(&self) -> Option<Rc<Env>> {
        self.parent.as_ref().map(Rc::clone)
    }

    pub fn define(&self, sym: SymbolId, val: Value) {
        self.bindings.borrow_mut().insert(sym, val);
    }

    pub fn get(&self, sym: SymbolId) -> Option<Value> {
        if let Some(val) = self.bindings.borrow().get(&sym) {
            return Some(val.clone());
        }
        self.parent.as_ref().and_then(|p| p.get(sym))
    }

    pub fn set(&self, sym: SymbolId, val: Value) -> bool {
        if self.bindings.borrow().contains_key(&sym) {
            self.bindings.borrow_mut().insert(sym, val);
            return true;
        }
        if let Some(parent) = &self.parent {
            return parent.set(sym, val);
        }
        false
    }
}
