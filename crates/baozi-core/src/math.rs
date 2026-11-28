//! Layout-stable math types for authored scene data.

use std::ops::{Add, Mul, Neg, Sub};

macro_rules! define_vector {
    ($name:ident, $len:literal, $($field:ident),+) => {
        #[doc = concat!("A ", stringify!($len), "-component `f32` vector in axis order.")]
        #[repr(C)]
        #[derive(Debug, Default, Clone, Copy, PartialEq)]
        #[cfg_attr(feature = "bytemuck", derive(bytemuck::Pod, bytemuck::Zeroable))]
        #[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
        pub struct $name {
            $(
                #[doc = concat!("The `", stringify!($field), "` component.")]
                pub $field: f32
            ),+
        }

        impl $name {
            /// The vector with all components set to zero.
            pub const ZERO: Self = Self::from_array([0.0; $len]);
            /// The vector with all components set to one.
            pub const ONE: Self = Self::from_array([1.0; $len]);

            /// Constructs a vector from its components in axis order.
            pub const fn new($($field: f32),+) -> Self {
                Self { $($field),+ }
            }

            /// Constructs a vector from an array of components in axis order.
            pub const fn from_array([$($field),+]: [f32; $len]) -> Self {
                Self::new($($field),+)
            }

            /// Returns the components in axis order.
            pub const fn to_array(self) -> [f32; $len] {
                [$(self.$field),+]
            }

            /// Returns whether every component is finite.
            pub fn is_finite(self) -> bool {
                self.to_array().into_iter().all(f32::is_finite)
            }

            /// Returns the sum of corresponding component products.
            pub fn dot(self, rhs: Self) -> f32 {
                [$(self.$field * rhs.$field),+].into_iter().sum()
            }

            /// Returns the Euclidean length, computed in `f64` and rounded to `f32`.
            pub fn length(self) -> f32 {
                self.length_f64() as f32
            }

            /// Returns a unit vector, or zero for a zero or non-finite input.
            pub fn normalize_or_zero(self) -> Self {
                let length = self.length_f64();
                if length > 0.0 && length.is_finite() {
                    Self::new($((f64::from(self.$field) / length) as f32),+)
                } else {
                    Self::ZERO
                }
            }

            fn length_f64(self) -> f64 {
                self.to_array()
                    .into_iter()
                    .map(f64::from)
                    .map(|value| value * value)
                    .sum::<f64>()
                    .sqrt()
            }
        }

        impl From<[f32; $len]> for $name {
            fn from(values: [f32; $len]) -> Self {
                Self::from_array(values)
            }
        }

        impl From<$name> for [f32; $len] {
            fn from(vector: $name) -> Self {
                vector.to_array()
            }
        }

        impl Add for $name {
            type Output = Self;

            fn add(self, rhs: Self) -> Self {
                Self::new($(self.$field + rhs.$field),+)
            }
        }

        impl Sub for $name {
            type Output = Self;

            fn sub(self, rhs: Self) -> Self {
                Self::new($(self.$field - rhs.$field),+)
            }
        }

        impl Mul for $name {
            type Output = Self;

            fn mul(self, rhs: Self) -> Self {
                Self::new($(self.$field * rhs.$field),+)
            }
        }

        impl Mul<f32> for $name {
            type Output = Self;

            fn mul(self, rhs: f32) -> Self {
                Self::new($(self.$field * rhs),+)
            }
        }

        impl Mul<$name> for f32 {
            type Output = $name;

            fn mul(self, rhs: $name) -> $name {
                rhs * self
            }
        }

        impl Neg for $name {
            type Output = Self;

            fn neg(self) -> Self {
                Self::new($(-self.$field),+)
            }
        }
    };
}

define_vector!(Vec2, 2, x, y);
define_vector!(Vec3, 3, x, y, z);
define_vector!(Vec4, 4, x, y, z, w);

impl Vec3 {
    /// Returns the right-handed cross product `self × rhs`.
    pub fn cross(self, rhs: Self) -> Self {
        Self::new(
            self.y * rhs.z - self.z * rhs.y,
            self.z * rhs.x - self.x * rhs.z,
            self.x * rhs.y - self.y * rhs.x,
        )
    }
}

