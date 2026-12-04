use std::collections::{HashMap, HashSet};

use crate::lexer::Span;
use crate::parser::{BinaryOp, UnaryOp};
use crate::seman::{
    DerivEntry, DerivOrigin, FuncBodyKind, HirBlock, HirExpr, HirExprKind, HirFuncDef, HirProgram,
    ScopeId, SymbolId, SymbolKind, Type,
};

use super::simplify::{simplify_block, simplify_expr};

const MAX_SYMBOLIC_DERIV_ORDER: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdMode {
    Symbolic,
    Dual,
}

pub struct SymbolicDifferentiator<'a> {
    program: &'a mut HirProgram,
    default_mode: AdMode,
    extra_defs: Vec<HirFuncDef>,
    active_synthesis: HashSet<(SymbolId, String)>,
    next_local_id: usize,
}

impl<'a> SymbolicDifferentiator<'a> {
    pub fn new(program: &'a mut HirProgram, default_mode: AdMode) -> Self {
        Self {
            program,
            default_mode,
            extra_defs: Vec::new(),
            active_synthesis: HashSet::new(),
            next_local_id: 0,
        }
    }

    pub fn lower_program(mut self) {
        let mut idx = 0;
        while idx < self.program.defs.len() {
            let def_clone = self.program.defs[idx].clone();
            match def_clone.body {
                FuncBodyKind::AutoDeriv { target, wrt } => {
                    if self.effective_mode(target) == AdMode::Symbolic {
                        if let Some((params, body)) =
                            self.synthesize_function_deriv(def_clone.symbol, target, &wrt, def_clone.span)
                        {
                            self.program.defs[idx].params = params;
                            self.program.defs[idx].body = FuncBodyKind::Explicit(body);
                        }
                    }
                }
                FuncBodyKind::Explicit(block) => {
                    let info = self.program.symbols.get_symbol(def_clone.symbol);
                    if info.kind == SymbolKind::SyntheticDeriv && info.arity == 0 {
                        idx += 1;
                        continue;
                    }
                    if self.default_mode == AdMode::Symbolic {
                        let lowered = self.lower_explicit_block(&block, &HashMap::new());
                        self.program.defs[idx].body = FuncBodyKind::Explicit(lowered);
                    }
                }
            }

            if !self.extra_defs.is_empty() {
                let inserted = self.extra_defs.split_off(0);
                let insert_pos = idx + 1;
                self.program
                    .defs
                    .splice(insert_pos..insert_pos, inserted.into_iter());
            }

            idx += 1;
        }
    }

    fn effective_mode(&self, target: SymbolId) -> AdMode {
        let mut current = target;
        loop {
            let info = self.program.symbols.get_symbol(current);
            if info.specifiers.iter().any(|s| s == "dual") {
                return AdMode::Dual;
            }
            if info.specifiers.iter().any(|s| s == "symbolic") {
                return AdMode::Symbolic;
            }
            if let Some(entry) = self
                .program
                .derivatives
                .all_entries()
                .find(|e| e.deriv_symbol == current)
            {
                current = entry.target;
            } else {
                return self.default_mode;
            }
        }
    }

    fn root_deriv_target(&self, sym: SymbolId) -> SymbolId {
        let mut current = sym;
        let mut visited = HashSet::new();
        while visited.insert(current) {
            if let Some(entry) = self
                .program
                .derivatives
                .all_entries()
                .find(|e| e.deriv_symbol == current)
            {
                current = entry.target;
            } else {
                break;
            }
        }
        current
    }

    fn deriv_order(&self, sym: SymbolId) -> usize {
        let mut order = 0;
        let mut current = sym;
        let mut visited = HashSet::new();
        while visited.insert(current) {
            if let Some(entry) = self
                .program
                .derivatives
                .all_entries()
                .find(|e| e.deriv_symbol == current)
            {
                order += 1;
                current = entry.target;
            } else {
                break;
            }
        }
        order
    }

    fn has_self_referential_deriv(&self, root_fn: SymbolId) -> bool {
        let mut stack = vec![root_fn];
        let mut visited = HashSet::new();

        while let Some(fn_sym) = stack.pop() {
            if !visited.insert(fn_sym) {
                continue;
            }
            let Some(def) = self.program.defs.iter().find(|d| d.symbol == fn_sym) else {
                continue;
            };
            let FuncBodyKind::Explicit(block) = &def.body else {
                continue;
            };

            let mut refs = Vec::new();
            self.collect_block_refs(block, &mut refs);
            for ref_sym in refs {
                let info = self.program.symbols.get_symbol(ref_sym);
                if info.kind == SymbolKind::SyntheticDeriv {
                    if self.root_deriv_target(ref_sym) == root_fn {
                        return true;
                    }
                    let base = self.root_deriv_target(ref_sym);
                    if !visited.contains(&base) {
                        stack.push(base);
                    }
                } else if info.kind == SymbolKind::Function && !visited.contains(&ref_sym) {
                    stack.push(ref_sym);
                }
            }
        }

        false
    }

