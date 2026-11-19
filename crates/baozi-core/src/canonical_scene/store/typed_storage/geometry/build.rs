//! Source-bound capacity measurement and checked geometry writes.

use std::convert::Infallible;
use std::fmt::Debug;
use std::num::NonZeroU32;

use baozi_operation::__retained_store_integration::authority::{
    SharedOutputStorage, StoreOutputExecution, StoreOutputStorage, StoreOutputStorageBuildError,
    UniqueOutputStorage,
};
use baozi_operation::{
    CapacityPlan, OperationOwner, ProgressPhase, ProgressUnit, StorePlanError, StoreRuntimeError,
};

use crate::SceneValidationLimits;
use crate::attribute::{
    AttributeDomain, AttributeSemantic, AttributeSemanticKind, TangentBasisConvention,
    TangentConventions, TangentConventionsValidationError, TangentHandednessEncoding,
};
use crate::canonical_scene::store::production::CanonicalAuthoringControl;
use crate::canonical_scene::store::production::input::Presence;
use crate::canonical_scene::store::production::input::geometry::{
    GeometryAttributeAuthoring, GeometryAttributePayloadAuthoring, GeometryAuthoringBatch,
    GeometryIndicesAuthoring, GeometryPrimitiveAuthoring, GeometryTopologyAuthoring,
    GeometryValueSource,
};
use crate::entity::validate_entity_name_str;
use crate::geometry::TopologyKind;

use super::super::build::{
    BuildResult, TypedStorageBuildControl, TypedStorageBuildError, allocate, append, append_name,
    backing_bytes, capacity, finish, push,
};
use super::super::finite::{FiniteScalar, FiniteScalarPool, FiniteWriteError};
use super::super::indices::{GeometryU32Pool, StoredAttributeBlock, StoredTopologyPayload};
use super::super::{
    GeometryDirectory, GeometryStorage, StoredAttribute, StoredAttributePayload,
    StoredAttributeSemantic, StoredLogicalMesh, StoredLogicalMeshIndex, StoredMeshInstance,
    StoredNodeIndex, StoredPrimitive, StoredPrimitiveView, StoredTangentBasis,
    StoredTangentConventions, StoredTangentEncoding, TableRange, TextRange, authoring_node_index,
};
use super::error::{
    GeometryAuthoringFailure, GeometryAuthoringLimit, GeometryAuthoringSemanticError,
};
use super::{PrimitiveTable, PrimitiveTableBuilder};

const MESHES: usize = 0;
const PRIMITIVES: usize = 1;
const ATTRIBUTES: usize = 2;
const INSTANCES: usize = 3;
const NAMES: usize = 4;
const F32: usize = 5;
const F64: usize = 6;
const U32: usize = 7;
const I32: usize = 8;
const SOURCE_CHECK_SCALARS: usize = 32;
const FLOAT_WRITE_SCALARS: usize = 64;

#[cfg(test)]
mod tests;

#[derive(Debug)]
pub(in crate::canonical_scene::store) enum GeometryStorageBuildError<E> {
    Storage(TypedStorageBuildError<E>),
    Semantic(GeometryAuthoringSemanticError),
}

impl<E> From<TypedStorageBuildError<E>> for GeometryStorageBuildError<E> {
    fn from(error: TypedStorageBuildError<E>) -> Self {
        Self::Storage(error)
    }
}

impl<E> From<GeometryAuthoringSemanticError> for GeometryStorageBuildError<E> {
    fn from(error: GeometryAuthoringSemanticError) -> Self {
        Self::Semantic(error)
    }
}

type GeometryBuildResult<T, E> = Result<T, GeometryStorageBuildError<E>>;

/// Source failures remain separate from the existing checked writer's semantic/runtime causes.
#[derive(Debug)]
pub(in crate::canonical_scene::store) enum GeometryConstructionError<C, E> {
    Write(GeometryStorageBuildError<C>),
    Source(E),
}

impl<C, E> From<TypedStorageBuildError<C>> for GeometryConstructionError<C, E> {
    fn from(cause: TypedStorageBuildError<C>) -> Self {
        Self::Write(cause.into())
    }
}

impl<C, E> From<GeometryAuthoringSemanticError> for GeometryConstructionError<C, E> {
    fn from(cause: GeometryAuthoringSemanticError) -> Self {
        Self::Write(cause.into())
    }
}

impl<C, E> From<GeometryStorageBuildError<C>> for GeometryConstructionError<C, E> {
    fn from(cause: GeometryStorageBuildError<C>) -> Self {
        Self::Write(cause)
    }
}

#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) enum GeometryConstructionRejection<E> {
    Semantic(GeometryAuthoringSemanticError),
    Source(E),
}

type GeometryConstructionResult<T, C, E> = Result<T, GeometryConstructionError<C, E>>;

#[derive(Default)]
struct AttributeWriteState {
    previous_attribute: Option<usize>,
    inferred_vertices: u32,
    position: Option<StoredAttribute>,
}

struct CompletedPayloads<R> {
    payloads: Vec<SharedOutputStorage<StoredAttributePayload>>,
    // Handles and backing must be destroyed before the scratch reservation is refunded.
    reservation: R,
}

/// One exclusive input and fixed admission facts, consumed by its only build.
/// Measurement allocates no descriptor directory, payload scratch, or reservation.
#[derive(Debug)]
pub(in crate::canonical_scene::store) struct GeometryConstruction<'rows, 'input, E = Infallible> {
    input: GeometryAuthoringBatch<'rows, 'input, E>,
    source_count: usize,
    lengths: [u64; 9],
    directory_name_bytes: u64,
    relations: u64,
    semantic_cells: u64,
    completion_capacity: Option<CapacityPlan>,
    max_scratch_bytes: u64,
}

impl<'rows, 'input, E: Copy> GeometryConstruction<'rows, 'input, E> {
    #[cfg(test)]
    pub(in crate::canonical_scene::store) fn measure<C: CanonicalAuthoringControl>(
        input: GeometryAuthoringBatch<'rows, 'input, E>,
        limits: SceneValidationLimits,
        control: &mut C,
    ) -> Result<Self, GeometryAuthoringFailure<C::Error>> {
        Self::measure_with_source_count(input, 0, limits, control)
    }

    pub(in crate::canonical_scene::store) fn measure_with_source_count<
        C: CanonicalAuthoringControl,
    >(
        input: GeometryAuthoringBatch<'rows, 'input, E>,
        source_count: usize,
        limits: SceneValidationLimits,
        control: &mut C,
    ) -> Result<Self, GeometryAuthoringFailure<C::Error>> {
        control.poll().map_err(GeometryAuthoringFailure::Control)?;
        let rows = control
            .run_copy_unit(|| {
                Ok::<_, GeometryAuthoringSemanticError>([
                    u64::from(collection_count(
                        input.logical_meshes().len(),
                        "logical meshes",
                    )?),
                    u64::from(collection_count(input.primitives().len(), "primitives")?),
                    u64::from(collection_count(input.attributes().len(), "attributes")?),
                    u64::from(collection_count(
                        input.mesh_instances().len(),
                        "mesh instances",
                    )?),
                ])
            })
            .map_err(GeometryAuthoringFailure::Control)??;
        let mut lengths = [0; 9];
        lengths[..NAMES].copy_from_slice(&rows);
        let mut relations = checked_sum(
            [
                rows[PRIMITIVES],
                rows[ATTRIBUTES],
                checked_mul(rows[INSTANCES], 2, "geometry relations")?,
            ],
            "geometry relations",
        )?;
        check_limits(lengths, relations, limits)?;
        for mesh in input.logical_meshes() {
            let bytes = control
                .run_copy_unit(|| {
                    usize_count(
                        match mesh.name() {
                            Presence::Absent => 0,
                            Presence::Present(name) => name.len(),
                        },
                        "geometry name bytes",
                    )
                })
                .map_err(GeometryAuthoringFailure::Control)??;
            lengths[NAMES] = checked_add(lengths[NAMES], bytes, "geometry name bytes")?;
            check_limits(lengths, relations, limits)?;
        }
        let directory_name_bytes = lengths[NAMES];
        for primitive in input.primitives() {
            let (indices, boundaries, material) = control
                .run_copy_unit(|| {
                    Ok::<_, GeometryAuthoringSemanticError>((
                        match primitive.indices() {
                            Presence::Absent => 0,
                            Presence::Present(values) => {
                                u64::from(collection_count(values.len(), "primitive indices")?)
                            }
                        },
                        match primitive.topology() {
                            GeometryTopologyAuthoring::Polygons(values) => {
                                u64::from(collection_count(values.len(), "polygon faces")?)
                            }
                            _ => 0,
                        },
                        u64::from(primitive.material_assignment().effective().is_some()),
                    ))
                })
                .map_err(GeometryAuthoringFailure::Control)??;
            lengths[U32] =
                checked_sum([lengths[U32], indices, boundaries], "geometry u32 scalars")?;
            relations = checked_add(relations, material, "geometry relations")?;
            check_limits(lengths, relations, limits)?;
        }
        let mut has_references = false;
        for (index, attribute) in input.attributes().iter().enumerate() {
            let (shape, name_bytes, source_origin, reference) = control
                .run_copy_unit(|| {
                    let payload = attribute.payload();
                    let recipe = resolve_attribute_payload(index, payload, input.attributes())?;
                    Ok::<_, GeometryAuthoringSemanticError>((
                        attribute_shape(index, recipe)?,
                        attribute_name_bytes(attribute)?,
                        u64::from(attribute.source_origin().is_some()),
                        matches!(payload, GeometryAttributePayloadAuthoring::Reference(_)),
                    ))
                })
                .map_err(GeometryAuthoringFailure::Control)??;
            has_references |= reference;
            for (length, count) in lengths[F32..].iter_mut().zip(shape.scalars) {
                *length = checked_add(*length, count, "geometry scalar pool")?;
            }
            lengths[NAMES] = checked_add(lengths[NAMES], name_bytes, "geometry name bytes")?;
            relations = checked_add(relations, source_origin, "geometry relations")?;
            check_limits(lengths, relations, limits)?;
        }
        geometry_capacities(lengths).map_err(|_| overflow("typed geometry capacity shape"))?;
        let semantic_cells = check_limits(lengths, relations, limits)?;
        let completion_capacity = if has_references {
            let plan = capacity::<SharedOutputStorage<StoredAttributePayload>>(rows[ATTRIBUTES])
                .map_err(|_| overflow("geometry completion prefix capacity"))?;
            enforce_limit(
                GeometryAuthoringLimit::ScratchBytes,
                plan.envelope_delta_bytes()
                    .map_err(|_| overflow("geometry completion prefix bytes"))?,
                limits.max_scratch_bytes(),
            )?;
            Some(plan)
        } else {
            None
        };
        control.poll().map_err(GeometryAuthoringFailure::Control)?;
        Ok(Self {
            input,
            source_count,
            lengths,
            directory_name_bytes,
            relations,
            semantic_cells,
            completion_capacity,
            max_scratch_bytes: limits.max_scratch_bytes(),
        })
    }

