use crate::ModelError;

use super::{Atlas, UvTriangle, Work};

#[derive(Clone, Copy)]
pub(super) struct Bounds {
    pub(super) min: [f64; 2],
    pub(super) max: [f64; 2],
}

impl Bounds {
    pub(super) fn of(points: [[f64; 2]; 3]) -> Self {
        let [a, b, c] = points;
        Self {
            min: std::array::from_fn(|i| a[i].min(b[i]).min(c[i])),
            max: std::array::from_fn(|i| a[i].max(b[i]).max(c[i])),
        }
    }

    pub(super) fn include(&mut self, other: Self) {
        for i in 0..2 {
            self.min[i] = self.min[i].min(other.min[i]);
            self.max[i] = self.max[i].max(other.max[i]);
        }
    }

    pub(super) fn extent(self) -> [f64; 2] {
        std::array::from_fn(|i| self.max[i] - self.min[i])
    }

    pub(super) fn overlaps(self, other: Self) -> bool {
        (0..2).all(|i| self.min[i] < other.max[i] && other.min[i] < self.max[i])
    }
}

pub(super) enum Invalid {
    Chart(usize),
    Atlas,
}

struct Triangle {
    points: UvTriangle,
    bounds: Bounds,
    island: usize,
    index: usize,
}

pub(super) struct Validator {
    ordered: Vec<Triangle>,
    winding: Vec<Option<bool>>,
}

impl Validator {
    pub(super) fn new(count: usize, work: &mut Work<'_>) -> Result<Self, ModelError> {
        Ok(Self {
            ordered: work.vec(count)?,
            winding: work.filled(count, None)?,
        })
    }

    pub(super) fn check(
        &mut self,
        uvs: &[UvTriangle],
        islands: &[usize],
        atlas: Atlas,
        require_positive: bool,
        work: &mut Work<'_>,
    ) -> Result<Result<(), Invalid>, ModelError> {
        self.ordered.clear();
        work.step(self.winding.len())?;
        self.winding.fill(None);
        for (index, (&uv, &island)) in uvs.iter().zip(islands).enumerate() {
            work.step(1)?;
            if !uv.into_iter().flatten().all(|v| (0.0..=1.0).contains(&v)) {
                return Ok(Err(Invalid::Atlas));
            }
            let bounds = Bounds::of(uv.map(|point| point.map(f64::from)));
            if (0..2).any(|i| {
                !pixel_gap(0.0, bounds.min[i], atlas.resolution, atlas.gutter)
                    || !pixel_gap(bounds.max[i], 1.0, atlas.resolution, atlas.gutter)
            }) {
                return Ok(Err(Invalid::Atlas));
            }
            let [a, b, c] = uv;
            let area = turn_f32(a, b, c);
            let positive = area > 0.0;
            if area == 0.0
                || require_positive && !positive
                || self.winding[island].is_some_and(|sign| sign != positive)
            {
                return Ok(Err(Invalid::Chart(island)));
            }
            self.winding[island] = Some(positive);
            let points = if positive { uv } else { [a, c, b] };
            self.ordered.push(Triangle {
                points,
                bounds,
                island,
                index,
            });
        }
        work.sort(self.ordered.len())?;
        self.ordered.sort_unstable_by(|a, b| {
            a.bounds.min[0]
                .total_cmp(&b.bounds.min[0])
                .then(a.index.cmp(&b.index))
        });
        work.control.check()?;
        let spacing = atlas.spacing;
        for (i, a) in self.ordered.iter().enumerate() {
            work.step(1)?;
            for b in &self.ordered[i + 1..] {
                work.step(1)?;
                if pixel_gap(a.bounds.max[0], b.bounds.min[0], atlas.resolution, spacing) {
                    break;
                }
                if a.bounds.overlaps(b.bounds) {
                    work.step(1)?;
                    if overlaps(a.points, b.points, turn_f32) {
                        return Ok(Err(if a.island == b.island {
                            Invalid::Chart(a.island)
                        } else {
                            Invalid::Atlas
                        }));
                    }
                }
                if a.island != b.island && spacing != 0 {
                    let low = a.bounds.max[1].min(b.bounds.max[1]);
                    let high = a.bounds.min[1].max(b.bounds.min[1]);
                    if !pixel_gap(low, high, atlas.resolution, spacing)
                        && !separated_by_gap(a.points, b.points, atlas, work)?
                    {
                        return Ok(Err(Invalid::Atlas));
                    }
                }
            }
        }
        Ok(Ok(()))
    }
}

