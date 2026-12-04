use num_bigint::BigInt;
use num_traits::{Signed, ToPrimitive, Zero};

use crate::lexer::Span;
use crate::parser::{BinaryOp, UnaryOp};
use crate::runtime::{RuntimeError, RuntimeErrorKind, Value};

use super::dual::{scalar_primal, Dual};

pub fn eval_unary_ad(
    op: UnaryOp,
    val: &Value,
    span: Option<Span>,
) -> Result<Value, RuntimeError> {
    match op {
        UnaryOp::Pos => match val {
            Value::Int(_) | Value::Real(_) | Value::Dual(_) => Ok(val.clone()),
            other => Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch {
                    expected: "Real",
                    found: other.type_name().to_string(),
                },
                span,
            )),
        },
        UnaryOp::Neg => neg_val(val, span),
        UnaryOp::Not => {
            let b = val.as_bool().ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::TypeMismatch {
                        expected: "Bool",
                        found: val.type_name().to_string(),
                    },
                    span,
                )
            })?;
            Ok(Value::Bool(!b))
        }
    }
}

pub fn eval_binary_ad(
    op: BinaryOp,
    lv: &Value,
    rv: &Value,
    span: Option<Span>,
) -> Result<Value, RuntimeError> {
    match op {
        BinaryOp::Add => add_val(lv, rv, span),
        BinaryOp::Sub => sub_val(lv, rv, span),
        BinaryOp::Mul => mul_val(lv, rv, span),
        BinaryOp::Div => div_val(lv, rv, span),
        BinaryOp::Pow => pow_val(lv, rv, span),
        BinaryOp::Lt => match (lv, rv) {
            (Value::Int(a), Value::Int(b)) => Ok(Value::Bool(a < b)),
            _ => Ok(Value::Bool(
                expect_scalar(lv, span)? < expect_scalar(rv, span)?,
            )),
        },
        BinaryOp::LtEq => match (lv, rv) {
            (Value::Int(a), Value::Int(b)) => Ok(Value::Bool(a <= b)),
            _ => Ok(Value::Bool(
                expect_scalar(lv, span)? <= expect_scalar(rv, span)?,
            )),
        },
        BinaryOp::Gt => match (lv, rv) {
            (Value::Int(a), Value::Int(b)) => Ok(Value::Bool(a > b)),
            _ => Ok(Value::Bool(
                expect_scalar(lv, span)? > expect_scalar(rv, span)?,
            )),
        },
        BinaryOp::GtEq => match (lv, rv) {
            (Value::Int(a), Value::Int(b)) => Ok(Value::Bool(a >= b)),
            _ => Ok(Value::Bool(
                expect_scalar(lv, span)? >= expect_scalar(rv, span)?,
            )),
        },
        BinaryOp::Eq => match (lv, rv) {
            (Value::Bool(a), Value::Bool(b)) => Ok(Value::Bool(a == b)),
            (Value::Int(a), Value::Int(b)) => Ok(Value::Bool(a == b)),
            _ => Ok(Value::Bool(
                expect_scalar(lv, span)? == expect_scalar(rv, span)?,
            )),
        },
        BinaryOp::Neq => match (lv, rv) {
            (Value::Bool(a), Value::Bool(b)) => Ok(Value::Bool(a != b)),
            (Value::Int(a), Value::Int(b)) => Ok(Value::Bool(a != b)),
            _ => Ok(Value::Bool(
                expect_scalar(lv, span)? != expect_scalar(rv, span)?,
            )),
        },
        BinaryOp::And | BinaryOp::Or => unreachable!(),
    }
}

pub fn eval_builtin_ad(
    name: &str,
    args: &[Value],
    span: Option<Span>,
) -> Result<Value, RuntimeError> {
    if args.len() != 1 {
        return Err(RuntimeError::new(
            RuntimeErrorKind::ArityMismatch {
                callee: name.to_string(),
                expected: 1,
                found: args.len(),
            },
            span,
        ));
    }
    apply_unary_builtin(name, &args[0], span)
}

