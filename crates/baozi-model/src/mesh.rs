//! Polygon faces and their indexed half-edge topology.

use std::collections::BTreeSet;
use std::ops::Range;

use crate::error::{ModelError, ModelErrorKind};
use crate::material::{FaceMeta, PlanarUvBasis, TagInterner, UvScaleMode};
use crate::math::{
    Mat4D, Vec3D, add, cross, det3, dot, invert_affine, is_finite, length, mul_scalar, normalize,
    sub, transform_point, transform_vec,
};
use crate::socket::Aabb64;

mod face_surface;
mod validation;

pub(crate) use face_surface::BoundaryNormals;
use face_surface::FaceSurface;

/// Index of a geometric vertex.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VertId(
    /// Zero-based index into [`PolyMesh::positions`].
    pub u32,
);

/// Index of a directed polygon boundary edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HalfEdgeId(
    /// Zero-based index into [`PolyMesh::half_edges`].
    pub u32,
);

/// Index of an undirected polygon boundary edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EdgeId(
    /// Zero-based index into [`PolyMesh::edges`].
    pub u32,
);

/// Index of a logical polygon face.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FaceId(
    /// Zero-based index into [`PolyMesh::faces`].
    pub u32,
);

/// One polygon corner with a face-varying texture coordinate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Corner {
    /// Shared geometric vertex referenced by the corner.
    pub vertex: VertId,
    /// Corner texture coordinate in the primary UV set.
    pub uv0: [f32; 2],
}

/// A polygon with outward winding and logical face metadata.
#[derive(Debug, Clone, PartialEq)]
pub struct Face {
    /// Boundary corners in winding order, without repeating the first corner.
    pub corners: Vec<Corner>,
    /// Material, smoothing, tags, and optional planar UV projection.
    pub meta: FaceMeta,
}

/// One directed occurrence of a geometric edge on a face boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HalfEdge {
    /// Start vertex of this directed edge.
    pub origin: VertId,
    /// End vertex of this directed edge.
    pub destination: VertId,
    /// Face whose boundary contains this half-edge.
    pub face: FaceId,
    /// Next directed edge on the same face.
    pub next: HalfEdgeId,
    /// Undirected edge shared by all incidences of these vertices.
    pub edge: EdgeId,
    /// Opposite half-edge when the edge has exactly two opposite incidences.
    pub twin: Option<HalfEdgeId>,
}

/// The geometric edge shared by all incidences of a boundary segment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edge {
    /// Endpoints in increasing vertex ID order.
    pub vertices: [VertId; 2],
    incidences: Range<usize>,
}

/// Counts and signed volume of a validated closed polygonal mesh.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ManifoldSummary {
    /// Number of shared geometric vertices.
    pub vertex_count: usize,
    /// Number of undirected logical polygon edges.
    pub edge_count: usize,
    /// Number of logical polygons.
    pub face_count: usize,
    /// Positive enclosed signed volume in cubic meters.
    pub signed_volume: f64,
}

/// Polygonal mesh with contiguous half-edge and geometric-edge arenas.
#[derive(Debug, Clone, PartialEq)]
pub struct PolyMesh {
    /// Shared vertex positions in meters.
    pub positions: Vec<Vec3D>,
    /// Polygon boundaries and face attributes. Rebuild adjacency after editing boundaries.
    pub faces: Vec<Face>,
    /// Interned tag names local to the mesh.
    pub tags: TagInterner,
    adjacency: Adjacency,
    face_surfaces: Vec<FaceSurface>,
    construction_edges: BTreeSet<[VertId; 2]>,
}

#[derive(Debug, Clone, PartialEq)]
struct Adjacency {
    half_edges: Vec<HalfEdge>,
    edges: Vec<Edge>,
    edge_incidences: Vec<HalfEdgeId>,
    outgoing: Vec<Option<HalfEdgeId>>,
}

