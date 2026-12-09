use super::control::{Work, WorkResult};
use super::extract::Body;
use super::math::{Bounds, Point};
use super::predicates::Indeterminate;
use super::tri_tri;

/// The shared supporting plane of two closed shells in opposite half-spaces.
pub(super) struct PlanarPatch {
    axis: usize,
    offset: f64,
}

impl PlanarPatch {
    pub(super) fn between([a, b]: [&Body; 2]) -> Option<Self> {
        if [a, b]
            .into_iter()
            .any(|body| !body.closed || body.components.len() != 1)
        {
            return None;
        }
        let (a, b) = a.bounds.zip(b.bounds)?;
        (0..3).find_map(|axis| {
            // Bounds enclose every triangle vertex. Equality proves that the
            // interiors cannot meet, including along any noncoplanar faces.
            // A tolerance here could hide a crossing by a protruding vertex.
            let offset = if a.max[axis] == b.min[axis] {
                a.max[axis]
            } else if b.max[axis] == a.min[axis] {
                b.max[axis]
            } else {
                return None;
            };
            Some(Self { axis, offset })
        })
    }

    pub(super) fn witness(
        &self,
        [a, b]: [&Body; 2],
        work: &mut Work<'_>,
    ) -> WorkResult<Result<Option<Point>, Indeterminate>> {
        let on_plane = |bounds: Bounds| {
            bounds.min[self.axis] <= self.offset && self.offset <= bounds.max[self.axis]
        };
        let mut witness = Ok(None);
        a.tree
            .visit_pairs_while(&b.tree, 0.0, work, |left, right, work| {
                let (a, b) = (&a.triangles[left], &b.triangles[right]);
                if on_plane(a.bounds) && on_plane(b.bounds) && a.bounds.overlaps(b.bounds) {
                    work.check_triangle()?;
                    match tri_tri::intersect(a, b, 0.0) {
                        Ok(Some(hit)) => {
                            witness = Ok(Some(hit.points[0]));
                            return Ok(false);
                        }
                        Ok(None) => (),
                        Err(error) => {
                            witness = Err(error);
                            return Ok(false);
                        }
                    }
                }
                Ok(true)
            })?;
        Ok(witness)
    }
}
