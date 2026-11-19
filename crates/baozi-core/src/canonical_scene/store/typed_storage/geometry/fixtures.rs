//! Physical owners for private semantic fixtures. Budget and cancellation tests use real writers.

use std::convert::Infallible;
use std::ops::Deref;

use baozi_operation::__retained_store_integration::authority::{
    DirectStoreOperation, RetainedStorage, SharedOutputStorage, StoreActionExecution,
    StoreBuiltOutput, StoreExecutionPolicy, UniqueOutputStorage,
};
use baozi_operation::{
    CapacityPlan, DimensionPolicy, FinalProgress, LedgerLimits, OperationControl, OperationOwner,
    ProgressPhase, ProgressUnit, StoreRuntimeError,
};

use super::super::build::{allocate, append, backing_bytes, capacity, finish, push};
use super::super::edit::selected::{
    SceneGeometryPlanStorage, SceneGeometryReplacement, SceneTriangleOriginBuffers, SelectionRow,
};
use super::super::edit::{SceneGeneratedVectorBuffer, VectorValues};
use super::super::finite::FiniteScalarPool;
use super::super::indices::{
    GeometryU32Pool, StoredAttributeBlock, StoredPrimitive, StoredTopologyPayload,
};
use super::super::{
    GeometryChanges, GeometryDirectory, GeometryStorage, StoredAttribute, StoredAttributePayload,
    StoredAttributeSemantic, StoredLogicalMesh, StoredMeshInstance, StoredPrimitiveView,
    StoredTangentBasis, StoredTangentEncoding, TableRange, TextRange,
};
use super::{PrimitiveTable, PrimitiveTableBuilder, PrimitiveTableStats};
use crate::canonical_scene::store::construction::{
    SceneConstructionOwner, SceneConstructionPhase, SceneConstructionUnit,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum Dimension {
    Work,
    Scratch,
    Retained,
}

pub(in crate::canonical_scene::store) type FixtureOperation = DirectStoreOperation<
    SceneConstructionOwner,
    SceneConstructionPhase,
    SceneConstructionUnit,
    Dimension,
>;

/// Reusable test input only. Every attempt admits new actual backing on its own invocation.
#[derive(Clone, Copy)]
pub(in crate::canonical_scene::store) struct GeometryReplacementFixture<'a> {
    pub target: crate::identity::PrimitiveId,
    pub origins: Option<super::super::edit::selected::SceneTriangleOrigins<'a>>,
    pub normals: Option<super::super::edit::VectorValues<'a, 3>>,
    pub tangents: Option<super::super::edit::VectorValues<'a, 4>>,
    pub remove_tangents: bool,
    pub normal_domain: crate::attribute::AttributeDomain,
    pub uv_set: u32,
    pub uv_domain: crate::attribute::AttributeDomain,
}

impl<'a> GeometryReplacementFixture<'a> {
    pub const fn new(target: crate::identity::PrimitiveId) -> Self {
        Self {
            target,
            origins: None,
            normals: None,
            tangents: None,
            remove_tangents: false,
            normal_domain: crate::attribute::AttributeDomain::Corner,
            uv_set: 0,
            uv_domain: crate::attribute::AttributeDomain::Vertex,
        }
    }

    pub fn admit<O, PP, U, D>(
        self,
        execution: &mut StoreActionExecution<'_, O, PP, U, D>,
        dimension: usize,
    ) -> Result<SceneGeometryReplacement, StoreRuntimeError<D>>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        D: Copy + std::fmt::Debug + Send + Sync + 'static,
    {
        let origins = match self.origins {
            Some(origins) => Some(SceneTriangleOriginBuffers {
                triangles: admit_slice(origins.triangles, execution, dimension)?,
                face_offsets: admit_slice(origins.face_offsets, execution, dimension)?,
            }),
            None => None,
        };
        let normals = self
            .normals
            .map(|values| admit_vector(values, execution, dimension))
            .transpose()?;
        let tangents = self
            .tangents
            .map(|values| admit_vector(values, execution, dimension))
            .transpose()?;
        Ok(SceneGeometryReplacement {
            target: self.target,
            origins,
            normals,
            tangents,
            remove_tangents: self.remove_tangents,
            normal_domain: self.normal_domain,
            uv_set: self.uv_set,
            uv_domain: self.uv_domain,
        })
    }
}

fn admit_slice<T: Copy, O, PP, U, D>(
    input: &[T],
    execution: &mut StoreActionExecution<'_, O, PP, U, D>,
    dimension: usize,
) -> Result<RetainedStorage<Vec<T>>, StoreRuntimeError<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + std::fmt::Debug + Send + Sync + 'static,
{
    let plan = CapacityPlan::for_type::<T>(0, 0, input.len())
        .map_err(|cause| StoreRuntimeError::Plan(cause.into()))?;
    let bytes = plan
        .envelope_delta_bytes()
        .map_err(|cause| StoreRuntimeError::Plan(cause.into()))?;
    let mut reservation = execution.reserve_retained(dimension, bytes)?;
    let mut values = Vec::new();
    if values
        .try_reserve_exact(plan.allocator_additional())
        .is_err()
    {
        reservation.release_storage(values);
        return Err(StoreRuntimeError::AllocationFailed);
    }
    let actual = match plan.finish(0, values.capacity()) {
        Ok(actual) => actual,
        Err(cause) => {
            reservation.release_storage(values);
            return Err(StoreRuntimeError::Plan(cause.into()));
        }
    };
    if let Err(cause) = execution.resize(&mut reservation, actual) {
        reservation.release_storage(values);
        return Err(cause);
    }
    values.extend_from_slice(input);
    Ok(reservation.bind_storage(values))
}