/// A quaternion in XYZW order, with the scalar component last.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "bytemuck", derive(bytemuck::Pod, bytemuck::Zeroable))]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Quat {
    /// Coefficient of the first imaginary component.
    pub x: f32,
    /// Coefficient of the second imaginary component.
    pub y: f32,
    /// Coefficient of the third imaginary component.
    pub z: f32,
    /// Real scalar component.
    pub w: f32,
}

impl Quat {
    /// Unit quaternion representing zero rotation.
    pub const IDENTITY: Self = Self::from_xyzw(0.0, 0.0, 0.0, 1.0);

    /// Stores the given imaginary components and scalar `w` as supplied.
    pub const fn from_xyzw(x: f32, y: f32, z: f32, w: f32) -> Self {
        Self { x, y, z, w }
    }

    /// Constructs a quaternion from components in `[x, y, z, w]` order.
    pub const fn from_array([x, y, z, w]: [f32; 4]) -> Self {
        Self::from_xyzw(x, y, z, w)
    }

    /// Returns the components in `[x, y, z, w]` order.
    pub const fn to_array(self) -> [f32; 4] {
        [self.x, self.y, self.z, self.w]
    }

    /// Returns whether every component is finite.
    pub fn is_finite(self) -> bool {
        self.to_array().into_iter().all(f32::is_finite)
    }

    /// Returns the Euclidean norm, computed in `f64` and rounded to `f32`.
    pub fn length(self) -> f32 {
        self.dot_f64(self).sqrt() as f32
    }

    /// Returns the squared Euclidean norm as `f32`.
    pub fn length_squared(self) -> f32 {
        self.dot(self)
    }

    /// Returns a unit quaternion, or `None` for a zero or non-finite input.
    pub fn normalize(self) -> Option<Self> {
        self.normalize_f64()
            .map(|parts| Self::from_array(parts.map(|part| part as f32)))
    }

    fn normalize_f64(self) -> Option<[f64; 4]> {
        let parts = self.to_array().map(f64::from);
        let length = Self::norm_f64(parts);
        (length > 0.0 && length.is_finite()).then(|| parts.map(|part| part / length))
    }

    fn norm_f64(parts: [f64; 4]) -> f64 {
        parts
            .into_iter()
            .map(|part| part * part)
            .sum::<f64>()
            .sqrt()
    }

    /// Normalizes the quaternion, substituting the identity for an invalid input.
    pub fn normalize_or_identity(self) -> Self {
        self.normalize().unwrap_or(Self::IDENTITY)
    }

    /// Returns the conjugate by negating the three imaginary components.
    pub const fn conjugate(self) -> Self {
        Self::from_xyzw(-self.x, -self.y, -self.z, self.w)
    }

    /// Returns the component-wise dot product, accumulated in `f64` and rounded to `f32`.
    pub fn dot(self, other: Self) -> f32 {
        self.dot_f64(other) as f32
    }

    fn dot_f64(self, other: Self) -> f64 {
        self.to_array()
            .into_iter()
            .zip(other.to_array())
            .map(|(left, right)| f64::from(left) * f64::from(right))
            .sum()
    }

    /// Returns the multiplicative inverse when it can be stored as a finite quaternion.
    pub fn inverse(self) -> Option<Self> {
        let norm_squared = self.dot_f64(self);
        if norm_squared == 0.0 || !norm_squared.is_finite() {
            return None;
        }
        let inverse = Self::from_array(
            self.conjugate()
                .to_array()
                .map(|part| (f64::from(part) / norm_squared) as f32),
        );
        inverse.is_finite().then_some(inverse)
    }

