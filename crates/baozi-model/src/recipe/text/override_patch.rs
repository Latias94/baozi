//! Source-preserving edits to the document's explicit parameter overrides.

use std::collections::BTreeMap;
use std::fmt::{self, Write};

use crate::budget::{ModelBudget, ModelLedger, overflow};
use crate::csg::CsgControl;
use crate::error::ModelErrorKind;
use crate::recipe::{ParamKind, UpAxis};

use super::cst::{CstDocument, CstKind, OverrideSpan, Trivia};
use super::fmt_doc::{Output, document_eol, rewrite};
use super::lexer::{Kind, Token};
use super::parameters::{Decl, declarations, decode_text};
use super::parser::{Form, Item, Statement, Value};
use super::types::Dim;
use super::units::{self, Unit};
use super::{ParamValue, TemplateBudget, TextError, TextParseBudget, TextSpan, check_limit};

/// Patches explicit BZI overrides without evaluating the document.
///
/// Existing values are compared by variant and float bits. Comments and bytes
/// outside the edited tokens are retained. New overrides are appended in key
/// order. An existing override absent from the map is an error.
pub fn patch_bzi_overrides(
    source: &str,
    overrides: &BTreeMap<String, ParamValue>,
    budget: &ModelBudget,
    limits: &TextParseBudget,
    template_limits: &TemplateBudget,
) -> Result<String, TextError> {
    patch_bzi_overrides_with_control(
        source,
        overrides,
        budget,
        limits,
        template_limits,
        CsgControl::default(),
    )
}

/// Patches explicit BZI overrides with cooperative cancellation.
pub fn patch_bzi_overrides_with_control(
    source: &str,
    overrides: &BTreeMap<String, ParamValue>,
    budget: &ModelBudget,
    limits: &TextParseBudget,
    template_limits: &TemplateBudget,
    control: CsgControl<'_>,
) -> Result<String, TextError> {
    patch_bzi_overrides_with_ledger(
        source,
        overrides,
        &mut ModelLedger::new(budget),
        limits,
        template_limits,
        control,
    )
}

/// Patches explicit BZI overrides using the caller's cumulative model ledger.
///
/// The ledger retains input and output memory charges and all work charges.
/// Set `limits.max_formatted_bytes` to the caller's remaining artifact byte
/// allowance. Semantic revalidation of the result is the caller's responsibility.
/// Byte-length changes can shift the offsets used by lowering to name private nodes.
pub fn patch_bzi_overrides_with_ledger(
    source: &str,
    overrides: &BTreeMap<String, ParamValue>,
    ledger: &mut ModelLedger,
    limits: &TextParseBudget,
    template_limits: &TemplateBudget,
    control: CsgControl<'_>,
) -> Result<String, TextError> {
    patch_bzi_template_with_ledger(
        source,
        overrides,
        UpAxis::PosZ,
        ledger,
        limits,
        template_limits,
        control,
    )
}

/// Patches a checked-out template's overrides and makes a previously implicit
/// +Y axis explicit. Existing options and authored text are preserved.
pub fn patch_bzi_template_with_ledger(
    source: &str,
    overrides: &BTreeMap<String, ParamValue>,
    default_up_axis: UpAxis,
    ledger: &mut ModelLedger,
    limits: &TextParseBudget,
    template_limits: &TemplateBudget,
    control: CsgControl<'_>,
) -> Result<String, TextError> {
    rewrite(source, ledger, limits, control, |doc, output| {
        patch(
            source,
            doc,
            overrides,
            default_up_axis,
            template_limits,
            output,
        )
    })
}