fn admit_vector<const N: usize, O, PP, U, D>(
    values: VectorValues<'_, N>,
    execution: &mut StoreActionExecution<'_, O, PP, U, D>,
    dimension: usize,
) -> Result<SceneGeneratedVectorBuffer<N>, StoreRuntimeError<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + std::fmt::Debug + Send + Sync + 'static,
{
    Ok(match values {
        VectorValues::F32(values) => {
            SceneGeneratedVectorBuffer::from_f32(admit_slice(values, execution, dimension)?)
        }
        VectorValues::F64(values) => {
            SceneGeneratedVectorBuffer::from_f64(admit_slice(values, execution, dimension)?)
        }
    })
}

pub(in crate::canonical_scene::store) fn capture_geometry_fixtures<'a, O, PP, U, D>(
    execution: &mut StoreActionExecution<'_, O, PP, U, D>,
    payload_dimension: usize,
    mut replacements: impl Iterator<Item = GeometryReplacementFixture<'a>>,
) -> Result<SceneGeometryPlanStorage<O, D>, StoreRuntimeError<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + std::fmt::Debug + Send + Sync + 'static,
{
    SceneGeometryPlanStorage::try_collect(execution, |execution| {
        replacements
            .next()
            .map(|replacement| replacement.admit(execution, payload_dimension))
            .transpose()
    })
}

pub(in crate::canonical_scene::store) fn geometry_fixture_rows<'a>(
    operation: &mut FixtureOperation,
    replacements: impl Iterator<Item = GeometryReplacementFixture<'a>>,
) -> Vec<SelectionRow> {
    operation
        .with_action_execution(|execution| {
            replacements
                .map(|replacement| {
                    replacement
                        .admit(execution, Dimension::Scratch as usize)
                        .map(SelectionRow::for_test)
                })
                .collect::<Result<Vec<_>, _>>()
        })
        .unwrap()
}

fn limits(work_limit: u64) -> LedgerLimits<Dimension> {
    LedgerLimits::new(
        u64::MAX,
        [
            (
                Dimension::Work,
                DimensionPolicy::counter(work_limit, work_limit),
            ),
            (
                Dimension::Scratch,
                DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, u64::MAX),
            ),
            (
                Dimension::Retained,
                DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, u64::MAX),
            ),
        ]
        .into_iter(),
    )
    .unwrap()
}

fn policy() -> StoreExecutionPolicy {
    StoreExecutionPolicy {
        work_dimension: Dimension::Work as usize,
        scratch_dimension: Dimension::Scratch as usize,
        retained_dimension: Dimension::Retained as usize,
        semantic_bytes_dimension: None,
    }
}

pub(in crate::canonical_scene::store) fn fixture_operation() -> FixtureOperation {
    fixture_operation_with_control(OperationControl::default())
}

pub(in crate::canonical_scene::store) fn fixture_operation_with_control(
    control: OperationControl<SceneConstructionPhase, SceneConstructionUnit>,
) -> FixtureOperation {
    DirectStoreOperation::try_new(control, limits(u64::MAX), policy()).unwrap()
}

pub(in crate::canonical_scene::store) fn fixture_operation_with_work(
    work_limit: u64,
) -> FixtureOperation {
    DirectStoreOperation::try_new(OperationControl::default(), limits(work_limit), policy())
        .unwrap()
}

pub(in crate::canonical_scene::store) fn generated_f32<const N: usize>(
    operation: &mut FixtureOperation,
    values: Vec<[f32; N]>,
) -> super::super::edit::SceneGeneratedVectorBuffer<N> {
    let bytes = u64::try_from(values.capacity() * std::mem::size_of::<[f32; N]>()).unwrap();
    let reservation = operation
        .with_action_execution(|execution| {
            execution.reserve_retained(Dimension::Scratch as usize, bytes)
        })
        .unwrap();
    super::super::edit::SceneGeneratedVectorBuffer::from_f32(reservation.bind_storage(values))
}

pub(in crate::canonical_scene::store) fn generated_f64<const N: usize>(
    operation: &mut FixtureOperation,
    values: Vec<[f64; N]>,
) -> super::super::edit::SceneGeneratedVectorBuffer<N> {
    let bytes = u64::try_from(values.capacity() * std::mem::size_of::<[f64; N]>()).unwrap();
    let reservation = operation
        .with_action_execution(|execution| {
            execution.reserve_retained(Dimension::Scratch as usize, bytes)
        })
        .unwrap();
    super::super::edit::SceneGeneratedVectorBuffer::from_f64(reservation.bind_storage(values))
}

pub(in crate::canonical_scene::store) fn finish_output<T>(
    mut operation: FixtureOperation,
    value: StoreBuiltOutput<T>,
) -> T {
    let origin = operation
        .with_output_execution::<_, StoreRuntimeError<Dimension>>(
            |execution| Ok(execution.origin()),
        )
        .unwrap();
    let finished = operation
        .finish_output(
            Some((origin, value)),
            None,
            FinalProgress::new(
                SceneConstructionPhase::Validation,
                SceneConstructionUnit::WorkUnits,
                1,
            ),
            || Ok(()),
        )
        .unwrap();
    let (value, ()) = finished.output.expect("valid fixture storage publishes");
    value.into_inner()
}

