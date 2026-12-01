use baozi_core::Quat;
#[cfg(any(feature = "mjcf", test))]
use baozi_core::Vec3;
use baozi_import::ImportError;

use crate::invalid;

#[cfg(any(feature = "urdf", test))]
pub(crate) fn urdf(rpy: [f32; 3]) -> Result<Quat, ImportError> {
    // Fixed-axis roll, pitch, yaw compose as Rz * Ry * Rx.
    euler(rpy, "XYZ", false)
}

#[cfg(any(feature = "mjcf", test))]
pub(crate) fn quat([w, x, y, z]: [f32; 4]) -> Result<Quat, ImportError> {
    Quat::from_xyzw(x, y, z, w)
        .normalize()
        .ok_or_else(|| invalid("quaternion must be finite and nonzero"))
}

pub(crate) fn euler(angles: [f32; 3], sequence: &str, degrees: bool) -> Result<Quat, ImportError> {
    let axes: [u8; 3] = sequence
        .as_bytes()
        .try_into()
        .map_err(|_| invalid("Euler sequence must contain exactly three axes"))?;
    let mut result = Quat::IDENTITY;
    for (axis, angle) in axes.into_iter().zip(angles) {
        let index = match axis.to_ascii_lowercase() {
            b'x' => 0,
            b'y' => 1,
            b'z' => 2,
            _ => return Err(invalid("Euler axes must be x, y, z, X, Y, or Z")),
        };
        let (sin, cos) = half_angle(angle, degrees)?.sin_cos();
        let mut rotation = [0.0, 0.0, 0.0, cos as f32];
        rotation[index] = sin as f32;
        let rotation = Quat::from_array(rotation);
        result = if axis.is_ascii_lowercase() {
            result * rotation
        } else {
            rotation * result
        };
    }
    result
        .normalize()
        .ok_or_else(|| invalid("Euler sequence does not produce a finite rotation"))
}

#[cfg(any(feature = "mjcf", test))]
pub(crate) fn axisangle([x, y, z, angle]: [f32; 4], degrees: bool) -> Result<Quat, ImportError> {
    let axis = normalize([x, y, z].map(f64::from))
        .ok_or_else(|| invalid("axis-angle direction must be finite and nonzero"))?;
    let (sin, cos) = half_angle(angle, degrees)?.sin_cos();
    Ok(rotation(axis.map(|component| component * sin), cos))
}

#[cfg(any(feature = "mjcf", test))]
pub(crate) fn xyaxes([xx, xy, xz, yx, yy, yz]: [f32; 6]) -> Result<Quat, ImportError> {
    let x = [xx, xy, xz].map(f64::from);
    let y = [yx, yy, yz].map(f64::from);
    // Cross before normalizing so collinear inputs stay collinear and small
    // differences between nearly parallel axes survive.
    let z = normalize(cross(x, y))
        .ok_or_else(|| invalid("xyaxes must be finite and linearly independent"))?;
    let x = normalize(x).ok_or_else(|| invalid("x axis must be finite and nonzero"))?;
    let y = cross(z, x);
    Ok(from_basis([x, y, z]))
}

#[cfg(any(feature = "mjcf", test))]
pub(crate) fn zaxis(axis: [f32; 3]) -> Result<Quat, ImportError> {
    let direction = normalize(axis.map(f64::from))
        .ok_or_else(|| invalid("z axis must be finite and nonzero"))?;
    Ok(align_z(direction))
}

#[cfg(any(feature = "mjcf", test))]
pub(crate) fn fromto([x0, y0, z0, x1, y1, z1]: [f32; 6]) -> Result<(Vec3, f32, Quat), ImportError> {
    let start = [x0, y0, z0].map(f64::from);
    let end = [x1, y1, z1].map(f64::from);
    let delta = std::array::from_fn(|i| end[i] - start[i]);
    let distance = length(delta);
    if distance == 0.0 || !distance.is_finite() || distance > f64::from(f32::MAX) {
        return Err(invalid(
            "fromto endpoints must have a finite, nonzero f32 distance",
        ));
    }
    let center = Vec3::from_array(std::array::from_fn(|i| ((start[i] + end[i]) * 0.5) as f32));
    let direction = delta.map(|component| component / distance);
    Ok((center, distance as f32, align_z(direction)))
}

fn half_angle(angle: f32, degrees: bool) -> Result<f64, ImportError> {
    if !angle.is_finite() {
        return Err(invalid("rotation angle must be finite"));
    }
    let angle = f64::from(angle);
    // Reduce degrees before converting to radians so large angles keep their phase.
    let radians = if degrees {
        (angle % 720.0).to_radians()
    } else {
        angle
    };
    Ok(radians * 0.5)
}