impl PolyMesh {
    /// Builds topology for a polygon soup, including potentially open or non-manifold edges.
    /// Use [`Self::validate_surface_mesh`] to check that its triangles enclose a solid.
    pub fn new(
        positions: Vec<Vec3D>,
        faces: Vec<Face>,
        tags: TagInterner,
    ) -> Result<Self, ModelError> {
        let adjacency = Adjacency::build(positions.len(), &faces)?;
        let face_surfaces = vec![FaceSurface::Planar; faces.len()];
        Ok(Self {
            positions,
            faces,
            tags,
            adjacency,
            face_surfaces,
            construction_edges: BTreeSet::new(),
        })
    }

    /// Rebuilds the topology after a face boundary or vertex count changes.
    /// A face with a stored tessellation must retain its ordered boundary vertex IDs.
    pub fn rebuild_adjacency(&mut self) -> Result<(), ModelError> {
        self.ensure_tessellation_boundaries()?;
        self.adjacency = Adjacency::build(self.positions.len(), &self.faces)?;
        self.face_surfaces
            .resize(self.faces.len(), FaceSurface::Planar);
        Ok(())
    }

    /// Marks an undirected vertex pair as a construction edge, excluding it from edge selection.
    /// The pair is retained by vertex ID across adjacency rebuilds.
    pub fn mark_construction_edge(&mut self, a: VertId, b: VertId) {
        self.construction_edges.insert(canonical_edge(a, b));
    }

    pub(crate) fn construction_edge_count(&self) -> usize {
        self.construction_edges.len()
    }

    /// Returns whether an indexed edge was marked as a construction edge.
    pub fn is_construction_edge(&self, id: EdgeId) -> bool {
        self.edges()
            .get(id.0 as usize)
            .is_some_and(|edge| self.construction_edges.contains(&edge.vertices))
    }

    /// Returns the indexed half-edges in face and corner order.
    pub fn half_edges(&self) -> &[HalfEdge] {
        &self.adjacency.half_edges
    }

    /// Returns all indexed edges in endpoint ID order.
    pub fn edges(&self) -> &[Edge] {
        &self.adjacency.edges
    }

    /// Returns the half-edge IDs incident to a geometric edge, in face and corner order.
    pub fn edge_half_edges(&self, edge: EdgeId) -> Option<&[HalfEdgeId]> {
        let edge = self.edges().get(edge.0 as usize)?;
        Some(&self.adjacency.edge_incidences[edge.incidences.clone()])
    }

    /// Returns the first outgoing half-edge at each geometric vertex, when present.
    pub fn vertex_outgoing(&self) -> &[Option<HalfEdgeId>] {
        &self.adjacency.outgoing
    }

    /// Checks edge pairing, connected vertex fans, and positive enclosed volume.
    pub fn validate_closed_manifold(&self) -> Result<ManifoldSummary, ModelError> {
        let bounds = self.validate_closed_topology(&mut || Ok(()))?;
        for index in 0..self.faces.len() {
            self.face_area(FaceId(index as u32))?;
        }
        let signed_volume = self.signed_volume();
        let extent = sub(bounds.max, bounds.min).into_iter().fold(0.0, f64::max);
        check_volume(signed_volume, extent)?;
        Ok(self.manifold_summary(signed_volume))
    }

    fn validate_closed_topology(
        &self,
        step: &mut impl FnMut() -> Result<(), ModelError>,
    ) -> Result<Aabb64, ModelError> {
        self.ensure_adjacency_with(step)?;
        let &first = self
            .positions
            .first()
            .ok_or_else(|| non_manifold("mesh has no vertices"))?;
        let mut bounds = Aabb64::from_point(first);
        for (index, &point) in self.positions.iter().enumerate() {
            step()?;
            if !is_finite(point) {
                return Err(non_manifold(format!(
                    "vertex {index} has a non-finite position"
                )));
            }
            bounds.expand(point);
        }
        for edge in self.edges() {
            step()?;
            let [start, end] = edge.vertices.map(|id| self.positions[id.0 as usize]);
            if start == end {
                return Err(non_manifold(format!(
                    "edge {}–{} has zero geometric length",
                    edge.vertices[0].0, edge.vertices[1].0,
                )));
            }
            let incidences = &self.adjacency.edge_incidences[edge.incidences.clone()];
            if let [id, _] = incidences
                && self.half_edges()[id.0 as usize].twin.is_some()
            {
                continue;
            }
            return Err(non_manifold(format!(
                "edge {}–{} requires two oppositely oriented half-edges; found {} incidences",
                edge.vertices[0].0,
                edge.vertices[1].0,
                incidences.len(),
            )));
        }
        self.validate_vertex_fans(step)?;
        Ok(bounds)
    }

