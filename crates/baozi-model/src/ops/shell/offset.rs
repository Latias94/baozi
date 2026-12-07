use super::invalid;
use super::surface::Plane;
use crate::budget::product;
use crate::csg::CsgControl;
use crate::math::{Vec3D, add, dot, is_finite, length, mul_scalar, sub};
use crate::{ModelError, ModelLedger};

const RANK_EPS: f64 = 1e-10;
const EXACT_EPS: f64 = 1e-9;
const REALIZED_EPS: f64 = 1e-8;
const QEF_EPS: f64 = 0.05;
const MITER_LIMIT: f64 = 3.;

pub(super) fn positions(
    point: Vec3D,
    planes: &[Plane],
    sharp: bool,
    thickness: f64,
    sides: [f64; 2],
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<[Vec3D; 2], ModelError> {
    control.check()?;
    ledger.charge_work(product(8, planes.len())?)?;
    let (exact, _) = independent_rows(planes, false, control)?;
    let approximate = !fits(planes, exact, EXACT_EPS, control)?;
    let direction = if approximate {
        if sharp || !one_smooth_group(planes, control)? {
            return Err(invalid(
                "incident offset planes have no common intersection",
            ));
        }
        ledger.charge_work(product(6, planes.len())?)?;
        let direction = qef(planes, control)?;
        if length(direction) > MITER_LIMIT || !fits(planes, direction, QEF_EPS, control)? {
            return Err(invalid("smooth shell offset exceeds the QEF limits"));
        }
        direction
    } else {
        exact
    };
    if length(direction) * sides[0].abs().max(sides[1].abs()) > MITER_LIMIT {
        return Err(invalid("shell offset exceeds the miter limit"));
    }
    let points = sides.map(|side| add(point, mul_scalar(direction, side * thickness)));
    let realized = points.map(|p| sub(p, point).map(|x| x / thickness));
    let wall = sub(points[0], points[1]).map(|x| x / thickness);
    if !points.into_iter().all(is_finite)
        || realized
            .into_iter()
            .any(|delta| !is_finite(delta) || length(delta) > MITER_LIMIT)
        || (approximate && length(wall) > MITER_LIMIT)
    {
        return Err(unresolved());
    }
    // Test the rounded coordinates themselves. A large translation can erase
    // a displacement even when the support solve has a tiny residual.
    for plane in planes {
        control.check()?;
        let distance = dot(plane.normal, wall);
        let tolerance = if approximate && !plane.fixed {
            QEF_EPS
        } else {
            REALIZED_EPS
        };
        if !within(distance, weight(plane), tolerance) || (!plane.fixed && distance <= 0.) {
            return Err(unresolved());
        }
        for (delta, side) in realized.into_iter().zip(sides) {
            let limit = if approximate && !plane.fixed {
                QEF_EPS * side.abs()
            } else {
                REALIZED_EPS
            };
            if !within(dot(plane.normal, delta), side * weight(plane), limit) {
                return Err(unresolved());
            }
        }
    }
    Ok(points)
}

fn unresolved() -> ModelError {
    invalid("wall thickness cannot be resolved at this vertex")
}

fn weight(plane: &Plane) -> f64 {
    if plane.fixed { 0. } else { 1. }
}

fn within(actual: f64, desired: f64, tolerance: f64) -> bool {
    actual.is_finite() && (actual - desired).abs() <= tolerance
}

fn fits(
    planes: &[Plane],
    offset: Vec3D,
    tolerance: f64,
    control: CsgControl<'_>,
) -> Result<bool, ModelError> {
    for plane in planes {
        control.check()?;
        let tolerance = if plane.fixed { EXACT_EPS } else { tolerance };
        if !within(dot(plane.normal, offset), weight(plane), tolerance) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn reject(mut v: Vec3D, axes: &[Vec3D]) -> Vec3D {
    for &axis in axes {
        v = sub(v, mul_scalar(axis, dot(v, axis)));
    }
    v
}

// Pivoted Gram–Schmidt produces the minimum-norm solution in the row space.
// The caller checks every original plane, including rows dependent on the pivots.
fn independent_rows(
    planes: &[Plane],
    fixed_only: bool,
    control: CsgControl<'_>,
) -> Result<(Vec3D, [Vec3D; 3]), ModelError> {
    let mut axes = [[0.; 3]; 3];
    let mut solution = [0.; 3];
    for rank in 0..3 {
        let mut best = RANK_EPS;
        let mut pivot = None;
        for plane in planes {
            control.check()?;
            if fixed_only && !plane.fixed {
                continue;
            }
            let basis = &axes[..rank];
            let residual = reject(reject(plane.normal, basis), basis);
            let norm = length(residual);
            if norm > best {
                best = norm;
                pivot = Some((plane, residual));
            }
        }
        let Some((plane, residual)) = pivot else {
            break;
        };
        let axis = mul_scalar(residual, 1. / best);
        axes[rank] = axis;
        let correction = (weight(plane) - dot(plane.normal, solution)) / dot(plane.normal, axis);
        solution = add(solution, mul_scalar(axis, correction));
    }
    Ok((solution, axes))
}

fn one_smooth_group(planes: &[Plane], control: CsgControl<'_>) -> Result<bool, ModelError> {
    let mut group = None;
    for plane in planes {
        control.check()?;
        if plane.fixed {
            continue;
        }
        if plane.group == 0 || *group.get_or_insert(plane.group) != plane.group {
            return Ok(false);
        }
    }
    Ok(group.is_some())
}

fn qef(planes: &[Plane], control: CsgControl<'_>) -> Result<Vec3D, ModelError> {
    let (_, fixed_axes) = independent_rows(planes, true, control)?;
    // Restrict the quadratic error to the fixed rim planes' null space. A
    // small ridge keeps its Hessian positive definite for smooth low-rank fans.
    let ridge = planes.len() as f64 * 1e-8;
    let mut matrix = [[ridge, 0., 0.], [0., ridge, 0.], [0., 0., ridge]];
    let mut rhs = [0.; 3];
    for plane in planes {
        control.check()?;
        if plane.fixed {
            continue;
        }
        let n = reject(plane.normal, &fixed_axes);
        rhs = add(rhs, n);
        for (axis, row) in matrix.iter_mut().enumerate() {
            *row = add(*row, mul_scalar(n, n[axis]));
        }
    }
    Ok(reject(cholesky(matrix, rhs), &fixed_axes))
}

fn cholesky(matrix: [[f64; 3]; 3], [x, y, z]: Vec3D) -> Vec3D {
    let [[a, _, _], [b, c, _], [d, e, f]] = matrix;
    let l00 = a.sqrt();
    let l10 = b / l00;
    let l20 = d / l00;
    let l11 = (c - l10 * l10).sqrt();
    let l21 = (e - l20 * l10) / l11;
    let l22 = (f - l20 * l20 - l21 * l21).sqrt();
    let u = x / l00;
    let v = (y - l10 * u) / l11;
    let w = (z - l20 * u - l21 * v) / l22;
    let dz = w / l22;
    let dy = (v - l21 * dz) / l11;
    let dx = (u - l10 * dy - l20 * dz) / l00;
    [dx, dy, dz]
}