fn patch(
    source: &str,
    doc: &CstDocument,
    overrides: &BTreeMap<String, ParamValue>,
    default_up_axis: UpAxis,
    limits: &TemplateBudget,
    output: &mut Output<'_>,
) -> Result<(), TextError> {
    let mut declarations = declarations(
        source,
        doc,
        output.ledger,
        output.control,
        limits.max_params,
        |decl| (decl, false),
    )?;
    let mut bytes = 0usize;
    for (name, value) in overrides {
        output.step()?;
        let size = match value {
            ParamValue::String(value) => value.len(),
            ParamValue::Bool(_) => 1,
            _ => 8,
        };
        bytes = bytes
            .checked_add(name.len())
            .and_then(|n| n.checked_add(size))
            .ok_or_else(overflow)?;
        check_limit(bytes, limits.max_override_bytes, "BZI override bytes")?;
        let (decl, _) = declarations.get(name.as_str()).ok_or_else(|| {
            TextError::coded(
                "bzi.unknown_parameter",
                TextSpan::new(0, 0),
                "unknown parameter in explicit override map",
            )
        })?;
        let compatible = decl.kind == value.kind()
            || matches!((decl.kind, value), (ParamKind::Uint, ParamValue::Int(n)) if *n >= 0);
        if !compatible || matches!(value, ParamValue::Float(number) if !number.is_finite()) {
            return Err(invalid(
                decl.name.span,
                "explicit override must match the declared parameter kind and be finite",
            ));
        }
    }

    let mut offset = 0;
    let mut spans = doc.overrides.iter();
    for item in &doc.statements {
        output.step()?;
        let Item::Entry(Statement::Override { value, .. }) = item else {
            continue;
        };
        let span = spans
            .next()
            .expect("every override statement has a CST span");
        let name = decode_text(source, span.name, output.ledger, output.control)?;
        let Some(next) = overrides.get(name.as_ref()) else {
            return Err(invalid(
                span.name.span,
                "source override is missing from the explicit override map",
            ));
        };
        let (decl, embedded) = declarations
            .get_mut(name.as_ref())
            .expect("explicit overrides were checked");
        if std::mem::replace(embedded, true) {
            return Err(invalid(span.name.span, "duplicate source override"));
        }
        let authored = Authored::new(value)?;
        if !authored.matches(source, decl.dimension, next, output)? {
            let literal = Literal::new(next, decl, output)?;
            output.append(&source[offset..span.statement.start])?;
            edit(source, doc, span, authored, &literal, output)?;
            offset = span.statement.end;
        }
    }
    output.append(&source[offset..])?;
    let mut needs_eol = !source.ends_with(['\r', '\n']);
    let eol = document_eol(source, doc, output.control, false)?;
    if default_up_axis == UpAxis::PosY
        && !doc
            .statements
            .iter()
            .any(|item| matches!(item, Item::Entry(Statement::UpAxis(_))))
    {
        if needs_eol {
            output.append(eol)?;
            needs_eol = false;
        }
        output.append("option up_axis = +Y")?;
        output.append(eol)?;
    }
    for (name, value) in overrides {
        output.step()?;
        let (decl, embedded) = &declarations[name.as_str()];
        if *embedded {
            continue;
        }
        if needs_eol {
            output.append(eol)?;
            needs_eol = false;
        }
        let literal = Literal::new(value, decl, output)?;
        output.append("override ")?;
        output.append(decl.name.text(source))?;
        output.append(" = ")?;
        literal.write(output)?;
        output.append(eol)?;
    }
    Ok(())
}

fn invalid(span: TextSpan, message: &'static str) -> TextError {
    TextError::invalid(span, message)
}

struct Authored {
    head: Option<Token>,
    atom: Token,
    negative: bool,
}

impl Authored {
    fn new(value: &Value) -> Result<Self, TextError> {
        let (head, inner) = if let Form::Call(head, args) = &value.kind {
            let [arg] = args.as_slice() else {
                return Err(invalid(value.span, "typed override expects one argument"));
            };
            (Some(*head), arg)
        } else {
            (None, value)
        };
        let (atom, negative) = match inner.kind {
            Form::Scalar(token) => (token, false),
            Form::Number { token, negative } => (token, negative),
            _ => return Err(invalid(inner.span, "expected a scalar override literal")),
        };
        Ok(Self {
            head,
            atom,
            negative,
        })
    }

