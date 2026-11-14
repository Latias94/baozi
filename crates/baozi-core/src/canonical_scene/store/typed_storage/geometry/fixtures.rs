//! Physical owners for private semantic fixtures. Budget and cancellation tests use real writers.

use std::convert::Infallible;
use std::ops::Deref;

use baozi_operation::__retained_store_integration::authority::{
    DirectStoreOperation, SharedRetainedStorage, StoreExecutionPolicy, StoreOutputLineage,
};
use baozi_operation::{
    CapacityPlan, DimensionPolicy, FinalProgress, LedgerLimits, OperationControl,
    PhysicalStorageAccountFactory, PhysicalStorageAccountFactoryLimits,
    PhysicalStorageAccountLimits, StoreRuntimeError,
};

use super::super::build::{allocate, backing_totals, capacity, finish};
use super::super::finite::FiniteScalarPool;
use super::super::indices::{GeometryU32Pool, StoredPrimitive, StoredTopologyPayload};
use super::super::{
    GeometryDirectory, GeometryFields, GeometryStorage, StoredAttribute, StoredAttributePayload,
    StoredLogicalMesh, StoredMeshInstance, StoredPrimitiveView,
};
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
    let factory = PhysicalStorageAccountFactory::try_new(
        PhysicalStorageAccountFactoryLimits::new(u64::MAX, 1).unwrap(),
    )
    .unwrap();
    let account = factory
        .try_create_account(PhysicalStorageAccountLimits::new(u64::MAX, u64::MAX).unwrap())
        .unwrap();
    DirectStoreOperation::try_new(OperationControl::default(), limits(), account, policy()).unwrap()
}

pub(in crate::canonical_scene::store) fn derived(source: &StoreOutputLineage) -> FixtureOperation {
    derived_with_control(source, OperationControl::default())
}

pub(in crate::canonical_scene::store) fn derived_with_control(
    source: &StoreOutputLineage,
    control: OperationControl<SceneConstructionPhase, SceneConstructionUnit>,
) -> FixtureOperation {
    DirectStoreOperation::try_new_derived(control, limits(), source, policy()).unwrap()
}

pub(in crate::canonical_scene::store) fn finish_output<T>(
    mut operation: FixtureOperation,
    value: T,
) -> (T, StoreOutputLineage) {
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
    let (value, (), lineage) = finished.output.expect("valid fixture storage publishes");
    (value, lineage)
}

pub(in crate::canonical_scene::store) struct GeometryFixture {
    pub(in crate::canonical_scene::store) data: GeometryStorage,
    pub(in crate::canonical_scene::store) lineage: StoreOutputLineage,
}

