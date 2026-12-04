use std::collections::HashSet;

use crate::lexer::Span;
use crate::parser::{BinaryOp, Block, Expr, ExprKind, FuncDefKind, Program, UnaryOp};

use super::error::{SemanticError, SemanticErrorKind};
use super::hir::{FuncBodyKind, HirBlock, HirExpr, HirExprKind, HirFuncDef, HirProgram};
use super::symbol::{
    DerivEntry, DerivOrigin, DerivativeTable, ScopeId, SymbolId, SymbolKind, SymbolTable,
};
use super::types::{Type, TypeEnv, TypeVarId};

pub struct SemanticAnalyzer {
    symbols: SymbolTable,
    derivatives: DerivativeTable,
    type_env: TypeEnv,
    synthetic_defs: Vec<HirFuncDef>,
    next_expr_deriv_id: usize,
}

impl Default for SemanticAnalyzer {
    fn default() -> Self {
        Self::new()
    }
}

impl SemanticAnalyzer {
    pub fn new() -> Self {
        Self {
            symbols: SymbolTable::new(),
            derivatives: DerivativeTable::new(),
            type_env: TypeEnv::new(),
            synthetic_defs: Vec::new(),
            next_expr_deriv_id: 0,
        }
    }

    pub fn analyze_program(mut self, program: &Program) -> Result<HirProgram, SemanticError> {
        let prelude_scope = ScopeId(0);
        let top_scope = self.symbols.push_scope(Some(prelude_scope), "program");

        let mut top_slots: Vec<Option<SymbolId>> = Vec::with_capacity(program.defs.len());
        for def in &program.defs {
            match &def.kind {
                FuncDefKind::Function {
                    specifiers,
                    name,
                    params,
                    ..
                } => {
                    let sym_id = self.declare_function_header(
                        top_scope,
                        name,
                        params,
                        specifiers.iter().map(|s| s.name.clone()).collect(),
                        SymbolKind::Function,
                        def.span,
                        true,
                    )?;
                    top_slots.push(Some(sym_id));
                }
                FuncDefKind::TrustMeDeriv { .. } => {
                    top_slots.push(None);
                }
            }
        }

        let mut explicit_defs = Vec::with_capacity(program.defs.len());
        for (def, slot) in program.defs.iter().zip(top_slots.into_iter()) {
            match &def.kind {
                FuncDefKind::TrustMeDeriv { target, wrt, body } => {
                    let hir_def = self.analyze_trust_me_rule(top_scope, target, wrt, body, def.span)?;
                    explicit_defs.push(hir_def);
                }
                FuncDefKind::Function {
                    specifiers,
                    params,
                    body,
                    ..
                } => {
                    let sym_id = slot.expect("function slot must exist");
                    let hir_def = self.analyze_function_body(
                        top_scope,
                        sym_id,
                        specifiers.iter().map(|s| s.name.clone()).collect(),
                        params,
                        body,
                        def.span,
                    )?;
                    explicit_defs.push(hir_def);
                }
            }
        }

        let mut all_defs = self.synthetic_defs.split_off(0);
        all_defs.extend(explicit_defs);

        let total_syms = self.symbols.all_symbols().len();
        for id in 0..total_syms {
            let sym_id = SymbolId(id);
            let finalized = self.type_env.finalize(&self.symbols.get_symbol(sym_id).ty);
            self.symbols.get_symbol_mut(sym_id).ty = finalized;
        }

        for def in &mut all_defs {
            self.finalize_func_def(def);
        }

        Ok(HirProgram {
            defs: all_defs,
            symbols: self.symbols,
            derivatives: self.derivatives,
            top_scope,
            span: program.span,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn declare_function_header(
        &mut self,
        scope: ScopeId,
        name: &str,
        params: &[String],
        specifiers: Vec<String>,
        kind: SymbolKind,
        span: Span,
        allow_output_rebind: bool,
    ) -> Result<SymbolId, SemanticError> {
        let mut seen_params = HashSet::new();
        for p in params {
            if !seen_params.insert(p.clone()) {
                return Err(SemanticError::new(
                    SemanticErrorKind::DuplicateParameter { name: p.clone() },
                    span,
                ));
            }
        }

        if allow_output_rebind && name == "output" {
            if let Some(existing) = self.symbols.resolve(scope, "output") {
                if existing.mutable {
                    let out_id = existing.id;
                    if !params.is_empty() {
                        return Err(SemanticError::new(
                            SemanticErrorKind::ArityMismatch {
                                callee: "output".to_string(),
                                expected: 0,
                                found: params.len(),
                            },
                            span,
                        ));
                    }
                    return Ok(out_id);
                }
            }
        }

        if let Some(existing) = self.symbols.lookup_local(scope, name) {
            return Err(SemanticError::new(
                SemanticErrorKind::DuplicateDefinition {
                    name: name.to_string(),
                    previous_span: existing.def_span.unwrap_or(span),
                },
                span,
            ));
        }

        if allow_output_rebind && name == "input" {
            if let Some(existing) = self.symbols.resolve(scope, "input") {
                return Err(SemanticError::new(
                    SemanticErrorKind::CannotReassignImmutable {
                        name: "input".to_string(),
                        original_span: existing.def_span.unwrap_or(span),
                    },
                    span,
                ));
            }
        }

        let ty = if params.is_empty() {
            self.type_env.fresh_var()
        } else {
            let param_tys: Vec<Type> = (0..params.len())
                .map(|_| self.type_env.fresh_var())
                .collect();
            let ret_ty = self.type_env.fresh_var();
            Type::func(param_tys, ret_ty)
        };

        Ok(self.symbols.insert_symbol(
            scope,
            name,
            kind,
            ty,
            params.len(),
            false,
            Some(span),
            specifiers,
        ))
    }

    fn analyze_function_body(
        &mut self,
        parent_scope: ScopeId,
        sym_id: SymbolId,
        specifiers: Vec<String>,
        params: &[String],
        body: &Block,
        span: Span,
    ) -> Result<HirFuncDef, SemanticError> {
        let fn_name = self.symbols.get_symbol(sym_id).name.clone();
        let fn_ty = self.symbols.get_symbol(sym_id).ty.clone();

        let outer_env_vars = self.collect_scope_free_vars(parent_scope, Some(sym_id));

        let (param_tys, expected_ret_ty) = match self.type_env.prune(&fn_ty) {
            Type::Func { params: p_tys, ret } => (p_tys, *ret),
            other => (Vec::new(), other),
        };

        let body_scope = self
            .symbols
            .push_scope(Some(parent_scope), format!("fn:{}", fn_name));

        let mut param_symbols = Vec::with_capacity(params.len());
        for (p_name, p_ty) in params.iter().zip(param_tys.into_iter()) {
            let p_id = self.symbols.insert_symbol(
                body_scope,
                p_name,
                SymbolKind::Parameter,
                p_ty,
                0,
                false,
                Some(span),
                Vec::new(),
            );
            param_symbols.push(p_id);
        }

        let hir_body = self.analyze_block(body_scope, body)?;
        let unified_ret = self.type_env.unify(
            &expected_ret_ty,
            hir_body.ty(),
            &format!("body of '{}'", fn_name),
            span,
        )?;

        for &p_id in &param_symbols {
            let resolved_p = self.type_env.resolve(&self.symbols.get_symbol(p_id).ty);
            self.symbols.get_symbol_mut(p_id).ty = resolved_p;
        }

        let full_ty = if param_symbols.is_empty() {
            unified_ret
        } else {
            let resolved_params: Vec<Type> = param_symbols
                .iter()
                .map(|id| self.symbols.get_symbol(*id).ty.clone())
                .collect();
            Type::func(resolved_params, unified_ret)
        };

        let scheme = self.type_env.generalize(&full_ty, &outer_env_vars);
        let sym_info = self.symbols.get_symbol_mut(sym_id);
        sym_info.ty = full_ty.clone();
        sym_info.scheme = scheme;

        Ok(HirFuncDef {
            symbol: sym_id,
            specifiers,
            params: param_symbols,
            body: FuncBodyKind::Explicit(hir_body),
            origin: None,
            ty: full_ty,
            span,
        })
    }

    fn analyze_trust_me_rule(
        &mut self,
        scope: ScopeId,
        target_name: &str,
        wrt: &str,
        body: &Block,
        span: Span,
    ) -> Result<HirFuncDef, SemanticError> {
        let target_sym = self
            .symbols
            .resolve(scope, target_name)
            .ok_or_else(|| {
                SemanticError::new(
                    SemanticErrorKind::InvalidTrustMeRule {
                        target: target_name.to_string(),
                        reason: format!("unknown target function {:?}", target_name),
                    },
                    span,
                )
            })?
            .clone();

        if target_sym.arity == 0 {
            return Err(SemanticError::new(
                SemanticErrorKind::InvalidTrustMeRule {
                    target: target_name.to_string(),
                    reason: "cannot define derivative rule for 0-arity constant".to_string(),
                },
                span,
            ));
        }

        let target_scope = target_sym.scope;
        let deriv_name = format!("$df${}${}", target_sym.name, wrt);
        let rule_scope = self
            .symbols
            .push_scope(Some(scope), format!("trust_me:{}", deriv_name));

        let wrt_id = self.symbols.insert_symbol(
            rule_scope,
            wrt,
            SymbolKind::Parameter,
            Type::Real,
            0,
            false,
            Some(span),
            Vec::new(),
        );

        let hir_body = self.analyze_block(rule_scope, body)?;
        let ret_ty = self.type_env.unify(
            &Type::Real,
            hir_body.ty(),
            &format!("trust_me df({}, {})", target_name, wrt),
            span,
        )?;

        let deriv_fn_ty = Type::func(vec![Type::Real], ret_ty);
        let deriv_sym_id = self.symbols.insert_symbol(
            target_scope,
            &deriv_name,
            SymbolKind::SyntheticDeriv,
            deriv_fn_ty.clone(),
            target_sym.arity,
            false,
            Some(span),
            Vec::new(),
        );

        self.derivatives.insert(DerivEntry {
            target: target_sym.id,
            wrt: wrt.to_string(),
            deriv_symbol: deriv_sym_id,
            origin: DerivOrigin::TrustMe,
        });

        Ok(HirFuncDef {
            symbol: deriv_sym_id,
            specifiers: Vec::new(),
            params: vec![wrt_id],
            body: FuncBodyKind::Explicit(hir_body),
            origin: Some(DerivOrigin::TrustMe),
            ty: deriv_fn_ty,
            span,
        })
    }

    fn analyze_block(&mut self, scope: ScopeId, block: &Block) -> Result<HirBlock, SemanticError> {
        match block {
            Block::Let {
                bindings,
                body,
                span,
            } => {
                let let_scope = self.symbols.push_scope(Some(scope), "let");
                let mut binding_ids = Vec::with_capacity(bindings.len());

                for b in bindings {
                    match &b.kind {
                        FuncDefKind::Function {
                            specifiers,
                            name,
                            params,
                            ..
                        } => {
                            let id = self.declare_function_header(
                                let_scope,
                                name,
                                params,
                                specifiers.iter().map(|s| s.name.clone()).collect(),
                                SymbolKind::LetBinding,
                                b.span,
                                false,
                            )?;
                            binding_ids.push(id);
                        }
                        FuncDefKind::TrustMeDeriv { target, .. } => {
                            return Err(SemanticError::new(
                                SemanticErrorKind::InvalidTrustMeRule {
                                    target: target.clone(),
                                    reason: "'trust_me' rules are only allowed at top level"
                                        .to_string(),
                                },
                                b.span,
                            ));
                        }
                    }
                }

                let mut hir_bindings = Vec::with_capacity(bindings.len());
                for (b, id) in bindings.iter().zip(binding_ids.into_iter()) {
                    if let FuncDefKind::Function {
                        specifiers,
                        params,
                        body: b_body,
                        ..
                    } = &b.kind
                    {
                        let hir_b = self.analyze_function_body(
                            let_scope,
                            id,
                            specifiers.iter().map(|s| s.name.clone()).collect(),
                            params,
                            b_body,
                            b.span,
                        )?;
                        hir_bindings.push(hir_b);
                    }
                }

                let hir_body = self.analyze_block(let_scope, body)?;
                let ty = hir_body.ty().clone();

                Ok(HirBlock::Let {
                    scope: let_scope,
                    bindings: hir_bindings,
                    body: Box::new(hir_body),
                    ty,
                    span: *span,
                })
            }

            Block::Expr(expr) => {
                let hir_expr = self.analyze_expr(scope, expr)?;
                Ok(HirBlock::Expr(Box::new(hir_expr)))
            }
        }
    }

    fn analyze_expr(&mut self, scope: ScopeId, expr: &Expr) -> Result<HirExpr, SemanticError> {
        match &expr.kind {
            ExprKind::IntLit(val) => Ok(HirExpr {
                kind: HirExprKind::IntLit(val.clone()),
                ty: Type::Int,
                span: expr.span,
            }),

            ExprKind::FloatLit(val) => Ok(HirExpr {
                kind: HirExprKind::FloatLit(*val),
                ty: Type::Real,
                span: expr.span,
            }),

            ExprKind::Ident(name) => {
                let sym = self
                    .symbols
                    .resolve(scope, name)
                    .ok_or_else(|| {
                        SemanticError::new(
                            SemanticErrorKind::UndefinedIdentifier(name.clone()),
                            expr.span,
                        )
                    })?
                    .clone();
                let instantiated_ty = self.type_env.instantiate(&sym.scheme);
                Ok(HirExpr {
                    kind: HirExprKind::SymbolRef(sym.id),
                    ty: instantiated_ty,
                    span: expr.span,
                })
            }

            ExprKind::Deriv { expr: target_expr, wrt } => {
                self.analyze_deriv_expr(scope, target_expr, wrt, expr.span)
            }

            ExprKind::Call { callee, args } => {
                let hir_callee = self.analyze_expr(scope, callee)?;
                let mut hir_args = Vec::with_capacity(args.len());
                for arg in args {
                    hir_args.push(self.analyze_expr(scope, arg)?);
                }

                let callee_name = match &hir_callee.kind {
                    HirExprKind::SymbolRef(id) => self.symbols.get_symbol(*id).name.clone(),
                    _ => "<expr>".to_string(),
                };

                let pruned_callee = self.type_env.prune(&hir_callee.ty);
                match pruned_callee {
                    Type::Func { params, ret } => {
                        if params.len() != hir_args.len() {
                            return Err(SemanticError::new(
                                SemanticErrorKind::ArityMismatch {
                                    callee: callee_name,
                                    expected: params.len(),
                                    found: hir_args.len(),
                                },
                                expr.span,
                            ));
                        }
                        for (idx, (expected_p, actual_arg)) in
                            params.iter().zip(hir_args.iter()).enumerate()
                        {
                            self.type_env.unify(
                                expected_p,
                                &actual_arg.ty,
                                &format!("argument {} of '{}'", idx + 1, callee_name),
                                actual_arg.span,
                            )?;
                        }
                        let resolved_ret = self.type_env.resolve(&ret);
                        Ok(HirExpr {
                            kind: HirExprKind::Call {
                                callee: Box::new(hir_callee),
                                args: hir_args,
                            },
                            ty: resolved_ret,
                            span: expr.span,
                        })
                    }

                    Type::Var(_) => {
                        let arg_tys: Vec<Type> = hir_args.iter().map(|a| a.ty.clone()).collect();
                        let ret_ty = self.type_env.fresh_var();
                        let expected_fn = Type::func(arg_tys, ret_ty.clone());
                        self.type_env.unify(
                            &pruned_callee,
                            &expected_fn,
                            &format!("call to '{}'", callee_name),
                            expr.span,
                        )?;
                        Ok(HirExpr {
                            kind: HirExprKind::Call {
                                callee: Box::new(hir_callee),
                                args: hir_args,
                            },
                            ty: ret_ty,
                            span: expr.span,
                        })
                    }

                    other => Err(SemanticError::new(
                        SemanticErrorKind::NotCallable {
                            found_type: self.type_env.resolve(&other).to_string(),
                        },
                        expr.span,
                    )),
                }
            }

            ExprKind::Unary { op, operand } => {
                let hir_operand = self.analyze_expr(scope, operand)?;
                let res_ty = match op {
                    UnaryOp::Neg | UnaryOp::Pos => {
                        self.type_env.unify(
                            &Type::Real,
                            &hir_operand.ty,
                            "unary arithmetic operand",
                            operand.span,
                        )?
                    }
                    UnaryOp::Not => self.type_env.unify(
                        &Type::Bool,
                        &hir_operand.ty,
                        "logical '!' operand",
                        operand.span,
                    )?,
                };
                Ok(HirExpr {
                    kind: HirExprKind::Unary {
                        op: *op,
                        operand: Box::new(hir_operand),
                    },
                    ty: res_ty,
                    span: expr.span,
                })
            }

            ExprKind::Binary { op, left, right } => {
                let hir_left = self.analyze_expr(scope, left)?;
                let hir_right = self.analyze_expr(scope, right)?;

                let res_ty = match op {
                    BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Mul
                    | BinaryOp::Div
                    | BinaryOp::Pow => {
                        self.type_env.unify(
                            &Type::Real,
                            &hir_left.ty,
                            "left arithmetic operand",
                            left.span,
                        )?;
                        self.type_env.unify(
                            &Type::Real,
                            &hir_right.ty,
                            "right arithmetic operand",
                            right.span,
                        )?;
                        Type::Real
                    }

                    BinaryOp::Lt | BinaryOp::LtEq | BinaryOp::Gt | BinaryOp::GtEq => {
                        self.type_env.unify(
                            &Type::Real,
                            &hir_left.ty,
                            "left relational operand",
                            left.span,
                        )?;
                        self.type_env.unify(
                            &Type::Real,
                            &hir_right.ty,
                            "right relational operand",
                            right.span,
                        )?;
                        Type::Bool
                    }

                    BinaryOp::Eq | BinaryOp::Neq => {
                        self.type_env.unify(
                            &hir_left.ty,
                            &hir_right.ty,
                            "equality comparison",
                            expr.span,
                        )?;
                        Type::Bool
                    }

                    BinaryOp::And | BinaryOp::Or => {
                        self.type_env.unify(
                            &Type::Bool,
                            &hir_left.ty,
                            "left logical operand",
                            left.span,
                        )?;
                        self.type_env.unify(
                            &Type::Bool,
                            &hir_right.ty,
                            "right logical operand",
                            right.span,
                        )?;
                        Type::Bool
                    }
                };

                Ok(HirExpr {
                    kind: HirExprKind::Binary {
                        op: *op,
                        left: Box::new(hir_left),
                        right: Box::new(hir_right),
                    },
                    ty: res_ty,
                    span: expr.span,
                })
            }

            ExprKind::If {
                specifiers,
                cond,
                then_branch,
                else_branch,
            } => {
                let hir_cond = self.analyze_expr(scope, cond)?;
                self.type_env.unify(
                    &Type::Bool,
                    &hir_cond.ty,
                    "'if' condition",
                    cond.span,
                )?;

                let hir_then = self.analyze_block(scope, then_branch)?;
                let hir_else = self.analyze_block(scope, else_branch)?;
                let branch_ty = self.type_env.unify(
                    hir_then.ty(),
                    hir_else.ty(),
                    "'if' branches",
                    expr.span,
                )?;

                Ok(HirExpr {
                    kind: HirExprKind::If {
                        specifiers: specifiers.iter().map(|s| s.name.clone()).collect(),
                        cond: Box::new(hir_cond),
                        then_branch: Box::new(hir_then),
                        else_branch: Box::new(hir_else),
                    },
                    ty: branch_ty,
                    span: expr.span,
                })
            }
        }
    }

    fn analyze_deriv_expr(
        &mut self,
        scope: ScopeId,
        target_expr: &Expr,
        wrt: &str,
        span: Span,
    ) -> Result<HirExpr, SemanticError> {
        let deriv_scope = self
            .symbols
            .push_scope(Some(scope), format!("df:{}", wrt));

        let wrt_id = if let Some(existing) = self.symbols.resolve(scope, wrt) {
            existing.id
        } else {
            self.symbols.insert_symbol(
                deriv_scope,
                wrt,
                SymbolKind::DerivVar,
                Type::Real,
                0,
                false,
                Some(span),
                Vec::new(),
            )
        };

        let hir_target = self.analyze_expr(deriv_scope, target_expr)?;
        let target_ty = self.type_env.resolve(&hir_target.ty);

        if let HirExprKind::SymbolRef(target_sym_id) = hir_target.kind {
            let target_info = self.symbols.get_symbol(target_sym_id).clone();
            if target_info.arity > 0 {
                let deriv_sym_id = self.get_or_create_deriv_symbol(target_sym_id, wrt, span);
                let deriv_ty = self.symbols.get_symbol(deriv_sym_id).ty.clone();
                return Ok(HirExpr {
                    kind: HirExprKind::SymbolRef(deriv_sym_id),
                    ty: deriv_ty,
                    span,
                });
            }
        }

        match target_ty {
            Type::Real | Type::Int | Type::Var(_) => {
                self.type_env
                    .unify(&Type::Real, &target_ty, "differentiated expression", span)?;

                let synthetic_name = format!("$df_expr${}${}", self.next_expr_deriv_id, wrt);
                self.next_expr_deriv_id += 1;
                let expr_deriv_sym = self.symbols.insert_symbol(
                    scope,
                    &synthetic_name,
                    SymbolKind::SyntheticDeriv,
                    Type::Real,
                    0,
                    false,
                    Some(span),
                    Vec::new(),
                );

                let deriv_node = HirExpr {
                    kind: HirExprKind::DerivExpr {
                        expr: Box::new(hir_target),
                        wrt: wrt_id,
                    },
                    ty: Type::Real,
                    span,
                };

                self.synthetic_defs.push(HirFuncDef {
                    symbol: expr_deriv_sym,
                    specifiers: Vec::new(),
                    params: Vec::new(),
                    body: FuncBodyKind::Explicit(HirBlock::Expr(Box::new(deriv_node))),
                    origin: Some(DerivOrigin::AutoGenerated),
                    ty: Type::Real,
                    span,
                });

                Ok(HirExpr {
                    kind: HirExprKind::SymbolRef(expr_deriv_sym),
                    ty: Type::Real,
                    span,
                })
            }

            other => Err(SemanticError::new(
                SemanticErrorKind::InvalidDerivTarget {
                    name: other.to_string(),
                    reason: "cannot differentiate non-numeric expression".to_string(),
                },
                span,
            )),
        }
    }

    fn get_or_create_deriv_symbol(
        &mut self,
        target_sym_id: SymbolId,
        wrt: &str,
        span: Span,
    ) -> SymbolId {
        if let Some(entry) = self.derivatives.get(target_sym_id, wrt) {
            return entry.deriv_symbol;
        }

        let target_info = self.symbols.get_symbol(target_sym_id).clone();
        let deriv_name = format!("$df${}${}", target_info.name, wrt);
        let deriv_ty = self.type_env.resolve(&target_info.ty);

        let deriv_sym_id = self.symbols.insert_symbol(
            target_info.scope,
            &deriv_name,
            SymbolKind::SyntheticDeriv,
            deriv_ty.clone(),
            target_info.arity,
            false,
            Some(span),
            Vec::new(),
        );

        self.derivatives.insert(DerivEntry {
            target: target_sym_id,
            wrt: wrt.to_string(),
            deriv_symbol: deriv_sym_id,
            origin: DerivOrigin::AutoGenerated,
        });

        self.synthetic_defs.push(HirFuncDef {
            symbol: deriv_sym_id,
            specifiers: Vec::new(),
            params: Vec::new(),
            body: FuncBodyKind::AutoDeriv {
                target: target_sym_id,
                wrt: wrt.to_string(),
            },
            origin: Some(DerivOrigin::AutoGenerated),
            ty: deriv_ty,
            span,
        });

        deriv_sym_id
    }

    fn finalize_func_def(&self, def: &mut HirFuncDef) {
        def.ty = self.type_env.finalize(&def.ty);
        if let FuncBodyKind::Explicit(block) = &mut def.body {
            self.finalize_block(block);
        }
    }

    fn finalize_block(&self, block: &mut HirBlock) {
        match block {
            HirBlock::Let {
                bindings,
                body,
                ty,
                ..
            } => {
                *ty = self.type_env.finalize(ty);
                for b in bindings {
                    self.finalize_func_def(b);
                }
                self.finalize_block(body);
            }
            HirBlock::Expr(expr) => self.finalize_expr(expr),
        }
    }

    fn finalize_expr(&self, expr: &mut HirExpr) {
        expr.ty = self.type_env.finalize(&expr.ty);
        match &mut expr.kind {
            HirExprKind::DerivExpr { expr: inner, .. } => self.finalize_expr(inner),
            HirExprKind::Call { callee, args } => {
                self.finalize_expr(callee);
                for a in args {
                    self.finalize_expr(a);
                }
            }
            HirExprKind::Unary { operand, .. } => self.finalize_expr(operand),
            HirExprKind::Binary { left, right, .. } => {
                self.finalize_expr(left);
                self.finalize_expr(right);
            }
            HirExprKind::If {
                cond,
                then_branch,
                else_branch,
                ..
            } => {
                self.finalize_expr(cond);
                self.finalize_block(then_branch);
                self.finalize_block(else_branch);
            }
            HirExprKind::IntLit(_) | HirExprKind::FloatLit(_) | HirExprKind::SymbolRef(_) => {}
        }
    }

    fn collect_scope_free_vars(
        &self,
        scope: ScopeId,
        exclude_sym: Option<SymbolId>,
    ) -> Vec<TypeVarId> {
        let mut vars = Vec::new();
        let mut current = Some(scope);
        while let Some(sc_id) = current {
            let sc = self.symbols.get_scope(sc_id);
            for &sym_id in sc.bindings.values() {
                if exclude_sym == Some(sym_id) {
                    continue;
                }
                let sym = self.symbols.get_symbol(sym_id);
                if sym.scheme.vars.is_empty() {
                    self.type_env.free_vars(&sym.ty, &mut vars);
                }
            }
            current = sc.parent;
        }
        vars
    }
}

pub fn analyze(program: &Program) -> Result<HirProgram, SemanticError> {
    SemanticAnalyzer::new().analyze_program(program)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer;
    use crate::parser;

    fn analyze_src(src: &str) -> Result<HirProgram, SemanticError> {
        let tokens = lexer::tokenize(src).expect("lexing should succeed");
        let prog = parser::parse(&tokens).expect("parsing should succeed");
        analyze(&prog)
    }

    #[test]
    fn analyzes_all_ten_shisui_examples() {
        let examples = [
            "output = let x = input y = input in sin(x * y)",
            "relu(x) = if x > 0.0 then x else 0.0\nrelu_d(x) = df(relu, x)(x)",
            "f3(x, y) = x*x*y + sin(x*y)\nf3xy(x, y) = df(df(f3, x), y)(x, y)",
            "f2(x, y) = x ^ y\nf2x(x, y) = df(f2, x)(x, y)\nf2y(x, y) = df(f2, y)(x, y)\noutput = f2x(2.0, 3.0)",
            "newton(f, fp, x0) = let fx = f(x0) in if abs(fx) < 0.00001 then x0 else newton(f, fp, x0 - fx / fp(x0))\noutput = newton(sin, df(sin, x), 2.0)",
            "twice(f, x) = f(f(x))\ncompose3(f, g, x) = f(g(x))\nsmooth(x) = sin(x) * x + x*x\noutput = twice(df(smooth, x), 1.0)",
            "p(x) = 2.0 * x + 1.0\nq(y) = sin(y) * y\nr(x) = let y = p(x) z = q(y) dz = df(z, x) in dz\noutput = r(0.5)",
            "h(x) = sin(x) * x\nh1(x) = df(h, x)(x)\nh2(x) = df(df(h, x), x)(x)\noutput = h2(1.0)",
            "f(x) = sin(x) * x + 2.0\noutput = f(1.0)\ng(x) = let y = 2.0 * x z = y ^ x in sin(z) + y\noutput = g(1.5)",
            "trust_me df(sin, x) = cos(x)\ntrust_me df(cos, x) = -sin(x)\ntrust_me df(exp, x) = exp(x)\ntrust_me df(ln, x) = 1.0 / x\ntrust_me df(abs, x) = if x < 0.0 then -1.0 else 1.0\ntrust_me df(sqrt, x) = 1.0 / (2.0 * sqrt(x))",
        ];

        for (idx, src) in examples.iter().enumerate() {
            analyze_src(src).unwrap_or_else(|e| panic!("example {} failed sema: {}", idx + 1, e));
        }
    }

    #[test]
    fn infers_higher_order_newton_signature() {
        let src = "\
newton(f, fp, x0) =
    let fx = f(x0)
    in if abs(fx) < 0.00001
       then x0
       else newton(f, fp, x0 - fx / fp(x0))
output = newton(sin, df(sin, x), 2.0)";
        let hir = analyze_src(src).unwrap();
        let newton_sym = hir.symbols.resolve(hir.top_scope, "newton").unwrap();
        assert_eq!(
            newton_sym.ty.to_string(),
            "(((Real -> Real), (Real -> Real), Real) -> Real)"
        );
    }

    #[test]
    fn caches_and_reuses_synthetic_derivative_functions_in_same_scope() {
        let src = "\
trust_me df(sin, x) = cos(x)
f3(x, y) = x*x*y + sin(x*y)
a(x, y) = df(f3, x)(x, y)
b(x, y) = df(f3, x)(x, y)
c(x, y) = df(df(f3, x), y)(x, y)
d(x) = df(sin, x)(x)";
        let hir = analyze_src(src).unwrap();

        let f3_sym = hir.symbols.resolve(hir.top_scope, "f3").unwrap();
        let sin_sym = hir.symbols.resolve(hir.top_scope, "sin").unwrap();

        let df_f3_x = hir.derivatives.get(f3_sym.id, "x").unwrap();
        assert_eq!(df_f3_x.origin, DerivOrigin::AutoGenerated);
        let df_f3_x_info = hir.symbols.get_symbol(df_f3_x.deriv_symbol);
        assert_eq!(df_f3_x_info.name, "$df$f3$x");
        assert_eq!(df_f3_x_info.scope, f3_sym.scope);

        let df_f3_xy = hir.derivatives.get(df_f3_x.deriv_symbol, "y").unwrap();
        assert_eq!(
            hir.symbols.get_symbol(df_f3_xy.deriv_symbol).name,
            "$df$$df$f3$x$y"
        );

        let df_sin_x = hir.derivatives.get(sin_sym.id, "x").unwrap();
        assert_eq!(df_sin_x.origin, DerivOrigin::TrustMe);
        assert_eq!(hir.symbols.get_symbol(df_sin_x.deriv_symbol).name, "$df$sin$x");
        assert_eq!(hir.symbols.get_symbol(df_sin_x.deriv_symbol).scope, sin_sym.scope);
    }

    #[test]
    fn detects_arity_mismatch_and_immutability_violations() {
        let err_arity = analyze_src("f(x, y) = x + y\noutput = f(1.0)").unwrap_err();
        assert!(matches!(
            err_arity.kind,
            SemanticErrorKind::ArityMismatch {
                expected: 2,
                found: 1,
                ..
            }
        ));

        let err_redef = analyze_src("f(x) = x\nf(y) = y + 1.0").unwrap_err();
        assert!(matches!(
            err_redef.kind,
            SemanticErrorKind::DuplicateDefinition { .. }
        ));
    }

    #[test]
    fn supports_let_polymorphism_across_distinct_call_sites() {
        let src = "\
apply(f, x) = f(x)
use_on_fn(g) = g(1.0)
a = apply(sin, 1.0)
b = apply(use_on_fn, sin)
output = a + b";
        let hir = analyze_src(src).unwrap();
        let apply_sym = hir.symbols.resolve(hir.top_scope, "apply").unwrap();
        assert_eq!(apply_sym.scheme.vars.len(), 2);
    }
}