    fn matches(
        &self,
        source: &str,
        dimension: Dim,
        expected: &ParamValue,
        output: &mut Output<'_>,
    ) -> Result<bool, TextError> {
        let head = self.head.map(|token| token.text(source));
        let raw = self.atom.text(source);
        if self.atom.kind != Kind::Number {
            return Ok(match expected {
                ParamValue::Bool(value) if matches!(head, None | Some("bool")) => {
                    self.atom.kind == Kind::Ident && raw == if *value { "true" } else { "false" }
                }
                ParamValue::String(value)
                    if matches!(head, None | Some("string"))
                        && !(self.atom.kind == Kind::Ident
                            && matches!(raw, "true" | "false" | "null")) =>
                {
                    decode_text(source, self.atom, output.ledger, output.control)? == value.as_str()
                }
                _ => false,
            });
        }
        let (digits, unit) =
            units::split(raw).map_err(|error| TextError::at(error, self.atom.span))?;
        if let Some(unit) = unit {
            units::check_dim(unit, dimension)
                .map_err(|error| TextError::at(error, self.atom.span))?;
        }
        let parse_error = |error| TextError::at(error, self.atom.span);
        Ok(match (head, expected) {
            (Some("uint"), ParamValue::Uint(value)) if !self.negative && unit.is_none() => {
                digits.parse::<u64>() == Ok(*value)
            }
            (Some("int"), ParamValue::Int(value)) if unit.is_none() => {
                digits.parse::<u64>().is_ok_and(|number| {
                    i128::from(number) * if self.negative { -1 } else { 1 } == i128::from(*value)
                })
            }
            (Some("float"), ParamValue::Float(value)) => {
                let number = units::decimal(digits, self.negative, unit, output.ledger)
                    .map_err(parse_error)?;
                let underflow = number == 0.0
                    && digits.split(['e', 'E']).next().is_some_and(|mantissa| {
                        mantissa.bytes().any(|byte| matches!(byte, b'1'..=b'9'))
                    });
                !underflow && number.to_bits() == value.to_bits()
            }
            (None, _) => {
                let number =
                    units::number(raw, self.negative, output.ledger).map_err(parse_error)?;
                match expected {
                    ParamValue::Int(value) => number.as_i64() == Some(*value),
                    ParamValue::Uint(value) => !number.is_i64() && number.as_u64() == Some(*value),
                    ParamValue::Float(value) => {
                        number.is_f64()
                            && number
                                .as_f64()
                                .is_some_and(|number| number.to_bits() == value.to_bits())
                    }
                    _ => false,
                }
            }
            _ => false,
        })
    }
}

fn edit(
    source: &str,
    doc: &CstDocument,
    span: &OverrideSpan,
    authored: Authored,
    literal: &Literal<'_>,
    output: &mut Output<'_>,
) -> Result<(), TextError> {
    let mut offset = doc.lossless[span.tokens.start].span.start;
    let atom = doc.token_range(authored.atom.span).start;
    let head = authored.head.map(|token| doc.token_range(token.span).start);
    let retain_parens = if head.is_some() && literal.head.is_none() {
        let mut retain = false;
        for token in &doc.lossless[span.value_tokens.clone()] {
            output.step()?;
            retain |= matches!(
                token.kind,
                CstKind::Trivia(Trivia::HashComment | Trivia::SlashComment | Trivia::Newline)
            );
        }
        retain
    } else {
        true
    };
    let wrapper = head.is_none() && literal.head.is_some();
    let mut opened = false;
    let mut depth = 0;
    let mut call_depth = None;
    for index in span.value_tokens.clone() {
        output.step()?;
        let token = doc.lossless[index];
        let CstKind::Syntax(kind) = token.kind else {
            continue;
        };
        let closing_call = kind == Kind::CloseParen && call_depth == Some(depth);
        match kind {
            Kind::OpenParen => {
                depth += 1;
                if head.is_some_and(|head| head < index) && call_depth.is_none() {
                    call_depth = Some(depth);
                }
            }
            Kind::CloseParen => depth -= 1,
            _ => {}
        }
        let sign = authored.negative && kind == Kind::Minus && index < atom;
        let remove_paren = !retain_parens
            && (closing_call || kind == Kind::OpenParen && call_depth == Some(depth));
        if Some(index) != head && index != atom && !sign && !remove_paren {
            continue;
        }
        output.append(&source[offset..token.span.start])?;
        if Some(index) == head {
            output.append(literal.head.unwrap_or_default())?;
        } else if sign || index == atom {
            if wrapper && !opened {
                literal.open(output)?;
                opened = true;
            }
            if literal.negative && (sign || !authored.negative) {
                output.append("-")?;
            }
            if index == atom {
                literal.atom(output)?;
                if wrapper {
                    output.append(")")?;
                }
            }
        }
        offset = token.span.end;
    }
    output.append(&source[offset..span.value.end])
}

struct Literal<'value> {
    head: Option<&'static str>,
    negative: bool,
    number: Decimal,
    suffix: &'static str,
    text: Option<&'value str>,
}

