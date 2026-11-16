//! Physical owners for private semantic fixtures. Budget and cancellation tests use real writers.

use std::convert::Infallible;
use std::ops::Deref;

use baozi_operation::__retained_store_integration::authority::{
    DirectStoreOperation, SharedOutputStorage, StoreBuiltOutput, StoreExecutionPolicy,
};
use baozi_operation::{
    CapacityPlan, DimensionPolicy, FinalProgress, LedgerLimits, OperationControl, StoreRuntimeError,
};

use super::super::build::{allocate, append, backing_bytes, capacity, finish, push};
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
    operation: FixtureOperation,
    source: GeometryStorage,
    changes: StoreBuiltOutput<GeometryChanges>,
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
    topology: Option<SharedOutputStorage<StoredTopologyPayload>>,
    attributes: Vec<StoredAttribute>,
    primary_count: usize,
    names: [Vec<u8>; 2],
    pub(in crate::canonical_scene::store) owner_backing: usize,
    pub(in crate::canonical_scene::store) fields_backing: [usize; 4],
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
        let names = &self.names[usize::from(local >= self.primary_count)];
        Some((attribute, names))
    }

    pub(in crate::canonical_scene::store) fn topology_payload(
        &self,
    ) -> Option<&SharedOutputStorage<StoredTopologyPayload>> {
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
    let facts = operation
        .with_output_execution(|execution| {
            execution.with_output_storage(|storage| {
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
                            payload: storage.share_storage(&attribute.payload)?,
                        });
                    }
                    let topology = row
                        .topology_payload()
                        .map(|owner| storage.share_storage(owner))
                        .transpose()?;
                    primitives.push(PrimitiveFacts {
                        row: row.view(),
                        topology,
                        attributes,
                        primary_count: row.primary().attributes().len(),
                        names: [
                            row.primary().names().to_vec(),
                            row.secondary()
                                .map_or_else(Vec::new, |owner| owner.as_ref().names().to_vec()),
                        ],
                        owner_backing: row as *const StoredPrimitive as usize,
                        fields_backing: row.field_backings(),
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
        })
        .unwrap();
    finish_output(operation, facts)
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

/// Completed source fields are shared into one pending directory and primitive-table output.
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
                    storage.build_shared::<_, Infallible, 3>(plans, 0, 0, |_| {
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
    ) -> Option<SharedOutputStorage<StoredTopologyPayload>> {
        if indices.is_none() && polygon_sizes.is_none() {
            return None;
        }
        let count = indices.map_or(0, <[u32]>::len) + polygon_sizes.map_or(0, <[u32]>::len);
        let plan = capacity::<u32>(count as u64).unwrap();
        let mut operation = fixture_operation();
        let value = operation
            .with_output_execution(|execution| {
                execution.with_output_storage(|storage| {
                    storage.build_shared::<_, Infallible, 1>([plan], count as u64, 0, |control| {
                        let mut values =
                            GeometryU32Pool::allocate::<StoreRuntimeError<Dimension>>(plan)
                                .unwrap();
                        let polygon_boundaries =
                            polygon_sizes.map(|sizes| values.append(plan, sizes, control).unwrap());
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
        let primary_count = attributes
            .iter()
            .take_while(|attribute| {
                matches!(
                    attribute.semantic,
                    StoredAttributeSemantic::Position
                        | StoredAttributeSemantic::Normal
                        | StoredAttributeSemantic::Tangent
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
                        storage.build_shared::<_, Infallible, 1>([plan], count, 0, |control| {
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
            StoredAttributeBlock::new(attributes, primary_names),
            secondary,
        )
        .unwrap()
    }

    fn attribute_names(
        &mut self,
        attributes: &mut [StoredAttribute],
        source: &[u8],
    ) -> Option<SharedOutputStorage<Vec<u8>>> {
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
                    storage.build_shared::<_, Infallible, 1>([plan], count as u64, 0, |control| {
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
                        .build_inline::<_, Infallible, 3>(directory_plans, 0, 0, |_| {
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
                    let row_plan = capacity::<SharedOutputStorage<StoredPrimitive>>(
                        data.primitives.len() as u64,
                    )
                    .unwrap();
                    let mut stats = PrimitiveTableStats::default();
                    let rows = storage
                        .build_inline_prepared::<_, _, Infallible, 1>(
                            [row_plan],
                            0,
                            0,
                            |storage| {
                                let mut rows = PrimitiveTableBuilder::allocate::<
                                    StoreRuntimeError<Dimension>,
                                >(row_plan)
                                .unwrap();
                                for source in data.primitives {
                                    let plan = capacity::<StoredAttribute>(
                                        source.primary().attributes().len() as u64,
                                    )
                                    .unwrap();
                                    let primitive = storage
                                        .build_shared_prepared::<_, _, Infallible, 1>(
                                            [plan],
                                            0,
                                            0,
                                            |storage| {
                                                let mut attributes =
                                                    allocate::<_, StoreRuntimeError<Dimension>>(
                                                        plan,
                                                    )
                                                    .unwrap();
                                                for attribute in source.primary().attributes() {
                                                    let payload = storage
                                                        .share_storage(&attribute.payload)?;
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
                                                        storage.execution(),
                                                    )
                                                    .unwrap();
                                                }
                                                let names = source
                                                    .primary()
                                                    .names_owner()
                                                    .map(|owner| storage.share_storage(owner))
                                                    .transpose()?;
                                                let secondary = source
                                                    .secondary()
                                                    .map(|owner| storage.share_storage(owner))
                                                    .transpose()?;
                                                let topology = source
                                                    .topology_payload()
                                                    .map(|owner| storage.share_storage(owner))
                                                    .transpose()?;
                                                let bytes =
                                                    finish::<_, Infallible>(&attributes, plan)
                                                        .unwrap();
                                                let primitive = StoredPrimitive::new::<Infallible>(
                                                    source.view(),
                                                    topology,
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
