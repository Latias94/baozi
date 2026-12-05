use super::math::{Point, add_scaled, cross, dot, norm, normalize, sub};
use super::predicates::Indeterminate;
use super::tri_tri::{Triangle, project, side_of_edges};

#[derive(Clone, Copy, Debug)]
pub(super) struct Witness {
    pub(super) a: Point,
    pub(super) b: Point,
    pub(super) distance: f64,
}

impl Witness {
    pub(super) fn from_points(a: Point, b: Point) -> Result<Self, Indeterminate> {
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
            distance: self.distance,
        }
    }
}

pub(super) struct Closest {
    pub(super) best: Witness,
    features: [Witness; 15],
    len: usize,
}

impl Closest {
    pub(super) fn witnesses(&self, allowance: f64) -> impl Iterator<Item = Witness> + '_ {
        self.features[..self.len]
            .iter()
            .copied()
            .filter(move |witness| witness.distance <= self.best.distance + allowance)
    }
}

pub(super) fn point_triangle(point: Point, triangle: &Triangle) -> Result<Witness, Indeterminate> {
    let [origin, second, third] = triangle.points;
    let local = sub(point, origin);
    let height = dot(local, triangle.normal);
    if !height.is_finite() {
        return Err(Indeterminate);
    }
    let foot = add_scaled(local, triangle.normal, -height);
    let axis = triangle.axis();
    let projected =
        [[0.0; 3], sub(second, origin), sub(third, origin)].map(|point| project(point, axis));
    if side_of_edges(projected, project(foot, axis), triangle.normal[axis])? {
        let witness = add_scaled(point, triangle.normal, -height);
        return Ok(Witness {
            a: point,
            b: witness,
            distance: height.abs(),
        });
    }
    let [first, second, third] = triangle.points;
    let mut best = Witness::from_points(point, point_on_segment(point, first, second)?)?;
    for (start, end) in [(second, third), (third, first)] {
        let candidate = Witness::from_points(point, point_on_segment(point, start, end)?)?;
        if candidate.distance < best.distance {
            best = candidate;
        }
    }
    Ok(best)
}

pub(super) fn triangles(a: &Triangle, b: &Triangle) -> Result<Closest, Indeterminate> {
    let first = point_triangle(a.points[0], b)?;
    let mut result = Closest {
        best: first,
        features: [first; 15],
        len: 1,
    };
    let mut add = |witness: Witness| {
        if witness.distance < result.best.distance {
            result.best = witness;
        }
        result.features[result.len] = witness;
        result.len += 1;
    };
    for point in &a.points[1..] {
        add(point_triangle(*point, b)?);
    }
    for point in b.points {
        add(point_triangle(point, a)?.flip());
    }
    for index in 0..3 {
        for other in 0..3 {
            if let Some(witness) = segment_interiors(
                a.points[index],
                a.points[(index + 1) % 3],
                b.points[other],
                b.points[(other + 1) % 3],
            )? {
                add(witness);
            }
        }
    }
    Ok(result)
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
        add_scaled(start, direction, t)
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
    if along_a <= 0.0 || along_a >= norm(edge_a) || along_b <= 0.0 || along_b >= norm(edge_b) {
        return Ok(None);
    }
    Witness::from_points(
        add_scaled(a, axis_a, along_a),
        add_scaled(b, axis_b, along_b),
    )
    .map(Some)
}
