use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use manifold_rust::types::MeshGLP;

use crate::budget::product;
use crate::error::{ModelError, ModelErrorKind};
use crate::lower::smooth_corner_normals;
use crate::material::UvScaleMode;
use crate::math::{
    IDENTITY, Mat4D, Vec3D, canonical_float, cross, dot, invert_affine, length, normalize, sub,
    transform_point,
};
use crate::mesh::{VertId, canonical_edge};

use super::{
    CsgControl, InstanceRunRecord, ProvenanceTable, SourceTriangle, Surface, SurfaceTriangle,
};

pub(super) fn reconstruct(
    mesh: MeshGLP<f64, u32>,
    provenance: &ProvenanceTable,
    smooth_angle_deg: f64,
    control: CsgControl<'_>,
) -> Result<Surface, ModelError> {
    control.check()?;
    validate_export(&mesh)?;
    let positions: Vec<Vec3D> = mesh
        .vert_properties
        .as_chunks::<3>()
        .0
        .iter()
        .map(|point| point.map(canonical_float))
        .collect();
    let mut triangles = Vec::with_capacity(mesh.face_id.len());
    let mut indices = Vec::with_capacity(mesh.face_id.len());
    let mut groups = Vec::with_capacity(mesh.face_id.len());
    let mut hard_edges = BTreeSet::new();
    for (run, span) in mesh.run_index.windows(2).enumerate() {
        let start = span[0] as usize / 3;
        let end = span[1] as usize / 3;
        if start == end {
            continue;
        }
        let original_id = mesh.run_original_id[run];
        let record = provenance
            .runs
            .get(&original_id)
            .ok_or_else(|| missing(format!("unregistered original run {original_id}")))?;
        let (local_to_world, world_to_local) = run_matrices(&mesh, run, record)?;
        for triangle in start..end {
            if triangle.is_multiple_of(256) {
                control.check()?;
            }
            let source_id = mesh.face_id[triangle];
            let source = record
                .leaf
                .triangles
                .get(source_id as usize)
                .ok_or_else(|| {
                    missing(format!(
                        "unregistered source triangle {source_id} in original run {original_id}"
                    ))
                })?;
            let vertices = mesh.get_tri_verts(triangle);
            let points = vertices.map(|index| positions[index as usize]);
            let local = points.map(|point| transform_point(&world_to_local, point));
            let uv0 = local.map(|point| project_uv(source, point, &local_to_world));
            if !uv0.into_iter().flatten().all(f32::is_finite) {
                return Err(ModelError::new(
                    ModelErrorKind::CsgError,
                    format!(
                        "UV reconstruction is not finite for run {original_id}, source triangle {source_id}"
                    ),
                ));
            }
            triangles.push(SurfaceTriangle {
                vertices,
                normals: [[0.0; 3]; 3],
                uv0,
                material: record.material_override.unwrap_or(source.meta.material),
                run_original_id: original_id,
                face_id: source.face_id,
            });
            indices.push(vertices);
            groups.push((original_id, source.meta.smoothing_group));
            restore_hard_edges(&mut hard_edges, source, vertices, points, &local_to_world);
        }
    }
    let boolean_seam_edge_count = count_seams(&triangles)?;
    let normals = smooth_corner_normals(
        &positions,
        &indices,
        &groups,
        smooth_angle_deg,
        &hard_edges,
        control,
    )?;
    for (triangle, normals) in triangles.iter_mut().zip(normals) {
        triangle.normals = normals;
    }
    Ok(Surface {
        positions,
        triangles,
        boolean_seam_edge_count,
    })
}

fn restore_hard_edges(
    hard_edges: &mut BTreeSet<[VertId; 2]>,
    source: &SourceTriangle,
    vertices: [u32; 3],
    points: [Vec3D; 3],
    local_to_world: &Mat4D,
) {
    for (side, _) in source
        .hard_edges
        .iter()
        .enumerate()
        .filter(|(_, hard)| **hard)
    {
        let [a, b] = [side, (side + 1) % 3]
            .map(|corner| transform_point(local_to_world, source.local_positions[corner]));
        let edge = sub(b, a);
        let Some(unit) = normalize(edge) else {
            continue;
        };
        let extent = length(edge);
        let tolerance = extent * 1e-8
            + 32.0 * f64::EPSILON * a.into_iter().chain(b).map(f64::abs).fold(0.0, f64::max);
        // Do not let a large translation's error bound reach the opposite corner.
        let opposite = transform_point(local_to_world, source.local_positions[(side + 2) % 3]);
        let tolerance = tolerance.min(0.25 * length(cross(unit, sub(opposite, a))));
        let on_segment = |point| {
            let offset = sub(point, a);
            let along = dot(unit, offset);
            (-tolerance..=extent + tolerance).contains(&along)
                && length(cross(unit, offset)) <= tolerance
        };
        // Compare in output space to avoid a lossy inverse round trip. A cut
        // can replace corner IDs while keeping a subsegment of the source edge.
        for start in 0..3 {
            let end = (start + 1) % 3;
            if on_segment(points[start]) && on_segment(points[end]) {
                hard_edges.insert(canonical_edge(
                    VertId(vertices[start]),
                    VertId(vertices[end]),
                ));
            }
        }
    }
}