    fn synthesize_function_deriv(
        &mut self,
        deriv_sym: SymbolId,
        target: SymbolId,
        wrt_name: &str,
        span: Span,
    ) -> Option<(Vec<SymbolId>, HirBlock)> {
        if self.deriv_order(target) >= MAX_SYMBOLIC_DERIV_ORDER {
            return None;
        }

        let root_fn = self.root_deriv_target(target);
        if self.has_self_referential_deriv(root_fn) {
            return None;
        }

        let synth_key = (target, wrt_name.to_string());
        if !self.active_synthesis.insert(synth_key.clone()) {
            return None;
        }

        let result = self.synthesize_function_deriv_inner(deriv_sym, target, wrt_name, span);
        self.active_synthesis.remove(&synth_key);
        result
    }

    fn synthesize_function_deriv_inner(
        &mut self,
        deriv_sym: SymbolId,
        target: SymbolId,
        wrt_name: &str,
        span: Span,
    ) -> Option<(Vec<SymbolId>, HirBlock)> {
        let target_info = self.program.symbols.get_symbol(target).clone();

        if target_info.kind == SymbolKind::Builtin && target_info.arity == 1 {
            let synth_scope = self
                .program
                .symbols
                .push_scope(Some(target_info.scope), format!("sym:{}", target_info.name));
            let param_id = self.program.symbols.insert_symbol(
                synth_scope,
                wrt_name,
                SymbolKind::Parameter,
                Type::Real,
                0,
                false,
                Some(span),
                Vec::new(),
            );
            let arg_expr = HirExpr {
                kind: HirExprKind::SymbolRef(param_id),
                ty: Type::Real,
                span,
            };
            let one_expr = Self::real_lit(1.0, span);
            let body_expr = self.diff_builtin_call(&target_info.name, &arg_expr, &one_expr, span)?;
            let simplified = simplify_expr(body_expr);
            return Some((vec![param_id], HirBlock::Expr(Box::new(simplified))));
        }

        let target_def = self
            .program
            .defs
            .iter()
            .find(|d| d.symbol == target)?
            .clone();

        let FuncBodyKind::Explicit(target_body) = target_def.body else {
            return None;
        };

        let synth_scope = self
            .program
            .symbols
            .push_scope(Some(target_info.scope), format!("sym:{}", target_info.name));

        let mut new_params = Vec::with_capacity(target_def.params.len());
        let mut param_remap = HashMap::new();
        let mut wrt_sym = None;

        for &old_p in &target_def.params {
            let old_p_info = self.program.symbols.get_symbol(old_p).clone();
            let new_p = self.program.symbols.insert_symbol(
                synth_scope,
                &old_p_info.name,
                SymbolKind::Parameter,
                old_p_info.ty.clone(),
                0,
                false,
                old_p_info.def_span,
                Vec::new(),
            );
            if old_p_info.name == wrt_name {
                wrt_sym = Some(new_p);
            }
            param_remap.insert(old_p, new_p);
            new_params.push(new_p);
        }

        let Some(wrt_id) = wrt_sym else {
            return Some((
                new_params,
                HirBlock::Expr(Box::new(Self::real_lit(0.0, span))),
            ));
        };

        let remapped_body = self.remap_block(&target_body, &param_remap);
        let deriv_map = HashMap::new();
        let diffed = self.diff_block(synth_scope, &remapped_body, wrt_id, &deriv_map);
        let simplified = simplify_block(diffed);

        let _ = deriv_sym;
        Some((new_params, simplified))
    }

