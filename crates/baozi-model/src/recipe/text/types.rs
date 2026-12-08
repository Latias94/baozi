//! Natural expression types and value conversions for `bzi 1`.

use std::fmt;

use crate::recipe::metadata::ValueDimension;

use super::math::{self, MathError};

mod arithmetic;
mod builtins;

pub(super) use arithmetic::{eval_binary, eval_unary, type_binary, type_unary};
pub(super) use builtins::{
    builtin_arguments, eval_builtin, is_builtin, is_profile_operation, type_builtin,
};

pub(super) fn is_reserved_callable(name: &str) -> bool {
    is_builtin(name)
        || super::sugar::boolean_shortcut(name).is_some()
        || super::sugar::transform_shortcut(name).is_some()
        || super::sugar::socket_pipe(name).is_some()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Dim {
    pub(super) len: i8,
    pub(super) ang: i8,
}

impl Dim {
    pub(super) const FLOAT: Self = Self { len: 0, ang: 0 };
    pub(super) const LENGTH: Self = Self { len: 1, ang: 0 };
    pub(super) const ANGLE: Self = Self { len: 0, ang: 1 };
}

impl From<ValueDimension> for Dim {
    fn from(dimension: ValueDimension) -> Self {
        match dimension {
            ValueDimension::LengthMeters => Self::LENGTH,
            ValueDimension::AngleDegrees => Self::ANGLE,
            ValueDimension::AreaSquareMeters => Self { len: 2, ang: 0 },
            _ => Self::FLOAT,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Ty {
    ZeroLiteral,
    // The common type of bare zero and positive literals also uses this marker.
    PosIntLiteral,
    Int,
    Uint,
    Bool,
    String,
    EmptyArray,
    Array(Box<Ty>, Option<usize>),
    Number(Dim),
    Profile,
    Path,
    Shape,
    Material,
}

impl Ty {
    pub(super) fn unify(&self, other: &Self) -> Result<Self, TypeError> {
        match (self, other) {
            (Self::Array(a, a_len), Self::Array(b, b_len)) => {
                let len = if a_len == b_len { *a_len } else { None };
                Ok(Self::Array(Box::new(a.unify(b)?), len))
            }
            _ if self.accepts(other) => Ok(self.clone()),
            _ if other.accepts(self) => Ok(other.clone()),
            _ => Err(TypeError::mismatch(self, other)),
        }
    }

    pub(super) fn accepts(&self, actual: &Self) -> bool {
        if self == actual {
            return true;
        }
        match (self, actual) {
            (Self::PosIntLiteral, Self::ZeroLiteral) => true,
            (Self::Int | Self::Uint, Self::ZeroLiteral | Self::PosIntLiteral) => true,
            (
                Self::Number(Dim::FLOAT),
                Self::Int | Self::Uint | Self::ZeroLiteral | Self::PosIntLiteral,
            ) => true,
            (Self::Number(Dim::LENGTH | Dim::ANGLE), Self::ZeroLiteral) => true,
            (Self::Array(_, None | Some(0)), Self::EmptyArray) => true,
            (Self::Array(expected, expected_len), Self::Array(actual, actual_len)) => {
                (expected_len.is_none() || expected_len == actual_len) && expected.accepts(actual)
            }
            _ => false,
        }
    }

    pub(super) fn collapse(&self) -> Self {
        match self {
            Self::ZeroLiteral | Self::PosIntLiteral => Self::Int,
            Self::Array(element, len) => Self::Array(Box::new(element.collapse()), *len),
            _ => self.clone(),
        }
    }

    pub(super) fn contains_shape(&self) -> bool {
        match self {
            Self::Shape => true,
            Self::Array(element, _) => element.contains_shape(),
            _ => false,
        }
    }

    fn is_integer(&self) -> bool {
        matches!(
            self,
            Self::Int | Self::Uint | Self::ZeroLiteral | Self::PosIntLiteral
        )
    }

    fn numeric_dim(&self) -> Result<Dim, TypeError> {
        self.dim().ok_or_else(|| {
            TypeError::new(
                "bzi.type_mismatch",
                format!("expected a number, found {self}"),
            )
        })
    }

    fn dim(&self) -> Option<Dim> {
        match self {
            Self::Number(dim) => Some(*dim),
            _ if self.is_integer() => Some(Dim::FLOAT),
            _ => None,
        }
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::ZeroLiteral => "integer zero literal",
            Self::PosIntLiteral => "positive integer literal",
            Self::Int => "int",
            Self::Uint => "uint",
            Self::Bool => "bool",
            Self::String => "string",
            Self::EmptyArray => "[]",
            Self::Array(element, Some(len)) => return write!(f, "[{element}; {len}]"),
            Self::Array(element, None) => return write!(f, "[{element}]"),
            Self::Number(Dim::FLOAT) => "float",
            Self::Number(Dim::LENGTH) => "length",
            Self::Number(Dim::ANGLE) => "angle",
            Self::Number(Dim { len, ang }) => return write!(f, "m^{len} deg^{ang}"),
            Self::Profile => "profile",
            Self::Path => "path",
            Self::Shape => "shape",
            Self::Material => "material",
        };
        f.write_str(name)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Val {
    Int(i64),
    Uint(u64),
    Number(f64),
    Bool(bool),
    String(String),
    Array(Vec<Val>),
    Profile(serde_json::Value),
    Path(serde_json::Value),
    Shape(String),
    Material(String),
}

impl Val {
    fn number(&self) -> Result<f64, TypeError> {
        Ok(match self {
            Self::Int(value) => math::exact_i64_to_f64(*value)?,
            Self::Uint(value) => math::exact_u64_to_f64(*value)?,
            Self::Number(value) => math::finite(*value)?,
            _ => return Err(TypeError::invalid_value()),
        })
    }

    fn coerce(&mut self, actual: &Ty, target: &Ty) -> Result<(), TypeError> {
        if actual == target {
            return Ok(());
        }
        match (actual, target, self) {
            (Ty::Array(actual, _), Ty::Array(target, _), Self::Array(values)) => {
                for value in values {
                    value.coerce(actual, target)?;
                }
            }
            (Ty::EmptyArray, Ty::Array(..), Self::Array(values)) if values.is_empty() => {}
            (Ty::ZeroLiteral | Ty::PosIntLiteral, Ty::Int | Ty::PosIntLiteral, Self::Int(_)) => {}
            (Ty::ZeroLiteral | Ty::PosIntLiteral, Ty::Uint, value) => {
                let Self::Int(integer) = value else {
                    return Err(TypeError::invalid_value());
                };
                let unsigned = u64::try_from(*integer).map_err(|_| MathError::IntegerOverflow)?;
                *value = Self::Uint(unsigned);
            }
            (_, Ty::Number(_), value) => *value = Self::Number(value.number()?),
            _ => return Err(TypeError::invalid_value()),
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Typed {
    pub(super) ty: Ty,
    pub(super) value: Val,
}

impl Typed {
    pub(super) fn coerce(mut self, target: &Ty) -> Result<Self, TypeError> {
        if self.ty == *target {
            return Ok(self);
        }
        if !target.accepts(&self.ty) {
            return Err(TypeError::mismatch(target, &self.ty));
        }
        self.value.coerce(&self.ty, target)?;
        self.ty = target.clone();
        Ok(self)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct TypeError {
    pub(super) code: &'static str,
    pub(super) message: String,
}

impl TypeError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    fn mismatch(expected: &Ty, actual: &Ty) -> Self {
        let code = match (expected.dim(), actual.dim()) {
            (Some(a), Some(b)) if a != b => "bzi.dimension_mismatch",
            _ => "bzi.type_mismatch",
        };
        Self::new(code, format!("expected {expected}, found {actual}"))
    }

    fn invalid_value() -> Self {
        Self::new("bzi.type_mismatch", "value does not match its static type")
    }
}

impl From<MathError> for TypeError {
    fn from(error: MathError) -> Self {
        let (code, message) = match error {
            MathError::NonFinite => ("bzi.math_domain_error", "number must be finite"),
            MathError::DivisionByZero => ("bzi.math_domain_error", "division by zero"),
            MathError::DomainError(message) => ("bzi.math_domain_error", message),
            MathError::InvalidClampBounds => {
                ("bzi.invalid_clamp_bounds", "clamp minimum exceeds maximum")
            }
            MathError::IntegerOverflow => ("bzi.integer_overflow", "integer arithmetic overflow"),
            MathError::InexactIntToFloat => (
                "bzi.inexact_int_to_float",
                "integer cannot be promoted to float without precision loss",
            ),
        };
        Self::new(code, message)
    }
}

#[cfg(test)]
mod tests;
