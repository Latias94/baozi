//! Double-precision vector and affine matrix algebra.

use crate::error::ModelError;

/// Cartesian vector or point.
pub type Vec3D = [f64; 3];
/// Row-major matrix acting on column vectors, with translation in the fourth column.
pub type Mat4D = [[f64; 4]; 4];

/// Identity affine matrix.
pub const IDENTITY: Mat4D = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

/// Adds two vectors.
pub fn add(a: Vec3D, b: Vec3D) -> Vec3D {
    std::array::from_fn(|i| a[i] + b[i])
}
/// Subtracts `b` from `a`.
pub fn sub(a: Vec3D, b: Vec3D) -> Vec3D {
    std::array::from_fn(|i| a[i] - b[i])
}
/// Multiplies a vector by a scalar.
pub fn mul_scalar(v: Vec3D, s: f64) -> Vec3D {
    v.map(|value| value * s)
}
/// Computes the scalar product.
pub fn dot(a: Vec3D, b: Vec3D) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
/// Computes the right-handed vector product.
pub fn cross(a: Vec3D, b: Vec3D) -> Vec3D {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
/// Computes the Euclidean norm.
pub fn length(v: Vec3D) -> f64 {
    v[0].hypot(v[1]).hypot(v[2])
}
/// Returns the unit direction of a finite nonzero vector.
pub fn normalize(v: Vec3D) -> Option<Vec3D> {
    let max = v.into_iter().map(f64::abs).fold(0.0, f64::max);
    if !is_finite(v) || max == 0.0 {
        return None;
    }
    let scaled = v.map(|value| value / max);
    Some(mul_scalar(scaled, 1.0 / length(scaled)))
}
/// Tests whether every component is finite.
pub fn is_finite(v: Vec3D) -> bool {
    v.into_iter().all(f64::is_finite)
}

pub(crate) fn transform_normal_from_inverse(inverse: &Mat4D, normal: Vec3D) -> Option<Vec3D> {
    normalize(std::array::from_fn(|axis| {
        dot(std::array::from_fn(|row| inverse[row][axis]), normal)
    }))
}
/// Converts negative zero to positive zero for stable serialization and geometric keys.
pub fn canonical_float(value: f64) -> f64 {
    if value == 0.0 { 0.0 } else { value }
}
/// Constructs a translation matrix.
pub fn translate(v: Vec3D) -> Mat4D {
    let mut mat = IDENTITY;
    for i in 0..3 {
        mat[i][3] = v[i];
    }
    mat
}
/// Constructs a non-uniform scale matrix.
pub fn scale(v: Vec3D) -> Mat4D {
    let mut mat = IDENTITY;
    for i in 0..3 {
        mat[i][i] = v[i];
    }
    mat
}
/// Constructs an extrinsic XYZ rotation in degrees, applying fixed axes X, Y, then Z.
pub fn rotate_deg(v: Vec3D) -> Mat4D {
    let [(sx, cx), (sy, cy), (sz, cz)] = v.map(|angle| angle.to_radians().sin_cos());
    [
        [cz * cy, cz * sy * sx - sz * cx, cz * sy * cx + sz * sx, 0.0],
        [sz * cy, sz * sy * sx + cz * cx, sz * sy * cx - cz * sx, 0.0],
        [-sy, cy * sx, cy * cx, 0.0],
        IDENTITY[3],
    ]
}
/// Composes translation, rotation and scale, applying scale first.
pub fn trs(translation: Vec3D, rotation_deg: Vec3D, scaling: Vec3D) -> Mat4D {
    mul(
        &translate(translation),
        &mul(&rotate_deg(rotation_deg), &scale(scaling)),
    )
}
/// Composes two matrices, applying `right` first.
pub fn mul(left: &Mat4D, right: &Mat4D) -> Mat4D {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..4).map(|k| left[i][k] * right[k][j]).sum()))
}
/// Transforms a position, including affine translation.
pub fn transform_point(mat: &Mat4D, point: Vec3D) -> Vec3D {
    add(transform_vec(mat, point), [mat[0][3], mat[1][3], mat[2][3]])
}
/// Transforms a direction using the linear part of the matrix.
pub fn transform_vec(mat: &Mat4D, v: Vec3D) -> Vec3D {
    std::array::from_fn(|i| dot([mat[i][0], mat[i][1], mat[i][2]], v))
}
/// Computes the determinant of the linear part of the matrix.
pub fn det3(mat: &Mat4D) -> f64 {
    let [a, b, c] = linear_rows(mat);
    dot(a, cross(b, c))
}

fn linear_rows(mat: &Mat4D) -> [Vec3D; 3] {
    std::array::from_fn(|i| [mat[i][0], mat[i][1], mat[i][2]])
}

/// Computes the affine inverse, rejecting non-affine and nearly singular matrices.
pub fn invert_affine(mat: &Mat4D) -> Result<Mat4D, ModelError> {
    let [a, b, c] = linear_rows(mat);
    let columns = [cross(b, c), cross(c, a), cross(a, b)];
    let det = dot(a, columns[0]);
    // The determinant relative to the product of the column lengths measures
    // how close the transformed axes are to being linearly dependent.
    let relative_det = (0..3).fold(det.abs(), |value, i| value / length([a[i], b[i], c[i]]));
    if mat[3] != IDENTITY[3]
        || !mat.iter().flatten().copied().all(f64::is_finite)
        || !det.is_finite()
        || det == 0.0
        || relative_det <= 1e-12
    {
        return Err(ModelError::singular_transform(
            "expected finite affine matrix with a nondegenerate linear part",
        ));
    }
    let mut inverse = IDENTITY;
    for (i, row) in inverse.iter_mut().enumerate().take(3) {
        for (j, column) in columns.iter().enumerate() {
            row[j] = column[i] / det;
        }
    }
    let offset = transform_vec(&inverse, [-mat[0][3], -mat[1][3], -mat[2][3]]);
    for i in 0..3 {
        inverse[i][3] = offset[i];
    }
    if !inverse.iter().flatten().copied().all(f64::is_finite) {
        return Err(ModelError::singular_transform("affine inverse overflowed"));
    }
    Ok(inverse)
}

/// Returns right, up and forward via Gram–Schmidt, preserving the supplied up direction.
pub fn orthonormal_frame(up: Vec3D, forward: Vec3D) -> Option<[Vec3D; 3]> {
    let up = normalize(up)?;
    let forward = normalize(forward)?;
    let perpendicular = cross(up, forward);
    if length(perpendicular) <= 1e-8 {
        return None;
    }
    let right = normalize(perpendicular)?;
    Some([right, up, cross(right, up)])
}

// Canonical geometric identity on finite positions, including signed zero.
pub(crate) fn position_key(point: Vec3D) -> [u64; 3] {
    point.map(|v| canonical_float(v).to_bits())
}