    /// Interpolates normalized rotations along their shortest arc.
    ///
    /// Zero or non-finite endpoints are treated as the identity. Factors outside
    /// `0..=1` extrapolate. Factors of exactly zero or one return the corresponding
    /// normalized endpoint without changing its sign. A non-finite factor returns
    /// the normalized start.
    pub fn slerp(self, other: Self, factor: f32) -> Self {
        let identity = Self::IDENTITY.to_array().map(f64::from);
        let narrow = |parts: [f64; 4]| Self::from_array(parts.map(|part| part as f32));
        let start = self.normalize_f64().unwrap_or(identity);
        if factor == 0.0 || !factor.is_finite() {
            return narrow(start);
        }
        let mut end = other.normalize_f64().unwrap_or(identity);
        if factor == 1.0 {
            return narrow(end);
        }
        if start
            .into_iter()
            .zip(end)
            .map(|(left, right)| left * right)
            .sum::<f64>()
            < 0.0
        {
            end = end.map(|part| -part);
        }
        let factor = f64::from(factor);
        let delta = std::array::from_fn(|lane| end[lane] - start[lane]);
        let sum = std::array::from_fn(|lane| end[lane] + start[lane]);
        let chord = Self::norm_f64(delta);
        let angle = 2.0 * chord.atan2(Self::norm_f64(sum));
        let phase = factor * angle;
        let blended = if angle <= 1e-7 && phase.abs() <= 1e-4 {
            std::array::from_fn(|lane| start[lane] + delta[lane] * factor)
        } else {
            let (sin, cos) = phase.sin_cos();
            let sine_ratio = sin / angle.sin();
            let one_minus_cosine = 0.5 * chord * chord;
            std::array::from_fn(|lane| {
                start[lane] * cos + (delta[lane] + start[lane] * one_minus_cosine) * sine_ratio
            })
        };
        let length = Self::norm_f64(blended);
        narrow(blended.map(|part| part / length))
    }

    /// Any finite, nonzero quaternion can represent a rotation.
    pub fn is_admissible_rotation(self) -> bool {
        self.is_finite() && self.to_array().into_iter().any(|value| value != 0.0)
    }
}

impl Default for Quat {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl From<[f32; 4]> for Quat {
    fn from(values: [f32; 4]) -> Self {
        Self::from_array(values)
    }
}

impl From<Quat> for [f32; 4] {
    fn from(quaternion: Quat) -> Self {
        quaternion.to_array()
    }
}

impl Mul for Quat {
    type Output = Self;

    fn mul(self, rhs: Self) -> Self {
        let lhs_imag = Vec3::new(self.x, self.y, self.z);
        let rhs_imag = Vec3::new(rhs.x, rhs.y, rhs.z);
        let imag = lhs_imag * rhs.w + rhs_imag * self.w + lhs_imag.cross(rhs_imag);
        Self::from_xyzw(
            imag.x,
            imag.y,
            imag.z,
            self.w * rhs.w - lhs_imag.dot(rhs_imag),
        )
    }
}

impl Neg for Quat {
    type Output = Self;

    fn neg(self) -> Self {
        Self::from_xyzw(-self.x, -self.y, -self.z, -self.w)
    }
}

/// A column-major matrix acting on column vectors.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "bytemuck", derive(bytemuck::Pod, bytemuck::Zeroable))]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Mat4 {
    /// Matrix entries addressed as `columns[column][row]`.
    pub columns: [[f32; 4]; 4],
}

impl Mat4 {
    /// The 4×4 identity matrix.
    pub const IDENTITY: Self = Self::from_cols_array_2d([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]);

    /// Constructs a matrix from four columns in order.
    pub const fn from_cols_array_2d(columns: [[f32; 4]; 4]) -> Self {
        Self { columns }
    }

    /// Returns the four columns in order.
    pub const fn to_cols_array_2d(self) -> [[f32; 4]; 4] {
        self.columns
    }

    /// Swaps rows and columns, keeping the result in column-major storage.
    pub fn transpose(self) -> Self {
        Self::from_cols_array_2d(std::array::from_fn(|column| {
            std::array::from_fn(|row| self.columns[row][column])
        }))
    }

