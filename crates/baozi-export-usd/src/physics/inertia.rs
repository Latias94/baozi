use baozi_export::ExportError;
use glam::{DMat3, DQuat, DVec3};

use super::{narrow_vec3, quaternion};

const AXES: [DVec3; 3] = [DVec3::X, DVec3::Y, DVec3::Z];
const JACOBI_TOLERANCE: f64 = 1e-15;

/// Diagonalizes a symmetric tensor about the center of mass in stage units.
pub(super) fn principal(inertia: [f64; 6]) -> Result<([f32; 3], [f32; 4]), ExportError> {
    let scale = inertia.into_iter().map(f64::abs).fold(0.0, f64::max);
    if scale == 0.0 {
        return Ok(([0.0; 3], [1.0, 0.0, 0.0, 0.0]));
    }
    let [xx, yy, zz, xy, xz, yz] = inertia.map(|value| value / scale);
    let tensor = [[xx, xy, xz], [xy, yy, yz], [xz, yz, zz]];
    let trace = xx + yy + zz;
    let (mut values, vectors) = jacobi(tensor)?;
    if values[2] < 0.0 || trace <= 0.0 {
        return Err(ExportError::invalid_data(
            "OpenUSD inertia has a negative principal moment",
        ));
    }
    let tolerance = 1e-10 * trace;
    let bound = values[1] + values[2];
    if values[0] - bound > tolerance {
        return Err(ExportError::invalid_data(
            "OpenUSD principal moments violate the inertia triangle inequality",
        ));
    }
    let axes = canonical_frame(values, vectors, tolerance);
    values[0] = values[0].min(bound);
    let mut diagonal = narrow_vec3("physics:diagonalInertia", values.map(|value| value * scale))?;
    // Independent float rounding can move a boundary tensor outside the physical range.
    let bound = f64::from(diagonal[1]) + f64::from(diagonal[2]);
    if f64::from(diagonal[0]) > bound {
        let rounded = bound as f32;
        diagonal[0] = if f64::from(rounded) > bound {
            rounded.next_down()
        } else {
            rounded
        };
    }
    let orientation = quaternion(DQuat::from_mat3(&axes));
    verify_reconstruction(tensor, trace, scale, diagonal, orientation)?;
    Ok((diagonal, orientation))
}

fn jacobi(mut tensor: [[f64; 3]; 3]) -> Result<([f64; 3], [DVec3; 3]), ExportError> {
    let mut vectors = AXES;
    let off_diagonal = |tensor: [[f64; 3]; 3]| {
        tensor[0][1]
            .abs()
            .max(tensor[0][2].abs())
            .max(tensor[1][2].abs())
    };
    for _ in 0..32 {
        if off_diagonal(tensor) <= JACOBI_TOLERANCE {
            break;
        }
        for (left, right, remaining) in [(0, 1, 2), (0, 2, 1), (1, 2, 0)] {
            let coupling = tensor[left][right];
            if coupling.abs() <= JACOBI_TOLERANCE {
                continue;
            }
            let delta = (tensor[right][right] - tensor[left][left]) * 0.5;
            let tangent = coupling * delta.signum()
                / (delta.abs() + (delta * delta + coupling * coupling).sqrt());
            let cosine = (1.0 + tangent * tangent).sqrt().recip();
            let sine = tangent * cosine;
            let (other_left, other_right) = (tensor[left][remaining], tensor[right][remaining]);
            tensor[left][left] -= tangent * coupling;
            tensor[right][right] += tangent * coupling;
            tensor[left][right] = 0.0;
            tensor[right][left] = 0.0;
            tensor[left][remaining] = cosine * other_left - sine * other_right;
            tensor[right][remaining] = sine * other_left + cosine * other_right;
            tensor[remaining][left] = tensor[left][remaining];
            tensor[remaining][right] = tensor[right][remaining];
            let (before_left, before_right) = (vectors[left], vectors[right]);
            vectors[left] = cosine * before_left - sine * before_right;
            vectors[right] = sine * before_left + cosine * before_right;
        }
    }
    if off_diagonal(tensor) > JACOBI_TOLERANCE {
        return Err(ExportError::invalid_data(
            "OpenUSD inertia eigendecomposition did not converge",
        ));
    }
    let mut order = [0, 1, 2];
    order.sort_by(|&left, &right| tensor[right][right].total_cmp(&tensor[left][left]));
    Ok((
        order.map(|index| tensor[index][index]),
        order.map(|index| vectors[index]),
    ))
}

fn canonical_frame(moments: [f64; 3], mut columns: [DVec3; 3], gap: f64) -> DMat3 {
    let upper_pair = moments[0] - moments[1] <= gap;
    let lower_pair = moments[1] - moments[2] <= gap;
    if upper_pair && lower_pair {
        return DMat3::IDENTITY;
    }
    if upper_pair {
        columns[0] = first_in_plane(columns[2]);
        columns[1] = columns[2].cross(columns[0]);
    } else if lower_pair {
        columns[1] = first_in_plane(columns[0]);
    }
    let first = canonical_sign(columns[0].normalize());
    let second = canonical_sign((columns[1] - first * columns[1].dot(first)).normalize());
    DMat3::from_cols(first, second, first.cross(second))
}

/// Projects X, Y, then Z onto the repeated eigenspace in canonical axis order.
fn first_in_plane(normal: DVec3) -> DVec3 {
    AXES.into_iter()
        .map(|axis| normal.cross(axis).cross(normal))
        .find(|projected| projected.length_squared() > 1e-24)
        .expect("a plane contains a projection of a canonical axis")
        .normalize()
}

fn canonical_sign(vector: DVec3) -> DVec3 {
    let [x, y, z] = vector.abs().to_array();
    let largest = x.max(y).max(z);
    let selected = vector
        .to_array()
        .into_iter()
        .find(|value| largest - value.abs() <= 1e-14)
        .expect("nonzero unit eigenvector");
    if selected.is_sign_negative() {
        -vector
    } else {
        vector
    }
}

fn verify_reconstruction(
    tensor: [[f64; 3]; 3],
    trace: f64,
    scale: f64,
    diagonal: [f32; 3],
    orientation: [f32; 4],
) -> Result<(), ExportError> {
    let [w, x, y, z] = orientation.map(f64::from);
    let axes = DMat3::from_quat(DQuat::from_xyzw(x, y, z, w).normalize());
    let moments = DVec3::from_array(diagonal.map(|value| f64::from(value) / scale));
    let residual = axes * DMat3::from_diagonal(moments) * axes.transpose()
        - DMat3::from_cols_array_2d(&tensor);
    let error = residual
        .to_cols_array()
        .into_iter()
        .map(|value| value * value)
        .sum::<f64>()
        .sqrt();
    if error > 1e-6 * trace {
        return Err(ExportError::invalid_data(
            "OpenUSD principal axes do not reconstruct the inertia tensor",
        ));
    }
    Ok(())
}
