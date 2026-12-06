use std::borrow::Cow;
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use crate::budget::ModelLedger;
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::recipe::metadata::ValueDimension;
use crate::recipe::{ParamKind, ParamValue};

use super::cst::CstDocument;
use super::lexer::{Kind, Token};
use super::parser::{Field, Form, Item, Key, Statement, Value};
use super::sugar::Dimension;
use super::units::{self, Unit};
use super::{TextError, TextParseBudget, charge_map_entry, charge_source, check_limit, parser};

pub(super) mod material_slots;

/// The kind and canonical dimension of a parameter declared in BZI source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BziParamDeclInfo {
    /// The declared parameter kind.
    pub kind: ParamKind,
    /// Lengths use meters and angles use degrees.
    pub dimension: ValueDimension,
}

/// Reads top-level declarations from the BZI syntax tree without lowering or evaluating it.
pub fn parse_bzi_param_declarations(
    source: &str,
    ledger: &mut ModelLedger,
    limits: &TextParseBudget,
    control: CsgControl<'_>,
) -> Result<BTreeMap<String, BziParamDeclInfo>, TextError> {
    charge_source(source, ledger, limits, control, false)?;
    let before = ledger.usage().memory_bytes;
    let result = (|| {
        let document = parser::parse_document(source, ledger, limits, control, false)?;
        declarations(source, &document, ledger, control, usize::MAX, Decl::info).map_err(
            |mut error| {
                error.position = error
                    .span
                    .and_then(|span| document.position(source, span.start));
                error
            },
        )
    })();
    let retained = result.as_ref().map_or(0, |entries| {
        entries.keys().map(String::capacity).sum::<usize>()
            + entries.len() * 12 * size_of::<(String, BziParamDeclInfo, usize)>()
    });
    ledger.release_memory(ledger.usage().memory_bytes - before - retained);
    result
}

/// Parses one BZI CLI override using the kind and dimension of the declaration.
/// Numeric bounds and document invariants are checked when applying the override.
pub fn parse_bzi_cli_param_value(
    decl: &BziParamDeclInfo,
    raw: &str,
    ledger: &mut ModelLedger,
) -> Result<ParamValue, ModelError> {
    parse_cli_value(decl.kind, decl.dimension.into(), raw, ledger)
}

pub(super) struct Decl {
    pub(super) name: Token,
    pub(super) kind: ParamKind,
    pub(super) dimension: Dimension,
    pub(super) unit: Option<Unit>,
}

impl Decl {
    fn info(self) -> BziParamDeclInfo {
        let dimension = match (self.dimension, self.kind) {
            (Dimension::Length, _) => ValueDimension::LengthMeters,
            (Dimension::Angle, _) => ValueDimension::AngleDegrees,
            (_, ParamKind::Float) => ValueDimension::Unitless,
            (_, ParamKind::Int | ParamKind::Uint) => ValueDimension::Count,
            (_, ParamKind::Bool) => ValueDimension::Boolean,
            (_, ParamKind::String) => ValueDimension::Text,
        };
        BziParamDeclInfo {
            kind: self.kind,
            dimension,
        }
    }
}