    fn lower_explicit_block(
        &mut self,
        block: &HirBlock,
        local_derivs: &HashMap<(SymbolId, SymbolId), SymbolId>,
    ) -> HirBlock {
        match block {
            HirBlock::Let {
                scope,
                bindings,
                body,
                ty,
                span,
            } => {
                let mut new_bindings = Vec::new();
                let mut updated_derivs = local_derivs.clone();

                for b in bindings {
                    if let FuncBodyKind::Explicit(HirBlock::Expr(inner_expr)) = &b.body {
                        if let HirExprKind::DerivExpr {
                            expr: target_expr,
                            wrt,
                        } = &inner_expr.kind
                        {
                            let diff_expr = self.diff_expr(*scope, target_expr, *wrt, &updated_derivs);
                            let simplified = simplify_expr(diff_expr);
                            new_bindings.push(HirFuncDef {
                                symbol: b.symbol,
                                specifiers: b.specifiers.clone(),
                                params: b.params.clone(),
                                body: FuncBodyKind::Explicit(HirBlock::Expr(Box::new(simplified))),
                                origin: b.origin,
                                ty: b.ty.clone(),
                                span: b.span,
                            });
                            continue;
                        }
                    }

                    let lowered_b_body = match &b.body {
                        FuncBodyKind::Explicit(b_blk) => {
                            FuncBodyKind::Explicit(self.lower_explicit_block(b_blk, &updated_derivs))
                        }
                        other => other.clone(),
                    };

                    new_bindings.push(HirFuncDef {
                        symbol: b.symbol,
                        specifiers: b.specifiers.clone(),
                        params: b.params.clone(),
                        body: lowered_b_body.clone(),
                        origin: b.origin,
                        ty: b.ty.clone(),
                        span: b.span,
                    });

                    if b.params.is_empty() {
                        if let FuncBodyKind::Explicit(b_blk) = &lowered_b_body {
                            let mut free_vars = Vec::new();
                            self.collect_block_refs(b_blk, &mut free_vars);
                            for wrt_cand in free_vars {
                                let cand_kind = self.program.symbols.get_symbol(wrt_cand).kind;
                                if matches!(cand_kind, SymbolKind::Parameter | SymbolKind::LetBinding) {
                                    let b_name = self.program.symbols.get_symbol(b.symbol).name.clone();
                                    let wrt_name = self.program.symbols.get_symbol(wrt_cand).name.clone();
                                    let d_name = format!("$d_{}_{}_{}", b_name, wrt_name, self.next_local_id);
                                    self.next_local_id += 1;
                                    let d_sym = self.program.symbols.insert_symbol(
                                        *scope,
                                        d_name,
                                        SymbolKind::LetBinding,
                                        Type::Real,
                                        0,
                                        false,
                                        Some(b.span),
                                        Vec::new(),
                                    );
                                    let d_blk = self.diff_block(*scope, b_blk, wrt_cand, &updated_derivs);
                                    let d_simp = simplify_block(d_blk);
                                    new_bindings.push(HirFuncDef {
                                        symbol: d_sym,
                                        specifiers: Vec::new(),
                                        params: Vec::new(),
                                        body: FuncBodyKind::Explicit(d_simp),
                                        origin: Some(DerivOrigin::AutoGenerated),
                                        ty: Type::Real,
                                        span: b.span,
                                    });
                                    updated_derivs.insert((b.symbol, wrt_cand), d_sym);
                                }
                            }
                        }
                    }
                }

                let lowered_body = self.lower_explicit_block(body, &updated_derivs);
                HirBlock::Let {
                    scope: *scope,
                    bindings: new_bindings,
                    body: Box::new(lowered_body),
                    ty: ty.clone(),
                    span: *span,
                }
            }

            HirBlock::Expr(expr) => {
                let lowered = self.lower_explicit_expr(expr, local_derivs);
                HirBlock::Expr(Box::new(lowered))
            }
        }
    }

    fn lower_explicit_expr(
        &mut self,
        expr: &HirExpr,
        local_derivs: &HashMap<(SymbolId, SymbolId), SymbolId>,
    ) -> HirExpr {
        match &expr.kind {
            HirExprKind::DerivExpr { expr: inner, wrt } => {
                let scope = self.program.top_scope;
                let diffed = self.diff_expr(scope, inner, *wrt, local_derivs);
                simplify_expr(diffed)
            }
            HirExprKind::SymbolRef(sym_id) => {
                let info = self.program.symbols.get_symbol(*sym_id);
                if info.kind == SymbolKind::SyntheticDeriv && info.arity == 0 {
                    if let Some(def) = self.program.defs.iter().find(|d| d.symbol == *sym_id).cloned() {
                        if let FuncBodyKind::Explicit(HirBlock::Expr(inner)) = &def.body {
                            if let HirExprKind::DerivExpr {
                                expr: target_expr,
                                wrt,
                            } = &inner.kind
                            {
                                let scope = info.scope;
                                let diffed = self.diff_expr(scope, target_expr, *wrt, local_derivs);
                                return simplify_expr(diffed);
                            }
                        }
                    }
                }
                expr.clone()
            }
            HirExprKind::Call { callee, args } => HirExpr {
                kind: HirExprKind::Call {
                    callee: Box::new(self.lower_explicit_expr(callee, local_derivs)),
                    args: args
                        .iter()
                        .map(|a| self.lower_explicit_expr(a, local_derivs))
                        .collect(),
                },
                ty: expr.ty.clone(),
                span: expr.span,
            },
            HirExprKind::Unary { op, operand } => HirExpr {
                kind: HirExprKind::Unary {
                    op: *op,
                    operand: Box::new(self.lower_explicit_expr(operand, local_derivs)),
                },
                ty: expr.ty.clone(),
                span: expr.span,
            },
            HirExprKind::Binary { op, left, right } => HirExpr {
                kind: HirExprKind::Binary {
                    op: *op,
                    left: Box::new(self.lower_explicit_expr(left, local_derivs)),
                    right: Box::new(self.lower_explicit_expr(right, local_derivs)),
                },
                ty: expr.ty.clone(),
                span: expr.span,
            },
            HirExprKind::If {
                specifiers,
                cond,
                then_branch,
                else_branch,
            } => HirExpr {
                kind: HirExprKind::If {
                    specifiers: specifiers.clone(),
                    cond: Box::new(self.lower_explicit_expr(cond, local_derivs)),
                    then_branch: Box::new(self.lower_explicit_block(then_branch, local_derivs)),
                    else_branch: Box::new(self.lower_explicit_block(else_branch, local_derivs)),
                },
                ty: expr.ty.clone(),
                span: expr.span,
            },
            _ => expr.clone(),
        }
    }

