use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::material::{FaceMeta, TagId, UvScaleMode};

use super::{
    Adjacency, Corner, CornerNormalEdits, Face, FaceId, FaceSurface, PolyMesh, canonical_edge,
};

type DeliveredUv = ([usize; 3], [[f32; 2]; 3]);

impl PolyMesh {
    /// Installs UVs indexed by the original delivered triangles. If two UVs
    /// need the same face-local corner, expose that face's delivered diagonals
    /// while keeping the triangle order, vertex IDs and logical face grouping.
    pub(crate) fn install_uv_atlas(
        &mut self,
        offsets: &[usize],
        delivered: impl Fn(usize) -> DeliveredUv,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<(), ModelError> {
        control.check()?;
        let mut first_face = reserved(self.faces.len() + 1, ledger)?;
        let mut corner_uvs = reserved(self.half_edges().len(), ledger)?;
        let mut assigned = Vec::new();
        let mut output_faces = 0usize;
        let mut output_corners = 0usize;
        for (i, face) in self.faces.iter().enumerate() {
            control.check()?;
            first_face.push(output_faces);
            let n = face.corners.len();
            let start = corner_uvs.len();
            assigned.clear();
            if assigned.capacity() < n {
                ledger.charge_buffer(n - assigned.capacity(), size_of::<bool>())?;
                assigned.try_reserve_exact(n).map_err(|_| overflow())?;
            }
            for corners in face.corners.chunks(256) {
                control.check()?;
                corner_uvs.resize(corner_uvs.len() + corners.len(), [0.0; 2]);
                assigned.resize(assigned.len() + corners.len(), false);
            }
            let uvs = &mut corner_uvs[start..];
            let triangles = offsets[i]..offsets[i + 1];
            ledger.charge_work(n + triangles.len())?;
            let mut split = false;
            for t in triangles.clone() {
                control.check()?;
                let (local, uv) = delivered(t);
                for (corner, uv) in local.into_iter().zip(uv) {
                    if std::mem::replace(&mut assigned[corner], true) && uvs[corner] != uv {
                        split = true;
                    }
                    uvs[corner] = uv;
                }
            }
            let (faces, corners) = if split {
                (triangles.len(), product(triangles.len(), 3)?)
            } else {
                (1, n)
            };
            output_faces = output_faces.checked_add(faces).ok_or_else(overflow)?;
            output_corners = output_corners.checked_add(corners).ok_or_else(overflow)?;
        }
        first_face.push(output_faces);
        u32::try_from(output_faces).map_err(|_| overflow())?;
        u32::try_from(output_corners).map_err(|_| overflow())?;
        ledger.charge_work(output_corners)?;
        let mut faces = reserved(output_faces, ledger)?;
        let mut diagonals = reserved(output_faces - self.faces.len(), ledger)?;
        let rebuild = output_faces != self.faces.len();
        let mut corner_normals = CornerNormalEdits::default();
        let mut flat = corner_uvs.as_slice();
        for (i, face) in self.faces.iter().enumerate() {
            control.check()?;
            let old_id = FaceId(i as u32);
            let n = face.corners.len();
            let triangles = offsets[i]..offsets[i + 1];
            let split = first_face[i + 1] - first_face[i] > 1;
            let (uvs, remaining) = flat.split_at(n);
            flat = remaining;
            if split {
                for t in triangles {
                    control.check()?;
                    let (local, uvs) = delivered(t);
                    let mut corners = reserved(3, ledger)?;
                    let id = FaceId(faces.len() as u32);
                    for (out_corner, (corner, uv0)) in local.into_iter().zip(uvs).enumerate() {
                        corner_normals.push(
                            id,
                            out_corner,
                            self.corner_normal(old_id, corner),
                            ledger,
                        )?;
                        corners.push(Corner {
                            vertex: face.corners[corner].vertex,
                            uv0,
                        });
                    }
                    for j in 0..3 {
                        let [a, b] = [local[j], local[(j + 1) % 3]];
                        // Each inherited interior edge has one incidence with a < b.
                        if a < b && a + 1 != b {
                            diagonals.push(canonical_edge(
                                face.corners[a].vertex,
                                face.corners[b].vertex,
                            ));
                        }
                    }
                    faces.push(Face {
                        corners,
                        meta: copied_meta(&face.meta, ledger)?,
                    });
                }
            } else {
                if rebuild {
                    let id = FaceId(faces.len() as u32);
                    for (corner, normal) in self.face_corner_normals(old_id) {
                        control.check()?;
                        corner_normals.push(id, corner, Some(normal), ledger)?;
                    }
                }
                let mut corners = reserved(n, ledger)?;
                for (old, staged) in face.corners.chunks(256).zip(uvs.chunks(256)) {
                    control.check()?;
                    corners.extend(
                        old.iter()
                            .zip(staged)
                            .map(|(corner, &uv0)| Corner { uv0, ..*corner }),
                    );
                }
                faces.push(Face {
                    corners,
                    meta: copied_meta(&face.meta, ledger)?,
                });
            }
        }
        if !rebuild {
            control.check()?;
            self.faces = faces;
            return Ok(());
        }

        // The positions and delivered triangle count are already in the mesh.
        // Prepay the new boundary adjacency, including its sorting scratch.
        ledger.charge_buffer(self.positions.len(), 8)?;
        ledger.charge_buffer(output_corners, 192)?;
        ledger.charge_work(self.positions.len())?;
        ledger.charge_work(product(
            output_corners,
            5 + output_corners.ilog2() as usize,
        )?)?;
        ledger.charge_buffer(diagonals.len(), 64)?;
        ledger.charge_work(product(
            diagonals.len(),
            1 + (self.triangulation_diagonals.len() + diagonals.len())
                .checked_ilog2()
                .unwrap_or(0) as usize,
        )?)?;
        let adjacency = Adjacency::build_with_control(self.positions.len(), &faces, control)?;
        let mut logical_ids = reserved(output_faces, ledger)?;
        for (i, pair) in first_face.windows(2).enumerate() {
            let old_id = self
                .logical_face_groups
                .get(i)
                .map_or(i, |id| id.0 as usize);
            let logical_id = FaceId(first_face[old_id] as u32);
            for _ in pair[0]..pair[1] {
                control.check()?;
                logical_ids.push(logical_id);
            }
        }
        let mut surfaces = reserved(output_faces, ledger)?;
        let normals = corner_normals.build(&faces, ledger, control)?;
        control.check()?;
        // Commit only after the rebuild succeeds. Move surviving tessellations
        // with their faces so their original local triangle indices stay exact.
        let old_surfaces = std::mem::take(&mut self.face_surfaces);
        for (pair, surface) in first_face.windows(2).zip(old_surfaces) {
            let count = pair[1] - pair[0];
            if count == 1 {
                surfaces.push(surface);
            } else {
                surfaces.resize(surfaces.len() + count, FaceSurface::Planar);
            }
        }
        self.faces = faces;
        self.face_surfaces = surfaces;
        self.corner_normals = normals;
        self.adjacency = adjacency;
        self.logical_face_groups = logical_ids;
        self.triangulation_diagonals.extend(diagonals);
        Ok(())
    }
}

fn attach_uvs(meta: &mut FaceMeta) {
    meta.uv_scale_mode = UvScaleMode::AttachedToLocal;
    meta.uv_basis = None;
    meta.uv_metric_tangents = None;
}

fn copied_meta(meta: &FaceMeta, ledger: &mut ModelLedger) -> Result<FaceMeta, ModelError> {
    let count = meta.tags.len() + meta.origins.len();
    ledger.charge_buffer(count, size_of::<TagId>())?;
    ledger.charge_work(count)?;
    let mut result = meta.clone();
    attach_uvs(&mut result);
    Ok(result)
}

fn reserved<T>(len: usize, ledger: &mut ModelLedger) -> Result<Vec<T>, ModelError> {
    ledger.charge_buffer(len, size_of::<T>())?;
    let mut result = Vec::new();
    result.try_reserve_exact(len).map_err(|_| overflow())?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use baozi_core::CancellationToken;

    use super::*;
    use crate::{ModelErrorKind, primitives::make_box};

    #[test]
    fn cancellation_during_atlas_staging_keeps_mesh_unchanged() {
        for split in [false, true] {
            let mut mesh = make_box([1.; 3]).unwrap();
            mesh.set_corner_normal(FaceId(0), 0, [-1.0, 0.2, 0.4])
                .unwrap();
            let before = mesh.clone();
            let cancel = CancellationToken::new();
            let control = CsgControl {
                cancel: Some(&cancel),
                deadline: None,
            };
            let callbacks = Cell::new(0);
            // The split case interrupts while constructing replacement faces.
            let stop = if split { 13 } else { 12 };
            let result = mesh.install_uv_atlas(
                &[0, 2, 4, 6, 8, 10, 12],
                |triangle| {
                    callbacks.set(callbacks.get() + 1);
                    if callbacks.get() == stop {
                        cancel.cancel();
                    }
                    let local = if triangle % 2 == 0 {
                        [0, 1, 2]
                    } else {
                        [0, 2, 3]
                    };
                    let value = if split && triangle == 0 { 0.25 } else { 0.5 };
                    (local, [[value; 2]; 3])
                },
                &mut ModelLedger::new(&Default::default()),
                control,
            );
            assert_eq!(callbacks.get(), stop);
            assert_eq!(result.unwrap_err().kind, ModelErrorKind::Cancelled);
            assert_eq!(mesh, before);
        }
    }
}