#[cfg(any(feature = "mjcf", test))]
fn length(value: [f64; 3]) -> f64 {
    value.into_iter().map(|v| v * v).sum::<f64>().sqrt()
}

#[cfg(any(feature = "mjcf", test))]
fn normalize(value: [f64; 3]) -> Option<[f64; 3]> {
    let length = length(value);
    (length > 0.0 && length.is_finite()).then(|| value.map(|component| component / length))
}

#[cfg(any(feature = "mjcf", test))]
fn cross([ax, ay, az]: [f64; 3], [bx, by, bz]: [f64; 3]) -> [f64; 3] {
    [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx]
}

#[cfg(any(feature = "mjcf", test))]
fn rotation([x, y, z]: [f64; 3], w: f64) -> Quat {
    Quat::from_xyzw(x as f32, y as f32, z as f32, w as f32)
}

#[cfg(any(feature = "mjcf", test))]
fn align_z([x, y, z]: [f64; 3]) -> Quat {
    if z >= 0.0 {
        let cos = (0.5 * (1.0 + z)).sqrt();
        let scale = 0.5 / cos;
        return rotation([-y * scale, x * scale, 0.0], cos);
    }

    let radial = x.hypot(y);
    if radial == 0.0 {
        return Quat::from_xyzw(1.0, 0.0, 0.0, 0.0);
    }
    // Near -Z, recover the half-angle cosine from the transverse component.
    let sin = (0.5 * (1.0 - z)).sqrt();
    let scale = sin / radial;
    rotation([-y * scale, x * scale, 0.0], 0.5 * radial / sin)
}

