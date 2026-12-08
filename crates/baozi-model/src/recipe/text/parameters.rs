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
use super::types::Dim;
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
    /// Exponents of meters, kilograms, seconds, and degrees, in that order.
    pub dimension_exponents: [i8; 4],
}

/// Summary of one declared `bzi 1` parameter for UI controls and cross-runtime inspection.
#[derive(Debug, Clone, PartialEq)]
pub struct BziParamSummary {
    /// Parameter identifier.
    pub name: String,
    /// Declared parameter kind (`float`, `int`, `uint`, `bool`, `string`).
    pub kind: ParamKind,
    /// Canonical value dimension (`length_meters`, `angle_degrees`, `unitless`, `count`, `boolean`, `text`).
    pub dimension: ValueDimension,
    /// Authored default value when lowering succeeded.
    pub default_value: Option<ParamValue>,
    /// Embedded or caller-supplied override value when set.
    pub override_value: Option<ParamValue>,
    /// Effective resolved value when lowering succeeded.
    pub effective_value: Option<ParamValue>,
    /// Optional numeric minimum bound when declared, retaining integer precision.
    pub min: Option<ParamValue>,
    /// Optional numeric maximum bound when declared, retaining integer precision.
    pub max: Option<ParamValue>,
}

/// Summarizes declared `bzi 1` parameters, bounds, defaults, and active overrides.
///
/// Falls back to declaration metadata alone when lowering fails, and returns an empty list when
/// declarations themselves cannot be parsed.
pub fn summarize_bzi_params(
    source: &str,
    overrides: &BTreeMap<String, ParamValue>,
    budget: &crate::budget::ModelBudget,
    limits: &TextParseBudget,
    template_limits: &crate::recipe::TemplateBudget,
    control: CsgControl<'_>,
) -> Vec<BziParamSummary> {
    let mut ledger = ModelLedger::new(budget);
    let Ok(decls) = parse_bzi_param_declarations(source, &mut ledger, limits, control) else {
        return Vec::new();
    };
    let parsed = super::parse_recipe_bzi_with_params_with_control(
        source,
        overrides,
        budget,
        limits,
        template_limits,
        control,
        &super::NullResolver,
    )
    .ok();
    let template_params = parsed.as_ref().and_then(|item| {
        serde_json::from_str::<serde_json::Value>(&item.template_json)
            .ok()
            .and_then(|root| {
                root.get("params")
                    .and_then(serde_json::Value::as_object)
                    .cloned()
            })
    });
    decls
        .into_iter()
        .map(|(name, info)| {
            let entry = template_params
                .as_ref()
                .and_then(|map| map.get(&name))
                .and_then(serde_json::Value::as_object);
            let default_value = entry
                .and_then(|map| map.get("default"))
                .and_then(|value| json_to_param_value(info.kind, value));
            let min = entry
                .and_then(|map| map.get("min"))
                .and_then(|value| json_to_param_value(info.kind, value));
            let max = entry
                .and_then(|map| map.get("max"))
                .and_then(|value| json_to_param_value(info.kind, value));
            let override_value = parsed
                .as_ref()
                .and_then(|item| item.param_overrides.get(&name).cloned());
            let effective_value = parsed
                .as_ref()
                .and_then(|item| item.resolved.resolved_params.get(&name).cloned());
            BziParamSummary {
                name,
                kind: info.kind,
                dimension: info.dimension,
                default_value,
                override_value,
                effective_value,
                min,
                max,
            }
        })
        .collect()
}

