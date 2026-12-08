use baozi_import::ImportError;

use crate::invalid;

pub(crate) type Rotation = [f64; 4];
pub(crate) const IDENTITY: Rotation = [0.0, 0.0, 0.0, 1.0];

pub(crate) fn multiply([x, y, z, w]: Rotation, [a, b, c, d]: Rotation) -> Rotation {
    [
        w * a + x * d + y * c - z * b,
        w * b + y * d + z * a - x * c,
        w * c + z * d + x * b - y * a,
        w * d - x * a - y * b - z * c,
    ]
}

pub(crate) fn normalize_rotation(rotation: Rotation) -> Option<Rotation> {
    if !rotation.into_iter().all(f64::is_finite) {
        return None;
    }
    let peak = rotation.into_iter().map(f64::abs).fold(0.0, f64::max);
    if peak == 0.0 {
        return None;
    }
    let scaled = rotation.map(|lane| lane / peak);
    let length = scaled
        .into_iter()
        .map(|lane| lane * lane)
        .sum::<f64>()
        .sqrt();
    Some(scaled.map(|lane| lane / length))
}

#[cfg(any(feature = "urdf", test))]
pub(crate) fn urdf(rpy: [f64; 3]) -> Result<Rotation, ImportError> {
    // Fixed-axis roll, pitch, yaw compose as Rz * Ry * Rx.
    euler(rpy, "XYZ", false)
}

#[cfg(any(feature = "mjcf", test))]
pub(crate) fn quat([w, x, y, z]: [f64; 4]) -> Result<Rotation, ImportError> {
    normalize_rotation([x, y, z, w]).ok_or_else(|| invalid("quaternion must be finite and nonzero"))
}

pub(crate) fn euler(
    angles: [f64; 3],
    sequence: &str,
    degrees: bool,
) -> Result<Rotation, ImportError> {
    let axes: [u8; 3] = sequence
        .as_bytes()
        .try_into()
        .map_err(|_| invalid("Euler sequence must contain exactly three axes"))?;
    let mut result = IDENTITY;
    for (axis, angle) in axes.into_iter().zip(angles) {
        let index = match axis.to_ascii_lowercase() {
            b'x' => 0,
            b'y' => 1,
            b'z' => 2,
            _ => return Err(invalid("Euler axes must be x, y, z, X, Y, or Z")),
        };
        let (sin, cos) = half_angle(angle, degrees)?.sin_cos();
        let mut rotation = [0.0, 0.0, 0.0, cos];
        rotation[index] = sin;
        result = if axis.is_ascii_lowercase() {
            multiply(result, rotation)
        } else {
            multiply(rotation, result)
        };
    }
    normalize_rotation(result)
        .ok_or_else(|| invalid("Euler sequence does not produce a finite rotation"))
}

#[cfg(any(feature = "mjcf", test))]
pub(crate) fn axisangle(
    [x, y, z, angle]: [f64; 4],
    degrees: bool,
) -> Result<Rotation, ImportError> {
    let axis = normalize([x, y, z])
        .ok_or_else(|| invalid("axis-angle direction must be finite and nonzero"))?;
    let (sin, cos) = half_angle(angle, degrees)?.sin_cos();
    Ok(rotation(axis.map(|component| component * sin), cos))
}

#[cfg(any(feature = "mjcf", test))]
pub(crate) fn xyaxes([xx, xy, xz, yx, yy, yz]: [f64; 6]) -> Result<Rotation, ImportError> {
    let x = [xx, xy, xz];
    let y = [yx, yy, yz];
    // Cross before normalizing so collinear inputs stay collinear and small
    // differences between nearly parallel axes survive.
    let z = normalize(cross(x, y))
        .ok_or_else(|| invalid("xyaxes must be finite and linearly independent"))?;
    let x = normalize(x).ok_or_else(|| invalid("x axis must be finite and nonzero"))?;
    let y = cross(z, x);
    Ok(from_basis([x, y, z]))
}

#[cfg(any(feature = "mjcf", test))]
pub(crate) fn zaxis(axis: [f64; 3]) -> Result<Rotation, ImportError> {
    let direction = normalize(axis).ok_or_else(|| invalid("z axis must be finite and nonzero"))?;
    Ok(align_z(direction))
}

#[cfg(any(feature = "mjcf", test))]
pub(crate) fn fromto(
    [x0, y0, z0, x1, y1, z1]: [f64; 6],
) -> Result<([f64; 3], f64, Rotation), ImportError> {
    let start = [x0, y0, z0];
    let end = [x1, y1, z1];
    let delta = std::array::from_fn(|i| end[i] - start[i]);
    let distance = length(delta);
    if distance as f32 == 0.0 || !distance.is_finite() || distance > f64::from(f32::MAX) {
        return Err(invalid(
            "fromto endpoints must have a finite, nonzero f32 distance",
        ));
    }
    let center = std::array::from_fn(|i| start[i].midpoint(end[i]));
    let direction = delta.map(|component| component / distance);
    Ok((center, distance, align_z(direction)))
}

fn half_angle(angle: f64, degrees: bool) -> Result<f64, ImportError> {
    if !angle.is_finite() {
        return Err(invalid("rotation angle must be finite"));
    }
    // Reduce degrees before converting to radians so large angles keep their phase.
    let radians = if degrees {
        (angle % 720.0).to_radians()
    } else {
        angle
    };
    Ok(radians * 0.5)
}

