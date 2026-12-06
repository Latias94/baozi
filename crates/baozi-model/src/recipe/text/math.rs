//! Deterministic scalar arithmetic for compile-time `bzi 1` expressions.

#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "The expression evaluator is wired up in a later wave"
    )
)]

/// Pi, rounded to binary64.
pub(crate) const PI: f64 = core::f64::consts::PI;
/// Degrees per radian, with a frozen binary64 representation.
pub(crate) const RAD_TO_DEG: f64 = f64::from_bits(0x404c_a5dc_1a63_c1f8);
/// Radians per degree, with a frozen binary64 representation.
pub(crate) const DEG_TO_RAD: f64 = f64::from_bits(0x3f91_df46_a252_9d39);
const DEG_TO_RAD_HI: f64 = f64::from_bits(0x3f91_df46_a000_0000);
// The binary64 rounding of the real pi/180 minus DEG_TO_RAD_HI.
const DEG_TO_RAD_LO: f64 = f64::from_bits(0x3de2_94e9_c8ae_0ec6);

/// Arithmetic failures to be mapped to source diagnostics by the evaluator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MathError {
    /// An operand or result must be finite.
    NonFinite,
    /// A division has a zero denominator.
    DivisionByZero,
    /// An operand is outside the operation's mathematical domain.
    DomainError(&'static str),
    /// The lower clamp bound exceeds the upper bound.
    InvalidClampBounds,
    /// The result cannot fit in the destination integer type.
    IntegerOverflow,
    /// An integer would lose precision when promoted to a float.
    InexactIntToFloat,
}

fn norm_zero(value: f64) -> f64 {
    if value == 0.0 { 0.0 } else { value }
}

/// Validates a finite float and canonicalizes its zero sign.
pub(crate) fn finite(value: f64) -> Result<f64, MathError> {
    if value.is_finite() {
        Ok(norm_zero(value))
    } else {
        Err(MathError::NonFinite)
    }
}

/// Divides finite values, rejecting zero denominators and overflow.
pub(crate) fn div_f64(numerator: f64, denominator: f64) -> Result<f64, MathError> {
    let numerator = finite(numerator)?;
    let denominator = finite(denominator)?;
    if denominator == 0.0 {
        return Err(MathError::DivisionByZero);
    }
    finite(numerator / denominator)
}

fn pow2_mod_360(mut exponent: u32) -> u64 {
    let mut base = 2;
    let mut remainder = 1;
    while exponent != 0 {
        if exponent & 1 != 0 {
            remainder = (remainder * base) % 360;
        }
        base = (base * base) % 360;
        exponent >>= 1;
    }
    remainder
}

const FRACTION_MASK: u64 = (1 << 52) - 1;
const IMPLICIT_BIT: u64 = 1 << 52;
const EXPONENT_BIAS_WITH_FRACTION: i32 = 1023 + 52;

fn reduce_degrees(degrees: f64) -> Result<(u8, f64), MathError> {
    let degrees = finite(degrees)?;
    let magnitude = degrees.abs();
    if magnitude <= 45.0 {
        return Ok((0, degrees));
    }

    let (whole, fraction) = if magnitude < 9_007_199_254_740_992.0 {
        let integer = truncate(magnitude) as u64;
        (integer % 360, magnitude - integer as f64)
    } else {
        // At and above 2^53 the significand and its binary scale describe an integer.
        let (significand, power, _) = binary_parts(magnitude);
        (
            ((significand % 360) * pow2_mod_360(power as u32)) % 360,
            0.0,
        )
    };

    // Pick the nearest quadrant, breaking exact ties toward zero.
    let quadrant = (whole + 44 + u64::from(fraction != 0.0)) / 90;
    // Subtract the integer quadrant first so the fraction retains its original precision.
    let residual = (whole as f64 - (quadrant * 90) as f64) + fraction;
    let quadrant = quadrant as u8;
    if degrees < 0.0 {
        Ok(((4 - quadrant) % 4, norm_zero(-residual)))
    } else {
        Ok((quadrant % 4, residual))
    }
}

fn horner(x: f64, coefficients: &[f64]) -> f64 {
    coefficients
        .iter()
        .rev()
        .fold(0.0, |value, coefficient| coefficient + (x * value))
}

