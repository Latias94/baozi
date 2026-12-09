//! Solid modeling operations on materialized polygon meshes.

pub mod auto_uv;
pub(crate) mod bake_surface;
pub mod bevel_edges;
pub(crate) mod decal;
pub mod deform;
pub mod face_ops;
pub mod lattice;
pub(crate) mod motion_swept;
pub mod shell;
pub mod slice;
pub mod subdivide;
pub(crate) mod surface_atlas;
pub mod transfer_normals;

pub use bevel_edges::make_bevel_edges;
pub use deform::{Axis, DeformKind, deform_sockets, make_deform};
pub use face_ops::{extrude_faces, inset_faces};
pub use lattice::{lattice_deform, lattice_deform_sockets};
pub use shell::{ShellDirection, make_shell};
pub use slice::slice_along_axis;
pub use transfer_normals::NormalTransferMode;

use crate::budget::{overflow, product};
use crate::csg::CsgControl;
use crate::math::{Vec3D, cross, dot, length, normalize, sub};
use crate::mesh::{FaceId, PolyMesh};
use crate::{ModelError, ModelErrorKind, ModelLedger};

fn invalid(message: impl Into<String>) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}

pub(crate) fn planar_face(
    mesh: &PolyMesh,
    id: FaceId,
    control: CsgControl<'_>,
) -> Result<Option<(Vec3D, Vec3D)>, ModelError> {
    let n = mesh.face_normal_with(id, &mut || control.check())?;
    let corners = &mesh.faces[id.0 as usize].corners;
    let origin = mesh.positions[corners[0].vertex.0 as usize];
    for c in corners {
        control.check()?;
        let v = sub(mesh.positions[c.vertex.0 as usize], origin);
        if dot(n, v).abs() > length(v) * 1e-10 {
            return Ok(None);
        }
    }
    Ok(Some((n, origin)))
}

// Chooses a consistently wound diagonal maximizing the minimum triangle angle.
pub(crate) fn quad_triangles(points: [Vec3D; 4], normal: Vec3D) -> Option<[[u32; 3]; 2]> {
    let mut best = None;
    for triangles in [[[0, 1, 2], [0, 2, 3]], [[0, 1, 3], [1, 2, 3]]] {
        let [a, b] =
            triangles.map(|triangle| min_angle(triangle.map(|i| points[i as usize]), normal));
        if let Some((a, b)) = a.zip(b) {
            let score = a.min(b);
            if best.is_none_or(|(current, _)| score > current) {
                best = Some((score, triangles));
            }
        }
    }
    best.map(|(_, triangles)| triangles)
}

fn min_angle(points: [Vec3D; 3], normal: Vec3D) -> Option<f64> {
    let [a, b, c] = points;
    let area = normalize(cross(sub(b, a), sub(c, a)))?;
    if dot(area, normal) <= 0.0 {
        return None;
    }
    let mut min = f64::INFINITY;
    for i in 0..3 {
        let u = normalize(sub(points[(i + 1) % 3], points[i]))?;
        let v = normalize(sub(points[(i + 2) % 3], points[i]))?;
        min = min.min(length(cross(u, v)).atan2(dot(u, v)));
    }
    (min > 0.0).then_some(min)
}

// Includes corner storage, adjacency arenas, sort scratch and construction-edge records.
pub(crate) fn charge_mesh(
    ledger: &mut ModelLedger,
    vertices: usize,
    faces: usize,
    corners: usize,
) -> Result<(), ModelError> {
    charge_mesh_with_prepaid_triangles(ledger, vertices, faces, corners, 0)
}

fn charge_mesh_with_prepaid_triangles(
    ledger: &mut ModelLedger,
    vertices: usize,
    faces: usize,
    corners: usize,
    prepaid_triangles: usize,
) -> Result<(), ModelError> {
    for count in [vertices, faces, corners] {
        u32::try_from(count).map_err(|_| overflow())?;
    }
    let triangles = corners
        .checked_sub(product(2, faces)?)
        .and_then(|count| count.checked_sub(prepaid_triangles))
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

pub(crate) fn charge_tags(
    mesh: &PolyMesh,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    for name in mesh.tags.names().chain(mesh.origins.names()) {
        control.check()?;
        ledger.charge_memory(128)?;
        ledger.charge_buffer(name.len(), 2)?;
    }
    for face in &mesh.faces {
        control.check()?;
        ledger.charge_buffer(face.meta.origins.len(), size_of::<crate::material::TagId>())?;
    }
    Ok(())
}