pub(in crate::canonical_scene::store) fn finish_geometry_edit(
    mut operation: FixtureOperation,
    mut source: GeometryStorage,
    changes: StoreBuiltOutput<GeometryChanges>,
) -> GeometryStorage {
    let origin = operation
        .with_output_execution::<_, StoreRuntimeError<Dimension>>(
            |execution| Ok(execution.origin()),
        )
        .unwrap();
    let mut pending = PendingGeometryFixture {
        source: &mut source,
        changes: Some(changes),
        applied: 0,
    };
    operation
        .with_action_execution::<_, StoreRuntimeError<Dimension>>(|execution| {
            let changes = pending.changes.as_mut().unwrap().as_mut();
            for index in 0..changes.len() {
                execution.begin_action(1)?;
                changes.swap_at(pending.source, index);
                pending.applied += 1;
                execution.complete_action()?;
            }
            Ok(())
        })
        .unwrap();
    let mut finished = operation
        .finish_output(
            Some((origin, pending)),
            None,
            FinalProgress::new(
                SceneConstructionPhase::Validation,
                SceneConstructionUnit::WorkUnits,
                1,
            ),
            || Ok(()),
        )
        .unwrap();
    let (mut pending, ()) = finished
        .output
        .take()
        .expect("valid fixture edit publishes");
    drop(finished);
    let changes = pending.changes.take().unwrap().into_inner();
    drop(changes.commit(pending.source));
    drop(pending);
    source
}

struct PendingGeometryFixture<'source> {
    source: &'source mut GeometryStorage,
    changes: Option<StoreBuiltOutput<GeometryChanges>>,
    applied: usize,
}

impl Drop for PendingGeometryFixture<'_> {
    fn drop(&mut self) {
        let Some(changes) = &mut self.changes else {
            return;
        };
        for index in (0..self.applied).rev() {
            changes.as_mut().swap_at(self.source, index);
        }
    }
}

pub(in crate::canonical_scene::store) fn apply_geometry_changes(
    mut source: GeometryStorage,
    mut changes: GeometryChanges,
) -> GeometryStorage {
    for index in 0..changes.len() {
        changes.swap_at(&mut source, index);
    }
    drop(changes.commit(&mut source));
    source
}

/// Assertion facts and real payload aliases, without retaining or rebuilding a domain owner.
pub(in crate::canonical_scene::store) struct GeometryFacts {
    logical_meshes: Vec<StoredLogicalMesh>,
    primitives: Vec<PrimitiveFacts>,
    mesh_instances: Vec<StoredMeshInstance>,
    names: Vec<u8>,
    topologies: crate::PrimitiveTopologies,
    pub(in crate::canonical_scene::store) directory_backing: [usize; 3],
    pub(in crate::canonical_scene::store) primitives_backing: usize,
}

impl GeometryFacts {
    pub(in crate::canonical_scene::store) fn logical_meshes(&self) -> &[StoredLogicalMesh] {
        &self.logical_meshes
    }
    pub(in crate::canonical_scene::store) fn primitives(&self) -> &[PrimitiveFacts] {
        &self.primitives
    }
    pub(in crate::canonical_scene::store) fn mesh_instances(&self) -> &[StoredMeshInstance] {
        &self.mesh_instances
    }
    pub(in crate::canonical_scene::store) fn names(&self) -> &[u8] {
        &self.names
    }

    pub(in crate::canonical_scene::store) fn assert_reversible(
        &self,
        source: &mut GeometryStorage,
        changes: &mut GeometryChanges,
    ) {
        for index in 0..changes.len() {
            changes.swap_at(source, index);
        }
        for index in (0..changes.len()).rev() {
            changes.swap_at(source, index);
        }
        self.assert_unchanged(source);
    }

