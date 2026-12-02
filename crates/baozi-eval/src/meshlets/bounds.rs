use baozi_core::Positions;

use super::MeshletBounds;
use super::math::{Normal, Vector, cross, dot, length, max_abs, sub, unit};
use crate::EvalError;

const F32_MAX: f64 = f32::MAX as f64;
const ARITHMETIC_ERROR: f64 = 16.0 * f64::EPSILON;
const MIN_CONE_COSINE: f64 = 0.1;

pub(super) struct Plane {
    pub(super) point: Vector,
    pub(super) normal: Normal,
}

pub(super) fn compute(
    positions: &Positions,
    vertices: &[u32],
    planes: &[Plane],
    normal_sum: Vector,
    triangle_count: usize,
) -> Result<MeshletBounds, EvalError> {
    let points = || {
        vertices
            .iter()
            .map(|&vertex| positions.get_f64(vertex as usize))
    };
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    let mut low = [[0.0; 3]; 3];
    let mut high = [[0.0; 3]; 3];
    for point in points() {
        for (axis, value) in point.into_iter().enumerate() {
            if value < min[axis] {
                min[axis] = value;
                low[axis] = point;
            }
            if value > max[axis] {
                max[axis] = value;
                high[axis] = point;
            }
        }
    }
    let sphere_at = |center: Vector| {
        let center = center.map(|lane| lane.clamp(-F32_MAX, F32_MAX) as f32);
        let stored = center.map(f64::from);
        let radius = round_up_f32(
            points()
                .map(|point| distance_upper(point, stored))
                .fold(0.0, f64::max),
        );
        radius.is_finite().then_some((center, radius))
    };
    let center = std::array::from_fn(|axis| min[axis].midpoint(max[axis]));
    let (center, radius) = sphere_at(center)
        .or_else(|| {
            (0..3).find_map(|axis| {
                sphere_at(std::array::from_fn(|i| {
                    low[axis][i].midpoint(high[axis][i])
                }))
            })
        })
        // Asymmetric triangles near the representable limit can surround the origin
        // even when the box center and the axis-extrema midpoints all miss it.
        .or_else(|| sphere_at([0.0; 3]))
        .or_else(|| {
            let &[a, b, c] = vertices else { return None };
            triangle_center([a, b, c].map(|v| positions.get_f64(v as usize))).and_then(sphere_at)
        })
        .ok_or(EvalError::NonFinite("meshlet bounding sphere"))?;
    let center_f64 = center.map(f64::from);

    let mut bounds = MeshletBounds {
        center,
        radius,
        cone_apex: center,
        cone_axis: [0.0; 3],
        cone_cutoff: 1.0,
    };
    if planes.len() == triangle_count
        && let Some((axis, cutoff)) = normal_cone(planes, normal_sum)
        && let Some(apex) = conservative_apex(planes, center_f64, axis.map(f64::from))
    {
        bounds.cone_axis = axis;
        bounds.cone_cutoff = cutoff;
        bounds.cone_apex = apex;
    }
    Ok(bounds)
}

fn triangle_center([a, b, c]: [Vector; 3]) -> Option<Vector> {
    let (ab, ac) = (sub(b, a), sub(c, a));
    let scale = max_abs(ab).max(max_abs(ac));
    if !scale.is_finite() || scale == 0.0 {
        return None;
    }
    let ab = ab.map(|value| value / scale);
    let ac = ac.map(|value| value / scale);
    let bc = sub(ac, ab);
    let opposite = [dot(bc, bc), dot(ac, ac), dot(ab, ab)];
    for ([u, v], [p, q, r]) in [
        ([b, c], [0, 1, 2]),
        ([a, c], [1, 0, 2]),
        ([a, b], [2, 0, 1]),
    ] {
        if opposite[p] >= opposite[q] + opposite[r] {
            // The longest side is a diameter for right or obtuse triangles.
            return Some(std::array::from_fn(|i| u[i].midpoint(v[i])));
        }
    }
    let plane = cross(ab, ac);
    let denominator = 2.0 * dot(plane, plane);
    if denominator == 0.0 {
        return None;
    }
    let offset_ab = cross(ac, plane);
    let offset_ac = cross(plane, ab);
    let center = std::array::from_fn(|i| {
        let offset = (opposite[2] * offset_ab[i] + opposite[1] * offset_ac[i]) / denominator;
        a[i] + scale * offset
    });
    center.into_iter().all(f64::is_finite).then_some(center)
}