// Frozen fdlibm minimax coefficients, in ascending order of the squared argument.
const SIN: [f64; 6] = [
    f64::from_bits(0xbfc5_5555_5555_5549),
    f64::from_bits(0x3f81_1111_1110_f8a6),
    f64::from_bits(0xbf2a_01a0_19c1_61d5),
    f64::from_bits(0x3ec7_1de3_57b1_fe7d),
    f64::from_bits(0xbe5a_e5e6_8a2b_9ceb),
    f64::from_bits(0x3de5_d93a_5acf_d57c),
];

const COS: [f64; 6] = [
    f64::from_bits(0x3fa5_5555_5555_554c),
    f64::from_bits(0xbf56_c16c_16c1_5177),
    f64::from_bits(0x3efa_01a0_19cb_1590),
    f64::from_bits(0xbe92_7e4f_809c_52ad),
    f64::from_bits(0x3e21_ee9e_bdb4_b1c4),
    f64::from_bits(0xbda8_fae9_be88_38d4),
];

// Carry the rounding residual through the conversion and the forward trig kernels.
#[derive(Clone, Copy)]
struct DoubleDouble(f64, f64);

impl DoubleDouble {
    fn sum(a: f64, b: f64) -> Self {
        let hi = a + b;
        let rounded_b = hi - a;
        Self(hi, (a - (hi - rounded_b)) + (b - rounded_b))
    }

    fn product(a: f64, b: f64) -> Self {
        let hi = a * b;
        let head = |x: f64| f64::from_bits(x.to_bits() & !((1 << 27) - 1));
        let (a_hi, b_hi) = (head(a), head(b));
        let (a_lo, b_lo) = (a - a_hi, b - b_hi);
        let lo = ((((a_hi * b_hi) - hi) + (a_hi * b_lo)) + (a_lo * b_hi)) + (a_lo * b_lo);
        Self(hi, lo)
    }

    fn add(self, other: Self) -> Self {
        let Self(hi, lo) = Self::sum(self.0, other.0);
        Self::sum(hi, lo + (self.1 + other.1))
    }

    fn sub(self, other: Self) -> Self {
        self.add(Self(-other.0, -other.1))
    }

    fn mul(self, other: Self) -> Self {
        let Self(hi, lo) = Self::product(self.0, other.0);
        Self::sum(hi, lo + ((self.0 * other.1) + (self.1 * other.0)))
    }

    fn horner(self, coefficients: &[f64]) -> Self {
        coefficients
            .iter()
            .rev()
            .fold(Self(0.0, 0.0), |value, &coefficient| {
                self.mul(value).add(Self(coefficient, 0.0))
            })
    }
}

fn radians(residual: f64) -> DoubleDouble {
    let x_hi = DoubleDouble::product(residual, DEG_TO_RAD_HI);
    x_hi.add(DoubleDouble(residual * DEG_TO_RAD_LO, 0.0))
}

fn tiny_sine(residual: f64) -> f64 {
    const SCALE_UP: f64 = f64::from_bits(0x47f0_0000_0000_0000); // 2^128
    const SCALE_DOWN: f64 = f64::from_bits(0x37f0_0000_0000_0000); // 2^-128
    const TO_SUBNORMAL_UNITS: f64 = f64::from_bits(0x7b10_0000_0000_0000); // 2^(1074 - 128)
    let DoubleDouble(hi, lo) = radians(residual.abs() * SCALE_UP);
    let magnitude = if hi >= f64::MIN_POSITIVE * SCALE_UP {
        hi * SCALE_DOWN
    } else {
        // Round in units of the smallest subnormal, using the residual to resolve ties.
        let units = hi * TO_SUBNORMAL_UNITS;
        let whole = units as u64;
        let fraction = (units - whole as f64) + (lo * TO_SUBNORMAL_UNITS);
        let increment = fraction > 0.5 || (fraction == 0.5 && whole & 1 != 0);
        f64::from_bits(whole + u64::from(increment))
    };
    if residual < 0.0 {
        -magnitude
    } else {
        magnitude
    }
}

fn sin_poly(residual: f64) -> f64 {
    const TINY: f64 = f64::from_bits(0x07b0_0000_0000_0000); // 2^-900
    if residual.abs() < TINY {
        return tiny_sine(residual);
    }
    let x = radians(residual);
    let z = x.mul(x);
    x.add(x.mul(z).mul(z.horner(&SIN))).0
}

