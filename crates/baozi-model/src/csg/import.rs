use std::collections::BTreeSet;

use manifold_rust::manifold::Manifold;
use manifold_rust::types::MeshGLP;

use crate::budget::{ModelLedger, product};
use crate::error::{ModelError, ModelErrorKind};
use crate::material::{MaterialSlotId, OriginSet};
use crate::mesh::PolyMesh;

use super::{CsgControl, SourceTriangle, provenance::search_cost};

pub(super) fn validate_protected_geometry(
    mesh: &PolyMesh,
    input: &MeshGLP<f64, u32>,
    sources: &[SourceTriangle],
    manifold: &Manifold,
    material_override: Option<MaterialSlotId>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    ledger.charge_buffer(mesh.faces.len(), size_of::<bool>())?;
    ledger.charge_work(mesh.faces.len())?;
    let mut missing_faces = Vec::with_capacity(mesh.faces.len());
    for face in &mesh.faces {
        control.check()?;
        missing_faces.push(
            material_override.is_some()
                || face.meta.material != MaterialSlotId::default()
                || !face.meta.tags.is_empty()
                || face.meta.origins != OriginSet::Unassigned,
        );
    }

    let mut missing_edges = BTreeSet::new();
    if !(mesh.hard_edges().is_empty()
        && mesh.boolean_seam_edges().is_empty()
        && mesh.construction_edges().is_empty()
        && mesh.triangulation_diagonals().is_empty())
    {
        ledger.charge_work(product(sources.len(), 3)?)?;
        for (i, source) in sources.iter().enumerate() {
            control.check()?;
            let ids = input.get_tri_verts(i);
            for (side, marks) in source.edge_marks.into_iter().enumerate() {
                let (a, b) = (ids[side], ids[(side + 1) % 3]);
                if !marks.is_empty() && a < b {
                    ledger.charge_buffer(1, 64)?;
                    ledger.charge_work(search_cost(missing_edges.len()))?;
                    missing_edges.insert([a, b]);
                }
            }
        }
    }
    ledger.charge_work(missing_faces.len())?;
    if !missing_faces.contains(&true) && missing_edges.is_empty() {
        return Ok(());
    }

    // Inspect the import before placement, where an unchanged source endpoint
    // is still bit-exact. A surviving geometric edge must still have a source
    // incidence carrying its mark, even when other triangles were cleaned up.
    let imported = manifold.as_impl();
    let refs = &imported.mesh_relation.tri_ref;
    ledger.charge_work(refs.len())?;
    for (i, relation) in refs.iter().enumerate() {
        control.check()?;
        let id = relation.face_id as usize;
        let source = sources.get(id).ok_or_else(|| {
            ModelError::new(
                ModelErrorKind::CsgError,
                "invalid source face relation after backend import",
            )
        })?;
        let half = &imported.halfedge[3 * i..3 * i + 3];
        if half[0].start_vert < 0 {
            continue;
        }
        missing_faces[source.face_id.0 as usize] = false;
        if !missing_edges.is_empty() {
            let corners = std::array::from_fn::<_, 3, _>(|j| {
                let p = imported.vert_pos[half[j].start_vert as usize];
                [p.x, p.y, p.z]
            });
            let ids = input.get_tri_verts(id);
            for (side, marks) in source.edge_marks.into_iter().enumerate() {
                let next = (side + 1) % 3;
                if !marks.is_empty()
                    && corners.contains(&source.local_positions[side])
                    && corners.contains(&source.local_positions[next])
                {
                    ledger.charge_work(search_cost(missing_edges.len()))?;
                    missing_edges.remove(&[ids[side].min(ids[next]), ids[side].max(ids[next])]);
                }
            }
        }
    }
    ledger.charge_work(missing_faces.len())?;
    control.check()?;
    let lost = if let Some(face) = missing_faces.iter().position(|&missing| missing) {
        format!("protected face {face}")
    } else if let Some(&[a, b]) = missing_edges.first() {
        format!("protected edge {a}–{b}")
    } else {
        return Ok(());
    };
    Err(ModelError::new(
        ModelErrorKind::CsgError,
        format!("backend import removed {lost}"),
    ))
}