    pub(in crate::canonical_scene::store) fn assert_unchanged(&self, source: &GeometryStorage) {
        assert_eq!(
            [
                source.logical_meshes().as_ptr() as usize,
                source.mesh_instances().as_ptr() as usize,
                source.names().as_ptr() as usize,
            ],
            self.directory_backing,
        );
        assert_eq!(source.names(), self.names());
        assert_eq!(source.logical_meshes().len(), self.logical_meshes.len());
        for (actual, expected) in source.logical_meshes().iter().zip(&self.logical_meshes) {
            assert_eq!(actual.primitives, expected.primitives);
            assert_eq!(actual.name, expected.name);
        }
        assert_eq!(source.mesh_instances().len(), self.mesh_instances.len());
        for (actual, expected) in source.mesh_instances().iter().zip(&self.mesh_instances) {
            assert_eq!(actual.owner_node, expected.owner_node);
            assert_eq!(actual.logical_mesh, expected.logical_mesh);
        }
        assert_eq!(source.primitives().len(), self.primitives.len());
        assert_eq!(source.primitives().topologies(), self.topologies);
        assert_eq!(
            source.attribute_count(),
            self.primitives
                .iter()
                .map(|row| row.attributes.len())
                .sum::<usize>(),
        );
        for (actual, expected) in source.primitives().iter().zip(&self.primitives) {
            assert_eq!(std::ptr::from_ref(actual) as usize, expected.owner_backing);
            assert_eq!(actual.field_backings(), expected.fields_backing);
            assert_eq!(
                actual
                    .topology_payload()
                    .map(|owner| std::ptr::from_ref(owner.as_ref()) as usize),
                expected.topology_backing,
            );
            assert_eq!(
                actual
                    .secondary()
                    .map(|owner| std::ptr::from_ref(owner.as_ref()) as usize),
                expected.secondary_backing,
            );
            assert_eq!(actual.topology, expected.row.topology);
            assert_eq!(actual.vertex_count, expected.vertex_count);
            assert_eq!(actual.corner_count, expected.corner_count);
            assert_eq!(actual.face_count, expected.face_count);
            assert_eq!(actual.material, expected.material);
            assert_eq!(actual.indices(), expected.indices());
            assert_eq!(actual.polygon_face_sizes(), expected.polygon_face_sizes());
            match (actual.topology_payload(), expected.topology_payload()) {
                (Some(actual), Some(expected)) => {
                    assert_eq!(&actual.as_ref().values[..], &expected.values[..]);
                }
                (None, None) => {}
                _ => panic!("topology presence changed"),
            }
            assert_eq!(actual.primary().attributes().len(), expected.primary_count);
            assert_eq!(actual.primary().names(), expected.names[0]);
            assert_eq!(
                actual
                    .primary()
                    .names_owner()
                    .map(|owner| std::ptr::from_ref(owner.as_ref()) as usize),
                expected.names_owner_backing[0],
            );
            assert_eq!(
                actual
                    .secondary()
                    .map_or(&[][..], |owner| owner.as_ref().names()),
                expected.names[1],
            );
            assert_eq!(
                actual
                    .secondary()
                    .and_then(|owner| owner.as_ref().names_owner())
                    .map(|owner| std::ptr::from_ref(owner.as_ref()) as usize),
                expected.names_owner_backing[1],
            );
            assert_eq!(actual.attributes().len(), expected.attributes.len());
            for (local, (actual, original)) in actual
                .attributes()
                .iter()
                .zip(&expected.attributes)
                .enumerate()
            {
                assert_eq!(actual.semantic, original.semantic);
                assert_eq!(actual.tangent_conventions, original.tangent_conventions);
                assert_eq!(actual.source_origin, original.source_origin);
                assert_eq!(actual.domain, original.domain);
                assert_eq!(actual.lanes, original.lanes);
                assert_eq!(actual.element_count, original.element_count);
                assert!(std::ptr::eq(
                    actual.payload.as_ref(),
                    original.payload.as_ref(),
                ));
                assert_eq!(
                    payload_bits(actual.payload.as_ref()),
                    expected.payload_bits[local],
                );
            }
        }
    }
}

/// Assertion facts preserve descriptor values without rebuilding their physical owner.
pub(in crate::canonical_scene::store) struct PrimitiveFacts {
    row: StoredPrimitiveView,
    topology: Option<StoredTopologyPayload>,
    attributes: Vec<StoredAttribute>,
    payload_bits: Vec<[Vec<u64>; 3]>,
    primary_count: usize,
    names: [Vec<u8>; 2],
    pub(in crate::canonical_scene::store) owner_backing: usize,
    pub(in crate::canonical_scene::store) fields_backing: [usize; 4],
    pub(in crate::canonical_scene::store) topology_backing: Option<usize>,
    pub(in crate::canonical_scene::store) secondary_backing: Option<usize>,
    pub(in crate::canonical_scene::store) names_owner_backing: [Option<usize>; 2],
}

impl PrimitiveFacts {
    pub(in crate::canonical_scene::store) fn attributes(&self) -> &[StoredAttribute] {
        &self.attributes
    }

    pub(in crate::canonical_scene::store) fn attribute(
        &self,
        local: usize,
    ) -> Option<(&StoredAttribute, &[u8])> {
        let attribute = self.attributes.get(local)?;
        let position_count = usize::from(
            self.attributes
                .first()
                .is_some_and(|attribute| attribute.semantic == StoredAttributeSemantic::Position),
        );
        if local < position_count {
            return Some((attribute, &[]));
        }
        let names = &self.names[usize::from(local - position_count >= self.primary_count)];
        Some((attribute, names))
    }

    pub(in crate::canonical_scene::store) fn topology_payload(
        &self,
    ) -> Option<&StoredTopologyPayload> {
        self.topology.as_ref()
    }

    pub(in crate::canonical_scene::store) fn indices(&self) -> Option<&[u32]> {
        let topology = self.topology_payload()?;
        topology.indices?.range().get(&topology.values)
    }

    pub(in crate::canonical_scene::store) fn polygon_face_sizes(&self) -> Option<&[u32]> {
        let topology = self.topology_payload()?;
        topology.polygon_boundaries?.get(&topology.values)
    }
}

impl Deref for PrimitiveFacts {
    type Target = StoredPrimitiveView;

    fn deref(&self) -> &Self::Target {
        &self.row
    }
}

