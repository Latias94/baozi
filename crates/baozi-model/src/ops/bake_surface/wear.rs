//! Physical falloff around convex edges of the original polygon topology.

use crate::error::{ModelError, ModelErrorKind};
use crate::math::{Vec3D, cross, dot, length, normalize, sub};
use crate::mesh::{BoundaryNormals, EdgeId, FaceId, HalfEdge, PolyMesh};
use crate::recipe::EdgeWearSpec;
use crate::socket::Aabb64;

use super::bvh::{Bvh, Entry, bounds};
use super::{Work, in_unit_interval, invalid};

pub(super) struct EdgeWear {
    segments: Bvh<Segment>,
    width: f64,
    intensity: f64,
}

impl EdgeWear {
    pub(super) fn validate(spec: &EdgeWearSpec) -> Result<(), ModelError> {
        if !spec.wear_color.into_iter().all(in_unit_interval) {
            return Err(invalid(
                "edge_wear.wear_color channels must be within 0..=1",
            ));
        }
        if !in_unit_interval(spec.wear_roughness) {
            return Err(invalid("edge_wear.wear_roughness must be within 0..=1"));
        }
        if !in_unit_interval(spec.wear_metallic) {
            return Err(invalid("edge_wear.wear_metallic must be within 0..=1"));
        }
        if !(0.0..=180.0).contains(&spec.dihedral_threshold_deg) {
            return Err(invalid(
                "edge_wear.dihedral_threshold_deg must be within 0..=180",
            ));
        }
        if !spec.wear_width_m.is_finite() || spec.wear_width_m <= 0.0 {
            return Err(invalid(
                "edge_wear.wear_width_m must be finite and positive",
            ));
        }
        if !in_unit_interval(spec.intensity) {
            return Err(invalid("edge_wear.intensity must be within 0..=1"));
        }
        Ok(())
    }

    pub(super) fn new(
        mesh: &PolyMesh,
        spec: &EdgeWearSpec,
        work: &mut Work<'_, '_>,
    ) -> Result<Option<Self>, ModelError> {
        if spec.intensity == 0.0 || spec.dihedral_threshold_deg == 180.0 {
            return Ok(None);
        }
        mesh.ensure_adjacency_with(&mut || work.step(1))?;
        let mut normals = Vec::new();
        let mut entries = Vec::new();
        for (index, edge) in mesh.edges().iter().enumerate() {
            work.step(1)?;
            let id = EdgeId(index as u32);
            if mesh.is_construction_edge(id)
                || mesh.triangulation_diagonals().contains(&edge.vertices)
            {
                continue;
            }
            let Some(&[first, second]) = mesh.edge_half_edges(id) else {
                continue;
            };
            let first = &mesh.half_edges()[first.0 as usize];
            if first.twin != Some(second) {
                continue;
            }
            let second = &mesh.half_edges()[second.0 as usize];
            if normals.is_empty() {
                normals = work.empty_slots(mesh.faces.len())?;
            }
            let a = boundary_normal(mesh, first, &mut normals, work)?;
            let b = boundary_normal(mesh, second, &mut normals, work)?;
            let dihedral = mesh.signed_dihedral_from_normals(first, a, b)?;
            if dihedral > spec.dihedral_threshold_deg {
                let points = edge.vertices.map(|id| mesh.positions[id.0 as usize]);
                let segment = Segment::new(points)?;
                if entries.len() == entries.capacity() {
                    let additional = entries.len().max(4);
                    work.reserve(&mut entries, additional)?;
                }
                entries.push(Entry {
                    id: index,
                    bounds: bounds(points),
                    geometry: segment,
                });
            }
        }
        if entries.is_empty() {
            return Ok(None);
        }
        drop(normals);
        Ok(Some(Self {
            segments: Bvh::build(entries, work)?,
            width: spec.wear_width_m,
            intensity: f64::from(spec.intensity),
        }))
    }

    pub(super) fn sample(&self, point: Vec3D, work: &mut Work<'_, '_>) -> Result<f32, ModelError> {
        let mut nearest = self.width;
        self.segments.any(
            &mut nearest,
            work,
            |best, bounds| distance_to_bounds(point, bounds) < *best,
            |best, entry| {
                *best = best.min(entry.geometry.distance(point));
                *best == 0.0
            },
        )?;
        let t = 1.0 - nearest / self.width;
        Ok((self.intensity * t * t * (3.0 - 2.0 * t)) as f32)
    }
}

fn boundary_normal(
    mesh: &PolyMesh,
    edge: &HalfEdge,
    normals: &mut [Option<BoundaryNormals>],
    work: &mut Work<'_, '_>,
) -> Result<Vec3D, ModelError> {
    let cached = &mut normals[edge.face.0 as usize];
    let normals = match cached {
        Some(normals) => normals,
        None => cached.insert(build_boundary_normals(mesh, edge.face, work)?),
    };
    normals.normal_at(mesh.boundary_corner(edge))
}

fn build_boundary_normals(
    mesh: &PolyMesh,
    face: FaceId,
    work: &mut Work<'_, '_>,
) -> Result<BoundaryNormals, ModelError> {
    let Some(triangles) = mesh.tessellated_face_with(face, &mut || work.step(1))? else {
        return mesh
            .face_normal_with(face, &mut || work.step(1))
            .map(BoundaryNormals::Planar);
    };

    // Cache the normal at each logical boundary independently of internal diagonals.
    let corners = &mesh.faces[face.0 as usize].corners;
    let mut normals = work.empty_slots(corners.len())?;
    for triangle in triangles {
        work.step(1)?;
        let indices = triangle.map(|i| i as usize);
        let area = mesh.triangle_area_vector(face, indices.map(|i| corners[i]))?;
        let normal = normalize(area).ok_or_else(|| non_manifold("invalid wear triangle normal"))?;
        for (from, to) in indices.into_iter().zip(indices.into_iter().cycle().skip(1)) {
            if (from + 1) % corners.len() == to && normals[from].replace(normal).is_some() {
                return Err(non_manifold(
                    "tessellation repeats a directed boundary edge",
                ));
            }
        }
    }
    Ok(BoundaryNormals::Tessellated(normals))
}

fn non_manifold(message: &str) -> ModelError {
    ModelError::new(ModelErrorKind::NonManifoldInput, message)
}

struct Segment {
    start: Vec3D,
    end: Vec3D,
    direction: Vec3D,
    length: f64,
}

impl Segment {
    fn new([start, end]: [Vec3D; 2]) -> Result<Self, ModelError> {
        let delta = sub(end, start);
        let length = length(delta);
        if !length.is_finite() || length == 0.0 {
            return Err(non_manifold("wear edge must have finite positive length"));
        }
        Ok(Self {
            start,
            end,
            direction: delta.map(|x| x / length),
            length,
        })
    }

    fn distance(&self, point: Vec3D) -> f64 {
        let delta = sub(point, self.start);
        let along = dot(delta, self.direction);
        if along <= 0.0 {
            length(delta)
        } else if along >= self.length {
            length(sub(point, self.end))
        } else {
            length(cross(delta, self.direction))
        }
    }
}

fn distance_to_bounds(point: Vec3D, bounds: &Aabb64) -> f64 {
    let delta = std::array::from_fn(|i| {
        (bounds.min[i] - point[i])
            .max(point[i] - bounds.max[i])
            .max(0.0)
    });
    length(delta)
}
