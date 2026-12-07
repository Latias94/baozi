use crate::budget::product;
use crate::math::{Vec3D, normalize};
use crate::mesh::{Corner, FaceId, PolyMesh, VertId, canonical_edge};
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
    face: FaceId,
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
    pub(super) boolean_seam: bool,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct EdgeKey {
    vertices: [VertId; 2],
    // An inherited diagonal belongs to its original face, even if the same
    // vertex pair also occurs as a boundary elsewhere in an open polygon soup.
    interior: Option<FaceId>,
}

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
        let max_corners = mesh
            .faces
            .iter()
            .map(|face| face.corners.len())
            .max()
            .unwrap_or(0);
        // The shared triangulator uses Earcut and directed-edge scratch for one face at a time.
        work.ledger.charge_buffer(max_corners, 512)?;
        let mut boundary = work.filled(max_corners, false)?;
        for (index, face) in mesh.faces.iter().enumerate() {
            let id = FaceId(index as u32);
            let n = face.corners.len();
            work.step(if mesh.has_tessellation(id) {
                n
            } else {
                product(n, n)?
            })?;
            offsets.push(triangles.len());
            let local = mesh.triangulate_face_with_control(id, work.control)?;
            if local.len() != n - 2 {
                return Err(coverage_error(id));
            }
            boundary[..n].fill(false);
            for local in local {
                work.step(1)?;
                let corners = local.map(|i| face.corners[i]);
                let normal = normalize(mesh.triangle_area_vector(id, corners)?)
                    .ok_or_else(|| coverage_error(id))?;
                let triangle = triangles.len();
                for side in 0..3 {
                    let next = (side + 1) % 3;
                    let [a, b] = [local[side], local[next]];
                    let interior = if (a + 1) % n == b {
                        if std::mem::replace(&mut boundary[a], true) {
                            return Err(coverage_error(id));
                        }
                        None
                    } else if (b + 1) % n == a {
                        return Err(coverage_error(id));
                    } else {
                        Some(id)
                    };
                    let [a, b] = [corners[side].vertex, corners[next].vertex];
                    incidences.push(Incidence {
                        key: EdgeKey {
                            vertices: canonical_edge(a, b),
                            interior,
                        },
                        triangle,
                        side,
                        forward: a < b,
                    });
                }
                triangles.push(Triangle {
                    local,
                    normal,
                    face: id,
                });
            }
            if boundary[..n].contains(&false) {
                return Err(coverage_error(id));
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

    pub(super) fn uv_islands(&self, work: &mut Work<'_>) -> Result<Vec<usize>, ModelError> {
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
                    if !edge.uv_seam && islands[edge.triangle] == UNASSIGNED {
                        islands[edge.triangle] = id;
                        queue.push(edge.triangle);
                    }
                }
            }
            id += 1;
        }
        Ok(islands)
    }
}

fn neighbors(
    mesh: &PolyMesh,
    triangles: &[Triangle],
    mut incidences: Vec<Incidence>,
    work: &mut Work<'_>,
) -> Result<Vec<[Option<Neighbor>; 3]>, ModelError> {
    let mut neighbors = work.filled(triangles.len(), [None; 3])?;
    work.sort(incidences.len())?;
    incidences.sort_unstable_by(|a, b| a.key.cmp(&b.key));
    work.control.check()?;
    let seam_search = 1 + mesh.boolean_seam_edges().len().checked_ilog2().unwrap_or(0) as usize;
    for group in incidences.chunk_by(|a, b| a.key == b.key) {
        work.step(group.len())?;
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
        for (from, to) in [(a, b), (b, a)] {
            neighbors[from.triangle][from.side] = Some(Neighbor {
                triangle: to.triangle,
                uv_seam,
                boolean_seam,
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
