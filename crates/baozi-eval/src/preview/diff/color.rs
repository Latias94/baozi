/// Converts an sRGB8 color to D65 CIELAB and linear Rec.709 luma in `[0, 1]`.
pub(super) fn lab_and_luma(rgb: [u8; 3]) -> ([f64; 3], f64) {
    let [red, green, blue] = rgb.map(srgb8_to_linear);
    let luma = 0.2126 * red + 0.7152 * green + 0.0722 * blue;

    let x = 0.4124564 * red + 0.3575761 * green + 0.1804375 * blue;
    let y = 0.2126729 * red + 0.7151522 * green + 0.0721750 * blue;
    let z = 0.0193339 * red + 0.1191920 * green + 0.9503041 * blue;
    // Normalize by the D65 reference white (0.95047, 1.0, 1.08883).
    let [x, y, z] = [x / 0.95047, y, z / 1.08883].map(lab_curve);

    ([116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)], luma)
}

fn srgb8_to_linear(channel: u8) -> f64 {
    let srgb = f64::from(channel) / 255.0;
    if srgb <= 0.04045 {
        srgb / 12.92
    } else {
        ((srgb + 0.055) / 1.055).powf(2.4)
    }
}

fn lab_curve(value: f64) -> f64 {
    const EPSILON: f64 = 216.0 / 24_389.0;
    const KAPPA: f64 = 24_389.0 / 27.0;

    if value > EPSILON {
        value.cbrt()
    } else {
        (KAPPA * value + 16.0) / 116.0
    }
}

/// Returns the CIEDE2000 color difference between two CIELAB colors.
///
/// Uses Sharma, Wu, and Dalal (2005), with all parametric weights set to one.
pub(super) fn delta_e00(left: [f64; 3], right: [f64; 3]) -> f64 {
    let [left_lightness, left_a, left_b] = left;
    let [right_lightness, right_a, right_b] = right;

    let mean_unadjusted_chroma = (left_a.hypot(left_b) + right_a.hypot(right_b)) / 2.0;
    let a_scale = 1.0 + 0.5 * (1.0 - chroma_weight(mean_unadjusted_chroma));
    let (left_adjusted_a, right_adjusted_a) = (left_a * a_scale, right_a * a_scale);
    let left_chroma = left_adjusted_a.hypot(left_b);
    let right_chroma = right_adjusted_a.hypot(right_b);
    let left_hue = hue_degrees(left_adjusted_a, left_b);
    let right_hue = hue_degrees(right_adjusted_a, right_b);

    let hue_sum = left_hue + right_hue;
    let hue_difference = right_hue - left_hue;
    // Exact opposition takes the unwrapped branch even when rounding puts the
    // difference of the two angles slightly above 180 degrees.
    let (hue_delta, mean_hue) = if left_chroma == 0.0 || right_chroma == 0.0 {
        (0.0, hue_sum)
    } else if hue_difference.abs() <= 180.0
        || (left_a * right_b == left_b * right_a && left_a * right_a + left_b * right_b < 0.0)
    {
        (hue_difference, hue_sum / 2.0)
    } else {
        let wrapped_mean = if hue_sum < 360.0 {
            (hue_sum + 360.0) / 2.0
        } else {
            (hue_sum - 360.0) / 2.0
        };
        (
            hue_difference - 360.0_f64.copysign(hue_difference),
            wrapped_mean,
        )
    };
    let delta_h = 2.0 * (left_chroma * right_chroma).sqrt() * (hue_delta / 2.0).to_radians().sin();

    let mean_lightness = (left_lightness + right_lightness) / 2.0;
    let mean_chroma = (left_chroma + right_chroma) / 2.0;
    let hue_weight = 1.0 - 0.17 * (mean_hue - 30.0).to_radians().cos()
        + 0.24 * (2.0 * mean_hue).to_radians().cos()
        + 0.32 * (3.0 * mean_hue + 6.0).to_radians().cos()
        - 0.20 * (4.0 * mean_hue - 63.0).to_radians().cos();

    let lightness_offset_squared = (mean_lightness - 50.0).powi(2);
    let lightness_scale =
        1.0 + 0.015 * lightness_offset_squared / (20.0 + lightness_offset_squared).sqrt();
    let chroma_scale = 1.0 + 0.045 * mean_chroma;
    let hue_scale = 1.0 + 0.015 * mean_chroma * hue_weight;
    let rotation_angle = 30.0 * (-((mean_hue - 275.0) / 25.0).powi(2)).exp();
    let rotation = -2.0 * chroma_weight(mean_chroma) * (2.0 * rotation_angle).to_radians().sin();

    let lightness_term = (right_lightness - left_lightness) / lightness_scale;
    let chroma_term = (right_chroma - left_chroma) / chroma_scale;
    let hue_term = delta_h / hue_scale;
    (lightness_term.powi(2)
        + chroma_term.powi(2)
        + hue_term.powi(2)
        + rotation * chroma_term * hue_term)
        .sqrt()
}

fn chroma_weight(chroma: f64) -> f64 {
    let chroma_seventh = chroma.powi(7);
    (chroma_seventh / (chroma_seventh + 25.0_f64.powi(7))).sqrt()
}

fn hue_degrees(a: f64, b: f64) -> f64 {
    if a == 0.0 && b == 0.0 {
        0.0
    } else {
        b.atan2(a).to_degrees().rem_euclid(360.0)
    }
}

#[cfg(test)]
mod tests {
    use super::{delta_e00, lab_and_luma};