fn cos_poly(residual: f64) -> f64 {
    let x = radians(residual);
    let z = x.mul(x);
    let polynomial = z.mul(z.horner(&COS)).add(DoubleDouble(-0.5, 0.0));
    DoubleDouble(1.0, 0.0).add(z.mul(polynomial)).0
}

fn quadrant_sine(quadrant: u8, residual: f64) -> f64 {
    let sine = if quadrant & 1 == 0 {
        match residual {
            0.0 => 0.0,
            30.0 => 0.5,
            -30.0 => -0.5,
            _ => sin_poly(residual),
        }
    } else if residual == 0.0 {
        1.0
    } else {
        cos_poly(residual)
    };
    norm_zero(if quadrant >= 2 { -sine } else { sine })
}

/// Sine of a finite angle expressed in degrees.
pub(crate) fn sin_deg(degrees: f64) -> Result<f64, MathError> {
    let (quadrant, residual) = reduce_degrees(degrees)?;
    Ok(quadrant_sine(quadrant, residual))
}

/// Cosine of a finite angle expressed in degrees.
pub(crate) fn cos_deg(degrees: f64) -> Result<f64, MathError> {
    let (quadrant, residual) = reduce_degrees(degrees)?;
    Ok(quadrant_sine((quadrant + 1) % 4, residual))
}

const TAN_POLE: MathError = MathError::DomainError("tan is undefined at odd multiples of 90deg");

/// Tangent of a finite angle in degrees, with exact poles reported as errors.
pub(crate) fn tan_deg(degrees: f64) -> Result<f64, MathError> {
    let (quadrant, residual) = reduce_degrees(degrees)?;
    let odd_quadrant = quadrant & 1 != 0;
    if residual == 0.0 && odd_quadrant {
        return Err(TAN_POLE);
    }
    if residual.abs() == 45.0 {
        let tangent = residual / 45.0;
        return Ok(if odd_quadrant { -tangent } else { tangent });
    }

    let sine = quadrant_sine(quadrant, residual);
    let cosine = quadrant_sine((quadrant + 1) % 4, residual);
    if cosine == 0.0 {
        return Err(TAN_POLE);
    }
    finite(sine / cosine)
}

const ASIN_NUMERATOR: [f64; 6] = [
    f64::from_bits(0x3fc5_5555_5555_5555),
    f64::from_bits(0xbfd4_d612_03eb_6f7d),
    f64::from_bits(0x3fc9_c155_0e88_4455),
    f64::from_bits(0xbfa4_8228_b568_8f3b),
    f64::from_bits(0x3f49_efe0_7501_b288),
    f64::from_bits(0x3f02_3de1_0dfd_f709),
];

const ASIN_DENOMINATOR: [f64; 5] = [
    1.0,
    f64::from_bits(0xc003_3a27_1c8a_2d4b),
    f64::from_bits(0x4000_2ae5_9c59_8ac8),
    f64::from_bits(0xbfe6_066c_1b8d_0159),
    f64::from_bits(0x3fb3_b8c5_b12e_9282),
];

fn asin_small_deg(x: f64) -> DoubleDouble {
    const TINY: f64 = f64::from_bits(0x3e30_0000_0000_0000); // 2^-28
    if x.abs() < TINY {
        return DoubleDouble(x * RAD_TO_DEG, 0.0);
    }
    let z = x * x;
    let correction = (z * horner(z, &ASIN_NUMERATOR)) / horner(z, &ASIN_DENOMINATOR);
    DoubleDouble(x, 0.0)
        .add(DoubleDouble::product(x, correction))
        .mul(DoubleDouble(RAD_TO_DEG, 0.0))
}

fn inverse_trig_input(x: f64) -> Result<(), MathError> {
    if (-1.0..=1.0).contains(&x) {
        Ok(())
    } else {
        Err(MathError::DomainError(
            "asin/acos input must be within [-1, 1]; use clamp(x, -1, 1)",
        ))
    }
}

fn twice_half_angle(magnitude: f64) -> DoubleDouble {
    let squared = (1.0 - magnitude) * 0.5;
    let root = squared.sqrt();
    // Recover the square root's rounding residual and propagate it through arcsine.
    let DoubleDouble(hi, lo) = DoubleDouble::product(root, root);
    let root_error = ((squared - hi) - lo) / (2.0 * root);
    let correction = (root_error / (1.0 - squared).sqrt()) * RAD_TO_DEG;
    let half_angle = asin_small_deg(root).add(DoubleDouble(correction, 0.0));
    DoubleDouble(2.0 * half_angle.0, 2.0 * half_angle.1)
}

