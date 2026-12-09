use crate::ModelLedger;
use crate::budget::overflow;
use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::math::{Vec3D, cross, dot, length, normalize, sub};
use crate::profile::TriangulationScratch;

use super::{Corner, EdgeId, Face, FaceId, HalfEdge, PolyMesh, checked_point, non_manifold};

#[derive(Debug, Clone, PartialEq)]
pub(super) enum FaceSurface {
    Planar,
    Tessellated {
        local_tris: Box<[[u32; 3]]>,
        split_control_face: bool,
    },
}

/// Reusable projection and triangulation scratch for planar faces.
#[derive(Default)]
pub(crate) struct FaceTriangulationScratch {
    points: Vec<[f64; 2]>,
    triangulation: TriangulationScratch,
}

impl FaceTriangulationScratch {
    fn reserve(&mut self, corners: usize, ledger: &mut ModelLedger) -> Result<(), ModelError> {
        if self.points.capacity() < corners {
            // Earcut does not expose its capacity. Bound its scratch and the
            // directed-edge validation buffers by the largest polygon seen.
            ledger.charge_buffer(corners - self.points.capacity(), 512)?;
            self.points.clear();
            self.points
                .try_reserve_exact(corners)
                .map_err(|_| overflow())?;
        }
        Ok(())
    }
}

pub(crate) enum BoundaryNormals {
    Planar(Vec3D),
    Tessellated(Vec<Option<Vec3D>>),
}

impl BoundaryNormals {
    pub(crate) fn normal_at(&self, corner: usize) -> Result<Vec3D, ModelError> {
        match self {
            Self::Planar(normal) => Ok(*normal),
            Self::Tessellated(normals) => normals.get(corner).copied().flatten().ok_or_else(|| {
                non_manifold("tessellation does not cover the requested boundary edge")
            }),
        }
    }
}

impl PolyMesh {
    /// Stores triangles in face-local corner order without changing the logical boundary.
    /// Each triangle must reference three distinct corners and vertices, and a face
    /// with `n` corners must have `n - 2` triangles. Use
    /// [`Self::validate_surface_mesh`] to check winding, coverage and embedding.
    /// Subdivision uses these triangles as control faces.
    /// Use [`Self::set_render_tessellation`] when the diagonals are only for delivery.
    pub fn set_face_tessellation(
        &mut self,
        face: FaceId,
        local_tris: Vec<[u32; 3]>,
    ) -> Result<(), ModelError> {
        self.store_face_tessellation(face, local_tris, true)
    }

    /// Stores triangles for rendering and geometric queries while retaining the
    /// polygon boundary as a control face. Subdivision can still split a polygon
    /// whose mean lies outside its strict kernel.
    pub fn set_render_tessellation(
        &mut self,
        face: FaceId,
        local_tris: Vec<[u32; 3]>,
    ) -> Result<(), ModelError> {
        self.store_face_tessellation(face, local_tris, false)
    }

    fn store_face_tessellation(
        &mut self,
        face: FaceId,
        local_tris: Vec<[u32; 3]>,
        split_control_face: bool,
    ) -> Result<(), ModelError> {
        let boundary = self.face(face)?;
        self.ensure_attribute_boundary(face, boundary, "tessellation", &mut || Ok(()))?;
        self.check_tessellation(face, boundary, &local_tris, &mut || Ok(()))?;
        self.face_surfaces[face.0 as usize] = FaceSurface::Tessellated {
            local_tris: local_tris.into_boxed_slice(),
            split_control_face,
        };
        Ok(())
    }

    /// Returns the delivered triangles as face-local corner indices in face winding order.
    /// Planar faces are triangulated on demand. Stored tessellations require the same
    /// ordered boundary vertex IDs as when they were assigned.
    pub fn triangulate_face(&self, id: FaceId) -> Result<Vec<[usize; 3]>, ModelError> {
        self.triangulate_face_with_control(id, CsgControl::default())
    }

