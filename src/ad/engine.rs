use std::rc::Rc;

use crate::lexer::Span;
use crate::runtime::{Env, Evaluator, RuntimeError, RuntimeErrorKind, Value};
use crate::seman::{HirExpr, HirProgram, SymbolId};

use super::dual::{extract_tangent, next_tag, Dual};
use super::symbolic::{synthesize_symbolic_derivatives, AdMode};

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
        if param_idx == usize::MAX {
            return Ok(Value::Real(0.0));
        }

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
        _span: Option<Span>,
    ) -> Result<Value, RuntimeError> {
        let base_val = match env.get(wrt) {
            Some(existing) => eval.force_value(existing)?,
            None => Value::Real(0.0),
        };

        let tag = next_tag();
        let seeded = Dual::seed(base_val, tag);

        eval.push_deriv_override(wrt, seeded);
        let result = eval.eval_expr(env, expr);
        eval.pop_deriv_override();

        Ok(extract_tangent(&result?, tag))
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
    eval.set_auto_deriv_hook(AdEngine::differentiate_function);
    eval.set_expr_deriv_hook(AdEngine::differentiate_expr);
}

pub fn run_with_ad(program: &HirProgram) -> Result<Option<f64>, RuntimeError> {
    run_with_ad_mode(program, AdMode::Symbolic)
}

pub fn run_with_ad_mode(program: &HirProgram, mode: AdMode) -> Result<Option<f64>, RuntimeError> {
    let mut lowered = program.clone();
    synthesize_symbolic_derivatives(&mut lowered, mode);
    let mut eval = Evaluator::new(&lowered);
    attach_ad(&mut eval);
    eval.run_program()
}

pub fn run_with_ad_and_inputs(
    program: &HirProgram,
    inputs: impl IntoIterator<Item = f64>,
) -> Result<Vec<f64>, RuntimeError> {
    run_with_ad_mode_and_inputs(program, AdMode::Symbolic, inputs)
}

pub fn run_with_ad_mode_and_inputs(
    program: &HirProgram,
    mode: AdMode,
    inputs: impl IntoIterator<Item = f64>,
) -> Result<Vec<f64>, RuntimeError> {
    let mut lowered = program.clone();
    synthesize_symbolic_derivatives(&mut lowered, mode);
    let mut eval = Evaluator::with_inputs(&lowered, inputs);
    attach_ad(&mut eval);
    eval.run_program()?;
    Ok(eval.outputs().to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer;
    use crate::parser;
    use crate::seman::{self, FuncBodyKind, HirBlock, HirExprKind};

    fn run_src_both_modes(src: &str, inputs: &[f64]) -> Vec<f64> {
        let tokens = lexer::tokenize(src).unwrap();
        let prog = parser::parse(&tokens).unwrap();
        let hir = seman::analyze(&prog).unwrap();

        let sym_outs = run_with_ad_mode_and_inputs(&hir, AdMode::Symbolic, inputs.iter().copied())
            .expect("Symbolic mode failed");
        let dual_outs = run_with_ad_mode_and_inputs(&hir, AdMode::Dual, inputs.iter().copied())
            .expect("Dual mode failed");

        assert_eq!(sym_outs.len(), dual_outs.len());
        for (s, d) in sym_outs.iter().zip(dual_outs.iter()) {
            assert!(
                (s - d).abs() < 1e-9,
                "Symbolic ({}) and Dual ({}) outputs diverged",
                s,
                d
            );
        }
        sym_outs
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
        let outs = run_src_both_modes(src, &[]);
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
        let outs = run_src_both_modes(src, &[]);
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
        let outs = run_src_both_modes(src, &[]);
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
        let outs = run_src_both_modes(src, &[]);
        assert_eq!(outs.len(), 3);
        assert!((outs[0] - 12.0).abs() < 1e-10);
        assert!((outs[1] - (8.0 * 2.0_f64.ln())).abs() < 1e-10);
        let d1 = 1.0_f64.cos() + 1.0_f64.sin() + 2.0;
        let d2 = d1.cos() * d1 + d1.sin() + 2.0 * d1;
        assert!((outs[2] - d2).abs() < 1e-10);
    }

    #[test]
    fn evaluates_arbitrary_precision_bigint_arithmetic() {
        let src = "\
big = 10000000000000000000000000000000000000000
output = (big + 5) - big";
        let outs = run_src_both_modes(src, &[]);
        assert_eq!(outs, vec![5.0]);
    }

    #[test]
    fn symbolic_pass_lowers_and_simplifies_second_derivative_to_constant() {
        let src = "\
height(t) = 100.0 + 20.0 * t - 4.9 * t^2
accel(t)  = df(df(height, t), t)(t)
output    = accel(2.0)";
        let tokens = lexer::tokenize(src).unwrap();
        let prog = parser::parse(&tokens).unwrap();
        let mut hir = seman::analyze(&prog).unwrap();
        synthesize_symbolic_derivatives(&mut hir, AdMode::Symbolic);

        let d2_def = hir
            .defs
            .iter()
            .find(|d| hir.symbols.get_symbol(d.symbol).name == "$df$$df$height$t$t")
            .expect("second derivative symbol must exist");

        match &d2_def.body {
            FuncBodyKind::Explicit(HirBlock::Expr(expr)) => match expr.kind {
                HirExprKind::FloatLit(v) => assert!((v - (-9.8)).abs() < 1e-10),
                ref other => panic!("expected simplified FloatLit(-9.8), got {:?}", other),
            },
            ref other => panic!("expected Explicit body, got {:?}", other),
        }
    }

    #[test]
    fn respects_per_function_dual_and_symbolic_specifiers() {
        let src = "\
[[dual]] f(x) = x ^ 3
[[symbolic]] g(x) = x ^ 3
output = df(f, x)(2.0) + df(g, x)(2.0)";
        let tokens = lexer::tokenize(src).unwrap();
        let prog = parser::parse(&tokens).unwrap();
        let mut hir = seman::analyze(&prog).unwrap();
        synthesize_symbolic_derivatives(&mut hir, AdMode::Symbolic);

        let df_f = hir
            .defs
            .iter()
            .find(|d| hir.symbols.get_symbol(d.symbol).name == "$df$f$x")
            .unwrap();
        assert!(matches!(df_f.body, FuncBodyKind::AutoDeriv { .. }));

        let df_g = hir
            .defs
            .iter()
            .find(|d| hir.symbols.get_symbol(d.symbol).name == "$df$g$x")
            .unwrap();
        assert!(matches!(df_g.body, FuncBodyKind::Explicit(_)));

        let outs = run_with_ad_mode_and_inputs(&hir, AdMode::Symbolic, []).unwrap();
        assert_eq!(outs, vec![24.0]);
    }

    #[test]
    fn handles_recursive_function_calling_own_derivative_without_hanging() {
        let src = "\
f(x, n) = if n == 1.0
          then x
          else x ^ n * df(f, x)(x, n - 1.0)

output = f(2.0, 4.0)";
        let outs = run_src_both_modes(src, &[]);
        assert_eq!(outs.len(), 1);
        assert!((outs[0] - 1024.0).abs() < 1e-9);
    }
}
