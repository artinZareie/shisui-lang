use std::collections::{HashMap, VecDeque};
use std::io::{self, BufRead, Write};
use std::rc::Rc;

use crate::ad::ops::{eval_binary_ad, eval_builtin_ad, eval_unary_ad};
use crate::lexer::Span;
use crate::parser::BinaryOp;
use crate::seman::{
    FuncBodyKind, HirBlock, HirExpr, HirExprKind, HirProgram, SymbolId, SymbolKind,
};

use super::env::Env;
use super::error::{RuntimeError, RuntimeErrorKind};
use super::value::{Closure, Thunk, Value};

const MAX_CALL_DEPTH: usize = 2048;

pub type AutoDerivHook =
    fn(&mut Evaluator<'_>, SymbolId, &str, &[Value], Option<Span>) -> Result<Value, RuntimeError>;
pub type ExprDerivHook = fn(
    &mut Evaluator<'_>,
    &Rc<Env>,
    &HirExpr,
    SymbolId,
    Option<Span>,
) -> Result<Value, RuntimeError>;

pub struct Evaluator<'a> {
    pub program: &'a HirProgram,
    pub global_env: Rc<Env>,
    inputs: VecDeque<f64>,
    use_stdin: bool,
    outputs: Vec<f64>,
    thunk_cache: HashMap<(usize, SymbolId), Value>,
    deriv_overrides: Vec<(SymbolId, Value)>,
    call_depth: usize,
    auto_deriv_hook: Option<AutoDerivHook>,
    expr_deriv_hook: Option<ExprDerivHook>,
}

impl<'a> Evaluator<'a> {
    pub fn new(program: &'a HirProgram) -> Self {
        let mut eval = Self {
            program,
            global_env: Env::new_root(),
            inputs: VecDeque::new(),
            use_stdin: true,
            outputs: Vec::new(),
            thunk_cache: HashMap::new(),
            deriv_overrides: Vec::new(),
            call_depth: 0,
            auto_deriv_hook: None,
            expr_deriv_hook: None,
        };
        eval.init_prelude();
        eval
    }

    pub fn with_inputs(program: &'a HirProgram, inputs: impl IntoIterator<Item = f64>) -> Self {
        let mut eval = Self::new(program);
        eval.inputs = inputs.into_iter().collect();
        eval.use_stdin = false;
        eval
    }

    pub fn set_auto_deriv_hook(&mut self, hook: AutoDerivHook) {
        self.auto_deriv_hook = Some(hook);
    }

    pub fn set_expr_deriv_hook(&mut self, hook: ExprDerivHook) {
        self.expr_deriv_hook = Some(hook);
    }

    pub fn push_deriv_override(&mut self, sym: SymbolId, val: Value) {
        self.deriv_overrides.push((sym, val));
    }

    pub fn pop_deriv_override(&mut self) {
        self.deriv_overrides.pop();
    }

    pub fn outputs(&self) -> &[f64] {
        &self.outputs
    }

    fn init_prelude(&mut self) {
        for sym in self.program.symbols.all_symbols() {
            if sym.kind == SymbolKind::Builtin && sym.arity > 0 {
                self.global_env.define(
                    sym.id,
                    Value::BuiltinFn {
                        symbol: sym.id,
                        name: sym.name.clone(),
                    },
                );
            }
        }
    }

    fn read_input(&mut self, span: Option<Span>) -> Result<f64, RuntimeError> {
        if let Some(val) = self.inputs.pop_front() {
            return Ok(val);
        }
        if !self.use_stdin {
            return Err(RuntimeError::new(RuntimeErrorKind::InputExhausted, span));
        }

        print!("input> ");
        let _ = io::stdout().flush();

        let stdin = io::stdin();
        let mut line = String::new();
        stdin
            .lock()
            .read_line(&mut line)
            .map_err(|_| RuntimeError::new(RuntimeErrorKind::InputExhausted, span))?;

        let trimmed = line.trim();
        trimmed.parse::<f64>().map_err(|_| {
            RuntimeError::new(RuntimeErrorKind::InvalidInput(trimmed.to_string()), span)
        })
    }

