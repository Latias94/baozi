use baozi_core::{
    CustomAttributeData, MorphDelta, Positions, Primitive, Scene, TexcoordValues, TopologyKind,
};
use baozi_model::{ExternalCleanupControl, ExternalCleanupStep, ModelError, ModelLedger};
use baozi_postprocess::PostProcessBudget;

use super::check_control;

#[derive(Clone, Copy, Default)]
pub(super) struct Geometry {
    pub(super) triangles: usize,
    pub(super) vertices: usize,
    pub(super) has_triangulatable_topology: bool,
    corners: usize,
    primitives: usize,
    bytes: usize,
    nesting_meshes: usize,
    max_nesting_faces: usize,
}

impl Geometry {
    pub(super) fn measure(
        scene: &Scene,
        control: &ExternalCleanupControl<'_>,
    ) -> Result<Self, ModelError> {
        check_control(control)?;
        let mut result = Self::default();
        for mesh in &scene.meshes {
            check_control(control)?;
            let mut list_faces = 0;
            for primitive in &mesh.primitives {
                check_control(control)?;
                let faces = primitive.face_count();
                match primitive.topology {
                    TopologyKind::Triangles => {
                        result.triangles += faces;
                        list_faces += faces;
                    }
                    TopologyKind::TriangleStrip | TopologyKind::TriangleFan => {
                        result.triangles += faces;
                        result.has_triangulatable_topology = true;
                    }
                    TopologyKind::Polygons => result.has_triangulatable_topology = true,
                    _ => {}
                }
                result.vertices += primitive.positions.len();
                result.corners += primitive.corner_count();
                result.primitives += 1;
                result.bytes += geometry_bytes(primitive);
            }
            if list_faces >= 2 {
                result.nesting_meshes += 1;
                result.max_nesting_faces = result.max_nesting_faces.max(list_faces);
            }
        }
        Ok(result)
    }

    pub(super) fn work(self) -> usize {
        self.vertices
            .saturating_add(self.corners)
            .saturating_add(self.primitives)
            .saturating_add(1)
    }

    pub(super) fn charge_growth(
        self,
        before: Self,
        ledger: &mut ModelLedger,
    ) -> Result<(), ModelError> {
        ledger.charge_geometry(
            self.vertices.saturating_sub(before.vertices),
            self.triangles.saturating_sub(before.triangles),
        )?;
        ledger.charge_memory(self.bytes.saturating_sub(before.bytes))?;
        ledger.charge_work(self.work().saturating_sub(before.work()))
    }
}

pub(super) fn pass_budget(
    ledger: &mut ModelLedger,
    geometry: Geometry,
    step: ExternalCleanupStep,
) -> PostProcessBudget {
    let max_nesting_work = if matches!(step, ExternalCleanupStep::FixInfacingNormals {}) {
        reserve_nesting_work(ledger, geometry)
    } else {
        0
    };
    let usage = ledger.usage();
    let limits = ledger.budget();
    PostProcessBudget {
        max_vertices: limits.max_vertices - usage.vertices,
        max_indices: (limits.max_triangles - usage.triangles).saturating_mul(3),
        max_memory_bytes: limits.max_memory_bytes - usage.memory_bytes,
        max_nesting_work,
    }
}

fn reserve_nesting_work(ledger: &mut ModelLedger, geometry: Geometry) -> usize {
    let meshes = geometry.nesting_meshes;
    if meshes == 0 {
        return 0;
    }
    // Pair and container tests in small meshes need only a fraction of the default cap.
    let faces = geometry.max_nesting_faces;
    let work_bound = faces
        .saturating_mul(faces)
        .saturating_mul(faces.saturating_add(16));
    let mut per_mesh = work_bound
        .min(PostProcessBudget::default().max_nesting_work)
        .min(ledger.max_work_steps() / meshes);
    // A failed debit leaves the ledger unchanged. Reserve the allowance for every
    // eligible mesh since the pass applies its work cap independently to each one.
    while ledger.charge_work(per_mesh * meshes).is_err() {
        per_mesh /= 2;
    }
    per_mesh
}

// These are the heap buffers whose sizes can change during cleanup.
fn geometry_bytes(primitive: &Primitive) -> usize {
    let mut bytes = match &primitive.positions {
        Positions::F32(rows) => buffer_bytes(rows),
        Positions::F64(rows) => buffer_bytes(rows),
        _ => 0,
    };
    for rows in [
        &primitive.indices,
        &primitive.polygon_face_sizes,
        &primitive.smoothing_groups,
    ]
    .into_iter()
    .flatten()
    {
        bytes += buffer_bytes(rows);
    }
    for attr in [&primitive.normals, &primitive.bitangents]
        .into_iter()
        .flatten()
    {
        bytes += buffer_bytes(&attr.values);
    }
    if let Some(attr) = &primitive.tangents {
        bytes += buffer_bytes(&attr.values);
    }
    for channel in &primitive.texcoords {
        bytes += match &channel.values {
            TexcoordValues::Vec2(rows) => buffer_bytes(rows),
            TexcoordValues::Vec3(rows) => buffer_bytes(rows),
            _ => 0,
        };
    }
    for channel in &primitive.colors {
        bytes += buffer_bytes(&channel.values);
    }
    for attr in &primitive.custom_attributes {
        bytes += match &attr.data {
            CustomAttributeData::F32(rows) => buffer_bytes(rows),
            CustomAttributeData::F64(rows) => buffer_bytes(rows),
            CustomAttributeData::I32(rows) => buffer_bytes(rows),
            CustomAttributeData::U32(rows) => buffer_bytes(rows),
            _ => 0,
        };
    }
    if let Some(influences) = &primitive.influences {
        bytes += buffer_bytes(&influences.offsets)
            + buffer_bytes(&influences.joints)
            + buffer_bytes(&influences.weights);
    }
    for target in &primitive.morph_deltas {
        for delta in [&target.positions, &target.normals, &target.tangents]
            .into_iter()
            .flatten()
        {
            bytes += match delta {
                MorphDelta::Dense(rows) => buffer_bytes(rows),
                MorphDelta::Sparse { indices, values } => {
                    buffer_bytes(indices) + buffer_bytes(values)
                }
                _ => 0,
            };
        }
    }
    bytes
}

fn buffer_bytes<T>(rows: &Vec<T>) -> usize {
    rows.capacity() * size_of::<T>()
}