pub(in crate::canonical_scene::store) fn geometry_facts(source: &GeometryStorage) -> GeometryFacts {
    let mut primitives = Vec::new();
    for row in source.primitives() {
        let mut attributes = Vec::new();
        for attribute in row.attributes() {
            attributes.push(StoredAttribute {
                source_origin: attribute.source_origin,
                semantic: attribute.semantic,
                tangent_conventions: attribute.tangent_conventions,
                domain: attribute.domain,
                lanes: attribute.lanes,
                element_count: attribute.element_count,
                payload: attribute.payload.share(),
            });
        }
        let topology = row.topology_payload().map(|owner| owner.as_ref().clone());
        primitives.push(PrimitiveFacts {
            row: row.view(),
            topology,
            payload_bits: attributes
                .iter()
                .map(|attribute| payload_bits(attribute.payload.as_ref()))
                .collect(),
            attributes,
            primary_count: row.primary().attributes().len(),
            names: [
                row.primary().names().to_vec(),
                row.secondary()
                    .map_or_else(Vec::new, |owner| owner.as_ref().names().to_vec()),
            ],
            owner_backing: row as *const StoredPrimitive as usize,
            fields_backing: row.field_backings(),
            topology_backing: row
                .topology_payload()
                .map(|owner| std::ptr::from_ref(owner.as_ref()) as usize),
            secondary_backing: row
                .secondary()
                .map(|owner| std::ptr::from_ref(owner.as_ref()) as usize),
            names_owner_backing: [
                row.primary()
                    .names_owner()
                    .map(|owner| std::ptr::from_ref(owner.as_ref()) as usize),
                row.secondary()
                    .and_then(|owner| owner.as_ref().names_owner())
                    .map(|owner| std::ptr::from_ref(owner.as_ref()) as usize),
            ],
        });
    }
    GeometryFacts {
        logical_meshes: source.logical_meshes().to_vec(),
        primitives,
        mesh_instances: source.mesh_instances().to_vec(),
        names: source.names().to_vec(),
        topologies: source.primitives().topologies(),
        directory_backing: [
            source.logical_meshes().as_ptr() as usize,
            source.mesh_instances().as_ptr() as usize,
            source.names().as_ptr() as usize,
        ],
        primitives_backing: source
            .primitives()
            .get(0)
            .map_or(0, |row| std::ptr::from_ref(row) as usize),
    }
}

fn payload_bits(payload: &StoredAttributePayload) -> [Vec<u64>; 3] {
    use StoredAttributePayload as P;
    match payload {
        P::DenseF32(values) => [
            values
                .iter()
                .map(|value| u64::from(value.to_bits()))
                .collect(),
            Vec::new(),
            Vec::new(),
        ],
        P::DenseF64(values) => [
            values.iter().map(|value| value.to_bits()).collect(),
            Vec::new(),
            Vec::new(),
        ],
        P::DenseU32(values) => [
            values.iter().copied().map(u64::from).collect(),
            Vec::new(),
            Vec::new(),
        ],
        P::DenseI32(values) => [
            values
                .iter()
                .map(|&value| u64::from(value as u32))
                .collect(),
            Vec::new(),
            Vec::new(),
        ],
        P::SparseF32 {
            indices,
            values,
            default,
        } => [
            indices.iter().copied().map(u64::from).collect(),
            values
                .iter()
                .map(|value| u64::from(value.to_bits()))
                .collect(),
            default
                .iter()
                .map(|value| u64::from(value.to_bits()))
                .collect(),
        ],
        P::SparseF64 {
            indices,
            values,
            default,
        } => [
            indices.iter().copied().map(u64::from).collect(),
            values.iter().map(|value| value.to_bits()).collect(),
            default.iter().map(|value| value.to_bits()).collect(),
        ],
        P::SparseU32 {
            indices,
            values,
            default,
        } => [
            indices.iter().copied().map(u64::from).collect(),
            values.iter().copied().map(u64::from).collect(),
            default.iter().copied().map(u64::from).collect(),
        ],
        P::SparseI32 {
            indices,
            values,
            default,
        } => [
            indices.iter().copied().map(u64::from).collect(),
            values
                .iter()
                .map(|&value| u64::from(value as u32))
                .collect(),
            default
                .iter()
                .map(|&value| u64::from(value as u32))
                .collect(),
        ],
    }
}

pub(in crate::canonical_scene::store) struct GeometryFixture {
    pub(in crate::canonical_scene::store) data: GeometryStorage,
}

pub(in crate::canonical_scene::store) struct GeometryFixtureData {
    pub(in crate::canonical_scene::store) logical_meshes: Vec<StoredLogicalMesh>,
    pub(in crate::canonical_scene::store) primitives: Vec<StoredPrimitive>,
    pub(in crate::canonical_scene::store) mesh_instances: Vec<StoredMeshInstance>,
    pub(in crate::canonical_scene::store) names: Vec<u8>,
}

impl Deref for GeometryFixture {
    type Target = GeometryStorage;

    fn deref(&self) -> &Self::Target {
        &self.data
    }
}

pub(in crate::canonical_scene::store) fn f64_bits(geometry: &GeometryStorage) -> Vec<u64> {
    let mut bits = Vec::new();
    for attribute in geometry
        .primitives()
        .iter()
        .flat_map(StoredPrimitive::attributes)
    {
        match attribute.payload.as_ref() {
            StoredAttributePayload::DenseF64(values) => {
                bits.extend(values.iter().map(|value| value.to_bits()));
            }
            StoredAttributePayload::SparseF64 {
                values, default, ..
            } => {
                bits.extend(
                    values
                        .iter()
                        .chain(default.iter())
                        .map(|value| value.to_bits()),
                );
            }
            _ => {}
        }
    }
    bits
}

/// Completed unique fields move into one pending directory and primitive-table output.
pub(in crate::canonical_scene::store) struct GeometryFixtures {
    operation: FixtureOperation,
}

impl GeometryFixtures {
    pub(in crate::canonical_scene::store) fn new() -> Self {
        Self {
            operation: fixture_operation(),
        }
    }

