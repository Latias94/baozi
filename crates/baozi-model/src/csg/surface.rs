use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};
use std::mem::size_of;

use manifold_rust::types::MeshGLP;

use crate::NormalWeighting;
use crate::budget::{ModelLedger, product};
use crate::error::{ModelError, ModelErrorKind};
use crate::lower::smooth_corner_normals_weighted;
use crate::material::UvScaleMode;
use crate::math::{
    IDENTITY, Mat4D, Vec3D, canonical_float, cross, det3, dot, invert_affine, is_finite, length,
    mul, normalize, sub, transform_point,
};
use crate::mesh::{EdgeMarks, VertId, canonical_edge};

use super::{
    CsgControl, InstanceRunRecord, ProvenanceTable, SourceTriangle, Surface, SurfaceTriangle,
};

pub(super) struct RawSurface<'a> {
    pub positions: Vec<Vec3D>,
    pub triangles: Vec<RawTriangle<'a>>,
    pub runs: Vec<RawRun<'a>>,
}

pub(super) struct RawTriangle<'a> {
    pub vertices: [u32; 3],
    pub source: &'a SourceTriangle,
    pub run: usize,
    pub uv0: [[f32; 2]; 3],
    pub marks: [EdgeMarks; 3],
}

pub(super) struct RawRun<'a> {
    pub original_id: u32,
    pub record: &'a InstanceRunRecord,
    pub effective: Mat4D,
    pub effective_inverse: Mat4D,
}

pub(super) fn raw<'a>(
    mesh: &MeshGLP<f64, u32>,
    provenance: &'a ProvenanceTable,
    external_mat: &Mat4D,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<RawSurface<'a>, ModelError> {
    control.check()?;
    let inverse = invert_affine(external_mat)?;
    let reflected = det3(external_mat) < 0.0;
    validate_export(mesh, control)?;
    ledger.charge_buffer(mesh.num_vert(), size_of::<Vec3D>())?;
    ledger.charge_buffer(mesh.num_tri(), size_of::<RawTriangle<'_>>())?;
    ledger.charge_buffer(mesh.run_original_id.len(), size_of::<RawRun<'_>>())?;
    ledger.charge_work(mesh.num_vert())?;
    let points = mesh.vert_properties.as_chunks::<3>().0;
    let mut positions = Vec::with_capacity(points.len());
    for (index, &point) in points.iter().enumerate() {
        if index.is_multiple_of(1024) {
            control.check()?;
        }
        positions.push(placed_point(external_mat, point)?);
    }
    let mut triangles = Vec::with_capacity(mesh.num_tri());
    let mut runs = Vec::with_capacity(mesh.run_original_id.len());
    for (run, span) in mesh.run_index.windows(2).enumerate() {
        control.check()?;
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
        let (local_to_world, world_to_local) = run_matrices(mesh, run, record)?;
        let (effective, effective_inverse) = if *external_mat == IDENTITY {
            (local_to_world, world_to_local)
        } else {
            (
                mul(external_mat, &local_to_world),
                mul(&world_to_local, &inverse),
            )
        };
        let run = runs.len();
        runs.push(RawRun {
            original_id,
            record,
            effective,
            effective_inverse,
        });
        ledger.charge_work(end - start)?;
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
            let vertices = outward_vertices(mesh, triangle, reflected);
            let points = vertices.map(|index| points[index as usize].map(canonical_float));
            let local = points.map(|point| transform_point(&world_to_local, point));
            let uv0 = local.map(|point| project_uv(source, point, &effective));
            if !uv0.into_iter().flatten().all(f32::is_finite) {
                return Err(ModelError::new(
                    ModelErrorKind::CsgError,
                    format!(
                        "UV reconstruction is not finite for run {original_id}, source triangle {source_id}"
                    ),
                ));
            }
            triangles.push(RawTriangle {
                vertices,
                source,
                run,
                uv0,
                marks: restore_side_marks(source, points, &local_to_world),
            });
        }
    }
    control.check()?;
    Ok(RawSurface {
        positions,
        triangles,
        runs,
    })
}

pub(super) fn visit_triangles(
    mesh: &MeshGLP<f64, u32>,
    external_mat: &Mat4D,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
    mut visit: impl FnMut([Vec3D; 3]),
) -> Result<(), ModelError> {
    control.check()?;
    invert_affine(external_mat)?;
    let reflected = det3(external_mat) < 0.0;
    validate_export(mesh, control)?;
    ledger.charge_work(product(3, mesh.num_tri())?)?;
    let positions = mesh.vert_properties.as_chunks::<3>().0;
    for triangle in 0..mesh.num_tri() {
        if triangle.is_multiple_of(256) {
            control.check()?;
        }
        let [a, b, c] = outward_vertices(mesh, triangle, reflected)
            .map(|index| placed_point(external_mat, positions[index as usize]));
        visit([a?, b?, c?]);
    }
    control.check()
}

fn outward_vertices(mesh: &MeshGLP<f64, u32>, triangle: usize, reflected: bool) -> [u32; 3] {
    let mut vertices = mesh.get_tri_verts(triangle);
    // The backend already accounts for reflections in each run's placement.
    if reflected {
        vertices.swap(1, 2);
    }
    vertices
}

