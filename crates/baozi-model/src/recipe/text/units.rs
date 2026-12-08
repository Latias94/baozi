use std::fmt::Write;

use serde_json::Number;

use crate::budget::ModelLedger;
use crate::error::{ModelError, ModelErrorKind};

use super::sugar::Dimension;
use super::types::{Dim, Ty};

#[derive(Clone, Copy)]
pub(super) enum Unit {
    Millimeters,
    Centimeters,
    Meters,
    Inches,
    Degrees,
    Radians,
    Grams,
    Kilograms,
    Seconds,
    Milliseconds,
    Newtons,
    NewtonMeters,
    KilogramsPerCubicMeter,
    GramsPerCubicCentimeter,
    MetersPerSecond,
    MillimetersPerSecond,
    RadiansPerSecond,
    DegreesPerSecond,
}

impl Unit {
    pub(super) fn dim(self) -> Dim {
        match self {
            Self::Millimeters | Self::Centimeters | Self::Meters | Self::Inches => Dim::LENGTH,
            Self::Degrees | Self::Radians => Dim::ANGLE,
            Self::Grams | Self::Kilograms => Dim::MASS,
            Self::Seconds | Self::Milliseconds => Dim::TIME,
            Self::Newtons => Dim::FORCE,
            Self::NewtonMeters => Dim::TORQUE,
            Self::KilogramsPerCubicMeter | Self::GramsPerCubicCentimeter => Dim::DENSITY,
            Self::MetersPerSecond | Self::MillimetersPerSecond => Dim::SPEED,
            Self::RadiansPerSecond | Self::DegreesPerSecond => Dim::ANGULAR_SPEED,
        }
    }

    pub(super) fn dimension(self) -> Dimension {
        match self.dim() {
            Dim::ANGLE => Dimension::Angle,
            Dim::LENGTH => Dimension::Length,
            _ => Dimension::Other,
        }
    }
}

const COMPOUND: [(&str, Unit); 8] = [
    ("kg/m3", Unit::KilogramsPerCubicMeter),
    ("g/cm3", Unit::GramsPerCubicCentimeter),
    ("kg_m3", Unit::KilogramsPerCubicMeter),
    ("g_cm3", Unit::GramsPerCubicCentimeter),
    ("m/s", Unit::MetersPerSecond),
    ("mm/s", Unit::MillimetersPerSecond),
    ("rad/s", Unit::RadiansPerSecond),
    ("deg/s", Unit::DegreesPerSecond),
];

pub(super) fn compound_prefix(rest: &str) -> Option<usize> {
    COMPOUND.iter().find_map(|&(suffix, _)| {
        let tail = rest.strip_prefix(suffix)?;
        (!tail
            .bytes()
            .next()
            .is_some_and(super::lexer::ident_continue))
        .then_some(suffix.len())
    })
}

pub(super) fn split(token: &str) -> Result<(&str, Option<Unit>), ModelError> {
    let mantissa = token
        .bytes()
        .take_while(|&byte| byte.is_ascii_digit() || byte == b'.')
        .count();
    let mut end = mantissa;
    if let Some(exponent) = token[mantissa..].strip_prefix(['e', 'E']) {
        let unsigned = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
        let digits = unsigned.bytes().take_while(u8::is_ascii_digit).count();
        if digits != 0 {
            end += 1 + exponent.len() - unsigned.len() + digits;
        }
    }
    let unit = match token[end..].trim_start() {
        "" => None,
        "mm" => Some(Unit::Millimeters),
        "cm" => Some(Unit::Centimeters),
        "m" => Some(Unit::Meters),
        "in" => Some(Unit::Inches),
        "deg" => Some(Unit::Degrees),
        "rad" => Some(Unit::Radians),
        "g" => Some(Unit::Grams),
        "kg" => Some(Unit::Kilograms),
        "s" => Some(Unit::Seconds),
        "ms" => Some(Unit::Milliseconds),
        "N" => Some(Unit::Newtons),
        "Nm" => Some(Unit::NewtonMeters),
        suffix => Some(
            COMPOUND
                .iter()
                .find_map(|&(key, unit)| (key == suffix).then_some(unit))
                .ok_or_else(|| invalid("unknown numeric unit suffix"))?,
        ),
    };
    Ok((&token[..end], unit))
}

pub(super) fn check(unit: Unit, expected: Dimension) -> Result<(), ModelError> {
    if expected != Dimension::Other && unit.dimension() == expected {
        Ok(())
    } else if unit.dim() == Dim::MASS {
        Err(invalid("mass unit suffix requires a mass field"))
    } else {
        Err(invalid(match expected {
            Dimension::Length => "field requires a length suffix",
            Dimension::Angle => "field requires an angle suffix",
            Dimension::Other => "field does not accept a physical unit suffix",
        }))
    }
}

