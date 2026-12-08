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
    SquareMillimeters,
    SquareCentimeters,
    SquareMeters,
    CubicMillimeters,
    CubicCentimeters,
    CubicMeters,
    Pascals,
    Kilopascals,
    Megapascals,
    KilogramSquareMeters,
    GramSquareMillimeters,
    NewtonsPerMeter,
    NewtonsPerMillimeter,
    NewtonSeconds,
    NewtonSecondsPerMeter,
    NewtonMetersPerRadian,
    NewtonMetersPerDegree,
    NewtonMeterSeconds,
    NewtonMeterSecondsPerRadian,
    NewtonMeterSecondsPerDegree,
    Watts,
    Joules,
    MetersPerSecondSquared,
    RadiansPerSecondSquared,
    DegreesPerSecondSquared,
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
            Self::SquareMillimeters | Self::SquareCentimeters | Self::SquareMeters => Dim::AREA,
            Self::CubicMillimeters | Self::CubicCentimeters | Self::CubicMeters => Dim::VOLUME,
            Self::Pascals | Self::Kilopascals | Self::Megapascals => Dim::PRESSURE,
            Self::KilogramSquareMeters | Self::GramSquareMillimeters => Dim::INERTIA,
            Self::NewtonsPerMeter | Self::NewtonsPerMillimeter => Dim::STIFFNESS,
            Self::NewtonSeconds => Dim::FORCE_TIMES_TIME,
            Self::NewtonSecondsPerMeter => Dim::DAMPING,
            Self::NewtonMetersPerRadian | Self::NewtonMetersPerDegree => Dim::ROTATIONAL_STIFFNESS,
            Self::NewtonMeterSeconds => Dim::TORQUE_TIMES_TIME,
            Self::NewtonMeterSecondsPerRadian | Self::NewtonMeterSecondsPerDegree => {
                Dim::ROTATIONAL_DAMPING
            }
            Self::Watts => Dim::POWER,
            Self::Joules => Dim::TORQUE,
            Self::MetersPerSecondSquared => Dim::ACCELERATION,
            Self::RadiansPerSecondSquared | Self::DegreesPerSecondSquared => {
                Dim::ANGULAR_ACCELERATION
            }
        }
    }
}

// More specific suffixes precede their shorter spellings. In particular, an
// operator can be part of a numeric suffix or can start the next expression.
const SUFFIXES: &[(&str, Unit)] = &[
    ("kg/m3", Unit::KilogramsPerCubicMeter),
    ("g/cm3", Unit::GramsPerCubicCentimeter),
    ("kg_m3", Unit::KilogramsPerCubicMeter),
    ("g_cm3", Unit::GramsPerCubicCentimeter),
    ("m/s2", Unit::MetersPerSecondSquared),
    ("rad/s2", Unit::RadiansPerSecondSquared),
    ("deg/s2", Unit::DegreesPerSecondSquared),
    ("m/s", Unit::MetersPerSecond),
    ("mm/s", Unit::MillimetersPerSecond),
    ("rad/s", Unit::RadiansPerSecond),
    ("deg/s", Unit::DegreesPerSecond),
    ("kg*m2", Unit::KilogramSquareMeters),
    ("kg_m2", Unit::KilogramSquareMeters),
    ("g*mm2", Unit::GramSquareMillimeters),
    ("g_mm2", Unit::GramSquareMillimeters),
    ("N/m", Unit::NewtonsPerMeter),
    ("N/mm", Unit::NewtonsPerMillimeter),
    ("Ns/m", Unit::NewtonSecondsPerMeter),
    ("Nm/rad", Unit::NewtonMetersPerRadian),
    ("Nm/deg", Unit::NewtonMetersPerDegree),
    ("Nms/rad", Unit::NewtonMeterSecondsPerRadian),
    ("Nms/deg", Unit::NewtonMeterSecondsPerDegree),
    ("mm2", Unit::SquareMillimeters),
    ("cm2", Unit::SquareCentimeters),
    ("m2", Unit::SquareMeters),
    ("mm3", Unit::CubicMillimeters),
    ("cm3", Unit::CubicCentimeters),
    ("m3", Unit::CubicMeters),
    ("Pa", Unit::Pascals),
    ("kPa", Unit::Kilopascals),
    ("MPa", Unit::Megapascals),
    ("W", Unit::Watts),
    ("J", Unit::Joules),
    ("mm", Unit::Millimeters),
    ("cm", Unit::Centimeters),
    ("m", Unit::Meters),
    ("in", Unit::Inches),
    ("deg", Unit::Degrees),
    ("rad", Unit::Radians),
    ("g", Unit::Grams),
    ("kg", Unit::Kilograms),
    ("s", Unit::Seconds),
    ("ms", Unit::Milliseconds),
    ("N", Unit::Newtons),
    ("Nm", Unit::NewtonMeters),
    ("Ns", Unit::NewtonSeconds),
    ("Nms", Unit::NewtonMeterSeconds),
];

