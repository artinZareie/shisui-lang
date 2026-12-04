use crate::lexer::Span;

use super::error::{RuntimeError, RuntimeErrorKind};
use super::value::Value;

pub fn call_builtin(name: &str, args: &[Value], span: Option<Span>) -> Result<Value, RuntimeError> {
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

    let x = args[0].as_real().ok_or_else(|| {
        RuntimeError::new(
            RuntimeErrorKind::TypeMismatch {
                expected: "Real",
                found: args[0].type_name().to_string(),
            },
            span,
        )
    })?;

    let result = match name {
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

    Ok(Value::Real(result))
}