    /// Composes `T * R * S`, using the normalized rotation of the quaternion.
    /// A zero or non-finite quaternion produces a non-finite matrix.
    pub fn from_trs(translation: Vec3, rotation: Quat, scale: Vec3) -> Self {
        let [x, y, z, w] = rotation.to_array().map(f64::from);
        let [sx, sy, sz] = scale.to_array().map(f64::from);
        let [xx, yy, zz, ww] = [x * x, y * y, z * z, w * w];
        let [xy, xz, yz, wx, wy, wz] = [x * y, x * z, y * z, w * x, w * y, w * z];
        let norm_squared = xx + yy + zz + ww;
        let twice_inv_norm = 2.0 / norm_squared;

        // Retain the low parts of the square sums when the diagonal terms cancel.
        let diagonal = |axis_squared, other_a, other_b| {
            let (positive, positive_low) = two_sum(axis_squared, ww);
            let (negative, negative_low) = two_sum(other_a, other_b);
            ((positive - negative) + (positive_low - negative_low)) / norm_squared
        };
        let [x_column, y_column, z_column] = [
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
        ]
        .map(|column| column.map(|value| value as f32));
        Self::from_cols_array_2d([
            x_column,
            y_column,
            z_column,
            [translation.x, translation.y, translation.z, 1.0],
        ])
    }

    /// Returns whether all sixteen entries are finite.
    pub fn is_finite(self) -> bool {
        self.columns.into_iter().flatten().all(f32::is_finite)
    }

    /// Checks for the affine bottom row `[0, 0, 0, 1]`.
    pub fn is_affine(self) -> bool {
        self.columns.map(|column| column[3]) == [0.0, 0.0, 0.0, 1.0]
    }

    /// Applies the linear transform and translation to an affine point.
    pub fn transform_point3(self, point: Vec3) -> Vec3 {
        self.transform_point3_f64(point.to_array().map(f64::from))
            .map(|value| value as f32)
            .into()
    }

    /// Applies the linear transform and translation with F64 intermediates and output.
    pub fn transform_point3_f64(self, point: [f64; 3]) -> [f64; 3] {
        let [x, y, z] = self.transform_vector3_f64(point);
        let [tx, ty, tz, _] = self.columns[3].map(f64::from);
        [x + tx, y + ty, z + tz]
    }

    /// Applies the linear transform to a direction vector.
    pub fn transform_vector3(self, vector: Vec3) -> Vec3 {
        self.transform_vector3_f64(vector.to_array().map(f64::from))
            .map(|value| value as f32)
            .into()
    }

    fn transform_vector3_f64(self, [x, y, z]: [f64; 3]) -> [f64; 3] {
        let [cx, cy, cz, _] = self.columns;
        std::array::from_fn(|row| {
            f64::from(cx[row]) * x + f64::from(cy[row]) * y + f64::from(cz[row]) * z
        })
    }

    /// Computes the determinant of the upper-left 3×3 linear block in `f64`.
    /// A negative determinant indicates a reflection of orientation.
    pub fn determinant3x3_f64(self) -> f64 {
        let columns = self.linear_columns_f64();
        determinant_from_cofactor(columns, cross3_f64(columns[1], columns[2]))
    }

    /// Returns the cofactor matrix of the upper-left 3×3 linear block in `f64`.
    /// The outer array indexes columns, as in [`Self::columns`].
    ///
    /// For an invertible block `A`, this is `det(A) * A⁻ᵀ`. The cofactors are also
    /// defined for singular blocks and map oriented area vectors.
    pub fn normal_cofactor_f64(self) -> [[f64; 3]; 3] {
        cofactor3_f64(self.linear_columns_f64())
    }

    /// Prepares reusable coefficients for transforming multiple normals.
    /// Returns `None` if the upper-left 3×3 linear block contains a non-finite value.
    pub fn normal_transform(self) -> Option<NormalTransform> {
        let columns = self.linear_columns_f64();
        if !columns.into_iter().flatten().all(f64::is_finite) {
            return None;
        }
        let cofactors = cofactor3_f64(columns);
        let determinant = determinant_from_cofactor(columns, cofactors[0]);
        Some(NormalTransform {
            cofactors,
            determinant,
        })
    }