    fn manifold_summary(&self, signed_volume: f64) -> ManifoldSummary {
        ManifoldSummary {
            vertex_count: self.positions.len(),
            edge_count: self.edges().len(),
            face_count: self.faces.len(),
            signed_volume,
        }
    }

    fn validate_vertex_fans(
        &self,
        step: &mut impl FnMut() -> Result<(), ModelError>,
    ) -> Result<(), ModelError> {
        let mut degree = vec![0; self.positions.len()];
        for edge in self.half_edges() {
            step()?;
            degree[edge.origin.0 as usize] += 1;
        }
        for (vertex, (&first, &count)) in self.vertex_outgoing().iter().zip(&degree).enumerate() {
            let first = first
                .ok_or_else(|| non_manifold(format!("vertex {vertex} has no incident faces")))?;
            let mut current = first;
            let mut visited = 0;
            loop {
                step()?;
                let twin = self.half_edges()[current.0 as usize]
                    .twin
                    .ok_or_else(|| non_manifold(format!("vertex {vertex} has an open fan")))?;
                current = self.half_edges()[twin.0 as usize].next;
                visited += 1;
                if current == first || visited == count {
                    break;
                }
            }
            if current != first || visited != count {
                return Err(non_manifold(format!(
                    "vertex {vertex} has multiple disconnected face fans"
                )));
            }
        }
        Ok(())
    }

    /// Transforms positions and planar projections, reversing polygon winding on reflection.
    pub fn transform(&mut self, mat: &Mat4D) -> Result<(), ModelError> {
        let inverse = invert_affine(mat)?;
        let positions: Vec<_> = self
            .positions
            .iter()
            .map(|&point| transform_point(mat, point))
            .collect();
        if positions.iter().any(|&point| !is_finite(point)) {
            return Err(ModelError::singular_transform(
                "transform produced a non-finite vertex",
            ));
        }
        let reflected = det3(mat) < 0.0;
        self.ensure_tessellation_boundaries()?;
        let mut faces = self.faces.clone();
        for face in &mut faces {
            if let Some(basis) = face.meta.uv_basis {
                let basis = transformed_basis(basis, face.meta.uv_scale_mode, mat, &inverse)?;
                if face.meta.uv_scale_mode == UvScaleMode::WorldTexelDensity {
                    for corner in &mut face.corners {
                        let point = checked_point(&positions, corner.vertex)?;
                        corner.uv0 = basis.project(point);
                        if corner.uv0.iter().any(|value| !value.is_finite()) {
                            return Err(ModelError::singular_transform(
                                "transform produced a non-finite UV",
                            ));
                        }
                    }
                }
                face.meta.uv_basis = Some(basis);
            }
            if reflected {
                face.corners.reverse();
            }
        }
        if reflected {
            self.adjacency = Adjacency::build(positions.len(), &faces)?;
            self.reflect_tessellations();
            self.face_surfaces.resize(faces.len(), FaceSurface::Planar);
        } else {
            self.ensure_adjacency()?;
        }
        self.positions = positions;
        self.faces = faces;
        Ok(())
    }

    /// Returns the bounds of a nonempty mesh with finite vertex positions.
    pub fn aabb(&self) -> Option<Aabb64> {
        let (&first, rest) = self.positions.split_first()?;
        if !is_finite(first) {
            return None;
        }
        let mut bounds = Aabb64::from_point(first);
        for &point in rest {
            if !is_finite(point) {
                return None;
            }
            bounds.expand(point);
        }
        Some(bounds)
    }