fn apply_unary_builtin(
    name: &str,
    arg: &Value,
    span: Option<Span>,
) -> Result<Value, RuntimeError> {
    match arg {
        Value::Int(i) => {
            let x = i.to_f64().unwrap_or(f64::INFINITY);
            apply_unary_builtin(name, &Value::Real(x), span)
        }
        Value::Real(x) => {
            let y = match name {
                "sin" => x.sin(),
                "cos" => x.cos(),
                "tan" => x.tan(),
                "asin" => x.asin(),
                "acos" => x.acos(),
                "atan" => x.atan(),
                "exp" => x.exp(),
                "ln" => x.ln(),
                "abs" => x.abs(),
                "sqrt" => x.sqrt(),
                _ => {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::UnboundSymbol(name.to_string()),
                        span,
                    ));
                }
            };
            Ok(Value::Real(y))
        }
        Value::Dual(d) => {
            let p = apply_unary_builtin(name, &d.primal, span)?;
            let deriv = match name {
                "sin" => apply_unary_builtin("cos", &d.primal, span)?,
                "cos" => {
                    let s = apply_unary_builtin("sin", &d.primal, span)?;
                    neg_val(&s, span)?
                }
                "tan" => {
                    let c = apply_unary_builtin("cos", &d.primal, span)?;
                    let c2 = mul_val(&c, &c, span)?;
                    div_val(&Value::Real(1.0), &c2, span)?
                }
                "asin" => {
                    let x2 = mul_val(&d.primal, &d.primal, span)?;
                    let one_minus_x2 = sub_val(&Value::Real(1.0), &x2, span)?;
                    let denom = apply_unary_builtin("sqrt", &one_minus_x2, span)?;
                    div_val(&Value::Real(1.0), &denom, span)?
                }
                "acos" => {
                    let x2 = mul_val(&d.primal, &d.primal, span)?;
                    let one_minus_x2 = sub_val(&Value::Real(1.0), &x2, span)?;
                    let denom = apply_unary_builtin("sqrt", &one_minus_x2, span)?;
                    div_val(&Value::Real(-1.0), &denom, span)?
                }
                "atan" => {
                    let x2 = mul_val(&d.primal, &d.primal, span)?;
                    let denom = add_val(&Value::Real(1.0), &x2, span)?;
                    div_val(&Value::Real(1.0), &denom, span)?
                }
                "exp" => p.clone(),
                "ln" => div_val(&Value::Real(1.0), &d.primal, span)?,
                "abs" => {
                    let s = expect_scalar(&d.primal, span)?;
                    Value::Real(if s < 0.0 { -1.0 } else { 1.0 })
                }
                "sqrt" => {
                    let two_sqrt = mul_val(&Value::Real(2.0), &p, span)?;
                    div_val(&Value::Real(1.0), &two_sqrt, span)?
                }
                _ => {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::UnboundSymbol(name.to_string()),
                        span,
                    ));
                }
            };
            let tangent = mul_val(&deriv, &d.tangent, span)?;
            Ok(Dual::new(p, tangent, d.tag))
        }
        other => Err(RuntimeError::new(
            RuntimeErrorKind::TypeMismatch {
                expected: "Real",
                found: other.type_name().to_string(),
            },
            span,
        )),
    }
}

fn neg_val(v: &Value, span: Option<Span>) -> Result<Value, RuntimeError> {
    match v {
        Value::Int(i) => Ok(Value::Int(-i)),
        Value::Real(x) => Ok(Value::Real(-x)),
        Value::Dual(d) => Ok(Dual::new(
            neg_val(&d.primal, span)?,
            neg_val(&d.tangent, span)?,
            d.tag,
        )),
        other => Err(RuntimeError::new(
            RuntimeErrorKind::TypeMismatch {
                expected: "Real",
                found: other.type_name().to_string(),
            },
            span,
        )),
    }
}

pub fn add_val(a: &Value, b: &Value, span: Option<Span>) -> Result<Value, RuntimeError> {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => Ok(Value::Int(x + y)),
        (Value::Int(x), Value::Real(y)) => {
            Ok(Value::Real(x.to_f64().unwrap_or(f64::INFINITY) + y))
        }
        (Value::Real(x), Value::Int(y)) => {
            Ok(Value::Real(x + y.to_f64().unwrap_or(f64::INFINITY)))
        }
        (Value::Real(x), Value::Real(y)) => Ok(Value::Real(x + y)),
        (Value::Dual(da), Value::Dual(db)) if da.tag == db.tag => Ok(Dual::new(
            add_val(&da.primal, &db.primal, span)?,
            add_val(&da.tangent, &db.tangent, span)?,
            da.tag,
        )),
        (Value::Dual(da), Value::Dual(db)) if da.tag > db.tag => Ok(Dual::new(
            add_val(&da.primal, b, span)?,
            (*da.tangent).clone(),
            da.tag,
        )),
        (Value::Dual(da), _) => Ok(Dual::new(
            add_val(&da.primal, b, span)?,
            (*da.tangent).clone(),
            da.tag,
        )),
        (_, Value::Dual(db)) => Ok(Dual::new(
            add_val(a, &db.primal, span)?,
            (*db.tangent).clone(),
            db.tag,
        )),
        _ => Err(type_err(a, b, span)),
    }
}

