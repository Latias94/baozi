use super::*;
use crate::recipe::text::{math, types::Val};

#[derive(Clone, Copy)]
pub(super) enum Constant {
    Signed(i64),
    Unsigned(u64),
    Number(f64),
    Bool(bool),
}

impl Constant {
    pub(super) fn number(self) -> Option<f64> {
        match self {
            Self::Signed(value) => Some(value as f64),
            Self::Unsigned(value) => Some(value as f64),
            Self::Number(value) => Some(value),
            Self::Bool(_) => None,
        }
    }

    pub(super) fn integer(self) -> Option<i128> {
        match self {
            Self::Signed(value) => Some(i128::from(value)),
            Self::Unsigned(value) => Some(i128::from(value)),
            _ => None,
        }
    }

    pub(super) fn inexact_integer(self) -> bool {
        match self {
            Self::Signed(value) => math::exact_i64_to_f64(value).is_err(),
            Self::Unsigned(value) => math::exact_u64_to_f64(value).is_err(),
            _ => false,
        }
    }

    pub(super) fn value(self) -> Val {
        match self {
            Self::Signed(value) => Val::Int(value),
            Self::Unsigned(value) => Val::Uint(value),
            Self::Number(value) => Val::Number(value),
            Self::Bool(value) => Val::Bool(value),
        }
    }

    pub(super) fn from_value(value: Val) -> Option<Self> {
        match value {
            Val::Int(value) => Some(Self::Signed(value)),
            Val::Uint(value) => Some(Self::Unsigned(value)),
            Val::Number(value) => Some(Self::Number(value)),
            Val::Bool(value) => Some(Self::Bool(value)),
            _ => None,
        }
    }

    pub(super) fn for_type(self, ty: &Ty) -> Option<Self> {
        match (ty, self) {
            (Ty::Number(_), Self::Signed(value)) => {
                math::exact_i64_to_f64(value).ok().map(Self::Number)
            }
            (Ty::Number(_), Self::Unsigned(value)) => {
                math::exact_u64_to_f64(value).ok().map(Self::Number)
            }
            (Ty::Uint, Self::Signed(value)) => u64::try_from(value).ok().map(Self::Unsigned),
            _ => Some(self),
        }
    }
}

pub(super) fn bare_number(value: &Value, source: &str) -> bool {
    match &value.kind {
        Form::Number { token, .. } | Form::Scalar(token) if token.kind == Kind::Number => {
            units::split(token.text(source)).is_ok_and(|(_, unit)| unit.is_none())
        }
        Form::Unary(Kind::Minus | Kind::Plus, inner) => matches!(&inner.kind,
            Form::Number { token, .. } | Form::Scalar(token)
            if token.kind == Kind::Number
                && units::split(token.text(source)).is_ok_and(|(_, unit)| unit.is_none())),
        _ => false,
    }
}

pub(super) fn integer_type(ty: &Ty) -> bool {
    matches!(ty, Ty::Int | Ty::Uint | Ty::ZeroLiteral | Ty::PosIntLiteral)
}

impl Analyzer<'_, '_, '_, '_> {
    pub(super) fn number(&mut self, token: Token, negative: bool) -> Result<Fact, TextError> {
        let raw = self.text(token);
        let (digits, unit) = match units::split(raw) {
            Ok(parts) => parts,
            Err(error) => {
                self.error("bzi.invalid_number", token.span, error.message)?;
                return Ok(None);
            }
        };
        if unit.is_none() && !digits.contains(['.', 'e', 'E']) {
            if let Ok(value) = digits.parse::<u64>() {
                if negative {
                    if let Ok(value) = i64::try_from(-i128::from(value)) {
                        return Ok(Symbol::constant(Ty::Int, Some(Constant::Signed(value))));
                    }
                } else if let Ok(value) = i64::try_from(value) {
                    let ty = if value == 0 {
                        Ty::ZeroLiteral
                    } else {
                        Ty::PosIntLiteral
                    };
                    return Ok(Symbol::constant(ty, Some(Constant::Signed(value))));
                } else {
                    return Ok(Symbol::constant(Ty::Uint, Some(Constant::Unsigned(value))));
                }
            }
            self.error(
                "bzi.integer_overflow",
                token.span,
                "integer literal does not fit its integer type",
            )?;
            return Ok(None);
        }
        let value = match units::decimal(digits, negative, unit, self.ledger) {
            Ok(value) => Some(Constant::Number(value)),
            Err(error) if error.kind == crate::error::ModelErrorKind::InvalidRecipe => None,
            Err(error) => return Err(TextError::at(error, token.span)),
        };
        Ok(Symbol::constant(units::literal_type(digits, unit), value))
    }
}