/// Arcsine in degrees for an input in `[-1, 1]`.
pub(crate) fn asin_deg(x: f64) -> Result<f64, MathError> {
    inverse_trig_input(x)?;
    let magnitude = x.abs();
    let degrees = if magnitude == 1.0 {
        90.0
    } else if magnitude == 0.5 {
        30.0
    } else if magnitude < 0.5 {
        asin_small_deg(magnitude).0
    } else {
        DoubleDouble(90.0, 0.0).sub(twice_half_angle(magnitude)).0
    };
    Ok(norm_zero(if x < 0.0 { -degrees } else { degrees }))
}

/// Arccosine in degrees for an input in `[-1, 1]`.
pub(crate) fn acos_deg(x: f64) -> Result<f64, MathError> {
    inverse_trig_input(x)?;
    Ok(match x {
        1.0 => 0.0,
        0.5 => 60.0,
        0.0 => 90.0,
        -0.5 => 120.0,
        -1.0 => 180.0,
        _ if x > 0.5 => twice_half_angle(x).0,
        _ if x < -0.5 => DoubleDouble(180.0, 0.0).sub(twice_half_angle(-x)).0,
        _ => DoubleDouble(90.0, 0.0).sub(asin_small_deg(x)).0,
    })
}

const TAN_PI_OVER_8: f64 = f64::from_bits(0x3fda_8279_99fc_ef32);
const ATAN: [f64; 11] = [
    f64::from_bits(0x3fd5_5555_5555_550d),
    f64::from_bits(0xbfc9_9999_9998_ebc4),
    f64::from_bits(0x3fc2_4924_9200_83ff),
    f64::from_bits(0xbfbc_71c6_fe23_1671),
    f64::from_bits(0x3fb7_45cd_c54c_206e),
    f64::from_bits(0xbfb3_b0f2_af74_9a6d),
    f64::from_bits(0x3fb1_0d66_a0d0_3d51),
    f64::from_bits(0xbfad_de2d_52de_fd9a),
    f64::from_bits(0x3fa9_7b4b_2476_0deb),
    f64::from_bits(0xbfa2_b444_2c6a_6c2f),
    f64::from_bits(0x3f90_ad3a_e322_da11),
];

fn atan_small_deg(x: f64) -> DoubleDouble {
    let z = x * x;
    DoubleDouble(x, 0.0)
        .sub(DoubleDouble::product(x * z, horner(z, &ATAN)))
        .mul(DoubleDouble(RAD_TO_DEG, 0.0))
}

fn atan_octant_degrees(smaller: f64, larger: f64) -> f64 {
    let z = smaller / larger;
    if z < f64::MIN_POSITIVE {
        // Widen the ratio before converting to degrees, then round back into range.
        // The tiny ratio and bounded denominator imply smaller <= 4.
        const SCALE_UP: f64 = f64::from_bits(0x43f0_0000_0000_0000); // 2^64
        const SCALE_DOWN: f64 = f64::from_bits(0x3bf0_0000_0000_0000); // 2^-64
        let scaled_ratio = (smaller * SCALE_UP) / larger;
        (scaled_ratio * RAD_TO_DEG) * SCALE_DOWN
    } else if z > TAN_PI_OVER_8 {
        // In this interval (z - 1) / (z + 1) is within the kernel's domain.
        let reduced = (z - 1.0) / (z + 1.0);
        DoubleDouble(45.0, 0.0).add(atan_small_deg(reduced)).0
    } else {
        atan_small_deg(z).0
    }
}

/// Polar angle in degrees for the finite point `(x, y)`, with canonical zero axes.
pub(crate) fn atan2_deg(y: f64, x: f64) -> Result<f64, MathError> {
    let y = finite(y)?;
    let x = finite(x)?;
    if y == 0.0 {
        return Ok(if x < 0.0 { 180.0 } else { 0.0 });
    }
    if x == 0.0 {
        return Ok(if y < 0.0 { -90.0 } else { 90.0 });
    }

    let a = y.abs();
    let b = x.abs();
    let acute = if a <= b {
        atan_octant_degrees(a, b)
    } else {
        90.0 - atan_octant_degrees(b, a)
    };
    let angle = if x < 0.0 { 180.0 - acute } else { acute };
    Ok(norm_zero(if y < 0.0 { -angle } else { angle }))
}