pub(super) fn declarations<T>(
    source: &str,
    doc: &CstDocument,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
    max_params: usize,
    project: impl Fn(Decl) -> T,
) -> Result<BTreeMap<String, T>, TextError> {
    let mut result = BTreeMap::new();
    let mut insert = |name: Token, value: &Value, ledger: &mut ModelLedger| {
        check_limit(result.len() + 1, max_params, "BZI parameter declarations")?;
        let key = decode_text(source, name, ledger, control)?;
        let decl = declaration(source, name, value, ledger, control)?;
        let key = match key {
            Cow::Owned(key) => key,
            Cow::Borrowed(key) => {
                ledger.charge_memory(key.len())?;
                key.to_owned()
            }
        };
        match result.entry(key) {
            Entry::Occupied(_) => Err(TextError::invalid(
                name.span,
                "duplicate parameter declaration",
            )),
            Entry::Vacant(entry) => {
                charge_map_entry::<String, T>(ledger)?;
                entry.insert(project(decl));
                Ok(())
            }
        }
    };
    for item in &doc.statements {
        control.check()?;
        ledger.charge_work(1)?;
        match item {
            Item::Entry(Statement::Named {
                collection: "params",
                name,
                value,
            }) => {
                insert(*name, value, ledger)?;
            }
            Item::Entry(Statement::Params(value)) => {
                for field in parameter_fields(value)? {
                    if let Key::Token(name) = field.key {
                        insert(name, &field.value, ledger)?;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(result)
}

pub(super) fn parameter_fields(value: &Value) -> Result<&[Field], TextError> {
    match &value.kind {
        Form::Record(fields) => Ok(fields),
        _ => Err(TextError::invalid(
            value.span,
            "expected a parameter declaration record",
        )),
    }
}

fn declaration(
    source: &str,
    name: Token,
    value: &Value,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Decl, TextError> {
    let mut kind = None;
    let mut declared = Dimension::Other;
    let mut inferred = Dimension::Other;
    let mut default_unit = None;
    let mut bounds_unit = None;
    for Field { key, value } in parameter_fields(value)? {
        control.check()?;
        ledger.charge_work(1)?;
        let key = match key {
            Key::Fixed(key) => Cow::Borrowed(*key),
            Key::Token(token) => decode_text(source, *token, ledger, control)?,
        };
        match (key.as_ref(), &value.kind) {
            ("type", Form::Scalar(token)) => {
                let (param_kind, dimension) =
                    match decode_text(source, *token, ledger, control)?.as_ref() {
                        "float" => (ParamKind::Float, Dimension::Other),
                        "length" => (ParamKind::Float, Dimension::Length),
                        "angle" => (ParamKind::Float, Dimension::Angle),
                        "int" => (ParamKind::Int, Dimension::Other),
                        "uint" => (ParamKind::Uint, Dimension::Other),
                        "bool" => (ParamKind::Bool, Dimension::Other),
                        "string" => (ParamKind::String, Dimension::Other),
                        _ => return Err(TextError::invalid(token.span, "unknown parameter kind")),
                    };
                kind = Some(param_kind);
                declared = dimension;
            }
            (key @ ("default" | "min" | "max"), Form::Number { token, .. }) => {
                let (_, unit) = units::split(token.text(source))
                    .map_err(|error| TextError::at(error, token.span))?;
                if let Some(unit) = unit {
                    if inferred == Dimension::Other {
                        inferred = unit.dimension();
                    }
                    units::check(unit, inferred)
                        .map_err(|error| TextError::at(error, token.span))?;
                    if key == "default" {
                        default_unit = Some(unit);
                    } else {
                        bounds_unit = bounds_unit.or(Some(unit));
                    }
                }
            }
            _ => {}
        }
    }
    let kind = kind.ok_or_else(|| TextError::invalid(value.span, "expected a parameter kind"))?;
    let unit = default_unit.or(bounds_unit);
    let dimension = if declared == Dimension::Other {
        inferred
    } else {
        declared
    };
    if let Some(unit) = unit {
        units::check(unit, dimension).map_err(|error| TextError::at(error, value.span))?;
    }
    Ok(Decl {
        name,
        kind,
        dimension,
        unit,
    })
}

pub(super) fn parse_cli_value(
    kind: ParamKind,
    dimension: Dimension,
    raw: &str,
    ledger: &mut ModelLedger,
) -> Result<ParamValue, ModelError> {
    ledger.charge_memory(raw.len())?;
    if kind != ParamKind::Float {
        return ParamValue::parse_cli_value(kind, raw);
    }
    let negative = raw.starts_with('-');
    let (digits, unit) = units::split(raw.strip_prefix(['-', '+']).unwrap_or(raw))?;
    if !is_decimal(digits) {
        return Err(ModelError::new(
            ModelErrorKind::InvalidRecipe,
            "expected a decimal CLI value",
        ));
    }
    if let Some(unit) = unit {
        units::check(unit, dimension)?;
    }
    let number = units::decimal(digits, negative, unit, ledger)?;
    if number == 0.0 && nonzero_significand(digits) {
        return Err(ModelError::new(
            ModelErrorKind::InvalidRecipe,
            "float literal underflows to zero",
        ));
    }
    Ok(ParamValue::Float(number))
}

fn is_decimal(digits: &str) -> bool {
    let rest = digits.trim_start_matches(|ch: char| ch.is_ascii_digit());
    let integer_digits = digits.len() - rest.len();
    let rest = if let Some(fraction) = rest.strip_prefix('.') {
        let rest = fraction.trim_start_matches(|ch: char| ch.is_ascii_digit());
        if integer_digits == 0 && fraction.len() == rest.len() {
            return false;
        }
        rest
    } else {
        if integer_digits == 0 {
            return false;
        }
        rest
    };
    if let Some(exponent) = rest.strip_prefix(['e', 'E']) {
        let exponent = exponent.strip_prefix(['-', '+']).unwrap_or(exponent);
        !exponent.is_empty() && exponent.bytes().all(|byte| byte.is_ascii_digit())
    } else {
        rest.is_empty()
    }
}

pub(super) fn nonzero_significand(raw: &str) -> bool {
    raw.split_once(['e', 'E'])
        .map_or(raw, |(digits, _)| digits)
        .bytes()
        .any(|digit| matches!(digit, b'1'..=b'9'))
}

pub(super) fn decode_text<'source>(
    source: &'source str,
    token: Token,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Cow<'source, str>, TextError> {
    let raw = token.text(source);
    let mut decoded = match token.kind {
        Kind::String if raw.contains('\\') => {
            ledger.charge_buffer(raw.len(), 2)?;
            Cow::Owned(
                serde_json::from_str::<String>(raw)
                    .map_err(|_| TextError::invalid(token.span, "invalid JSON string"))?,
            )
        }
        Kind::String => Cow::Borrowed(&raw[1..raw.len() - 1]),
        _ => Cow::Borrowed(raw),
    };
    if decoded.contains(['{', '}']) {
        ledger.charge_memory(decoded.len())?;
        let mut unescaped = String::with_capacity(decoded.len());
        let mut rest = decoded.as_ref();
        while let Some(index) = rest.find(['{', '}']) {
            control.check()?;
            ledger.charge_work(1)?;
            unescaped.push_str(&rest[..index + 1]);
            let brace = rest.as_bytes()[index];
            if rest.as_bytes().get(index + 1) != Some(&brace) {
                return Err(TextError::invalid(
                    token.span,
                    "override names and values cannot depend on interpolation",
                ));
            }
            rest = &rest[index + 2..];
        }
        unescaped.push_str(rest);
        decoded = Cow::Owned(unescaped);
    }
    Ok(decoded)
}
