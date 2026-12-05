use super::math::{Point, add_scaled, cross, dot, max_abs, norm, normalize, scale, sub};
use super::predicates::{Indeterminate, orient2d, sum};
use super::tri_tri::{Triangle, project, side_of_edges};

#[derive(Clone, Copy, Debug)]
pub(super) struct Witness {
    pub(super) a: Point,
    pub(super) b: Point,
    pub(super) distance: f64,
}

impl Witness {
    fn from_points(a: Point, b: Point) -> Result<Self, Indeterminate> {
        let distance = norm(sub(a, b));
        if distance.is_finite() {
            Ok(Self { a, b, distance })
        } else {
            Err(Indeterminate)
        }
    }

    pub(super) fn flip(self) -> Self {
        Self {
            a: self.b,
            b: self.a,
            ..self
        }
    }

    fn translated(self, origin: Point) -> Result<Self, Indeterminate> {
        let a = add_scaled(origin, self.a, 1.0);
        let b = add_scaled(origin, self.b, 1.0);
        if a.into_iter().chain(b).all(f64::is_finite) {
            Ok(Self { a, b, ..self })
        } else {
            Err(Indeterminate)
        }
    }
}

pub(super) struct Closest {
    pub(super) best: Witness,
    pub(super) lower: f64,
    pub(super) upper: f64,
    features: [Witness; 15],
    len: usize,
    margin: f64,
}

impl Closest {
    pub(super) fn witnesses(&self, limit: f64) -> impl Iterator<Item = Witness> + '_ {
        self.features[..self.len]
            .iter()
            .copied()
            .filter(move |witness| witness.distance <= limit + self.margin)
    }
}

pub(super) fn point_triangle(point: Point, triangle: &Triangle) -> Result<Witness, Indeterminate> {
    let origin = triangle.points[0];
    let points = triangle.points.map(|vertex| sub(vertex, origin));
    let (witness, _) = point_feature(point, triangle, points, origin)?;
    // Keep the source point verbatim. Rounding the output positions must not change the residual.
    Ok(Witness {
        a: point,
        ..witness.translated(origin)?
    })
}

pub(super) fn triangles(a: &Triangle, b: &Triangle) -> Result<Closest, Indeterminate> {
    let origin = a.points[0];
    let [left, right] = [a, b].map(|triangle| triangle.points.map(|point| sub(point, origin)));
    let size = left
        .into_iter()
        .chain(right)
        .map(max_abs)
        .fold(0.0, f64::max);
    // Bounds the absolute error in rebasing, convex interpolation, residuals and support
    // projections. The local extent determines this margin independently of world translation.
    let margin = (128.0 * f64::EPSILON * size).next_up();
    let (first, exact) = point_feature(a.points[0], b, right, origin)?;
    let mut best = first;
    let mut upper = upper_bound(first, margin, exact);
    let mut features = [first; 15];
    let mut len = 0;
    let mut add = |witness: Witness, exact| {
        let bound = upper_bound(witness, margin, exact);
        if bound < upper || (bound == upper && witness.distance < best.distance) {
            best = witness;
            upper = bound;
        }
        features[len] = witness;
        len += 1;
    };
    add(first, exact);
    for &point in &a.points[1..] {
        let (witness, exact) = point_feature(point, b, right, origin)?;
        add(witness, exact);
    }
    for point in b.points {
        let (witness, exact) = point_feature(point, a, left, origin)?;
        add(witness.flip(), exact);
    }
    for index in 0..3 {
        for other in 0..3 {
            if let Some(witness) = segment_interiors(
                left[index],
                left[(index + 1) % 3],
                right[other],
                right[(other + 1) % 3],
            )? {
                add(witness, false);
            }
        }
    }
    let mut lower = a.bounds.distance_lower(b.bounds);
    if let Some(axis) = normalize(sub(best.b, best.a)) {
        // A separating projection is a lower bound regardless of whether the feature solver
        // found the optimal direction. Shorten the axis to bound normalization roundoff.
        let axis = scale(axis, 1.0 - 8.0 * f64::EPSILON);
        let projected = [left, right].map(|points| {
            let [a, b, c] = points.map(|point| dot(point, axis));
            [a.min(b).min(c), a.max(b).max(c)]
        });
        let [[a_min, a_max], [b_min, b_max]] = projected;
        lower = lower.max(((a_min - b_max).max(b_min - a_max) - margin).next_down());
    }
    if !upper.is_finite() || lower > upper {
        return Err(Indeterminate);
    }
    for witness in &mut features[..len] {
        *witness = witness.translated(origin)?;
    }
    Ok(Closest {
        best: best.translated(origin)?,
        lower,
        upper,
        features,
        len,
        margin,
    })
}