/// Euclidean norm of two finite values, rejecting overflow.
pub(crate) fn hypot(x: f64, y: f64) -> Result<f64, MathError> {
    let a = finite(x)?.abs();
    let b = finite(y)?.abs();
    let (larger, smaller) = if a >= b { (a, b) } else { (b, a) };
    if larger == 0.0 {
        return Ok(0.0);
    }
    let ratio = smaller / larger;
    finite(larger * (1.0 + (ratio * ratio)).sqrt())
}

/// Square root of a finite, nonnegative value.
pub(crate) fn sqrt(value: f64) -> Result<f64, MathError> {
    let value = finite(value)?;
    if value < 0.0 {
        return Err(MathError::DomainError("sqrt input must be nonnegative"));
    }
    Ok(value.sqrt())
}

/// Returns the smaller finite value with a canonical zero sign.
pub(crate) fn min_f64(a: f64, b: f64) -> Result<f64, MathError> {
    let (a, b) = (finite(a)?, finite(b)?);
    Ok(if a <= b { a } else { b })
}

/// Returns the larger finite value with a canonical zero sign.
pub(crate) fn max_f64(a: f64, b: f64) -> Result<f64, MathError> {
    let (a, b) = (finite(a)?, finite(b)?);
    Ok(if a >= b { a } else { b })
}

fn truncate(value: f64) -> f64 {
    let bits = value.to_bits();
    let fractional_bits = EXPONENT_BIAS_WITH_FRACTION - ((bits >> 52) & 0x7ff) as i32;
    match fractional_bits {
        ..=0 => value,
        1..=52 => f64::from_bits(bits & !((1 << fractional_bits) - 1)),
        _ => 0.0,
    }
}

/// Discards the fractional bits of a finite value, rounding toward zero.
pub(crate) fn trunc_f64(value: f64) -> Result<f64, MathError> {
    Ok(truncate(finite(value)?))
}

/// Rounds a finite value toward negative infinity.
pub(crate) fn floor_f64(value: f64) -> Result<f64, MathError> {
    let whole = trunc_f64(value)?;
    Ok(if value < whole { whole - 1.0 } else { whole })
}

/// Rounds a finite value toward positive infinity.
pub(crate) fn ceil_f64(value: f64) -> Result<f64, MathError> {
    let whole = trunc_f64(value)?;
    Ok(if value > whole { whole + 1.0 } else { whole })
}

/// Rounds a finite value to the nearest integer, with ties away from zero.
pub(crate) fn round_f64(value: f64) -> Result<f64, MathError> {
    let whole = trunc_f64(value)?;
    let fraction = value - whole;
    Ok(if fraction >= 0.5 {
        whole + 1.0
    } else if fraction <= -0.5 {
        whole - 1.0
    } else {
        whole
    })
}

fn bound<T: PartialOrd>(value: T, lo: T, hi: T) -> T {
    if value < lo {
        lo
    } else if value > hi {
        hi
    } else {
        value
    }
}

/// Limits a finite float to the closed interval with finite endpoints `lo` and `hi`.
pub(crate) fn clamp_f64(value: f64, lo: f64, hi: f64) -> Result<f64, MathError> {
    if lo <= hi {
        Ok(bound(finite(value)?, finite(lo)?, finite(hi)?))
    } else {
        Err(MathError::InvalidClampBounds)
    }
}

/// Limits a signed integer to the closed interval `lo..=hi`.
pub(crate) fn clamp_i64(value: i64, lo: i64, hi: i64) -> Result<i64, MathError> {
    if lo > hi {
        return Err(MathError::InvalidClampBounds);
    }
    Ok(bound(value, lo, hi))
}

/// Limits an unsigned integer to the closed interval `lo..=hi`.
pub(crate) fn clamp_u64(value: u64, lo: u64, hi: u64) -> Result<u64, MathError> {
    if lo > hi {
        return Err(MathError::InvalidClampBounds);
    }
    Ok(bound(value, lo, hi))
}