fn validate_export(mesh: &MeshGLP<f64, u32>) -> Result<(), ModelError> {
    if mesh.num_prop != 3
        || !mesh.vert_properties.len().is_multiple_of(3)
        || !mesh.vert_properties.iter().copied().all(f64::is_finite)
        || !mesh.tri_verts.len().is_multiple_of(3)
        || mesh
            .tri_verts
            .iter()
            .any(|&index| index as usize >= mesh.num_vert())
        || !mesh.merge_from_vert.is_empty()
        || !mesh.merge_to_vert.is_empty()
    {
        return Err(ModelError::new(
            ModelErrorKind::CsgError,
            "invalid backend geometry buffers",
        ));
    }
    if mesh.face_id.len() != mesh.num_tri()
        || mesh.run_index.len() != mesh.run_original_id.len() + 1
        || mesh.run_index.first() != Some(&0)
        || mesh.run_index.last().map(|&index| index as usize) != Some(mesh.tri_verts.len())
        || !mesh.run_index.is_sorted()
        || mesh.run_index.iter().any(|index| !index.is_multiple_of(3))
        || (!mesh.run_transform.is_empty()
            && mesh.run_transform.len() != product(12, mesh.run_original_id.len())?)
    {
        return Err(missing("invalid backend source relation buffers"));
    }
    Ok(())
}

fn run_matrices(
    mesh: &MeshGLP<f64, u32>,
    run: usize,
    record: &InstanceRunRecord,
) -> Result<(Mat4D, Mat4D), ModelError> {
    if mesh.run_transform.is_empty() {
        return Ok((record.local_to_world, record.world_to_local));
    }
    let transform = &mesh.run_transform[12 * run..12 * (run + 1)];
    let mut local_to_world = IDENTITY;
    for (row, entries) in local_to_world[..3].iter_mut().enumerate() {
        for (column, value) in entries.iter_mut().enumerate() {
            *value = transform[column * 3 + row];
        }
    }
    let world_to_local = if local_to_world == record.local_to_world {
        record.world_to_local
    } else {
        invert_affine(&local_to_world)?
    };
    Ok((local_to_world, world_to_local))
}

fn project_uv(source: &SourceTriangle, local: Vec3D, local_to_world: &Mat4D) -> [f32; 2] {
    if let (UvScaleMode::WorldTexelDensity, Some(basis)) =
        (source.meta.uv_scale_mode, source.meta.uv_basis)
    {
        return basis.project_transformed(local, local_to_world);
    }
    let [origin, second, third] = source.local_positions;
    let first_edge = sub(second, origin);
    let second_edge = sub(third, origin);
    let offset = sub(local, origin);
    let area = cross(first_edge, second_edge);
    let axis = (0..3).fold(0, |largest, index| {
        if area[index].abs() > area[largest].abs() {
            index
        } else {
            largest
        }
    });
    let second_weight = cross(offset, second_edge)[axis] / area[axis];
    let third_weight = cross(first_edge, offset)[axis] / area[axis];
    let first_weight = 1.0 - second_weight - third_weight;
    std::array::from_fn(|i| {
        (first_weight * f64::from(source.local_uvs[0][i])
            + second_weight * f64::from(source.local_uvs[1][i])
            + third_weight * f64::from(source.local_uvs[2][i])) as f32
    })
}

struct EdgeIncidence {
    forward: bool,
    original_id: u32,
    paired: bool,
}

fn count_seams(triangles: &[SurfaceTriangle]) -> Result<usize, ModelError> {
    let mut edges = BTreeMap::new();
    let mut seams = 0;
    for triangle in triangles {
        for corner in 0..3 {
            let from = triangle.vertices[corner];
            let to = triangle.vertices[(corner + 1) % 3];
            let forward = from < to;
            if from == to {
                return Err(non_manifold(
                    "backend triangle has a zero-length topological edge",
                ));
            }
            match edges.entry((from.min(to), from.max(to))) {
                Entry::Vacant(entry) => {
                    entry.insert(EdgeIncidence {
                        forward,
                        original_id: triangle.run_original_id,
                        paired: false,
                    });
                }
                Entry::Occupied(mut entry) => {
                    let previous = entry.get_mut();
                    if previous.paired || previous.forward == forward {
                        return Err(non_manifold(format!(
                            "backend edge {from}–{to} has conflicting incidences"
                        )));
                    }
                    previous.paired = true;
                    seams += usize::from(previous.original_id != triangle.run_original_id);
                }
            }
        }
    }
    if edges.values().any(|edge| !edge.paired) {
        return Err(non_manifold("backend surface has unpaired edges"));
    }
    Ok(seams)
}

fn missing(message: impl Into<String>) -> ModelError {
    ModelError::new(ModelErrorKind::UnknownProvenance, message)
}

fn non_manifold(message: impl Into<String>) -> ModelError {
    ModelError::new(ModelErrorKind::NonManifoldInput, message)
}
