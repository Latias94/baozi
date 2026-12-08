use earcut::Earcut;

use crate::budget::{ModelLedger, overflow};
use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::math::{Vec3D, is_finite};
use crate::mesh::{PolyMesh, VertId};
use crate::socket::Aabb64;

use super::{checkpoint, reserve, rounded, same_winding, stable, triangle_normal};

// Earcut 0.4 uses 31 bits to encode each source vertex index.
pub(crate) const MAX_POLYGON_CORNERS: usize = i32::MAX as usize + 1;

pub(super) fn stabilizes_fan(
    vertex: VertId,
    candidate: Vec3D,
    fan: impl Iterator<Item = [VertId; 3]>,
    positions: &[Vec3D],
    control: CsgControl<'_>,
) -> Result<bool, ModelError> {
    let mut improved = false;
    for ids in fan {
        control.check()?;
        let before = ids.map(|id| positions[id.0 as usize]);
        let after = ids.map(|id| {
            if id == vertex {
                candidate
            } else {
                positions[id.0 as usize]
            }
        });
        if !same_winding(triangle_normal(before), triangle_normal(after)) {
            return Ok(false);
        }
        let [was_stable, is_stable] = [before, after].map(stable);
        if was_stable && !is_stable {
            return Ok(false);
        }
        improved |= !was_stable && is_stable;
    }
    Ok(improved)
}

