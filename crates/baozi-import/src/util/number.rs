//! Decimal number parsing for already-delimited text tokens.
//!
//! The float shortcut is Clinger's exact-operands case. An exactly representable
//! integer is scaled by an exactly representable power of ten using one operation
//! in the destination precision. Since `10^n = 2^n * 5^n`, the powers are exact
//! through `10^10` for `f32` and `10^22` for `f64`.
//!
//! A wider short decimal may still be rounded to `f32` via `f64`. Every `f32`
//! midpoint in this fast path's normal range is exactly representable in
//! `f64`, so the first rounding cannot cross it. An intermediate that lands
//! on a midpoint is instead rounded directly to the requested precision.
//!
//! The wider integer path only handles up to 19 significand digits and
//! effective exponents from -27 to 19. A nonnegative power gives an exact
//! `u128` product. For a negative power, a cached fixed-point reciprocal bounds
//! the exact number between two dyadic products. A result is accepted only if
//! both bounds round to the same IEEE value.
//!
//! Other inputs go to `str::parse`, which already provides Eisel–Lemire and its
//! fallback. This also preserves standard errors and special values. On x86
//! without SSE2, the standard parser handles x87 excess precision for us.

use std::num::{ParseFloatError, ParseIntError};

const POW10_F32: [f32; 11] = [1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10];

const POW10_F64: [f64; 23] = [
    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16,
    1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
];

const SIGNIFICAND_DIGITS: usize = 19;
const SHORT_TOKEN_BYTES: usize = 15;
const POSITIVE_POWERS: [u64; 20] = {
    let mut result = [1; 20];
    let mut index = 1;
    while index < result.len() {
        result[index] = 10 * result[index - 1];
        index += 1;
    }
    result
};

/// `10^-n = 5^-n * 2^-n`. Normalizing the reciprocal of `5^n` gives a
/// 64-bit lower bound using a numerator that fits in `u128` through `n = 27`.
/// The next integer in the same scale gives the upper bound.
const RECIPROCALS: [(u64, i32); 27] = {
    let mut result = [(0, 0); 27];
    let mut divisor = 1u64;
    let mut index = 0;
    while index < result.len() {
        divisor *= 5;
        let shift = 64 + divisor.ilog2();
        let significand = ((1u128 << shift) / divisor as u128) as u64;
        result[index] = (significand, -(shift as i32 + index as i32 + 1));
        index += 1;
    }
    result
};

/// Parses an `f32` with the same syntax and rounding as [`str::parse`].
#[inline]
pub fn parse_f32(text: &str) -> Result<f32, ParseFloatError> {
    if !cfg!(all(target_arch = "x86", not(target_feature = "sse2"))) {
        let (negative, bytes) = sign(text.as_bytes());
        if let Some((mantissa, exponent)) = short_decimal(bytes)
            && let Some(value) = clinger_f32(mantissa, exponent)
        {
            return Ok(if negative { -value } else { value });
        }
        return wide_f32(text, negative, bytes);
    }
    text.parse()
}

/// Parses an `f64` with the same syntax and rounding as [`str::parse`].
#[inline]
pub fn parse_f64(text: &str) -> Result<f64, ParseFloatError> {
    if !cfg!(all(target_arch = "x86", not(target_feature = "sse2"))) {
        let (negative, bytes) = sign(text.as_bytes());
        if let Some((mantissa, exponent)) = short_decimal(bytes)
            && let Some(value) = clinger_f64(mantissa, exponent)
        {
            return Ok(if negative { -value } else { value });
        }
        return wide_f64(text, negative, bytes);
    }
    text.parse()
}

/// Parses a decimal `i64` with the same syntax and errors as [`str::parse`].
#[inline]
pub fn parse_i64(text: &str) -> Result<i64, ParseIntError> {
    let (negative, bytes) = sign(text.as_bytes());
    if let Some(magnitude) = unsigned(bytes)
        && let Ok(value) = i64::try_from(magnitude)
    {
        return Ok(if negative { -value } else { value });
    }
    text.parse()
}

/// Parses a decimal `u64` with the same syntax and errors as [`str::parse`].
#[inline]
pub fn parse_u64(text: &str) -> Result<u64, ParseIntError> {
    if text.len() <= 16 {
        return text.parse();
    }
    let bytes = text.as_bytes();
    let bytes = match bytes {
        [b'+', rest @ ..] => rest,
        _ => bytes,
    };
    if let Some(value) = unsigned(bytes) {
        return Ok(value);
    }
    text.parse()
}