pub(in crate::canonical_scene::store) struct GeometryFixtureData {
    pub(in crate::canonical_scene::store) logical_meshes: Vec<StoredLogicalMesh>,
    pub(in crate::canonical_scene::store) primitives: super::PrimitiveTable,
    pub(in crate::canonical_scene::store) attributes: Vec<StoredAttribute>,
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
    for attribute in geometry.attributes() {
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
                    let (bytes, allocations) = payload_backing(&value, plans);
                    Ok((value, bytes, allocations))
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
                            let (bytes, allocations) =
                                finish::<u32, Infallible>(&values, plan).unwrap();
                            Ok((
                                StoredTopologyPayload {
                                    values,
                                    indices,
                                    polygon_boundaries,
                                },
                                bytes,
                                allocations,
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
    ) -> StoredPrimitive {
        let topology = self.topology(row.vertex_count, indices, polygon_sizes);
        StoredPrimitive::new::<Infallible>(row, topology).unwrap()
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
                execution.try_retain_storage::<_, Infallible, 3>(directory_plans, 0, 0, |_| {
                    let mut directory = GeometryDirectory {
                        logical_meshes: allocate::<_, Infallible>(directory_plans[0]).unwrap(),
                        mesh_instances: allocate::<_, Infallible>(directory_plans[1]).unwrap(),
                        names: allocate::<_, Infallible>(directory_plans[2]).unwrap(),
                    };
                    directory.logical_meshes.extend(data.logical_meshes);
                    directory.mesh_instances.extend(data.mesh_instances);
                    directory.names.extend(data.names);
                    let (bytes, allocations) = backing_totals::<Infallible, 3>([
                        finish::<_, Infallible>(&directory.logical_meshes, directory_plans[0])
                            .unwrap(),
                        finish::<_, Infallible>(&directory.mesh_instances, directory_plans[1])
                            .unwrap(),
                        finish::<_, Infallible>(&directory.names, directory_plans[2]).unwrap(),
                    ])
                    .unwrap();
                    Ok((directory, bytes, allocations))
                })
            })
            .unwrap();
        let field_plans = [
            capacity::<StoredPrimitive>(data.primitives.len() as u64).unwrap(),
            capacity::<StoredAttribute>(data.attributes.len() as u64).unwrap(),
        ];
        let fields = self
            .operation
            .with_output_execution(|execution| {
                execution.try_retain_storage::<_, Infallible, 2>(field_plans, 0, 0, |_| {
                    let mut fields = GeometryFields {
                        primitives: super::PrimitiveTable::allocate::<Infallible>(field_plans[0])
                            .unwrap(),
                        attributes: allocate::<_, Infallible>(field_plans[1]).unwrap(),
                    };
                    for primitive in data.primitives {
                        fields.primitives.push(primitive);
                    }
                    fields.attributes.extend(data.attributes);
                    let (bytes, allocations) = backing_totals::<Infallible, 2>([
                        finish::<_, Infallible>(&fields.primitives, field_plans[0]).unwrap(),
                        finish::<_, Infallible>(&fields.attributes, field_plans[1]).unwrap(),
                    ])
                    .unwrap();
                    Ok((fields, bytes, allocations))
                })
            })
            .unwrap();
        GeometryStorage { directory, fields }
    }

    pub(in crate::canonical_scene::store) fn finish(
        mut self,
        data: GeometryFixtureData,
    ) -> GeometryFixture {
        let data = self.storage(data);
        let (data, lineage) = finish_output(self.operation, data);
        GeometryFixture { data, lineage }
    }

    pub(in crate::canonical_scene::store) fn finish_value<T>(
        self,
        value: T,
    ) -> (T, StoreOutputLineage) {
        finish_output(self.operation, value)
    }
}

fn payload_backing(value: &StoredAttributePayload, plans: [CapacityPlan; 3]) -> (u64, u64) {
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
        } => backing_totals::<Infallible, 3>([
            finish::<_, Infallible>(indices, plans[0]).unwrap(),
            values.finish::<Infallible>(plans[1]).unwrap(),
            default.finish::<Infallible>(plans[2]).unwrap(),
        ])
        .unwrap(),
        P::SparseF64 {
            indices,
            values,
            default,
        } => backing_totals::<Infallible, 3>([
            finish::<_, Infallible>(indices, plans[0]).unwrap(),
            values.finish::<Infallible>(plans[1]).unwrap(),
            default.finish::<Infallible>(plans[2]).unwrap(),
        ])
        .unwrap(),
        P::SparseU32 {
            indices,
            values,
            default,
        } => backing_totals::<Infallible, 3>([
            finish::<_, Infallible>(indices, plans[0]).unwrap(),
            finish::<_, Infallible>(values, plans[1]).unwrap(),
            finish::<_, Infallible>(default, plans[2]).unwrap(),
        ])
        .unwrap(),
        P::SparseI32 {
            indices,
            values,
            default,
        } => backing_totals::<Infallible, 3>([
            finish::<_, Infallible>(indices, plans[0]).unwrap(),
            finish::<_, Infallible>(values, plans[1]).unwrap(),
            finish::<_, Infallible>(default, plans[2]).unwrap(),
        ])
        .unwrap(),
    }
}
