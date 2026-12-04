use std::rc::Rc;

use crate::lexer::Span;
use crate::runtime::{Env, Evaluator, RuntimeError, RuntimeErrorKind, Value};
use crate::seman::{HirExpr, HirProgram, SymbolId};

use super::dual::{extract_tangent, next_tag, Dual};

pub struct AdEngine;

impl AdEngine {
    pub fn differentiate_function(
        eval: &mut Evaluator<'_>,
        target: SymbolId,
        wrt: &str,
        args: &[Value],
        span: Option<Span>,
    ) -> Result<Value, RuntimeError> {
        let target_val = eval.global_env.get(target).ok_or_else(|| {
            let name = eval.program.symbols.get_symbol(target).name.clone();
            RuntimeError::new(RuntimeErrorKind::UnboundSymbol(name), span)
        })?;

        let param_idx = Self::resolve_param_index(eval, target, wrt, args.len(), span)?;
        let tag = next_tag();

        let mut dual_args = args.to_vec();
        dual_args[param_idx] = Dual::seed(dual_args[param_idx].clone(), tag);

        let result = eval.apply_value(target_val, &dual_args, span)?;
        Ok(extract_tangent(&result, tag))
    }

    pub fn differentiate_expr(
        eval: &mut Evaluator<'_>,
        env: &Rc<Env>,
        expr: &HirExpr,
        wrt: SymbolId,
        span: Option<Span>,
    ) -> Result<Value, RuntimeError> {
        let base_val = match env.get(wrt) {
            Some(existing) => eval.force_value(existing)?,
            None => Value::Real(0.0),
        };

        let tag = next_tag();
        let seeded = Dual::seed(base_val, tag);

        let deriv_env = Env::extend(env);
        deriv_env.define(wrt, seeded);

        let result = eval.eval_expr(&deriv_env, expr)?;
        let _ = span;
        Ok(extract_tangent(&result, tag))
    }

    fn resolve_param_index(
        eval: &Evaluator<'_>,
        target: SymbolId,
        wrt: &str,
        arg_count: usize,
        span: Option<Span>,
    ) -> Result<usize, RuntimeError> {
        let mut current = target;
        loop {
            let sym_info = eval.program.symbols.get_symbol(current);
            if sym_info.arity != arg_count {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::ArityMismatch {
                        callee: format!("df({}, {})", sym_info.name, wrt),
                        expected: sym_info.arity,
                        found: arg_count,
                    },
                    span,
                ));
            }

            if let Some(def) = eval.program.defs.iter().find(|d| d.symbol == current) {
                if !def.params.is_empty() {
                    for (idx, param_id) in def.params.iter().enumerate() {
                        if eval.program.symbols.get_symbol(*param_id).name == wrt {
                            return Ok(idx);
                        }
                    }
                    return Ok(usize::MAX);
                }
            }

            if sym_info.arity == 1 {
                return Ok(0);
            }

            if let Some(entry) = eval
                .program
                .derivatives
                .all_entries()
                .find(|e| e.deriv_symbol == current)
            {
                current = entry.target;
            } else {
                return Ok(0);
            }
        }
    }
}

pub fn attach_ad(eval: &mut Evaluator<'_>) {
    eval.set_auto_deriv_hook(|ev, target, wrt, args, span| {
        if let Ok(idx) = AdEngine::resolve_param_index(ev, target, wrt, args.len(), span) {
            if idx == usize::MAX {
                return Ok(Value::Real(0.0));
            }
        }
        AdEngine::differentiate_function(ev, target, wrt, args, span)
    });

    eval.set_expr_deriv_hook(|ev, env, expr, wrt, span| {
        AdEngine::differentiate_expr(ev, env, expr, wrt, span)
    });
}

pub fn run_with_ad(program: &HirProgram) -> Result<Option<f64>, RuntimeError> {
    let mut eval = Evaluator::new(program);
    attach_ad(&mut eval);
    eval.run_program()
}

pub fn run_with_ad_and_inputs(
    program: &HirProgram,
    inputs: impl IntoIterator<Item = f64>,
) -> Result<Vec<f64>, RuntimeError> {
    let mut eval = Evaluator::with_inputs(program, inputs);
    attach_ad(&mut eval);
    eval.run_program()?;
    Ok(eval.outputs().to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer;
    use crate::parser;
    use crate::seman;

    fn run_src(src: &str, inputs: &[f64]) -> Result<Vec<f64>, RuntimeError> {
        let tokens = lexer::tokenize(src).unwrap();
        let prog = parser::parse(&tokens).unwrap();
        let hir = seman::analyze(&prog).unwrap();
        run_with_ad_and_inputs(&hir, inputs.iter().copied())
    }

    #[test]
    fn runs_newton_method_to_pi() {
        let src = "\
newton(f, fp, x0) =
    let fx = f(x0)
    in if abs(fx) < 0.00001
       then x0
       else newton(f, fp, x0 - fx / fp(x0))

output = newton(sin, df(sin, x), 2.0)";
        let outs = run_src(src, &[]).unwrap();
        assert_eq!(outs.len(), 1);
        assert!((outs[0] - std::f64::consts::PI).abs() < 1e-6);
    }

    #[test]
    fn runs_higher_order_and_mixed_partials() {
        let src = "\
h(x)  = sin(x) * x
h2(x) = df(df(h, x), x)(x)

f3(x, y)   = x*x*y + sin(x*y)
f3xy(x, y) = df(df(f3, x), y)(x, y)

output = h2(1.0)
output = f3xy(2.0, 3.0)";
        let outs = run_src(src, &[]).unwrap();
        assert_eq!(outs.len(), 2);
        let expected_h2 = 2.0 * 1.0_f64.cos() - 1.0_f64.sin();
        assert!((outs[0] - expected_h2).abs() < 1e-10);
        let expected_f3xy = 4.0 + 6.0_f64.cos() - 6.0 * 6.0_f64.sin();
        assert!((outs[1] - expected_f3xy).abs() < 1e-10);
    }

    #[test]
    fn runs_chain_rule_local_let_retraversal() {
        let src = "\
p(x) = 2.0 * x + 1.0
q(y) = sin(y) * y

r(x) = let y  = p(x)
           z  = q(y)
           dz = df(z, x)
       in dz

output = r(0.5)";
        let outs = run_src(src, &[]).unwrap();
        assert_eq!(outs.len(), 1);
        let expected = 2.0 * (2.0_f64.sin() + 2.0 * 2.0_f64.cos());
        assert!((outs[0] - expected).abs() < 1e-10);
    }

    #[test]
    fn runs_partial_and_hof_examples() {
        let src = "\
f2(x, y)  = x ^ y
f2x(x, y) = df(f2, x)(x, y)
f2y(x, y) = df(f2, y)(x, y)
output = f2x(2.0, 3.0)
output = f2y(2.0, 3.0)

twice(f, x) = f(f(x))
smooth(x)   = sin(x) * x + x*x
output = twice(df(smooth, x), 1.0)";
        let outs = run_src(src, &[]).unwrap();
        assert_eq!(outs.len(), 3);
        assert!((outs[0] - 12.0).abs() < 1e-10);
        assert!((outs[1] - (8.0 * 2.0_f64.ln())).abs() < 1e-10);
        let d1 = 1.0_f64.cos() + 1.0_f64.sin() + 2.0;
        let d2 = d1.cos() * d1 + d1.sin() + 2.0 * d1;
        assert!((outs[2] - d2).abs() < 1e-10);
    }
}