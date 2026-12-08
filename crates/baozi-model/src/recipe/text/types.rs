//! Natural expression types and value conversions for `bzi 1`.

use std::{collections::BTreeMap, fmt, mem::size_of};

use crate::budget::ModelLedger;
use crate::error::ModelError;
use crate::recipe::metadata::ValueDimension;

use super::math::{self, MathError};
use super::{
    TextError,
    lexer::{Kind, plain_ident},
    parser::{Form, Key, Value},
};

mod arithmetic;
mod builtins;
mod dimensions;
mod rotations;

pub(super) use arithmetic::{eval_binary, eval_unary, type_binary, type_unary};
pub(super) use builtins::{
    builtin_arguments, eval_builtin, is_builtin, is_profile_operation, profile_record_arguments,
    type_builtin,
};
pub(super) use dimensions::Dim;

pub(super) fn is_reserved_callable(name: &str) -> bool {
    name == "when"
        || is_builtin(name)
        || super::sugar::boolean_shortcut(name).is_some()
        || super::sugar::transform_shortcut(name).is_some()
        || super::sugar::socket_pipe(name).is_some()
        || super::sugar::frame_kind(name).is_some()
}

pub(super) fn record_access_name<'a>(source: &'a str, base: &Value) -> &'a str {
    match base.kind {
        Form::Scalar(token) | Form::Call(token, _) | Form::Tagged(token, _) => token.text(source),
        Form::Access(_, fields) => fields.text(source).rsplit('.').next().unwrap(),
        _ => "<inline record>",
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Ty {
    ZeroLiteral,
    ZeroFloatLiteral,
    // The common type of bare zero and positive literals also uses this marker.
    PosIntLiteral,
    Int,
    Uint,
    Bool,
    String,
    EmptyArray,
    Array(Box<Ty>, Option<usize>),
    Record(BTreeMap<String, Ty>),
    Number(Dim),
    Profile,
    Path,
    Frame,
    Shape,
    Material,
}

impl Ty {
    pub(super) fn unify(&self, other: &Self) -> Result<Self, TypeError> {
        match (self, other) {
            (Self::ZeroFloatLiteral, Self::ZeroLiteral)
            | (Self::ZeroLiteral, Self::ZeroFloatLiteral) => Ok(Self::ZeroFloatLiteral),
            (Self::ZeroFloatLiteral, integer) | (integer, Self::ZeroFloatLiteral)
                if integer.is_integer() =>
            {
                Ok(Self::Number(Dim::FLOAT))
            }
            (Self::Array(a, a_len), Self::Array(b, b_len)) => {
                let len = if a_len == b_len { *a_len } else { None };
                Ok(Self::Array(Box::new(a.unify(b)?), len))
            }
            (Self::Record(a), Self::Record(b)) if a.keys().eq(b.keys()) => a
                .iter()
                .zip(b.values())
                .map(|((name, a), b)| Ok((name.clone(), a.unify(b)?)))
                .collect::<Result<_, _>>()
                .map(Self::Record),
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
            (Self::ZeroFloatLiteral, Self::ZeroLiteral) => true,
            (Self::PosIntLiteral, Self::ZeroLiteral) => true,
            (Self::Int | Self::Uint, Self::ZeroLiteral | Self::PosIntLiteral) => true,
            (
                Self::Number(Dim::FLOAT),
                Self::Int | Self::Uint | Self::ZeroLiteral | Self::PosIntLiteral,
            ) => true,
            (Self::Number(_), Self::ZeroLiteral | Self::ZeroFloatLiteral) => true,
            (Self::Array(_, None | Some(0)), Self::EmptyArray) => true,
            (Self::Array(expected, expected_len), Self::Array(actual, actual_len)) => {
                (expected_len.is_none() || expected_len == actual_len) && expected.accepts(actual)
            }
            (Self::Record(expected), Self::Record(actual)) => {
                expected.len() == actual.len()
                    && expected
                        .iter()
                        .zip(actual)
                        .all(|((name, expected), (key, actual))| {
                            name == key && expected.accepts(actual)
                        })
            }
            _ => false,
        }
    }

    pub(super) fn collapse(&self) -> Self {
        match self {
            Self::ZeroLiteral | Self::PosIntLiteral => Self::Int,
            Self::ZeroFloatLiteral => Self::Number(Dim::FLOAT),
            Self::Array(element, len) => Self::Array(Box::new(element.collapse()), *len),
            Self::Record(fields) => Self::Record(
                fields
                    .iter()
                    .map(|(name, ty)| (name.clone(), ty.collapse()))
                    .collect(),
            ),
            _ => self.clone(),
        }
    }

    pub(super) fn binding_type(&self) -> Self {
        if *self == Self::ZeroLiteral {
            Self::Number(Dim::FLOAT)
        } else {
            self.collapse()
        }
    }

    pub(super) fn contains_shape(&self) -> bool {
        match self {
            Self::Shape => true,
            Self::Array(element, _) => element.contains_shape(),
            Self::Record(fields) => fields.values().any(Self::contains_shape),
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
            Self::ZeroFloatLiteral => Some(Dim::FLOAT),
            _ if self.is_integer() => Some(Dim::FLOAT),
            _ => None,
        }
    }

    pub(super) fn field(self, name: &str, record: &str) -> Result<Self, TypeError> {
        let Self::Record(mut fields) = self else {
            return Err(TypeError::new(
                "bzi.type_mismatch",
                format!("cannot access field `{name}` on {self}"),
            ));
        };
        fields.remove(name).ok_or_else(|| {
            TypeError::new(
                "bzi.unknown_field",
                format!("record `{record}` has no field `{name}`"),
            )
        })
    }

    pub(super) fn charge_storage(&self, ledger: &mut ModelLedger) -> Result<(), ModelError> {
        match self {
            Self::Array(element, _) => {
                ledger.charge_memory(size_of::<Ty>())?;
                element.charge_storage(ledger)?;
            }
            Self::Record(fields) => {
                for (name, field) in fields {
                    super::charge_map_entry::<String, Ty>(ledger)?;
                    ledger.charge_memory(name.len())?;
                    field.charge_storage(ledger)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::ZeroLiteral => "integer zero literal",
            Self::ZeroFloatLiteral => "float zero literal",
            Self::PosIntLiteral => "positive integer literal",
            Self::Int => "int",
            Self::Uint => "uint",
            Self::Bool => "bool",
            Self::String => "string",
            Self::EmptyArray => "[]",
            Self::Array(element, Some(len)) => return write!(f, "[{element}; {len}]"),
            Self::Array(element, None) => return write!(f, "[{element}]"),
            Self::Record(fields) => {
                f.write_str("{")?;
                for (index, (name, ty)) in fields.iter().enumerate() {
                    if index != 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{name}: {ty}")?;
                }
                return f.write_str("}");
            }
            Self::Number(dim) => return dim.fmt(f),
            Self::Profile => "profile",
            Self::Path => "path",
            Self::Frame => "frame",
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
    Record(BTreeMap<String, Val>),
    Profile(serde_json::Value),
    Path(serde_json::Value),
    Frame(FrameValue),
    Shape(String),
    Material(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct FrameValue {
    pub(super) json: serde_json::Value,
    pub(super) face_span: Option<super::TextSpan>,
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
            (Ty::Record(actual), Ty::Record(target), Self::Record(values)) => {
                for (name, value) in values {
                    value.coerce(&actual[name], &target[name])?;
                }
            }
            (Ty::ZeroLiteral | Ty::PosIntLiteral, Ty::Int | Ty::PosIntLiteral, Self::Int(_)) => {}
            (Ty::ZeroLiteral | Ty::PosIntLiteral, Ty::Uint, value) => {
                let Self::Int(integer) = value else {
                    return Err(TypeError::invalid_value());
                };
                let unsigned = u64::try_from(*integer).map_err(|_| MathError::IntegerOverflow)?;
                *value = Self::Uint(unsigned);
            }
            (_, Ty::Number(_) | Ty::ZeroFloatLiteral, value) => {
                *value = Self::Number(value.number()?)
            }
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
    pub(super) fn field(self, name: &str, record: &str) -> Result<Self, TypeError> {
        let ty = self.ty.field(name, record)?;
        let Val::Record(mut fields) = self.value else {
            return Err(TypeError::invalid_value());
        };
        let value = fields.remove(name).ok_or_else(TypeError::invalid_value)?;
        Ok(Self { ty, value })
    }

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

    pub(super) fn mismatch(expected: &Ty, actual: &Ty) -> Self {
        let code = match (expected.dim(), actual.dim()) {
            (Some(a), Some(b)) if a != b => {
                return Self::dimension_mismatch(a, b);
            }
            _ if let (Ty::Array(expected, a), Ty::Array(actual, b)) = (expected, actual)
                && (a.is_none() || a == b)
                && !expected.accepts(actual) =>
            {
                return Self::mismatch(expected, actual);
            }
            _ if let (Ty::Record(expected), Ty::Record(actual)) = (expected, actual)
                && expected.keys().eq(actual.keys())
                && let Some((expected, actual)) = expected
                    .values()
                    .zip(actual.values())
                    .find(|(expected, actual)| !expected.accepts(actual)) =>
            {
                return Self::mismatch(expected, actual);
            }
            _ => "bzi.type_mismatch",
        };
        Self::new(code, format!("expected {expected}, found {actual}"))
    }

    fn dimension_mismatch(expected: Dim, actual: Dim) -> Self {
        let mut message = format!("expected {expected}, found {actual}");
        if let Some(bridge) = expected.angle_bridge(actual) {
            message.push_str(". The angle dimension differs. ");
            message.push_str(bridge);
            if (expected, actual) == (Dim::LENGTH, Dim::LENGTH_TIMES_ANGLE) {
                message.push_str(" or use arc_length(r, angle)");
            }
            message.push('.');
        } else {
            match (expected, actual) {
                (Dim::LENGTH, Dim::FLOAT) => message.push_str(". Add an `m` or `mm` suffix."),
                (Dim::TIME, _) => {
                    message.push_str(". Use an `s` or `ms` suffix for a time literal.")
                }
                _ => {}
            }
        }
        if (expected, actual) == (Dim::ANGLE, Dim::FLOAT) {
            message.push_str(" An angle literal takes a `deg` or `rad` suffix.");
        }
        Self::new("bzi.dimension_mismatch", message)
    }

    fn with_signature(self, signature: impl fmt::Display) -> Self {
        Self::new(
            self.code,
            format!(
                "{}. Call signature is `{signature}`.",
                self.message.trim_end_matches('.')
            ),
        )
    }

    fn invalid_value() -> Self {
        Self::new("bzi.type_mismatch", "value does not match its static type")
    }
}

pub(super) fn record_key(key: Key, source: &str, span: super::TextSpan) -> Result<&str, TextError> {
    if let Key::Token(token) = key
        && token.kind == Kind::Ident
        && plain_ident(token.text(source))
    {
        return Ok(token.text(source));
    }
    Err(TextError::coded(
        "bzi.record_field",
        span,
        "record field names must be plain identifiers",
    ))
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