    #[test]
    fn srgb8_to_d65_lab_and_linear_rec709_luma() {
        let colors = [
            ([0; 3], [0.0; 3], 0.0),
            ([255; 3], [100.0, 0.0, 0.0], 1.0),
            ([255, 0, 0], [53.24079, 80.09246, 67.20320], 0.2126),
            ([0, 255, 0], [87.73472, -86.18272, 83.17932], 0.7152),
            ([0, 0, 255], [32.29701, 79.18752, -107.86016], 0.0722),
            ([10; 3], [2.741748, 0.0, 0.0], 0.003_035_269_835_488),
            ([11; 3], [3.022913, 0.0, 0.0], 0.003_346_535_763_899),
        ];
        for (rgb, expected_lab, expected_luma) in colors {
            let (lab, luma) = lab_and_luma(rgb);
            assert!(
                lab.into_iter()
                    .zip(expected_lab)
                    .all(|(actual, expected)| (actual - expected).abs() < 1e-4),
                "sRGB {rgb:?}: expected Lab {expected_lab:?}, got {lab:?}",
            );
            assert!(
                (luma - expected_luma).abs() < 1e-12,
                "sRGB {rgb:?}: expected linear luma {expected_luma}, got {luma}",
            );
        }
    }

    #[test]
    fn ciede2000_matches_all_sharma_reference_pairs() {
        // Sharma, Wu, and Dalal (2005), Table I.
        // https://www.hajim.rochester.edu/ece/sites/gsharma/ciede2000/dataNprograms/ciede2000testdata.txt
        let pairs: [([f64; 3], [f64; 3], f64); 34] = [
            ([50.0, 2.6772, -79.7751], [50.0, 0.0, -82.7485], 2.0425),
            ([50.0, 3.1571, -77.2803], [50.0, 0.0, -82.7485], 2.8615),
            ([50.0, 2.8361, -74.0200], [50.0, 0.0, -82.7485], 3.4412),
            ([50.0, -1.3802, -84.2814], [50.0, 0.0, -82.7485], 1.0000),
            ([50.0, -1.1848, -84.8006], [50.0, 0.0, -82.7485], 1.0000),
            ([50.0, -0.9009, -85.5211], [50.0, 0.0, -82.7485], 1.0000),
            ([50.0, 0.0, 0.0], [50.0, -1.0, 2.0], 2.3669),
            ([50.0, -1.0, 2.0], [50.0, 0.0, 0.0], 2.3669),
            ([50.0, 2.49, -0.0010], [50.0, -2.49, 0.0009], 7.1792),
            ([50.0, 2.49, -0.0010], [50.0, -2.49, 0.0010], 7.1792),
            ([50.0, 2.49, -0.0010], [50.0, -2.49, 0.0011], 7.2195),
            ([50.0, 2.49, -0.0010], [50.0, -2.49, 0.0012], 7.2195),
            ([50.0, -0.0010, 2.49], [50.0, 0.0009, -2.49], 4.8045),
            ([50.0, -0.0010, 2.49], [50.0, 0.0010, -2.49], 4.8045),
            ([50.0, -0.0010, 2.49], [50.0, 0.0011, -2.49], 4.7461),
            ([50.0, 2.5, 0.0], [50.0, 0.0, -2.5], 4.3065),
            ([50.0, 2.5, 0.0], [73.0, 25.0, -18.0], 27.1492),
            ([50.0, 2.5, 0.0], [61.0, -5.0, 29.0], 22.8977),
            ([50.0, 2.5, 0.0], [56.0, -27.0, -3.0], 31.9030),
            ([50.0, 2.5, 0.0], [58.0, 24.0, 15.0], 19.4535),
            ([50.0, 2.5, 0.0], [50.0, 3.1736, 0.5854], 1.0000),
            ([50.0, 2.5, 0.0], [50.0, 3.2972, 0.0], 1.0000),
            ([50.0, 2.5, 0.0], [50.0, 1.8634, 0.5757], 1.0000),
            ([50.0, 2.5, 0.0], [50.0, 3.2592, 0.3350], 1.0000),
            (
                [60.2574, -34.0099, 36.2677],
                [60.4626, -34.1751, 39.4387],
                1.2644,
            ),
            (
                [63.0109, -31.0961, -5.8663],
                [62.8187, -29.7946, -4.0864],
                1.2630,
            ),
            (
                [61.2901, 3.7196, -5.3901],
                [61.4292, 2.2480, -4.9620],
                1.8731,
            ),
            (
                [35.0831, -44.1164, 3.7933],
                [35.0232, -40.0716, 1.5901],
                1.8645,
            ),
            (
                [22.7233, 20.0904, -46.6940],
                [23.0331, 14.9730, -42.5619],
                2.0373,
            ),
            (
                [36.4612, 47.8580, 18.3852],
                [36.2715, 50.5065, 21.2231],
                1.4146,
            ),
            (
                [90.8027, -2.0831, 1.4410],
                [91.1528, -1.6435, 0.0447],
                1.4441,
            ),
            (
                [90.9257, -0.5406, -0.9208],
                [88.6381, -0.8985, -0.7239],
                1.5381,
            ),
            (
                [6.7747, -0.2908, -2.4247],
                [5.8714, -0.0985, -2.2286],
                0.6377,
            ),
            (
                [2.0776, 0.0795, -1.1350],
                [0.9033, -0.0636, -0.5514],
                0.9082,
            ),
        ];

        for (index, (left, right, expected)) in pairs.into_iter().enumerate() {
            let actual = delta_e00(left, right);
            let reversed = delta_e00(right, left);
            assert!(
                (actual - expected).abs() < 1e-4 && (reversed - expected).abs() < 1e-4,
                "Sharma pair {}: expected {expected}, got {actual} and {reversed} in reverse order",
                index + 1,
            );
        }
    }
}