fn upper_bound(witness: Witness, margin: f64, exact: bool) -> f64 {
    if exact {
        witness.distance
    } else {
        (witness.distance + margin).next_up()
    }
}

fn point_feature(
    point: Point,
    triangle: &Triangle,
    [a, b, c]: [Point; 3],
    origin: Point,
) -> Result<(Witness, bool), Indeterminate> {
    let axis = triangle.axis();
    let local = sub(point, origin);
    let perpendicular = triangle.bounds.min[axis] == triangle.bounds.max[axis];
    if perpendicular
        && side_of_edges(
            triangle.points.map(|vertex| project(vertex, axis)),
            project(point, axis),
            triangle.normal[axis],
        )?
    {
        // For an axial projection, only the perpendicular coordinate changes. An exact
        // subtraction is also an exact distance, including equality at an inclusive limit.
        let [tail, height] = sum(point[axis], -triangle.points[0][axis]);
        let mut foot = local;
        foot[axis] = a[axis];
        if height.is_finite() {
            return Ok((
                Witness {
                    a: local,
                    b: foot,
                    distance: height.abs(),
                },
                tail == 0.0,
            ));
        }
        return Err(Indeterminate);
    }
    let ab = sub(b, a);
    let ac = sub(c, a);
    let relative = sub(local, a);
    let height = dot(relative, triangle.normal);
    if !height.is_finite() {
        return Err(Indeterminate);
    }
    let foot = project(add_scaled(relative, triangle.normal, -height), axis);
    let zero = [0.0; 2];
    let (u, v) = (project(ab, axis), project(ac, axis));
    let area = orient2d(u, v, zero)?;
    if area != 0.0 {
        let in_plane = [orient2d(foot, v, zero)?, orient2d(u, foot, zero)?];
        let [x, y] = in_plane.map(|numerator| numerator / area);
        if x >= 0.0 && y >= 0.0 && x + y <= 1.0 {
            // Rebuild from barycentric weights so the witness gives a feasible upper bound.
            let closest = add_scaled(add_scaled(a, ab, x), ac, y);
            return Ok((Witness::from_points(local, closest)?, false));
        }
    }
    let mut best = Witness::from_points(local, point_on_segment(local, a, b)?)?;
    for (start, end) in [(b, c), (c, a)] {
        let candidate = Witness::from_points(local, point_on_segment(local, start, end)?)?;
        if candidate.distance < best.distance {
            best = candidate;
        }
    }
    Ok((best, false))
}

fn point_on_segment(point: Point, start: Point, end: Point) -> Result<Point, Indeterminate> {
    let edge = sub(end, start);
    let length = norm(edge);
    let direction = normalize(edge).ok_or(Indeterminate)?;
    let t = dot(sub(point, start), direction);
    if !t.is_finite() || !length.is_finite() {
        return Err(Indeterminate);
    }
    Ok(if t <= 0.0 {
        start
    } else if t >= length {
        end
    } else {
        add_scaled(start, edge, t / length)
    })
}

fn segment_interiors(
    a: Point,
    end_a: Point,
    b: Point,
    end_b: Point,
) -> Result<Option<Witness>, Indeterminate> {
    let edge_a = sub(end_a, a);
    let edge_b = sub(end_b, b);
    let axis_a = normalize(edge_a).ok_or(Indeterminate)?;
    let axis_b = normalize(edge_b).ok_or(Indeterminate)?;
    let perpendicular = cross(axis_a, axis_b);
    let sine = norm(perpendicular);
    if sine == 0.0 {
        return Ok(None);
    }
    let perpendicular = normalize(perpendicular).ok_or(Indeterminate)?;
    let delta = sub(b, a);
    let along_a = dot(cross(delta, axis_b), perpendicular) / sine;
    let along_b = dot(cross(delta, axis_a), perpendicular) / sine;
    if !along_a.is_finite() || !along_b.is_finite() {
        return Err(Indeterminate);
    }
    let t = along_a / norm(edge_a);
    let u = along_b / norm(edge_b);
    if t <= 0.0 || t >= 1.0 || u <= 0.0 || u >= 1.0 {
        return Ok(None);
    }
    Witness::from_points(add_scaled(a, edge_a, t), add_scaled(b, edge_b, u)).map(Some)
}
