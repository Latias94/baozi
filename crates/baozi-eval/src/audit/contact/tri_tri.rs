use super::math::{Bounds, Point, add_scaled, norm, normalize, sub};
use super::predicates::{Indeterminate, orient2d, orient3d};

#[derive(Clone, Copy)]
pub(super) struct Triangle {
    pub(super) points: [Point; 3],
    pub(super) source_vertices: [usize; 3],
    pub(super) bounds: Bounds,
    pub(super) normal: Point,
    pub(super) attribution: usize,
    pub(super) component: usize,
}

impl Triangle {
    pub(super) fn new(
        points: [Point; 3],
        source_vertices: [usize; 3],
        attribution: usize,
    ) -> Result<Option<Self>, Indeterminate> {
        let [origin, left, right] = points;
        let normal = [
            orient2d(project(left, 0), project(right, 0), project(origin, 0))?,
            orient2d(project(left, 1), project(right, 1), project(origin, 1))?,
            orient2d(project(left, 2), project(right, 2), project(origin, 2))?,
        ];
        Ok(normalize(normal).map(|normal| Self {
            points,
            source_vertices,
            bounds: Bounds::of(points),
            normal,
            attribution,
            component: 0,
        }))
    }

    pub(super) fn plane_side(&self, point: Point) -> Result<f64, Indeterminate> {
        let [first, second, third] = self.points;
        orient3d(first, second, third, point)
    }

    fn straddles_beyond(&self, sides: [f64; 3], epsilon: f64) -> Result<bool, Indeterminate> {
        let [a, b, c] = sides;
        let depth = a.max(b).max(c).min(-a.min(b).min(c));
        let axis = self.axis();
        let [origin, first, second] = self.points.map(|point| project(point, axis));
        let projected_area = orient2d(first, second, origin)?.abs();
        let plane_area = projected_area / self.normal[axis].abs();
        Ok(depth >= epsilon * plane_area)
    }

    pub(super) fn axis(&self) -> usize {
        (0..3)
            .max_by(|&lhs, &rhs| self.normal[lhs].abs().total_cmp(&self.normal[rhs].abs()))
            .unwrap()
    }

    pub(super) fn contains_point(&self, point: Point) -> Result<bool, Indeterminate> {
        if !self.bounds.contains_point(point) || self.plane_side(point)? != 0.0 {
            return Ok(false);
        }
        let axis = self.axis();
        side_of_edges(
            self.points.map(|vertex| project(vertex, axis)),
            project(point, axis),
            self.normal[axis],
        )
    }
}

pub(super) fn project(point: Point, axis: usize) -> [f64; 2] {
    [point[(axis + 1) % 3], point[(axis + 2) % 3]]
}

pub(super) fn opposite(left: f64, right: f64) -> bool {
    (left < 0.0 && right > 0.0) || (left > 0.0 && right < 0.0)
}

pub(super) fn side_of_edges(
    points: [[f64; 2]; 3],
    point: [f64; 2],
    orientation: f64,
) -> Result<bool, Indeterminate> {
    for index in 0..3 {
        if opposite(
            orient2d(points[index], points[(index + 1) % 3], point)?,
            orientation,
        ) {
            return Ok(false);
        }
    }
    Ok(true)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Touch,
    CoplanarArea { aligned: bool },
    Crossing,
}

pub(super) struct SurfaceHit {
    pub(super) kind: Kind,
    pub(super) points: [Point; 24],
    pub(super) len: usize,
}

impl SurfaceHit {
    fn new() -> Self {
        Self {
            kind: Kind::Touch,
            points: [[0.0; 3]; 24],
            len: 0,
        }
    }

    fn add(&mut self, point: Point) -> Result<(), Indeterminate> {
        if !point.into_iter().all(f64::is_finite) {
            return Err(Indeterminate);
        }
        if !self.points[..self.len].contains(&point) {
            *self.points.get_mut(self.len).ok_or(Indeterminate)? = point;
            self.len += 1;
        }
        Ok(())
    }
}