    fn diff_block(
        &mut self,
        scope: ScopeId,
        block: &HirBlock,
        wrt: SymbolId,
        local_derivs: &HashMap<(SymbolId, SymbolId), SymbolId>,
    ) -> HirBlock {
        match block {
            HirBlock::Let {
                scope: let_scope,
                bindings,
                body,
                ty,
                span,
            } => {
                let mut new_bindings = Vec::new();
                let mut updated_derivs = local_derivs.clone();

                for b in bindings {
                    new_bindings.push(b.clone());
                    if b.params.is_empty() {
                        if let FuncBodyKind::Explicit(b_blk) = &b.body {
                            let b_name = self.program.symbols.get_symbol(b.symbol).name.clone();
                            let wrt_name = self.program.symbols.get_symbol(wrt).name.clone();
                            let d_name = format!("$d_{}_{}_{}", b_name, wrt_name, self.next_local_id);
                            self.next_local_id += 1;
                            let d_sym = self.program.symbols.insert_symbol(
                                *let_scope,
                                d_name,
                                SymbolKind::LetBinding,
                                Type::Real,
                                0,
                                false,
                                Some(b.span),
                                Vec::new(),
                            );
                            let d_blk = self.diff_block(*let_scope, b_blk, wrt, &updated_derivs);
                            new_bindings.push(HirFuncDef {
                                symbol: d_sym,
                                specifiers: Vec::new(),
                                params: Vec::new(),
                                body: FuncBodyKind::Explicit(d_blk),
                                origin: Some(DerivOrigin::AutoGenerated),
                                ty: Type::Real,
                                span: b.span,
                            });
                            updated_derivs.insert((b.symbol, wrt), d_sym);
                        }
                    }
                }

                let diff_body = self.diff_block(*let_scope, body, wrt, &updated_derivs);
                HirBlock::Let {
                    scope: *let_scope,
                    bindings: new_bindings,
                    body: Box::new(diff_body),
                    ty: ty.clone(),
                    span: *span,
                }
            }
            HirBlock::Expr(expr) => {
                HirBlock::Expr(Box::new(self.diff_expr(scope, expr, wrt, local_derivs)))
            }
        }
    }

