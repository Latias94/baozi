use super::{mat::Mat4, quat::Quat, vec::Vec3};

const MAX_TRS_COSINE: f64 = 1e-6;

/// Decomposes a column-major affine matrix into `(translation, unit_rotation_xyzw, scale)`
/// in `f64`. When `allow_shear` is `false`, rejects matrices whose nonzero linear columns are
/// not orthogonal within [`MAX_TRS_COSINE`].
pub(crate) fn decompose_affine_f64(
    columns: [[f64; 4]; 4],
    allow_shear: bool,
) -> Option<([f64; 3], [f64; 4], [f64; 3])> {
    if !columns.into_iter().flatten().all(f64::is_finite) {
        return None;
    }
    if columns.map(|column| column[3]) != [0.0, 0.0, 0.0, 1.0] {
        return None;
    }
    let linear = [
        [columns[0][0], columns[0][1], columns[0][2]],
        [columns[1][0], columns[1][1], columns[1][2]],
        [columns[2][0], columns[2][1], columns[2][2]],
    ];
    if !allow_shear && !columns_orthogonal_f64(linear) {
        return None;
    }

    let mut axes = [[0.0; 3]; 3];
    let mut lengths = [0.0; 3];
    for (i, column) in linear.into_iter().enumerate() {
        let Some((col_len, unit_col)) = norm_and_unit3(column) else {
            if column != [0.0; 3] {
                return None;
            }
            continue;
        };
        // Orthogonalize the scaled unit direction so extreme column magnitudes (e.g. 1e200 or
        // 1e-200) never overflow or underflow intermediate dot products.
        let mut orthogonal = unit_col;
        for &prior in &axes[..i] {
            let proj = dot3(orthogonal, prior);
            orthogonal = sub3(orthogonal, scale3(prior, proj));
        }
        let Some((ortho_ratio, unit_ortho)) = norm_and_unit3(orthogonal) else {
            continue;
        };
        if ortho_ratio > 8.0 * f64::EPSILON {
            let length = col_len * ortho_ratio;
            if !length.is_finite() {
                return None;
            }
            lengths[i] = length;
            axes[i] = unit_ortho;
        }
    }

    let rank = axes.iter().filter(|&&axis| axis != [0.0; 3]).count();
    let rotation = match rank {
        0 => [0.0, 0.0, 0.0, 1.0],
        1 => {
            let present = axes
                .iter()
                .position(|&axis| axis != [0.0; 3])
                .expect("one nonzero axis");
            let next = (present + 1) % 3;
            axes[next] = any_orthonormal_vector(axes[present]);
            axes[(present + 2) % 3] = normalize3(cross3(axes[present], axes[next]))?;
            quat_from_orthonormal_cols(axes)?
        }
        2 => {
            let absent = axes
                .iter()
                .position(|&axis| axis == [0.0; 3])
                .expect("one zero axis");
            axes[absent] = normalize3(cross3(axes[(absent + 1) % 3], axes[(absent + 2) % 3]))?;
            quat_from_orthonormal_cols(axes)?
        }
        _ => {
            let back = normalize3(cross3(axes[0], axes[1]))?;
            lengths[2] = lengths[2].copysign(dot3(back, axes[2]));
            axes[2] = back;
            quat_from_orthonormal_cols(axes)?
        }
    };

    let translation = [columns[3][0], columns[3][1], columns[3][2]];
    if !translation.into_iter().all(f64::is_finite)
        || !rotation.into_iter().all(f64::is_finite)
        || !lengths.into_iter().all(f64::is_finite)
    {
        return None;
    }
    Some((translation, rotation, lengths))
}

pub(crate) fn decompose_mat4(matrix: Mat4, allow_shear: bool) -> Option<(Vec3, Quat, Vec3)> {
    let columns = matrix.columns.map(|col| col.map(f64::from));
    let (translation, rotation, scale) = decompose_affine_f64(columns, allow_shear)?;
    let translation = Vec3::from_array(translation.map(|v| v as f32));
    let rotation = Quat::from_array(rotation.map(|v| v as f32)).normalize()?;
    let scale = Vec3::from_array(scale.map(|v| v as f32));
    (translation.is_finite() && rotation.is_finite() && scale.is_finite()).then_some((
        translation,
        rotation,
        scale,
    ))
}

