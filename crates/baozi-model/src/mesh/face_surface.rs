use crate::error::ModelError;
use crate::math::{Vec3D, cross, dot, length, normalize, sub};
use crate::profile::triangulate_loops;

use super::{Corner, Face, FaceId, PolyMesh, checked_point, non_manifold};

#[derive(Debug, Clone, PartialEq)]
pub(super) enum FaceSurface {
    Planar,
    Tessellated { local_tris: Box<[[u32; 3]]> },
}

impl PolyMesh {
    /// Stores triangles in face-local corner order without changing the logical boundary.
    /// Each triangle must reference three distinct corners and vertices, and a face
    /// with `n` corners must have `n - 2` triangles. Use
    /// [`Self::validate_surface_mesh`] to check winding, coverage and embedding.
    pub fn set_face_tessellation(
        &mut self,
        face: FaceId,
        local_tris: Vec<[u32; 3]>,
    ) -> Result<(), ModelError> {
        let boundary = self.face(face)?;
        self.ensure_tessellation_boundary(face, boundary)?;
        self.check_tessellation(face, boundary, &local_tris)?;
        self.face_surfaces[face.0 as usize] = FaceSurface::Tessellated {
            local_tris: local_tris.into_boxed_slice(),
        };
        Ok(())
    }

    /// Returns the delivered triangles as face-local corner indices in face winding order.
    /// Planar faces are triangulated on demand. Stored tessellations require the same
    /// ordered boundary vertex IDs as when they were assigned.
    pub fn triangulate_face(&self, id: FaceId) -> Result<Vec<[usize; 3]>, ModelError> {
        if let Some(triangles) = self.tessellated_face(id)? {
            return Ok(triangles
                .iter()
                .map(|triangle| triangle.map(|i| i as usize))
                .collect());
        }
        self.triangulate_planar_face(id, self.face(id)?)
    }