    pub fn run_program(&mut self) -> Result<Option<f64>, RuntimeError> {
        let root_env = Rc::clone(&self.global_env);

        for def in &self.program.defs {
            let sym_info = self.program.symbols.get_symbol(def.symbol);
            match &def.body {
                FuncBodyKind::AutoDeriv { target, wrt } => {
                    self.global_env.define(
                        def.symbol,
                        Value::AutoDerivFn {
                            deriv_symbol: def.symbol,
                            target: *target,
                            wrt: wrt.clone(),
                        },
                    );
                }
                FuncBodyKind::Explicit(block) => {
                    if !def.params.is_empty() {
                        let closure = Rc::new(Closure {
                            symbol: def.symbol,
                            name: sym_info.name.clone(),
                            params: def.params.clone(),
                            body: block.clone(),
                            env: Env::downgrade(&root_env),
                        });
                        self.global_env.define(def.symbol, Value::Closure(closure));
                    } else if sym_info.kind == SymbolKind::Builtin
                        && sym_info.mutable
                        && sym_info.name == "output"
                    {
                        let val = self.eval_block(&root_env, block)?;
                        let scalar = val.as_real().ok_or_else(|| {
                            RuntimeError::new(
                                RuntimeErrorKind::TypeMismatch {
                                    expected: "Real",
                                    found: val.type_name().to_string(),
                                },
                                Some(def.span),
                            )
                        })?;
                        println!("{}", scalar);
                        self.outputs.push(scalar);
                        self.global_env.define(def.symbol, Value::Real(scalar));
                    } else {
                        let thunk = Rc::new(Thunk {
                            symbol: def.symbol,
                            name: sym_info.name.clone(),
                            body: block.clone(),
                            env: Env::downgrade(&root_env),
                        });
                        self.global_env.define(def.symbol, Value::Thunk(thunk));
                    }
                }
            }
        }

        Ok(self.outputs.last().copied())
    }

    pub fn eval_block(&mut self, env: &Rc<Env>, block: &HirBlock) -> Result<Value, RuntimeError> {
        match block {
            HirBlock::Expr(expr) => self.eval_expr(env, expr),
            HirBlock::Let {
                bindings, body, ..
            } => {
                let let_env = Env::extend(env);
                let weak_let_env = Env::downgrade(&let_env);

                for b in bindings {
                    let sym_info = self.program.symbols.get_symbol(b.symbol);
                    if let FuncBodyKind::Explicit(b_block) = &b.body {
                        if b.params.is_empty() {
                            let thunk = Rc::new(Thunk {
                                symbol: b.symbol,
                                name: sym_info.name.clone(),
                                body: b_block.clone(),
                                env: weak_let_env.clone(),
                            });
                            let_env.define(b.symbol, Value::Thunk(thunk));
                        } else {
                            let closure = Rc::new(Closure {
                                symbol: b.symbol,
                                name: sym_info.name.clone(),
                                params: b.params.clone(),
                                body: b_block.clone(),
                                env: weak_let_env.clone(),
                            });
                            let_env.define(b.symbol, Value::Closure(closure));
                        }
                    }
                }

                let res = self.eval_block(&let_env, body)?;
                if Self::value_captures_env(&res, &let_env) {
                    std::mem::forget(let_env);
                }
                Ok(res)
            }
        }
    }

    fn value_captures_env(val: &Value, target_env: &Rc<Env>) -> bool {
        match val {
            Value::Closure(c) => {
                let mut cur = c.env.upgrade();
                while let Some(env_rc) = cur {
                    if Rc::ptr_eq(&env_rc, target_env) {
                        return true;
                    }
                    cur = env_rc.get_parent();
                }
                false
            }
            Value::Thunk(t) => {
                let mut cur = t.env.upgrade();
                while let Some(env_rc) = cur {
                    if Rc::ptr_eq(&env_rc, target_env) {
                        return true;
                    }
                    cur = env_rc.get_parent();
                }
                false
            }
            _ => false,
        }
    }