/// Compares finite values using a finite, nonnegative absolute tolerance.
pub(crate) fn approx_eq(a: f64, b: f64, tolerance: f64) -> Result<bool, MathError> {
    if !a.is_finite() || !b.is_finite() || !tolerance.is_finite() || tolerance < 0.0 {
        return Err(MathError::DomainError(
            "approx_eq requires finite inputs and a nonnegative tolerance",
        ));
    }
    Ok((a - b).abs() <= tolerance)
}

/// Interpolates or extrapolates between finite endpoints, rounding the result to binary64.
pub(crate) fn lerp(a: f64, b: f64, t: f64) -> Result<f64, MathError> {
    let a = finite(a)?;
    let b = finite(b)?;
    let t = finite(t)?;
    if t == 0.0 || a == b {
        return Ok(a);
    }
    if t == 1.0 {
        return Ok(b);
    }

    // Accumulate a + b*t - a*t as exact binary integers. A product can occupy
    // bits at powers -2148 through 2047. There is room for the sum and its sign.
    let (a_significand, a_power, a_negative) = binary_parts(a);
    let (b_significand, b_power, b_negative) = binary_parts(b);
    let (t_significand, t_power, t_negative) = binary_parts(t);
    let t_significand = u128::from(t_significand);
    let mut words = [0; LERP_WORDS];
    add_lerp_term(&mut words, u128::from(a_significand), a_power, a_negative);
    add_lerp_term(
        &mut words,
        u128::from(b_significand) * t_significand,
        b_power + t_power,
        b_negative != t_negative,
    );
    add_lerp_term(
        &mut words,
        u128::from(a_significand) * t_significand,
        a_power + t_power,
        a_negative == t_negative,
    );
    round_lerp_sum(words)
}

const MIN_FLOAT_POWER: i32 = -1074;
const LERP_BASE_POWER: i32 = 2 * MIN_FLOAT_POWER;
const LERP_WORDS: usize = 66;

// Returns the exact finite magnitude as significand * 2^power, with its sign separate.
fn binary_parts(value: f64) -> (u64, i32, bool) {
    let bits = value.to_bits();
    let exponent = ((bits >> 52) & 0x7ff) as i32;
    let fraction = bits & FRACTION_MASK;
    if exponent == 0 {
        (fraction, MIN_FLOAT_POWER, bits >> 63 != 0)
    } else {
        (
            fraction | IMPLICIT_BIT,
            exponent - EXPONENT_BIAS_WITH_FRACTION,
            bits >> 63 != 0,
        )
    }
}

fn add_lerp_term(words: &mut [u64; LERP_WORDS], significand: u128, power: i32, negative: bool) {
    let bit = (power - LERP_BASE_POWER) as usize;
    let shift = (bit % 64) as u32;
    let shifted = significand << shift;
    let term = [
        shifted as u64,
        (shifted >> 64) as u64,
        significand.checked_shr(128 - shift).unwrap_or(0) as u64,
    ];
    let sign = if negative { -1 } else { 1 };
    let mut carry = 0;
    for (index, word) in words.iter_mut().skip(bit / 64).enumerate() {
        let part = i128::from(term.get(index).copied().unwrap_or(0));
        let sum = i128::from(*word) + (sign * part) + carry;
        *word = sum as u64;
        carry = sum >> 64;
        if index >= 2 && carry == 0 {
            break;
        }
    }
}

fn round_lerp_sum(mut words: [u64; LERP_WORDS]) -> Result<f64, MathError> {
    let negative = words.last().is_some_and(|word| word >> 63 != 0);
    if negative {
        let mut carry = 0;
        for word in &mut words {
            let difference = carry - i128::from(*word);
            *word = difference as u64;
            carry = difference >> 64;
        }
    }

    let Some((index, highest)) = words.iter().enumerate().rfind(|(_, word)| **word != 0) else {
        return Ok(0.0);
    };
    let top = index * 64 + 63 - highest.leading_zeros() as usize;
    if top > (1023 - LERP_BASE_POWER) as usize {
        return Err(MathError::NonFinite);
    }
    let min_shift = (MIN_FLOAT_POWER - LERP_BASE_POWER) as usize;
    let shift = core::cmp::max(top.saturating_sub(52), min_shift);
    let index = shift / 64;
    let word = |index| words.get(index).copied().unwrap_or(0);
    let pair = u128::from(word(index)) | (u128::from(word(index + 1)) << 64);
    let mut significand = (pair >> (shift % 64)) as u64;

    // Round towards the nearest representable result, with ties to even.
    let half_index = (shift - 1) / 64;
    let half_bit = 1 << ((shift - 1) % 64);
    let halfway = word(half_index) & half_bit != 0;
    let has_tail = word(half_index) & (half_bit - 1) != 0
        || words.iter().take(half_index).any(|&word| word != 0);
    significand += u64::from(halfway && (has_tail || significand & 1 != 0));

    // Adding the significand also encodes the hidden bit and any rounding carry.
    let magnitude = (((shift - min_shift) as u64) << 52) + significand;
    let sign = u64::from(negative) << 63;
    finite(f64::from_bits(sign | magnitude))
}