    /// Computes oriented volume using a mesh-local reference point and any stored tessellations.
    /// Returns NaN for invalid indices, stale tessellations or non-finite contributions.
    pub fn signed_volume(&self) -> f64 {
        let Some(&origin) = self.positions.first() else {
            return 0.0;
        };
        let mut volume = VolumeSum::default();
        for (index, face) in self.faces.iter().enumerate() {
            let id = FaceId(index as u32);
            if self.has_tessellation(id) {
                let Ok(triangles) = self.triangulated_corners(id) else {
                    return f64::NAN;
                };
                for triangle in triangles {
                    let points = triangle.map(|corner| self.positions[corner.vertex.0 as usize]);
                    volume.add(tetrahedron_volume(points, origin));
                }
                continue;
            }
            let Some(first) = face.corners.first() else {
                continue;
            };
            let Ok(point) = checked_point(&self.positions, first.vertex) else {
                return f64::NAN;
            };
            let Ok(area) = area_vector(&self.positions, face) else {
                return f64::NAN;
            };
            volume.add(dot(sub(point, origin), area) / 6.0);
        }
        volume.total
    }

    /// Returns the unit normal implied by a logical polygon's winding.
    pub fn face_normal(&self, id: FaceId) -> Result<Vec3D, ModelError> {
        self.face_normal_with(id, &mut || Ok(()))
    }

    pub(crate) fn face_normal_with(
        &self,
        id: FaceId,
        step: &mut impl FnMut() -> Result<(), ModelError>,
    ) -> Result<Vec3D, ModelError> {
        normalize(self.face_area_vector_with(id, step)?)
            .ok_or_else(|| non_manifold(format!("face {} has zero or non-finite area", id.0)))
    }

    pub(crate) fn face_area_vector_with(
        &self,
        id: FaceId,
        step: &mut impl FnMut() -> Result<(), ModelError>,
    ) -> Result<Vec3D, ModelError> {
        area_vector_with(&self.positions, self.face(id)?, step)
    }

    /// Returns the area in square meters, summing the delivered triangles for a tessellated face.
    pub fn face_area(&self, id: FaceId) -> Result<f64, ModelError> {
        let area = if self.has_tessellation(id) {
            self.triangulated_corners(id)?
                .try_fold(0.0, |sum, corners| {
                    Ok::<_, ModelError>(sum + length(self.triangle_area_vector(id, corners)?) * 0.5)
                })?
        } else {
            length(area_vector(&self.positions, self.face(id)?)?) * 0.5
        };
        if !area.is_finite() || area <= 0.0 {
            return Err(non_manifold(format!(
                "face {} has zero or non-finite area",
                id.0
            )));
        }
        Ok(area)
    }

    pub(crate) fn edge_pair(&self, id: EdgeId) -> Result<[&HalfEdge; 2], ModelError> {
        if let Some([first, second]) = self.edge_half_edges(id) {
            let edge = &self.half_edges()[first.0 as usize];
            if edge.twin == Some(*second) {
                return Ok([edge, &self.half_edges()[second.0 as usize]]);
            }
        }
        Err(non_manifold(format!(
            "edge {} has no oppositely oriented pair",
            id.0
        )))
    }

    pub(crate) fn ensure_adjacency(&self) -> Result<(), ModelError> {
        self.ensure_adjacency_with(&mut || Ok(()))
    }

    pub(crate) fn ensure_adjacency_with(
        &self,
        step: &mut impl FnMut() -> Result<(), ModelError>,
    ) -> Result<(), ModelError> {
        if self.positions.len() != self.vertex_outgoing().len() {
            return Err(non_manifold("mesh vertex count changed; rebuild adjacency"));
        }
        let mut half_edges = self.half_edges().iter();
        for (face_index, face) in self.faces.iter().enumerate() {
            step()?;
            if face.corners.len() < 3 {
                return Err(non_manifold(format!(
                    "face {face_index} has too few corners"
                )));
            }
            for (corner, next) in face_edges(face) {
                step()?;
                if !half_edges.next().is_some_and(|edge| {
                    edge.face.0 as usize == face_index
                        && edge.origin == corner.vertex
                        && edge.destination == next.vertex
                }) {
                    return Err(non_manifold(
                        "mesh face boundaries changed; rebuild adjacency",
                    ));
                }
            }
        }
        if half_edges.next().is_some() {
            return Err(non_manifold(
                "mesh face boundaries changed; rebuild adjacency",
            ));
        }
        Ok(())
    }

