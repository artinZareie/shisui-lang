use tower_lsp::lsp_types::{
    InlayHint, InlayHintKind, InlayHintLabel, InlayHintTooltip, Position,
};

use crate::lexer::{Token, TokenKind};
use crate::parser::{Block, Expr, ExprKind, FuncDef, FuncDefKind, Program};
use crate::seman::{FuncBodyKind, HirProgram, SymbolKind, Type};

use super::util::{byte_offset_to_position, pretty_hir_block};

pub fn collect_program_inlay_hints(
    text: &str,
    tokens: &[Token],
    ast: &Program,
    hir: &HirProgram,
    hints: &mut Vec<InlayHint>,
) {
    for def in &ast.defs {
        collect_func_def_hints(text, tokens, def, hir, hints);
    }
}

fn collect_func_def_hints(
    text: &str,
    tokens: &[Token],
    def: &FuncDef,
    hir: &HirProgram,
    hints: &mut Vec<InlayHint>,
) {
    match &def.kind {
        FuncDefKind::Function {
            name, params, body, ..
        } => {
            let hir_def = hir.defs.iter().find(|d| d.span == def.span).or_else(|| {
                hir.defs
                    .iter()
                    .find(|d| hir.symbols.get_symbol(d.symbol).name == *name)
            });

            if let Some(hd) = hir_def {
                if params.is_empty() {
                    if name != "output" {
                        if let Some(name_tok) = tokens.iter().find(|t| {
                            t.span.start >= def.span.start
                                && t.span.end <= def.span.end
                                && matches!(&t.kind, TokenKind::Ident(n) if n == name)
                        }) {
                            hints.push(make_type_hint(
                                byte_offset_to_position(text, name_tok.span.end),
                                format!(": {}", hd.ty),
                            ));
                        }
                    }
                } else if let Some(lparen_idx) = tokens.iter().position(|t| {
                    t.span.start >= def.span.start
                        && t.span.end <= def.span.end
                        && t.kind == TokenKind::LParen
                }) {
                    let mut param_idx = 0;
                    let mut i = lparen_idx + 1;
                    while i < tokens.len() && tokens[i].span.end <= def.span.end {
                        if tokens[i].kind == TokenKind::RParen {
                            if let Type::Func { ret, .. } = &hd.ty {
                                hints.push(make_type_hint(
                                    byte_offset_to_position(text, tokens[i].span.end),
                                    format!(" -> {}", ret),
                                ));
                            }
                            break;
                        }
                        if let TokenKind::Ident(_) = &tokens[i].kind {
                            if param_idx < hd.params.len() {
                                let p_ty = &hir.symbols.get_symbol(hd.params[param_idx]).ty;
                                hints.push(make_type_hint(
                                    byte_offset_to_position(text, tokens[i].span.end),
                                    format!(": {}", p_ty),
                                ));
                                param_idx += 1;
                            }
                        }
                        i += 1;
                    }
                }
            }

            collect_block_hints(text, tokens, body, hir, hints);
        }
        FuncDefKind::TrustMeDeriv { body, .. } => {
            collect_block_hints(text, tokens, body, hir, hints);
        }
    }
}

fn collect_block_hints(
    text: &str,
    tokens: &[Token],
    block: &Block,
    hir: &HirProgram,
    hints: &mut Vec<InlayHint>,
) {
    match block {
        Block::Let { bindings, body, .. } => {
            for b in bindings {
                collect_let_binding_hints(text, tokens, b, hir, hints);
            }
            collect_block_hints(text, tokens, body, hir, hints);
        }
        Block::Expr(expr) => {
            collect_expr_hints(text, tokens, expr, hir, hints);
        }
    }
}

fn collect_let_binding_hints(
    text: &str,
    tokens: &[Token],
    def: &FuncDef,
    hir: &HirProgram,
    hints: &mut Vec<InlayHint>,
) {
    if let FuncDefKind::Function {
        name, params, body, ..
    } = &def.kind
    {
        let sym_opt = hir
            .symbols
            .all_symbols()
            .iter()
            .find(|s| s.name == *name && s.def_span == Some(def.span));

        if let Some(sym) = sym_opt {
            if params.is_empty() {
                if let Some(name_tok) = tokens.iter().find(|t| {
                    t.span.start >= def.span.start
                        && t.span.end <= def.span.end
                        && matches!(&t.kind, TokenKind::Ident(n) if n == name)
                }) {
                    hints.push(make_type_hint(
                        byte_offset_to_position(text, name_tok.span.end),
                        format!(": {}", sym.ty),
                    ));
                }
            } else if let Type::Func { params: p_tys, ret } = &sym.ty {
                if let Some(lparen_idx) = tokens.iter().position(|t| {
                    t.span.start >= def.span.start
                        && t.span.end <= def.span.end
                        && t.kind == TokenKind::LParen
                }) {
                    let mut p_idx = 0;
                    let mut i = lparen_idx + 1;
                    while i < tokens.len() && tokens[i].span.end <= def.span.end {
                        if tokens[i].kind == TokenKind::RParen {
                            hints.push(make_type_hint(
                                byte_offset_to_position(text, tokens[i].span.end),
                                format!(" -> {}", ret),
                            ));
                            break;
                        }
                        if matches!(tokens[i].kind, TokenKind::Ident(_)) && p_idx < p_tys.len() {
                            hints.push(make_type_hint(
                                byte_offset_to_position(text, tokens[i].span.end),
                                format!(": {}", p_tys[p_idx]),
                            ));
                            p_idx += 1;
                        }
                        i += 1;
                    }
                }
            }
        }
        collect_block_hints(text, tokens, body, hir, hints);
    }
}

