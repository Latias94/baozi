use super::super::normals::{PositionFrame, cross, dot, sub, unit};
use super::{
    PassContext, PostProcessError, Primitive, RowIndex, Shell, checkpoint, filled, reserved,
    triangle_parts,
};

type Point = [f64; 3];

#[derive(Clone, Copy)]
pub(super) struct Bounds {
    pub(super) min: Point,
    pub(super) max: Point,
}

impl Bounds {
    fn overlaps(self, other: Self) -> bool {
        (0..3).all(|i| self.min[i] <= other.max[i] && other.min[i] <= self.max[i])
    }

    fn contains(self, other: Self) -> bool {
        (0..3).all(|i| self.min[i] < other.min[i] && self.max[i] > other.max[i])
    }
}

struct Triangle {
    points: [Point; 3],
    bounds: Bounds,
}

impl Triangle {
    fn new(points: [Point; 3]) -> Self {
        let [a, b, c] = points;
        let min = std::array::from_fn(|i| a[i].min(b[i]).min(c[i]));
        let max = std::array::from_fn(|i| a[i].max(b[i]).max(c[i]));
        Self {
            points,
            bounds: Bounds { min, max },
        }
    }
}

// None leaves the faces alone. Some(false) still repairs locally inconsistent
// winding and normal alignment using the shell's existing global orientation.
pub(super) fn decisions<Id: RowIndex>(
    shells: &[Shell],
    primitives: &[Primitive],
    face_shells: &[Id],
    ctx: &PassContext<'_>,
) -> Result<Vec<Option<bool>>, PostProcessError> {
    let mut reverse = reserved(shells.len())?;
    for (i, shell) in shells.iter().enumerate() {
        checkpoint(Some(ctx), i)?;
        reverse.push(shell.volume.negative());
    }
    if shells.len() < 2 || !reverse.contains(&Some(true)) {
        return Ok(reverse);
    }
    let mut order = reserved(shells.len())?;
    order.extend(0..shells.len());
    order.sort_unstable_by(|&a, &b| {
        shells[a].bounds.min[0]
            .total_cmp(&shells[b].bounds.min[0])
            .then(a.cmp(&b))
    });
    // Materialize triangle data only for shells with overlapping bounds.
    let mut candidate = filled(shells.len(), false)?;
    overlapping_pairs(shells, &order, ctx, |a, b| {
        candidate[a] = true;
        candidate[b] = true;
        Ok(())
    })?;
    if !candidate.contains(&true) {
        return Ok(reverse);
    }
    let mut triangles = reserved(shells.len())?;
    triangles.resize_with(shells.len(), Vec::new);
    for (primitive, range) in triangle_parts(primitives) {
        for (face, global) in range.enumerate() {
            checkpoint(Some(ctx), face)?;
            let shell = face_shells[global].index();
            if candidate.get(shell) == Some(&true) {
                let points = std::array::from_fn(|i| {
                    primitive
                        .positions
                        .get_f64(primitive.vertex_index(3 * face + i))
                });
                triangles[shell].try_reserve(1)?;
                triangles[shell].push(Triangle::new(points));
            }
        }
    }
    for tris in &mut triangles {
        ctx.check_cancelled()?;
        tris.sort_unstable_by(|a, b| a.bounds.min[0].total_cmp(&b.bounds.min[0]));
    }
    let mut odd = filled(shells.len(), false)?;
    overlapping_pairs(shells, &order, ctx, |a, b| {
        let (outer, inner) = if shells[b].bounds.contains(shells[a].bounds) {
            (b, a)
        } else {
            (a, b)
        };
        let frame = if shells[a].frame.scale >= shells[b].frame.scale {
            &shells[a].frame
        } else {
            &shells[b].frame
        };
        if surfaces_touch(&triangles[a], &triangles[b], frame, ctx)? {
            reverse[a] = None;
            reverse[b] = None;
        } else if shells[outer].bounds.contains(shells[inner].bounds) {
            // Disjoint connected surfaces have constant containment. A point on
            // the inner surface also works for a nonconvex shell or a torus.
            let sample = triangles[inner][0].points[0];
            match ray_parity(sample, &triangles[outer], &shells[outer].frame, ctx)? {
                Some(inside) => odd[inner] ^= inside,
                None => reverse[inner] = None,
            }
        }
        Ok(())
    })?;
    for (decision, odd) in reverse.iter_mut().zip(odd) {
        if odd && decision.is_some() {
            *decision = Some(false);
        }
    }
    Ok(reverse)
}