    pub fn eval_expr(&mut self, env: &Rc<Env>, expr: &HirExpr) -> Result<Value, RuntimeError> {
        match &expr.kind {
            HirExprKind::IntLit(v) => Ok(Value::Int(v.clone())),
            HirExprKind::FloatLit(v) => Ok(Value::Real(*v)),

            HirExprKind::SymbolRef(sym_id) => {
                for (override_sym, override_val) in self.deriv_overrides.iter().rev() {
                    if override_sym == sym_id {
                        return Ok(override_val.clone());
                    }
                }

                let sym_info = self.program.symbols.get_symbol(*sym_id);
                if sym_info.kind == SymbolKind::Builtin
                    && sym_info.arity == 0
                    && sym_info.name == "input"
                {
                    let v = self.read_input(Some(expr.span))?;
                    return Ok(Value::Real(v));
                }

                if sym_info.kind == SymbolKind::SyntheticDeriv && sym_info.arity == 0 {
                    if let Some(def) = self.program.defs.iter().find(|d| d.symbol == *sym_id) {
                        if let FuncBodyKind::Explicit(HirBlock::Expr(inner)) = &def.body {
                            if let HirExprKind::DerivExpr {
                                expr: target_expr,
                                wrt,
                            } = &inner.kind
                            {
                                if let Some(hook) = self.expr_deriv_hook {
                                    return hook(self, env, target_expr, *wrt, Some(expr.span));
                                }
                            }
                        }
                    }
                }

                let raw = env.get(*sym_id).ok_or_else(|| {
                    RuntimeError::new(
                        RuntimeErrorKind::UnboundSymbol(sym_info.name.clone()),
                        Some(expr.span),
                    )
                })?;

                self.force_value(raw)
            }

            HirExprKind::DerivExpr { expr: inner, wrt } => {
                if let Some(hook) = self.expr_deriv_hook {
                    hook(self, env, inner, *wrt, Some(expr.span))
                } else {
                    let wrt_name = self.program.symbols.get_symbol(*wrt).name.clone();
                    Err(RuntimeError::new(
                        RuntimeErrorKind::UnimplementedAutoDeriv {
                            target: "<expr>".to_string(),
                            wrt: wrt_name,
                        },
                        Some(expr.span),
                    ))
                }
            }

            HirExprKind::Call { callee, args } => {
                let callee_val = self.eval_expr(env, callee)?;
                let mut arg_vals = Vec::with_capacity(args.len());
                for arg in args {
                    arg_vals.push(self.eval_expr(env, arg)?);
                }
                self.apply_value(callee_val, &arg_vals, Some(expr.span))
            }

            HirExprKind::Unary { op, operand } => {
                let val = self.eval_expr(env, operand)?;
                eval_unary_ad(*op, &val, Some(expr.span))
            }

            HirExprKind::Binary { op, left, right } => match op {
                BinaryOp::And => {
                    let lv = self.eval_expr(env, left)?;
                    let lb = self.expect_bool(&lv, Some(left.span))?;
                    if !lb {
                        return Ok(Value::Bool(false));
                    }
                    let rv = self.eval_expr(env, right)?;
                    let rb = self.expect_bool(&rv, Some(right.span))?;
                    Ok(Value::Bool(rb))
                }
                BinaryOp::Or => {
                    let lv = self.eval_expr(env, left)?;
                    let lb = self.expect_bool(&lv, Some(left.span))?;
                    if lb {
                        return Ok(Value::Bool(true));
                    }
                    let rv = self.eval_expr(env, right)?;
                    let rb = self.expect_bool(&rv, Some(right.span))?;
                    Ok(Value::Bool(rb))
                }
                _ => {
                    let lv = self.eval_expr(env, left)?;
                    let rv = self.eval_expr(env, right)?;
                    eval_binary_ad(*op, &lv, &rv, Some(expr.span))
                }
            },

            HirExprKind::If {
                cond,
                then_branch,
                else_branch,
                ..
            } => {
                let cv = self.eval_expr(env, cond)?;
                let cb = self.expect_bool(&cv, Some(cond.span))?;
                if cb {
                    self.eval_block(env, then_branch)
                } else {
                    self.eval_block(env, else_branch)
                }
            }
        }
    }

    pub fn force_value(&mut self, val: Value) -> Result<Value, RuntimeError> {
        match val {
            Value::Thunk(thunk) => {
                let thunk_env = thunk
                    .env
                    .upgrade()
                    .unwrap_or_else(|| Rc::clone(&self.global_env));
                if self.deriv_overrides.is_empty() {
                    let key = (Rc::as_ptr(&thunk_env) as usize, thunk.symbol);
                    if let Some(cached) = self.thunk_cache.get(&key) {
                        return Ok(cached.clone());
                    }
                    let evaluated = self.eval_block(&thunk_env, &thunk.body)?;
                    self.thunk_cache.insert(key, evaluated.clone());
                    Ok(evaluated)
                } else {
                    self.eval_block(&thunk_env, &thunk.body)
                }
            }
            other => Ok(other),
        }
    }

    pub fn apply_value(
        &mut self,
        callee: Value,
        args: &[Value],
        span: Option<Span>,
    ) -> Result<Value, RuntimeError> {
        if self.call_depth >= MAX_CALL_DEPTH {
            return Err(RuntimeError::new(RuntimeErrorKind::StackOverflow, span));
        }
        self.call_depth += 1;
        let result = self.apply_value_inner(callee, args, span);
        self.call_depth -= 1;
        result
    }

