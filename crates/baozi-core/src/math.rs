#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec4 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quat {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

/// A matrix with column-vector multiplication semantics: `p_out = M * p_in`.
///
/// The owning domain defines the input and output spaces. Node base poses use
/// [`crate::AuthoredTransform`]'s local-to-parent contract. These semantics are
/// fixed independently of scene-space declarations and promise no binary ABI.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mat4 {
    pub cols: [[f32; 4]; 4],
}

/// Bounds of computed world-space F64 points, without an outward-rounding guarantee.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Vec2 {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

impl Vec3 {
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };

    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }
}

impl Vec4 {
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
        w: 0.0,
    };

    pub const fn new(x: f32, y: f32, z: f32, w: f32) -> Self {
        Self { x, y, z, w }
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite() && self.w.is_finite()
    }
}

impl Quat {
    pub const IDENTITY: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
        w: 1.0,
    };

    pub const fn from_xyzw(x: f32, y: f32, z: f32, w: f32) -> Self {
        Self { x, y, z, w }
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite() && self.w.is_finite()
    }

    /// Returns the squared length using F64 arithmetic, without a rotation-admission policy.
    pub fn length_squared_f64(self) -> f64 {
        [self.x, self.y, self.z, self.w]
            .into_iter()
            .map(|component| f64::from(component) * f64::from(component))
            .sum()
    }

    /// Admits every finite, nonzero authored quaternion, independent of its length.
    ///
    /// Admission preserves source components. TRS composition uses their effective
    /// unit rotation. Signed zeros count as zero. Subnormal nonzero components are admitted.
    pub fn is_admissible_rotation(self) -> bool {
        self.is_finite() && (self.x != 0.0 || self.y != 0.0 || self.z != 0.0 || self.w != 0.0)
    }
}

/// Normalizes any finite, nonzero temporary XYZW tuple, preserving signs and signed zeros.
///
/// Scaling by the largest component avoids norm overflow and underflow. Arbitrary
/// component magnitudes are accepted, including interpolated cubic results.
/// Returns `None` for zero or nonfinite input.
pub fn normalize_rotation_f64(xyzw: [f64; 4]) -> Option<[f64; 4]> {
    if !xyzw.into_iter().all(f64::is_finite) {
        return None;
    }
    let scale = xyzw.into_iter().map(f64::abs).fold(0.0_f64, f64::max);
    if scale == 0.0 {
        return None;
    }
    let length = xyzw
        .into_iter()
        .map(|component| (component / scale).powi(2))
        .sum::<f64>()
        .sqrt();
    Some(xyzw.map(|component| (component / scale) / length))
}

impl Mat4 {
    pub const IDENTITY: Self = Self {
        cols: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
    };

    pub fn is_finite(self) -> bool {
        self.cols.iter().flatten().all(|value| value.is_finite())
    }

    pub fn is_affine(self) -> bool {
        self.cols[0][3] == 0.0
            && self.cols[1][3] == 0.0
            && self.cols[2][3] == 0.0
            && self.cols[3][3] == 1.0
    }

    /// Composes a column-vector local transform as `T * R * S`.
    ///
    /// Interprets a finite nonzero quaternion through its temporary unit rotation, using
    /// F64 intermediates and rounding each final component to F32. This unchecked math
    /// helper produces nonfinite output for zero/nonfinite rotations or unrepresentable
    /// components; derived Scene queries check their numeric results separately.
    pub fn from_trs(translation: Vec3, rotation: Quat, scale: Vec3) -> Self {
        Self {
            cols: trs_columns_f64(translation, rotation, scale)
                .map(|column| column.map(|component| component as f32)),
        }
    }