fn overlapping_pairs(
    shells: &[Shell],
    order: &[usize],
    ctx: &PassContext<'_>,
    mut visit: impl FnMut(usize, usize) -> Result<(), PostProcessError>,
) -> Result<(), PostProcessError> {
    for (i, &a) in order.iter().enumerate() {
        checkpoint(Some(ctx), i)?;
        for (j, &b) in order[i + 1..].iter().enumerate() {
            if shells[b].bounds.min[0] > shells[a].bounds.max[0] {
                break;
            }
            checkpoint(Some(ctx), j)?;
            if shells[a].bounds.overlaps(shells[b].bounds) {
                visit(a, b)?;
            }
        }
    }
    Ok(())
}

fn surfaces_touch(
    a: &[Triangle],
    b: &[Triangle],
    frame: &PositionFrame,
    ctx: &PassContext<'_>,
) -> Result<bool, PostProcessError> {
    // Sweep the merged x starts: test each cross-shell pair only at its earlier start.
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        checkpoint(Some(ctx), i + j)?;
        let (tri, others) = if a[i].bounds.min[0] <= b[j].bounds.min[0] {
            i += 1;
            (&a[i - 1], &b[j..])
        } else {
            j += 1;
            (&b[j - 1], &a[i..])
        };
        for (k, other) in others.iter().enumerate() {
            if other.bounds.min[0] > tri.bounds.max[0] {
                break;
            }
            checkpoint(Some(ctx), k)?;
            if tri.bounds.overlaps(other.bounds) && !separated(tri, other, frame) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

// Separating-axis test, including in-plane edge normals for coplanar triangles.
// Near contact in the conditioned frame is deliberately treated as ambiguous.
fn separated(a: &Triangle, b: &Triangle, frame: &PositionFrame) -> bool {
    let a = a.points.map(|p| frame.point(p));
    let b = b.points.map(|p| frame.point(p));
    let edges = |[p, q, r]: [Point; 3]| [sub(q, p), sub(r, q), sub(p, r)];
    let ea = edges(a);
    let eb = edges(b);
    let na = cross(ea[0], ea[1]);
    let nb = cross(eb[0], eb[1]);
    let separates = |axis| {
        let Some(axis) = unit(axis) else { return false };
        let interval = |tri: [Point; 3]| {
            let [p, q, r] = tri.map(|v| dot(v, axis));
            (p.min(q).min(r), p.max(q).max(r))
        };
        let (lo, hi) = interval(a);
        let (low, high) = interval(b);
        hi + TOL < low || high + TOL < lo
    };
    separates(na)
        || separates(nb)
        || ea
            .iter()
            .any(|&e| eb.iter().any(|&f| separates(cross(e, f))))
        || ea.iter().any(|&e| separates(cross(na, e)))
        || eb.iter().any(|&e| separates(cross(nb, e)))
}

const TOL: f64 = 128.0 * f64::EPSILON;

fn ray_parity(
    sample: Point,
    shell: &[Triangle],
    frame: &PositionFrame,
    ctx: &PassContext<'_>,
) -> Result<Option<bool>, PostProcessError> {
    let origin = frame.point(sample);
    // Shear the ray (1,dy,dz) onto +X. The three projected edge determinants
    // are barycentric weights; retry another direction for edge/vertex hits.
    'ray: for (dy, dz) in [(0.0, 0.0), (0.375, 0.625), (-0.75, 0.25), (0.125, -0.875)] {
        let mut inside = false;
        for (i, tri) in shell.iter().enumerate() {
            checkpoint(Some(ctx), i)?;
            if tri.bounds.max[0] < sample[0] {
                continue;
            }
            let points = tri.points.map(|p| {
                let [x, y, z] = sub(frame.point(p), origin);
                [x, y - dy * x, z - dz * x]
            });
            if [1, 2].into_iter().any(|axis| {
                points.iter().all(|p| p[axis] > TOL) || points.iter().all(|p| p[axis] < -TOL)
            }) {
                continue;
            }
            let sides = [(1, 2), (2, 0), (0, 1)].map(|(j, k)| {
                let a = points[j];
                let b = points[k];
                a[1] * b[2] - a[2] * b[1]
            });
            if sides.iter().any(|&s| s > TOL) && sides.iter().any(|&s| s < -TOL) {
                continue;
            }
            if sides.iter().any(|s| s.abs() <= TOL) {
                continue 'ray;
            }
            let weights = sides.map(f64::abs);
            let x = dot(weights, points.map(|p| p[0])) / weights.into_iter().sum::<f64>();
            if x.abs() <= TOL {
                continue 'ray;
            }
            inside ^= x > 0.0;
        }
        return Ok(Some(inside));
    }
    Ok(None)
}