    fn diff_expr(
        &mut self,
        scope: ScopeId,
        expr: &HirExpr,
        wrt: SymbolId,
        local_derivs: &HashMap<(SymbolId, SymbolId), SymbolId>,
    ) -> HirExpr {
        let span = expr.span;
        match &expr.kind {
            HirExprKind::IntLit(_) | HirExprKind::FloatLit(_) => Self::real_lit(0.0, span),

            HirExprKind::SymbolRef(sym_id) => {
                if *sym_id == wrt {
                    return Self::real_lit(1.0, span);
                }
                if let Some(&d_sym) = local_derivs.get(&(*sym_id, wrt)) {
                    return HirExpr {
                        kind: HirExprKind::SymbolRef(d_sym),
                        ty: Type::Real,
                        span,
                    };
                }
                let info = self.program.symbols.get_symbol(*sym_id);
                if info.kind == SymbolKind::LetBinding && info.arity == 0 {
                    if let Some(def) = self.find_binding_def(*sym_id) {
                        if let FuncBodyKind::Explicit(blk) = &def.body {
                            if let HirBlock::Expr(inner) = self.diff_block(scope, blk, wrt, local_derivs) {
                                return *inner;
                            }
                        }
                    }
                }
                Self::real_lit(0.0, span)
            }

            HirExprKind::Unary { op, operand } => match op {
                UnaryOp::Pos => self.diff_expr(scope, operand, wrt, local_derivs),
                UnaryOp::Neg => HirExpr {
                    kind: HirExprKind::Unary {
                        op: UnaryOp::Neg,
                        operand: Box::new(self.diff_expr(scope, operand, wrt, local_derivs)),
                    },
                    ty: Type::Real,
                    span,
                },
                UnaryOp::Not => Self::real_lit(0.0, span),
            },

            HirExprKind::Binary { op, left, right } => {
                let du = self.diff_expr(scope, left, wrt, local_derivs);
                let dv = self.diff_expr(scope, right, wrt, local_derivs);
                let u = (**left).clone();
                let v = (**right).clone();

                match op {
                    BinaryOp::Add => Self::bin(BinaryOp::Add, du, dv, span),
                    BinaryOp::Sub => Self::bin(BinaryOp::Sub, du, dv, span),
                    BinaryOp::Mul => {
                        let left_term = Self::bin(BinaryOp::Mul, du, v, span);
                        let right_term = Self::bin(BinaryOp::Mul, u, dv, span);
                        Self::bin(BinaryOp::Add, left_term, right_term, span)
                    }
                    BinaryOp::Div => {
                        let num_l = Self::bin(BinaryOp::Mul, du, v.clone(), span);
                        let num_r = Self::bin(BinaryOp::Mul, u, dv, span);
                        let num = Self::bin(BinaryOp::Sub, num_l, num_r, span);
                        let den = Self::bin(BinaryOp::Mul, v.clone(), v, span);
                        Self::bin(BinaryOp::Div, num, den, span)
                    }
                    BinaryOp::Pow => {
                        let v_minus_1 = Self::bin(BinaryOp::Sub, v.clone(), Self::real_lit(1.0, span), span);
                        let u_pow_vm1 = Self::bin(BinaryOp::Pow, u.clone(), v_minus_1, span);
                        let term1 = Self::bin(
                            BinaryOp::Mul,
                            v.clone(),
                            Self::bin(BinaryOp::Mul, u_pow_vm1, du, span),
                            span,
                        );

                        if matches!(v.kind, HirExprKind::FloatLit(_) | HirExprKind::IntLit(_)) {
                            term1
                        } else {
                            let ln_sym = self.program.symbols.resolve(scope, "ln").map(|s| s.id);
                            if let Some(ln_id) = ln_sym {
                                let ln_u = HirExpr {
                                    kind: HirExprKind::Call {
                                        callee: Box::new(HirExpr {
                                            kind: HirExprKind::SymbolRef(ln_id),
                                            ty: Type::func(vec![Type::Real], Type::Real),
                                            span,
                                        }),
                                        args: vec![u.clone()],
                                    },
                                    ty: Type::Real,
                                    span,
                                };
                                let u_pow_v = Self::bin(BinaryOp::Pow, u, v, span);
                                let term2 = Self::bin(
                                    BinaryOp::Mul,
                                    u_pow_v,
                                    Self::bin(BinaryOp::Mul, ln_u, dv, span),
                                    span,
                                );
                                Self::bin(BinaryOp::Add, term1, term2, span)
                            } else {
                                term1
                            }
                        }
                    }
                    _ => Self::real_lit(0.0, span),
                }
            }

            HirExprKind::If {
                specifiers,
                cond,
                then_branch,
                else_branch,
            } => HirExpr {
                kind: HirExprKind::If {
                    specifiers: specifiers.clone(),
                    cond: cond.clone(),
                    then_branch: Box::new(self.diff_block(scope, then_branch, wrt, local_derivs)),
                    else_branch: Box::new(self.diff_block(scope, else_branch, wrt, local_derivs)),
                },
                ty: Type::Real,
                span,
            },

            HirExprKind::Call { callee, args } => {
                if let HirExprKind::SymbolRef(callee_id) = callee.kind {
                    let callee_info = self.program.symbols.get_symbol(callee_id).clone();
                    if callee_info.kind == SymbolKind::Builtin && args.len() == 1 {
                        let du = self.diff_expr(scope, &args[0], wrt, local_derivs);
                        if let Some(res) =
                            self.diff_builtin_call(&callee_info.name, &args[0], &du, span)
                        {
                            return res;
                        }
                    }

                    if callee_info.arity == args.len() && !args.is_empty() {
                        let param_names = self.resolve_param_names(callee_id, args.len());
                        let mut terms = Vec::new();
                        for (idx, (arg_expr, p_name)) in
                            args.iter().zip(param_names.iter()).enumerate()
                        {
                            let d_arg = self.diff_expr(scope, arg_expr, wrt, local_derivs);
                            let partial_sym =
                                self.get_or_create_symbolic_deriv_fn(callee_id, p_name, span);
                            let partial_call = HirExpr {
                                kind: HirExprKind::Call {
                                    callee: Box::new(HirExpr {
                                        kind: HirExprKind::SymbolRef(partial_sym),
                                        ty: callee_info.ty.clone(),
                                        span,
                                    }),
                                    args: args.clone(),
                                },
                                ty: Type::Real,
                                span,
                            };
                            let term = Self::bin(BinaryOp::Mul, partial_call, d_arg, span);
                            if idx == 0 {
                                terms.push(term);
                            } else {
                                let prev = terms.pop().unwrap();
                                terms.push(Self::bin(BinaryOp::Add, prev, term, span));
                            }
                        }
                        if let Some(total) = terms.pop() {
                            return total;
                        }
                    }
                }
                Self::real_lit(0.0, span)
            }

            HirExprKind::DerivExpr { expr: inner, wrt: inner_wrt } => {
                let first = self.diff_expr(scope, inner, *inner_wrt, local_derivs);
                self.diff_expr(scope, &first, wrt, local_derivs)
            }
        }
    }

