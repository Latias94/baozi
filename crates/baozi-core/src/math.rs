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
    /// Admission preserves source components. Rotation arithmetic separately derives
    /// a temporary unit quaternion through [`normalize_rotation_f64`]. Signed zeros
    /// count as zero; subnormal nonzero components are admitted.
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
}

/// Shared TRS arithmetic for unchecked math and fallible derived queries.
pub(crate) fn trs_columns_f64(translation: Vec3, rotation: Quat, scale: Vec3) -> [[f64; 4]; 4] {
    let xyzw = [rotation.x, rotation.y, rotation.z, rotation.w].map(f64::from);
    let [x, y, z, w] = normalize_rotation_f64(xyzw).unwrap_or([f64::NAN; 4]);
    let [sx, sy, sz] = [scale.x, scale.y, scale.z].map(f64::from);
    let [xx, xy, xz, yy, yz, zz, wx, wy, wz] = [
        x * (x + x),
        x * (y + y),
        x * (z + z),
        y * (y + y),
        y * (z + z),
        z * (z + z),
        w * (x + x),
        w * (y + y),
        w * (z + z),
    ];
    [
        [(1.0 - (yy + zz)) * sx, (xy + wz) * sx, (xz - wy) * sx, 0.0],
        [(xy - wz) * sy, (1.0 - (xx + zz)) * sy, (yz + wx) * sy, 0.0],
        [(xz + wy) * sz, (yz - wx) * sz, (1.0 - (xx + yy)) * sz, 0.0],
        [
            f64::from(translation.x),
            f64::from(translation.y),
            f64::from(translation.z),
            1.0,
        ],
    ]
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
