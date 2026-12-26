use serde::{Deserialize, Deserializer, de};
use serde_json::value::RawValue;

const EXPECTED_INTEGER: &str = "expected a nonnegative glTF integer";
#[cfg(feature = "vrm")]
const EXPECTED_SIGNED_INTEGER: &str = "expected a glTF integer";
const OUT_OF_RANGE: &str = "glTF integer out of range";

pub(crate) struct Integer<T>(pub(crate) T);
#[cfg(feature = "vrm")]
pub(crate) struct SignedInteger<T>(pub(crate) T);

impl<'de, T: TryFrom<u64>> Deserialize<'de> for Integer<T> {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        let token = <&RawValue>::deserialize(input)?;
        let value = parse(token.get()).map_err(de::Error::custom)?;
        T::try_from(value)
            .map(Self)
            .map_err(|_| de::Error::custom(OUT_OF_RANGE))
    }
}

#[cfg(feature = "vrm")]
impl<'de, T: TryFrom<i64>> Deserialize<'de> for SignedInteger<T> {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        let token = <&RawValue>::deserialize(input)?;
        let value = parse_signed(token.get()).map_err(de::Error::custom)?;
        T::try_from(value)
            .map(Self)
            .map_err(|_| de::Error::custom(OUT_OF_RANGE))
    }
}

#[cfg(feature = "vrm")]
pub(crate) fn optional_signed<'de, D: Deserializer<'de>, T: TryFrom<i64>>(
    input: D,
) -> Result<Option<T>, D::Error> {
    Option::<SignedInteger<T>>::deserialize(input).map(|value| value.map(|value| value.0))
}

pub(crate) fn deserialize<'de, D: Deserializer<'de>, T: TryFrom<u64>>(
    input: D,
) -> Result<T, D::Error> {
    Integer::deserialize(input).map(|value| value.0)
}

pub(crate) fn optional<'de, D: Deserializer<'de>, T: TryFrom<u64>>(
    input: D,
) -> Result<Option<T>, D::Error> {
    Option::<Integer<T>>::deserialize(input).map(|value| value.map(|value| value.0))
}

pub(crate) fn vec<'de, D: Deserializer<'de>, T: TryFrom<u64>>(
    input: D,
) -> Result<Vec<T>, D::Error> {
    Vec::<Integer<T>>::deserialize(input).map(unpack_vec)
}

pub(crate) fn optional_vec<'de, D: Deserializer<'de>, T: TryFrom<u64>>(
    input: D,
) -> Result<Option<Vec<T>>, D::Error> {
    Option::<Vec<Integer<T>>>::deserialize(input).map(|values| values.map(unpack_vec))
}

fn unpack_vec<T>(values: Vec<Integer<T>>) -> Vec<T> {
    values.into_iter().map(|value| value.0).collect()
}

fn parse(token: &str) -> Result<u64, &'static str> {
    let unsigned = token.strip_prefix('-').unwrap_or(token);
    if !unsigned.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        return Err(EXPECTED_INTEGER);
    }
    let (significand, exponent) = unsigned.split_once(['e', 'E']).unwrap_or((unsigned, "0"));
    let (whole, fraction) = significand.split_once('.').unwrap_or((significand, ""));
    let digits = whole.bytes().chain(fraction.bytes());
    let Some(trailing_zeros) = digits.clone().rev().position(|digit| digit != b'0') else {
        return Ok(0);
    };
    if token.starts_with('-') {
        return Err(EXPECTED_INTEGER);
    }

    let significant_end = whole.len() + fraction.len() - trailing_zeros;
    let appended_zeros = exponent
        .parse::<isize>()
        .ok()
        .and_then(|exponent| whole.len().checked_add_signed(exponent))
        .and_then(|decimal_point| decimal_point.checked_sub(significant_end))
        .ok_or(EXPECTED_INTEGER)?;
    digits
        .take(significant_end)
        .chain(std::iter::repeat_n(b'0', appended_zeros))
        .try_fold(0u64, |value, digit| {
            value.checked_mul(10)?.checked_add(u64::from(digit - b'0'))
        })
        .ok_or(OUT_OF_RANGE)
}

#[cfg(feature = "vrm")]
fn parse_signed(token: &str) -> Result<i64, &'static str> {
    let negative = token.starts_with('-');
    let unsigned = token.strip_prefix('-').unwrap_or(token);
    let magnitude = parse(unsigned).map_err(|err| {
        if err == EXPECTED_INTEGER {
            EXPECTED_SIGNED_INTEGER
        } else {
            err
        }
    })?;
    if !negative {
        i64::try_from(magnitude).map_err(|_| OUT_OF_RANGE)
    } else if magnitude == (i64::MAX as u64) + 1 {
        Ok(i64::MIN)
    } else {
        i64::try_from(magnitude)
            .map(|v| -v)
            .map_err(|_| OUT_OF_RANGE)
    }
}