// A separating axis proves a lower bound on Euclidean distance. For two
// disjoint triangles a closest pair consists of a vertex and an edge or two
// vertices. Use the corresponding axes without computing the closest points.
fn separated_by_gap(
    a: UvTriangle,
    b: UvTriangle,
    atlas: Atlas,
    work: &mut Work<'_>,
) -> Result<bool, ModelError> {
    let [a, b] = [a, b].map(|t| t.map(|point| point.map(f64::from)));
    let gap = f64::from(atlas.spacing) / f64::from(atlas.resolution);
    let edges = [a, b].into_iter().flat_map(|points| {
        (0..3).map(move |i| {
            let [x, y] = delta(points[i], points[(i + 1) % 3]);
            [-y, x]
        })
    });
    let vertices = a.into_iter().flat_map(|p| b.map(|q| delta(p, q)));
    for axis in edges.chain(vertices) {
        work.step(1)?;
        let size = axis[0].abs().max(axis[1].abs());
        if size == 0.0 {
            continue;
        }
        let [x, y] = axis.map(|v| v / size);
        let interval = |triangle: [[f64; 2]; 3]| {
            let [p, q, r] = triangle.map(|p| x * p[0] + y * p[1]);
            [p.min(q).min(r), p.max(q).max(r)]
        };
        let ([a_min, a_max], [b_min, b_max]) = (interval(a), interval(b));
        let separation = (a_min - b_max).max(b_min - a_max);
        // Axis components and UVs have magnitude at most 1. This guard covers
        // rounding of both dot products, their difference, and the radius term.
        if separation > gap * (x * x + y * y).sqrt() + 32.0 * f64::EPSILON {
            return Ok(true);
        }
    }
    Ok(false)
}

// A gap can be exactly an integer number of pixels. Use an exact comparison
// near the boundary so an f32 rounding step cannot silently lose padding.
fn pixel_gap(low: f64, high: f64, resolution: u32, pixels: u32) -> bool {
    if pixels == 0 || high <= low {
        return pixels == 0 && high >= low;
    }
    let resolution = f64::from(resolution);
    let pixels = f64::from(pixels);
    let difference = (high - low) * resolution - pixels;
    if difference.abs() > 8.0 * f64::EPSILON * resolution {
        return difference > 0.0;
    }
    let upper = high * resolution;
    let lower = low * resolution;
    expansion_sign([
        upper,
        high.mul_add(resolution, -upper),
        -lower,
        -low.mul_add(resolution, -lower),
        -pixels,
    ]) >= 0.0
}

// For two nondegenerate, positively wound triangles, a closed exterior
// half-plane containing the other triangle separates their interiors.
pub(super) fn overlaps<T: Copy>(
    a: [[T; 2]; 3],
    b: [[T; 2]; 3],
    orient: impl Fn([T; 2], [T; 2], [T; 2]) -> f64,
) -> bool {
    let separates = |a: [[T; 2]; 3], b: [[T; 2]; 3]| {
        (0..3).any(|i| {
            b.into_iter()
                .all(|p| orient(a[i], a[(i + 1) % 3], p) <= 0.0)
        })
    };
    !separates(a, b) && !separates(b, a)
}

fn delta(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [b[0] - a[0], b[1] - a[1]]
}

pub(super) fn turn(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    let [x, y] = delta(a, b);
    let [u, v] = delta(a, c);
    x * v - y * u
}

fn turn_f32(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f64 {
    if a == b || b == c || c == a {
        return 0.0;
    }
    let [[ax, ay], [bx, by], [cx, cy]] = [a, b, c].map(|point| point.map(f64::from));
    let left = (bx - ax) * (cy - ay);
    let right = (by - ay) * (cx - ax);
    let det = left - right;
    if det.abs() > (left.abs() + right.abs()) * (8.0 * f64::EPSILON) {
        return det;
    }
    // Products of f32 values are exact in f64. Expansion addition preserves
    // the sign even for widely separated coordinate exponents.
    expansion_sign([ax * by, bx * cy, cx * ay, -ay * bx, -by * cx, -cy * ax])
}

fn expansion_sign<const N: usize>(terms: [f64; N]) -> f64 {
    let mut expansion = [0.0; N];
    for (i, mut carry) in terms.into_iter().enumerate() {
        for component in &mut expansion[..i] {
            let sum = carry + *component;
            let rounded_component = sum - carry;
            *component = (carry - (sum - rounded_component)) + (*component - rounded_component);
            carry = sum;
        }
        expansion[i] = carry;
    }
    expansion
        .into_iter()
        .rev()
        .find(|&part| part != 0.0)
        .unwrap_or(0.0)
}