pub(super) fn suffix_prefix(rest: &str) -> Option<usize> {
    SUFFIXES.iter().find_map(|&(suffix, _)| {
        let tail = rest.strip_prefix(suffix)?;
        (!tail
            .bytes()
            .next()
            .is_some_and(super::lexer::ident_continue))
        .then_some(suffix.len())
    })
}

pub(super) fn named(suffix: &str) -> Option<Unit> {
    SUFFIXES
        .iter()
        .find_map(|&(name, unit)| (name == suffix).then_some(unit))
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
        suffix => Some(named(suffix).ok_or_else(|| invalid("unknown numeric unit suffix"))?),
    };
    Ok((&token[..end], unit))
}

pub(super) fn check(unit: Unit, expected: Dimension) -> Result<(), ModelError> {
    check_dim(
        unit,
        match expected {
            Dimension::Length => Dim::LENGTH,
            Dimension::Angle => Dim::ANGLE,
            Dimension::Other => Dim::FLOAT,
        },
    )
}

pub(super) fn check_dim(unit: Unit, expected: Dim) -> Result<(), ModelError> {
    if unit.dim() == expected {
        Ok(())
    } else if unit.dim() == Dim::MASS {
        Err(invalid("mass unit suffix requires a mass field"))
    } else {
        match expected {
            Dim::LENGTH => Err(invalid("field requires a length suffix")),
            Dim::ANGLE => Err(invalid("field requires an angle suffix")),
            Dim::AREA => Err(invalid("field requires an area suffix")),
            Dim::FLOAT => Err(invalid("field does not accept a physical unit suffix")),
            _ => Err(ModelError::new(
                ModelErrorKind::InvalidRecipe,
                format!("expected {expected}, found {}", unit.dim()),
            )),
        }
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
        Some(Unit::SquareCentimeters) => shift(token, 4, false, ledger)?,
        Some(Unit::SquareMillimeters | Unit::CubicCentimeters) => shift(token, 6, false, ledger)?,
        Some(Unit::CubicMillimeters | Unit::GramSquareMillimeters) => {
            shift(token, 9, false, ledger)?
        }
        Some(Unit::GramsPerCubicCentimeter | Unit::Kilopascals | Unit::NewtonsPerMillimeter) => {
            shift(token, -3, false, ledger)?
        }
        Some(Unit::Megapascals) => shift(token, -6, false, ledger)?,
        Some(Unit::Radians | Unit::RadiansPerSecond | Unit::RadiansPerSecondSquared) => {
            scaled(token, super::math::RAD_TO_DEG)?
        }
        Some(Unit::NewtonMetersPerRadian | Unit::NewtonMeterSecondsPerRadian) => {
            scaled(token, super::math::DEG_TO_RAD)?
        }
        _ => finite(token.parse().ok())?,
    };
    if unit.is_some() {
        check_conversion(token, magnitude)?;
    }
    Ok(if negative { -magnitude } else { magnitude })
}

fn scaled(token: &str, factor: f64) -> Result<f64, ModelError> {
    finite(token.parse::<f64>().ok().map(|value| value * factor))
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

// A literal written in the destination unit can avoid both degree conversions.
pub(super) fn si_radian_literal(
    digits: &str,
    negative: bool,
    unit: Unit,
) -> Result<Option<Number>, ModelError> {
    if !matches!(
        unit,
        Unit::RadiansPerSecond | Unit::NewtonMetersPerRadian | Unit::NewtonMeterSecondsPerRadian
    ) {
        return Ok(None);
    }
    let magnitude = finite(digits.parse().ok())?;
    check_conversion(digits, magnitude)?;
    Ok(Number::from_f64(if negative {
        -magnitude
    } else {
        magnitude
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