    fn apply_value_inner(
        &mut self,
        callee: Value,
        args: &[Value],
        span: Option<Span>,
    ) -> Result<Value, RuntimeError> {
        match callee {
            Value::BuiltinFn { name, .. } => eval_builtin_ad(&name, args, span),

            Value::Closure(closure) => {
                if closure.params.len() != args.len() {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::ArityMismatch {
                            callee: closure.name.clone(),
                            expected: closure.params.len(),
                            found: args.len(),
                        },
                        span,
                    ));
                }
                let parent_env = closure
                    .env
                    .upgrade()
                    .unwrap_or_else(|| Rc::clone(&self.global_env));
                let call_env = Env::extend(&parent_env);
                for (param_id, arg_val) in closure.params.iter().zip(args.iter()) {
                    call_env.define(*param_id, arg_val.clone());
                }
                let res = self.eval_block(&call_env, &closure.body)?;
                if Self::value_captures_env(&res, &call_env) {
                    std::mem::forget(call_env);
                }
                Ok(res)
            }

            Value::AutoDerivFn { target, wrt, .. } => {
                if let Some(hook) = self.auto_deriv_hook {
                    hook(self, target, &wrt, args, span)
                } else {
                    let target_name = self.program.symbols.get_symbol(target).name.clone();
                    Err(RuntimeError::new(
                        RuntimeErrorKind::UnimplementedAutoDeriv {
                            target: target_name,
                            wrt,
                        },
                        span,
                    ))
                }
            }

            other => Err(RuntimeError::new(
                RuntimeErrorKind::NotCallable(other.type_name().to_string()),
                span,
            )),
        }
    }

    fn expect_bool(&self, val: &Value, span: Option<Span>) -> Result<bool, RuntimeError> {
        val.as_bool().ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "Bool",
                    found: val.type_name().to_string(),
                },
                span,
            )
        })
    }
}

pub fn run(program: &HirProgram) -> Result<Option<f64>, RuntimeError> {
    let mut eval = Evaluator::new(program);
    eval.run_program()
}

pub fn run_with_inputs(
    program: &HirProgram,
    inputs: impl IntoIterator<Item = f64>,
) -> Result<Vec<f64>, RuntimeError> {
    let mut eval = Evaluator::with_inputs(program, inputs);
    eval.run_program()?;
    Ok(eval.outputs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer;
    use crate::parser;
    use crate::seman;

    fn eval_src(src: &str, inputs: &[f64]) -> Result<Vec<f64>, RuntimeError> {
        let tokens = lexer::tokenize(src).unwrap();
        let prog = parser::parse(&tokens).unwrap();
        let hir = seman::analyze(&prog).unwrap();
        run_with_inputs(&hir, inputs.iter().copied())
    }

    #[test]
    fn evaluates_functions_and_reassigned_output() {
        let src = "f(x) = sin(x) * x + 2.0
output = f(1.0)
g(x) = let y = 2.0 * x
           z = y ^ x
       in sin(z) + y
output = g(1.5)";
        let outs = eval_src(src, &[]).unwrap();
        assert_eq!(outs.len(), 2);
        assert!((outs[0] - (1.0_f64.sin() * 1.0 + 2.0)).abs() < 1e-12);
        let expected_g = (3.0_f64.powf(1.5)).sin() + 3.0;
        assert!((outs[1] - expected_g).abs() < 1e-12);
    }

    #[test]
    fn evaluates_input_and_trust_me_rule() {
        let src = "trust_me df(sin, x) = cos(x)
output = let a = input
             b = input
         in df(sin, x)(a * b)";
        let outs = eval_src(src, &[2.0, 0.5]).unwrap();
        assert_eq!(outs.len(), 1);
        assert!((outs[0] - 1.0_f64.cos()).abs() < 1e-12);
    }

    #[test]
    fn drops_non_escaping_let_env_without_leaking() {
        let root = Env::new_root();
        let weak_let = {
            let let_env = Env::extend(&root);
            let weak = Env::downgrade(&let_env);
            let dummy_hir = HirBlock::Expr(Box::new(HirExpr {
                kind: HirExprKind::FloatLit(1.0),
                ty: crate::seman::Type::Real,
                span: Span::new(0, 0, 1, 1),
            }));
            let thunk = Rc::new(Thunk {
                symbol: SymbolId(0),
                name: "x".to_string(),
                body: dummy_hir,
                env: weak.clone(),
            });
            let_env.define(SymbolId(0), Value::Thunk(thunk));
            weak
        };
        assert!(weak_let.upgrade().is_none());
    }
}
