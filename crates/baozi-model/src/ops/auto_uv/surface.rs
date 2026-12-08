use crate::budget::{overflow, product};
use crate::math::{Vec3D, normalize};
use crate::mesh::{Corner, FaceId, FaceTriangulationScratch, PolyMesh, VertId, canonical_edge};
use crate::{ModelError, ModelErrorKind};

use super::{UNASSIGNED, Work};

pub(super) struct Surface {
    pub(super) triangles: Vec<Triangle>,
    pub(super) offsets: Vec<usize>,
    pub(super) neighbors: Vec<[Option<Neighbor>; 3]>,
}

pub(super) struct Triangle {
    pub(super) local: [usize; 3],
    pub(super) normal: Vec3D,
    pub(super) vertices: [VertId; 3],
    /// Input polygon that delivered this triangle.
    pub(super) face: FaceId,
}

impl Triangle {
    pub(super) fn corners(&self, mesh: &PolyMesh) -> [Corner; 3] {
        self.local
            .map(|i| mesh.faces[self.face.0 as usize].corners[i])
    }

    pub(super) fn points(&self, mesh: &PolyMesh) -> [Vec3D; 3] {
        self.corners(mesh)
            .map(|corner| mesh.positions[corner.vertex.0 as usize])
    }
}

#[derive(Clone, Copy)]
pub(super) struct Neighbor {
    pub(super) triangle: usize,
    pub(super) uv_seam: bool,
    pub(super) face_local_uvs: bool,
    pub(super) boolean_seam: bool,
    pub(super) material_seam: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct EdgeKey {
    vertices: [VertId; 2],
    // An inherited diagonal belongs to its original face, even if the same
    // vertex pair also occurs as a boundary elsewhere in an open polygon soup.
    interior: Option<FaceId>,
}

#[derive(Clone, Copy)]
struct Incidence {
    key: EdgeKey,
    triangle: usize,
    side: usize,
    forward: bool,
}

impl Surface {
    pub(super) fn read(mesh: &PolyMesh, work: &mut Work<'_>) -> Result<Self, ModelError> {
        mesh.ensure_adjacency_with(&mut || work.step(1))?;
        let count = mesh.half_edges().len() - 2 * mesh.faces.len();
        let mut triangles = work.vec(count)?;
        let mut offsets = work.vec(mesh.faces.len() + 1)?;
        let mut incidences = work.vec(product(count, 3)?)?;
        let mut boundary = Vec::new();
        let mut triangulation = FaceTriangulationScratch::default();
        for (index, face) in mesh.faces.iter().enumerate() {
            let id = FaceId(index as u32);
            let n = face.corners.len();
            offsets.push(triangles.len());
            let mut covered = [false; 3];
            if n == 3 {
                let local =
                    if let Some(&[local]) = mesh.tessellated_face_with(id, &mut || work.step(1))? {
                        local.map(|i| i as usize)
                    } else {
                        [0, 1, 2]
                    };
                work.step(1)?;
                push_triangle(
                    mesh,
                    id,
                    local,
                    &mut covered,
                    &mut triangles,
                    &mut incidences,
                )?;
                if covered.contains(&false) {
                    return Err(coverage_error(id));
                }
                continue;
            }

            boundary.clear();
            if boundary.capacity() < n {
                work.ledger
                    .charge_buffer(n - boundary.capacity(), size_of::<bool>())?;
                boundary.try_reserve_exact(n).map_err(|_| overflow())?;
            }
            reset_boundary(&mut boundary, n, work)?;
            if let Some(tris) = mesh.tessellated_face_with(id, &mut || work.step(1))? {
                for local in tris {
                    work.step(1)?;
                    push_triangle(
                        mesh,
                        id,
                        local.map(|i| i as usize),
                        &mut boundary,
                        &mut triangles,
                        &mut incidences,
                    )?;
                }
            } else {
                work.step(product(n, n)?)?;
                let local = mesh.triangulate_planar_face_with_scratch(
                    id,
                    &mut triangulation,
                    work.ledger,
                    work.control,
                )?;
                if local.len() != n - 2 {
                    return Err(coverage_error(id));
                }
                for &local in local {
                    work.step(1)?;
                    push_triangle(
                        mesh,
                        id,
                        local,
                        &mut boundary,
                        &mut triangles,
                        &mut incidences,
                    )?;
                }
            }
            for chunk in boundary.chunks(256) {
                work.step(chunk.len())?;
                if chunk.contains(&false) {
                    return Err(coverage_error(id));
                }
            }
        }
        offsets.push(triangles.len());
        let neighbors = neighbors(mesh, &triangles, incidences, work)?;
        Ok(Self {
            triangles,
            offsets,
            neighbors,
        })
    }