    pub(in crate::canonical_scene::store) fn field(
        &mut self,
        source: StoredAttributePayload,
    ) -> SharedOutputStorage<StoredAttributePayload> {
        use StoredAttributePayload as P;
        let zero = capacity::<u8>(0).unwrap();
        let plans = match &source {
            P::DenseF32(v) => [capacity::<f32>(v.len() as u64).unwrap(), zero, zero],
            P::DenseF64(v) => [capacity::<f64>(v.len() as u64).unwrap(), zero, zero],
            P::DenseU32(v) => [capacity::<u32>(v.len() as u64).unwrap(), zero, zero],
            P::DenseI32(v) => [capacity::<i32>(v.len() as u64).unwrap(), zero, zero],
            P::SparseF32 {
                indices,
                values,
                default,
            } => [
                capacity::<u32>(indices.len() as u64).unwrap(),
                capacity::<f32>(values.len() as u64).unwrap(),
                capacity::<f32>(default.len() as u64).unwrap(),
            ],
            P::SparseF64 {
                indices,
                values,
                default,
            } => [
                capacity::<u32>(indices.len() as u64).unwrap(),
                capacity::<f64>(values.len() as u64).unwrap(),
                capacity::<f64>(default.len() as u64).unwrap(),
            ],
            P::SparseU32 {
                indices,
                values,
                default,
            } => [
                capacity::<u32>(indices.len() as u64).unwrap(),
                capacity::<u32>(values.len() as u64).unwrap(),
                capacity::<u32>(default.len() as u64).unwrap(),
            ],
            P::SparseI32 {
                indices,
                values,
                default,
            } => [
                capacity::<u32>(indices.len() as u64).unwrap(),
                capacity::<i32>(values.len() as u64).unwrap(),
                capacity::<i32>(default.len() as u64).unwrap(),
            ],
        };
        let mut operation = fixture_operation();
        let value = operation
            .with_output_execution(|execution| {
                execution.with_output_storage(|storage| {
                    storage.build_shared::<_, Infallible, 3>(plans, 0, |_| {
                        // The final copies are allocated only after their physical admission.
                        let value = match &source {
                            P::DenseF32(v) => P::DenseF32(FiniteScalarPool::fixture(v)),
                            P::DenseF64(v) => P::DenseF64(FiniteScalarPool::fixture(v)),
                            P::DenseU32(v) => P::DenseU32(v.clone()),
                            P::DenseI32(v) => P::DenseI32(v.clone()),
                            P::SparseF32 {
                                indices,
                                values,
                                default,
                            } => P::SparseF32 {
                                indices: indices.clone(),
                                values: FiniteScalarPool::fixture(values),
                                default: FiniteScalarPool::fixture(default),
                            },
                            P::SparseF64 {
                                indices,
                                values,
                                default,
                            } => P::SparseF64 {
                                indices: indices.clone(),
                                values: FiniteScalarPool::fixture(values),
                                default: FiniteScalarPool::fixture(default),
                            },
                            P::SparseU32 {
                                indices,
                                values,
                                default,
                            } => P::SparseU32 {
                                indices: indices.clone(),
                                values: values.clone(),
                                default: default.clone(),
                            },
                            P::SparseI32 {
                                indices,
                                values,
                                default,
                            } => P::SparseI32 {
                                indices: indices.clone(),
                                values: values.clone(),
                                default: default.clone(),
                            },
                        };
                        let bytes = payload_backing(&value, plans);
                        Ok((value, bytes))
                    })
                })
            })
            .unwrap();
        finish_output(operation, value)
    }

    pub(in crate::canonical_scene::store) fn topology(
        &mut self,
        vertex_count: u32,
        indices: Option<&[u32]>,
        polygon_sizes: Option<&[u32]>,
    ) -> Option<UniqueOutputStorage<StoredTopologyPayload>> {
        if indices.is_none() && polygon_sizes.is_none() {
            return None;
        }
        let count = indices.map_or(0, <[u32]>::len) + polygon_sizes.map_or(0, <[u32]>::len);
        let plan = capacity::<u32>(count as u64).unwrap();
        let mut operation = fixture_operation();
        let value = operation
            .with_output_execution(|execution| {
                execution.with_output_storage(|storage| {
                    storage.build_unique::<_, Infallible, 1>([plan], 0, |control| {
                        let mut values =
                            GeometryU32Pool::allocate::<StoreRuntimeError<Dimension>>(plan)
                                .unwrap();
                        let polygon_boundaries =
                            polygon_sizes.map(|sizes| values.append(plan, sizes, control).unwrap());
                        let indices = indices.map(|indices| {
                            values
                                .append_indices(
                                    plan,
                                    0,
                                    vertex_count,
                                    indices.iter().copied().enumerate().map(Ok),
                                    control,
                                )
                                .unwrap()
                        });
                        let bytes = finish::<u32, Infallible>(&values, plan).unwrap();
                        Ok((
                            StoredTopologyPayload {
                                values,
                                indices,
                                polygon_boundaries,
                            },
                            bytes,
                        ))
                    })
                })
            })
            .unwrap();
        Some(finish_output(operation, value))
    }