impl<'value> Literal<'value> {
    fn new(
        value: &'value ParamValue,
        decl: &Decl,
        output: &mut Output<'_>,
    ) -> Result<Self, TextError> {
        let mut literal = Self {
            head: None,
            negative: false,
            number: Decimal::default(),
            suffix: "",
            text: None,
        };
        match value {
            ParamValue::Bool(value) => write!(literal.number, "{value}"),
            ParamValue::String(value) => {
                literal.text = Some(value);
                Ok(())
            }
            ParamValue::Int(value) => {
                if decl.kind == ParamKind::Uint {
                    literal.head = Some("int");
                }
                literal.negative = *value < 0;
                write!(literal.number, "{}", value.unsigned_abs())
            }
            ParamValue::Uint(value) => {
                literal.head = Some("uint");
                write!(literal.number, "{value}")
            }
            ParamValue::Float(value) => {
                literal.negative = value.is_sign_negative();
                let base = match decl.dimension {
                    Dim::LENGTH => Some(Unit::Meters),
                    Dim::ANGLE => Some(Unit::Degrees),
                    _ => None,
                };
                for unit in [decl.unit, base].into_iter().flatten() {
                    if let Some((digits, suffix)) = exact_unit(*value, unit, output.ledger)? {
                        literal.number = digits;
                        literal.suffix = suffix;
                        return Ok(literal);
                    }
                }
                literal.head = Some("float");
                literal.number = if *value == 0.0 {
                    Decimal::from_args(format_args!("0.0"))
                } else {
                    Decimal::float(value.abs())
                };
                Ok(())
            }
        }
        .map_err(|_| overflow())?;
        Ok(literal)
    }

    fn open(&self, output: &mut Output<'_>) -> Result<(), TextError> {
        if let Some(head) = self.head {
            output.append(head)?;
            output.append("(")?;
        }
        Ok(())
    }

    fn write(&self, output: &mut Output<'_>) -> Result<(), TextError> {
        self.open(output)?;
        if self.negative {
            output.append("-")?;
        }
        self.atom(output)?;
        if self.head.is_some() {
            output.append(")")?;
        }
        Ok(())
    }

    fn atom(&self, output: &mut Output<'_>) -> Result<(), TextError> {
        if let Some(text) = self.text {
            return output.quote(text);
        }
        output.append(self.number.as_str())?;
        output.append(self.suffix)
    }
}

fn exact_unit(
    value: f64,
    unit: Unit,
    ledger: &mut ModelLedger,
) -> Result<Option<(Decimal, &'static str)>, TextError> {
    if value.is_subnormal() {
        return Ok(None);
    }
    let magnitude = value.abs();
    let (converted, suffix) = match unit {
        Unit::Millimeters => (shift_decimal(magnitude, 3), "mm"),
        Unit::Centimeters => (shift_decimal(magnitude, 2), "cm"),
        Unit::Meters => (magnitude, "m"),
        Unit::Inches => (magnitude / 0.0254, "in"),
        Unit::Degrees => (magnitude, "deg"),
        Unit::Radians => (magnitude / super::math::RAD_TO_DEG, "rad"),
        _ => return Ok(None),
    };
    if !converted.is_finite() {
        return Ok(None);
    }
    let digits = Decimal::float(converted);
    match units::decimal(
        digits.as_str(),
        value.is_sign_negative(),
        Some(unit),
        ledger,
    ) {
        Ok(parsed) if parsed.to_bits() == value.to_bits() => Ok(Some((digits, suffix))),
        Ok(_) => Ok(None),
        Err(error) if error.kind == ModelErrorKind::InvalidRecipe => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn shift_decimal(value: f64, places: i32) -> f64 {
    let scientific = Decimal::from_args(format_args!("{value:e}"));
    let (digits, exponent) = scientific
        .as_str()
        .split_once('e')
        .expect("scientific notation");
    let exponent = exponent.parse::<i32>().expect("f64 exponent");
    Decimal::from_args(format_args!("{digits}e{}", exponent + places))
        .as_str()
        .parse()
        .expect("decimal notation")
}

struct Decimal {
    bytes: [u8; 48],
    len: usize,
}

impl Default for Decimal {
    fn default() -> Self {
        Self {
            bytes: [0; 48],
            len: 0,
        }
    }
}

impl Decimal {
    fn from_args(args: fmt::Arguments<'_>) -> Self {
        let mut decimal = Self::default();
        decimal.write_fmt(args).expect("bounded number spelling");
        decimal
    }

    fn float(value: f64) -> Self {
        if value == 0.0 || (1e-6..1e17).contains(&value) {
            Self::from_args(format_args!("{value}"))
        } else {
            Self::from_args(format_args!("{value:e}"))
        }
    }

    fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..self.len]).expect("ASCII number")
    }
}

impl Write for Decimal {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len + text.len();
        self.bytes
            .get_mut(self.len..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}