fn distance_upper(point: Vector, center: Vector) -> f64 {
    let delta = std::array::from_fn(|axis| {
        let a = point[axis].max(center[axis]);
        let b = point[axis].min(center[axis]);
        let diff = a - b;
        // Recover the residual of a + (-b) before rounding the component upward.
        let part = diff - a;
        let residual = (a - (diff - part)) - (b + part);
        if residual > 0.0 { diff.next_up() } else { diff }
    });
    if delta
        .into_iter()
        .filter(|&component| component > 0.0)
        .count()
        <= 1
    {
        return max_abs(delta);
    }
    (length(delta) * (1.0 + ARITHMETIC_ERROR)).next_up()
}

fn normal_cone(planes: &[Plane], normal_sum: Vector) -> Option<([f32; 3], f32)> {
    let axis = unit(normal_sum)?.map(|component| component as f32);
    let stored_axis = axis.map(f64::from);
    let axis_length = length(stored_axis);
    let axis_unit = stored_axis.map(|component| component / axis_length);
    let mut max_sine = 0.0_f64;
    for plane in planes {
        let error = plane.normal.error + ARITHMETIC_ERROR;
        let normal = plane.normal.direction;
        if dot(normal, axis_unit) - error <= MIN_CONE_COSINE {
            return None;
        }
        // The cross product gives sin(half_angle) even when cos(half_angle) rounds to one.
        max_sine = max_sine.max(length(cross(normal, axis_unit)) + error);
    }
    // Evaluate against the stored axis and leave slack for a single-precision dot product.
    let cutoff = round_up_f32(max_sine * axis_length.max(1.0) + 8.0 * f64::from(f32::EPSILON));
    (cutoff < 1.0).then_some((axis, cutoff))
}

fn conservative_apex(planes: &[Plane], center: Vector, axis: Vector) -> Option<[f32; 3]> {
    // Intersect center - t * axis with each back half-space, then check the stored f32 apex.
    let retreat = |point| {
        planes
            .iter()
            .map(|plane| plane.retreat(point, axis))
            .fold(0.0, f64::max)
    };
    let shifted = |point: Vector, distance| {
        let apex = std::array::from_fn(|i| (point[i] - axis[i] * distance) as f32);
        apex.into_iter().all(f32::is_finite).then_some(apex)
    };
    let apex = shifted(center, retreat(center))?;
    let stored = apex.map(f64::from);
    let correction = retreat(stored);
    if correction == 0.0 {
        return Some(apex);
    }

    // Allow for another f32 rounding step on each active axis, then validate again.
    let rounding_step = std::array::from_fn(|i| {
        let coordinate = apex[i].abs();
        if axis[i] == 0.0 {
            0.0
        } else {
            f64::from(coordinate.next_up().min(f32::MAX) - coordinate.next_down().max(0.0))
        }
    });
    let apex = shifted(stored, correction + length(rounding_step) / MIN_CONE_COSINE)?;
    (retreat(apex.map(f64::from)) == 0.0).then_some(apex)
}

impl Plane {
    fn retreat(&self, point: Vector, axis: Vector) -> f64 {
        let offset = sub(point, self.point);
        let scale = max_abs(offset);
        if scale == 0.0 {
            return 0.0;
        }
        let relative = offset.map(|component| component / scale);
        let error = self.normal.error + ARITHMETIC_ERROR;
        // The scaled offset has length at most sqrt(3). Bound plane error before rescaling.
        let upper = dot(relative, self.normal.direction) + 2.0 * error;
        if upper <= 0.0 {
            return 0.0;
        }
        let slope = dot(axis, self.normal.direction) - 2.0 * error;
        (upper * scale / slope).next_up()
    }
}

fn round_up_f32(value: f64) -> f32 {
    let rounded = value as f32;
    if f64::from(rounded) < value {
        rounded.next_up()
    } else {
        rounded
    }
}