    pub(in crate::canonical_scene::store) fn primitive(
        &mut self,
        row: StoredPrimitiveView,
        indices: Option<&[u32]>,
        polygon_sizes: Option<&[u32]>,
        mut attributes: Vec<StoredAttribute>,
        names: Vec<u8>,
    ) -> StoredPrimitive {
        let topology = self.topology(row.vertex_count, indices, polygon_sizes);
        let position = attributes
            .first()
            .is_some_and(|attribute| attribute.semantic == StoredAttributeSemantic::Position)
            .then(|| attributes.remove(0));
        let primary_count = attributes
            .iter()
            .take_while(|attribute| {
                matches!(
                    attribute.semantic,
                    StoredAttributeSemantic::Normal | StoredAttributeSemantic::Tangent
                )
            })
            .count();
        let mut secondary_attributes = attributes.split_off(primary_count);
        let primary_names = self.attribute_names(&mut attributes, &names);
        let secondary_names = self.attribute_names(&mut secondary_attributes, &names);
        let secondary = if secondary_attributes.is_empty() {
            None
        } else {
            let count = secondary_attributes.len() as u64;
            let plan = capacity::<StoredAttribute>(count).unwrap();
            let mut operation = fixture_operation();
            let value = operation
                .with_output_execution(|execution| {
                    execution.with_output_storage(|storage| {
                        storage.build_unique::<_, Infallible, 1>([plan], 0, |control| {
                            let mut retained =
                                allocate::<_, StoreRuntimeError<Dimension>>(plan).unwrap();
                            for attribute in secondary_attributes {
                                push(&mut retained, plan, attribute, control).unwrap();
                            }
                            let bytes = finish::<_, Infallible>(&retained, plan).unwrap();
                            Ok((StoredAttributeBlock::new(retained, secondary_names), bytes))
                        })
                    })
                })
                .unwrap();
            Some(finish_output(operation, value))
        };
        // The primary input is copied into admitted backing by storage(), like the input rows.
        StoredPrimitive::new::<Infallible>(
            row,
            topology,
            position,
            StoredAttributeBlock::new(attributes, primary_names),
            secondary,
        )
        .unwrap()
    }

    fn attribute_names(
        &mut self,
        attributes: &mut [StoredAttribute],
        source: &[u8],
    ) -> Option<UniqueOutputStorage<Vec<u8>>> {
        let count = attributes
            .iter_mut()
            .flat_map(attribute_text_ranges)
            .flatten()
            .try_fold(0_usize, |count, range| count.checked_add(range.0.len()))
            .unwrap();
        if count == 0 {
            for range in attributes
                .iter_mut()
                .flat_map(attribute_text_ranges)
                .flatten()
            {
                *range = TextRange(TableRange::new(0, 0));
            }
            return None;
        }
        let plan = capacity::<u8>(count as u64).unwrap();
        let mut operation = fixture_operation();
        let value = operation
            .with_output_execution(|execution| {
                execution.with_output_storage(|storage| {
                    storage.build_unique::<_, Infallible, 1>([plan], 0, |control| {
                        let mut retained =
                            allocate::<_, StoreRuntimeError<Dimension>>(plan).unwrap();
                        for range in attributes
                            .iter_mut()
                            .flat_map(attribute_text_ranges)
                            .flatten()
                        {
                            let bytes = range.0.get(source).unwrap();
                            *range =
                                TextRange(append(&mut retained, plan, bytes, control).unwrap());
                        }
                        let bytes = finish::<_, Infallible>(&retained, plan).unwrap();
                        Ok((retained, bytes))
                    })
                })
            })
            .unwrap();
        Some(finish_output(operation, value))
    }