#[cfg(any(feature = "mjcf", test))]
fn length([x, y, z]: [f64; 3]) -> f64 {
    x.hypot(y).hypot(z)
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
fn rotation([x, y, z]: [f64; 3], w: f64) -> Rotation {
    [x, y, z, w]
}

#[cfg(any(feature = "mjcf", test))]
fn align_z([x, y, z]: [f64; 3]) -> Rotation {
    if z >= 0.0 {
        let cos = (0.5 * (1.0 + z)).sqrt();
        let scale = 0.5 / cos;
        return rotation([-y * scale, x * scale, 0.0], cos);
    }

    let radial = x.hypot(y);
    if radial == 0.0 {
        return [1.0, 0.0, 0.0, 0.0];
    }
    // Near -Z, recover the half-angle cosine from the transverse component.
    let sin = (0.5 * (1.0 - z)).sqrt();
    let scale = sin / radial;
    rotation([-y * scale, x * scale, 0.0], 0.5 * radial / sin)
}

#[cfg(any(feature = "mjcf", test))]
fn from_basis(basis: [[f64; 3]; 3]) -> Rotation {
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
    use std::f64::consts::FRAC_PI_2;

    const F32_MAX: f64 = f32::MAX as f64;

    const X: [f64; 3] = [1.0, 0.0, 0.0];
    const Y: [f64; 3] = [0.0, 1.0, 0.0];
    const Z: [f64; 3] = [0.0, 0.0, 1.0];

    fn rotate([a, b, c, d]: Rotation, [x, y, z]: [f64; 3]) -> [f64; 3] {
        let [x, y, z, _] = multiply(multiply([a, b, c, d], [x, y, z, 0.0]), [-a, -b, -c, d]);
        [x, y, z]
    }

    fn assert_rotation(q: Rotation, input: [f64; 3], expected: [f64; 3]) {
        let norm = q.into_iter().map(|lane| lane * lane).sum::<f64>().sqrt();
        assert!((norm - 1.0).abs() < 1e-12);
        let actual = rotate(q, input);
        assert!(
            length(std::array::from_fn(|i| actual[i] - expected[i])) < 1e-12,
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
        let tiny = f64::from(f32::from_bits(1));
        assert_rotation(quat([F32_MAX, F32_MAX, 0.0, 0.0]).unwrap(), Y, Z);
        assert_rotation(quat([0.0, 0.0, 0.0, tiny]).unwrap(), X, [-1.0, 0.0, 0.0]);
        assert_rotation(axisangle([0.0, tiny, 0.0, 90.0], true).unwrap(), Z, X);
        assert_rotation(
            axisangle([F32_MAX, 0.0, 0.0, FRAC_PI_2], false).unwrap(),
            Y,
            Z,
        );
        assert_rotation(axisangle([0.0, 0.0, 1.0, F32_MAX], true).unwrap(), X, X);
    }

    #[test]
    fn xyaxes_orthogonalizes_y_and_forms_a_right_handed_basis() {
        let tiny = f64::from(f32::from_bits(1));
        let q = xyaxes([0.0, F32_MAX, 0.0, -tiny, tiny, 0.0]).unwrap();
        assert_rotation(q, X, Y);
        assert_rotation(q, Y, [-1.0, 0.0, 0.0]);
        assert_rotation(q, Z, Z);

        let q = xyaxes([F32_MAX, 0.0, 0.0, F32_MAX, 0.0, tiny]).unwrap();
        assert_rotation(q, X, X);
        assert_rotation(q, Y, Z);
        assert_rotation(q, Z, [0.0, -1.0, 0.0]);
        let half_turn = xyaxes([1.0, 0.0, 0.0, 0.0, -1.0, 0.0]).unwrap();
        assert_rotation(half_turn, Z, [0.0, 0.0, -1.0]);
    }

    #[test]
    fn zaxis_handles_parallel_and_nearly_opposite_directions() {
        assert_rotation(zaxis([0.0, 0.0, F32_MAX]).unwrap(), Z, Z);
        assert_rotation(
            zaxis([0.0, 0.0, -f64::from(f32::from_bits(1))]).unwrap(),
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
        let (center, distance, q) = fromto([F32_MAX, 0.0, 0.0, F32_MAX, 3.0, 4.0]).unwrap();
        assert_eq!(center, [F32_MAX, 1.5, 2.0]);
        assert_eq!(distance, 5.0);
        assert_rotation(q, Z, [0.0, 0.6, 0.8]);

        let tiny = f64::from(f32::from_bits(1));
        let (_, distance, q) = fromto([0.0, 0.0, tiny, 0.0, 0.0, 0.0]).unwrap();
        assert_eq!(distance, tiny);
        assert_rotation(q, Z, [0.0, 0.0, -1.0]);
    }

    #[test]
    fn rejects_invalid_or_degenerate_orientations() {
        assert!(urdf([f64::NAN, 0.0, 0.0]).is_err());
        assert!(quat([0.0; 4]).is_err());
        assert!(quat([f64::INFINITY, 0.0, 0.0, 0.0]).is_err());
        assert!(euler([0.0; 3], "xy", false).is_err());
        assert!(euler([0.0; 3], "xyQ", false).is_err());
        assert!(axisangle([0.0, 0.0, 0.0, 90.0], true).is_err());
        assert!(axisangle([1.0, 0.0, 0.0, f64::INFINITY], true).is_err());
        assert!(xyaxes([1.0, 3.0, 7.0, 3.0, 9.0, 21.0]).is_err());
        assert!(zaxis([0.0; 3]).is_err());
        assert!(zaxis([f64::NAN, 0.0, 0.0]).is_err());
        assert!(fromto([0.0; 6]).is_err());
        assert!(fromto([f64::NAN, 0.0, 0.0, 1.0, 0.0, 0.0]).is_err());
        assert!(fromto([-F32_MAX, 0.0, 0.0, F32_MAX, 0.0, 0.0]).is_err());
    }
}