    pub(crate) fn triangulated_corners(
        &self,
        id: FaceId,
    ) -> Result<impl Iterator<Item = [Corner; 3]> + '_, ModelError> {
        let face = self.face(id)?;
        Ok(self
            .triangulate_face(id)?
            .into_iter()
            .map(|triangle| triangle.map(|corner| face.corners[corner])))
    }

    pub(super) fn has_tessellation(&self, id: FaceId) -> bool {
        matches!(
            self.face_surfaces.get(id.0 as usize),
            Some(FaceSurface::Tessellated { .. })
        )
    }

    pub(super) fn ensure_tessellation_boundaries(&self) -> Result<(), ModelError> {
        for (index, surface) in self.face_surfaces.iter().enumerate() {
            if let FaceSurface::Tessellated { .. } = surface {
                self.tessellated_face(FaceId(index as u32))?;
            }
        }
        Ok(())
    }

    pub(super) fn reflect_tessellations(&mut self) {
        for (face, surface) in self.faces.iter().zip(&mut self.face_surfaces) {
            if let FaceSurface::Tessellated { local_tris } = surface {
                let last = (face.corners.len() - 1) as u32;
                for [a, b, c] in local_tris.iter_mut() {
                    [*a, *b, *c] = [last - *a, last - *c, last - *b];
                }
            }
        }
    }

    fn tessellated_face(&self, id: FaceId) -> Result<Option<&[[u32; 3]]>, ModelError> {
        let Some(FaceSurface::Tessellated { local_tris }) = self.face_surfaces.get(id.0 as usize)
        else {
            return Ok(None);
        };
        let face = self.face(id)?;
        self.ensure_tessellation_boundary(id, face)?;
        self.check_tessellation(id, face, local_tris)?;
        Ok(Some(local_tris))
    }

    fn ensure_tessellation_boundary(&self, id: FaceId, face: &Face) -> Result<(), ModelError> {
        let half_edges = self.half_edges();
        let start = half_edges.partition_point(|edge| edge.face < id);
        let edges = &half_edges[start..];
        if edges.partition_point(|edge| edge.face == id) != face.corners.len()
            || !edges
                .iter()
                .zip(&face.corners)
                .all(|(edge, corner)| edge.origin == corner.vertex)
        {
            return Err(non_manifold(format!(
                "face {} tessellation boundary is out of sync with adjacency",
                id.0
            )));
        }
        Ok(())
    }

    fn check_tessellation(
        &self,
        id: FaceId,
        face: &Face,
        triangles: &[[u32; 3]],
    ) -> Result<(), ModelError> {
        if face.corners.len().checked_sub(2) != Some(triangles.len()) {
            return Err(non_manifold(format!(
                "face {} tessellation must contain n - 2 triangles",
                id.0
            )));
        }
        for triangle in triangles {
            let [Some(a), Some(b), Some(c)] = triangle.map(|i| face.corners.get(i as usize)) else {
                return Err(non_manifold(format!(
                    "face {} tessellation references an invalid corner",
                    id.0
                )));
            };
            let [a, b, c] = [a, b, c].map(|corner| corner.vertex);
            if a == b
                || b == c
                || c == a
                || [a, b, c]
                    .iter()
                    .any(|v| v.0 as usize >= self.positions.len())
            {
                return Err(non_manifold(format!(
                    "face {} tessellation must use three distinct valid vertices per triangle",
                    id.0
                )));
            }
        }
        Ok(())
    }

    pub(crate) fn face_matches_normal(
        &self,
        id: FaceId,
        test: impl Fn(Vec3D) -> bool,
    ) -> Result<bool, ModelError> {
        if self.has_tessellation(id) {
            for corners in self.triangulated_corners(id)? {
                let normal = normalize(self.triangle_area_vector(id, corners)?)
                    .ok_or_else(|| invalid_triangle_area(id))?;
                if !test(normal) {
                    return Ok(false);
                }
            }
            Ok(true)
        } else {
            Ok(test(self.face_normal(id)?))
        }
    }

    pub(super) fn triangle_area_vector(
        &self,
        id: FaceId,
        corners: [Corner; 3],
    ) -> Result<Vec3D, ModelError> {
        let [a, b, c] = corners.map(|corner| checked_point(&self.positions, corner.vertex));
        let (a, b, c) = (a?, b?, c?);
        let area = cross(sub(b, a), sub(c, a));
        let magnitude = length(area);
        if !magnitude.is_finite() || magnitude <= 0.0 {
            return Err(invalid_triangle_area(id));
        }
        Ok(area)
    }

    fn triangulate_planar_face(
        &self,
        id: FaceId,
        face: &Face,
    ) -> Result<Vec<[usize; 3]>, ModelError> {
        let normal = self.face_normal(id)?;
        if face.corners.len() == 3 {
            return Ok(vec![[0, 1, 2]]);
        }
        let mut dominant = 0;
        for (axis, component) in normal.iter().enumerate().skip(1) {
            if component.abs() > normal[dominant].abs() {
                dominant = axis;
            }
        }
        let mut axes = [(dominant + 1) % 3, (dominant + 2) % 3];
        if normal[dominant] < 0.0 {
            axes.swap(0, 1);
        }
        let origin = checked_point(&self.positions, face.corners[0].vertex)?;
        let points: Result<Vec<_>, ModelError> = face
            .corners
            .iter()
            .map(|corner| {
                let point = sub(checked_point(&self.positions, corner.vertex)?, origin);
                if dot(point, normal).abs() > length(point) * 1e-9 {
                    return Err(non_manifold(format!("face {} is not planar", id.0)));
                }
                Ok([point[axes[0]], point[axes[1]]])
            })
            .collect();
        triangulate_loops(&points?, &[]).map_err(|message| {
            non_manifold(format!("face {} triangulation failed: {message}", id.0))
        })
    }
}

fn invalid_triangle_area(id: FaceId) -> ModelError {
    non_manifold(format!(
        "face {} has a triangle with zero or non-finite area",
        id.0
    ))
}