#[cfg(any(feature = "mjcf", test))]
fn from_basis(basis: [[f64; 3]; 3]) -> Quat {
    let [x, y, z] = basis;
    let diagonal = [x[0], y[1], z[2]];
    let trace = diagonal.into_iter().sum::<f64>();
    if trace > 0.0 {
        let scale = 2.0 * (1.0 + trace).sqrt();
        let vector = [y[2] - z[1], z[0] - x[2], x[1] - y[0]];
        return rotation(vector.map(|component| component / scale), 0.25 * scale);
    }

    // At and around a half turn, the largest diagonal gives a stable divisor.
    let axis = if diagonal[0] >= diagonal[1] && diagonal[0] >= diagonal[2] {
        0
    } else if diagonal[1] >= diagonal[2] {
        1
    } else {
        2
    };
    let next = (axis + 1) % 3;
    let last = (axis + 2) % 3;
    let scale = 2.0 * (1.0 + diagonal[axis] - diagonal[next] - diagonal[last]).sqrt();
    let mut vector = [0.0; 3];
    vector[axis] = 0.25 * scale;
    vector[next] = (basis[axis][next] + basis[next][axis]) / scale;
    vector[last] = (basis[axis][last] + basis[last][axis]) / scale;
    rotation(vector, (basis[next][last] - basis[last][next]) / scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;

    const X: [f32; 3] = [1.0, 0.0, 0.0];
    const Y: [f32; 3] = [0.0, 1.0, 0.0];
    const Z: [f32; 3] = [0.0, 0.0, 1.0];

    fn rotate(q: Quat, [x, y, z]: [f32; 3]) -> [f32; 3] {
        let p = q * Quat::from_xyzw(x, y, z, 0.0) * q.conjugate();
        [p.x, p.y, p.z]
    }

    fn assert_rotation(q: Quat, input: [f32; 3], expected: [f32; 3]) {
        assert!((q.length() - 1.0).abs() < 1e-6);
        let actual = rotate(q, input);
        assert!(
            (Vec3::from(actual) - Vec3::from(expected)).length() < 1e-6,
            "{actual:?} != {expected:?}"
        );
    }

    #[test]
    fn euler_composes_fixed_moving_and_mixed_axes() {
        let rpy = urdf([FRAC_PI_2; 3]).unwrap();
        assert_rotation(rpy, X, [0.0, 0.0, -1.0]);
        assert_rotation(rpy, Y, Y);
        assert_rotation(rpy, Z, X);

        let angles = [90.0, 90.0, 0.0];
        assert_rotation(euler(angles, "xyz", true).unwrap(), X, Y);
        assert_rotation(euler(angles, "XYZ", true).unwrap(), X, [0.0, 0.0, -1.0]);
        let mixed = euler([90.0; 3], "zXy", true).unwrap();
        assert_rotation(mixed, X, Y);
        assert_rotation(mixed, Y, [-1.0, 0.0, 0.0]);
        assert_rotation(mixed, Z, Z);
        assert_rotation(
            euler([90.0, 0.0, 90.0], "xyx", true).unwrap(),
            Y,
            [0.0, -1.0, 0.0],
        );
    }

    #[test]
    fn quaternion_and_axisangle_accept_extreme_finite_scales() {
        let tiny = f32::from_bits(1);
        assert_rotation(quat([f32::MAX, f32::MAX, 0.0, 0.0]).unwrap(), Y, Z);
        assert_rotation(quat([0.0, 0.0, 0.0, tiny]).unwrap(), X, [-1.0, 0.0, 0.0]);
        assert_rotation(axisangle([0.0, tiny, 0.0, 90.0], true).unwrap(), Z, X);
        assert_rotation(
            axisangle([f32::MAX, 0.0, 0.0, FRAC_PI_2], false).unwrap(),
            Y,
            Z,
        );
        assert_rotation(axisangle([0.0, 0.0, 1.0, f32::MAX], true).unwrap(), X, X);
    }

    #[test]
    fn xyaxes_orthogonalizes_y_and_forms_a_right_handed_basis() {
        let tiny = f32::from_bits(1);
        let q = xyaxes([0.0, f32::MAX, 0.0, -tiny, tiny, 0.0]).unwrap();
        assert_rotation(q, X, Y);
        assert_rotation(q, Y, [-1.0, 0.0, 0.0]);
        assert_rotation(q, Z, Z);

        let q = xyaxes([f32::MAX, 0.0, 0.0, f32::MAX, 0.0, tiny]).unwrap();
        assert_rotation(q, X, X);
        assert_rotation(q, Y, Z);
        assert_rotation(q, Z, [0.0, -1.0, 0.0]);
        let half_turn = xyaxes([1.0, 0.0, 0.0, 0.0, -1.0, 0.0]).unwrap();
        assert_rotation(half_turn, Z, [0.0, 0.0, -1.0]);
    }

    #[test]
    fn zaxis_handles_parallel_and_nearly_opposite_directions() {
        assert_rotation(zaxis([0.0, 0.0, f32::MAX]).unwrap(), Z, Z);
        assert_rotation(
            zaxis([0.0, 0.0, -f32::from_bits(1)]).unwrap(),
            Z,
            [0.0, 0.0, -1.0],
        );
        let q = zaxis([1e-20, 0.0, -1.0]).unwrap();
        let [x, y, z] = rotate(q, Z);
        assert!((x / 1e-20 - 1.0).abs() < 1e-6);
        assert_eq!([y, z], [0.0, -1.0]);
    }

    #[test]
    fn fromto_computes_full_length_and_center_in_wide_precision() {
        let (center, distance, q) = fromto([f32::MAX, 0.0, 0.0, f32::MAX, 3.0, 4.0]).unwrap();
        assert_eq!(center, Vec3::new(f32::MAX, 1.5, 2.0));
        assert_eq!(distance, 5.0);
        assert_rotation(q, Z, [0.0, 0.6, 0.8]);

        let tiny = f32::from_bits(1);
        let (_, distance, q) = fromto([0.0, 0.0, tiny, 0.0, 0.0, 0.0]).unwrap();
        assert_eq!(distance, tiny);
        assert_rotation(q, Z, [0.0, 0.0, -1.0]);
    }

    #[test]
    fn rejects_invalid_or_degenerate_orientations() {
        assert!(urdf([f32::NAN, 0.0, 0.0]).is_err());
        assert!(quat([0.0; 4]).is_err());
        assert!(quat([f32::INFINITY, 0.0, 0.0, 0.0]).is_err());
        assert!(euler([0.0; 3], "xy", false).is_err());
        assert!(euler([0.0; 3], "xyQ", false).is_err());
        assert!(axisangle([0.0, 0.0, 0.0, 90.0], true).is_err());
        assert!(axisangle([1.0, 0.0, 0.0, f32::INFINITY], true).is_err());
        assert!(xyaxes([1.0, 3.0, 7.0, 3.0, 9.0, 21.0]).is_err());
        assert!(zaxis([0.0; 3]).is_err());
        assert!(zaxis([f32::NAN, 0.0, 0.0]).is_err());
        assert!(fromto([0.0; 6]).is_err());
        assert!(fromto([f32::NAN, 0.0, 0.0, 1.0, 0.0, 0.0]).is_err());
        assert!(fromto([-f32::MAX, 0.0, 0.0, f32::MAX, 0.0, 0.0]).is_err());
    }
}
