//! Physical owners for private semantic fixtures. Budget and cancellation tests use real writers.

use std::convert::Infallible;
use std::ops::Deref;

use baozi_operation::__retained_store_integration::authority::{
    DirectStoreOperation, SharedRetainedStorage, StoreExecutionPolicy,
};
use baozi_operation::{
    CapacityPlan, DimensionPolicy, FinalProgress, LedgerLimits, OperationControl, StoreRuntimeError,
};

use super::super::build::{allocate, append, backing_bytes, capacity, finish, push};
use super::super::finite::FiniteScalarPool;
use super::super::indices::{GeometryU32Pool, StoredPrimitive, StoredTopologyPayload};
use super::super::{
    GeometryChanges, GeometryDirectory, GeometryStorage, StoredAttribute, StoredAttributePayload,
    StoredLogicalMesh, StoredMeshInstance, StoredPrimitiveView,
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

fn limits() -> LedgerLimits<Dimension> {
    LedgerLimits::new(
        u64::MAX,
        [
            (
                Dimension::Work,
                DimensionPolicy::counter(u64::MAX, u64::MAX),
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
    DirectStoreOperation::try_new(control, limits(), policy()).unwrap()
}

pub(in crate::canonical_scene::store) fn finish_output<T>(
    mut operation: FixtureOperation,
    value: T,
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
    value
}

pub(in crate::canonical_scene::store) fn finish_geometry_edit(
    operation: FixtureOperation,
    source: GeometryStorage,
    changes: GeometryChanges,
) -> GeometryStorage {
    let changes = finish_output(operation, changes);
    apply_geometry_changes(source, changes)
}

pub(in crate::canonical_scene::store) fn apply_geometry_changes(
    mut source: GeometryStorage,
    changes: GeometryChanges,
) -> GeometryStorage {
    drop(changes.commit(&mut source));
    source
}

/// Assertion facts and real payload aliases, without retaining or rebuilding a domain owner.
pub(in crate::canonical_scene::store) struct GeometryFacts {
    logical_meshes: Vec<StoredLogicalMesh>,
    primitives: Vec<PrimitiveFacts>,
    mesh_instances: Vec<StoredMeshInstance>,
    names: Vec<u8>,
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
}

/// Assertion facts preserve descriptor values without rebuilding their physical owner.
pub(in crate::canonical_scene::store) struct PrimitiveFacts {
    row: StoredPrimitiveView,
    topology: Option<SharedRetainedStorage<StoredTopologyPayload>>,
    attributes: Vec<StoredAttribute>,
    names: Vec<u8>,
    pub(in crate::canonical_scene::store) owner_backing: usize,
    pub(in crate::canonical_scene::store) fields_backing: [usize; 2],
}

impl PrimitiveFacts {
    pub(in crate::canonical_scene::store) fn attributes(&self) -> &[StoredAttribute] {
        &self.attributes
    }

    pub(in crate::canonical_scene::store) fn names(&self) -> &[u8] {
        &self.names
    }

    pub(in crate::canonical_scene::store) fn topology_payload(
        &self,
    ) -> Option<&SharedRetainedStorage<StoredTopologyPayload>> {
        self.topology.as_ref()
    }

    pub(in crate::canonical_scene::store) fn indices(&self) -> Option<&[u32]> {
        let topology = self.topology_payload()?.as_ref();
        topology.indices?.range().get(&topology.values)
    }

    pub(in crate::canonical_scene::store) fn polygon_face_sizes(&self) -> Option<&[u32]> {
        let topology = self.topology_payload()?.as_ref();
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
    let mut operation = fixture_operation();
    operation
        .with_output_execution(|execution| {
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
                        payload: execution.try_share_storage(&attribute.payload)?,
                    });
                }
                let topology = row
                    .topology_payload()
                    .map(|owner| execution.try_share_storage(owner))
                    .transpose()?;
                primitives.push(PrimitiveFacts {
                    row: row.view(),
                    topology,
                    attributes,
                    names: row.names().to_vec(),
                    owner_backing: row as *const StoredPrimitive as usize,
                    fields_backing: [
                        row.attributes().as_ptr() as usize,
                        row.names().as_ptr() as usize,
                    ],
                });
            }
            Ok::<_, StoreRuntimeError<Dimension>>(GeometryFacts {
                logical_meshes: source.logical_meshes().to_vec(),
                primitives,
                mesh_instances: source.mesh_instances().to_vec(),
                names: source.names().to_vec(),
                directory_backing: [
                    source.logical_meshes().as_ptr() as usize,
                    source.mesh_instances().as_ptr() as usize,
                    source.names().as_ptr() as usize,
                ],
                primitives_backing: source
                    .primitives()
                    .owner(0)
                    .map_or(0, |owner| owner as *const _ as usize),
            })
        })
        .unwrap()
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
    ) -> SharedRetainedStorage<StoredAttributePayload> {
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
        self.operation
            .with_output_execution(|execution| {
                execution.try_retain_storage::<_, Infallible, 3>(plans, 0, 0, |_| {
                    // The retained copies are allocated only after their physical admission.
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
            .unwrap()
    }

    pub(in crate::canonical_scene::store) fn topology(
        &mut self,
        vertex_count: u32,
        indices: Option<&[u32]>,
        polygon_sizes: Option<&[u32]>,
    ) -> Option<SharedRetainedStorage<StoredTopologyPayload>> {
        if indices.is_none() && polygon_sizes.is_none() {
            return None;
        }
        let count = indices.map_or(0, <[u32]>::len) + polygon_sizes.map_or(0, <[u32]>::len);
        let plan = capacity::<u32>(count as u64).unwrap();
        Some(
            self.operation
                .with_output_execution(|execution| {
                    execution.try_retain_storage::<_, Infallible, 1>(
                        [plan],
                        count as u64,
                        0,
                        |control| {
                            let mut values =
                                GeometryU32Pool::allocate::<StoreRuntimeError<Dimension>>(plan)
                                    .unwrap();
                            let polygon_boundaries = polygon_sizes
                                .map(|sizes| values.append(plan, sizes, control).unwrap());
                            let indices = indices.map(|indices| {
                                values
                                    .append_indices(
                                        plan,
                                        vertex_count,
                                        indices.iter().copied().map(Ok),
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
                        },
                    )
                })
                .unwrap(),
        )
    }

    pub(in crate::canonical_scene::store) fn primitive(
        &mut self,
        row: StoredPrimitiveView,
        indices: Option<&[u32]>,
        polygon_sizes: Option<&[u32]>,
        attributes: Vec<StoredAttribute>,
        names: Vec<u8>,
    ) -> StoredPrimitive {
        let topology = self.topology(row.vertex_count, indices, polygon_sizes);
        let names = if names.is_empty() {
            None
        } else {
            let plan = capacity::<u8>(names.len() as u64).unwrap();
            Some(
                self.operation
                    .with_output_execution(|execution| {
                        execution.try_retain_storage::<_, Infallible, 1>(
                            [plan],
                            names.len() as u64,
                            0,
                            |control| {
                                let mut retained =
                                    allocate::<_, StoreRuntimeError<Dimension>>(plan).unwrap();
                                append(&mut retained, plan, &names, control).unwrap();
                                let bytes = finish::<_, Infallible>(&retained, plan).unwrap();
                                Ok((retained, bytes))
                            },
                        )
                    })
                    .unwrap(),
            )
        };
        StoredPrimitive::new::<Infallible>(row, topology, attributes, names).unwrap()
    }

    pub(in crate::canonical_scene::store) fn storage(
        &mut self,
        data: GeometryFixtureData,
    ) -> GeometryStorage {
        let directory_plans = [
            capacity::<StoredLogicalMesh>(data.logical_meshes.len() as u64).unwrap(),
            capacity::<StoredMeshInstance>(data.mesh_instances.len() as u64).unwrap(),
            capacity::<u8>(data.names.len() as u64).unwrap(),
        ];
        let directory = self
            .operation
            .with_output_execution(|execution| {
                execution.try_retain_inline_storage::<_, Infallible, 3>(
                    directory_plans,
                    0,
                    0,
                    |_| {
                        let mut directory = GeometryDirectory {
                            logical_meshes: allocate::<_, Infallible>(directory_plans[0]).unwrap(),
                            mesh_instances: allocate::<_, Infallible>(directory_plans[1]).unwrap(),
                            names: allocate::<_, Infallible>(directory_plans[2]).unwrap(),
                        };
                        directory.logical_meshes.extend(data.logical_meshes);
                        directory.mesh_instances.extend(data.mesh_instances);
                        directory.names.extend(data.names);
                        let bytes = backing_bytes::<Infallible, 3>([
                            finish::<_, Infallible>(&directory.logical_meshes, directory_plans[0])
                                .unwrap(),
                            finish::<_, Infallible>(&directory.mesh_instances, directory_plans[1])
                                .unwrap(),
                            finish::<_, Infallible>(&directory.names, directory_plans[2]).unwrap(),
                        ])
                        .unwrap();
                        Ok((directory, bytes))
                    },
                )
            })
            .unwrap();
        let row_plan =
            capacity::<SharedRetainedStorage<StoredPrimitive>>(data.primitives.len() as u64)
                .unwrap();
        let mut stats = PrimitiveTableStats::default();
        let rows = self
            .operation
            .with_output_execution(|execution| {
                execution.try_retain_inline_storage_prepared::<_, _, Infallible, 1>(
                    [row_plan],
                    0,
                    0,
                    |execution| {
                        let mut rows = PrimitiveTableBuilder::allocate::<
                            StoreRuntimeError<Dimension>,
                        >(row_plan)
                        .unwrap();
                        for source in data.primitives {
                            let plan =
                                capacity::<StoredAttribute>(source.attributes().len() as u64)
                                    .unwrap();
                            let primitive = execution
                                .try_retain_storage_prepared::<_, _, Infallible, 1>(
                                    [plan],
                                    0,
                                    0,
                                    |execution| {
                                        let mut attributes =
                                            allocate::<_, StoreRuntimeError<Dimension>>(plan)
                                                .unwrap();
                                        for attribute in source.attributes() {
                                            let payload =
                                                execution.try_share_storage(&attribute.payload)?;
                                            push(
                                                &mut attributes,
                                                plan,
                                                StoredAttribute {
                                                    semantic: attribute.semantic,
                                                    tangent_conventions: attribute
                                                        .tangent_conventions,
                                                    source_origin: attribute.source_origin,
                                                    domain: attribute.domain,
                                                    lanes: attribute.lanes,
                                                    element_count: attribute.element_count,
                                                    payload,
                                                },
                                                execution,
                                            )
                                            .unwrap();
                                        }
                                        let names = source
                                            .names_owner()
                                            .map(|owner| execution.try_share_storage(owner))
                                            .transpose()?;
                                        let topology = source
                                            .topology_payload()
                                            .map(|owner| execution.try_share_storage(owner))
                                            .transpose()?;
                                        let bytes =
                                            finish::<_, Infallible>(&attributes, plan).unwrap();
                                        let primitive = StoredPrimitive::new::<Infallible>(
                                            source.view(),
                                            topology,
                                            attributes,
                                            names,
                                        )
                                        .unwrap();
                                        Ok((primitive, bytes))
                                    },
                                    |prepared, _| Ok(prepared),
                                )
                                .unwrap();
                            rows.push(primitive, row_plan, execution).unwrap();
                        }
                        let (rows, actual_stats, bytes) =
                            rows.finish::<Infallible>(row_plan).unwrap();
                        stats = actual_stats;
                        Ok((rows, bytes))
                    },
                    |prepared, _| Ok(prepared),
                )
            })
            .unwrap();
        GeometryStorage {
            directory,
            primitives: PrimitiveTable::new(rows, stats),
        }
    }

    pub(in crate::canonical_scene::store) fn finish(
        mut self,
        data: GeometryFixtureData,
    ) -> GeometryFixture {
        let data = self.storage(data);
        let data = finish_output(self.operation, data);
        GeometryFixture { data }
    }

    pub(in crate::canonical_scene::store) fn finish_value<T>(self, value: T) -> T {
        finish_output(self.operation, value)
    }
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
