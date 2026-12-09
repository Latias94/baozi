//! Common welded-ring topology for sweep and loft.

use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::material::{MaterialSlotId, PlanarUvBasis};
use crate::math::{Vec3D, cross, dot, normalize, sub};
use crate::mesh::{EdgeId, FaceId, PolyMesh};
use crate::{ModelError, ModelErrorKind};

use super::{MeshBuilder, corner, invalid_primitive};

pub(super) struct SectionMesh {
    mesh: MeshBuilder,
    material: MaterialSlotId,
}

impl SectionMesh {
    pub fn new(
        m: usize,
        holes: usize,
        rings: usize,
        closed: bool,
        material: MaterialSlotId,
        ledger: &mut ModelLedger,
    ) -> Result<Self, ModelError> {
        if m < 3 || rings < 2 + usize::from(closed) {
            return Err(invalid_primitive("insufficient profile points or sections"));
        }
        if m > ledger.budget().max_profile_points {
            return Err(ModelError::new(
                ModelErrorKind::BudgetExceeded,
                "section exceeds profile point limit",
            ));
        }
        let segments = rings - usize::from(!closed);
        ledger.check_segments(u32::try_from(segments).map_err(|_| overflow())?)?;
        let vertices = product(m, rings)?;
        let quads = product(m, segments)?;
        let caps = if closed {
            0
        } else {
            product(
                2,
                (m - 2)
                    .checked_add(product(2, holes)?)
                    .ok_or_else(overflow)?,
            )?
        };
        let triangles = product(2, quads)?.checked_add(caps).ok_or_else(overflow)?;
        let corners = product(4, quads)?
            .checked_add(product(3, caps)?)
            .ok_or_else(overflow)?;
        u32::try_from(corners).map_err(|_| overflow())?;
        ledger.charge_geometry(vertices, triangles)?;
        ledger.charge_work(product(corners, corners.ilog2() as usize + 1)?)?;
        // Ring coordinates, frame and correspondence scratch, including triangulation maps.
        ledger.charge_buffer(vertices, 256)?;
        ledger.charge_buffer(m, 512)?;
        // Face records and allocations, half-edges, sorted incidences and adjacency arenas.
        ledger.charge_buffer(corners, 160)?;
        Ok(Self {
            mesh: MeshBuilder::new(vertices, quads + caps),
            material,
        })
    }

    pub fn push(&mut self, point: Vec3D) {
        self.mesh.positions.push(point);
    }

    pub fn point(&self, i: usize) -> Vec3D {
        self.mesh.positions[i]
    }

    pub fn quad(
        &mut self,
        ids: [usize; 4],
        uvs: [[f64; 2]; 4],
        tag: &'static str,
        hole: bool,
    ) -> Result<(), ModelError> {
        let points = ids.map(|i| self.point(i));
        // Prefer the diagonal with the smaller fold angle. An antiparallel pair folds back
        // onto itself. Orthogonal normals are valid on a quarter-turn loft.
        let score = |i: usize| {
            let [a, b, c, d] = std::array::from_fn(|j| points[(i + j) % 4]);
            let n = normalize(cross(sub(b, a), sub(c, a)))?;
            let m = normalize(cross(sub(c, a), sub(d, a)))?;
            Some(dot(n, m))
        };
        let [first, second] = [0, 1].map(|i| score(i).unwrap_or(-1.0));
        if first.max(second) <= -1.0 + 32.0 * f64::EPSILON {
            return Err(invalid_primitive("folded or degenerate section quad"));
        }
        let mut corners = ids
            .into_iter()
            .zip(uvs)
            .map(|(id, uv)| corner(id, uv.map(|x| x as f32)))
            .collect::<Result<Vec<_>, _>>()?;
        if second > first {
            corners.rotate_left(1);
        }
        self.mesh.face(corners, tag, if hole { 2 } else { 1 }, None);
        if hole {
            let hole_tag = self.mesh.tags.intern("sweep_hole");
            self.mesh.faces.last_mut().unwrap().meta.tags.push(hole_tag);
        }
        Ok(())
    }

    pub fn cap(
        &mut self,
        offset: usize,
        triangles: &[[usize; 3]],
        basis: PlanarUvBasis,
        start: bool,
        tag: &'static str,
        control: CsgControl<'_>,
    ) -> Result<(), ModelError> {
        for &triangle in triangles {
            control.check()?;
            let [a, b, c] = triangle.map(|i| offset + i);
            self.mesh
                .projected(if start { [a, c, b] } else { [a, b, c] }, basis, tag)?;
        }
        Ok(())
    }

    pub fn finish(
        self,
        orient_by_volume: bool,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<PolyMesh, ModelError> {
        let MeshBuilder {
            positions,
            mut faces,
            tags,
        } = self.mesh;
        // A loft may progress in either direction relative to its XZ sketches.
        // Use the very same diagonal as the stored tessellation for its volume.
        let origin = positions[0];
        let mut volume = 0.0;
        let mut correction = 0.0;
        for face in &mut faces {
            control.check()?;
            face.meta.material = self.material;
            if orient_by_volume {
                let local = |i: usize| sub(positions[face.corners[i].vertex.0 as usize], origin);
                for i in 1..face.corners.len() - 1 {
                    let term = dot(local(0), cross(local(i), local(i + 1))) - correction;
                    let sum = volume + term;
                    correction = (sum - volume) - term;
                    volume = sum;
                }
            }
        }
        if volume < 0.0 {
            for face in &mut faces {
                control.check()?;
                face.corners[1..].reverse();
            }
        }
        let mut mesh = PolyMesh::new(positions, faces, tags)?;
        for i in 0..mesh.faces.len() {
            control.check()?;
            if mesh.faces[i].corners.len() == 4 {
                mesh.set_render_tessellation(FaceId(i as u32), vec![[0, 1, 2], [0, 2, 3]])?;
            }
        }
        for i in 0..mesh.edges().len() {
            control.check()?;
            if let Some(&[a, b]) = mesh.edge_half_edges(EdgeId(i as u32))
                && [a, b].iter().all(|e| {
                    mesh.faces[mesh.half_edges()[e.0 as usize].face.0 as usize]
                        .corners
                        .len()
                        == 3
                })
            {
                let [a, b] = mesh.edges()[i].vertices;
                mesh.mark_construction_edge(a, b);
            }
        }
        mesh.validate_surface_mesh_with_control(ledger, control)?;
        Ok(mesh)
    }
}