    fn face(&self, id: FaceId) -> Result<&Face, ModelError> {
        self.faces
            .get(id.0 as usize)
            .ok_or_else(|| non_manifold(format!("face {} is out of range", id.0)))
    }
}

impl Adjacency {
    fn build(vertex_count: usize, faces: &[Face]) -> Result<Self, ModelError> {
        checked_index(vertex_count)?;
        checked_index(faces.len())?;
        let count = faces.iter().try_fold(0_usize, |count, face| {
            count
                .checked_add(face.corners.len())
                .ok_or_else(index_overflow)
        })?;
        checked_index(count)?;
        let mut half_edges = Vec::with_capacity(count);
        let mut outgoing = vec![None; vertex_count];
        for (index, face) in faces.iter().enumerate() {
            let first = half_edges.len();
            let face_id = FaceId(index as u32);
            validate_face_indices(face, vertex_count, face_id)?;
            for (index, (corner, next)) in face_edges(face).enumerate() {
                let id = HalfEdgeId(half_edges.len() as u32);
                outgoing[corner.vertex.0 as usize].get_or_insert(id);
                half_edges.push(HalfEdge {
                    origin: corner.vertex,
                    destination: next.vertex,
                    face: face_id,
                    next: HalfEdgeId((first + (index + 1) % face.corners.len()) as u32),
                    edge: EdgeId(0),
                    twin: None,
                });
            }
        }
        let mut edge_incidences: Vec<_> = (0..count as u32).map(HalfEdgeId).collect();
        edge_incidences.sort_unstable_by_key(|&id| (endpoints(half_edges[id.0 as usize]), id));
        let mut edges = Vec::new();
        let mut start = 0;
        while start < edge_incidences.len() {
            let edge = EdgeId(edges.len() as u32);
            let vertices = endpoints(half_edges[edge_incidences[start].0 as usize]);
            let mut end = start + 1;
            while end < edge_incidences.len()
                && endpoints(half_edges[edge_incidences[end].0 as usize]) == vertices
            {
                end += 1;
            }
            let group = &edge_incidences[start..end];
            edges.push(Edge {
                vertices,
                incidences: start..end,
            });
            start = end;
            for id in group {
                half_edges[id.0 as usize].edge = edge;
            }
            if let [a, b] = *group
                && half_edges[a.0 as usize].origin == half_edges[b.0 as usize].destination
            {
                half_edges[a.0 as usize].twin = Some(b);
                half_edges[b.0 as usize].twin = Some(a);
            }
        }
        Ok(Self {
            half_edges,
            edges,
            edge_incidences,
            outgoing,
        })
    }
}

fn endpoints(edge: HalfEdge) -> [VertId; 2] {
    canonical_edge(edge.origin, edge.destination)
}

fn canonical_edge(a: VertId, b: VertId) -> [VertId; 2] {
    [a.min(b), a.max(b)]
}

fn face_edges(face: &Face) -> impl Iterator<Item = (&Corner, &Corner)> {
    face.corners.iter().zip(face.corners.iter().cycle().skip(1))
}

fn validate_face_indices(face: &Face, vertex_count: usize, id: FaceId) -> Result<(), ModelError> {
    let corners = &face.corners;
    if corners.len() < 3
        || corners
            .iter()
            .any(|corner| corner.vertex.0 as usize >= vertex_count)
    {
        return Err(non_manifold(format!(
            "face {} has too few corners or an invalid vertex index",
            id.0
        )));
    }
    let has_duplicate = if corners.len() <= 8 {
        corners.iter().enumerate().any(|(index, corner)| {
            corners[..index]
                .iter()
                .any(|previous| previous.vertex == corner.vertex)
        })
    } else {
        let mut seen = BTreeSet::new();
        corners.iter().any(|corner| !seen.insert(corner.vertex))
    };
    if has_duplicate {
        return Err(non_manifold(format!("face {} repeats a vertex", id.0)));
    }
    Ok(())
}

