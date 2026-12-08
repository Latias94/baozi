use crate::error::ModelError;

use super::Resources;
use super::geometry::{Contour, Geometry, arc_steps, arc_vector};
use super::paint::{LineCap, LineJoin, Stroke};
use super::syntax::{Affine, Bounds, Point};

pub(super) struct Edge {
    lower: Point,
    upper: Point,
    pub(super) winding: i64,
}

impl Edge {
    /// Half-open vertical intervals count shared contour vertices once.
    pub(super) fn crossing(&self, y: f64) -> Option<f64> {
        if y < self.lower.y || y >= self.upper.y {
            return None;
        }
        let fraction = (y - self.lower.y) / (self.upper.y - self.lower.y);
        Some(self.lower.x + (self.upper.x - self.lower.x) * fraction)
    }
}

#[derive(Default)]
pub(super) struct Outline {
    pub(super) edges: Vec<Edge>,
    pub(super) bounds: Bounds,
}

impl Outline {
    pub(super) fn fill(
        geometry: &Geometry,
        matrix: Affine,
        resources: &mut Resources<'_, '_>,
    ) -> Result<Self, ModelError> {
        let mut builder = Builder::new(matrix, resources);
        for contour in &geometry.contours {
            if contour.points.len() >= 3 {
                builder.polygon(&contour.points, false)?;
            }
        }
        Ok(builder.outline)
    }

    pub(super) fn stroke(
        geometry: &Geometry,
        matrix: Affine,
        style: Stroke,
        resources: &mut Resources<'_, '_>,
    ) -> Result<Self, ModelError> {
        let mut builder = StrokeBuilder {
            builder: Builder::new(matrix, resources),
            style,
        };
        for contour in &geometry.contours {
            builder.contour(contour)?;
        }
        Ok(builder.builder.outline)
    }
}

struct Builder<'a, 'ledger, 'control> {
    outline: Outline,
    matrix: Affine,
    resources: &'a mut Resources<'ledger, 'control>,
}

impl<'a, 'ledger, 'control> Builder<'a, 'ledger, 'control> {
    fn new(matrix: Affine, resources: &'a mut Resources<'ledger, 'control>) -> Self {
        Self {
            outline: Outline::default(),
            matrix,
            resources,
        }
    }

    fn polygon(&mut self, points: &[Point], positive: bool) -> Result<(), ModelError> {
        self.resources.control.check()?;
        let Some((&origin, &last)) = points.first().zip(points.last()) else {
            return Ok(());
        };
        let reverse = positive
            && points
                .windows(2)
                .map(|pair| (pair[0] - origin).cross(pair[1] - origin))
                .sum::<f64>()
                < 0.0;
        let mut previous = self.matrix.point(last).checked()?;
        for &point in points {
            let current = self.matrix.point(point).checked()?;
            if reverse {
                self.edge(current, previous)?;
            } else {
                self.edge(previous, current)?;
            }
            previous = current;
        }
        Ok(())
    }

    fn edge(&mut self, from: Point, to: Point) -> Result<(), ModelError> {
        self.resources.ledger.charge_work(1)?;
        if self.outline.edges.len().is_multiple_of(64) {
            self.resources.control.check()?;
        }
        self.outline.bounds.include(from);
        self.outline.bounds.include(to);
        if from.y == to.y {
            return Ok(());
        }
        let (lower, upper, winding) = if from.y < to.y {
            (from, to, 1)
        } else {
            (to, from, -1)
        };
        self.resources.push(
            &mut self.outline.edges,
            Edge {
                lower,
                upper,
                winding,
            },
        )
    }

    fn disk(&mut self, center: Point, radius: f64) -> Result<(), ModelError> {
        let radii = Point::new(radius, radius);
        let quarter = arc_steps(radii, self.matrix, self.resources)?;
        let first = self
            .matrix
            .point(center + arc_vector(radii, 0, quarter))
            .checked()?;
        let mut previous = first;
        for step in 1..4 * quarter {
            let current = self
                .matrix
                .point(center + arc_vector(radii, step, quarter))
                .checked()?;
            self.edge(previous, current)?;
            previous = current;
        }
        self.edge(previous, first)
    }
}

