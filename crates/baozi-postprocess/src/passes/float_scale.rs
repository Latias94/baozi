const SIGN: u64 = 1 << 63;
const FRACTION_BITS: u32 = 52;
const FRACTION: u64 = (1 << FRACTION_BITS) - 1;

pub(super) fn canonical_f32_bits(value: f32) -> u32 {
    if value == 0.0 { 0 } else { value.to_bits() }
}

pub(super) fn canonical_f64_bits(value: f64) -> u64 {
    if value == 0.0 { 0 } else { value.to_bits() }
}

pub(super) fn binary_exponent(value: f64) -> i32 {
    let bits = value.to_bits() & !SIGN;
    match (bits >> FRACTION_BITS) as i32 {
        0 => 63 - bits.leading_zeros() as i32 - 1074,
        biased => biased - 1023,
    }
}

pub(super) fn binary_parts(value: f64) -> (f64, i32) {
    let exponent = binary_exponent(value);
    let bits = value.to_bits();
    let shift = (-1022 - exponent).max(0);
    let fraction = ((bits & FRACTION) << shift) & FRACTION;
    let significand = f64::from_bits((bits & SIGN) | 1.0_f64.to_bits() | fraction);
    (significand, exponent)
}

pub(super) fn power_of_two(exponent: i32) -> f64 {
    match exponent {
        ..=-1075 => 0.0,
        -1074..=-1023 => f64::from_bits(1 << (exponent + 1074)),
        -1022..=1023 => f64::from_bits(((exponent + 1023) as u64) << FRACTION_BITS),
        _ => f64::INFINITY,
    }
}

#[cfg(test)]
mod tests {
    use super::{binary_exponent, binary_parts, power_of_two};

    #[test]
    fn signed_significands_and_exponents_are_exact() {
        for (value, expected, exponent) in [
            (f64::from_bits(1), 1.0, -1074),
            (f64::from_bits(3), 1.5, -1073),
            (f64::MIN_POSITIVE, 1.0, -1022),
            (3.0, 1.5, 1),
            (f64::MAX, 2.0 - f64::EPSILON, 1023),
        ] {
            assert_eq!(binary_exponent(-value), exponent);
            assert_eq!(binary_parts(value), (expected, exponent));
            assert_eq!(binary_parts(-value), (-expected, exponent));
            assert_eq!(expected * power_of_two(exponent), value);
        }
    }

    #[test]
    fn powers_saturate_outside_the_finite_exponent_range() {
        for exponent in [i32::MIN, -1075] {
            assert_eq!(power_of_two(exponent), 0.0);
        }
        for exponent in [1024, i32::MAX] {
            assert_eq!(power_of_two(exponent), f64::INFINITY);
        }
        assert_eq!(power_of_two(-1023).to_bits(), 1 << 51);
        assert_eq!(power_of_two(1023).to_bits(), 2046 << 52);
    }
}