    pub(in crate::canonical_scene::store) fn capacities(
        &self,
    ) -> Result<[CapacityPlan; 5], StorePlanError> {
        let mut lengths = self.lengths;
        lengths[NAMES] = self.directory_name_bytes;
        geometry_capacities(lengths)
    }

    pub(in crate::canonical_scene::store) const fn name_bytes(&self) -> usize {
        self.lengths[NAMES] as usize
    }

    pub(in crate::canonical_scene::store) const fn entity_count(&self) -> u64 {
        self.lengths[MESHES]
            + self.lengths[PRIMITIVES]
            + self.lengths[ATTRIBUTES]
            + self.lengths[INSTANCES]
    }

    pub(in crate::canonical_scene::store) const fn edge_count(&self) -> u64 {
        self.relations
    }
    pub(in crate::canonical_scene::store) const fn reference_count(&self) -> u64 {
        self.relations
    }
    pub(in crate::canonical_scene::store) const fn semantic_cell_count(&self) -> u64 {
        self.semantic_cells
    }

    pub(in crate::canonical_scene::store) fn retain<O, PP, U, D>(
        self,
        storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
        authored_node_count: usize,
    ) -> Result<GeometryStorage, StoreOutputStorageBuildError<GeometryConstructionRejection<E>, D>>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        D: Copy + Debug + Send + Sync + 'static,
    {
        let plans = self.capacities().map_err(StoreRuntimeError::Plan)?;
        let name_bytes = self.name_bytes() as u64;
        storage.build_inline_prepared(
            [
                plans[MESHES],
                plans[PRIMITIVES],
                plans[INSTANCES],
                plans[NAMES],
            ],
            0,
            |storage| {
                storage.execution().charge_semantic_bytes(name_bytes)?;
                self.build(plans, authored_node_count, storage)
                    .map_err(map_geometry_build)
            },
            |prepared, _| Ok(prepared),
        )
    }