    fn diff_builtin_call(
        &self,
        name: &str,
        u: &HirExpr,
        du: &HirExpr,
        span: Span,
    ) -> Option<HirExpr> {
        let call_builtin = |fn_name: &str, arg: HirExpr| -> Option<HirExpr> {
            let sym = self.program.symbols.resolve(ScopeId(0), fn_name)?;
            Some(HirExpr {
                kind: HirExprKind::Call {
                    callee: Box::new(HirExpr {
                        kind: HirExprKind::SymbolRef(sym.id),
                        ty: Type::func(vec![Type::Real], Type::Real),
                        span,
                    }),
                    args: vec![arg],
                },
                ty: Type::Real,
                span,
            })
        };

        let local_deriv = match name {
            "sin" => call_builtin("cos", u.clone())?,
            "cos" => HirExpr {
                kind: HirExprKind::Unary {
                    op: UnaryOp::Neg,
                    operand: Box::new(call_builtin("sin", u.clone())?),
                },
                ty: Type::Real,
                span,
            },
            "tan" => {
                let c = call_builtin("cos", u.clone())?;
                let c2 = Self::bin(BinaryOp::Mul, c.clone(), c, span);
                Self::bin(BinaryOp::Div, Self::real_lit(1.0, span), c2, span)
            }
            "asin" => {
                let u2 = Self::bin(BinaryOp::Mul, u.clone(), u.clone(), span);
                let inner = Self::bin(BinaryOp::Sub, Self::real_lit(1.0, span), u2, span);
                let denom = call_builtin("sqrt", inner)?;
                Self::bin(BinaryOp::Div, Self::real_lit(1.0, span), denom, span)
            }
            "acos" => {
                let u2 = Self::bin(BinaryOp::Mul, u.clone(), u.clone(), span);
                let inner = Self::bin(BinaryOp::Sub, Self::real_lit(1.0, span), u2, span);
                let denom = call_builtin("sqrt", inner)?;
                Self::bin(BinaryOp::Div, Self::real_lit(-1.0, span), denom, span)
            }
            "atan" => {
                let u2 = Self::bin(BinaryOp::Mul, u.clone(), u.clone(), span);
                let denom = Self::bin(BinaryOp::Add, Self::real_lit(1.0, span), u2, span);
                Self::bin(BinaryOp::Div, Self::real_lit(1.0, span), denom, span)
            }
            "exp" => call_builtin("exp", u.clone())?,
            "ln" => Self::bin(BinaryOp::Div, Self::real_lit(1.0, span), u.clone(), span),
            "abs" => HirExpr {
                kind: HirExprKind::If {
                    specifiers: Vec::new(),
                    cond: Box::new(HirExpr {
                        kind: HirExprKind::Binary {
                            op: BinaryOp::Lt,
                            left: Box::new(u.clone()),
                            right: Box::new(Self::real_lit(0.0, span)),
                        },
                        ty: Type::Bool,
                        span,
                    }),
                    then_branch: Box::new(HirBlock::Expr(Box::new(Self::real_lit(-1.0, span)))),
                    else_branch: Box::new(HirBlock::Expr(Box::new(Self::real_lit(1.0, span)))),
                },
                ty: Type::Real,
                span,
            },
            "sqrt" => {
                let s = call_builtin("sqrt", u.clone())?;
                let denom = Self::bin(BinaryOp::Mul, Self::real_lit(2.0, span), s, span);
                Self::bin(BinaryOp::Div, Self::real_lit(1.0, span), denom, span)
            }
            _ => return None,
        };

        Some(Self::bin(BinaryOp::Mul, local_deriv, du.clone(), span))
    }

