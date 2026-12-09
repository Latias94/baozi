use crate::budget::{ModelLedger, product};
use crate::csg::CsgControl;
use crate::mesh::{FaceId, PolyMesh};
use crate::{ModelError, NormalWeighting};

use super::smooth_corner_normals_weighted;

pub(crate) struct ShadingTriangle {
    pub(crate) face: FaceId,
    pub(crate) local: [usize; 3],
    pub(crate) vertices: [u32; 3],
    pub(crate) normals: [[f32; 3]; 3],
}

pub(crate) fn polygon_shading(
    mesh: &PolyMesh,
    (angle, weighting): (f64, NormalWeighting),
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec<ShadingTriangle>, ModelError> {
    mesh.ensure_adjacency_with(&mut || control.check())?;
    let count = mesh.half_edges().len() - 2 * mesh.faces.len();
    ledger.charge_buffer(count, size_of::<ShadingTriangle>() + 256)?;
    ledger.charge_work(product(
        count,
        8 + count.checked_ilog2().unwrap_or(0) as usize,
    )?)?;
    let mut triangles = Vec::with_capacity(count);
    let mut indices = Vec::with_capacity(count);
    let mut groups = Vec::with_capacity(count);
    let mut keys = Vec::new();
    let logical_ids = if weighting == NormalWeighting::FaceWeighted {
        keys.reserve_exact(count);
        Some(mesh.logical_face_ids(ledger, control)?)
    } else {
        None
    };
    let mut scratch = 0;
    for (index, face) in mesh.faces.iter().enumerate() {
        control.check()?;
        let id = FaceId(index as u32);
        let n = face.corners.len();
        if n > scratch {
            ledger.charge_buffer(n - scratch, 512)?;
            scratch = n;
        }
        ledger.charge_work(if mesh.has_tessellation(id) {
            n
        } else {
            product(n, n)?
        })?;
        for local in mesh.triangulate_face_with_control(id, control)? {
            control.check()?;
            let vertices = local.map(|i| face.corners[i].vertex.0);
            triangles.push(ShadingTriangle {
                face: id,
                local,
                vertices,
                normals: [[0.0; 3]; 3],
            });
            indices.push(vertices);
            groups.push((0, face.meta.smoothing_group));
            if let Some(ids) = &logical_ids {
                keys.push((0, ids[index].0));
            }
        }
    }
    let normals = smooth_corner_normals_weighted(
        &mesh.positions,
        &indices,
        &groups,
        angle,
        mesh.hard_edges(),
        &keys,
        weighting,
        ledger,
        control,
    )?;
    for (triangle, normals) in triangles.iter_mut().zip(normals) {
        control.check()?;
        triangle.normals = std::array::from_fn(|i| {
            mesh.corner_normal(triangle.face, triangle.local[i])
                .unwrap_or(normals[i])
        });
    }
    Ok(triangles)
}

// A warped face can deliver different geometric normals at the same logical
// corner. For face-varying edits use the first delivered incidence consistently.
pub(crate) fn corner_shading(
    mesh: &PolyMesh,
    shading: (f64, NormalWeighting),
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec<Vec<[f32; 3]>>, ModelError> {
    let triangles = polygon_shading(mesh, shading, ledger, control)?;
    ledger.charge_buffer(mesh.faces.len(), size_of::<Vec<[f32; 3]>>())?;
    ledger.charge_buffer(mesh.half_edges().len(), size_of::<[f32; 3]>())?;
    let mut rows = Vec::with_capacity(mesh.faces.len());
    for face in &mesh.faces {
        control.check()?;
        rows.push(vec![[0.0; 3]; face.corners.len()]);
    }
    for triangle in triangles {
        control.check()?;
        for (corner, normal) in triangle.local.into_iter().zip(triangle.normals) {
            let row = &mut rows[triangle.face.0 as usize][corner];
            if *row == [0.0; 3] {
                *row = normal;
            }
        }
    }
    Ok(rows)
}
