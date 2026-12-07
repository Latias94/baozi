use std::fmt::Write;

use serde_json::Number;

use crate::budget::ModelLedger;
use crate::error::{ModelError, ModelErrorKind};

use super::sugar::Dimension;

#[derive(Clone, Copy)]
pub(super) enum Unit {
    Millimeters,
    Centimeters,
    Meters,
    Inches,
    Degrees,
    Radians,
}

impl Unit {
    pub(super) fn dimension(self) -> Dimension {
        match self {
            Self::Degrees | Self::Radians => Dimension::Angle,
            _ => Dimension::Length,
        }
    }
}

pub(super) fn split(token: &str) -> Result<(&str, Option<Unit>), ModelError> {
    let mantissa_and_exponent = token.trim_end_matches(|ch: char| ch.is_ascii_alphabetic());
    let unit = match &token[mantissa_and_exponent.len()..] {
        "" => None,
        "mm" => Some(Unit::Millimeters),
        "cm" => Some(Unit::Centimeters),
        "m" => Some(Unit::Meters),
        "in" => Some(Unit::Inches),
        "deg" => Some(Unit::Degrees),
        "rad" => Some(Unit::Radians),
        "g" | "kg" => return Err(invalid("mass unit suffix requires a mass field")),
        _ => return Err(invalid("unknown numeric unit suffix")),
    };
    Ok((mantissa_and_exponent, unit))
}

pub(super) fn check(unit: Unit, expected: Dimension) -> Result<(), ModelError> {
    if unit.dimension() == expected {
        Ok(())
    } else {
        Err(invalid(match expected {
            Dimension::Length => "field requires a length suffix",
            Dimension::Angle => "field requires an angle suffix",
            Dimension::Other => "field does not accept a physical unit suffix",
        }))
    }
}

pub(super) fn decimal(
    token: &str,
    negative: bool,
    unit: Option<Unit>,
    ledger: &mut ModelLedger,
) -> Result<f64, ModelError> {
    let magnitude = match unit {
        Some(Unit::Millimeters) => shift(token, 3, false, ledger)?,
        Some(Unit::Centimeters) => shift(token, 2, false, ledger)?,
        Some(Unit::Inches) => shift(token, 4, true, ledger)?,
        Some(Unit::Radians) => finite(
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

// Recipe mass fields store kilograms. Their suffixes are scoped to those
// fields because natural expressions track length and angle dimensions only.
pub(super) fn mass_number(
    token: &str,
    negative: bool,
    ledger: &mut ModelLedger,
) -> Option<Result<Number, ModelError>> {
    let digits = token.trim_end_matches(|ch: char| ch.is_ascii_alphabetic());
    let magnitude = match &token[digits.len()..] {
        "g" => shift(digits, 3, false, ledger),
        "kg" => finite(digits.parse().ok()),
        _ => return None,
    };
    Some(magnitude.and_then(|value| {
        check_conversion(digits, value)?;
        let value = if negative { -value } else { value };
        Number::from_f64(value).ok_or_else(|| invalid("mass must be finite"))
    }))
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