#[inline]
fn short_decimal(bytes: &[u8]) -> Option<(u64, i32)> {
    if bytes.len() > SHORT_TOKEN_BYTES {
        return None;
    }
    decimal::<false>(bytes)
}

#[inline]
fn clinger_f32(mantissa: u64, exponent: i32) -> Option<f32> {
    if exponent == 0 {
        return Some(mantissa as f32);
    }
    if mantissa <= 1 << f32::MANTISSA_DIGITS
        && let Some(&scale) = POW10_F32.get(exponent.unsigned_abs() as usize)
    {
        let value = mantissa as f32;
        return Some(if exponent < 0 {
            value / scale
        } else {
            value * scale
        });
    }
    let value = clinger_f64(mantissa, exponent)?;
    (!is_f32_midpoint(value)).then_some(value as f32)
}

/// The short token limit guarantees that the significand is below `2^53`.
#[inline]
fn clinger_f64(mantissa: u64, exponent: i32) -> Option<f64> {
    let value = mantissa as f64;
    if exponent == 0 {
        return Some(value);
    }
    let &scale = POW10_F64.get(exponent.unsigned_abs() as usize)?;
    Some(if exponent < 0 {
        value / scale
    } else {
        value * scale
    })
}

/// The scaled value is zero or in `[1e-22, 1e37]`, within normal `f32`.
#[inline]
fn is_f32_midpoint(value: f64) -> bool {
    const EXTRA_BITS: u32 = f64::MANTISSA_DIGITS - f32::MANTISSA_DIGITS;
    value.to_bits() & ((1 << EXTRA_BITS) - 1) == 1 << (EXTRA_BITS - 1)
}

#[inline(never)]
fn wide_f32(text: &str, negative: bool, bytes: &[u8]) -> Result<f32, ParseFloatError> {
    if let Some(bits) = wide_bits::<{ f32::MANTISSA_DIGITS }, 127>(bytes) {
        let value = f32::from_bits(bits as u32);
        return Ok(if negative { -value } else { value });
    }
    text.parse()
}

#[inline(never)]
fn wide_f64(text: &str, negative: bool, bytes: &[u8]) -> Result<f64, ParseFloatError> {
    if let Some(bits) = wide_bits::<{ f64::MANTISSA_DIGITS }, 1023>(bytes) {
        let value = f64::from_bits(bits);
        return Ok(if negative { -value } else { value });
    }
    text.parse()
}

#[inline]
fn wide_bits<const PRECISION: u32, const BIAS: i32>(bytes: &[u8]) -> Option<u64> {
    const DOT_AND_EXPONENT: usize = 5;
    if !(SHORT_TOKEN_BYTES + 1..=SIGNIFICAND_DIGITS + DOT_AND_EXPONENT).contains(&bytes.len()) {
        return None;
    }
    let (mantissa, exponent) = decimal::<true>(bytes)?;
    let mantissa = u128::from(mantissa);
    if exponent >= 0 {
        let scale = u128::from(*POSITIVE_POWERS.get(exponent as usize)?);
        let exact = mantissa * scale;
        return rounded_bits::<PRECISION, BIAS>(exact, exact, 0);
    }
    let &(reciprocal, power) = RECIPROCALS.get(exponent.unsigned_abs() as usize - 1)?;
    let lower = mantissa * u128::from(reciprocal);
    let upper = lower + mantissa;
    rounded_bits::<PRECISION, BIAS>(lower, upper, power)
}

/// Rounds both dyadic endpoints at the lower endpoint's binary exponent. If
/// the interval crosses a power of two, the lower grid is finer above it.
/// Agreement on that finer grid at the power of two is still sufficient.
/// Nonzero endpoints are near `[1e-27, 1e38]`, normal in both float types.
#[inline]
fn rounded_bits<const PRECISION: u32, const BIAS: i32>(
    lower: u128,
    upper: u128,
    power: i32,
) -> Option<u64> {
    if lower == 0 {
        return Some(0);
    }
    let width = u128::BITS - lower.leading_zeros();
    let mut exponent = power + width as i32 - 1;
    let significand = if width > PRECISION {
        let shift = width - PRECISION;
        let bias = (1u128 << (shift - 1)) - 1;
        let round = |endpoint| {
            let odd = (endpoint >> shift) & 1;
            ((endpoint + bias + odd) >> shift) as u64
        };
        let rounded = round(lower);
        if upper != lower && round(upper) != rounded {
            return None;
        }
        rounded
    } else {
        (lower as u64) << (PRECISION - width)
    };
    exponent += i32::from(significand == 1 << PRECISION);
    let fraction_bits = PRECISION - 1;
    Some((((exponent + BIAS) as u64) << fraction_bits) | (significand & ((1 << fraction_bits) - 1)))
}