    /// Composes column-major `T * R * S` without rounding matrix cells to F32.
    ///
    /// The XYZW rotation must have a finite, normal squared length. Widened finite
    /// nonzero F32 quaternions and normalized F64 samples meet this requirement.
    /// A zero, subnormal, or nonfinite squared length yields nonfinite rotation cells.
    pub fn trs_columns_f64(
        translation: [f64; 3],
        rotation: [f64; 4],
        scale: [f64; 3],
    ) -> [[f64; 4]; 4] {
        let [tx, ty, tz] = translation;
        let [x, y, z, w] = rotation;
        let [sx, sy, sz] = scale;
        if (x.to_bits() | y.to_bits() | z.to_bits()) == 0 && w.abs() == 1.0 {
            // Both literal identity rotations have positive zero off the diagonal before scaling.
            return [
                [sx, 0.0 * sx, 0.0 * sx, 0.0],
                [0.0 * sy, sy, 0.0 * sy, 0.0],
                [0.0 * sz, 0.0 * sz, sz, 0.0],
                [tx, ty, tz, 1.0],
            ];
        }
        let [xx, yy, zz, ww] = [x * x, y * y, z * z, w * w];
        let [xy, xz, yz, wx, wy, wz] = [x * y, x * z, y * z, w * x, w * y, w * z];
        let norm_squared = xx + yy + zz + ww;
        let norm_squared = if norm_squared.is_normal() {
            norm_squared
        } else {
            f64::NAN
        };
        let twice_inv_norm = 2.0 * norm_squared.recip();
        // TwoSum retains the low parts of both square sums through cancellation.
        let two_sum = |a: f64, b: f64| {
            let sum = a + b;
            let virtual_b = sum - a;
            let residual = (a - (sum - virtual_b)) + (b - virtual_b);
            (sum, residual)
        };
        let diagonal = |axis_square, other_square_a, other_square_b| {
            let (positive, positive_low) = two_sum(axis_square, ww);
            let (negative, negative_low) = two_sum(other_square_a, other_square_b);
            // Direct division preserves exact unit diagonals when the magnitudes match.
            ((positive - negative) + (positive_low - negative_low)) / norm_squared
        };
        // Widened F32 products are exact. Off-diagonal numerators cancel
        // equal products before applying the shared norm.
        [
            [
                diagonal(xx, yy, zz) * sx,
                (xy + wz) * twice_inv_norm * sx,
                (xz - wy) * twice_inv_norm * sx,
                0.0,
            ],
            [
                (xy - wz) * twice_inv_norm * sy,
                diagonal(yy, xx, zz) * sy,
                (yz + wx) * twice_inv_norm * sy,
                0.0,
            ],
            [
                (xz + wy) * twice_inv_norm * sz,
                (yz - wx) * twice_inv_norm * sz,
                diagonal(zz, xx, yy) * sz,
                0.0,
            ],
            [tx, ty, tz, 1.0],
        ]
    }
}

/// Shared authored TRS arithmetic for unchecked math and fallible derived queries.
pub(crate) fn trs_columns_f64(translation: Vec3, rotation: Quat, scale: Vec3) -> [[f64; 4]; 4] {
    Mat4::trs_columns_f64(
        [translation.x, translation.y, translation.z].map(f64::from),
        [rotation.x, rotation.y, rotation.z, rotation.w].map(f64::from),
        [scale.x, scale.y, scale.z].map(f64::from),
    )
}

impl Default for Mat4 {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Default for Quat {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Color {
    pub const WHITE: Self = Self {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 1.0,
    };