/// Stroke pieces have consistent winding, so overlapping caps, joins and
/// segments form one filled region even where the path crosses itself.
struct StrokeBuilder<'a, 'ledger, 'control> {
    builder: Builder<'a, 'ledger, 'control>,
    style: Stroke,
}

impl StrokeBuilder<'_, '_, '_> {
    fn contour(&mut self, contour: &Contour) -> Result<(), ModelError> {
        let points = &contour.points;
        let radius = self.style.width * 0.5;
        if points.is_empty() || radius == 0.0 {
            return Ok(());
        }
        if points.len() == 1 {
            // Open zero-length subpaths only render with non-butt caps.
            return match (contour.closed, self.style.cap) {
                (false, LineCap::Round) => self.builder.disk(points[0], radius),
                (false, LineCap::Square) => {
                    let center = points[0];
                    self.builder.polygon(
                        &[
                            center + Point::new(-radius, -radius),
                            center + Point::new(radius, -radius),
                            center + Point::new(radius, radius),
                            center + Point::new(-radius, radius),
                        ],
                        true,
                    )
                }
                _ => Ok(()),
            };
        }

        let segments = points.len() - usize::from(!contour.closed);
        for i in 0..segments {
            let mut a = points[i];
            let mut b = points[(i + 1) % points.len()];
            let Some(tangent) = direction(a, b) else {
                continue;
            };
            let normal = normal(tangent) * radius;
            if !contour.closed && self.style.cap == LineCap::Square {
                if i == 0 {
                    a = a - tangent * radius;
                }
                if i + 1 == segments {
                    b = b + tangent * radius;
                }
            }
            self.builder
                .polygon(&[a - normal, b - normal, b + normal, a + normal], true)?;
        }

        let joins = if contour.closed {
            0..points.len()
        } else {
            1..points.len() - 1
        };
        for i in joins {
            let before = points[(i + points.len() - 1) % points.len()];
            let center = points[i];
            let after = points[(i + 1) % points.len()];
            if let (Some(incoming), Some(outgoing)) =
                (direction(before, center), direction(center, after))
            {
                self.join(center, incoming, outgoing, radius)?;
            }
        }
        if !contour.closed && self.style.cap == LineCap::Round {
            self.builder.disk(points[0], radius)?;
            self.builder.disk(points[points.len() - 1], radius)?;
        }
        Ok(())
    }

    fn join(
        &mut self,
        center: Point,
        incoming: Point,
        outgoing: Point,
        radius: f64,
    ) -> Result<(), ModelError> {
        let turn = incoming.cross(outgoing);
        let alignment = incoming.dot(outgoing);
        if self.style.join == LineJoin::Round {
            return if turn != 0.0 || alignment < 0.0 {
                self.builder.disk(center, radius)
            } else {
                Ok(())
            };
        }
        if turn == 0.0 {
            return Ok(());
        }
        let side = -turn.signum() * radius;
        let a = normal(incoming) * side;
        let b = normal(outgoing) * side;
        let denominator = 1.0 + alignment;
        if self.style.join == LineJoin::Miter && denominator > 0.0 {
            let miter = (a + b) * (1.0 / denominator);
            if miter.length() / radius <= self.style.miter_limit {
                return self
                    .builder
                    .polygon(&[center, center + a, center + miter, center + b], true);
            }
        }
        self.builder
            .polygon(&[center, center + a, center + b], true)
    }
}

fn normal(direction: Point) -> Point {
    Point::new(-direction.y, direction.x)
}

fn direction(from: Point, to: Point) -> Option<Point> {
    let difference = to - from;
    let length = difference.length();
    (length != 0.0).then(|| Point::new(difference.x / length, difference.y / length))
}