pub(super) fn fan_is_clear(
    fan: impl Iterator<Item = [VertId; 3]> + Clone,
    surface: impl Iterator<Item = [VertId; 3]> + Clone,
    positions: &[Vec3D],
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<bool, ModelError> {
    for quantize in [false, true] {
        let points = |ids: [VertId; 3]| {
            ids.map(|id| {
                let point = positions[id.0 as usize];
                if quantize { rounded(point) } else { point }
            })
        };
        for ids in fan.clone() {
            let triangle = points(ids);
            if !triangle.into_iter().all(is_finite)
                || PolyMesh::sweep_projection(triangle).is_none()
            {
                continue;
            }
            let bounds = triangle_bounds(triangle);
            for (index, other) in surface.clone().enumerate() {
                checkpoint(control, index)?;
                ledger.charge_work(1)?;
                if other == ids {
                    continue;
                }
                let candidate = points(other);
                let aabb = triangle_bounds(candidate);
                if (0..3).any(|i| bounds.max[i] < aabb.min[i] || aabb.max[i] < bounds.min[i])
                    || !candidate.into_iter().all(is_finite)
                    || PolyMesh::sweep_projection(candidate).is_none()
                {
                    continue;
                }
                let mask = |from: [VertId; 3], against: [VertId; 3]| {
                    (0..3).fold(0, |mask, i| {
                        mask | (u8::from(against.contains(&from[i])) << i)
                    })
                };
                let shared = [mask(ids, other), mask(other, ids)];
                if PolyMesh::simplex_collision(&triangle, &candidate, Some(shared)) {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

fn triangle_bounds([a, b, c]: [Vec3D; 3]) -> Aabb64 {
    let mut bounds = Aabb64::from_point(a);
    bounds.expand(b);
    bounds.expand(c);
    bounds
}

// Match baozi_postprocess::Triangulate::polygons, including the quad diagonal.
// The exporter triangulates local f64 points before writing f32 positions.
pub(crate) fn triangulate(
    points: &mut [[f64; 3]],
    earcut: &mut Earcut<f64>,
    triangles: &mut Vec<usize>,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    triangles.clear();
    if let &[a, b, c] = &*points {
        if !collinear(a, b, c) {
            reserve(triangles, 3)?;
            triangles.extend([0, 1, 2]);
        }
        return Ok(());
    }
    let Some((axis, signed_area, area_terms)) = newell_projection(points, control)? else {
        return Ok(());
    };
    let projected = |i: usize| project(points[i], axis);
    let turn = |a, b, c| orient(projected(a), projected(b), projected(c));
    let sign = signed_area.signum();
    if points.len() == 4 {
        let turns =
            [0, 1, 2, 3].map(|corner| turn((corner + 3) % 4, corner, (corner + 1) % 4) * sign);
        let start = match turns.iter().filter(|&&area| area > 0.0).count() {
            4 => Some(0),
            3 => turns.iter().position(|&area| area < 0.0).filter(|&reflex| {
                let second = turn(reflex, (reflex + 2) % 4, (reflex + 3) % 4) * sign;
                let covered = turns[(reflex + 1) % 4] + second;
                second > 0.0 && covers_ring(covered, signed_area, area_terms, 4)
            }),
            _ => None,
        };
        if let Some(start) = start {
            let [first, next, opposite, previous] = [0, 1, 2, 3].map(|offset| (start + offset) % 4);
            reserve(triangles, 6)?;
            triangles.extend([first, next, opposite, first, opposite, previous]);
            return Ok(());
        }
    }

    let corner_count = (points.len() - 2).checked_mul(3).ok_or_else(overflow)?;
    reserve(triangles, corner_count)?;
    control.check()?;
    earcut.earcut((0..points.len()).map(projected), &[], triangles);
    control.check()?;

    let mut written = 0;
    let mut covered_area = 0.0;
    for i in (0..triangles.len()).step_by(3) {
        checkpoint(control, i / 3)?;
        let [a, b, c] = [triangles[i], triangles[i + 1], triangles[i + 2]];
        let area = turn(a, b, c);
        if area == 0.0 {
            continue;
        }
        let triangle = if area * sign < 0.0 {
            [a, c, b]
        } else {
            [a, b, c]
        };
        triangles[written..written + 3].copy_from_slice(&triangle);
        written += 3;
        covered_area += area.abs();
    }
    // Reject partial triangulations when projected triangle coverage disagrees with the ring.
    if covers_ring(covered_area, signed_area, area_terms, points.len()) {
        triangles.truncate(written);
    } else {
        triangles.clear();
    }
    Ok(())
}

fn covers_ring(covered: f64, signed_area: f64, area_terms: f64, corners: usize) -> bool {
    let rounding = (area_terms + covered) * (corners as f64 * 8.0 * f64::EPSILON);
    (covered - signed_area.abs()).abs() <= rounding
}

fn newell_projection(
    points: &mut [[f64; 3]],
    control: CsgControl<'_>,
) -> Result<Option<(usize, f64, f64)>, ModelError> {
    let origin = points[0];
    let mut extent = [0.0_f64; 3];
    for (i, point) in points.iter().enumerate() {
        checkpoint(control, i)?;
        for axis in 0..3 {
            extent[axis] = extent[axis].max((point[axis] - origin[axis]).abs());
        }
    }
    // Power-of-two normalization keeps Newell products representable across scales.
    let halve = extent.map(f64::is_infinite);
    let prescale = halve.map(|halve| if halve { 0.5 } else { 1.0 });
    let exponents = extent.map(|value| match value {
        0.0 => 0,
        f64::INFINITY => 1023,
        _ => binary_exponent(value),
    });
    let scales = exponents.map(power_of_two);
    let normalize = |point: [f64; 3]| {
        std::array::from_fn(|axis| {
            (point[axis] * prescale[axis] - origin[axis] * prescale[axis]) / scales[axis]
        })
    };
    let mut previous = normalize(points[points.len() - 1]);
    let mut normal = [0.0; 3];
    let mut area_terms = [0.0; 3];
    for (i, point) in points.iter_mut().enumerate() {
        checkpoint(control, i)?;
        *point = normalize(*point);
        // The cyclic cross sum is Newell's normal in the translated coordinates.
        for axis in 0..3 {
            let [a, b] = project(previous, axis);
            let [c, d] = project(*point, axis);
            normal[axis] += a * d - b * c;
            area_terms[axis] += (a * d).abs() + (b * c).abs();
        }
        previous = *point;
    }

    let axis_exponents =
        std::array::from_fn::<_, 3, _>(|axis| exponents[axis] + i32::from(halve[axis]));
    // Compare the physical normal components by their exponents and positive significands.
    let axis = (0..3)
        .filter(|&axis| normal[axis] != 0.0)
        .max_by_key(|&axis| {
            let (fraction, exponent) = binary_parts(normal[axis].abs());
            let exponent =
                exponent + axis_exponents[(axis + 1) % 3] + axis_exponents[(axis + 2) % 3];
            (exponent, fraction.to_bits())
        });
    Ok(axis.map(|axis| (axis, normal[axis], area_terms[axis])))
}

fn project(point: [f64; 3], axis: usize) -> [f64; 2] {
    [point[(axis + 1) % 3], point[(axis + 2) % 3]]
}

fn orient([ax, ay]: [f64; 2], [bx, by]: [f64; 2], [cx, cy]: [f64; 2]) -> f64 {
    (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)
}

fn collinear(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> bool {
    if ![a, b, c].into_iter().flatten().all(f64::is_finite) {
        return false;
    }
    // Retry from the other vertices in case a distant origin rounded away a short edge.
    collinear_from(a, b, c) && collinear_from(b, c, a) && collinear_from(c, a, b)
}

fn collinear_from(origin: [f64; 3], a: [f64; 3], b: [f64; 3]) -> bool {
    let mut u = std::array::from_fn::<_, 3, _>(|axis| a[axis] - origin[axis]);
    let mut v = std::array::from_fn::<_, 3, _>(|axis| b[axis] - origin[axis]);
    for axis in 0..3 {
        if !u[axis].is_finite() || !v[axis].is_finite() {
            u[axis] = a[axis] * 0.5 - origin[axis] * 0.5;
            v[axis] = b[axis] * 0.5 - origin[axis] * 0.5;
        }
    }
    [(1, 2), (2, 0), (0, 1)].into_iter().all(|(i, j)| {
        let (a, b, c, d) = (u[i], v[j], u[j], v[i]);
        if a == 0.0 || b == 0.0 {
            return c == 0.0 || d == 0.0;
        }
        c != 0.0 && d != 0.0 && a * b == c * d && scaled_product(a, b) == scaled_product(c, d)
    })
}

fn scaled_product(a: f64, b: f64) -> (i32, f64, f64) {
    // Compare the products that form a cross product before underflow or overflow.
    let (a, a_exp) = binary_parts(a);
    let (b, b_exp) = binary_parts(b);
    let product = a * b;
    let low = a.mul_add(b, -product);
    let exp = a_exp + b_exp;
    if product.abs() >= 2.0 {
        (exp + 1, product * 0.5, low * 0.5)
    } else {
        (exp, product, low)
    }
}

const SIGN: u64 = 1 << 63;
const FRACTION_BITS: u32 = 52;
const FRACTION: u64 = (1 << FRACTION_BITS) - 1;

fn binary_exponent(value: f64) -> i32 {
    let bits = value.to_bits() & !SIGN;
    match (bits >> FRACTION_BITS) as i32 {
        0 => 63 - bits.leading_zeros() as i32 - 1074,
        biased => biased - 1023,
    }
}

fn binary_parts(value: f64) -> (f64, i32) {
    let exponent = binary_exponent(value);
    let bits = value.to_bits();
    let shift = (-1022 - exponent).max(0);
    let fraction = ((bits & FRACTION) << shift) & FRACTION;
    let significand = f64::from_bits((bits & SIGN) | 1.0_f64.to_bits() | fraction);
    (significand, exponent)
}

fn power_of_two(exponent: i32) -> f64 {
    match exponent {
        ..=-1075 => 0.0,
        -1074..=-1023 => f64::from_bits(1 << (exponent + 1074)),
        -1022..=1023 => f64::from_bits(((exponent + 1023) as u64) << FRACTION_BITS),
        _ => f64::INFINITY,
    }
}