/// Promotes a signed integer only if the float preserves its exact value.
pub(crate) fn exact_i64_to_f64(value: i64) -> Result<f64, MathError> {
    let promoted = value as f64;
    if promoted as i128 == i128::from(value) {
        Ok(promoted)
    } else {
        Err(MathError::InexactIntToFloat)
    }
}

/// Promotes an unsigned integer only if the float preserves its exact value.
pub(crate) fn exact_u64_to_f64(value: u64) -> Result<f64, MathError> {
    let promoted = value as f64;
    if promoted as u128 == u128::from(value) {
        Ok(promoted)
    } else {
        Err(MathError::InexactIntToFloat)
    }
}

fn rounded_to_i64(rounded: f64) -> Result<i64, MathError> {
    if (i64::MIN as f64..-(i64::MIN as f64)).contains(&rounded) {
        Ok(rounded as i64)
    } else {
        Err(MathError::IntegerOverflow)
    }
}

/// Rounds a finite scalar down to an `i64`, checking the result's range.
pub(crate) fn floor_i64(value: f64) -> Result<i64, MathError> {
    rounded_to_i64(floor_f64(value)?)
}

/// Rounds a finite scalar up to an `i64`, checking the result's range.
pub(crate) fn ceil_i64(value: f64) -> Result<i64, MathError> {
    rounded_to_i64(ceil_f64(value)?)
}

/// Rounds a finite scalar to an `i64`, with ties away from zero.
pub(crate) fn round_i64(value: f64) -> Result<i64, MathError> {
    rounded_to_i64(round_f64(value)?)
}

fn checked_integer<T>(value: Option<T>) -> Result<T, MathError> {
    value.ok_or(MathError::IntegerOverflow)
}

/// Adds signed integers with overflow checking.
pub(crate) fn checked_add_i64(a: i64, b: i64) -> Result<i64, MathError> {
    checked_integer(a.checked_add(b))
}

/// Subtracts signed integers with overflow checking.
pub(crate) fn checked_sub_i64(a: i64, b: i64) -> Result<i64, MathError> {
    checked_integer(a.checked_sub(b))
}

/// Multiplies signed integers with overflow checking.
pub(crate) fn checked_mul_i64(a: i64, b: i64) -> Result<i64, MathError> {
    checked_integer(a.checked_mul(b))
}

/// Negates a signed integer with overflow checking.
pub(crate) fn checked_neg_i64(value: i64) -> Result<i64, MathError> {
    checked_integer(value.checked_neg())
}

/// Takes the absolute value of a signed integer with overflow checking.
pub(crate) fn checked_abs_i64(value: i64) -> Result<i64, MathError> {
    checked_integer(value.checked_abs())
}

/// Adds unsigned integers with overflow checking.
pub(crate) fn checked_add_u64(a: u64, b: u64) -> Result<u64, MathError> {
    checked_integer(a.checked_add(b))
}

/// Subtracts unsigned integers with overflow checking.
pub(crate) fn checked_sub_u64(a: u64, b: u64) -> Result<u64, MathError> {
    checked_integer(a.checked_sub(b))
}

/// Multiplies unsigned integers with overflow checking.
pub(crate) fn checked_mul_u64(a: u64, b: u64) -> Result<u64, MathError> {
    checked_integer(a.checked_mul(b))
}

/// Negates an unsigned integer, reporting overflow for nonzero values.
pub(crate) fn checked_neg_u64(value: u64) -> Result<u64, MathError> {
    checked_integer(value.checked_neg())
}

#[cfg(test)]
mod tests;