    fn get_or_create_symbolic_deriv_fn(
        &mut self,
        target_sym: SymbolId,
        wrt_name: &str,
        span: Span,
    ) -> SymbolId {
        if let Some(entry) = self.program.derivatives.get(target_sym, wrt_name) {
            return entry.deriv_symbol;
        }

        let target_info = self.program.symbols.get_symbol(target_sym).clone();
        let deriv_name = format!("$df${}${}", target_info.name, wrt_name);
        let deriv_sym = self.program.symbols.insert_symbol(
            target_info.scope,
            deriv_name,
            SymbolKind::SyntheticDeriv,
            target_info.ty.clone(),
            target_info.arity,
            false,
            Some(span),
            Vec::new(),
        );

        self.program.derivatives.insert(DerivEntry {
            target: target_sym,
            wrt: wrt_name.to_string(),
            deriv_symbol: deriv_sym,
            origin: DerivOrigin::AutoGenerated,
        });

        if let Some((params, body)) =
            self.synthesize_function_deriv(deriv_sym, target_sym, wrt_name, span)
        {
            self.extra_defs.push(HirFuncDef {
                symbol: deriv_sym,
                specifiers: Vec::new(),
                params,
                body: FuncBodyKind::Explicit(body),
                origin: Some(DerivOrigin::AutoGenerated),
                ty: target_info.ty,
                span,
            });
        } else {
            self.extra_defs.push(HirFuncDef {
                symbol: deriv_sym,
                specifiers: Vec::new(),
                params: Vec::new(),
                body: FuncBodyKind::AutoDeriv {
                    target: target_sym,
                    wrt: wrt_name.to_string(),
                },
                origin: Some(DerivOrigin::AutoGenerated),
                ty: target_info.ty,
                span,
            });
        }

        deriv_sym
    }

    fn resolve_param_names(&self, target: SymbolId, arity: usize) -> Vec<String> {
        let mut current = target;
        loop {
            if let Some(def) = self.program.defs.iter().find(|d| d.symbol == current) {
                if !def.params.is_empty() {
                    return def
                        .params
                        .iter()
                        .map(|id| self.program.symbols.get_symbol(*id).name.clone())
                        .collect();
                }
            }
            if let Some(entry) = self
                .program
                .derivatives
                .all_entries()
                .find(|e| e.deriv_symbol == current)
            {
                current = entry.target;
            } else if arity == 1 {
                return vec!["x".to_string()];
            } else {
                return (0..arity).map(|i| format!("x{}", i)).collect();
            }
        }
    }

    fn find_binding_def(&self, sym: SymbolId) -> Option<HirFuncDef> {
        for def in &self.program.defs {
            if def.symbol == sym {
                return Some(def.clone());
            }
            if let FuncBodyKind::Explicit(blk) = &def.body {
                if let Some(found) = Self::find_in_block(blk, sym) {
                    return Some(found);
                }
            }
        }
        None
    }

    fn find_in_block(block: &HirBlock, sym: SymbolId) -> Option<HirFuncDef> {
        if let HirBlock::Let { bindings, body, .. } = block {
            for b in bindings {
                if b.symbol == sym {
                    return Some(b.clone());
                }
                if let FuncBodyKind::Explicit(b_blk) = &b.body {
                    if let Some(found) = Self::find_in_block(b_blk, sym) {
                        return Some(found);
                    }
                }
            }
            return Self::find_in_block(body, sym);
        }
        None
    }

    fn collect_block_refs(&self, block: &HirBlock, out: &mut Vec<SymbolId>) {
        match block {
            HirBlock::Let { bindings, body, .. } => {
                for b in bindings {
                    if let FuncBodyKind::Explicit(b_blk) = &b.body {
                        self.collect_block_refs(b_blk, out);
                    }
                }
                self.collect_block_refs(body, out);
            }
            HirBlock::Expr(expr) => self.collect_expr_refs(expr, out),
        }
    }