    pub const fn linear_rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }
}

impl Default for Color {
    fn default() -> Self {
        Self::WHITE
    }
}

#[cfg(feature = "mint")]
impl From<mint::Vector3<f32>> for Vec3 {
    fn from(value: mint::Vector3<f32>) -> Self {
        Self::new(value.x, value.y, value.z)
    }
}

#[cfg(feature = "mint")]
impl From<Vec3> for mint::Vector3<f32> {
    fn from(value: Vec3) -> Self {
        Self {
            x: value.x,
            y: value.y,
            z: value.z,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_non_finite_vectors() {
        assert!(Vec3::new(1.0, 2.0, 3.0).is_finite());
        assert!(!Vec3::new(1.0, f32::NAN, 3.0).is_finite());
    }

    #[test]
    fn quaternion_squared_length_retains_exact_f32_witnesses() {
        // Independent binary64 sums of the exact F32 components, q=(0,0,a,a).
        let cases: [(u32, f64); 5] = [
            (0x3f35_02a2, 0.999_899_995_947_117_8),
            (0x3f35_02a3, 0.999_900_164_526_089),
            (0x3f35_0744, 1.0000999405930315),
            (0x3f35_0745, 1.0001001091888568),
            (0x3f35_07c8, 1.0001221953648383),
        ];
        for (bits, norm2) in cases {
            for sign in [1.0, -1.0] {
                let a = f32::from_bits(bits) * sign;
                let rotation = Quat::from_xyzw(-0.0, 0.0, a, a);
                assert_eq!(rotation.length_squared_f64().to_bits(), norm2.to_bits());
                assert!(rotation.is_admissible_rotation(), "a bits={bits:#x}");
            }
        }
    }

    #[test]
    fn quaternion_admission_accepts_every_finite_nonzero_magnitude() {
        for bits in [
            1,
            0x007f_ffff,
            f32::MIN_POSITIVE.to_bits(),
            0x3f7e_0807,
            0x3f7e_0808,
            0x3f80_fbfc,
            0x3f80_fbfd,
            2.0_f32.to_bits(),
            f32::MAX.to_bits(),
        ] {
            for sign in [1.0, -1.0] {
                for lane in 0..4 {
                    let mut tuple = [-0.0, 0.0, -0.0, 0.0];
                    tuple[lane] = f32::from_bits(bits) * sign;
                    let rotation = Quat::from_xyzw(tuple[0], tuple[1], tuple[2], tuple[3]);
                    assert!(rotation.is_admissible_rotation(), "{rotation:?}");
                }
            }
        }
    }

    #[test]
    fn quaternion_admission_rejects_only_zero_and_nonfinite_components() {
        for rotation in [
            Quat::from_xyzw(0.0, -0.0, 0.0, 0.0),
            Quat::from_xyzw(-0.0, -0.0, -0.0, -0.0),
        ] {
            assert!(!rotation.is_admissible_rotation(), "{rotation:?}");
        }
        for lane in 0..4 {
            for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                let mut tuple = [1.0; 4];
                tuple[lane] = invalid;
                let rotation = Quat::from_xyzw(tuple[0], tuple[1], tuple[2], tuple[3]);
                assert!(!rotation.is_admissible_rotation(), "{rotation:?}");
            }
        }
    }

    #[test]
    fn temporary_rotation_normalization_accepts_extreme_nonzero_f64_tuples() {
        for magnitude in [f64::MAX, 2.0, f64::MIN_POSITIVE, f64::from_bits(1)] {
            let normalized = normalize_rotation_f64([0.0, -0.0, magnitude, -magnitude]).unwrap();
            assert_eq!(normalized[0].to_bits(), 0);
            assert_eq!(normalized[1].to_bits(), (-0.0_f64).to_bits());
            assert!((normalized[2] - std::f64::consts::FRAC_1_SQRT_2).abs() <= f64::EPSILON);
            assert!((normalized[3] + std::f64::consts::FRAC_1_SQRT_2).abs() <= f64::EPSILON);
            assert_eq!(normalize_rotation_f64([magnitude; 4]), Some([0.5; 4]));
            assert_eq!(normalize_rotation_f64([-magnitude; 4]), Some([-0.5; 4]));
        }
        assert_eq!(
            normalize_rotation_f64([f64::from_bits(1), 0.0, -0.0, 0.0])
                .unwrap()
                .map(f64::to_bits),
            [1.0, 0.0, -0.0, 0.0].map(f64::to_bits),
        );
    }

    #[test]
    fn temporary_rotation_normalization_rejects_zero_and_nonfinite_tuples() {
        assert_eq!(normalize_rotation_f64([0.0, -0.0, 0.0, -0.0]), None);
        for lane in 0..4 {
            for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
                let mut tuple = [1.0; 4];
                tuple[lane] = invalid;
                assert_eq!(normalize_rotation_f64(tuple), None);
            }
        }
    }

    #[test]
    fn unchecked_trs_with_invalid_rotation_produces_nonfinite_arithmetic() {
        for rotation in [
            Quat::from_xyzw(0.0, -0.0, 0.0, -0.0),
            Quat::from_xyzw(f32::NAN, 0.0, 0.0, 1.0),
            Quat::from_xyzw(0.0, f32::INFINITY, 0.0, 1.0),
            Quat::from_xyzw(0.0, 0.0, f32::NEG_INFINITY, 1.0),
            Quat::from_xyzw(0.0, 0.0, 0.0, f32::NAN),
        ] {
            let matrix = Mat4::from_trs(
                Vec3::new(4.0, 5.0, 6.0),
                rotation,
                Vec3::new(1.0, 0.0, -2.0),
            );
            assert!(!matrix.is_finite(), "{rotation:?}");
            assert_eq!(matrix.cols[3], [4.0, 5.0, 6.0, 1.0]);
        }
    }

    #[test]
    fn widened_trs_preserves_exact_quaternion_product_cancellation() {
        let factor = 1437.0_f32 / 16384.0;
        let rotation = Quat::from_xyzw(2.0 * factor, 9.0 * factor, 3.0 * factor, 6.0 * factor);
        let scale = Vec3::new(1.0, 1.0, 1.0);
        let [x, y, z, _] = trs_columns_f64(Vec3::ZERO, rotation, scale)[1];
        assert_eq!(x, 0.0);
        assert!((y - 0.8).abs() <= f64::EPSILON);
        assert!((z - 0.6).abs() <= f64::EPSILON);
        assert_eq!(
            Mat4::from_trs(Vec3::ZERO, rotation, scale).cols[1],
            [0.0, 0.8, 0.6, 0.0]
        );

        // A parent magnifies the rotated unit endpoint to expose the residual.
        let t = std::f32::consts::FRAC_1_SQRT_2;
        let tiny = f32::from_bits(0x3180_0000); // 2^-28
        let magnification = (1_u64 << 56) as f64;
        let [t64, tiny64] = [t, tiny].map(f64::from);
        let endpoint = 1.0 / (2.0 * t64 * t64 + tiny64 * tiny64);
        for axis in 0..3 {
            for (small_component, w, expected) in [(0.0, tiny, endpoint), (tiny, 0.0, -endpoint)] {
                let mut xyz = [t; 3];
                xyz[(axis + 2) % 3] = small_component;
                let [x, y, z] = xyz;
                let rotation = Quat::from_xyzw(x, y, z, w);
                let cols = trs_columns_f64(Vec3::ZERO, rotation, scale);
                assert_eq!(
                    cols[axis][axis] * magnification,
                    expected,
                    "axis={axis}, {rotation:?}"
                );
            }
        }
    }

