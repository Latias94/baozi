//! Finite segment contacts on the original projected coordinates.

use std::cmp::Ordering::{self, Equal, Greater, Less};

use crate::ModelError;
use crate::mesh::PolyMesh;

use super::invalid;

pub(super) type Point = [f64; 2];

pub(super) fn delta(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn wedge(a: Point, b: Point) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

pub(super) fn orientation(a: Point, b: Point, c: Point) -> Ordering {
    PolyMesh::projected_orientation([a, b, c].map(|[x, y]| [x, y, 0.0]), 2)
}

fn in_bounds(a: Point, b: Point, p: Point) -> bool {
    (0..2).all(|axis| (a[axis].min(b[axis])..=a[axis].max(b[axis])).contains(&p[axis]))
}

pub(super) fn on_segment(a: Point, b: Point, p: Point) -> bool {
    in_bounds(a, b, p) && orientation(a, b, p) == Equal
}

#[derive(Clone, Copy)]
pub(super) enum Location {
    Endpoint(usize),
    Interior(f64),
}

impl Location {
    pub(super) fn parameter(self) -> f64 {
        match self {
            Self::Endpoint(i) => i as f64,
            Self::Interior(t) => t,
        }
    }
}

pub(super) enum Contact {
    None,
    Point([Location; 2]),
    Overlap([[Location; 2]; 2]),
}

#[derive(Clone, Copy)]
pub(super) struct Line {
    pub ends: [Point; 2],
    axis: usize,
}

impl Line {
    pub(super) fn new(ends: [Point; 2]) -> Result<Self, ModelError> {
        let [x, y] = delta(ends[1], ends[0]);
        if !(x.is_finite() && y.is_finite()) || (x == 0.0 && y == 0.0) {
            return Err(invalid(
                "bevel seam has a collapsed or non-finite projected segment",
            ));
        }
        Ok(Self {
            ends,
            axis: usize::from(y.abs() > x.abs()),
        })
    }

    pub(super) fn at(self, t: f64) -> Point {
        let [a, b] = self.ends;
        if t == 0.0 {
            a
        } else if t == 1.0 {
            b
        } else {
            std::array::from_fn(|i| (b[i] - a[i]).mul_add(t, a[i]))
        }
    }

    pub(super) fn parameter(self, point: Point) -> f64 {
        let axis = self.axis;
        (point[axis] - self.ends[0][axis]) / (self.ends[1][axis] - self.ends[0][axis])
    }

    pub(super) fn closest(self, point: Point) -> Point {
        let [dx, dy] = delta(self.ends[1], self.ends[0]);
        let [x, y] = delta(point, self.ends[0]);
        let length = dx.hypot(dy);
        let t = (x * (dx / length) + y * (dy / length)) / length;
        self.at(t.clamp(0.0, 1.0))
    }

    fn locate(self, point: Point) -> Result<Location, ModelError> {
        if let Some(i) = self.ends.iter().position(|&end| end == point) {
            Ok(Location::Endpoint(i))
        } else {
            interior(self.parameter(point))
        }
    }

    pub(super) fn contact(self, other: Self) -> Result<Contact, ModelError> {
        let [a, b] = self.ends;
        let [c, d] = other.ends;
        let on_self = [c, d].map(|p| orientation(a, b, p));
        let on_other = [a, b].map(|p| orientation(c, d, p));
        if opposite(on_self) && opposite(on_other) {
            let u = delta(b, a);
            let v = delta(d, c);
            let offset = delta(c, a);
            let divisor = wedge(u, v);
            return Ok(Contact::Point([
                interior(wedge(offset, v) / divisor)?,
                interior(wedge(offset, u) / divisor)?,
            ]));
        }

        let candidates = [
            (a, on_other[0], c, d),
            (b, on_other[1], c, d),
            (c, on_self[0], a, b),
            (d, on_self[1], a, b),
        ];
        let hits = candidates
            .into_iter()
            .filter_map(|(p, side, a, b)| (side == Equal && in_bounds(a, b, p)).then_some(p));
        let mut first: Option<Point> = None;
        let mut last: Option<Point> = None;
        let axis = other.axis;
        let before = |p: Point, q: Point| {
            if c[axis] < d[axis] {
                p[axis] < q[axis]
            } else {
                p[axis] > q[axis]
            }
        };
        for point in hits {
            if first.is_none_or(|p| before(point, p)) {
                first = Some(point);
            }
            if last.is_none_or(|p| before(p, point)) {
                last = Some(point);
            }
        }
        let Some(first) = first else {
            return Ok(Contact::None);
        };
        let last = last.expect("contact endpoints are recorded together");
        let resolve = |p| -> Result<_, ModelError> { Ok([self.locate(p)?, other.locate(p)?]) };
        if first == last {
            Ok(Contact::Point(resolve(first)?))
        } else {
            Ok(Contact::Overlap([resolve(first)?, resolve(last)?]))
        }
    }
}

fn interior(t: f64) -> Result<Location, ModelError> {
    if t > 0.0 && t < 1.0 {
        Ok(Location::Interior(t))
    } else {
        Err(invalid(
            "bevel seam intersection has no distinct finite station",
        ))
    }
}

fn opposite(signs: [Ordering; 2]) -> bool {
    matches!(signs, [Less, Greater] | [Greater, Less])
}