pub fn sub_val(a: &Value, b: &Value, span: Option<Span>) -> Result<Value, RuntimeError> {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => Ok(Value::Int(x - y)),
        (Value::Int(x), Value::Real(y)) => {
            Ok(Value::Real(x.to_f64().unwrap_or(f64::INFINITY) - y))
        }
        (Value::Real(x), Value::Int(y)) => {
            Ok(Value::Real(x - y.to_f64().unwrap_or(f64::INFINITY)))
        }
        (Value::Real(x), Value::Real(y)) => Ok(Value::Real(x - y)),
        (Value::Dual(da), Value::Dual(db)) if da.tag == db.tag => Ok(Dual::new(
            sub_val(&da.primal, &db.primal, span)?,
            sub_val(&da.tangent, &db.tangent, span)?,
            da.tag,
        )),
        (Value::Dual(da), Value::Dual(db)) if da.tag > db.tag => Ok(Dual::new(
            sub_val(&da.primal, b, span)?,
            (*da.tangent).clone(),
            da.tag,
        )),
        (Value::Dual(da), _) => Ok(Dual::new(
            sub_val(&da.primal, b, span)?,
            (*da.tangent).clone(),
            da.tag,
        )),
        (_, Value::Dual(db)) => Ok(Dual::new(
            sub_val(a, &db.primal, span)?,
            neg_val(&db.tangent, span)?,
            db.tag,
        )),
        _ => Err(type_err(a, b, span)),
    }
}

pub fn mul_val(a: &Value, b: &Value, span: Option<Span>) -> Result<Value, RuntimeError> {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => Ok(Value::Int(x * y)),
        (Value::Int(x), Value::Real(y)) => {
            Ok(Value::Real(x.to_f64().unwrap_or(f64::INFINITY) * y))
        }
        (Value::Real(x), Value::Int(y)) => {
            Ok(Value::Real(x * y.to_f64().unwrap_or(f64::INFINITY)))
        }
        (Value::Real(x), Value::Real(y)) => Ok(Value::Real(x * y)),
        (Value::Dual(da), Value::Dual(db)) if da.tag == db.tag => {
            let p = mul_val(&da.primal, &db.primal, span)?;
            let t1 = mul_val(&da.tangent, &db.primal, span)?;
            let t2 = mul_val(&da.primal, &db.tangent, span)?;
            let t = add_val(&t1, &t2, span)?;
            Ok(Dual::new(p, t, da.tag))
        }
        (Value::Dual(da), Value::Dual(db)) if da.tag > db.tag => Ok(Dual::new(
            mul_val(&da.primal, b, span)?,
            mul_val(&da.tangent, b, span)?,
            da.tag,
        )),
        (Value::Dual(da), _) => Ok(Dual::new(
            mul_val(&da.primal, b, span)?,
            mul_val(&da.tangent, b, span)?,
            da.tag,
        )),
        (_, Value::Dual(db)) => Ok(Dual::new(
            mul_val(a, &db.primal, span)?,
            mul_val(a, &db.tangent, span)?,
            db.tag,
        )),
        _ => Err(type_err(a, b, span)),
    }
}

pub fn div_val(a: &Value, b: &Value, span: Option<Span>) -> Result<Value, RuntimeError> {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => {
            if y.is_zero() {
                return Err(RuntimeError::new(RuntimeErrorKind::DivisionByZero, span));
            }
            Ok(Value::Real(
                x.to_f64().unwrap_or(f64::INFINITY) / y.to_f64().unwrap_or(f64::INFINITY),
            ))
        }
        (Value::Int(x), Value::Real(y)) => {
            if *y == 0.0 {
                return Err(RuntimeError::new(RuntimeErrorKind::DivisionByZero, span));
            }
            Ok(Value::Real(x.to_f64().unwrap_or(f64::INFINITY) / y))
        }
        (Value::Real(x), Value::Int(y)) => {
            if y.is_zero() {
                return Err(RuntimeError::new(RuntimeErrorKind::DivisionByZero, span));
            }
            Ok(Value::Real(x / y.to_f64().unwrap_or(f64::INFINITY)))
        }
        (Value::Real(x), Value::Real(y)) => {
            if *y == 0.0 {
                return Err(RuntimeError::new(RuntimeErrorKind::DivisionByZero, span));
            }
            Ok(Value::Real(x / y))
        }
        (Value::Dual(da), Value::Dual(db)) if da.tag == db.tag => {
            let p = div_val(&da.primal, &db.primal, span)?;
            let num1 = mul_val(&da.tangent, &db.primal, span)?;
            let num2 = mul_val(&da.primal, &db.tangent, span)?;
            let num = sub_val(&num1, &num2, span)?;
            let den = mul_val(&db.primal, &db.primal, span)?;
            let t = div_val(&num, &den, span)?;
            Ok(Dual::new(p, t, da.tag))
        }
        (Value::Dual(da), Value::Dual(db)) if da.tag > db.tag => Ok(Dual::new(
            div_val(&da.primal, b, span)?,
            div_val(&da.tangent, b, span)?,
            da.tag,
        )),
        (Value::Dual(da), _) => Ok(Dual::new(
            div_val(&da.primal, b, span)?,
            div_val(&da.tangent, b, span)?,
            da.tag,
        )),
        (_, Value::Dual(db)) => {
            let p = div_val(a, &db.primal, span)?;
            let neg_a_db = neg_val(&mul_val(a, &db.tangent, span)?, span)?;
            let den = mul_val(&db.primal, &db.primal, span)?;
            let t = div_val(&neg_a_db, &den, span)?;
            Ok(Dual::new(p, t, db.tag))
        }
        _ => Err(type_err(a, b, span)),
    }
}

