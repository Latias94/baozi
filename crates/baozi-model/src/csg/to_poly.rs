use crate::budget::{ModelLedger, overflow, product};
use crate::error::{ModelError, ModelErrorKind};
use crate::material::{FaceMeta, TagId};
use crate::math::Vec3D;
use crate::mesh::{Corner, EdgeId, EdgeMarks, Face, PolyMesh, VertId};

use super::provenance::search_cost;
use super::{CsgControl, surface::RawSurface};

mod attributes;
mod coalesce;
mod patch;
mod sanitize;

type FaceKey = (u32, u32);

pub(super) fn recover(
    raw: RawSurface<'_>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<PolyMesh, ModelError> {
    let mut work = Work { ledger, control };
    let (mut raw, keys) = attributes::triangulated_mesh(raw, &mut work)?;
    // Keep the billed, validated original as the rollback snapshot. The sanitizer
    // builds its own mutable local topology only when there are candidate edges.
    let (_, component_count) = raw.validate_surface_mesh_with_scratch(work.ledger, control, 0)?;
    mark_new_seams(&mut raw, &keys, &mut work)?;
    let cleaned = sanitize::sanitize_micro_edges(&raw, &keys, component_count, &mut work)?;
    let (mesh, keys) = cleaned.unwrap_or((raw, keys));
    coalesce::coplanar_faces(mesh, &keys, component_count, &mut work)
}

fn mark_new_seams(
    mesh: &mut PolyMesh,
    keys: &[FaceKey],
    work: &mut Work<'_, '_>,
) -> Result<(), ModelError> {
    for index in 0..mesh.edges().len() {
        work.step(1)?;
        let [a, b] = mesh.edge_pair(EdgeId(index as u32))?;
        if keys[a.face.0 as usize].0 == keys[b.face.0 as usize].0 {
            continue;
        }
        let normal_a = mesh.face_normal(a.face)?;
        let normal_b = mesh.face_normal(b.face)?;
        let angle = mesh.signed_dihedral_from_normals(a, normal_a, normal_b)?;
        if angle.abs() > 1.0 {
            mesh.mark_edge_categories(
                a.origin,
                a.destination,
                EdgeMarks::BOOLEAN_SEAM | EdgeMarks::HARD,
            );
        }
    }
    Ok(())
}

struct Work<'a, 'c> {
    ledger: &'a mut ModelLedger,
    control: CsgControl<'c>,
}

impl Work<'_, '_> {
    fn step(&mut self, count: usize) -> Result<(), ModelError> {
        self.control.check()?;
        self.ledger.charge_work(count)
    }

    fn vec<T>(&mut self, capacity: usize) -> Result<Vec<T>, ModelError> {
        self.ledger.charge_buffer(capacity, size_of::<T>())?;
        Ok(Vec::with_capacity(capacity))
    }

    fn charge_mesh(
        &mut self,
        vertices: usize,
        faces: usize,
        corners: usize,
    ) -> Result<(), ModelError> {
        // Includes adjacency arenas, corner storage, sort scratch, and retained edge marks.
        self.ledger.charge_buffer(vertices, 64)?;
        self.ledger.charge_buffer(faces, 320)?;
        self.ledger.charge_buffer(corners, 192)?;
        self.step(product(corners, search_cost(corners))?)
    }

    fn clone_meta(&mut self, meta: &FaceMeta) -> Result<FaceMeta, ModelError> {
        let names = meta
            .tags
            .len()
            .checked_add(meta.origins.len())
            .ok_or_else(overflow)?;
        self.ledger.charge_buffer(names, size_of::<TagId>())?;
        self.step(names)?;
        Ok(meta.clone())
    }

    fn validate_rebuild(
        &mut self,
        mesh: &PolyMesh,
        component_count: usize,
    ) -> Result<(), ModelError> {
        let mut triangles = 0usize;
        let mut max_corners = 0;
        for face in &mesh.faces {
            self.step(1)?;
            let count = face.corners.len();
            triangles = triangles.checked_add(count - 2).ok_or_else(overflow)?;
            max_corners = max_corners.max(count);
        }
        let scratch = PolyMesh::prepay_validation_scratch(
            self.ledger,
            mesh.positions.len(),
            triangles,
            max_corners,
            component_count,
        )?;
        mesh.validate_surface_mesh_with_scratch(self.ledger, self.control, scratch)?;
        Ok(())
    }
}

fn triangle_corners(mesh: &PolyMesh, face: usize) -> [Corner; 3] {
    mesh.faces[face]
        .corners
        .as_slice()
        .try_into()
        .expect("triangulated recovery mesh")
}

fn is_feature(marks: EdgeMarks) -> bool {
    marks.contains(EdgeMarks::HARD)
        || marks.contains(EdgeMarks::BOOLEAN_SEAM)
        || marks.contains(EdgeMarks::CONSTRUCTION)
}

fn compact_positions(
    positions: &[Vec3D],
    faces: &mut [Face],
    work: &mut Work<'_, '_>,
) -> Result<(Vec<Vec3D>, Vec<Option<VertId>>), ModelError> {
    let mut remap = work.vec(positions.len())?;
    remap.resize(positions.len(), None);
    let mut used = 0;
    for corner in faces.iter().flat_map(|face| &face.corners) {
        work.step(1)?;
        let entry = &mut remap[corner.vertex.0 as usize];
        if entry.is_none() {
            *entry = Some(VertId(0));
            used += 1;
        }
    }
    let mut compacted = work.vec(used)?;
    for (entry, &point) in remap.iter_mut().zip(positions) {
        work.step(1)?;
        if entry.is_some() {
            *entry = Some(VertId(compacted.len() as u32));
            compacted.push(point);
        }
    }
    for corner in faces.iter_mut().flat_map(|face| &mut face.corners) {
        work.step(1)?;
        corner.vertex = remap[corner.vertex.0 as usize].expect("referenced vertex was remapped");
    }
    Ok((compacted, remap))
}

fn non_manifold(message: &str) -> ModelError {
    ModelError::new(ModelErrorKind::NonManifoldInput, message)
}