    /// Transforms a normal direction by the linear block and returns a unit vector.
    ///
    /// Invertible blocks use the inverse-transpose direction, including its sign under
    /// reflection. A rank-two block uses the cofactor direction when it survives.
    /// Returns `None` for a zero or non-finite input normal, a non-finite linear block,
    /// or a normal whose transformed direction vanishes. Translation is ignored.
    pub fn transform_normal_f64(self, normal: [f64; 3]) -> Option<[f64; 3]> {
        self.normal_transform()?.transform_f64(normal)
    }

    /// Transforms a normal as in [`Self::transform_normal_f64`] and narrows the unit direction.
    pub fn transform_normal(self, normal: Vec3) -> Option<Vec3> {
        self.normal_transform()?.transform(normal)
    }

    fn linear_columns_f64(self) -> [[f64; 3]; 3] {
        let [x, y, z, _] = self.columns;
        [x, y, z].map(|[x, y, z, _]| [x, y, z].map(f64::from))
    }

    /// Multiplies two matrices. The right-hand transform acts first.
    pub fn mul_mat4(self, rhs: Self) -> Self {
        Self::from_cols_array_2d(rhs.columns.map(|column| {
            std::array::from_fn(|row| {
                self.columns
                    .iter()
                    .zip(column)
                    .map(|(lhs, rhs)| f64::from(lhs[row]) * f64::from(rhs))
                    .sum::<f64>() as f32
            })
        }))
    }

    /// Inverts the matrix, returning `None` for numerical singularity or a non-finite input or
    /// result. Pivot magnitudes are tested against column-scaled row norms, excluding translation
    /// from the norms of affine matrices.
    pub fn inverse(self) -> Option<Self> {
        const MIN_RELATIVE_PIVOT: f64 = 1e-12;
        if !self.is_finite() {
            return None;
        }

        let mut norm_columns = self.columns;
        if self.is_affine() {
            norm_columns[3] = Self::IDENTITY.columns[3];
        }
        let column_norms = norm_columns
            .map(|column| f64::from(column.into_iter().map(f32::abs).fold(0.0, f32::max)));
        if column_norms.contains(&0.0) {
            return None;
        }
        let mut row_norms: [f64; 4] = std::array::from_fn(|row| {
            norm_columns
                .iter()
                .zip(column_norms)
                .map(|(column, norm)| f64::from(column[row]).abs() / norm)
                .fold(0.0, f64::max)
        });
        if row_norms.contains(&0.0) {
            return None;
        }

        let mut rows: [[f64; 8]; 4] = std::array::from_fn(|row| {
            let mut values = [0.0; 8];
            for (value, column) in values.iter_mut().zip(self.columns) {
                *value = f64::from(column[row]);
            }
            values[4 + row] = 1.0;
            values
        });
        for column in 0..4 {
            let (pivot, magnitude) = (column..4)
                .map(|row| {
                    let magnitude =
                        rows[row][column].abs() / (row_norms[row] * column_norms[column]);
                    (row, magnitude)
                })
                .max_by(|(_, left), (_, right)| left.total_cmp(right))?;
            if !magnitude.is_finite() || magnitude <= MIN_RELATIVE_PIVOT {
                return None;
            }
            rows.swap(column, pivot);
            row_norms.swap(column, pivot);
            let pivot_row = rows[column];
            let divisor = pivot_row[column];
            rows[column] = pivot_row.map(|value| value / divisor);
            for (index, row) in rows.iter_mut().enumerate() {
                let coefficient = row[column];
                if index == column || coefficient == 0.0 {
                    continue;
                }
                // Subtract the products before division to preserve exact cancellations.
                for (value, pivot_value) in row.iter_mut().zip(pivot_row) {
                    *value = (*value * divisor - coefficient * pivot_value) / divisor;
                }
                row[column] = 0.0;
            }
        }

        let inverse = Self::from_cols_array_2d(std::array::from_fn(|column| {
            std::array::from_fn(|row| rows[row][4 + column] as f32)
        }));
        inverse.is_finite().then_some(inverse)
    }
}

impl Default for Mat4 {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Mul for Mat4 {
    type Output = Self;

