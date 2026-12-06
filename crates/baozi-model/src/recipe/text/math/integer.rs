use super::{MathError, ceil_f64, floor_f64, round_f64};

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