fn resolve_callee_param_names(callee: &Expr, arg_count: usize, hir: &HirProgram) -> Option<Vec<String>> {
    match &callee.kind {
        ExprKind::Ident(name) => {
            let sym = hir.symbols.resolve(hir.top_scope, name)?;
            if let Some(def) = hir.defs.iter().find(|d| d.symbol == sym.id) {
                if !def.params.is_empty() {
                    return Some(
                        def.params
                            .iter()
                            .map(|p_id| hir.symbols.get_symbol(*p_id).name.clone())
                            .collect(),
                    );
                }
            }
            if sym.kind == SymbolKind::Builtin && arg_count == 1 {
                return Some(vec!["x".to_string()]);
            }
            None
        }
        ExprKind::Deriv { expr: inner, .. } => {
            if let ExprKind::Ident(target_name) = &inner.kind {
                let target_sym = hir.symbols.resolve(hir.top_scope, target_name)?;
                if let Some(def) = hir.defs.iter().find(|d| d.symbol == target_sym.id) {
                    if !def.params.is_empty() {
                        return Some(
                            def.params
                                .iter()
                                .map(|p_id| hir.symbols.get_symbol(*p_id).name.clone())
                                .collect(),
                        );
                    }
                }
                if target_sym.kind == SymbolKind::Builtin && arg_count == 1 {
                    return Some(vec!["x".to_string()]);
                }
            }
            None
        }
        _ => None,
    }
}

fn collect_param_name_hints(
    text: &str,
    callee: &Expr,
    args: &[Expr],
    hir: &HirProgram,
    hints: &mut Vec<InlayHint>,
) {
    let Some(param_names) = resolve_callee_param_names(callee, args.len(), hir) else {
        return;
    };

    for (arg, param_name) in args.iter().zip(param_names.iter()) {
        if matches!(&arg.kind, ExprKind::Ident(arg_name) if arg_name == param_name) {
            continue;
        }
        hints.push(InlayHint {
            position: byte_offset_to_position(text, arg.span.start),
            label: InlayHintLabel::String(format!("{}:", param_name)),
            kind: Some(InlayHintKind::PARAMETER),
            text_edits: None,
            tooltip: Some(InlayHintTooltip::String(format!(
                "Parameter '{}'",
                param_name
            ))),
            padding_left: Some(false),
            padding_right: Some(true),
            data: None,
        });
    }
}

fn collect_expr_hints(
    text: &str,
    tokens: &[Token],
    expr: &Expr,
    hir: &HirProgram,
    hints: &mut Vec<InlayHint>,
) {
    match &expr.kind {
        ExprKind::Deriv { expr: inner, wrt } => {
            if let ExprKind::Ident(target_name) = &inner.kind {
                if let Some(target_sym) = hir.symbols.resolve(hir.top_scope, target_name) {
                    if let Some(entry) = hir.derivatives.get(target_sym.id, wrt) {
                        if let Some(d_def) =
                            hir.defs.iter().find(|d| d.symbol == entry.deriv_symbol)
                        {
                            if let FuncBodyKind::Explicit(blk) = &d_def.body {
                                let formula = pretty_hir_block(hir, blk);
                                if formula.len() <= 48 {
                                    hints.push(InlayHint {
                                        position: byte_offset_to_position(text, expr.span.end),
                                        label: InlayHintLabel::String(format!(
                                            " /* ∂ = {} */",
                                            formula
                                        )),
                                        kind: Some(InlayHintKind::PARAMETER),
                                        text_edits: None,
                                        tooltip: Some(InlayHintTooltip::String(format!(
                                            "Synthesized derivative ∂{}/∂{}",
                                            target_name, wrt
                                        ))),
                                        padding_left: Some(false),
                                        padding_right: Some(false),
                                        data: None,
                                    });
                                }
                            }
                        }
                    }
                }
            }
            collect_expr_hints(text, tokens, inner, hir, hints);
        }
        ExprKind::Call { callee, args } => {
            collect_param_name_hints(text, callee, args, hir, hints);
            collect_expr_hints(text, tokens, callee, hir, hints);
            for a in args {
                collect_expr_hints(text, tokens, a, hir, hints);
            }
        }
        ExprKind::Unary { operand, .. } => {
            collect_expr_hints(text, tokens, operand, hir, hints);
        }
        ExprKind::Binary { left, right, .. } => {
            collect_expr_hints(text, tokens, left, hir, hints);
            collect_expr_hints(text, tokens, right, hir, hints);
        }
        ExprKind::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            collect_expr_hints(text, tokens, cond, hir, hints);
            collect_block_hints(text, tokens, then_branch, hir, hints);
            collect_block_hints(text, tokens, else_branch, hir, hints);
        }
        _ => {}
    }
}

fn make_type_hint(position: Position, label: String) -> InlayHint {
    InlayHint {
        position,
        label: InlayHintLabel::String(label),
        kind: Some(InlayHintKind::TYPE),
        text_edits: None,
        tooltip: None,
        padding_left: Some(false),
        padding_right: Some(false),
        data: None,
    }
}