#[inline]
fn sign(bytes: &[u8]) -> (bool, &[u8]) {
    match bytes {
        [b'-', rest @ ..] => (true, rest),
        [b'+', rest @ ..] => (false, rest),
        _ => (false, bytes),
    }
}

#[inline]
fn digits(mut bytes: &[u8], mut magnitude: u64) -> (u64, &[u8]) {
    while let Some((&byte, rest)) = bytes.split_first() {
        let digit = byte.wrapping_sub(b'0');
        if digit > 9 {
            break;
        }
        magnitude = 10 * magnitude + u64::from(digit);
        bytes = rest;
    }
    (magnitude, bytes)
}

#[inline]
fn unsigned(bytes: &[u8]) -> Option<u64> {
    if bytes.is_empty() || bytes.len() > SIGNIFICAND_DIGITS {
        return None;
    }
    let (pairs, tail) = bytes.as_chunks::<2>();
    let mut magnitude = 0;
    for &[tens, ones] in pairs {
        let tens = tens.wrapping_sub(b'0');
        let ones = ones.wrapping_sub(b'0');
        if (tens > 9) | (ones > 9) {
            return None;
        }
        magnitude = 100 * magnitude + u64::from(10 * tens + ones);
    }
    if let &[byte] = tail {
        let digit = byte.wrapping_sub(b'0');
        if digit > 9 {
            return None;
        }
        magnitude = 10 * magnitude + u64::from(digit);
    }
    Some(magnitude)
}

#[inline]
fn decimal<const BOUNDED: bool>(bytes: &[u8]) -> Option<(u64, i32)> {
    if bytes.is_empty() {
        return None;
    }
    let (mut magnitude, mut rest) = if BOUNDED {
        bounded_digits(bytes, 0, SIGNIFICAND_DIGITS)
    } else {
        digits(bytes, 0)
    };
    let integral = bytes.len() - rest.len();
    let mut power = 0;
    if let [b'.', fraction @ ..] = rest {
        (magnitude, rest) = if BOUNDED {
            bounded_digits(fraction, magnitude, SIGNIFICAND_DIGITS - integral)
        } else {
            digits(fraction, magnitude)
        };
        let places = fraction.len() - rest.len();
        if integral == 0 && places == 0 {
            return None;
        }
        power -= places as i32;
    } else if integral == 0 {
        return None;
    }
    if let [b'e' | b'E', exponent @ ..] = rest {
        let (negative, exponent) = sign(exponent);
        if exponent.is_empty() || exponent.len() > 2 {
            return None;
        }
        let (magnitude, tail) = digits(exponent, 0);
        power += if negative {
            -(magnitude as i32)
        } else {
            magnitude as i32
        };
        rest = tail;
    }
    rest.is_empty().then_some((magnitude, power))
}

#[inline]
fn bounded_digits(bytes: &[u8], mut magnitude: u64, limit: usize) -> (u64, &[u8]) {
    let end = bytes.len().min(limit);
    let mut window = &bytes[..end];
    while let Some((head, tail)) = window.split_first_chunk::<8>() {
        let Some(block) = eight_digits(*head) else {
            break;
        };
        magnitude = magnitude * 100_000_000 + block;
        window = tail;
    }
    let (magnitude, tail) = digits(window, magnitude);
    (magnitude, &bytes[end - tail.len()..])
}

/// Checks each byte's `0..=9` range, then reduces the eight digits in pairs.
/// A borrow or carry cannot hide the first invalid byte, since all preceding
/// valid digits fit in their lanes after both the subtraction and addition.
#[inline]
fn eight_digits(bytes: [u8; 8]) -> Option<u64> {
    let digits = u64::from_le_bytes(bytes).wrapping_sub(0x3030_3030_3030_3030);
    if (digits | digits.wrapping_add(0x7676_7676_7676_7676)) & 0x8080_8080_8080_8080 != 0 {
        return None;
    }
    let pairs = digits.wrapping_mul(10).wrapping_add(digits >> 8) & 0x00ff_00ff_00ff_00ff;
    let quads = pairs.wrapping_mul(100).wrapping_add(pairs >> 16) & 0x0000_ffff_0000_ffff;
    Some(u64::from(quads as u32) * 10_000 + (quads >> 32))
}
