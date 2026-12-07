use baozi_core::{RigidBodyKind, RigidBodyPhysics};

pub(crate) fn unit_axis(axis: [f64; 3]) -> Option<[f64; 3]> {
    let scale = axis.map(f64::abs).into_iter().fold(0.0, f64::max);
    if scale == 0.0 || !scale.is_finite() {
        return None;
    }
    let [x, y, z] = axis.map(|value| value / scale);
    let norm = x.hypot(y).hypot(z);
    norm.is_finite().then(|| [x / norm, y / norm, z / norm])
}

pub(crate) fn rigid_body(
    mass: f64,
    center_of_mass: [f64; 3],
    inertia: [f64; 6],
    rotation_columns: [[f64; 3]; 3],
) -> Option<RigidBodyPhysics> {
    if mass <= 0.0 {
        return None;
    }
    let tensor = rotate_tensor(inertia, rotation_columns);
    let body = RigidBodyPhysics::new(RigidBodyKind::Dynamic, mass, center_of_mass, tensor);
    body.is_valid().then_some(body)
}

fn rotate_tensor(inertia: [f64; 6], rotation_columns: [[f64; 3]; 3]) -> [f64; 6] {
    if rotation_columns == [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] {
        return inertia;
    }
    // Scale the sums so rotating a very large finite tensor does not introduce
    // intermediate overflow where the final tensor is representable.
    let scale = inertia.map(f64::abs).into_iter().fold(0.0, f64::max);
    if scale == 0.0 {
        return inertia;
    }
    let [xx, yy, zz, xy, xz, yz] = inertia.map(|value| value / scale);
    let tensor = [[xx, xy, xz], [xy, yy, yz], [xz, yz, zz]];
    let rows: [[f64; 3]; 3] = std::array::from_fn(|row| rotation_columns.map(|col| col[row]));
    [(0, 0), (1, 1), (2, 2), (0, 1), (0, 2), (1, 2)]
        .map(|(i, j)| dot(rows[i], tensor.map(|row| dot(row, rows[j]))) * scale)
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[cfg(feature = "mjcf")]
pub(crate) fn rotation_columns(rotation: baozi_core::Quat) -> [[f64; 3]; 3] {
    let [x, y, z, w] = rotation.to_array().map(f64::from);
    let s = 2.0 / (x * x + y * y + z * z + w * w);
    [
        [
            1.0 - s * (y * y + z * z),
            s * (x * y + z * w),
            s * (x * z - y * w),
        ],
        [
            s * (x * y - z * w),
            1.0 - s * (x * x + z * z),
            s * (y * z + x * w),
        ],
        [
            s * (x * z + y * w),
            s * (y * z - x * w),
            1.0 - s * (x * x + y * y),
        ],
    ]
}