    /// The directory envelope excludes child fields admitted by the same pending output builder.
    fn build<O, PP, U, D>(
        mut self,
        plans: [CapacityPlan; 5],
        authored_node_count: usize,
        storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
    ) -> GeometryConstructionResult<(GeometryStorage, u64), StoreRuntimeError<D>, E>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        D: Copy + Debug + Send + Sync + 'static,
    {
        let mut completed_payloads = if let Some(plan) = self.completion_capacity {
            let envelope = plan
                .envelope_delta_bytes()
                .map_err(TypedStorageBuildError::Capacity)?;
            let reservation = storage
                .execution()
                .reserve(envelope)
                .map_err(StoreRuntimeError::from)
                .map_err(TypedStorageBuildError::Control)?;
            storage
                .execution()
                .validate_live_owner(&reservation)
                .map_err(StoreRuntimeError::from)
                .map_err(TypedStorageBuildError::Control)?;
            let mut completed = CompletedPayloads {
                payloads: Vec::new(),
                reservation,
            };
            plan.verify_preflight(0, 0)
                .map_err(TypedStorageBuildError::Capacity)?;
            completed
                .payloads
                .try_reserve_exact(plan.allocator_additional())
                .map_err(|_| TypedStorageBuildError::AllocationFailed)?;
            let actual = plan
                .finish(0, completed.payloads.capacity())
                .map_err(TypedStorageBuildError::Capacity)?;
            enforce_limit(
                GeometryAuthoringLimit::ScratchBytes,
                actual,
                self.max_scratch_bytes,
            )?;
            storage
                .execution()
                .resize(&mut completed.reservation, actual)
                .map_err(StoreRuntimeError::from)
                .map_err(TypedStorageBuildError::Control)?;
            Some(completed)
        } else {
            None
        };
        let mut directory = GeometryDirectory {
            logical_meshes: allocate(plans[MESHES])?,
            mesh_instances: allocate(plans[INSTANCES])?,
            names: allocate(plans[NAMES])?,
        };
        let mut primitives = PrimitiveTableBuilder::allocate(plans[PRIMITIVES])?;
        let mut attribute_cursor = 0;

        for (primitive_index, primitive) in self.input.primitives().iter().copied().enumerate() {
            let (range, shape) =
                storage
                    .execution()
                    .run_unit(|| {
                        let range = primitive.attributes();
                        if range.offset() as usize != attribute_cursor {
                            return Err(
                                GeometryAuthoringSemanticError::PrimitiveAttributeRangeOrder {
                                    primitive: primitive_index,
                                    expected: attribute_cursor as u32,
                                    actual: range.offset(),
                                },
                            );
                        }
                        let end = range.offset().checked_add(range.count())
                        .map(|end| end as usize)
                        .filter(|&end| end <= self.input.attributes().len())
                        .ok_or(GeometryAuthoringSemanticError::PrimitiveAttributeRangeOutOfBounds {
                            primitive: primitive_index,
                            attribute_count: self.input.attributes().len(),
                        })?;
                        let range = range.offset() as usize..end;
                        let first = self
                            .input
                            .attributes()
                            .get(range.clone())
                            .and_then(|attributes| attributes.first());
                        let position = first.filter(|attribute| {
                            matches!(attribute.semantic(), AttributeSemantic::Position)
                        });
                        let vertex_count = match position {
                            Some(attribute) => {
                                resolved_attribute_shape(
                                    range.start,
                                    attribute.payload(),
                                    self.input.attributes(),
                                    completed_payloads
                                        .as_ref()
                                        .map(|completed| completed.payloads.as_slice()),
                                )?
                                .element_count
                            }
                            None => 0,
                        };
                        Ok((
                            range,
                            primitive_shape(
                                primitive_index,
                                primitive,
                                vertex_count,
                                position.is_some(),
                            )?,
                        ))
                    })
                    .map_err(StoreRuntimeError::from)
                    .map_err(TypedStorageBuildError::Control)??;
            let mut secondary_start = range.end;
            let mut name_bytes = [0_u64; 2];
            for attribute_index in range.clone() {
                let attribute = &self.input.attributes()[attribute_index];
                let (bytes, spatial) = storage
                    .execution()
                    .run_unit(|| {
                        Ok::<_, GeometryAuthoringSemanticError>((
                            attribute_name_bytes(attribute)?,
                            is_spatial_semantic(attribute.semantic()),
                        ))
                    })
                    .map_err(StoreRuntimeError::from)
                    .map_err(TypedStorageBuildError::Control)??;
                if secondary_start == range.end && !spatial {
                    secondary_start = attribute_index;
                }
                let block = usize::from(attribute_index >= secondary_start);
                name_bytes[block] = checked_add(name_bytes[block], bytes, "primitive name bytes")?;
            }
            let primary_count = secondary_start - range.start - usize::from(shape.has_position);
            let field_plans = (|| {
                Ok::<_, StorePlanError>([
                    [
                        capacity::<StoredAttribute>(primary_count as u64)?,
                        capacity::<u8>(name_bytes[0])?,
                    ],
                    [
                        capacity::<StoredAttribute>((range.end - secondary_start) as u64)?,
                        capacity::<u8>(name_bytes[1])?,
                    ],
                ])
            })()
            .map_err(StoreRuntimeError::Plan)
            .map_err(TypedStorageBuildError::Control)?;
            let row = storage
                .build_inline_prepared(
                    [field_plans[0][0]],
                    0,
                    |storage| {
                        self.build_primitive(
                            primitive_index,
                            range.clone(),
                            shape,
                            secondary_start,
                            field_plans,
                            completed_payloads
                                .as_mut()
                                .map(|completed| &mut completed.payloads),
                            storage,
                        )
                        .map_err(map_geometry_build)
                    },
                    |prepared, _| Ok(prepared),
                )
                .map_err(retained_build_error)?;
            primitives.push(row, plans[PRIMITIVES], storage.execution())?;
            attribute_cursor = range.end;
        }
        storage
            .execution()
            .run_unit(|| {
                if attribute_cursor == self.input.attributes().len() {
                    Ok(())
                } else {
                    Err(GeometryAuthoringSemanticError::UnownedAttributes {
                        unowned: self.input.attributes().len() - attribute_cursor,
                    })
                }
            })
            .map_err(StoreRuntimeError::from)
            .map_err(TypedStorageBuildError::Control)??;

        let mut primitive_cursor = 0;
        for (mesh_index, mesh) in self.input.logical_meshes().iter().copied().enumerate() {
            let end = storage
                .execution()
                .run_unit(|| {
                    let range = mesh.primitives();
                    if range.count() == 0 {
                        return Err(GeometryAuthoringSemanticError::EmptyLogicalMesh {
                            logical_mesh: mesh_index,
                        });
                    }
                    if range.offset() != primitive_cursor {
                        return Err(GeometryAuthoringSemanticError::LogicalMeshRangeOrder {
                            logical_mesh: mesh_index,
                            expected: primitive_cursor,
                            actual: range.offset(),
                        });
                    }
                    let end = range
                        .offset()
                        .checked_add(range.count())
                        .filter(|&end| end as usize <= primitives.len())
                        .ok_or(
                            GeometryAuthoringSemanticError::LogicalMeshRangeOutOfBounds {
                                logical_mesh: mesh_index,
                                primitive_count: primitives.len(),
                            },
                        )?;
                    if let Presence::Present(name) = mesh.name() {
                        validate_entity_name_str(name).map_err(|source| {
                            GeometryAuthoringSemanticError::InvalidLogicalMeshName {
                                logical_mesh: mesh_index,
                                source,
                            }
                        })?;
                    }
                    Ok::<_, GeometryAuthoringSemanticError>(end)
                })
                .map_err(StoreRuntimeError::from)
                .map_err(TypedStorageBuildError::Control)??;
            let name = append_name(
                &mut directory.names,
                plans[NAMES],
                mesh.name(),
                storage.execution(),
            )?;
            push(
                &mut directory.logical_meshes,
                plans[MESHES],
                StoredLogicalMesh {
                    primitives: TableRange::new(
                        primitive_cursor as usize,
                        (end - primitive_cursor) as usize,
                    ),
                    name,
                },
                storage.execution(),
            )?;
            primitive_cursor = end;
        }
        storage
            .execution()
            .run_unit(|| {
                if primitive_cursor as usize == primitives.len() {
                    Ok(())
                } else {
                    Err(GeometryAuthoringSemanticError::UnownedPrimitives {
                        unowned: primitives.len() - primitive_cursor as usize,
                    })
                }
            })
            .map_err(StoreRuntimeError::from)
            .map_err(TypedStorageBuildError::Control)??;
        for (index, instance) in self.input.mesh_instances().iter().copied().enumerate() {
            ensure_room(&directory.mesh_instances, plans[INSTANCES])?;
            storage
                .execution()
                .run_unit(|| {
                    let owner = authoring_node_index(instance.owner().index(), authored_node_count)
                        .ok_or(GeometryAuthoringSemanticError::InstanceOwnerOutOfRange {
                            instance: index,
                            owner: instance.owner().index(),
                            node_count: authored_node_count,
                        })?;
                    directory.mesh_instances.push(StoredMeshInstance {
                        owner_node: StoredNodeIndex(owner),
                        logical_mesh: StoredLogicalMeshIndex(instance.logical_mesh().index()),
                    });
                    Ok::<_, GeometryAuthoringSemanticError>(())
                })
                .map_err(StoreRuntimeError::from)
                .map_err(TypedStorageBuildError::Control)??;
        }
        let directory_bytes = backing_bytes([
            finish(&directory.logical_meshes, plans[MESHES])?,
            finish(&directory.mesh_instances, plans[INSTANCES])?,
            finish(&directory.names, plans[NAMES])?,
        ])?;
        let (rows, stats, primitive_bytes) = primitives.finish(plans[PRIMITIVES])?;
        let bytes = directory_bytes
            .checked_add(primitive_bytes)
            .ok_or(TypedStorageBuildError::Invariant)?;
        Ok((
            GeometryStorage {
                directory,
                primitives: PrimitiveTable::new(rows, stats),
            },
            bytes,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn build_primitive<O, PP, U, D>(
        &mut self,
        primitive_index: usize,
        range: std::ops::Range<usize>,
        shape: PrimitiveShape,
        secondary_start: usize,
        plans: [[CapacityPlan; 2]; 2],
        mut completed_payloads: Option<&mut Vec<SharedOutputStorage<StoredAttributePayload>>>,
        storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
    ) -> GeometryConstructionResult<(StoredPrimitive, u64), StoreRuntimeError<D>, E>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        D: Copy + Debug + Send + Sync + 'static,
    {
        let primitive = self.input.primitives()[primitive_index];
        let mut state = AttributeWriteState::default();
        let (primary, bytes) = self.build_attribute_block(
            primitive_index,
            range.start..secondary_start,
            shape,
            plans[0],
            &mut state,
            completed_payloads.as_deref_mut(),
            storage,
        )?;
        let secondary = if secondary_start == range.end {
            None
        } else {
            Some(
                storage
                    .build_unique_prepared(
                        [plans[1][0]],
                        0,
                        |storage| {
                            self.build_attribute_block(
                                primitive_index,
                                secondary_start..range.end,
                                shape,
                                plans[1],
                                &mut state,
                                completed_payloads,
                                storage,
                            )
                            .map_err(map_geometry_build)
                        },
                        |prepared, _| Ok(prepared),
                    )
                    .map_err(retained_build_error)?,
            )
        };
        if !shape.has_position
            && matches!(primitive.indices(), Presence::Present(GeometryIndicesAuthoring::Slice(indices)) if !indices.is_empty())
        {
            state.inferred_vertices =
                infer_missing_position(primitive, state.inferred_vertices, storage.execution())?;
        }
        storage
            .execution()
            .run_unit(|| {
                if !shape.has_position && state.inferred_vertices != 0 {
                    Err(GeometryAuthoringSemanticError::MissingPosition {
                        primitive: primitive_index,
                        vertex_count: state.inferred_vertices,
                    })
                } else {
                    Ok(())
                }
            })
            .map_err(StoreRuntimeError::from)
            .map_err(TypedStorageBuildError::Control)??;
        let RetainedPrimitiveTopology {
            payload: topology,
            boundary_corners,
        } = retain_topology(primitive_index, primitive, shape, storage)?;
        let stored = storage
            .execution()
            .run_unit(
                || -> GeometryBuildResult<StoredPrimitive, StoreRuntimeError<D>> {
                    if let Some(boundary_corners) = boundary_corners
                        && boundary_corners != shape.corner_count
                    {
                        return Err(GeometryAuthoringSemanticError::PolygonCornerCountMismatch {
                            primitive: primitive_index,
                            boundary_corners,
                            corner_count: shape.corner_count,
                        }
                        .into());
                    }
                    Ok(StoredPrimitive::new(
                        StoredPrimitiveView {
                            topology: shape.topology,
                            vertex_count: shape.vertex_count,
                            corner_count: shape.corner_count,
                            face_count: shape.face_count,
                            material: primitive.material_assignment().map(|id| id.index()),
                        },
                        topology,
                        state.position,
                        primary,
                        secondary,
                    )?)
                },
            )
            .map_err(StoreRuntimeError::from)
            .map_err(TypedStorageBuildError::Control)??;
        Ok((stored, bytes))
    }

    #[allow(clippy::too_many_arguments)]
    fn build_attribute_block<O, PP, U, D>(
        &mut self,
        primitive_index: usize,
        range: std::ops::Range<usize>,
        shape: PrimitiveShape,
        plans: [CapacityPlan; 2],
        state: &mut AttributeWriteState,
        mut completed_payloads: Option<&mut Vec<SharedOutputStorage<StoredAttributePayload>>>,
        storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
    ) -> GeometryConstructionResult<(StoredAttributeBlock, u64), StoreRuntimeError<D>, E>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        D: Copy + Debug + Send + Sync + 'static,
    {
        let primitive = self.input.primitives()[primitive_index];
        let mut attributes = allocate(plans[0])?;
        let write_names = |storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>| -> GeometryConstructionResult<
            (Vec<u8>, u64),
            StoreRuntimeError<D>,
            E,
        > {
            let mut names = allocate(plans[1])?;
            for attribute_index in range {
                let attribute = &self.input.attributes()[attribute_index];
                let (attribute_shape, source_origin) = storage
                    .execution()
                    .run_unit(|| {
                        let key = (attribute.semantic(), attribute.domain());
                        if let Some(previous) = state.previous_attribute {
                            let previous = &self.input.attributes()[previous];
                            let previous = (previous.semantic(), previous.domain());
                            match previous.cmp(&key) {
                                std::cmp::Ordering::Equal => {
                                    return Err(
                                        GeometryAuthoringSemanticError::DuplicateAttributeKey {
                                            primitive: primitive_index,
                                            attribute: attribute_index,
                                        },
                                    );
                                }
                                std::cmp::Ordering::Greater => {
                                    return Err(GeometryAuthoringSemanticError::AttributeOrder {
                                        primitive: primitive_index,
                                        attribute: attribute_index,
                                    });
                                }
                                std::cmp::Ordering::Less => {}
                            }
                        }
                        let recipe = resolve_attribute_payload(
                            attribute_index,
                            attribute.payload(),
                            self.input.attributes(),
                        )?;
                        let measured = resolved_attribute_shape(
                            attribute_index,
                            attribute.payload(),
                            self.input.attributes(),
                            completed_payloads.as_deref().map(Vec::as_slice),
                        )?;
                        validate_attribute_declaration(
                            attribute_index,
                            attribute,
                            recipe,
                            measured,
                        )?;
                        if shape.has_position || attribute.domain() != AttributeDomain::Vertex {
                            validate_cardinality(
                                attribute_index,
                                attribute,
                                recipe,
                                measured.element_count,
                                shape,
                            )?;
                        }
                        let source_origin = if let Some(source) = attribute.source_origin() {
                            let source_index = source.index();
                            if source_index as usize >= self.source_count {
                                return Err(
                                    GeometryAuthoringSemanticError::SourceOriginOutOfRange {
                                        primitive: primitive_index,
                                        local: attribute_index
                                            - primitive.attributes().offset() as usize,
                                        source_index,
                                        source_count: self.source_count as u32,
                                    },
                                );
                            }
                            NonZeroU32::new(source_index + 1)
                        } else {
                            None
                        };
                        Ok::<_, GeometryAuthoringSemanticError>((measured, source_origin))
                    })
                    .map_err(StoreRuntimeError::from)
                    .map_err(TypedStorageBuildError::Control)??;
                state.previous_attribute = Some(attribute_index);
                if attribute.domain() == AttributeDomain::Vertex {
                    state.inferred_vertices =
                        state.inferred_vertices.max(attribute_shape.element_count);
                }
                let custom = match attribute.semantic() {
                    AttributeSemantic::Custom(name) => append_name(
                        &mut names,
                        plans[1],
                        Presence::Present(name.as_str()),
                        storage.execution(),
                    )?
                    .ok_or(TypedStorageBuildError::Invariant)?,
                    _ => TextRange(TableRange::new(0, 0)),
                };
                let tangent_conventions = append_tangent_conventions(
                    &mut names,
                    plans[1],
                    attribute.tangent_conventions(),
                    storage.execution(),
                )?;
                let semantic = StoredAttributeSemantic::from_authored(attribute.semantic(), custom);
                let domain = attribute.domain();
                let payload = if let GeometryAttributePayloadAuthoring::Reference(target) =
                    attribute.payload()
                {
                    storage
                        .execution()
                        .run_unit(|| {
                            completed_payloads
                                .as_ref()
                                .and_then(|completed| completed.get(target.index() as usize))
                                .map(SharedOutputStorage::share)
                                .ok_or(TypedStorageBuildError::Invariant)
                        })
                        .map_err(StoreRuntimeError::from)
                        .map_err(TypedStorageBuildError::Control)??
                } else {
                    retain_payload(
                        self.input.attributes_mut()[attribute_index].payload_mut(),
                        attribute_index,
                        attribute_shape,
                        storage,
                    )?
                };
                let stored = StoredAttribute {
                    semantic,
                    tangent_conventions,
                    source_origin,
                    domain,
                    lanes: attribute_shape.lanes,
                    element_count: attribute_shape.element_count,
                    payload,
                };
                let is_position = semantic == StoredAttributeSemantic::Position;
                if is_position {
                    storage
                        .execution()
                        .run_unit(|| state.position = Some(stored))
                        .map_err(StoreRuntimeError::from)
                        .map_err(TypedStorageBuildError::Control)?;
                } else {
                    push(&mut attributes, plans[0], stored, storage.execution())?;
                }
                if let Some(completed) = completed_payloads.as_deref_mut() {
                    let plan = self
                        .completion_capacity
                        .ok_or(TypedStorageBuildError::Invariant)?;
                    if completed.len() != attribute_index {
                        return Err(TypedStorageBuildError::Invariant.into());
                    }
                    let written = if is_position {
                        state.position.as_ref()
                    } else {
                        attributes.last()
                    }
                    .ok_or(TypedStorageBuildError::Invariant)?;
                    push(
                        completed,
                        plan,
                        written.payload.share(),
                        storage.execution(),
                    )?;
                }
            }
            let bytes = finish(&names, plans[1])?;
            Ok((names, bytes))
        };
        let names = if plans[1].desired_capacity() == 0 {
            write_names(storage)?;
            None
        } else {
            Some(
                storage
                    .build_unique_prepared(
                        [plans[1]],
                        0,
                        |storage| write_names(storage).map_err(map_geometry_build),
                        |prepared, _| Ok(prepared),
                    )
                    .map_err(retained_build_error)?,
            )
        };
        let bytes = finish(&attributes, plans[0])?;
        Ok((StoredAttributeBlock::new(attributes, names), bytes))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GeometryAttributeScalarKind {
    F32,
    F64,
    U32,
    I32,
}

#[derive(Clone, Copy)]
struct AttributeShape {
    kind: GeometryAttributeScalarKind,
    lanes: u8,
    element_count: u32,
    scalars: [u64; 4],
}

fn resolve_attribute_payload<'row, 'input, E>(
    index: usize,
    payload: &'row GeometryAttributePayloadAuthoring<'input, E>,
    attributes: &'row [GeometryAttributeAuthoring<'input, E>],
) -> Result<&'row GeometryAttributePayloadAuthoring<'input, E>, GeometryAuthoringSemanticError> {
    let GeometryAttributePayloadAuthoring::Reference(target) = payload else {
        return Ok(payload);
    };
    let invalid = GeometryAuthoringSemanticError::AttributeReference {
        attribute: index,
        target: target.index(),
    };
    let target = target.index() as usize;
    if target >= index {
        return Err(invalid);
    }
    let recipe = attributes.get(target).ok_or(invalid)?.payload();
    if matches!(recipe, GeometryAttributePayloadAuthoring::Reference(_)) {
        return Err(invalid);
    }
    Ok(recipe)
}

/// Shared owned targets have already transferred their input owner. Their actual output
/// supplies scalar length; the preserved defining row still supplies its variant and lanes.
fn resolved_attribute_shape<E>(
    index: usize,
    payload: &GeometryAttributePayloadAuthoring<'_, E>,
    attributes: &[GeometryAttributeAuthoring<'_, E>],
    completed: Option<&[SharedOutputStorage<StoredAttributePayload>]>,
) -> Result<AttributeShape, GeometryAuthoringSemanticError> {
    let recipe = resolve_attribute_payload(index, payload, attributes)?;
    let lanes = match recipe {
        GeometryAttributePayloadAuthoring::OwnedF32 {
            lanes,
            backing: None,
        } => *lanes,
        GeometryAttributePayloadAuthoring::OwnedF32x3 { backing: None } => 3,
        _ => return attribute_shape(index, recipe),
    };
    if let GeometryAttributePayloadAuthoring::Reference(target) = payload
        && let Some(StoredAttributePayload::DenseF32(values)) = completed
            .and_then(|completed| completed.get(target.index() as usize))
            .map(AsRef::as_ref)
    {
        let element_count = scalar_element_count(index, lanes, values.len())?;
        return Ok(AttributeShape {
            kind: GeometryAttributeScalarKind::F32,
            lanes,
            element_count,
            scalars: [
                usize_count(values.len(), "geometry attribute scalars")?,
                0,
                0,
                0,
            ],
        });
    }
    Err(GeometryAuthoringSemanticError::AttributeBackingConsumed { attribute: index })
}

/// Length facts only. This never reads a scalar, selector, boundary, or name byte.
fn attribute_shape<E>(
    index: usize,
    payload: &GeometryAttributePayloadAuthoring<'_, E>,
) -> Result<AttributeShape, GeometryAuthoringSemanticError> {
    use GeometryAttributePayloadAuthoring as Payload;
    use GeometryAttributeScalarKind as Kind;
    let dense = |kind, lanes, count, pool| {
        let element_count = scalar_element_count(index, lanes, count)?;
        let mut scalars = [0; 4];
        scalars[pool] = usize_count(count, "geometry attribute scalars")?;
        Ok::<_, GeometryAuthoringSemanticError>(AttributeShape {
            kind,
            lanes,
            element_count,
            scalars,
        })
    };
    match payload {
        Payload::Reference(target) => Err(GeometryAuthoringSemanticError::AttributeReference {
            attribute: index,
            target: target.index(),
        }),
        Payload::OwnedF32 { lanes, backing } => {
            let backing = backing.as_ref().ok_or(
                GeometryAuthoringSemanticError::AttributeBackingConsumed { attribute: index },
            )?;
            dense(Kind::F32, *lanes, backing.as_ref().len(), 0)
        }
        Payload::OwnedF32x3 { backing } => {
            let backing = backing.as_ref().ok_or(
                GeometryAuthoringSemanticError::AttributeBackingConsumed { attribute: index },
            )?;
            let count = backing
                .as_ref()
                .len()
                .checked_mul(3)
                .ok_or_else(|| overflow("geometry attribute scalars"))?;
            dense(Kind::F32, 3, count, 0)
        }
        Payload::DenseF32 {
            lanes,
            source_values,
            source_indices,
        } => {
            let mut shape = dense(Kind::F32, *lanes, source_values.len(), 0)?;
            if let Presence::Present(indices) = source_indices {
                shape.element_count =
                    collection_count(indices.len(), "attribute source projection elements")?;
                shape.scalars[0] = checked_mul(
                    u64::from(shape.element_count),
                    u64::from(*lanes),
                    "projected attribute scalars",
                )?;
            }
            Ok(shape)
        }
        Payload::DenseF64 { lanes, values } => dense(Kind::F64, *lanes, values.len(), 1),
        Payload::DenseU32 { lanes, values } => dense(Kind::U32, *lanes, values.len(), 2),
        Payload::DenseI32 { lanes, values } => dense(Kind::I32, *lanes, values.len(), 3),
        Payload::SourceF32 {
            lanes,
            logical_count,
            ..
        } => {
            let count = usize::try_from(checked_mul(
                u64::from(*logical_count),
                u64::from(*lanes),
                "geometry source scalars",
            )?)
            .map_err(|_| overflow("geometry source scalars"))?;
            dense(Kind::F32, *lanes, count, 0)
        }
        Payload::SourceF64 {
            lanes,
            logical_count,
            ..
        } => {
            let count = usize::try_from(checked_mul(
                u64::from(*logical_count),
                u64::from(*lanes),
                "geometry source scalars",
            )?)
            .map_err(|_| overflow("geometry source scalars"))?;
            dense(Kind::F64, *lanes, count, 1)
        }
        Payload::SourceU32 {
            lanes,
            logical_count,
            ..
        } => {
            let count = usize::try_from(checked_mul(
                u64::from(*logical_count),
                u64::from(*lanes),
                "geometry source scalars",
            )?)
            .map_err(|_| overflow("geometry source scalars"))?;
            dense(Kind::U32, *lanes, count, 2)
        }
        Payload::SourceI32 {
            lanes,
            logical_count,
            ..
        } => {
            let count = usize::try_from(checked_mul(
                u64::from(*logical_count),
                u64::from(*lanes),
                "geometry source scalars",
            )?)
            .map_err(|_| overflow("geometry source scalars"))?;
            dense(Kind::I32, *lanes, count, 3)
        }
        Payload::SparseF32 {
            lanes,
            logical_count,
            indices,
            values,
            default,
        } => sparse_shape(
            index,
            Kind::F32,
            0,
            *lanes,
            *logical_count,
            indices.len(),
            values.len(),
            default.len(),
        ),
        Payload::SparseF64 {
            lanes,
            logical_count,
            indices,
            values,
            default,
        } => sparse_shape(
            index,
            Kind::F64,
            1,
            *lanes,
            *logical_count,
            indices.len(),
            values.len(),
            default.len(),
        ),
        Payload::SparseU32 {
            lanes,
            logical_count,
            indices,
            values,
            default,
        } => sparse_shape(
            index,
            Kind::U32,
            2,
            *lanes,
            *logical_count,
            indices.len(),
            values.len(),
            default.len(),
        ),
        Payload::SparseI32 {
            lanes,
            logical_count,
            indices,
            values,
            default,
        } => sparse_shape(
            index,
            Kind::I32,
            3,
            *lanes,
            *logical_count,
            indices.len(),
            values.len(),
            default.len(),
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn sparse_shape(
    attribute: usize,
    kind: GeometryAttributeScalarKind,
    pool: usize,
    lanes: u8,
    logical_count: u32,
    index_count: usize,
    value_count: usize,
    default_count: usize,
) -> Result<AttributeShape, GeometryAuthoringSemanticError> {
    let explicit = scalar_element_count(attribute, lanes, value_count)?;
    if default_count != usize::from(lanes) {
        return Err(GeometryAuthoringSemanticError::SparseDefaultShape {
            attribute,
            lanes,
            actual: default_count,
        });
    }
    if explicit != collection_count(index_count, "sparse attribute indices")? {
        return Err(GeometryAuthoringSemanticError::SparseValueCount {
            attribute,
            index_count,
            value_elements: explicit as usize,
        });
    }
    let mut scalars = [0; 4];
    scalars[pool] = checked_add(
        usize_count(value_count, "sparse values")?,
        usize_count(default_count, "sparse default")?,
        "sparse scalars",
    )?;
    scalars[2] = checked_add(
        scalars[2],
        usize_count(index_count, "sparse selectors")?,
        "sparse u32 scalars",
    )?;
    Ok(AttributeShape {
        kind,
        lanes,
        element_count: logical_count,
        scalars,
    })
}

fn scalar_element_count(
    attribute: usize,
    lanes: u8,
    count: usize,
) -> Result<u32, GeometryAuthoringSemanticError> {
    if lanes == 0 {
        return Err(GeometryAuthoringSemanticError::ZeroAttributeLanes { attribute });
    }
    if !count.is_multiple_of(usize::from(lanes)) {
        return Err(GeometryAuthoringSemanticError::AttributeScalarShape { attribute, lanes });
    }
    collection_count(count / usize::from(lanes), "attribute elements")
}

fn is_spatial_semantic(semantic: &AttributeSemantic) -> bool {
    matches!(
        semantic,
        AttributeSemantic::Position | AttributeSemantic::Normal | AttributeSemantic::Tangent
    )
}

fn attribute_name_bytes<E>(
    attribute: &GeometryAttributeAuthoring<'_, E>,
) -> Result<u64, GeometryAuthoringSemanticError> {
    let mut bytes = match attribute.semantic() {
        AttributeSemantic::Custom(name) => {
            usize_count(name.as_str().len(), "custom attribute name")?
        }
        _ => 0,
    };
    if let Some(conventions) = attribute.tangent_conventions() {
        for schema in [
            conventions.basis.schema_id(),
            conventions.encoding.schema_id(),
        ]
        .into_iter()
        .flatten()
        {
            bytes = checked_add(
                bytes,
                usize_count(schema.name().as_str().len(), "tangent schema name")?,
                "geometry name bytes",
            )?;
        }
    }
    Ok(bytes)
}

#[derive(Clone, Copy)]
struct PrimitiveShape {
    has_position: bool,
    vertex_count: u32,
    corner_count: u32,
    face_count: u32,
    topology: TopologyKind,
}

fn primitive_shape<E>(
    primitive: usize,
    input: GeometryPrimitiveAuthoring<'_, E>,
    vertex_count: u32,
    has_position: bool,
) -> Result<PrimitiveShape, GeometryAuthoringSemanticError> {
    let corner_count = match input.indices() {
        Presence::Absent => vertex_count,
        Presence::Present(indices) => collection_count(indices.len(), "primitive indices")?,
    };
    let (topology, face_count) = match input.topology() {
        GeometryTopologyAuthoring::Points => (TopologyKind::Points, corner_count),
        GeometryTopologyAuthoring::LineList => (
            TopologyKind::LineList,
            list_face_count(primitive, TopologyKind::LineList, corner_count, 2)?,
        ),
        GeometryTopologyAuthoring::LineStrip => {
            (TopologyKind::LineStrip, corner_count.saturating_sub(1))
        }
        GeometryTopologyAuthoring::LineLoop => (
            TopologyKind::LineLoop,
            if corner_count < 2 { 0 } else { corner_count },
        ),
        GeometryTopologyAuthoring::TriangleList => (
            TopologyKind::TriangleList,
            list_face_count(primitive, TopologyKind::TriangleList, corner_count, 3)?,
        ),
        GeometryTopologyAuthoring::TriangleStrip => {
            (TopologyKind::TriangleStrip, corner_count.saturating_sub(2))
        }
        GeometryTopologyAuthoring::TriangleFan => {
            (TopologyKind::TriangleFan, corner_count.saturating_sub(2))
        }
        GeometryTopologyAuthoring::Polygons(boundaries) => (
            TopologyKind::Polygons,
            collection_count(boundaries.len(), "polygon faces")?,
        ),
    };
    Ok(PrimitiveShape {
        has_position,
        vertex_count,
        corner_count,
        face_count,
        topology,
    })
}

fn list_face_count(
    primitive: usize,
    topology: TopologyKind,
    corner_count: u32,
    corners_per_face: u32,
) -> Result<u32, GeometryAuthoringSemanticError> {
    if !corner_count.is_multiple_of(corners_per_face) {
        return Err(GeometryAuthoringSemanticError::ListCornerCount {
            primitive,
            topology,
            corner_count,
            corners_per_face,
        });
    }
    Ok(corner_count / corners_per_face)
}

fn validate_attribute_declaration<E>(
    index: usize,
    input: &GeometryAttributeAuthoring<'_, E>,
    recipe: &GeometryAttributePayloadAuthoring<'_, E>,
    shape: AttributeShape,
) -> Result<(), GeometryAuthoringSemanticError> {
    match (input.semantic(), input.tangent_conventions()) {
        (AttributeSemantic::Tangent, Some(conventions)) => conventions.validate(),
        (AttributeSemantic::Tangent, None) => {
            Err(TangentConventionsValidationError::MissingConventions)
        }
        (_, Some(_)) => Err(TangentConventionsValidationError::UnexpectedConventions),
        (_, None) => Ok(()),
    }
    .map_err(
        |source| GeometryAuthoringSemanticError::TangentConventions {
            attribute: index,
            source,
        },
    )?;
    validate_attribute_schema(index, input, recipe, shape)?;
    if matches!(
        recipe,
        GeometryAttributePayloadAuthoring::DenseF32 {
            source_indices: Presence::Present(_),
            ..
        }
    ) && input.domain() != AttributeDomain::Corner
    {
        return Err(GeometryAuthoringSemanticError::SourceProjectionDomain { attribute: index });
    }
    Ok(())
}

fn validate_cardinality<E>(
    index: usize,
    input: &GeometryAttributeAuthoring<'_, E>,
    recipe: &GeometryAttributePayloadAuthoring<'_, E>,
    actual: u32,
    shape: PrimitiveShape,
) -> Result<(), GeometryAuthoringSemanticError> {
    let expected = match input.domain() {
        AttributeDomain::Vertex => shape.vertex_count,
        AttributeDomain::Corner => shape.corner_count,
        AttributeDomain::Face => shape.face_count,
    };
    if expected != actual {
        if let GeometryAttributePayloadAuthoring::DenseF32 {
            source_indices: Presence::Present(indices),
            ..
        } = recipe
        {
            return Err(
                GeometryAuthoringSemanticError::SourceProjectionCardinality {
                    attribute: index,
                    expected,
                    actual: indices.len(),
                },
            );
        }
        return Err(GeometryAuthoringSemanticError::AttributeCardinality {
            attribute: index,
            domain: input.domain(),
            expected,
            actual,
        });
    }
    Ok(())
}

fn infer_missing_position<O, PP, U, D, E>(
    primitive: GeometryPrimitiveAuthoring<'_, E>,
    mut inferred: u32,
    execution: &mut StoreOutputExecution<'_, O, PP, U, D>,
) -> GeometryBuildResult<u32, StoreRuntimeError<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    if let Presence::Present(GeometryIndicesAuthoring::Slice(indices)) = primitive.indices() {
        for chunk in indices.chunks(GeometryU32Pool::INDICES_PER_ACTION) {
            inferred = execution
                .run_copy(chunk.len() as u16, || {
                    chunk.iter().try_fold(inferred, |maximum, index| {
                        index.checked_add(1).map(|count| maximum.max(count)).ok_or(
                            GeometryAuthoringSemanticError::CountDomainTooLarge {
                                collection: "primitive vertices",
                            },
                        )
                    })
                })
                .map_err(StoreRuntimeError::from)
                .map_err(TypedStorageBuildError::Control)??;
        }
    }
    Ok(inferred)
}

fn geometry_capacities(lengths: [u64; 9]) -> Result<[CapacityPlan; 5], StorePlanError> {
    Ok([
        capacity::<StoredLogicalMesh>(lengths[MESHES])?,
        capacity::<StoredPrimitive>(lengths[PRIMITIVES])?,
        capacity::<StoredAttribute>(lengths[ATTRIBUTES])?,
        capacity::<StoredMeshInstance>(lengths[INSTANCES])?,
        capacity::<u8>(lengths[NAMES])?,
    ])
}

fn check_limits(
    lengths: [u64; 9],
    relations: u64,
    limits: SceneValidationLimits,
) -> Result<u64, GeometryAuthoringSemanticError> {
    let entities = checked_sum(
        [
            lengths[MESHES],
            lengths[PRIMITIVES],
            lengths[ATTRIBUTES],
            lengths[INSTANCES],
        ],
        "geometry entities",
    )?;
    let cells = checked_sum(
        [
            lengths[NAMES],
            lengths[F32],
            lengths[F64],
            lengths[U32],
            lengths[I32],
        ],
        "geometry semantic cells",
    )?;
    for (limit, actual, maximum) in [
        (
            GeometryAuthoringLimit::Entities,
            entities,
            limits.max_entities(),
        ),
        (GeometryAuthoringLimit::Edges, relations, limits.max_edges()),
        (
            GeometryAuthoringLimit::References,
            relations,
            limits.max_references(),
        ),
        (
            GeometryAuthoringLimit::SemanticCells,
            cells,
            limits.max_payload_cells(),
        ),
    ] {
        enforce_limit(limit, actual, maximum)?;
    }
    Ok(cells)
}

fn overflow(dimension: &'static str) -> GeometryAuthoringSemanticError {
    GeometryAuthoringSemanticError::AccountingOverflow { dimension }
}

fn checked_add(
    left: u64,
    right: u64,
    dimension: &'static str,
) -> Result<u64, GeometryAuthoringSemanticError> {
    left.checked_add(right).ok_or(overflow(dimension))
}

fn checked_mul(
    left: u64,
    right: u64,
    dimension: &'static str,
) -> Result<u64, GeometryAuthoringSemanticError> {
    left.checked_mul(right).ok_or(overflow(dimension))
}

fn checked_sum<const N: usize>(
    values: [u64; N],
    dimension: &'static str,
) -> Result<u64, GeometryAuthoringSemanticError> {
    values
        .into_iter()
        .try_fold(0, |sum, value| checked_add(sum, value, dimension))
}

fn usize_count(
    value: usize,
    dimension: &'static str,
) -> Result<u64, GeometryAuthoringSemanticError> {
    u64::try_from(value).map_err(|_| overflow(dimension))
}

fn collection_count(
    value: usize,
    collection: &'static str,
) -> Result<u32, GeometryAuthoringSemanticError> {
    u32::try_from(value)
        .map_err(|_| GeometryAuthoringSemanticError::CountDomainTooLarge { collection })
}

fn enforce_limit(
    limit: GeometryAuthoringLimit,
    actual: u64,
    maximum: u64,
) -> Result<(), GeometryAuthoringSemanticError> {
    if actual > maximum {
        Err(GeometryAuthoringSemanticError::LimitExceeded {
            limit,
            actual,
            maximum,
        })
    } else {
        Ok(())
    }
}

fn ensure_room<T, E>(values: &Vec<T>, plan: CapacityPlan) -> BuildResult<(), E> {
    if values.len() >= plan.desired_capacity() || values.len() == values.capacity() {
        Err(TypedStorageBuildError::Invariant)
    } else {
        Ok(())
    }
}

fn map_build<D>(error: TypedStorageBuildError<StoreRuntimeError<D>>) -> StoreRuntimeError<D> {
    match error {
        TypedStorageBuildError::AllocationFailed => StoreRuntimeError::BatchAllocationFailed,
        TypedStorageBuildError::Capacity(cause) => StoreRuntimeError::Plan(cause.into()),
        TypedStorageBuildError::Invariant => StoreRuntimeError::ConstructionInvariantUnverified,
        TypedStorageBuildError::Control(cause) => cause,
    }
}

fn map_geometry_build<D, E: Copy>(
    error: GeometryConstructionError<StoreRuntimeError<D>, E>,
) -> StoreOutputStorageBuildError<GeometryConstructionRejection<E>, D> {
    match error {
        GeometryConstructionError::Write(GeometryStorageBuildError::Storage(cause)) => {
            StoreOutputStorageBuildError::Runtime(map_build(cause))
        }
        GeometryConstructionError::Write(GeometryStorageBuildError::Semantic(cause)) => {
            StoreOutputStorageBuildError::Rejected(GeometryConstructionRejection::Semantic(cause))
        }
        GeometryConstructionError::Source(cause) => {
            StoreOutputStorageBuildError::Rejected(GeometryConstructionRejection::Source(cause))
        }
    }
}

fn retained_build_error<D, E: Copy>(
    error: StoreOutputStorageBuildError<GeometryConstructionRejection<E>, D>,
) -> GeometryConstructionError<StoreRuntimeError<D>, E> {
    match error {
        StoreOutputStorageBuildError::Runtime(cause) => {
            TypedStorageBuildError::Control(cause).into()
        }
        StoreOutputStorageBuildError::Rejected(GeometryConstructionRejection::Semantic(cause)) => {
            cause.into()
        }
        StoreOutputStorageBuildError::Rejected(GeometryConstructionRejection::Source(cause)) => {
            GeometryConstructionError::Source(cause)
        }
    }
}

fn retain_payload<O, PP, U, D, E: Copy>(
    payload: &mut GeometryAttributePayloadAuthoring<'_, E>,
    attribute: usize,
    shape: AttributeShape,
    storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
) -> GeometryConstructionResult<SharedOutputStorage<StoredAttributePayload>, StoreRuntimeError<D>, E>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    if matches!(
        payload,
        GeometryAttributePayloadAuthoring::OwnedF32 { .. }
            | GeometryAttributePayloadAuthoring::OwnedF32x3 { .. }
    ) {
        return storage
            .build_shared_prepared(
                [],
                0,
                |storage| {
                    let values = match payload {
                        GeometryAttributePayloadAuthoring::OwnedF32 { backing, .. } => backing
                            .as_ref()
                            .ok_or(StoreOutputStorageBuildError::Rejected(
                                GeometryConstructionRejection::Semantic(
                                    GeometryAuthoringSemanticError::AttributeBackingConsumed {
                                        attribute,
                                    },
                                ),
                            ))?
                            .as_ref()
                            .as_slice(),
                        GeometryAttributePayloadAuthoring::OwnedF32x3 { backing } => backing
                            .as_ref()
                            .ok_or(StoreOutputStorageBuildError::Rejected(
                                GeometryConstructionRejection::Semantic(
                                    GeometryAuthoringSemanticError::AttributeBackingConsumed {
                                        attribute,
                                    },
                                ),
                            ))?
                            .as_ref()
                            .as_slice()
                            .as_flattened(),
                        _ => return Err(StoreRuntimeError::ConstructionInvariantUnverified.into()),
                    };
                    qualify_owned_f32(values, attribute, storage.execution())
                        .map_err(map_geometry_build)?;
                    let values = match payload {
                        GeometryAttributePayloadAuthoring::OwnedF32 { backing, .. } => storage
                            .adopt_scratch_vec(
                                backing
                                    .take()
                                    .ok_or(StoreRuntimeError::ConstructionInvariantUnverified)?,
                            )?,
                        GeometryAttributePayloadAuthoring::OwnedF32x3 { backing } => storage
                            .adopt_scratch_vec(
                                backing
                                    .take()
                                    .ok_or(StoreRuntimeError::ConstructionInvariantUnverified)?,
                            )?
                            .into_flattened(),
                        _ => return Err(StoreRuntimeError::ConstructionInvariantUnverified.into()),
                    };
                    Ok(StoredAttributePayload::DenseF32(
                        FiniteScalarPool::from_validated_vec(values),
                    ))
                },
                |prepared, _| Ok((prepared, 0)),
            )
            .map_err(retained_build_error);
    }
    let plans = payload_capacities(payload, shape)
        .map_err(StoreRuntimeError::Plan)
        .map_err(TypedStorageBuildError::Control)?;
    storage
        .build_shared(plans, 0, |control| {
            write_payload(plans, payload, attribute, control).map_err(map_geometry_build)
        })
        .map_err(retained_build_error)
}

fn qualify_owned_f32<C: TypedStorageBuildControl, E>(
    values: &[f32],
    attribute: usize,
    control: &mut C,
) -> GeometryConstructionResult<(), C::Error, E> {
    for (block, scalars) in values.chunks(FLOAT_WRITE_SCALARS).enumerate() {
        let invalid = control
            .run_bounded_unit(scalars.len() as u16, || {
                scalars.iter().position(|value| !value.is_finite())
            })
            .map_err(TypedStorageBuildError::Control)?;
        if let Some(scalar) = invalid {
            return Err(GeometryAuthoringSemanticError::NonFiniteAttributeValue {
                attribute,
                scalar: block * FLOAT_WRITE_SCALARS + scalar,
            }
            .into());
        }
    }
    Ok(())
}

fn payload_capacities<E>(
    payload: &GeometryAttributePayloadAuthoring<'_, E>,
    shape: AttributeShape,
) -> Result<[CapacityPlan; 3], StorePlanError> {
    use GeometryAttributePayloadAuthoring as Payload;
    let empty = capacity::<u8>(0)?;
    macro_rules! sparse {
        ($scalar:ty, $indices:expr, $values:expr, $default:expr) => {
            [
                capacity::<u32>($indices.len() as u64)?,
                capacity::<$scalar>($values.len() as u64)?,
                capacity::<$scalar>($default.len() as u64)?,
            ]
        };
    }
    Ok(match payload {
        Payload::Reference(_) | Payload::OwnedF32 { .. } | Payload::OwnedF32x3 { .. } => {
            return Err(StorePlanError::InvalidStorageShape);
        }
        Payload::SourceF32 { .. } => [capacity::<f32>(shape.scalars[0])?, empty, empty],
        Payload::DenseF32 { .. } => [capacity::<f32>(shape.scalars[0])?, empty, empty],
        Payload::SourceF64 { .. } => [capacity::<f64>(shape.scalars[1])?, empty, empty],
        Payload::DenseF64 { values, .. } => [capacity::<f64>(values.len() as u64)?, empty, empty],
        Payload::SourceU32 { .. } => [capacity::<u32>(shape.scalars[2])?, empty, empty],
        Payload::DenseU32 { values, .. } => [capacity::<u32>(values.len() as u64)?, empty, empty],
        Payload::SourceI32 { .. } => [capacity::<i32>(shape.scalars[3])?, empty, empty],
        Payload::DenseI32 { values, .. } => [capacity::<i32>(values.len() as u64)?, empty, empty],
        Payload::SparseF32 {
            indices,
            values,
            default,
            ..
        } => sparse!(f32, indices, values, default),
        Payload::SparseF64 {
            indices,
            values,
            default,
            ..
        } => sparse!(f64, indices, values, default),
        Payload::SparseU32 {
            indices,
            values,
            default,
            ..
        } => sparse!(u32, indices, values, default),
        Payload::SparseI32 {
            indices,
            values,
            default,
            ..
        } => sparse!(i32, indices, values, default),
    })
}

fn write_payload<C: TypedStorageBuildControl, E>(
    plans: [CapacityPlan; 3],
    payload: &GeometryAttributePayloadAuthoring<'_, E>,
    attribute: usize,
    control: &mut C,
) -> GeometryConstructionResult<(StoredAttributePayload, u64), C::Error, E> {
    use GeometryAttributePayloadAuthoring as Payload;
    let written = match payload {
        Payload::Reference(_) | Payload::OwnedF32 { .. } | Payload::OwnedF32x3 { .. } => {
            return Err(TypedStorageBuildError::Invariant.into());
        }
        Payload::DenseF32 {
            lanes,
            source_values,
            source_indices,
        } => {
            let mut values = FiniteScalarPool::allocate(plans[0])?;
            match source_indices {
                Presence::Absent => {
                    append_finite(&mut values, plans[0], source_values, attribute, 0, control)?;
                }
                Presence::Present(indices) => append_projected_f32(
                    &mut values,
                    plans[0],
                    source_values,
                    indices,
                    attribute,
                    *lanes,
                    control,
                )?,
            }
            StoredAttributePayload::DenseF32(values)
        }
        Payload::DenseF64 { values: source, .. } => {
            let mut values = FiniteScalarPool::allocate(plans[0])?;
            append_finite(&mut values, plans[0], source, attribute, 0, control)?;
            StoredAttributePayload::DenseF64(values)
        }
        Payload::DenseU32 { values: source, .. } => {
            let mut values = allocate(plans[0])?;
            append(&mut values, plans[0], source, control)?;
            StoredAttributePayload::DenseU32(values)
        }
        Payload::DenseI32 { values: source, .. } => {
            let mut values = allocate(plans[0])?;
            append(&mut values, plans[0], source, control)?;
            StoredAttributePayload::DenseI32(values)
        }
        Payload::SourceF32 { source, .. } => {
            let mut values = FiniteScalarPool::allocate(plans[0])?;
            append_source_chunks(
                source.reader,
                plans[0].desired_capacity(),
                |offset, expected, actual| GeometryAuthoringSemanticError::AttributeSourceCount {
                    attribute,
                    scalar_offset: offset,
                    expected,
                    actual,
                },
                control,
                |offset, chunk, control| {
                    append_finite(&mut values, plans[0], chunk, attribute, offset, control)?;
                    Ok(())
                },
            )?;
            StoredAttributePayload::DenseF32(values)
        }
        Payload::SourceF64 { source, .. } => {
            let mut values = FiniteScalarPool::allocate(plans[0])?;
            append_source_chunks(
                source.reader,
                plans[0].desired_capacity(),
                |offset, expected, actual| GeometryAuthoringSemanticError::AttributeSourceCount {
                    attribute,
                    scalar_offset: offset,
                    expected,
                    actual,
                },
                control,
                |offset, chunk, control| {
                    append_finite(&mut values, plans[0], chunk, attribute, offset, control)?;
                    Ok(())
                },
            )?;
            StoredAttributePayload::DenseF64(values)
        }
        Payload::SourceU32 { source, .. } => {
            let mut values = allocate(plans[0])?;
            append_source_chunks(
                source.reader,
                plans[0].desired_capacity(),
                |offset, expected, actual| GeometryAuthoringSemanticError::AttributeSourceCount {
                    attribute,
                    scalar_offset: offset,
                    expected,
                    actual,
                },
                control,
                |_, chunk, control| {
                    append(&mut values, plans[0], chunk, control)?;
                    Ok(())
                },
            )?;
            StoredAttributePayload::DenseU32(values)
        }
        Payload::SourceI32 { source, .. } => {
            let mut values = allocate(plans[0])?;
            append_source_chunks(
                source.reader,
                plans[0].desired_capacity(),
                |offset, expected, actual| GeometryAuthoringSemanticError::AttributeSourceCount {
                    attribute,
                    scalar_offset: offset,
                    expected,
                    actual,
                },
                control,
                |_, chunk, control| {
                    append(&mut values, plans[0], chunk, control)?;
                    Ok(())
                },
            )?;
            StoredAttributePayload::DenseI32(values)
        }
        Payload::SparseF32 {
            logical_count,
            indices: source_indices,
            values: source,
            default: source_default,
            ..
        } => {
            let mut indices = allocate(plans[0])?;
            let mut values = FiniteScalarPool::allocate(plans[1])?;
            let mut default = FiniteScalarPool::allocate(plans[2])?;
            append_sparse_indices(
                &mut indices,
                plans[0],
                attribute,
                *logical_count,
                source_indices,
                control,
            )?;
            append_finite(&mut values, plans[1], source, attribute, 0, control)?;
            append_finite(
                &mut default,
                plans[2],
                source_default,
                attribute,
                source.len(),
                control,
            )?;
            StoredAttributePayload::SparseF32 {
                indices,
                values,
                default,
            }
        }
        Payload::SparseF64 {
            logical_count,
            indices: source_indices,
            values: source,
            default: source_default,
            ..
        } => {
            let mut indices = allocate(plans[0])?;
            let mut values = FiniteScalarPool::allocate(plans[1])?;
            let mut default = FiniteScalarPool::allocate(plans[2])?;
            append_sparse_indices(
                &mut indices,
                plans[0],
                attribute,
                *logical_count,
                source_indices,
                control,
            )?;
            append_finite(&mut values, plans[1], source, attribute, 0, control)?;
            append_finite(
                &mut default,
                plans[2],
                source_default,
                attribute,
                source.len(),
                control,
            )?;
            StoredAttributePayload::SparseF64 {
                indices,
                values,
                default,
            }
        }
        Payload::SparseU32 {
            logical_count,
            indices: source_indices,
            values: source,
            default: source_default,
            ..
        } => {
            let mut indices = allocate(plans[0])?;
            let mut values = allocate(plans[1])?;
            let mut default = allocate(plans[2])?;
            append_sparse_indices(
                &mut indices,
                plans[0],
                attribute,
                *logical_count,
                source_indices,
                control,
            )?;
            append(&mut values, plans[1], source, control)?;
            append(&mut default, plans[2], source_default, control)?;
            StoredAttributePayload::SparseU32 {
                indices,
                values,
                default,
            }
        }
        Payload::SparseI32 {
            logical_count,
            indices: source_indices,
            values: source,
            default: source_default,
            ..
        } => {
            let mut indices = allocate(plans[0])?;
            let mut values = allocate(plans[1])?;
            let mut default = allocate(plans[2])?;
            append_sparse_indices(
                &mut indices,
                plans[0],
                attribute,
                *logical_count,
                source_indices,
                control,
            )?;
            append(&mut values, plans[1], source, control)?;
            append(&mut default, plans[2], source_default, control)?;
            StoredAttributePayload::SparseI32 {
                indices,
                values,
                default,
            }
        }
    };
    let bytes = match &written {
        StoredAttributePayload::DenseF32(values) => values.finish(plans[0])?,
        StoredAttributePayload::DenseF64(values) => values.finish(plans[0])?,
        StoredAttributePayload::DenseU32(values) => finish(values, plans[0])?,
        StoredAttributePayload::DenseI32(values) => finish(values, plans[0])?,
        StoredAttributePayload::SparseF32 {
            indices,
            values,
            default,
        } => backing_bytes([
            finish(indices, plans[0])?,
            values.finish(plans[1])?,
            default.finish(plans[2])?,
        ])?,
        StoredAttributePayload::SparseF64 {
            indices,
            values,
            default,
        } => backing_bytes([
            finish(indices, plans[0])?,
            values.finish(plans[1])?,
            default.finish(plans[2])?,
        ])?,
        StoredAttributePayload::SparseU32 {
            indices,
            values,
            default,
        } => backing_bytes([
            finish(indices, plans[0])?,
            finish(values, plans[1])?,
            finish(default, plans[2])?,
        ])?,
        StoredAttributePayload::SparseI32 {
            indices,
            values,
            default,
        } => backing_bytes([
            finish(indices, plans[0])?,
            finish(values, plans[1])?,
            finish(default, plans[2])?,
        ])?,
    };
    Ok((written, bytes))
}

struct RetainedPrimitiveTopology {
    payload: Option<UniqueOutputStorage<StoredTopologyPayload>>,
    boundary_corners: Option<u32>,
}

fn retain_topology<O, PP, U, D, E: Copy>(
    primitive_index: usize,
    primitive: GeometryPrimitiveAuthoring<'_, E>,
    shape: PrimitiveShape,
    storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
) -> GeometryConstructionResult<RetainedPrimitiveTopology, StoreRuntimeError<D>, E>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    let boundaries = match primitive.topology() {
        GeometryTopologyAuthoring::Polygons(values) => Some(values),
        _ => None,
    };
    if boundaries.is_none() && matches!(primitive.indices(), Presence::Absent) {
        return Ok(RetainedPrimitiveTopology {
            payload: None,
            boundary_corners: None,
        });
    }
    let boundary_count = boundaries.map_or(0, <[u32]>::len) as u64;
    let index_count = match primitive.indices() {
        Presence::Absent => 0,
        Presence::Present(values) => values.len() as u64,
    };
    let count = boundary_count
        .checked_add(index_count)
        .ok_or(TypedStorageBuildError::Invariant)?;
    let plan = capacity::<u32>(count)
        .map_err(StoreRuntimeError::Plan)
        .map_err(TypedStorageBuildError::Control)?;
    let mut boundary_corners = None;
    let topology = storage
        .build_unique([plan], 0, |control| {
            let built = (|| {
                let mut values = GeometryU32Pool::allocate(plan)?;
                let polygon_boundaries = if let Some(boundaries) = boundaries {
                    let (range, sum) =
                        append_boundaries(&mut values, plan, primitive_index, boundaries, control)?;
                    boundary_corners = Some(sum);
                    Some(range)
                } else {
                    None
                };
                let indices = match primitive.indices() {
                    Presence::Absent => None,
                    Presence::Present(GeometryIndicesAuthoring::Slice(indices)) => {
                        values.append_authored_indices(
                            plan, primitive_index, shape.vertex_count,
                            Presence::Present(indices), control,
                        )?
                    }
                    Presence::Present(GeometryIndicesAuthoring::Source { count, source }) => {
                        if !shape.has_position && count != 0 {
                            let mut inferred = 0_u32;
                            append_source_chunks(
                                source.reader, count as usize,
                                |scalar_offset, expected, actual| GeometryAuthoringSemanticError::IndexSourceCount {
                                    primitive: primitive_index, scalar_offset, expected, actual,
                                },
                                control,
                                |_, chunk, control| {
                                    inferred = control.run_bounded_unit(chunk.len() as u16, || {
                                        chunk.iter().try_fold(inferred, |maximum, index| {
                                            index.checked_add(1).map(|count| maximum.max(count)).ok_or(
                                                GeometryAuthoringSemanticError::CountDomainTooLarge {
                                                    collection: "primitive vertices",
                                                },
                                            )
                                        })
                                    }).map_err(TypedStorageBuildError::Control)??;
                                    Ok(())
                                },
                            )?;
                            return Err(GeometryAuthoringSemanticError::MissingPosition {
                                primitive: primitive_index, vertex_count: inferred,
                            }.into());
                        }
                        Some(values.append_authored_indices_source(
                            plan, primitive_index, shape.vertex_count,
                            count, source.reader, control,
                        )?)
                    }
                };
                let bytes = finish(&values, plan)?;
                Ok((
                    StoredTopologyPayload {
                        values,
                        indices,
                        polygon_boundaries,
                    },
                    bytes,
                ))
            })();
            built.map_err(map_geometry_build)
        })
        .map_err(retained_build_error)?;
    Ok(RetainedPrimitiveTopology {
        payload: Some(topology),
        boundary_corners,
    })
}

/// Reads after physical admission; each source read and final write admits its own work.
/// The fixed typed chunk never becomes retained storage or an alternative scalar writer.
pub(in crate::canonical_scene::store) fn append_source_chunks<T, E, C>(
    source: &dyn GeometryValueSource<T, E>,
    scalar_count: usize,
    count_error: impl Fn(usize, usize, usize) -> GeometryAuthoringSemanticError,
    control: &mut C,
    mut append_chunk: impl FnMut(usize, &[T], &mut C) -> GeometryBuildResult<(), C::Error>,
) -> GeometryConstructionResult<(), C::Error, E>
where
    T: Copy + Default,
    C: TypedStorageBuildControl,
{
    let mut chunk = [T::default(); SOURCE_CHECK_SCALARS];
    let mut offset = 0;
    while offset < scalar_count {
        let count = (scalar_count - offset).min(chunk.len());
        let destination = &mut chunk[..count];
        let returned = control
            .run_bounded_unit(count as u16, || source.read(offset, destination))
            .map_err(TypedStorageBuildError::Control)?
            .map_err(GeometryConstructionError::Source)?;
        if returned != count {
            return Err(count_error(offset, count, returned).into());
        }
        append_chunk(offset, destination, control)?;
        offset = offset
            .checked_add(count)
            .ok_or(TypedStorageBuildError::Invariant)?;
    }
    Ok(())
}

fn append_projected_f32<C: TypedStorageBuildControl>(
    pool: &mut FiniteScalarPool<f32>,
    plan: CapacityPlan,
    source_values: &[f32],
    indices: &[u32],
    attribute: usize,
    lanes: u8,
    control: &mut C,
) -> GeometryBuildResult<(), C::Error> {
    // Projection destroys information. Qualify every source scalar first,
    // including tuples discarded by an empty or partial selector stream.
    for (chunk_index, chunk) in source_values.chunks(SOURCE_CHECK_SCALARS).enumerate() {
        let invalid = control
            .run_bounded_unit(chunk.len() as u16, || {
                chunk.iter().position(|value| !value.is_finite())
            })
            .map_err(TypedStorageBuildError::Control)?;
        if let Some(offset) = invalid {
            return Err(GeometryAuthoringSemanticError::NonFiniteAttributeValue {
                attribute,
                scalar: chunk_index * SOURCE_CHECK_SCALARS + offset,
            }
            .into());
        }
    }
    let source_count = scalar_element_count(attribute, lanes, source_values.len())?;
    for (element, index) in indices.iter().copied().enumerate() {
        control
            .run_bounded_unit(
                u16::from(lanes)
                    .checked_add(1)
                    .ok_or(TypedStorageBuildError::Invariant)?,
                || -> GeometryBuildResult<(), C::Error> {
                    if index >= source_count {
                        return Err(GeometryAuthoringSemanticError::SourceProjectionOutOfRange {
                            attribute,
                            element,
                            index,
                            source_count,
                        }
                        .into());
                    }
                    let offset = (index as usize)
                        .checked_mul(usize::from(lanes))
                        .ok_or(TypedStorageBuildError::Invariant)?;
                    let end = offset
                        .checked_add(usize::from(lanes))
                        .ok_or(TypedStorageBuildError::Invariant)?;
                    let source_tuple = source_values
                        .get(offset..end)
                        .ok_or(TypedStorageBuildError::Invariant)?;
                    match pool.try_extend_tuple(source_tuple, plan) {
                        Ok(()) => Ok(()),
                        Err(FiniteWriteError::Capacity) => {
                            Err(TypedStorageBuildError::Invariant.into())
                        }
                        Err(FiniteWriteError::NonFinite { scalar }) => {
                            Err(GeometryAuthoringSemanticError::NonFiniteAttributeValue {
                                attribute,
                                scalar: offset
                                    .checked_add(scalar)
                                    .ok_or(TypedStorageBuildError::Invariant)?,
                            }
                            .into())
                        }
                    }
                },
            )
            .map_err(TypedStorageBuildError::Control)??;
    }
    Ok(())
}

fn append_finite<T: FiniteScalar, C: TypedStorageBuildControl>(
    values: &mut FiniteScalarPool<T>,
    plan: CapacityPlan,
    source: &[T],
    attribute: usize,
    scalar_offset: usize,
    control: &mut C,
) -> GeometryBuildResult<TableRange<T>, C::Error> {
    let start = values.len();
    for (block, scalars) in source.chunks(FLOAT_WRITE_SCALARS).enumerate() {
        let result = control
            .run_bounded_unit(scalars.len() as u16, || {
                values.try_extend_tuple(scalars, plan)
            })
            .map_err(TypedStorageBuildError::Control)?;
        match result {
            Ok(()) => {}
            Err(FiniteWriteError::Capacity) => return Err(TypedStorageBuildError::Invariant.into()),
            Err(FiniteWriteError::NonFinite { scalar }) => {
                let scalar = scalar_offset
                    .checked_add(block * FLOAT_WRITE_SCALARS + scalar)
                    .ok_or(TypedStorageBuildError::Invariant)?;
                return Err(GeometryAuthoringSemanticError::NonFiniteAttributeValue {
                    attribute,
                    scalar,
                }
                .into());
            }
        }
    }
    Ok(TableRange::new(start, source.len()))
}

fn append_sparse_indices<C: TypedStorageBuildControl>(
    pool: &mut Vec<u32>,
    plan: CapacityPlan,
    attribute: usize,
    logical_count: u32,
    indices: &[u32],
    control: &mut C,
) -> GeometryBuildResult<TableRange<u32>, C::Error> {
    let start = pool.len();
    let mut previous = None;
    for (element, index) in indices.iter().enumerate() {
        previous = Some(
            control
                .run_unit(|| -> GeometryBuildResult<u32, C::Error> {
                    let index = *index;
                    if index >= logical_count {
                        return Err(GeometryAuthoringSemanticError::SparseIndexOutOfRange {
                            attribute,
                            element,
                            index,
                            logical_count,
                        }
                        .into());
                    }
                    if previous.is_some_and(|previous| index <= previous) {
                        return Err(GeometryAuthoringSemanticError::SparseIndexOrder {
                            attribute,
                            element,
                        }
                        .into());
                    }
                    ensure_room(pool, plan)?;
                    pool.push(index);
                    Ok(index)
                })
                .map_err(TypedStorageBuildError::Control)??,
        );
    }
    Ok(TableRange::new(start, indices.len()))
}

fn append_boundaries<C: TypedStorageBuildControl>(
    pool: &mut GeometryU32Pool,
    plan: CapacityPlan,
    primitive: usize,
    boundaries: &[u32],
    control: &mut C,
) -> GeometryBuildResult<(TableRange<u32>, u32), C::Error> {
    let start = pool.len();
    let mut sum = 0_u32;
    for (face, boundary) in boundaries.iter().enumerate() {
        sum = control
            .run_unit(|| -> GeometryBuildResult<u32, C::Error> {
                let corner_count = *boundary;
                if corner_count < 3 {
                    return Err(GeometryAuthoringSemanticError::PolygonFaceTooSmall {
                        primitive,
                        face,
                        corner_count,
                    }
                    .into());
                }
                let next = sum.checked_add(corner_count).ok_or(
                    GeometryAuthoringSemanticError::PolygonCornerCountOverflow { primitive, face },
                )?;
                if !pool.try_push(corner_count, plan) {
                    return Err(TypedStorageBuildError::Invariant.into());
                }
                Ok(next)
            })
            .map_err(TypedStorageBuildError::Control)??;
    }
    Ok((TableRange::new(start, boundaries.len()), sum))
}

fn validate_attribute_schema<E>(
    attribute_index: usize,
    attribute: &GeometryAttributeAuthoring<'_, E>,
    recipe: &GeometryAttributePayloadAuthoring<'_, E>,
    shape: AttributeShape,
) -> Result<(), GeometryAuthoringSemanticError> {
    let AttributeShape {
        kind: scalar_kind,
        lanes,
        ..
    } = shape;
    let kind = attribute.semantic().kind();
    let floating_geometry = matches!(
        scalar_kind,
        GeometryAttributeScalarKind::F32 | GeometryAttributeScalarKind::F64
    );
    let valid = match kind {
        AttributeSemanticKind::Position => {
            attribute.domain() == AttributeDomain::Vertex && floating_geometry && lanes == 3
        }
        AttributeSemanticKind::Normal => floating_geometry && lanes == 3,
        AttributeSemanticKind::Tangent => {
            matches!(
                attribute.domain(),
                AttributeDomain::Vertex | AttributeDomain::Corner
            ) && floating_geometry
                && lanes == 4
        }
        AttributeSemanticKind::Texcoord => {
            matches!(
                attribute.domain(),
                AttributeDomain::Vertex | AttributeDomain::Corner
            ) && floating_geometry
                && (1..=3).contains(&lanes)
        }
        AttributeSemanticKind::Color => floating_geometry && matches!(lanes, 3 | 4),
        AttributeSemanticKind::SmoothingGroup => {
            attribute.domain() == AttributeDomain::Face
                && scalar_kind == GeometryAttributeScalarKind::U32
                && lanes == 1
        }
        AttributeSemanticKind::Custom => {
            matches!(
                scalar_kind,
                GeometryAttributeScalarKind::F32
                    | GeometryAttributeScalarKind::F64
                    | GeometryAttributeScalarKind::U32
                    | GeometryAttributeScalarKind::I32
            ) && (1..=16).contains(&lanes)
        }
        AttributeSemanticKind::SmoothingVertex => {
            attribute.domain() == AttributeDomain::Vertex
                && matches!(
                    recipe,
                    GeometryAttributePayloadAuthoring::DenseU32 { lanes: 3, .. }
                        | GeometryAttributePayloadAuthoring::SourceU32 { lanes: 3, .. }
                )
        }
    };
    if valid {
        Ok(())
    } else {
        Err(GeometryAuthoringSemanticError::AttributeSchema {
            attribute: attribute_index,
        })
    }
}

fn append_tangent_conventions<C: TypedStorageBuildControl>(
    names: &mut Vec<u8>,
    plan: CapacityPlan,
    conventions: Option<&TangentConventions>,
    unit: &mut C,
) -> BuildResult<Option<StoredTangentConventions>, C::Error> {
    let Some(conventions) = conventions else {
        return Ok(None);
    };
    let basis = match &conventions.basis {
        TangentBasisConvention::Unknown => StoredTangentBasis::Unknown,
        TangentBasisConvention::MikkTspace => StoredTangentBasis::MikkTspace,
        TangentBasisConvention::TriangleUvDerivative => StoredTangentBasis::TriangleUvDerivative,
        TangentBasisConvention::Namespaced { schema_id } => StoredTangentBasis::Namespaced {
            name: append_name(
                names,
                plan,
                Presence::Present(schema_id.name().as_str()),
                unit,
            )?
            .ok_or(TypedStorageBuildError::Invariant)?,
            version: schema_id.version(),
        },
    };
    let encoding = match &conventions.encoding {
        TangentHandednessEncoding::Unknown => StoredTangentEncoding::Unknown,
        TangentHandednessEncoding::SignInW => StoredTangentEncoding::SignInW,
        TangentHandednessEncoding::Namespaced { schema_id } => StoredTangentEncoding::Namespaced {
            name: append_name(
                names,
                plan,
                Presence::Present(schema_id.name().as_str()),
                unit,
            )?
            .ok_or(TypedStorageBuildError::Invariant)?,
            version: schema_id.version(),
        },
    };
    Ok(Some(StoredTangentConventions { basis, encoding }))
}