fn json_to_param_value(kind: ParamKind, value: &serde_json::Value) -> Option<ParamValue> {
    match kind {
        ParamKind::Float => value.as_f64().map(ParamValue::Float),
        ParamKind::Int => value.as_i64().map(ParamValue::Int),
        ParamKind::Uint => value.as_u64().map(ParamValue::Uint),
        ParamKind::Bool => value.as_bool().map(ParamValue::Bool),
        ParamKind::String => value
            .as_str()
            .map(|text| ParamValue::String(text.to_owned())),
    }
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

/// Reads complete typed parameter declarations, including defaults and bounds, without
/// evaluating assertions or expanding geometry. Relative imports use the supplied resolver.
pub fn parse_bzi_param_bounds(
    source: &str,
    budget: &crate::budget::ModelBudget,
    limits: &TextParseBudget,
    templates: &crate::recipe::TemplateBudget,
    control: CsgControl<'_>,
    resolver: &dyn super::SourceResolver,
) -> Result<BTreeMap<String, crate::recipe::ParamDecl>, TextError> {
    let mut ledger = ModelLedger::new(budget);
    let overrides = BTreeMap::new();
    let options = super::lower::Options::new(
        limits,
        templates,
        control,
        super::Overrides::Typed(&overrides),
    );
    super::charge_source(source, &mut ledger, limits, control, false)?;
    let document = parser::parse_document(source, &mut ledger, limits, control, false)?;
    let program = super::modules::Program::link(
        source,
        document,
        resolver.entry_id(),
        &mut super::modules::LegacyResolver(resolver),
        &mut ledger,
        options,
    )?;
    super::lower::parameter_declarations(&program, &mut ledger, options)
        .map_err(|error| error.with_source(source))
}

/// Parses one BZI CLI override using the kind and dimension of the declaration.
/// Numeric bounds and document invariants are checked when applying the override.
pub fn parse_bzi_cli_param_value(
    decl: &BziParamDeclInfo,
    raw: &str,
    ledger: &mut ModelLedger,
) -> Result<ParamValue, ModelError> {
    let [len, mass, time, ang] = decl.dimension_exponents;
    parse_cli_value(
        decl.kind,
        Dim {
            len,
            mass,
            time,
            ang,
        },
        raw,
        ledger,
    )
}

pub(super) struct Decl {
    pub(super) name: Token,
    pub(super) kind: ParamKind,
    pub(super) dimension: Dim,
    pub(super) unit: Option<Unit>,
}

impl Decl {
    fn info(self) -> BziParamDeclInfo {
        let dimension = match (self.dimension, self.kind) {
            (Dim::LENGTH, _) => ValueDimension::LengthMeters,
            (Dim::ANGLE, _) => ValueDimension::AngleDegrees,
            (Dim::AREA, _) => ValueDimension::AreaSquareMeters,
            (Dim::TIME, _) => ValueDimension::Seconds,
            (dim, ParamKind::Float) if dim != Dim::FLOAT => ValueDimension::Other,
            (_, ParamKind::Float) => ValueDimension::Unitless,
            (_, ParamKind::Int | ParamKind::Uint) => ValueDimension::Count,
            (_, ParamKind::Bool) => ValueDimension::Boolean,
            (_, ParamKind::String) => ValueDimension::Text,
        };
        BziParamDeclInfo {
            kind: self.kind,
            dimension,
            dimension_exponents: [
                self.dimension.len,
                self.dimension.mass,
                self.dimension.time,
                self.dimension.ang,
            ],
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
    let (kind, dimension, unit) = declaration_type(source, value, ledger, control)?;
    Ok(Decl {
        name,
        kind,
        dimension,
        unit,
    })
}

pub(super) fn declaration_type(
    source: &str,
    value: &Value,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(ParamKind, Dim, Option<Unit>), TextError> {
    let mut kind = None;
    let mut declared = None;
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
                        "float" => (ParamKind::Float, None),
                        "int" => (ParamKind::Int, None),
                        "uint" => (ParamKind::Uint, None),
                        "bool" => (ParamKind::Bool, None),
                        "string" => (ParamKind::String, None),
                        name => (
                            ParamKind::Float,
                            Some(Dim::named(name).ok_or_else(|| {
                                TextError::invalid(token.span, "unknown parameter kind")
                            })?),
                        ),
                    };
                kind = Some(param_kind);
                declared = dimension;
            }
            ("type", Form::ParamType(dim)) => {
                kind = Some(ParamKind::Float);
                declared = Some(*dim);
            }
            (key @ ("default" | "min" | "max"), Form::Number { token, .. }) => {
                let (_, unit) = units::split(token.text(source))
                    .map_err(|error| TextError::at(error, token.span))?;
                if let Some(unit) = unit {
                    if let Some(first) = default_unit.or(bounds_unit) {
                        units::check_dim(unit, Unit::dim(first))
                            .map_err(|error| TextError::at(error, token.span))?;
                    }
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
    let dimension = declared
        .or_else(|| unit.map(Unit::dim))
        .unwrap_or(Dim::FLOAT);
    if let Some(unit) = unit {
        units::check_dim(unit, dimension).map_err(|error| TextError::at(error, value.span))?;
    }
    Ok((kind, dimension, unit))
}

pub(super) fn parse_cli_value(
    kind: ParamKind,
    dimension: Dim,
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
        units::check_dim(unit, dimension)?;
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

pub(super) fn interpolation_integer(text: &str) -> Option<super::LoopIterValue> {
    text.parse::<i64>()
        .ok()
        .map(super::LoopIterValue::Signed)
        .or_else(|| text.parse::<u64>().ok().map(super::LoopIterValue::Unsigned))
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