pub(super) fn literal_type(digits: &str, unit: Option<Unit>) -> Ty {
    match unit {
        Some(unit) => Ty::Number(unit.dim()),
        None if !super::parameters::nonzero_significand(digits) => Ty::ZeroFloatLiteral,
        None => Ty::Number(Dim::FLOAT),
    }
}

pub(super) fn decimal(
    token: &str,
    negative: bool,
    unit: Option<Unit>,
    ledger: &mut ModelLedger,
) -> Result<f64, ModelError> {
    let magnitude = match unit {
        Some(Unit::Millimeters | Unit::Grams | Unit::Milliseconds | Unit::MillimetersPerSecond) => {
            shift(token, 3, false, ledger)?
        }
        Some(Unit::Centimeters) => shift(token, 2, false, ledger)?,
        Some(Unit::Inches) => shift(token, 4, true, ledger)?,
        Some(Unit::GramsPerCubicCentimeter) => shift(token, -3, false, ledger)?,
        Some(Unit::Radians | Unit::RadiansPerSecond) => finite(
            token
                .parse::<f64>()
                .ok()
                .map(|v| v * super::math::RAD_TO_DEG),
        )?,
        _ => finite(token.parse().ok())?,
    };
    if unit.is_some() {
        check_conversion(token, magnitude)?;
    }
    Ok(if negative { -magnitude } else { magnitude })
}

pub(super) fn number(
    token: &str,
    negative: bool,
    ledger: &mut ModelLedger,
) -> Result<Number, ModelError> {
    let (digits, unit) = split(token)?;
    if unit.is_none()
        && let Ok(unsigned) = digits.parse::<u64>()
    {
        if !negative {
            return Ok(unsigned.into());
        }
        if let Ok(signed) = i64::try_from(-i128::from(unsigned)) {
            return Ok(signed.into());
        }
    }
    Number::from_f64(decimal(digits, negative, unit, ledger)?)
        .ok_or_else(|| invalid("number must be finite"))
}

fn check_conversion(token: &str, magnitude: f64) -> Result<(), ModelError> {
    let significand = token
        .split_once(['e', 'E'])
        .map_or(token, |(digits, _)| digits);
    let non_zero = significand
        .bytes()
        .any(|digit| matches!(digit, b'1'..=b'9'));
    if magnitude.is_subnormal() || (non_zero && magnitude == 0.0) {
        Err(invalid("unit conversion underflows the normal float range"))
    } else {
        Ok(())
    }
}

fn shift(
    token: &str,
    places: i64,
    inches: bool,
    ledger: &mut ModelLedger,
) -> Result<f64, ModelError> {
    let (mantissa, exponent) = token.split_once(['e', 'E']).unwrap_or((token, "0"));
    let fraction_digits = mantissa
        .split_once('.')
        .map_or(0, |(_, fraction)| fraction.len());
    // The lexer already verified digit-only exponents. Saturation preserves both
    // overflow and underflow direction outside the range of a source-sized mantissa.
    let exponent: i64 = exponent.parse().unwrap_or_else(|_| {
        if exponent.starts_with('-') {
            i64::MIN
        } else {
            i64::MAX
        }
    });
    let exponent = exponent
        .saturating_sub(fraction_digits as i64)
        .saturating_sub(places);
    let capacity = mantissa
        .len()
        .checked_add(25)
        .ok_or_else(crate::budget::overflow)?;
    ledger.charge_memory(capacity)?;
    let mut digits = String::with_capacity(capacity);
    if inches {
        let mut carry = 0u16;
        for digit in mantissa.bytes().rev().filter(u8::is_ascii_digit) {
            let product = u16::from(digit - b'0') * 254 + carry;
            digits.push(char::from(b'0' + (product % 10) as u8));
            carry = product / 10;
        }
        while carry != 0 {
            digits.push(char::from(b'0' + (carry % 10) as u8));
            carry /= 10;
        }
        // ASCII digits have single-byte character widths.
        let mut bytes = digits.into_bytes();
        bytes.reverse();
        digits = String::from_utf8(bytes).expect("ASCII digits");
    } else {
        digits.extend(mantissa.chars().filter(char::is_ascii_digit));
    }
    write!(digits, "e{exponent}").expect("writing to String");
    let result = finite(digits.parse().ok());
    drop(digits);
    ledger.release_memory(capacity);
    result
}

fn finite(value: Option<f64>) -> Result<f64, ModelError> {
    value
        .filter(|value| value.is_finite())
        .ok_or_else(|| invalid("number must be finite"))
}

fn invalid(message: &str) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}