    #[test]
    fn widened_trs_preserves_exact_unit_diagonals() {
        let magnitude = f32::from_bits(0x3f7f_ffd7);
        let scale = Vec3::new(1.0, 1.0, 1.0);
        let magnification = (1_u64 << 53) as f64;
        for ([x, y, z, w], expected_diagonal) in [
            ([-0.0, 0.0, -0.0, magnitude], [1.0; 3]),
            ([magnitude, 0.0, 0.0, 0.0], [1.0, -1.0, -1.0]),
            ([0.0, magnitude, 0.0, 0.0], [-1.0, 1.0, -1.0]),
            ([0.0, 0.0, magnitude, 0.0], [-1.0, -1.0, 1.0]),
        ] {
            let rotation = Quat::from_xyzw(x, y, z, w);
            let cols = trs_columns_f64(Vec3::ZERO, rotation, scale);
            for (axis, expected) in expected_diagonal.into_iter().enumerate() {
                let endpoint = cols[axis][axis] * magnification - expected * magnification;
                assert_eq!(endpoint, 0.0, "axis={axis}, {rotation:?}");
            }
        }
    }

    #[test]
    fn identity_rotation_keeps_zero_signs_and_exact_translation_scale() {
        let translation = [-0.0, 2.0 + f64::EPSILON * 2.0, 0.0];
        let scale = [-0.0, -2.0, f64::from_bits(1)];
        let expected = [
            [-0.0, -0.0, -0.0, 0.0],
            [-0.0, -2.0, -0.0, 0.0],
            [0.0, 0.0, scale[2], 0.0],
            [translation[0], translation[1], translation[2], 1.0],
        ];
        for w in [1.0, -1.0] {
            let actual = Mat4::trs_columns_f64(translation, [0.0, 0.0, 0.0, w], scale);
            assert_eq!(
                actual.map(|column| column.map(f64::to_bits)),
                expected.map(|column| column.map(f64::to_bits)),
            );
        }
    }

    #[test]
    fn composes_column_vector_trs_without_rewriting_components() {
        let matrix = Mat4::from_trs(
            Vec3::new(4.0, 5.0, 6.0),
            Quat::IDENTITY,
            Vec3::new(-2.0, 0.0, 3.0),
        );

        assert_eq!(
            matrix,
            Mat4 {
                cols: [
                    [-2.0, -0.0, -0.0, 0.0],
                    [0.0, 0.0, 0.0, 0.0],
                    [0.0, 0.0, 3.0, 0.0],
                    [4.0, 5.0, 6.0, 1.0],
                ],
            }
        );
        assert!(matrix.is_affine());
    }

    #[test]
    fn composes_non_identity_rotation_and_non_uniform_scale_in_column_major_order() {
        let expected = Mat4 {
            cols: [
                [0.0, 2.0, 0.0, 0.0],
                [-3.0, 0.0, 0.0, 0.0],
                [0.0, 0.0, 4.0, 0.0],
                [5.0, 6.0, 7.0, 1.0],
            ],
        };

        for component in [
            std::f32::consts::FRAC_1_SQRT_2,
            f32::from_bits(0x3f35_07c8),
            f32::MAX,
            f32::from_bits(1),
        ] {
            let matrix = Mat4::from_trs(
                Vec3::new(5.0, 6.0, 7.0),
                Quat::from_xyzw(0.0, 0.0, component, component),
                Vec3::new(2.0, 3.0, 4.0),
            );
            for (actual_column, expected_column) in matrix.cols.iter().zip(expected.cols) {
                for (actual, expected) in actual_column.iter().zip(expected_column) {
                    assert!(
                        (actual - expected).abs() <= 1.0e-6,
                        "expected {expected}, got {actual}"
                    );
                }
            }
            assert!(matrix.is_affine());
        }
    }
}
