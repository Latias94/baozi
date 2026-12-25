use std::ops::Mul;

use super::{quat::Quat, vec::Vec3};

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

    /// Checks whether a finite affine matrix can be represented as `T * R * S` within
    /// floating-point tolerance. The linear columns must be orthogonal where nonzero.
    /// Signed scales and zero scales are allowed.
    pub fn is_trs_decomposable(self) -> bool {
        const MAX_COSINE: f64 = 1e-6;
        if !self.is_finite() || !self.is_affine() {
            return false;
        }
        let columns = self.linear_columns_f64();
        let lengths = columns.map(|column| dot3_f64(column, column).sqrt());
        let directions = std::array::from_fn::<_, 3, _>(|index| {
            let inverse = lengths[index].recip();
            if inverse.is_finite() {
                columns[index].map(|component| component * inverse)
            } else {
                [0.0; 3]
            }
        });
        [(0, 1), (0, 2), (1, 2)]
            .into_iter()
            .all(|(left, right)| dot3_f64(directions[left], directions[right]).abs() <= MAX_COSINE)
    }

    /// Decomposes a shear-free affine matrix into `(translation, unit_rotation, scale)` such
    /// that `Mat4::from_trs(translation, rotation, scale)` matches `self` within floating-point
    /// tolerance.
    ///
    /// Returns `None` if the matrix is non-finite, non-affine, has shear
    /// (`!self.is_trs_decomposable()`), or overflows `f32` scale.
    pub fn decompose_trs(self) -> Option<(Vec3, Quat, Vec3)> {
        super::decompose_mat4(self, false)
    }

    /// Decomposes a finite affine matrix into `(translation, unit_rotation, scale)`, removing
    /// any shear via Gram-Schmidt orthogonalization in `f64`.
    ///
    /// Returns `None` if the matrix is non-finite, non-affine, or overflows `f32` scale.
    pub fn decompose_trs_lossy(self) -> Option<(Vec3, Quat, Vec3)> {
        super::decompose_mat4(self, true)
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

    /// Applies the linear transform with F64 intermediates and output.
    pub fn transform_vector3_f64(self, [x, y, z]: [f64; 3]) -> [f64; 3] {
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

pub(crate) fn two_sum(a: f64, b: f64) -> (f64, f64) {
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