fn checked_index(count: usize) -> Result<u32, ModelError> {
    u32::try_from(count).map_err(|_| index_overflow())
}

fn index_overflow() -> ModelError {
    ModelError::new(
        ModelErrorKind::BudgetExceeded,
        "mesh index capacity exceeded",
    )
}

fn checked_point(positions: &[Vec3D], vertex: VertId) -> Result<Vec3D, ModelError> {
    positions
        .get(vertex.0 as usize)
        .copied()
        .ok_or_else(|| non_manifold(format!("vertex {} is out of range", vertex.0)))
}

fn area_vector(positions: &[Vec3D], face: &Face) -> Result<Vec3D, ModelError> {
    area_vector_with(positions, face, &mut || Ok(()))
}

fn area_vector_with(
    positions: &[Vec3D],
    face: &Face,
    step: &mut impl FnMut() -> Result<(), ModelError>,
) -> Result<Vec3D, ModelError> {
    if face.corners.len() < 3 {
        return Err(non_manifold("polygon requires at least three corners"));
    }
    step()?;
    let origin = checked_point(positions, face.corners[0].vertex)?;
    step()?;
    let mut previous = sub(checked_point(positions, face.corners[1].vertex)?, origin);
    let mut area = [0.0; 3];
    for corner in &face.corners[2..] {
        step()?;
        let current = sub(checked_point(positions, corner.vertex)?, origin);
        area = add(area, cross(previous, current));
        previous = current;
    }
    Ok(area)
}

fn transformed_basis(
    basis: PlanarUvBasis,
    mode: UvScaleMode,
    mat: &Mat4D,
    inverse: &Mat4D,
) -> Result<PlanarUvBasis, ModelError> {
    let project_axis = |axis| {
        let covector = std::array::from_fn(|column| {
            dot(
                axis,
                [inverse[0][column], inverse[1][column], inverse[2][column]],
            )
        });
        if mode == UvScaleMode::WorldTexelDensity && length(axis) > 0.0 {
            mul_scalar(covector, length(transform_vec(mat, axis)) / length(axis))
        } else {
            covector
        }
    };
    let origin = transform_point(mat, basis.origin);
    let u_axis = project_axis(basis.u_axis);
    let v_axis = project_axis(basis.v_axis);
    if !is_finite(origin)
        || !is_finite(u_axis)
        || !is_finite(v_axis)
        || !basis.texels_per_meter.is_finite()
    {
        return Err(ModelError::singular_transform(
            "transform produced a non-finite UV basis",
        ));
    }
    Ok(PlanarUvBasis {
        origin,
        u_axis,
        v_axis,
        ..basis
    })
}

fn non_manifold(message: impl Into<String>) -> ModelError {
    ModelError::new(ModelErrorKind::NonManifoldInput, message)
}

fn check_volume(volume: f64, extent: f64) -> Result<(), ModelError> {
    if !significant_volume(volume, extent) || volume <= 0.0 {
        return Err(non_manifold(format!(
            "mesh must have positive enclosed volume significant relative to its extent; found {volume}"
        )));
    }
    Ok(())
}

fn significant_volume(volume: f64, extent: f64) -> bool {
    // Divide by each length in turn to avoid overflowing the cubed extent.
    volume.is_finite() && extent > 0.0 && volume.abs() / extent / extent / extent > 1e-12
}

fn tetrahedron_volume([a, b, c]: [Vec3D; 3], origin: Vec3D) -> f64 {
    dot(sub(a, origin), cross(sub(b, origin), sub(c, origin))) / 6.0
}

#[derive(Default)]
struct VolumeSum {
    total: f64,
    correction: f64,
}

impl VolumeSum {
    fn add(&mut self, volume: f64) {
        let contribution = volume - self.correction;
        let next = self.total + contribution;
        self.correction = (next - self.total) - contribution;
        self.total = next;
    }
}