fn placed_point(mat: &Mat4D, point: Vec3D) -> Result<Vec3D, ModelError> {
    let point = if *mat == IDENTITY {
        point
    } else {
        transform_point(mat, point)
    };
    if !is_finite(point) {
        return Err(ModelError::singular_transform(
            "placement overflowed solid positions",
        ));
    }
    Ok(point.map(canonical_float))
}

pub(super) fn reconstruct(
    raw: RawSurface<'_>,
    smooth_angle_deg: f64,
    weighting: NormalWeighting,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Surface, ModelError> {
    let RawSurface {
        positions,
        triangles: raw_triangles,
        runs,
    } = raw;
    let count = raw_triangles.len();
    ledger.charge_buffer(
        count,
        size_of::<SurfaceTriangle>() + size_of::<[u32; 3]>() + 2 * size_of::<(u32, u32)>(),
    )?;
    ledger.charge_work(count)?;
    let mut triangles = Vec::with_capacity(count);
    let mut indices = Vec::with_capacity(count);
    let mut groups = Vec::with_capacity(count);
    let mut logical_face_keys = Vec::with_capacity(count);
    let mut hard_edges = BTreeSet::new();
    for (index, raw) in raw_triangles.into_iter().enumerate() {
        if index.is_multiple_of(256) {
            control.check()?;
        }
        let run = &runs[raw.run];
        let source = raw.source;
        triangles.push(SurfaceTriangle {
            vertices: raw.vertices,
            normals: [[0.0; 3]; 3],
            uv0: raw.uv0,
            material: run.record.material_override.unwrap_or(source.meta.material),
            run_original_id: run.original_id,
            face_id: source.face_id,
        });
        indices.push(raw.vertices);
        groups.push((run.original_id, source.meta.smoothing_group));
        logical_face_keys.push((run.original_id, source.logical_face_id.0));
        for (side, marks) in raw.marks.into_iter().enumerate() {
            if marks.contains(EdgeMarks::HARD) {
                let [a, b] = [side, (side + 1) % 3].map(|s| VertId(raw.vertices[s]));
                let edge = canonical_edge(a, b);
                if !hard_edges.contains(&edge) {
                    ledger.charge_buffer(1, 64)?;
                    hard_edges.insert(edge);
                }
            }
        }
    }
    let boolean_seam_edge_count = count_seams(&triangles, ledger, control)?;
    let normals = smooth_corner_normals_weighted(
        &positions,
        &indices,
        &groups,
        smooth_angle_deg,
        &hard_edges,
        &logical_face_keys,
        weighting,
        ledger,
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

fn restore_side_marks(
    source: &SourceTriangle,
    points: [Vec3D; 3],
    local_to_world: &Mat4D,
) -> [EdgeMarks; 3] {
    let mut restored = [EdgeMarks::default(); 3];
    for (side, marks) in source.edge_marks.into_iter().enumerate() {
        if marks.is_empty() {
            continue;
        }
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
        for (start, restored) in restored.iter_mut().enumerate() {
            let end = (start + 1) % 3;
            if on_segment(points[start]) && on_segment(points[end]) {
                *restored |= marks;
            }
        }
    }
    restored
}

fn validate_export(mesh: &MeshGLP<f64, u32>, control: CsgControl<'_>) -> Result<(), ModelError> {
    if mesh.num_prop != 3
        || !mesh.vert_properties.len().is_multiple_of(3)
        || !mesh.tri_verts.len().is_multiple_of(3)
        || !mesh.merge_from_vert.is_empty()
        || !mesh.merge_to_vert.is_empty()
    {
        return Err(invalid_geometry());
    }
    for chunk in mesh.vert_properties.chunks(1024) {
        control.check()?;
        if !chunk.iter().copied().all(f64::is_finite) {
            return Err(invalid_geometry());
        }
    }
    for chunk in mesh.tri_verts.chunks(1024) {
        control.check()?;
        if chunk.iter().any(|&index| index as usize >= mesh.num_vert()) {
            return Err(invalid_geometry());
        }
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

fn invalid_geometry() -> ModelError {
    ModelError::new(ModelErrorKind::CsgError, "invalid backend geometry buffers")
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

fn count_seams(
    triangles: &[SurfaceTriangle],
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<usize, ModelError> {
    let mut edges = BTreeMap::new();
    let mut seams = 0;
    ledger.charge_work(product(3, triangles.len())?)?;
    for (index, triangle) in triangles.iter().enumerate() {
        if index.is_multiple_of(256) {
            control.check()?;
        }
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
                    ledger.charge_buffer(1, 64)?;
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
    for (index, edge) in edges.values().enumerate() {
        if index.is_multiple_of(1024) {
            control.check()?;
        }
        if !edge.paired {
            return Err(non_manifold("backend surface has unpaired edges"));
        }
    }
    Ok(seams)
}

fn missing(message: impl Into<String>) -> ModelError {
    ModelError::new(ModelErrorKind::UnknownProvenance, message)
}

fn non_manifold(message: impl Into<String>) -> ModelError {
    ModelError::new(ModelErrorKind::NonManifoldInput, message)
}