    pub(crate) fn triangulate_face_with_control(
        &self,
        id: FaceId,
        control: CsgControl<'_>,
    ) -> Result<Vec<[usize; 3]>, ModelError> {
        control.check()?;
        if let Some(triangles) = self.tessellated_face_with(id, &mut || control.check())? {
            return Ok(triangles
                .iter()
                .map(|triangle| triangle.map(|i| i as usize))
                .collect());
        }
        let face = self.face(id)?;
        if face.corners.len() == 3 {
            self.face_normal_with(id, &mut || control.check())?;
            return Ok(vec![[0, 1, 2]]);
        }
        let mut scratch = FaceTriangulationScratch::default();
        self.triangulate_planar_face(id, face, &mut scratch, control)?;
        Ok(scratch.triangulation.into_triangles())
    }

    pub(crate) fn triangulate_planar_face_with_scratch<'a>(
        &self,
        id: FaceId,
        scratch: &'a mut FaceTriangulationScratch,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<&'a [[usize; 3]], ModelError> {
        let face = self.face(id)?;
        scratch.reserve(face.corners.len(), ledger)?;
        self.triangulate_planar_face(id, face, scratch, control)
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

    pub(crate) fn has_tessellation(&self, id: FaceId) -> bool {
        matches!(
            self.face_surfaces.get(id.0 as usize),
            Some(FaceSurface::Tessellated { .. })
        )
    }

    pub(crate) fn requires_control_split(&self, id: FaceId) -> bool {
        matches!(
            self.face_surfaces.get(id.0 as usize),
            Some(FaceSurface::Tessellated {
                split_control_face: true,
                ..
            })
        )
    }

    pub(super) fn ensure_tessellation_boundaries(&self) -> Result<(), ModelError> {
        for (index, surface) in self.face_surfaces.iter().enumerate() {
            if let FaceSurface::Tessellated { .. } = surface {
                self.tessellated_face_with(FaceId(index as u32), &mut || Ok(()))?;
            }
        }
        Ok(())
    }

    pub(super) fn reflect_tessellations(&mut self) {
        for (face, surface) in self.faces.iter().zip(&mut self.face_surfaces) {
            if let FaceSurface::Tessellated { local_tris, .. } = surface {
                let last = (face.corners.len() - 1) as u32;
                for [a, b, c] in local_tris.iter_mut() {
                    [*a, *b, *c] = [last - *a, last - *c, last - *b];
                }
            }
        }
    }

    pub(crate) fn tessellated_face_with(
        &self,
        id: FaceId,
        step: &mut impl FnMut() -> Result<(), ModelError>,
    ) -> Result<Option<&[[u32; 3]]>, ModelError> {
        let Some(FaceSurface::Tessellated { local_tris, .. }) =
            self.face_surfaces.get(id.0 as usize)
        else {
            return Ok(None);
        };
        let face = self.face(id)?;
        self.ensure_attribute_boundary(id, face, "tessellation", step)?;
        self.check_tessellation(id, face, local_tris, step)?;
        Ok(Some(local_tris))
    }

    pub(super) fn ensure_attribute_boundary(
        &self,
        id: FaceId,
        face: &Face,
        attribute: &str,
        step: &mut impl FnMut() -> Result<(), ModelError>,
    ) -> Result<(), ModelError> {
        let stale = || {
            non_manifold(format!(
                "face {} {attribute} boundary is out of sync with adjacency",
                id.0,
            ))
        };
        let half_edges = self.half_edges();
        let start = half_edges.partition_point(|edge| edge.face < id);
        let edges = &half_edges[start..];
        if edges.partition_point(|edge| edge.face == id) != face.corners.len() {
            return Err(stale());
        }
        for (edge, corner) in edges.iter().zip(&face.corners) {
            step()?;
            if edge.origin != corner.vertex {
                return Err(stale());
            }
        }
        Ok(())
    }

    fn check_tessellation(
        &self,
        id: FaceId,
        face: &Face,
        triangles: &[[u32; 3]],
        step: &mut impl FnMut() -> Result<(), ModelError>,
    ) -> Result<(), ModelError> {
        if face.corners.len().checked_sub(2) != Some(triangles.len()) {
            return Err(non_manifold(format!(
                "face {} tessellation must contain n - 2 triangles",
                id.0
            )));
        }
        for triangle in triangles {
            step()?;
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

    /// Returns the angle between the incident surface triangles in degrees, with zero for flat edges.
    pub fn edge_dihedral_angle_deg(&self, id: EdgeId) -> Result<f64, ModelError> {
        let [first, second] = self.edge_pair(id)?;
        let [a, b] = [first, second].map(|edge| {
            self.boundary_normals(edge.face, &mut || Ok(()))?
                .normal_at(self.boundary_corner(edge))
        });
        Ok(self.signed_dihedral_from_normals(first, a?, b?)?.abs())
    }

    pub(crate) fn signed_dihedral_from_normals(
        &self,
        first: &HalfEdge,
        normal_a: Vec3D,
        normal_b: Vec3D,
    ) -> Result<f64, ModelError> {
        let end = checked_point(&self.positions, first.destination)?;
        let start = checked_point(&self.positions, first.origin)?;
        let direction = normalize(sub(end, start)).ok_or_else(|| {
            non_manifold(format!("edge {} has no finite direction", first.edge.0))
        })?;
        let sine = dot(cross(normal_a, normal_b), direction);
        Ok(sine.atan2(dot(normal_a, normal_b)).to_degrees())
    }

    pub(crate) fn boundary_normals(
        &self,
        id: FaceId,
        step: &mut impl FnMut() -> Result<(), ModelError>,
    ) -> Result<BoundaryNormals, ModelError> {
        let Some(triangles) = self.tessellated_face_with(id, step)? else {
            return Ok(BoundaryNormals::Planar(self.face_normal_with(id, step)?));
        };
        let corners = &self.face(id)?.corners;
        let mut normals = vec![None; corners.len()];
        for &triangle in triangles {
            step()?;
            let triangle = triangle.map(|corner| corner as usize);
            let normal = normalize(self.triangle_area_vector(id, triangle.map(|i| corners[i]))?)
                .ok_or_else(|| invalid_triangle_area(id))?;
            for i in 0..3 {
                let from = triangle[i];
                let to = triangle[(i + 1) % 3];
                if (from + 1) % corners.len() == to && normals[from].replace(normal).is_some() {
                    return Err(non_manifold(
                        "tessellation repeats a directed boundary edge",
                    ));
                }
            }
        }
        Ok(BoundaryNormals::Tessellated(normals))
    }

    pub(crate) fn boundary_corner(&self, half_edge: &HalfEdge) -> usize {
        let start = self
            .half_edges()
            .partition_point(|edge| edge.face < half_edge.face);
        let next = half_edge.next.0 as usize;
        if next == start {
            self.faces[half_edge.face.0 as usize].corners.len() - 1
        } else {
            next - start - 1
        }
    }

    pub(crate) fn triangle_area_vector(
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

    fn triangulate_planar_face<'a>(
        &self,
        id: FaceId,
        face: &Face,
        scratch: &'a mut FaceTriangulationScratch,
        control: CsgControl<'_>,
    ) -> Result<&'a [[usize; 3]], ModelError> {
        let normal = self.face_normal_with(id, &mut || control.check())?;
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
        scratch.points.clear();
        for corner in &face.corners {
            control.check()?;
            let point = sub(checked_point(&self.positions, corner.vertex)?, origin);
            if dot(point, normal).abs() > length(point) * 1e-9 {
                return Err(non_manifold(format!("face {} is not planar", id.0)));
            }
            scratch.points.push([point[axes[0]], point[axes[1]]]);
        }
        scratch
            .triangulation
            .triangulate_with_control(&scratch.points, &[], control, |message| {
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
