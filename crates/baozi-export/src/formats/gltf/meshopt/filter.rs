//! Forward attribute filters for `EXT_meshopt_compression`.

/// Encodes a finite nonzero direction using 2–16 bits of signed normalized precision.
/// Use an 8-byte stride for more than 8 bits. The caller may set the unfiltered fourth lane.
pub(in crate::formats::gltf) fn octahedral(direction: [f32; 3], bits: u32) -> Option<[i16; 4]> {
    if !(2..=16).contains(&bits) || !direction.into_iter().all(f32::is_finite) {
        return None;
    }
    let [x, y, z] = direction.map(f64::from);
    // Widening keeps the sum finite and the ratio meaningful for all finite f32 inputs.
    let length = x.abs() + y.abs() + z.abs();
    if length == 0.0 {
        return None;
    }
    let (x, y) = (x / length, y / length);
    let (u, v) = if z < 0.0 {
        let u = 1.0 - y.abs();
        let v = 1.0 - x.abs();
        (if x < 0.0 { -u } else { u }, if y < 0.0 { -v } else { v })
    } else {
        (x, y)
    };

    let one = snorm_max(bits);
    Some([quantize_snorm(u, one), quantize_snorm(v, one), one, 0])
}

/// Returns the three lanes of a valid OCTAHEDRAL payload as Baozi decodes them.
/// `max` is 127 for a 4-byte stride or 32767 for an 8-byte stride.
pub(in crate::formats::gltf) fn decoded_octahedral(encoded: [i16; 4], max: i16) -> [i16; 3] {
    let [mut x, mut y, one, _] = encoded.map(i32::from);
    let z = one - x.abs() - y.abs();
    if z < 0 {
        x += if x < 0 { -z } else { z };
        y += if y < 0 { -z } else { z };
    }
    let [x, y, z] = [x, y, z].map(f64::from);
    let scale = f64::from(max) / (x * x + y * y + z * z).sqrt();
    [x, y, z].map(|value| (value * scale).round() as i16)
}

/// Normalizes a finite nonzero rotation and encodes the three smallest components.
/// The omitted component is made positive using the quaternion double cover.
pub(in crate::formats::gltf) fn quaternion(rotation: [f32; 4], bits: u32) -> Option<[i16; 4]> {
    if !(4..=16).contains(&bits) || !rotation.into_iter().all(f32::is_finite) {
        return None;
    }
    let rotation = rotation.map(f64::from);
    let length = rotation
        .iter()
        .map(|value| value * value)
        .sum::<f64>()
        .sqrt();
    if length == 0.0 {
        return None;
    }
    let mut omitted = 0;
    for component in 1..rotation.len() {
        if rotation[component].abs() > rotation[omitted].abs() {
            omitted = component;
        }
    }

    let scale = std::f64::consts::SQRT_2.copysign(rotation[omitted]) / length;
    let one = snorm_max(bits);
    let stored = |offset| quantize_snorm(rotation[(omitted + offset) % 4] * scale, one);
    Some([stored(1), stored(2), stored(3), (one & !3) | omitted as i16])
}

/// Returns a valid QUATERNION payload as Baozi decodes it to four signed normalized shorts.
pub(in crate::formats::gltf) fn decoded_quaternion(encoded: [i16; 4]) -> [i16; 4] {
    let [x, y, z, tag] = encoded;
    let scale = std::f64::consts::FRAC_1_SQRT_2 / f64::from(tag | 3);
    let [x, y, z] = [x, y, z].map(|value| f64::from(value) * scale);
    let omitted = (1.0 - (x * x + y * y + z * z)).max(0.0).sqrt();
    let max_component = (tag & 3) as usize;
    let mut decoded = [0; 4];
    for (component, value) in [omitted, x, y, z].into_iter().enumerate() {
        decoded[(component + max_component) % 4] = (value * f64::from(i16::MAX)).round() as i16;
    }
    decoded
}

/// Encodes finite values with a shared exponent and 1–24 bits of mantissa precision.
/// Serialize each word using `i32::to_le_bytes`. Returns `None` if any decoded lane
/// would differ by more than half the requested shared quantization step.
pub(in crate::formats::gltf) fn exponential<const N: usize>(
    values: [f32; N],
    bits: u32,
) -> Option<[i32; N]> {
    if !(1..=24).contains(&bits) || !values.into_iter().all(f32::is_finite) {
        return None;
    }
    let largest = values
        .iter()
        .map(|&value| f64::from(value).abs())
        .fold(0.0, f64::max);
    if largest == 0.0 {
        return Some([0; N]);
    }

    // Every nonzero f32 is normal as an f64. Read its exponent and add one to
    // obtain the shared frexp exponent before shifting by the mantissa precision.
    let requested_exponent = ((largest.to_bits() >> 52) as i32 - 1022) - (bits as i32 - 1);
    // The importer also reads reference streams below -100. Use the EXT range
    // for output, which makes every mantissa/exponent product finite in f32.
    let exponent = requested_exponent.clamp(-100, 100);
    let step = power_of_two(exponent);
    let max_error = power_of_two(requested_exponent - 1);

    const MANTISSA_MIN: i32 = -(1 << 23);
    const MANTISSA_MAX: i32 = (1 << 23) - 1;
    const MANTISSA_MASK: i32 = (1 << 24) - 1;
    let mut encoded = [0; N];
    for (word, value) in encoded.iter_mut().zip(values) {
        let value = f64::from(value);
        let mantissa = (value / step)
            .round()
            .clamp(f64::from(MANTISSA_MIN), f64::from(MANTISSA_MAX));
        if (value - mantissa * step).abs() > max_error {
            return None;
        }
        *word = (exponent << 24) | (mantissa as i32 & MANTISSA_MASK);
    }
    Some(encoded)
}