    fn mul(self, rhs: Self) -> Self {
        self.mul_mat4(rhs)
    }
}

impl From<[[f32; 4]; 4]> for Mat4 {
    fn from(columns: [[f32; 4]; 4]) -> Self {
        Self::from_cols_array_2d(columns)
    }
}

impl From<Mat4> for [[f32; 4]; 4] {
    fn from(matrix: Mat4) -> Self {
        matrix.to_cols_array_2d()
    }
}

impl From<[f32; 16]> for Mat4 {
    fn from(columns: [f32; 16]) -> Self {
        Self::from_cols_array_2d(std::array::from_fn(|column| {
            std::array::from_fn(|row| columns[4 * column + row])
        }))
    }
}

impl From<Mat4> for [f32; 16] {
    fn from(matrix: Mat4) -> Self {
        std::array::from_fn(|index| matrix.columns[index / 4][index % 4])
    }
}

/// Reusable normal transformation derived from a matrix's linear block.
#[derive(Debug, Clone, Copy)]
pub struct NormalTransform {
    cofactors: [[f64; 3]; 3],
    determinant: f64,
}

impl NormalTransform {
    /// Reports whether the linear block has no inverse.
    pub fn is_singular(&self) -> bool {
        self.determinant == 0.0
    }

    /// Reports whether the linear block reverses orientation.
    pub fn is_reflected(&self) -> bool {
        self.determinant < 0.0
    }

    /// Transforms a direction as in [`Mat4::transform_normal_f64`].
    pub fn transform_f64(&self, normal: [f64; 3]) -> Option<[f64; 3]> {
        if !normal.into_iter().all(f64::is_finite) {
            return None;
        }
        let [a, b, c] = self.cofactors;
        let apply = |[x, y, z]: [f64; 3]| {
            std::array::from_fn(|row| {
                let (sum, residual) = two_sum(a[row] * x, b[row] * y);
                (sum + c[row] * z) + residual
            })
        };
        let mut direction = apply(normal);
        let mut scale = max_abs3(direction);
        if scale < f64::MIN_POSITIVE || !direction.into_iter().all(f64::is_finite) {
            // Rescale extreme inputs using only the lanes that can affect the result.
            let contributing = std::array::from_fn(|axis| {
                if self.cofactors[axis] == [0.0; 3] {
                    0.0
                } else {
                    normal[axis]
                }
            });
            let input_scale = max_abs3(contributing);
            if input_scale == 0.0 {
                return None;
            }
            // A binary scale preserves cancellation between representable terms.
            let exponent = input_scale.to_bits() & f64::INFINITY.to_bits();
            let power_of_two = f64::from_bits(exponent).max(f64::MIN_POSITIVE);
            let scaled = apply(contributing.map(|value| value / power_of_two));
            if scaled != [0.0; 3] {
                direction = scaled;
                scale = max_abs3(direction);
            }
        }
        if scale == 0.0 {
            return None;
        }

        let direction = direction.map(|value| value / scale);
        let length = dot3_f64(direction, direction).sqrt();
        if !length.is_finite() {
            return None;
        }
        let divisor = if self.is_reflected() { -length } else { length };
        Some(direction.map(|value| value / divisor))
    }

    /// Transforms a direction and narrows the normalized result to `f32`.
    pub fn transform(&self, normal: Vec3) -> Option<Vec3> {
        self.transform_f64(normal.to_array().map(f64::from))
            .map(|direction| Vec3::from_array(direction.map(|value| value as f32)))
    }
}

fn cross3_f64([x, y, z]: [f64; 3], [u, v, w]: [f64; 3]) -> [f64; 3] {
    [y * w - z * v, z * u - x * w, x * v - y * u]
}

fn cofactor3_f64([x, y, z]: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    [cross3_f64(y, z), cross3_f64(z, x), cross3_f64(x, y)]
}

fn dot3_f64([x, y, z]: [f64; 3], [u, v, w]: [f64; 3]) -> f64 {
    x * u + y * v + z * w
}

fn max_abs3([x, y, z]: [f64; 3]) -> f64 {
    x.abs().max(y.abs()).max(z.abs())
}

fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let sum = a + b;
    let virtual_b = sum - a;
    let residual = (a - (sum - virtual_b)) + (b - virtual_b);
    (sum, residual)
}

