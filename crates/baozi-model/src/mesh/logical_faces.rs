use crate::budget::{ModelLedger, product};
use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::math::{Vec3D, cross, dot, length};

use super::{EdgeId, FaceId, PolyMesh};

impl PolyMesh {
    #[cfg(feature = "csg")]
    pub(crate) fn set_logical_face_groups(&mut self, representatives: Vec<FaceId>) {
        debug_assert_eq!(representatives.len(), self.faces.len());
        self.logical_face_groups = representatives;
    }

    /// A recovered coplanar face with holes is represented by several polygons.
    /// Source groups also retain the identity of disconnected recovered islands.
    pub(crate) fn logical_face_ids(
        &self,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Vec<FaceId>, ModelError> {
        control.check()?;
        ledger.charge_buffer(self.faces.len(), size_of::<FaceId>())?;
        ledger.charge_work(self.faces.len())?;
        let mut ids = if self.logical_face_groups.len() == self.faces.len() {
            self.logical_face_groups.clone()
        } else {
            (0..self.faces.len() as u32).map(FaceId).collect()
        };
        if self.triangulation_diagonals().is_empty() {
            return Ok(ids);
        }
        ledger.charge_buffer(self.faces.len(), size_of::<Option<Vec3D>>())?;
        ledger.charge_work(product(self.half_edges().len(), 2)?)?;
        let edge_search = 1 + self.edges().len().checked_ilog2().unwrap_or(0) as usize;
        ledger.charge_work(product(self.triangulation_diagonals().len(), edge_search)?)?;
        let mut planes = vec![None; self.faces.len()];
        for (index, &edge) in self.triangulation_diagonals().iter().enumerate() {
            if index.is_multiple_of(256) {
                control.check()?;
            }
            let Some(id) = self.edge_id(edge) else {
                continue;
            };
            self.join_diagonal(id, &mut planes, &mut ids, control)?;
        }
        for i in 0..ids.len() {
            if i.is_multiple_of(256) {
                control.check()?;
            }
            ids[i] = representative(&mut ids, FaceId(i as u32));
        }
        Ok(ids)
    }

    fn join_diagonal(
        &self,
        id: EdgeId,
        planes: &mut [Option<Vec3D>],
        ids: &mut [FaceId],
        control: CsgControl<'_>,
    ) -> Result<(), ModelError> {
        let [a, b] = self.edge_pair(id)?.map(|half| half.face);
        for face in [a, b] {
            let plane = &mut planes[face.0 as usize];
            if plane.is_none() {
                *plane = Some(
                    crate::ops::planar_face(self, face, control)?.map_or([0.0; 3], |(n, _)| n),
                );
            }
        }
        // Both polygons contain the same edge, so parallel outward normals establish coplanarity.
        let [normal_a, normal_b] = [a, b].map(|face| planes[face.0 as usize].unwrap());
        if dot(normal_a, normal_b) > 0.0 && length(cross(normal_a, normal_b)) <= 1e-10 {
            let a = representative(ids, a);
            let b = representative(ids, b);
            ids[a.max(b).0 as usize] = a.min(b);
        }
        Ok(())
    }
}

fn representative(ids: &mut [FaceId], mut id: FaceId) -> FaceId {
    while ids[id.0 as usize] != id {
        let parent = ids[id.0 as usize];
        ids[id.0 as usize] = ids[parent.0 as usize];
        id = parent;
    }
    id
}
