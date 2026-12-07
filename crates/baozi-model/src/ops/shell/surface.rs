use std::f64::consts::FRAC_1_SQRT_2;

use super::opening::Openings;
use crate::budget::product;
use crate::csg::CsgControl;
use crate::math::{Vec3D, dot, normalize};
use crate::mesh::{FaceId, PolyMesh, VertId, canonical_edge};
use crate::{ModelError, ModelLedger};

#[derive(Clone, Copy)]
pub(super) struct Plane {
    pub(super) normal: Vec3D,
    pub(super) fixed: bool,
    pub(super) group: u32,
}

pub(super) struct Triangle {
    pub(super) corners: [u32; 3],
    pub(super) normal: Vec3D,
}

type TriangleEdge = ([VertId; 2], Vec3D);

pub(super) struct Surface {
    pub(super) faces: Vec<Vec<Triangle>>,
    pub(super) planes: Vec<Vec<Plane>>,
    pub(super) sharp: Vec<bool>,
    edges: Vec<TriangleEdge>,
}

impl Surface {
    pub(super) fn new(
        mesh: &PolyMesh,
        opening: &Openings,
        retained_triangles: usize,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        let nf = mesh.faces.len();
        let nv = mesh.positions.len();
        let triangles = mesh.half_edges().len() - 2 * nf;
        let edge_uses = product(3, retained_triangles)?;
        ledger.charge_buffer(nf, size_of::<Vec<Triangle>>())?;
        ledger.charge_buffer(
            nv,
            size_of::<Vec<Plane>>() + size_of::<usize>() + size_of::<bool>(),
        )?;
        ledger.charge_buffer(triangles, size_of::<Triangle>() + 3 * size_of::<Plane>())?;
        ledger.charge_buffer(edge_uses, size_of::<TriangleEdge>())?;
        ledger.charge_work(product(
            edge_uses,
            1 + edge_uses.checked_ilog2().unwrap_or(0) as usize,
        )?)?;
        let max_corners = mesh
            .faces
            .iter()
            .map(|face| face.corners.len())
            .max()
            .unwrap_or(0);
        ledger.charge_buffer(max_corners, 256)?;
        ledger.charge_work(product(6, triangles)?)?;
        let mut faces = Vec::with_capacity(nf);
        let mut counts = vec![0; nv];
        let mut edges = Vec::with_capacity(edge_uses);
        for (i, face) in mesh.faces.iter().enumerate() {
            control.check()?;
            let id = FaceId(i as u32);
            let n = face.corners.len();
            let retained = opening.normal(i).is_none();
            ledger.charge_work(if mesh.has_tessellation(id) {
                n
            } else {
                product(n, n)?
            })?;
            let mut local = Vec::with_capacity(n - 2);
            for triangle in mesh.triangulate_face_with_control(id, control)? {
                control.check()?;
                let corners = triangle.map(|c| face.corners[c]);
                let normal =
                    normalize(mesh.triangle_area_vector(id, corners)?).expect("valid area");
                let vertices = corners.map(|corner| corner.vertex);
                for j in 0..3 {
                    counts[vertices[j].0 as usize] += 1;
                    if retained {
                        let edge = canonical_edge(vertices[j], vertices[(j + 1) % 3]);
                        edges.push((edge, normal));
                    }
                }
                local.push(Triangle {
                    corners: triangle.map(|c| c as u32),
                    normal,
                });
            }
            faces.push(local);
        }
        let mut planes = Vec::with_capacity(nv);
        for count in counts {
            control.check()?;
            planes.push(Vec::with_capacity(count));
        }
        for (i, triangles) in faces.iter().enumerate() {
            let face = &mesh.faces[i];
            let fixed = opening.normal(i);
            for triangle in triangles {
                control.check()?;
                let plane = Plane {
                    normal: fixed.unwrap_or(triangle.normal),
                    fixed: fixed.is_some(),
                    group: face.meta.smoothing_group,
                };
                for c in triangle.corners {
                    planes[face.corners[c as usize].vertex.0 as usize].push(plane);
                }
            }
        }
        // Use delivered sides, including diagonals inside explicitly tessellated faces.
        control.check()?;
        edges.sort_unstable_by_key(|entry| entry.0);
        let mut sharp = vec![false; nv];
        for adjacent in edges.chunk_by(|a, b| a.0 == b.0) {
            control.check()?;
            let (edge, normal) = adjacent[0];
            let sharp_bend = adjacent
                .get(1)
                .is_some_and(|&(_, other)| dot(normal, other) + 8. * f64::EPSILON < FRAC_1_SQRT_2);
            if sharp_bend || mesh.hard_edges().contains(&edge) {
                for v in edge {
                    sharp[v.0 as usize] = true;
                }
            }
        }
        Ok(Self {
            faces,
            planes,
            sharp,
            edges,
        })
    }

    pub(super) fn edges(&self) -> impl Iterator<Item = [VertId; 2]> + '_ {
        self.edges
            .chunk_by(|a, b| a.0 == b.0)
            .map(|group| group[0].0)
    }
}