fn determinant_from_cofactor(columns: [[f64; 3]; 3], cofactor: [f64; 3]) -> f64 {
    let [x, y, z] = columns;
    let estimate = dot3_f64(x, cofactor);
    if !estimate.is_finite() || cofactor == [0.0; 3] {
        return estimate;
    }

    // Bound the rounding error in the minors, dot products, and final sum.
    let bound = 16.0 * f64::EPSILON * max_abs3(x) * max_abs3(y) * max_abs3(z);
    if estimate.abs() > bound {
        estimate
    } else {
        determinant_with_compensation(columns)
    }
}

fn determinant_with_compensation([[ax, ay, az], [bx, by, bz], [cx, cy, cz]]: [[f64; 3]; 3]) -> f64 {
    let terms = [
        (ax, by, cz),
        (ay, bz, cx),
        (az, bx, cy),
        (-ax, bz, cy),
        (-ay, bx, cz),
        (-az, by, cx),
    ];
    let mut partials = [0.0_f64; 12];
    let mut count = 0;
    for (a, b, c) in terms {
        // The product of two widened f32 values is exact. Retain the rounding residual
        // of the third factor and of each addition so cancellation preserves the sign.
        let pair = a * b;
        let product = pair * c;
        for mut term in [product, pair.mul_add(c, -product)] {
            let mut kept = 0;
            for index in 0..count {
                let (sum, residual) = two_sum(term, partials[index]);
                if residual != 0.0 {
                    partials[kept] = residual;
                    kept += 1;
                }
                term = sum;
            }
            partials[kept] = term;
            count = kept + 1;
        }
    }
    partials[..count].iter().sum()
}

/// An axis-aligned bounding box with minimum and maximum corners.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "bytemuck", derive(bytemuck::Pod, bytemuck::Zeroable))]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Aabb {
    /// Component-wise lower corner.
    pub min: Vec3,
    /// Component-wise upper corner.
    pub max: Vec3,
}

impl Aabb {
    /// Stores the corners as supplied. Use [`Self::is_valid`] to check them.
    pub const fn new(min: Vec3, max: Vec3) -> Self {
        Self { min, max }
    }

    /// Checks that both corners are finite and each minimum is at most its maximum.
    pub fn is_valid(self) -> bool {
        self.min.is_finite()
            && self.max.is_finite()
            && self
                .min
                .to_array()
                .into_iter()
                .zip(self.max.to_array())
                .all(|(min, max)| min <= max)
    }

    /// Returns the smallest box containing two valid boxes.
    pub fn union(self, other: Self) -> Self {
        let [min, max] = <[[f32; 3]; 2]>::from(self);
        let [other_min, other_max] = <[[f32; 3]; 2]>::from(other);
        Self::new(
            std::array::from_fn(|axis| min[axis].min(other_min[axis])).into(),
            std::array::from_fn(|axis| max[axis].max(other_max[axis])).into(),
        )
    }

    /// Extends a valid box to include one finite point.
    pub fn extend_point(self, point: Vec3) -> Self {
        self.union(Self::new(point, point))
    }

    /// Encloses the points, returning `None` for an empty input or any non-finite point.
    pub fn from_points(points: impl IntoIterator<Item = Vec3>) -> Option<Self> {
        let mut points = points.into_iter();
        let first = points.next()?;
        if !first.is_finite() {
            return None;
        }
        points.try_fold(Self::new(first, first), |bounds, point| {
            point.is_finite().then(|| bounds.extend_point(point))
        })
    }

    /// Returns the midpoint between the corners along each axis.
    pub fn center(self) -> Vec3 {
        Vec3::new(
            self.min.x.midpoint(self.max.x),
            self.min.y.midpoint(self.max.y),
            self.min.z.midpoint(self.max.z),
        )
    }

