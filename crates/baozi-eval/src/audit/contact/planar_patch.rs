use super::control::{Work, WorkResult};
use super::extract::Body;
use super::math::{Bounds, Point};
use super::predicates::Indeterminate;
use super::tri_tri;

/// A shared supporting plane or a thin overlap slab between two closed shells.
pub(super) struct PlanarPatch {
    axis: usize,
    slab: [f64; 2],
}

impl PlanarPatch {
    pub(super) fn between([a, b]: [&Body; 2], flush_epsilon: f64) -> Option<Self> {
        if [a, b]
            .into_iter()
            .any(|body| !body.closed || body.components.len() != 1)
        {
            return None;
        }
        let (a, b) = a.bounds.zip(b.bounds)?;
        (0..3).find_map(|axis| {
            // Require each shell to extend beyond the other's bounds so a
            // completely enclosed thin shell still gets the occupancy check.
            let slab = if a.min[axis] < b.min[axis] && a.max[axis] < b.max[axis] {
                [b.min[axis], a.max[axis]]
            } else if b.min[axis] < a.min[axis] && b.max[axis] < a.max[axis] {
                [a.min[axis], b.max[axis]]
            } else {
                return None;
            };
            // Every vertex lies within these bounds. The slab width therefore
            // bounds the translation needed to separate the interiors. Keep
            // the flush limit exclusive, as in the full penetration query.
            let overlap = slab[1] - slab[0];
            (0.0..flush_epsilon)
                .contains(&overlap)
                .then_some(Self { axis, slab })
        })
    }

    pub(super) fn witness(
        &self,
        [a, b]: [&Body; 2],
        work: &mut Work<'_>,
    ) -> WorkResult<Result<Option<Point>, Indeterminate>> {
        let on_slab = |bounds: Bounds| {
            bounds.min[self.axis] <= self.slab[1] && self.slab[0] <= bounds.max[self.axis]
        };
        let slab_epsilon = self.slab[1] - self.slab[0];
        let mut witness = Ok(None);
        a.tree
            .visit_pairs_while(&b.tree, 0.0, work, |left, right, work| {
                let (a, b) = (&a.triangles[left], &b.triangles[right]);
                if on_slab(a.bounds) && on_slab(b.bounds) && a.bounds.overlaps(b.bounds) {
                    work.check_triangle()?;
                    // The allowance demotes shallow crossings. The triangle
                    // predicate still requires an actual surface intersection,
                    // preserving measured distances for separated faces.
                    match tri_tri::intersect(a, b, slab_epsilon) {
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
