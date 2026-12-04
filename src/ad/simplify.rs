use num_bigint::BigInt;
use num_traits::{One, Signed, ToPrimitive, Zero};

use crate::parser::{BinaryOp, UnaryOp};
use crate::seman::{FuncBodyKind, HirBlock, HirExpr, HirExprKind, HirFuncDef, HirProgram};

pub fn simplify_program(program: &mut HirProgram) {
    for def in &mut program.defs {
        simplify_func_def(def);
    }
}

pub fn simplify_func_def(def: &mut HirFuncDef) {
    if let FuncBodyKind::Explicit(block) = &mut def.body {
        *block = simplify_block(block.clone());
    }
}

pub fn simplify_block(block: HirBlock) -> HirBlock {
    match block {
        HirBlock::Let {
            scope,
            mut bindings,
            body,
            ty,
            span,
        } => {
            for b in &mut bindings {
                simplify_func_def(b);
            }
            HirBlock::Let {
                scope,
                bindings,
                body: Box::new(simplify_block(*body)),
                ty,
                span,
            }
        }
        HirBlock::Expr(expr) => HirBlock::Expr(Box::new(simplify_expr(*expr))),
    }
}

pub fn simplify_expr(expr: HirExpr) -> HirExpr {
    let span = expr.span;
    let ty = expr.ty.clone();

    match expr.kind {
        HirExprKind::Unary { op, operand } => {
            let op_expr = simplify_expr(*operand);
            match (op, &op_expr.kind) {
                (UnaryOp::Pos, _) => op_expr,
                (UnaryOp::Neg, HirExprKind::FloatLit(v)) => HirExpr {
                    kind: HirExprKind::FloatLit(-v),
                    ty,
                    span,
                },
                (UnaryOp::Neg, HirExprKind::IntLit(i)) => HirExpr {
                    kind: HirExprKind::IntLit(-i),
                    ty,
                    span,
                },
                (
                    UnaryOp::Neg,
                    HirExprKind::Unary {
                        op: UnaryOp::Neg,
                        operand: inner,
                    },
                ) => (**inner).clone(),
                _ => HirExpr {
                    kind: HirExprKind::Unary {
                        op,
                        operand: Box::new(op_expr),
                    },
                    ty,
                    span,
                },
            }
        }

        HirExprKind::Binary { op, left, right } => {
            let l = simplify_expr(*left);
            let r = simplify_expr(*right);

            if let (Some(lv), Some(rv)) = (as_const_f64(&l), as_const_f64(&r)) {
                let folded = match op {
                    BinaryOp::Add => Some(lv + rv),
                    BinaryOp::Sub => Some(lv - rv),
                    BinaryOp::Mul => Some(lv * rv),
                    BinaryOp::Div if rv != 0.0 => Some(lv / rv),
                    BinaryOp::Pow => Some(lv.powf(rv)),
                    _ => None,
                };
                if let Some(val) = folded {
                    if let (HirExprKind::IntLit(li), HirExprKind::IntLit(ri)) = (&l.kind, &r.kind) {
                        match op {
                            BinaryOp::Add => {
                                return HirExpr {
                                    kind: HirExprKind::IntLit(li + ri),
                                    ty: l.ty,
                                    span,
                                };
                            }
                            BinaryOp::Sub => {
                                return HirExpr {
                                    kind: HirExprKind::IntLit(li - ri),
                                    ty: l.ty,
                                    span,
                                };
                            }
                            BinaryOp::Mul => {
                                return HirExpr {
                                    kind: HirExprKind::IntLit(li * ri),
                                    ty: l.ty,
                                    span,
                                };
                            }
                            BinaryOp::Pow if !ri.is_negative() => {
                                if let Some(exp) = ri.to_u32() {
                                    return HirExpr {
                                        kind: HirExprKind::IntLit(li.pow(exp)),
                                        ty: l.ty,
                                        span,
                                    };
                                }
                            }
                            _ => {}
                        }
                    }
                    return HirExpr {
                        kind: HirExprKind::FloatLit(val),
                        ty,
                        span,
                    };
                }
            }

            match op {
                BinaryOp::Add => {
                    if is_zero(&l) {
                        return r;
                    }
                    if is_zero(&r) {
                        return l;
                    }
                }
                BinaryOp::Sub => {
                    if is_zero(&r) {
                        return l;
                    }
                    if is_zero(&l) {
                        return simplify_expr(HirExpr {
                            kind: HirExprKind::Unary {
                                op: UnaryOp::Neg,
                                operand: Box::new(r),
                            },
                            ty,
                            span,
                        });
                    }
                }
                BinaryOp::Mul => {
                    if is_zero(&l) || is_zero(&r) {
                        return HirExpr {
                            kind: HirExprKind::FloatLit(0.0),
                            ty,
                            span,
                        };
                    }
                    if is_one(&l) {
                        return r;
                    }
                    if is_one(&r) {
                        return l;
                    }
                }
                BinaryOp::Div => {
                    if is_zero(&l) && !is_zero(&r) {
                        return HirExpr {
                            kind: HirExprKind::FloatLit(0.0),
                            ty,
                            span,
                        };
                    }
                    if is_one(&r) {
                        return l;
                    }
                }
                BinaryOp::Pow => {
                    if is_zero(&r) {
                        return HirExpr {
                            kind: HirExprKind::FloatLit(1.0),
                            ty,
                            span,
                        };
                    }
                    if is_one(&r) {
                        return l;
                    }
                    if is_zero(&l) {
                        return HirExpr {
                            kind: HirExprKind::FloatLit(0.0),
                            ty,
                            span,
                        };
                    }
                }
                _ => {}
            }

            HirExpr {
                kind: HirExprKind::Binary {
                    op,
                    left: Box::new(l),
                    right: Box::new(r),
                },
                ty,
                span,
            }
        }

        HirExprKind::Call { callee, args } => HirExpr {
            kind: HirExprKind::Call {
                callee: Box::new(simplify_expr(*callee)),
                args: args.into_iter().map(simplify_expr).collect(),
            },
            ty,
            span,
        },

        HirExprKind::If {
            specifiers,
            cond,
            then_branch,
            else_branch,
        } => HirExpr {
            kind: HirExprKind::If {
                specifiers,
                cond: Box::new(simplify_expr(*cond)),
                then_branch: Box::new(simplify_block(*then_branch)),
                else_branch: Box::new(simplify_block(*else_branch)),
            },
            ty,
            span,
        },

        HirExprKind::DerivExpr { expr: inner, wrt } => HirExpr {
            kind: HirExprKind::DerivExpr {
                expr: Box::new(simplify_expr(*inner)),
                wrt,
            },
            ty,
            span,
        },

        other => HirExpr {
            kind: other,
            ty,
            span,
        },
    }
}

fn as_const_f64(expr: &HirExpr) -> Option<f64> {
    match &expr.kind {
        HirExprKind::FloatLit(v) => Some(*v),
        HirExprKind::IntLit(i) => i.to_f64(),
        _ => None,
    }
}

fn is_zero(expr: &HirExpr) -> bool {
    match &expr.kind {
        HirExprKind::FloatLit(v) => *v == 0.0,
        HirExprKind::IntLit(i) => i.is_zero(),
        _ => false,
    }
}

fn is_one(expr: &HirExpr) -> bool {
    match &expr.kind {
        HirExprKind::FloatLit(v) => *v == 1.0,
        HirExprKind::IntLit(i) => *i == BigInt::one(),
        _ => false,
    }
}