    fn collect_expr_refs(&self, expr: &HirExpr, out: &mut Vec<SymbolId>) {
        match &expr.kind {
            HirExprKind::SymbolRef(id) => {
                if !out.contains(id) {
                    out.push(*id);
                }
            }
            HirExprKind::Call { callee, args } => {
                self.collect_expr_refs(callee, out);
                for a in args {
                    self.collect_expr_refs(a, out);
                }
            }
            HirExprKind::Unary { operand, .. } => self.collect_expr_refs(operand, out),
            HirExprKind::Binary { left, right, .. } => {
                self.collect_expr_refs(left, out);
                self.collect_expr_refs(right, out);
            }
            HirExprKind::If {
                cond,
                then_branch,
                else_branch,
                ..
            } => {
                self.collect_expr_refs(cond, out);
                self.collect_block_refs(then_branch, out);
                self.collect_block_refs(else_branch, out);
            }
            HirExprKind::DerivExpr { expr: inner, .. } => self.collect_expr_refs(inner, out),
            _ => {}
        }
    }

    fn remap_block(&self, block: &HirBlock, map: &HashMap<SymbolId, SymbolId>) -> HirBlock {
        match block {
            HirBlock::Let {
                scope,
                bindings,
                body,
                ty,
                span,
            } => HirBlock::Let {
                scope: *scope,
                bindings: bindings
                    .iter()
                    .map(|b| HirFuncDef {
                        symbol: b.symbol,
                        specifiers: b.specifiers.clone(),
                        params: b.params.clone(),
                        body: match &b.body {
                            FuncBodyKind::Explicit(blk) => {
                                FuncBodyKind::Explicit(self.remap_block(blk, map))
                            }
                            other => other.clone(),
                        },
                        origin: b.origin,
                        ty: b.ty.clone(),
                        span: b.span,
                    })
                    .collect(),
                body: Box::new(self.remap_block(body, map)),
                ty: ty.clone(),
                span: *span,
            },
            HirBlock::Expr(expr) => HirBlock::Expr(Box::new(self.remap_expr(expr, map))),
        }
    }

    fn remap_expr(&self, expr: &HirExpr, map: &HashMap<SymbolId, SymbolId>) -> HirExpr {
        match &expr.kind {
            HirExprKind::SymbolRef(id) => HirExpr {
                kind: HirExprKind::SymbolRef(map.get(id).copied().unwrap_or(*id)),
                ty: expr.ty.clone(),
                span: expr.span,
            },
            HirExprKind::Call { callee, args } => HirExpr {
                kind: HirExprKind::Call {
                    callee: Box::new(self.remap_expr(callee, map)),
                    args: args.iter().map(|a| self.remap_expr(a, map)).collect(),
                },
                ty: expr.ty.clone(),
                span: expr.span,
            },
            HirExprKind::Unary { op, operand } => HirExpr {
                kind: HirExprKind::Unary {
                    op: *op,
                    operand: Box::new(self.remap_expr(operand, map)),
                },
                ty: expr.ty.clone(),
                span: expr.span,
            },
            HirExprKind::Binary { op, left, right } => HirExpr {
                kind: HirExprKind::Binary {
                    op: *op,
                    left: Box::new(self.remap_expr(left, map)),
                    right: Box::new(self.remap_expr(right, map)),
                },
                ty: expr.ty.clone(),
                span: expr.span,
            },
            HirExprKind::If {
                specifiers,
                cond,
                then_branch,
                else_branch,
            } => HirExpr {
                kind: HirExprKind::If {
                    specifiers: specifiers.clone(),
                    cond: Box::new(self.remap_expr(cond, map)),
                    then_branch: Box::new(self.remap_block(then_branch, map)),
                    else_branch: Box::new(self.remap_block(else_branch, map)),
                },
                ty: expr.ty.clone(),
                span: expr.span,
            },
            HirExprKind::DerivExpr { expr: inner, wrt } => HirExpr {
                kind: HirExprKind::DerivExpr {
                    expr: Box::new(self.remap_expr(inner, map)),
                    wrt: map.get(wrt).copied().unwrap_or(*wrt),
                },
                ty: expr.ty.clone(),
                span: expr.span,
            },
            _ => expr.clone(),
        }
    }

    fn real_lit(val: f64, span: Span) -> HirExpr {
        HirExpr {
            kind: HirExprKind::FloatLit(val),
            ty: Type::Real,
            span,
        }
    }

    fn bin(op: BinaryOp, left: HirExpr, right: HirExpr, span: Span) -> HirExpr {
        HirExpr {
            kind: HirExprKind::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            },
            ty: Type::Real,
            span,
        }
    }
}

pub fn synthesize_symbolic_derivatives(program: &mut HirProgram, default_mode: AdMode) {
    SymbolicDifferentiator::new(program, default_mode).lower_program();
}
