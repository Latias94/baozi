use baozi_core::{AuthoredTransform, Mat4, Quat, Vec3};

use crate::EvalError;

pub(crate) fn local_rotation(local: AuthoredTransform) -> Result<Quat, EvalError> {
    match local {
        AuthoredTransform::Trs { rotation, .. } => rotation.normalize().ok_or(
            EvalError::InvalidData("invalid VRM constraint local rotation"),
        ),
        AuthoredTransform::Matrix(matrix) => matrix_rotation(matrix),
        _ => Err(EvalError::Unsupported(
            "VRM constraint transform representation",
        )),
    }
}

pub(super) fn roll(rest: Quat, source_rest: Quat, source_live: Quat, axis: Vec3) -> Quat {
    let delta = rest.conjugate() * (source_live * source_rest.conjugate()) * rest;
    // Projecting onto the roll axis removes the shortest swing. A half turn about a
    // perpendicular axis has no defined twist, so it transfers zero twist.
    let along_axis = axis * axis.dot(Vec3::new(delta.x, delta.y, delta.z));
    let twist = Quat::from_xyzw(along_axis.x, along_axis.y, along_axis.z, delta.w);
    rest * twist.normalize_or_identity()
}

pub(super) fn aim(
    rest: Quat,
    axis: Vec3,
    local: AuthoredTransform,
    parent: Mat4,
    source: Mat4,
) -> Result<Quat, EvalError> {
    let [x, y, z, _] = local.to_matrix().columns[3];
    // Round both positions as world matrices do, then subtract in f64 to avoid overflow.
    let target_position = parent.transform_point3(Vec3::new(x, y, z)).to_array();
    let source_position = source.columns[3];
    let offset =
        std::array::from_fn(|i| f64::from(source_position[i]) - f64::from(target_position[i]));
    if !offset.into_iter().all(f64::is_finite) {
        return Err(EvalError::NonFinite("VRM aim direction"));
    }
    if offset == [0.0; 3] {
        return Ok(rest);
    }

    let determinant = parent.determinant3x3_f64();
    if determinant == 0.0 {
        return Err(EvalError::Unsupported(
            "VRM aim parent has a singular world transform",
        ));
    }
    // Bring the world-space direction into the parent frame. Its length does not matter,
    // so the adjugate needs only the determinant sign. This also handles parent scale.
    let direction = parent.normal_cofactor_f64().map(|column| {
        column
            .into_iter()
            .zip(offset)
            .map(|(a, b)| a * b)
            .sum::<f64>()
            * determinant.signum()
    });
    let to = unit(direction).ok_or(EvalError::InvalidData("VRM aim direction has no length"))?;
    let rest_matrix = Mat4::from_trs(Vec3::ZERO, rest, Vec3::ONE);
    let from = match local {
        AuthoredTransform::Trs { scale, .. } if axis.dot(axis * scale) < 0.0 => {
            rest_matrix.transform_vector3(-axis)
        }
        AuthoredTransform::Matrix(matrix) => {
            unit(matrix.transform_vector3(axis).to_array().map(f64::from))
                .ok_or(EvalError::InvalidData("VRM aim axis has no length"))?
        }
        _ => rest_matrix.transform_vector3(axis),
    };
    Ok(shortest_arc(from, to) * rest)
}

pub(crate) fn replace(
    local: AuthoredTransform,
    rest: Quat,
    rotation: Quat,
) -> Result<AuthoredTransform, EvalError> {
    match local {
        AuthoredTransform::Trs {
            translation, scale, ..
        } => Ok(AuthoredTransform::Trs {
            translation,
            rotation,
            scale,
        }),
        AuthoredTransform::Matrix(matrix) => {
            if rotation == rest || rotation == -rest {
                return Ok(local);
            }
            let delta = Mat4::from_trs(Vec3::ZERO, rotation * rest.conjugate(), Vec3::ONE);
            let mut result = delta * matrix;
            result.columns[3] = matrix.columns[3];
            if !result.is_finite() {
                return Err(EvalError::NonFinite("VRM constrained matrix"));
            }
            Ok(AuthoredTransform::Matrix(result))
        }
        _ => Err(EvalError::Unsupported(
            "VRM constraint transform representation",
        )),
    }
}

pub(crate) fn shortest_arc(from: Vec3, to: Vec3) -> Quat {
    let cross = from.cross(to);
    let dot = f64::from(from.dot(to));
    let cross = cross.to_array().map(f64::from);
    if let Some(axis) = unit(cross) {
        let (sin, cos) = (0.5 * length(cross).atan2(dot)).sin_cos();
        return Quat::from_xyzw(
            axis.x * sin as f32,
            axis.y * sin as f32,
            axis.z * sin as f32,
            cos as f32,
        );
    }
    if dot >= 0.0 {
        return Quat::IDENTITY;
    }
    // Opposite vectors allow any perpendicular axis. Use a deterministic one.
    let basis = if from.x.abs() < 0.9 {
        Vec3::new(1.0, 0.0, 0.0)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    };
    let axis = from.cross(basis).normalize_or_zero();
    Quat::from_xyzw(axis.x, axis.y, axis.z, 0.0)
}

fn unit(vector: [f64; 3]) -> Option<Vec3> {
    let norm = length(vector);
    (norm > 0.0 && norm.is_finite())
        .then(|| Vec3::from(vector.map(|component| (component / norm) as f32)))
}

fn length(vector: [f64; 3]) -> f64 {
    vector
        .into_iter()
        .map(|value| value * value)
        .sum::<f64>()
        .sqrt()
}

pub(crate) fn matrix_rotation(matrix: Mat4) -> Result<Quat, EvalError> {
    if !matrix.is_finite() || !matrix.is_affine() {
        return Err(EvalError::InvalidData(
            "invalid VRM constraint local matrix",
        ));
    }
    let [x, y, z, _] = matrix.columns;
    let [Some(x), Some(y), Some(z)] = [x, y, z].map(|[x, y, z, _]| unit([x, y, z].map(f64::from)))
    else {
        return Err(EvalError::Unsupported(
            "VRM constraint local matrix has a zero scale",
        ));
    };
    let tolerance = 64.0 * f32::EPSILON;
    if [x.dot(y), x.dot(z), y.dot(z)]
        .into_iter()
        .any(|dot| dot.abs() > tolerance)
    {
        return Err(EvalError::Unsupported(
            "VRM constraint local matrix has shear",
        ));
    }

    // glTF matrices do not identify a sign for each scale axis. Use a right-handed basis
    // with reflection, if any, carried by Z, while preserving the matrix in the sampled pose.
    let z = x.cross(y).normalize_or_zero();
    let y = z.cross(x);
    let trace = x.x + y.y + z.z;
    let rotation = if trace >= 0.0 {
        Quat::from_xyzw(y.z - z.y, z.x - x.z, x.y - y.x, 1.0 + trace)
    } else if x.x >= y.y && x.x >= z.z {
        Quat::from_xyzw(1.0 + x.x - y.y - z.z, x.y + y.x, x.z + z.x, y.z - z.y)
    } else if y.y >= z.z {
        Quat::from_xyzw(x.y + y.x, 1.0 - x.x + y.y - z.z, y.z + z.y, z.x - x.z)
    } else {
        Quat::from_xyzw(x.z + z.x, y.z + z.y, 1.0 - x.x - y.y + z.z, x.y - y.x)
    };
    rotation.normalize().ok_or(EvalError::InvalidData(
        "invalid VRM constraint matrix rotation",
    ))
}