    pub(in crate::canonical_scene::store) fn storage(
        &mut self,
        data: GeometryFixtureData,
    ) -> StoreBuiltOutput<GeometryStorage> {
        self.operation
            .with_output_execution(|execution| {
                execution.with_output_storage(|storage| {
                    let directory_plans = [
                        capacity::<StoredLogicalMesh>(data.logical_meshes.len() as u64).unwrap(),
                        capacity::<StoredMeshInstance>(data.mesh_instances.len() as u64).unwrap(),
                        capacity::<u8>(data.names.len() as u64).unwrap(),
                    ];
                    let directory = storage
                        .build_inline::<_, Infallible, 3>(directory_plans, 0, |_| {
                            let mut directory = GeometryDirectory {
                                logical_meshes: allocate::<_, Infallible>(directory_plans[0])
                                    .unwrap(),
                                mesh_instances: allocate::<_, Infallible>(directory_plans[1])
                                    .unwrap(),
                                names: allocate::<_, Infallible>(directory_plans[2]).unwrap(),
                            };
                            directory.logical_meshes.extend(data.logical_meshes);
                            directory.mesh_instances.extend(data.mesh_instances);
                            directory.names.extend(data.names);
                            let bytes = backing_bytes::<Infallible, 3>([
                                finish::<_, Infallible>(
                                    &directory.logical_meshes,
                                    directory_plans[0],
                                )
                                .unwrap(),
                                finish::<_, Infallible>(
                                    &directory.mesh_instances,
                                    directory_plans[1],
                                )
                                .unwrap(),
                                finish::<_, Infallible>(&directory.names, directory_plans[2])
                                    .unwrap(),
                            ])
                            .unwrap();
                            Ok((directory, bytes))
                        })
                        .unwrap();
                    let row_plan =
                        capacity::<StoredPrimitive>(data.primitives.len() as u64).unwrap();
                    let mut stats = PrimitiveTableStats::default();
                    let rows = storage
                        .build_inline_prepared::<_, _, Infallible, 1>(
                            [row_plan],
                            0,
                            |storage| {
                                let mut rows = PrimitiveTableBuilder::allocate::<
                                    StoreRuntimeError<Dimension>,
                                >(row_plan)
                                .unwrap();
                                for source in data.primitives {
                                    let (row, topology, position, primary, secondary) =
                                        source.into_parts();
                                    let (source_attributes, names) = primary.into_parts();
                                    let plan =
                                        capacity::<StoredAttribute>(source_attributes.len() as u64)
                                            .unwrap();
                                    let primitive = storage
                                        .build_inline_prepared::<_, _, Infallible, 1>(
                                            [plan],
                                            0,
                                            |storage| {
                                                let mut attributes =
                                                    allocate::<_, StoreRuntimeError<Dimension>>(
                                                        plan,
                                                    )
                                                    .unwrap();
                                                for attribute in source_attributes {
                                                    push(
                                                        &mut attributes,
                                                        plan,
                                                        attribute,
                                                        storage.execution(),
                                                    )
                                                    .unwrap();
                                                }
                                                let bytes =
                                                    finish::<_, Infallible>(&attributes, plan)
                                                        .unwrap();
                                                let primitive = StoredPrimitive::new::<Infallible>(
                                                    row,
                                                    topology,
                                                    position,
                                                    StoredAttributeBlock::new(attributes, names),
                                                    secondary,
                                                )
                                                .unwrap();
                                                Ok((primitive, bytes))
                                            },
                                            |prepared, _| Ok(prepared),
                                        )
                                        .unwrap();
                                    rows.push(primitive, row_plan, storage.execution()).unwrap();
                                }
                                let (rows, actual_stats, bytes) =
                                    rows.finish::<Infallible>(row_plan).unwrap();
                                stats = actual_stats;
                                Ok((rows, bytes))
                            },
                            |prepared, _| Ok(prepared),
                        )
                        .unwrap();
                    Ok::<_, StoreRuntimeError<Dimension>>(GeometryStorage {
                        directory,
                        primitives: PrimitiveTable::new(rows, stats),
                    })
                })
            })
            .unwrap()
    }

    pub(in crate::canonical_scene::store) fn finish(
        mut self,
        data: GeometryFixtureData,
    ) -> GeometryFixture {
        let data = self.storage(data);
        let data = finish_output(self.operation, data);
        GeometryFixture { data }
    }

    pub(in crate::canonical_scene::store) fn finish_value(
        mut self,
        value: StoredPrimitive,
    ) -> StoredPrimitive {
        let value = self
            .operation
            .with_output_execution(|execution| {
                execution.with_output_storage(|_| Ok::<_, StoreRuntimeError<Dimension>>(value))
            })
            .unwrap();
        finish_output(self.operation, value)
    }
}

fn attribute_text_ranges(attribute: &mut StoredAttribute) -> [Option<&mut TextRange>; 3] {
    let semantic = match &mut attribute.semantic {
        StoredAttributeSemantic::Custom(name) => Some(name),
        _ => None,
    };
    let (basis, encoding) = match &mut attribute.tangent_conventions {
        Some(conventions) => (
            match &mut conventions.basis {
                StoredTangentBasis::Namespaced { name, .. } => Some(name),
                _ => None,
            },
            match &mut conventions.encoding {
                StoredTangentEncoding::Namespaced { name, .. } => Some(name),
                _ => None,
            },
        ),
        None => (None, None),
    };
    [semantic, basis, encoding]
}

fn payload_backing(value: &StoredAttributePayload, plans: [CapacityPlan; 3]) -> u64 {
    use StoredAttributePayload as P;
    match value {
        P::DenseF32(v) => v.finish::<Infallible>(plans[0]).unwrap(),
        P::DenseF64(v) => v.finish::<Infallible>(plans[0]).unwrap(),
        P::DenseU32(v) => finish::<_, Infallible>(v, plans[0]).unwrap(),
        P::DenseI32(v) => finish::<_, Infallible>(v, plans[0]).unwrap(),
        P::SparseF32 {
            indices,
            values,
            default,
        } => backing_bytes::<Infallible, 3>([
            finish::<_, Infallible>(indices, plans[0]).unwrap(),
            values.finish::<Infallible>(plans[1]).unwrap(),
            default.finish::<Infallible>(plans[2]).unwrap(),
        ])
        .unwrap(),
        P::SparseF64 {
            indices,
            values,
            default,
        } => backing_bytes::<Infallible, 3>([
            finish::<_, Infallible>(indices, plans[0]).unwrap(),
            values.finish::<Infallible>(plans[1]).unwrap(),
            default.finish::<Infallible>(plans[2]).unwrap(),
        ])
        .unwrap(),
        P::SparseU32 {
            indices,
            values,
            default,
        } => backing_bytes::<Infallible, 3>([
            finish::<_, Infallible>(indices, plans[0]).unwrap(),
            finish::<_, Infallible>(values, plans[1]).unwrap(),
            finish::<_, Infallible>(default, plans[2]).unwrap(),
        ])
        .unwrap(),
        P::SparseI32 {
            indices,
            values,
            default,
        } => backing_bytes::<Infallible, 3>([
            finish::<_, Infallible>(indices, plans[0]).unwrap(),
            finish::<_, Infallible>(values, plans[1]).unwrap(),
            finish::<_, Infallible>(default, plans[2]).unwrap(),
        ])
        .unwrap(),
    }
}
