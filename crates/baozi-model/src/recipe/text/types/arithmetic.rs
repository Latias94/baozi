use std::cmp::Ordering;

use super::{Dim, Ty, TypeError, Typed, Val, math};

pub(in crate::recipe::text) fn type_binary(
    op: &str,
    left: &Ty,
    right: &Ty,
) -> Result<Ty, TypeError> {
    match op {
        "&&" | "||" => {
            require(&Ty::Bool, left)?;
            require(&Ty::Bool, right)?;
            Ok(Ty::Bool)
        }
        "==" | "!=" | "<" | "<=" | ">" | ">=" => {
            match (op, left, right) {
                ("==" | "!=", Ty::Bool, Ty::Bool) | ("==" | "!=", Ty::String, Ty::String) => {}
                (_, left, right) if left.is_integer() && right.is_integer() => {}
                _ => {
                    common_number(left, right)?;
                }
            }
            Ok(Ty::Bool)
        }
        "+" | "-" => Ok(common_number(left, right)?.collapse()),
        "%" => {
            let dimensionless = Ty::Number(Dim::FLOAT);
            require(&dimensionless, left)?;
            require(&dimensionless, right)?;
            Ok(common_number(left, right)?.collapse())
        }
        "*" | "/" if left.is_integer() && right.is_integer() => {
            let integer = common_number(left, right)?.collapse();
            Ok(if op == "*" {
                integer
            } else {
                Ty::Number(Dim::FLOAT)
            })
        }
        "*" | "/" => {
            let a = left.numeric_dim()?;
            let b = right.numeric_dim()?;
            Ok(Ty::Number(a.combine(b, op == "*")?))
        }
        _ => Err(unknown_operator(op)),
    }
}

pub(in crate::recipe::text) fn type_unary(op: &str, arg: &Ty) -> Result<Ty, TypeError> {
    match op {
        "!" => {
            require(&Ty::Bool, arg)?;
            Ok(Ty::Bool)
        }
        "+" | "-" => {
            arg.numeric_dim()?;
            Ok(arg.collapse())
        }
        _ => Err(unknown_operator(op)),
    }
}

pub(in crate::recipe::text) fn eval_binary(
    op: &str,
    left: Typed,
    right: Typed,
) -> Result<Typed, TypeError> {
    let ty = type_binary(op, &left.ty, &right.ty)?;
    if op == "%" && matches!(right.value, Val::Int(0) | Val::Uint(0) | Val::Number(0.0)) {
        return Err(math::MathError::DivisionByZero.into());
    }
    let value = match op {
        // The AST evaluator handles short-circuiting before evaluating operands.
        "&&" | "||" => {
            let (Val::Bool(a), Val::Bool(b)) = (left.value, right.value) else {
                return Err(TypeError::invalid_value());
            };
            Val::Bool(if op == "&&" { a && b } else { a || b })
        }
        "==" | "!=" | "<" | "<=" | ">" | ">=" => {
            let ordering = compare(&left.value, &right.value)?;
            Val::Bool(match op {
                "==" => ordering == Ordering::Equal,
                "!=" => ordering != Ordering::Equal,
                "<" => ordering == Ordering::Less,
                "<=" => ordering != Ordering::Greater,
                ">" => ordering == Ordering::Greater,
                ">=" => ordering != Ordering::Less,
                _ => return Err(unknown_operator(op)),
            })
        }
        _ if matches!(ty, Ty::Number(_)) => {
            let a = left.value.number()?;
            let b = right.value.number()?;
            Val::Number(match op {
                "+" => math::finite(a + b)?,
                "-" => math::finite(a - b)?,
                "*" => math::finite(a * b)?,
                "/" => math::div_f64(a, b)?,
                "%" => math::finite(a % b)?,
                _ => return Err(unknown_operator(op)),
            })
        }
        _ => {
            let left = left.coerce(&ty)?.value;
            let right = right.coerce(&ty)?.value;
            match (left, right) {
                (Val::Int(a), Val::Int(b)) => Val::Int(match op {
                    "+" => math::checked_add_i64(a, b)?,
                    "-" => math::checked_sub_i64(a, b)?,
                    "*" => math::checked_mul_i64(a, b)?,
                    "%" => a.wrapping_rem(b),
                    _ => return Err(unknown_operator(op)),
                }),
                (Val::Uint(a), Val::Uint(b)) => Val::Uint(match op {
                    "+" => math::checked_add_u64(a, b)?,
                    "-" => math::checked_sub_u64(a, b)?,
                    "*" => math::checked_mul_u64(a, b)?,
                    "%" => a % b,
                    _ => return Err(unknown_operator(op)),
                }),
                _ => return Err(TypeError::invalid_value()),
            }
        }
    };
    Ok(Typed { ty, value })
}

pub(in crate::recipe::text) fn eval_unary(op: &str, arg: Typed) -> Result<Typed, TypeError> {
    let ty = type_unary(op, &arg.ty)?;
    let value = match (op, arg.value) {
        ("!", Val::Bool(value)) => Val::Bool(!value),
        ("+", value @ (Val::Int(_) | Val::Uint(_))) => value,
        ("+", Val::Number(value)) => Val::Number(math::finite(value)?),
        ("-", Val::Int(value)) => Val::Int(math::checked_neg_i64(value)?),
        ("-", Val::Uint(value)) => Val::Uint(math::checked_neg_u64(value)?),
        ("-", Val::Number(value)) => Val::Number(math::finite(-value)?),
        _ => return Err(TypeError::invalid_value()),
    };
    Ok(Typed { ty, value })
}

pub(super) fn require(expected: &Ty, actual: &Ty) -> Result<(), TypeError> {
    if expected.accepts(actual) {
        Ok(())
    } else {
        Err(TypeError::mismatch(expected, actual))
    }
}

pub(super) fn common_number(left: &Ty, right: &Ty) -> Result<Ty, TypeError> {
    left.numeric_dim()?;
    right.numeric_dim()?;
    left.unify(right)
}

fn compare(left: &Val, right: &Val) -> Result<Ordering, TypeError> {
    Ok(match (left, right) {
        (Val::Bool(a), Val::Bool(b)) => a.cmp(b),
        (Val::String(a), Val::String(b)) => a.cmp(b),
        (Val::Int(a), Val::Int(b)) => a.cmp(b),
        (Val::Uint(a), Val::Uint(b)) => a.cmp(b),
        (Val::Int(a), Val::Uint(b)) => i128::from(*a).cmp(&i128::from(*b)),
        (Val::Uint(a), Val::Int(b)) => i128::from(*a).cmp(&i128::from(*b)),
        _ => left
            .number()?
            .partial_cmp(&right.number()?)
            .ok_or_else(TypeError::invalid_value)?,
    })
}

fn unknown_operator(op: &str) -> TypeError {
    TypeError::new("bzi.unknown_operator", format!("unknown operator `{op}`"))
}
