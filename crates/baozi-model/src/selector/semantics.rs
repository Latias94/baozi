use super::{EdgeMatch, EdgeSelector, FaceMatch, FaceSelector, SelectionWork, invalid_selector};
use crate::error::ModelError;
use crate::material::OriginSet;
use crate::math::{normalize, sub};
use crate::mesh::{Face, PolyMesh};

const ANGLE_DEG: f64 = 15.0;
const ANGLE_EPSILON: f64 = 4.0 * f64::EPSILON;

pub(super) fn has_origin(
    mesh: &PolyMesh,
    face: &Face,
    name: &str,
    work: &mut SelectionWork<'_>,
) -> Result<bool, ModelError> {
    match &face.meta.origins {
        OriginSet::Unassigned => Ok(work.implicit_origin == Some(name)),
        OriginSet::Assigned(ids) => {
            if let Some(id) = mesh.origins.get(name) {
                for &candidate in ids {
                    work.step()?;
                    if candidate == id {
                        return Ok(true);
                    }
                }
            }
            Ok(false)
        }
    }
}

impl FaceMatch<'_> {
    pub(super) fn matches_axis(
        &mut self,
        selector: &FaceSelector,
        work: &mut SelectionWork<'_>,
    ) -> Result<bool, ModelError> {
        let min_y = ANGLE_DEG.to_radians().cos() - ANGLE_EPSILON;
        let max_side_y = ANGLE_DEG.to_radians().sin() + ANGLE_EPSILON;
        for &[_, y, _] in self.measure(work)?.normals.as_slice() {
            work.step()?;
            let matches = match selector {
                FaceSelector::Top => y >= min_y,
                FaceSelector::Bottom => y <= -min_y,
                FaceSelector::Sides => y.abs() <= max_side_y,
                _ => unreachable!(),
            };
            if !matches {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

impl EdgeMatch<'_, '_> {
    pub(super) fn is_boolean_seam(&self) -> bool {
        self.mesh.boolean_seam_edges().contains(&self.vertices)
    }

    pub(super) fn on_seam(
        &self,
        a: &str,
        b: &str,
        work: &mut SelectionWork<'_>,
    ) -> Result<bool, ModelError> {
        if !self.is_boolean_seam() {
            return Ok(false);
        }
        let [f0, f1] = self.pair.map(|edge| &self.mesh.faces[edge.face.0 as usize]);
        let a0 = has_origin(self.mesh, f0, a, work)?;
        let a1 = has_origin(self.mesh, f1, a, work)?;
        if a == b {
            return Ok(a0 && a1);
        }
        let b0 = has_origin(self.mesh, f0, b, work)?;
        let b1 = has_origin(self.mesh, f1, b, work)?;
        Ok((a0 && !a1 && b1 && !b0) || (a1 && !a0 && b0 && !b1))
    }

    pub(super) fn matches_axis(&self, selector: &EdgeSelector) -> Result<bool, ModelError> {
        let [a, b] = self.vertices.map(|v| self.mesh.positions[v.0 as usize]);
        let [_, y, _] = normalize(sub(b, a))
            .ok_or_else(|| invalid_selector("edge direction requires distinct finite endpoints"))?;
        Ok(match selector {
            EdgeSelector::Vertical => y.abs() >= ANGLE_DEG.to_radians().cos() - ANGLE_EPSILON,
            EdgeSelector::Horizontal => y.abs() <= ANGLE_DEG.to_radians().sin() + ANGLE_EPSILON,
            _ => unreachable!(),
        })
    }

    pub(super) fn is_rim(
        &mut self,
        selector: &EdgeSelector,
        work: &mut SelectionWork<'_>,
    ) -> Result<bool, ModelError> {
        let sign = if *selector == EdgeSelector::TopRim {
            1.0
        } else {
            -1.0
        };
        let min_y = ANGLE_DEG.to_radians().cos() - ANGLE_EPSILON;
        let [a, b] = self
            .boundary_pair(work)?
            .map(|normal| sign * normal[1] >= min_y);
        Ok(a ^ b)
    }
}