pub fn pow_val(a: &Value, b: &Value, span: Option<Span>) -> Result<Value, RuntimeError> {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => {
            if !y.is_negative() {
                if let Some(exp) = y.to_u32() {
                    return Ok(Value::Int(x.pow(exp)));
                }
            }
            let xf = x.to_f64().unwrap_or(f64::INFINITY);
            let yf = y.to_f64().unwrap_or(f64::INFINITY);
            Ok(Value::Real(xf.powf(yf)))
        }
        (Value::Int(x), Value::Real(y)) => {
            Ok(Value::Real(x.to_f64().unwrap_or(f64::INFINITY).powf(*y)))
        }
        (Value::Real(x), Value::Int(y)) => {
            Ok(Value::Real(x.powf(y.to_f64().unwrap_or(f64::INFINITY))))
        }
        (Value::Real(x), Value::Real(y)) => Ok(Value::Real(x.powf(*y))),
        (Value::Dual(da), Value::Dual(db)) if da.tag == db.tag => {
            let p = pow_val(&da.primal, &db.primal, span)?;
            let b_minus_1 = sub_val(&db.primal, &Value::Real(1.0), span)?;
            let a_pow_bm1 = pow_val(&da.primal, &b_minus_1, span)?;
            let term1 = mul_val(&db.primal, &mul_val(&a_pow_bm1, &da.tangent, span)?, span)?;
            let ln_a = apply_unary_builtin("ln", &da.primal, span)?;
            let term2 = mul_val(&p, &mul_val(&ln_a, &db.tangent, span)?, span)?;
            let t = add_val(&term1, &term2, span)?;
            Ok(Dual::new(p, t, da.tag))
        }
        (Value::Dual(da), Value::Dual(db)) if da.tag > db.tag => {
            let p = pow_val(&da.primal, b, span)?;
            let b_minus_1 = sub_val(b, &Value::Real(1.0), span)?;
            let a_pow_bm1 = pow_val(&da.primal, &b_minus_1, span)?;
            let t = mul_val(b, &mul_val(&a_pow_bm1, &da.tangent, span)?, span)?;
            Ok(Dual::new(p, t, da.tag))
        }
        (Value::Dual(da), _) => {
            let p = pow_val(&da.primal, b, span)?;
            let b_minus_1 = sub_val(b, &Value::Real(1.0), span)?;
            let a_pow_bm1 = pow_val(&da.primal, &b_minus_1, span)?;
            let t = mul_val(b, &mul_val(&a_pow_bm1, &da.tangent, span)?, span)?;
            Ok(Dual::new(p, t, da.tag))
        }
        (_, Value::Dual(db)) => {
            let p = pow_val(a, &db.primal, span)?;
            let ln_a = apply_unary_builtin("ln", a, span)?;
            let t = mul_val(&p, &mul_val(&ln_a, &db.tangent, span)?, span)?;
            Ok(Dual::new(p, t, db.tag))
        }
        _ => Err(type_err(a, b, span)),
    }
}

pub fn bigint_zero() -> BigInt {
    BigInt::zero()
}

fn expect_scalar(val: &Value, span: Option<Span>) -> Result<f64, RuntimeError> {
    scalar_primal(val).ok_or_else(|| {
        RuntimeError::new(
            RuntimeErrorKind::TypeMismatch {
                expected: "Real",
                found: val.type_name().to_string(),
            },
            span,
        )
    })
}

fn type_err(a: &Value, b: &Value, span: Option<Span>) -> RuntimeError {
    RuntimeError::new(
        RuntimeErrorKind::TypeMismatch {
            expected: "Real",
            found: format!("{} and {}", a.type_name(), b.type_name()),
        },
        span,
    )
}