pub(super) fn intersect(
    a: &Triangle,
    b: &Triangle,
    flush_epsilon: f64,
) -> Result<Option<SurfaceHit>, Indeterminate> {
    if !a.bounds.overlaps(b.bounds) {
        return Ok(None);
    }
    let sides = |triangle: &Triangle, [first, second, third]: [Point; 3]| {
        Ok([
            triangle.plane_side(first)?,
            triangle.plane_side(second)?,
            triangle.plane_side(third)?,
        ])
    };
    let a_side_b = sides(b, a.points)?;
    if separated(a_side_b) {
        return Ok(None);
    }
    let b_side_a = sides(a, b.points)?;
    if separated(b_side_a) {
        return Ok(None);
    }
    let mut hit = SurfaceHit::new();
    let mut coplanar_area = false;
    if a_side_b == [0.0; 3] && b_side_a == [0.0; 3] {
        let axis = a.axis();
        if coplanar_overlap(a, b, axis)? && coplanar_overlap(b, a, axis)? {
            coplanar_area = true;
        }
    }
    edge_hits(a.points, a_side_b, b, &mut hit)?;
    edge_hits(b.points, b_side_a, a, &mut hit)?;
    if coplanar_area {
        if hit.len == 0 {
            return Err(Indeterminate);
        }
        let axis = a.axis();
        if flush_epsilon == 0.0
            || (overlap_has_width(a, axis, &hit, flush_epsilon)?
                && overlap_has_width(b, axis, &hit, flush_epsilon)?)
        {
            hit.kind = Kind::CoplanarArea {
                aligned: !opposite(a.normal[axis], b.normal[axis]),
            };
        }
    }
    if hit.kind == Kind::Crossing
        && flush_epsilon > 0.0
        && !(b.straddles_beyond(a_side_b, flush_epsilon)?
            && a.straddles_beyond(b_side_a, flush_epsilon)?)
    {
        hit.kind = Kind::Touch;
    }
    Ok((hit.len != 0).then_some(hit))
}

fn separated(sides: [f64; 3]) -> bool {
    sides.into_iter().all(|value| value > 0.0) || sides.into_iter().all(|value| value < 0.0)
}

fn coplanar_overlap(lhs: &Triangle, rhs: &Triangle, axis: usize) -> Result<bool, Indeterminate> {
    let [left, right] =
        [lhs, rhs].map(|triangle| triangle.points.map(|point| project(point, axis)));
    let orientation = lhs.normal[axis];
    for index in 0..3 {
        let next = (index + 1) % 3;
        let mut inside = 0.0_f64;
        for point in right {
            let side = orient2d(left[index], left[next], point)?;
            inside = inside.max(side * orientation.signum());
        }
        if inside == 0.0 {
            return Ok(false);
        }
    }
    Ok(true)
}

fn overlap_has_width(
    triangle: &Triangle,
    axis: usize,
    hit: &SurfaceHit,
    epsilon: f64,
) -> Result<bool, Indeterminate> {
    // The input triangles can each extend far past the other while their actual
    // overlap is a thin strip, for example on rounded coplanar side walls.
    let points = triangle.points.map(|point| project(point, axis));
    for index in 0..3 {
        let next = (index + 1) % 3;
        let mut min = f64::INFINITY;
        let mut max = f64::NEG_INFINITY;
        for &point in &hit.points[..hit.len] {
            let side = orient2d(points[index], points[next], project(point, axis))?;
            min = min.min(side);
            max = max.max(side);
        }
        let edge_length = norm(sub(triangle.points[next], triangle.points[index]));
        if max - min < epsilon * triangle.normal[axis].abs() * edge_length {
            return Ok(false);
        }
    }
    Ok(true)
}

fn edge_hits(
    points: [Point; 3],
    sides: [f64; 3],
    target: &Triangle,
    hit: &mut SurfaceHit,
) -> Result<(), Indeterminate> {
    let axis = target.axis();
    let projected = target.points.map(|point| project(point, axis));
    for index in 0..3 {
        let next = (index + 1) % 3;
        let (start, end) = (points[index], points[next]);
        let (start_side, end_side) = (sides[index], sides[next]);
        if start_side == 0.0 && side_of_edges(projected, project(start, axis), target.normal[axis])?
        {
            hit.add(start)?;
        }
        if start_side == 0.0 && end_side == 0.0 {
            let line = [project(start, axis), project(end, axis)];
            for edge in 0..3 {
                let [corner, after] = [projected[edge], projected[(edge + 1) % 3]];
                let from = orient2d(corner, after, line[0])?;
                let to = orient2d(corner, after, line[1])?;
                if opposite(from, to)
                    && opposite(
                        orient2d(line[0], line[1], corner)?,
                        orient2d(line[0], line[1], after)?,
                    )
                {
                    hit.add(plane_witness(start, end, from, to))?;
                }
            }
        } else if opposite(start_side, end_side)
            && let Some(strict) = line_hit(start, end, target)?
        {
            hit.add(plane_witness(start, end, start_side, end_side))?;
            if strict {
                hit.kind = Kind::Crossing;
            }
        }
    }
    Ok(())
}

fn plane_witness(start: Point, end: Point, from: f64, to: f64) -> Point {
    let ratio = from / (from - to);
    if ratio <= 0.5 {
        add_scaled(start, sub(end, start), ratio)
    } else {
        add_scaled(end, sub(start, end), to / (to - from))
    }
}

pub(super) fn line_hit(
    start: Point,
    end: Point,
    triangle: &Triangle,
) -> Result<Option<bool>, Indeterminate> {
    let mut positive = false;
    let mut negative = false;
    let mut boundary = false;
    for index in 0..3 {
        let side = orient3d(
            start,
            end,
            triangle.points[index],
            triangle.points[(index + 1) % 3],
        )?;
        positive |= side > 0.0;
        negative |= side < 0.0;
        boundary |= side == 0.0;
    }
    Ok((!(positive && negative)).then_some(!boundary))
}