    /// The full width along each axis.
    pub fn extents(self) -> Vec3 {
        self.max - self.min
    }

    /// Returns a finite enclosing box when both endpoints fit in `f32`.
    pub fn try_from_f64_extrema(min: [f64; 3], max: [f64; 3]) -> Option<Self> {
        let bounds = Self::from_f64_extrema(min, max);
        (bounds.min.is_finite()
            && bounds.max.is_finite()
            && min.into_iter().zip(max).all(|(min, max)| min <= max))
        .then_some(bounds)
    }

    /// Encloses high-precision bounds by rounding each endpoint outward.
    pub fn from_f64_extrema(min: [f64; 3], max: [f64; 3]) -> Self {
        Self {
            min: min
                .map(|value| {
                    let rounded = value as f32;
                    if f64::from(rounded) > value {
                        rounded.next_down()
                    } else {
                        rounded
                    }
                })
                .into(),
            max: max
                .map(|value| {
                    let rounded = value as f32;
                    if f64::from(rounded) < value {
                        rounded.next_up()
                    } else {
                        rounded
                    }
                })
                .into(),
        }
    }
}

impl From<[[f32; 3]; 2]> for Aabb {
    fn from([min, max]: [[f32; 3]; 2]) -> Self {
        Self::new(min.into(), max.into())
    }
}

impl From<Aabb> for [[f32; 3]; 2] {
    fn from(bounds: Aabb) -> Self {
        [bounds.min.into(), bounds.max.into()]
    }
}

impl From<[f32; 6]> for Aabb {
    fn from([min_x, min_y, min_z, max_x, max_y, max_z]: [f32; 6]) -> Self {
        Self::from([[min_x, min_y, min_z], [max_x, max_y, max_z]])
    }
}

impl From<Aabb> for [f32; 6] {
    fn from(bounds: Aabb) -> Self {
        let [[min_x, min_y, min_z], [max_x, max_y, max_z]] = <[[f32; 3]; 2]>::from(bounds);
        [min_x, min_y, min_z, max_x, max_y, max_z]
    }
}

#[cfg(feature = "mint")]
mod mint_conversions {
    use super::{Mat4, Quat, Vec2, Vec3, Vec4};

    macro_rules! via_array {
        ($baozi:ty, $mint:ty, $array:ty) => {
            impl From<$mint> for $baozi {
                fn from(value: $mint) -> Self {
                    Self::from(<$array>::from(value))
                }
            }

            impl From<$baozi> for $mint {
                fn from(value: $baozi) -> Self {
                    Self::from(<$array>::from(value))
                }
            }

            impl mint::IntoMint for $baozi {
                type MintType = $mint;
            }
        };
    }

    via_array!(Vec2, mint::Vector2<f32>, [f32; 2]);
    via_array!(Vec3, mint::Vector3<f32>, [f32; 3]);
    via_array!(Vec4, mint::Vector4<f32>, [f32; 4]);
    via_array!(Quat, mint::Quaternion<f32>, [f32; 4]);
    via_array!(Mat4, mint::ColumnMatrix4<f32>, [[f32; 4]; 4]);
}

#[cfg(feature = "glam")]
mod glam_conversions {
    use super::{Mat4, Quat, Vec2, Vec3, Vec4};

    macro_rules! via_array {
        ($name:ident) => {
            impl From<glam::$name> for $name {
                fn from(value: glam::$name) -> Self {
                    Self::from_array(value.to_array())
                }
            }

            impl From<$name> for glam::$name {
                fn from(value: $name) -> Self {
                    Self::from_array(value.to_array())
                }
            }
        };
    }

    via_array!(Vec2);
    via_array!(Vec3);
    via_array!(Vec4);
    via_array!(Quat);

    impl From<glam::Mat4> for Mat4 {
        fn from(value: glam::Mat4) -> Self {
            Self::from_cols_array_2d(value.to_cols_array_2d())
        }
    }

    impl From<Mat4> for glam::Mat4 {
        fn from(value: Mat4) -> Self {
            Self::from_cols_array_2d(&value.to_cols_array_2d())
        }
    }
}