fn columns_orthogonal_f64(columns: [[f64; 3]; 3]) -> bool {
    let mut directions = [[0.0; 3]; 3];
    for (index, column) in columns.into_iter().enumerate() {
        if column == [0.0; 3] {
            continue;
        }
        let Some((_, unit)) = norm_and_unit3(column) else {
            return false;
        };
        directions[index] = unit;
    }
    [(0, 1), (0, 2), (1, 2)]
        .into_iter()
        .all(|(left, right)| dot3(directions[left], directions[right]).abs() <= MAX_TRS_COSINE)
}

fn quat_from_orthonormal_cols(cols: [[f64; 3]; 3]) -> Option<[f64; 4]> {
    let m00 = cols[0][0];
    let m10 = cols[0][1];
    let m20 = cols[0][2];
    let m01 = cols[1][0];
    let m11 = cols[1][1];
    let m21 = cols[1][2];
    let m02 = cols[2][0];
    let m12 = cols[2][1];
    let m22 = cols[2][2];

    let trace = m00 + m11 + m22;
    let raw = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [(m21 - m12) / s, (m02 - m20) / s, (m10 - m01) / s, 0.25 * s]
    } else if m00 >= m11 && m00 >= m22 {
        let s = (1.0 + m00 - m11 - m22).max(0.0).sqrt() * 2.0;
        if s == 0.0 {
            return None;
        }
        [0.25 * s, (m10 + m01) / s, (m02 + m20) / s, (m21 - m12) / s]
    } else if m11 >= m22 {
        let s = (1.0 + m11 - m00 - m22).max(0.0).sqrt() * 2.0;
        if s == 0.0 {
            return None;
        }
        [(m10 + m01) / s, 0.25 * s, (m21 + m12) / s, (m02 - m20) / s]
    } else {
        let s = (1.0 + m22 - m00 - m11).max(0.0).sqrt() * 2.0;
        if s == 0.0 {
            return None;
        }
        [(m02 + m20) / s, (m21 + m12) / s, 0.25 * s, (m10 - m01) / s]
    };
    let peak = raw.into_iter().map(f64::abs).fold(0.0_f64, f64::max);
    if peak == 0.0 || !peak.is_finite() {
        return None;
    }
    let scaled = raw.map(|v| v / peak);
    let norm = scaled.into_iter().map(|v| v * v).sum::<f64>().sqrt();
    (norm > 0.0 && norm.is_finite()).then(|| scaled.map(|v| v / norm))
}

fn any_orthonormal_vector(unit: [f64; 3]) -> [f64; 3] {
    let abs = unit.map(f64::abs);
    let basis = if abs[0] <= abs[1] && abs[0] <= abs[2] {
        [1.0, 0.0, 0.0]
    } else if abs[1] <= abs[2] {
        [0.0, 1.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    normalize3(cross3(unit, basis)).unwrap_or([0.0, 1.0, 0.0])
}

fn dot3([ax, ay, az]: [f64; 3], [bx, by, bz]: [f64; 3]) -> f64 {
    ax * bx + ay * by + az * bz
}

fn cross3([ax, ay, az]: [f64; 3], [bx, by, bz]: [f64; 3]) -> [f64; 3] {
    [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx]
}

fn sub3([ax, ay, az]: [f64; 3], [bx, by, bz]: [f64; 3]) -> [f64; 3] {
    [ax - bx, ay - by, az - bz]
}

fn scale3([x, y, z]: [f64; 3], factor: f64) -> [f64; 3] {
    [x * factor, y * factor, z * factor]
}

/// Computes `(length, unit_direction)` using peak scaling so extreme finite magnitudes
/// (e.g. `1e200` or `1e-200`) never overflow or underflow intermediate squares.
fn norm_and_unit3(v: [f64; 3]) -> Option<(f64, [f64; 3])> {
    let peak = v.into_iter().map(f64::abs).fold(0.0_f64, f64::max);
    if peak == 0.0 || !peak.is_finite() {
        return None;
    }
    let scaled = v.map(|c| c / peak);
    let scaled_len = dot3(scaled, scaled).sqrt();
    let length = peak * scaled_len;
    if !scaled_len.is_finite() || scaled_len == 0.0 || !length.is_finite() {
        return None;
    }
    Some((length, scaled.map(|c| c / scaled_len)))
}

fn normalize3(v: [f64; 3]) -> Option<[f64; 3]> {
    norm_and_unit3(v).map(|(_, unit)| unit)
}