fn snorm_max(bits: u32) -> i16 {
    ((1_u32 << (bits - 1)) - 1) as i16
}

fn quantize_snorm(value: f64, one: i16) -> i16 {
    (value.clamp(-1.0, 1.0) * f64::from(one)).round() as i16
}

fn power_of_two(exponent: i32) -> f64 {
    f64::from_bits(((exponent + 1023) as u64) << 52)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn octahedral_folds_the_negative_hemisphere() {
        for (bits, one, x, y) in [(8, 127, -64, 95), (16, 32767, -16384, 24575)] {
            assert_eq!(octahedral([-1.0, 2.0, -1.0], bits), Some([x, y, one, 0]));
            let pole = octahedral([-0.0, 0.0, -1.0], bits).unwrap();
            assert_eq!(pole, [one, one, one, 0]);
            assert_eq!(decoded_octahedral(pole, one), [0, 0, -one]);
        }

        let encoded = octahedral([0.0, -1.0, 0.0], 4).unwrap();
        assert_eq!(encoded, [0, -7, 7, 0]);
        assert_eq!(decoded_octahedral(encoded, 127), [0, -127, 0]);
        assert_eq!(decoded_octahedral(encoded, 32767), [0, -32767, 0]);
    }

    #[test]
    fn quaternion_stores_the_other_lanes_in_cyclic_order() {
        let rotation = [0.0, 1.0, 0.0, -1.0];
        let encoded = quaternion(rotation, 16).unwrap();
        assert_eq!(encoded, [0, -32767, 0, 32765]);
        assert_eq!(quaternion(rotation.map(|value| -value), 16), Some(encoded));
        assert_eq!(decoded_quaternion(encoded), [0, 23170, 0, -23170]);

        let encoded = quaternion([0.0, 0.0, -1.0, 0.0], 4).unwrap();
        assert_eq!(encoded, [0, 0, 0, 6]);
        assert_eq!(decoded_quaternion(encoded), [0, 0, 32767, 0]);
    }

    #[test]
    fn direction_and_rotation_reject_degenerate_and_non_finite_inputs() {
        assert_eq!(octahedral([0.0, -0.0, 0.0], 8), None);
        assert_eq!(quaternion([-0.0; 4], 16), None);
        for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(octahedral([1.0, invalid, 0.0], 8), None);
            assert_eq!(quaternion([1.0, invalid, 0.0, 0.0], 16), None);
        }
        assert_eq!(octahedral([1.0; 3], 1), None);
        assert_eq!(octahedral([1.0; 3], 17), None);
        assert_eq!(quaternion([1.0; 4], 3), None);
        assert_eq!(quaternion([1.0; 4], 17), None);
    }

    #[test]
    fn direction_and_rotation_keep_the_orientation_at_extreme_scales() {
        let direction = octahedral([1.0, -1.0, 1.0], 16).unwrap();
        let rotation = quaternion([1.0, 0.0, -1.0, 1.0], 16).unwrap();
        for scale in [f32::from_bits(1), f32::MAX] {
            assert_eq!(octahedral([scale, -scale, scale], 16), Some(direction));
            assert_eq!(quaternion([scale, 0.0, -scale, scale], 16), Some(rotation));
        }
    }

    #[test]
    fn exponential_packs_a_shared_exponent_and_signed_little_endian_mantissas() {
        let words = exponential([1.25, -0.5, 0.0], 8).unwrap();
        assert_eq!(
            words.map(i32::to_le_bytes),
            [[80, 0, 0, 250], [224, 255, 255, 250], [0, 0, 0, 250]]
        );
        assert_eq!(exponential([-0.0, 0.0], 24), Some([0, 0]));
        assert_eq!(exponential([], 24), Some([]));
    }

    #[test]
    fn exponential_uses_valid_endpoint_exponents_and_mantissas() {
        let smallest = 2.0_f32.powi(-100);
        let word = exponential([smallest], 24).unwrap()[0];
        assert_eq!(word.to_le_bytes(), [1, 0, 0, (-100_i8) as u8]);

        let step = 2.0_f32.powi(100);
        let words = exponential([8_388_607.0 * step, -8_388_608.0 * step], 24).unwrap();
        assert_eq!(words[0].to_le_bytes(), [255, 255, 127, 100]);
        assert_eq!(words[1].to_le_bytes(), [0, 0, 128, 100]);

        let below_one = f32::from_bits(1.0_f32.to_bits() - 1);
        let words = exponential([below_one, -below_one], 24).unwrap();
        assert_eq!(words[0].to_le_bytes(), [255, 255, 127, 233]);
        assert_eq!(words[1].to_le_bytes(), [0, 0, 128, 233]);
    }

    #[test]
    fn exponential_rejects_values_outside_its_precision_budget() {
        let subnormal = f32::from_bits(1);
        for invalid in [
            subnormal,
            -subnormal,
            f32::MIN_POSITIVE,
            2.0_f32.powi(-101),
            f32::MAX,
            f32::MIN,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ] {
            assert_eq!(exponential([0.0, invalid], 24), None);
        }
        assert_eq!(exponential([1.0], 0), None);
        assert_eq!(exponential([1.0], 25), None);
    }
}