    pub(super) fn uv_islands(
        &self,
        require_material_seams: bool,
        work: &mut Work<'_>,
    ) -> Result<Option<Vec<usize>>, ModelError> {
        let mut islands = work.filled(self.triangles.len(), UNASSIGNED)?;
        let mut queue = work.vec(islands.len())?;
        let mut id = 0;
        for first in 0..islands.len() {
            work.step(1)?;
            if islands[first] != UNASSIGNED {
                continue;
            }
            islands[first] = id;
            queue.push(first);
            while let Some(i) = queue.pop() {
                work.step(1)?;
                for edge in self.neighbors[i].iter().flatten() {
                    if edge.uv_seam {
                        continue;
                    }
                    if require_material_seams && edge.material_seam {
                        return Ok(None);
                    }
                    if islands[edge.triangle] == UNASSIGNED {
                        islands[edge.triangle] = id;
                        queue.push(edge.triangle);
                    }
                }
            }
            id += 1;
        }
        Ok(Some(islands))
    }
}

fn reset_boundary(
    boundary: &mut Vec<bool>,
    count: usize,
    work: &mut Work<'_>,
) -> Result<(), ModelError> {
    while boundary.len() < count {
        let batch = (count - boundary.len()).min(256);
        work.step(batch)?;
        boundary.resize(boundary.len() + batch, false);
    }
    Ok(())
}

fn push_triangle(
    mesh: &PolyMesh,
    face: FaceId,
    local: [usize; 3],
    boundary: &mut [bool],
    triangles: &mut Vec<Triangle>,
    incidences: &mut Vec<Incidence>,
) -> Result<(), ModelError> {
    let corners = local.map(|i| mesh.faces[face.0 as usize].corners[i]);
    let normal =
        normalize(mesh.triangle_area_vector(face, corners)?).ok_or_else(|| coverage_error(face))?;
    let vertices = corners.map(|corner| corner.vertex);
    let n = boundary.len();
    for side in 0..3 {
        let next = (side + 1) % 3;
        let [a, b] = [local[side], local[next]];
        let interior = if (a + 1) % n == b {
            if std::mem::replace(&mut boundary[a], true) {
                return Err(coverage_error(face));
            }
            None
        } else if (b + 1) % n == a {
            return Err(coverage_error(face));
        } else {
            Some(face)
        };
        let [a, b] = [vertices[side], vertices[next]];
        incidences.push(Incidence {
            key: EdgeKey {
                vertices: canonical_edge(a, b),
                interior,
            },
            triangle: triangles.len(),
            side,
            forward: a < b,
        });
    }
    triangles.push(Triangle {
        local,
        normal,
        face,
        vertices,
    });
    Ok(())
}

fn neighbors(
    mesh: &PolyMesh,
    triangles: &[Triangle],
    mut incidences: Vec<Incidence>,
    work: &mut Work<'_>,
) -> Result<Vec<[Option<Neighbor>; 3]>, ModelError> {
    let mut neighbors = work.filled(triangles.len(), [None; 3])?;
    work.sort(&mut incidences, &mut Vec::new(), |a, b| a.key.cmp(&b.key))?;
    let seam_search = 1 + mesh.boolean_seam_edges().len().checked_ilog2().unwrap_or(0) as usize;
    let mut start = 0;
    while start < incidences.len() {
        work.step(1)?;
        let mut end = start + 1;
        while end < incidences.len() && incidences[start].key == incidences[end].key {
            work.step(1)?;
            end += 1;
        }
        let group = &incidences[start..end];
        start = end;
        let [a, b] = group else {
            if let Some(face) = group[0].key.interior {
                return Err(coverage_error(face));
            }
            continue;
        };
        if a.forward == b.forward {
            if let Some(face) = a.key.interior {
                return Err(coverage_error(face));
            }
            continue;
        }
        let [ac, bc] = [a, b].map(|e| triangles[e.triangle].corners(mesh));
        let uv_seam = ac[a.side].uv0 != bc[(b.side + 1) % 3].uv0
            || ac[(a.side + 1) % 3].uv0 != bc[b.side].uv0;
        work.step(seam_search)?;
        let boolean_seam = mesh.boolean_seam_edges().contains(&a.key.vertices);
        let [meta_a, meta_b] =
            [a, b].map(|edge| &mesh.faces[triangles[edge.triangle].face.0 as usize].meta);
        let material_seam = meta_a.material != meta_b.material;
        // Each generated planar face can start its own coordinate frame. Its
        // discontinuity is irrelevant when rebuilding UVs from geometry.
        let face_local_uvs = meta_a.uv_basis.is_some() && meta_b.uv_basis.is_some();
        for (from, to) in [(a, b), (b, a)] {
            neighbors[from.triangle][from.side] = Some(Neighbor {
                triangle: to.triangle,
                uv_seam,
                face_local_uvs,
                boolean_seam,
                material_seam,
            });
        }
    }
    Ok(neighbors)
}

fn coverage_error(face: FaceId) -> ModelError {
    ModelError::new(
        ModelErrorKind::NonManifoldInput,
        format!("face {} has invalid delivered triangle coverage", face.0),
    )
}
