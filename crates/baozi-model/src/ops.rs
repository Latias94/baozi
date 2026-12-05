//! Solid modeling operations on materialized polygon meshes.

pub mod bevel_edges;
pub mod deform;
pub mod shell;
pub mod slice;

pub use bevel_edges::make_bevel_edges;
pub use deform::{Axis, DeformKind, deform_sockets, make_deform};
pub use shell::{ShellDirection, make_shell};
pub use slice::slice_along_axis;

use crate::budget::{overflow, product};
use crate::csg::CsgControl;
use crate::math::{Vec3D, dot, length, sub};
use crate::mesh::{FaceId, PolyMesh};
use crate::{ModelError, ModelErrorKind, ModelLedger};
use baozi_core::CancellationToken;

fn invalid(message: impl Into<String>) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}

fn poll(cancel: Option<&CancellationToken>) -> Result<(), ModelError> {
    CsgControl {
        cancel,
        deadline: None,
    }
    .check()
}

fn plane(
    mesh: &PolyMesh,
    id: FaceId,
    cancel: Option<&CancellationToken>,
) -> Result<(Vec3D, Vec3D), ModelError> {
    let n = mesh.face_normal(id)?;
    let corners = &mesh.faces[id.0 as usize].corners;
    let origin = mesh.positions[corners[0].vertex.0 as usize];
    for c in corners {
        poll(cancel)?;
        let v = sub(mesh.positions[c.vertex.0 as usize], origin);
        if dot(n, v).abs() > length(v) * 1e-10 {
            return Err(invalid(format!("face {} must be planar", id.0)));
        }
    }
    Ok((n, origin))
}

// Includes corner storage, adjacency arenas, sort scratch and construction-edge records.
fn charge_mesh(
    ledger: &mut ModelLedger,
    vertices: usize,
    faces: usize,
    corners: usize,
) -> Result<(), ModelError> {
    for count in [vertices, faces, corners] {
        u32::try_from(count).map_err(|_| overflow())?;
    }
    let triangles = corners
        .checked_sub(product(2, faces)?)
        .ok_or_else(overflow)?;
    ledger.charge_geometry(vertices, triangles)?;
    ledger.charge_buffer(vertices, 64)?;
    ledger.charge_buffer(faces, 320)?;
    ledger.charge_buffer(corners, 192)?;
    ledger.charge_work(product(
        corners,
        1 + corners.checked_ilog2().unwrap_or(0) as usize,
    )?)
}

fn charge_tags(mesh: &PolyMesh, ledger: &mut ModelLedger) -> Result<(), ModelError> {
    for name in mesh.tags.names() {
        ledger.charge_memory(128)?;
        ledger.charge_buffer(name.len(), 2)?;
    }
    Ok(())
}
