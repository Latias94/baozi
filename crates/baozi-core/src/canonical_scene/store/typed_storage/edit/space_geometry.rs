//! Source-bound conversion with independently retained complete fields and topology.
//!
//! The compact directory owns the current fields directly. Unchanged payloads share their original
//! physical owner; transformed tuples and permuted corner streams receive new admitted owners.

use std::convert::Infallible;
use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::{
    SharedRetainedStorage, StoreOutputExecution, StoreOutputStorageBuildError,
};
use baozi_operation::{
    CapacityPlan, OperationOwner, ProgressPhase, ProgressUnit, StorePlanError, StoreRuntimeError,
};

use crate::attribute::AttributeDomain;
use crate::geometry::TopologyKind;
use crate::space_conversion::{NumericConversionError, SpaceConversion};

use super::super::build::{
    BuildResult, TypedStorageBuildControl, TypedStorageBuildError, allocate, backing_totals,
    finish, push,
};
use super::super::finite::{FiniteScalar, FiniteScalarPool};
use super::super::indices::{GeometryU32Pool, StoredTopologyPayload};
use super::super::validation::TypedStorageValidationControl;
use super::super::{
    GeometryStorage, StoredAttribute, StoredAttributePayload, StoredAttributeSemantic,
    StoredLogicalMesh, StoredMeshInstance, StoredPrimitive,
};

#[derive(Debug)]
pub(in crate::canonical_scene::store) enum GeometrySpacePlanError<E> {
    Control(E),
    Numeric {
        attribute: usize,
        source: NumericConversionError,
    },
    UnsupportedTopology {
        primitive: usize,
        topology: TopologyKind,
    },
    CustomAttribute {
        attribute: usize,
    },
    Plan(StorePlanError),
    Invariant,
}

#[derive(Clone, Copy)]
pub(in crate::canonical_scene::store) struct GeometrySpacePlan<'a> {
    source: &'a GeometryStorage,
    conversion: SpaceConversion,
    capacities: [CapacityPlan; 5],
    correspondence_work: u64,
}

#[derive(Clone, Copy)]
enum SpatialTuple {
    Point,
    Direction,
    Tangent,
}

impl<'a> GeometrySpacePlan<'a> {
    /// Numeric capability checks inspect the actual immutable source before retained admission.
    pub(in crate::canonical_scene::store) fn try_new<C: TypedStorageBuildControl>(
        source: &'a GeometryStorage,
        conversion: SpaceConversion,
        control: &mut C,
    ) -> Result<Self, GeometrySpacePlanError<C::Error>> {
        let mut payload_work = 0_u64;
        for (index, primitive) in source.primitives.iter().enumerate() {
            let work = control
                .run_unit(|| -> Result<_, GeometrySpacePlanError<C::Error>> {
                    if conversion.reverse_winding()
                        && primitive.corner_count != 0
                        && matches!(
                            primitive.topology,
                            TopologyKind::Polygons
                                | TopologyKind::TriangleStrip
                                | TopologyKind::TriangleFan
                        )
                    {
                        return Err(GeometrySpacePlanError::UnsupportedTopology {
                            primitive: index,
                            topology: primitive.topology,
                        });
                    }
                    if primitive
                        .attributes
                        .checked(source.attributes.len())
                        .is_none()
                    {
                        return Err(GeometrySpacePlanError::Invariant);
                    }
                    let indices = primitive.indices().map_or_else(
                        || {
                            if needs_implicit_indices(primitive, conversion) {
                                primitive.corner_count as usize
                            } else {
                                0
                            }
                        },
                        <[u32]>::len,
                    );
                    indices
                        .checked_add(primitive.polygon_face_sizes().map_or(0, <[u32]>::len))
                        .ok_or(GeometrySpacePlanError::Invariant)
                })
                .map_err(GeometrySpacePlanError::Control)??;
            add_work(&mut payload_work, work).map_err(GeometrySpacePlanError::Plan)?;
        }
        for (index, attribute) in source.attributes.iter().enumerate() {
            let (spatial, work) = control
                .run_unit(|| -> Result<_, GeometrySpacePlanError<C::Error>> {
                    if conversion.changes_coordinates()
                        && matches!(attribute.semantic, StoredAttributeSemantic::Custom(_))
                    {
                        return Err(GeometrySpacePlanError::CustomAttribute { attribute: index });
                    }
                    let work =
                        attribute_work(attribute).ok_or(GeometrySpacePlanError::Invariant)?;
                    let spatial =
                        spatial_tuple(attribute).ok_or(GeometrySpacePlanError::Invariant)?;
                    Ok((spatial, work))
                })
                .map_err(GeometrySpacePlanError::Control)??;
            payload_work = payload_work.checked_add(work).ok_or_else(plan_overflow)?;
            let Some(spatial) = spatial else { continue };
            macro_rules! check_float {
                ($values:expr, $default:expr, $scalar:ty) => {
                    for values in [Some(&**$values), $default].into_iter().flatten() {
                        for tuple in values.chunks_exact(usize::from(attribute.lanes)) {
                            control
                                .run_unit(|| {
                                    <$scalar as SpatialFloat>::convert(conversion, spatial, tuple)
                                })
                                .map_err(GeometrySpacePlanError::Control)?
                                .map_err(|source| GeometrySpacePlanError::Numeric {
                                    attribute: index,
                                    source,
                                })?;
                        }
                    }
                };
            }
            match attribute.payload.as_ref() {
                StoredAttributePayload::DenseF32(values) => check_float!(values, None, f32),
                StoredAttributePayload::DenseF64(values) => check_float!(values, None, f64),
                StoredAttributePayload::SparseF32 {
                    values, default, ..
                } => {
                    check_float!(values, Some(&**default), f32)
                }
                StoredAttributePayload::SparseF64 {
                    values, default, ..
                } => {
                    check_float!(values, Some(&**default), f64)
                }
                _ => return Err(GeometrySpacePlanError::Invariant),
            }
        }
        let capacities = [
            capacity::<StoredLogicalMesh>(source.logical_meshes.len()),
            capacity::<StoredPrimitive>(source.primitives.len()),
            capacity::<StoredAttribute>(source.attributes.len()),
            capacity::<StoredMeshInstance>(source.mesh_instances.len()),
            capacity::<u8>(source.names.len()),
        ];
        let [meshes, primitives, attributes, instances, names] = capacities;
        let capacities = [
            meshes.map_err(GeometrySpacePlanError::Plan)?,
            primitives.map_err(GeometrySpacePlanError::Plan)?,
            attributes.map_err(GeometrySpacePlanError::Plan)?,
            instances.map_err(GeometrySpacePlanError::Plan)?,
            names.map_err(GeometrySpacePlanError::Plan)?,
        ];
        let correspondence_work = sum_counts([
            source.logical_meshes.len(),
            source.primitives.len(),
            source.primitives.len(),
            source.attributes.len(),
            source.mesh_instances.len(),
            source.names.len(),
        ])
        .map_err(GeometrySpacePlanError::Plan)?
        .checked_add(payload_work)
        .ok_or_else(plan_overflow)?;
        Ok(Self {
            source,
            conversion,
            capacities,
            correspondence_work,
        })
    }

    pub(in crate::canonical_scene::store) const fn correspondence_work(self) -> u64 {
        self.correspondence_work
    }

    pub(in crate::canonical_scene::store) fn retain<O, PP, U, D>(
        self,
        execution: &mut StoreOutputExecution<'_, O, PP, U, D>,
    ) -> Result<SharedRetainedStorage<GeometryStorage>, StoreRuntimeError<D>>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        D: Copy + Debug + Send + Sync + 'static,
    {
        execution
            .try_retain_storage_prepared::<_, _, Infallible, 5>(
                self.capacities,
                0,
                0,
                |execution| {
                    execution.charge_semantic_bytes(self.source.names.len() as u64)?;
                    self.materialize(execution)
                },
                |prepared, _| Ok(prepared),
            )
            .map_err(StoreOutputStorageBuildError::into_runtime)
    }

    fn materialize<O, PP, U, D>(
        self,
        execution: &mut StoreOutputExecution<'_, O, PP, U, D>,
    ) -> Result<(GeometryStorage, u64, u64), StoreRuntimeError<D>>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        D: Copy + Debug + Send + Sync + 'static,
    {
        let c = self.capacities;
        let mut output = GeometryStorage {
            logical_meshes: allocate(c[0]).map_err(map_build)?,
            primitives: super::super::geometry::PrimitiveTable::allocate(c[1])
                .map_err(map_build)?,
            attributes: allocate(c[2]).map_err(map_build)?,
            mesh_instances: allocate(c[3]).map_err(map_build)?,
            names: allocate(c[4]).map_err(map_build)?,
        };
        for primitive in &self.source.primitives {
            let (attributes, flip) = execution
                .run_unit(|| owner(self.source, primitive, self.conversion))?
                .ok_or(StoreRuntimeError::ConstructionInvariantUnverified)?;
            for index in attributes {
                let attribute = &self.source.attributes[index];
                let payload = self.retain_payload(attribute, flip, execution)?;
                push(
                    &mut output.attributes,
                    c[2],
                    StoredAttribute {
                        semantic: attribute.semantic,
                        tangent_conventions: attribute.tangent_conventions,
                        domain: attribute.domain,
                        lanes: attribute.lanes,
                        element_count: attribute.element_count,
                        payload,
                    },
                    execution,
                )
                .map_err(map_build)?;
            }
        }
        for primitive in &self.source.primitives {
            let topology =
                if flip_triangles(primitive, self.conversion) && primitive.corner_count != 0 {
                    Some(self.retain_topology(primitive, execution)?)
                } else {
                    primitive
                        .topology_payload()
                        .map(|payload| execution.try_share_storage(payload))
                        .transpose()?
                };
            room(&output.primitives, c[1], 1).map_err(map_build)?;
            execution
                .run_unit(|| -> BuildResult<(), StoreRuntimeError<D>> {
                    let row = StoredPrimitive::new(primitive.view(), topology)?;
                    output.primitives.push(row);
                    Ok(())
                })?
                .map_err(map_build)?;
        }
        for &mesh in &self.source.logical_meshes {
            push(&mut output.logical_meshes, c[0], mesh, execution).map_err(map_build)?;
        }
        for &instance in &self.source.mesh_instances {
            push(&mut output.mesh_instances, c[3], instance, execution).map_err(map_build)?;
        }
        for &byte in &self.source.names {
            room(&output.names, c[4], 1).map_err(map_build)?;
            execution.run_string_unit(|| output.names.push(byte))?;
        }
        let (bytes, allocations) = backing_totals([
            finish(&output.logical_meshes, c[0]).map_err(map_build)?,
            finish(&output.primitives, c[1]).map_err(map_build)?,
            finish(&output.attributes, c[2]).map_err(map_build)?,
            finish(&output.mesh_instances, c[3]).map_err(map_build)?,
            finish(&output.names, c[4]).map_err(map_build)?,
        ])
        .map_err(map_build)?;
        Ok((output, bytes, allocations))
    }

    fn retain_payload<O, PP, U, D>(
        self,
        attribute: &StoredAttribute,
        flip: bool,
        execution: &mut StoreOutputExecution<'_, O, PP, U, D>,
    ) -> Result<SharedRetainedStorage<StoredAttributePayload>, StoreRuntimeError<D>>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        D: Copy + Debug + Send + Sync + 'static,
    {
        let spatial = changed_spatial(attribute, self.conversion)
            .ok_or(StoreRuntimeError::ConstructionInvariantUnverified)?;
        let remap =
            flip && attribute.domain == AttributeDomain::Corner && attribute.element_count != 0;
        if spatial.is_none() && !remap {
            return execution.try_share_storage(&attribute.payload);
        }
        let capacities =
            payload_capacities(attribute.payload.as_ref()).map_err(StoreRuntimeError::Plan)?;
        let work =
            attribute_work(attribute).ok_or(StoreRuntimeError::ConstructionInvariantUnverified)?;
        execution
            .try_retain_storage::<_, Infallible, 3>(capacities, work, 0, |control| {
                self.copy_payload(attribute, remap, spatial, capacities, control)
                    .map_err(|error| StoreOutputStorageBuildError::Runtime(map_build(error)))
            })
            .map_err(StoreOutputStorageBuildError::into_runtime)
    }

    fn copy_payload<C: TypedStorageBuildControl>(
        self,
        attribute: &StoredAttribute,
        remap: bool,
        spatial: Option<SpatialTuple>,
        c: [CapacityPlan; 3],
        control: &mut C,
    ) -> BuildResult<(StoredAttributePayload, u64, u64), C::Error> {
        let lanes = attribute.lanes;
        let map = TupleMap {
            indices: None,
            lanes,
            remap,
        };
        macro_rules! dense {
            ($values:expr, $variant:ident) => {{
                let mut values = allocate(c[1])?;
                copy_tuples($values, map, &mut values, c[1], control)?;
                let (bytes, allocations) = finish(&values, c[1])?;
                (StoredAttributePayload::$variant(values), bytes, allocations)
            }};
        }
        macro_rules! dense_float {
            ($values:expr, $variant:ident) => {{
                let mut values = FiniteScalarPool::allocate(c[1])?;
                copy_float_tuples(
                    $values,
                    map,
                    spatial,
                    self.conversion,
                    &mut values,
                    c[1],
                    control,
                )?;
                let (bytes, allocations) = values.finish(c[1])?;
                (StoredAttributePayload::$variant(values), bytes, allocations)
            }};
        }
        macro_rules! sparse {
            ($ids:expr, $values:expr, $default:expr, $variant:ident) => {{
                let mut indices = allocate(c[0])?;
                let mut values = allocate(c[1])?;
                let mut default = allocate(c[2])?;
                copy_sparse_indices(
                    $ids,
                    attribute.element_count,
                    remap,
                    &mut indices,
                    c[0],
                    control,
                )?;
                copy_tuples(
                    $values,
                    TupleMap {
                        indices: Some($ids),
                        ..map
                    },
                    &mut values,
                    c[1],
                    control,
                )?;
                copy_tuples(
                    $default,
                    TupleMap {
                        indices: None,
                        lanes,
                        remap: false,
                    },
                    &mut default,
                    c[2],
                    control,
                )?;
                let (bytes, allocations) = backing_totals([
                    finish(&indices, c[0])?,
                    finish(&values, c[1])?,
                    finish(&default, c[2])?,
                ])?;
                (
                    StoredAttributePayload::$variant {
                        indices,
                        values,
                        default,
                    },
                    bytes,
                    allocations,
                )
            }};
        }
        macro_rules! sparse_float {
            ($ids:expr, $values:expr, $default:expr, $variant:ident) => {{
                let mut indices = allocate(c[0])?;
                let mut values = FiniteScalarPool::allocate(c[1])?;
                let mut default = FiniteScalarPool::allocate(c[2])?;
                copy_sparse_indices(
                    $ids,
                    attribute.element_count,
                    remap,
                    &mut indices,
                    c[0],
                    control,
                )?;
                copy_float_tuples(
                    $values,
                    TupleMap {
                        indices: Some($ids),
                        ..map
                    },
                    spatial,
                    self.conversion,
                    &mut values,
                    c[1],
                    control,
                )?;
                copy_float_tuples(
                    $default,
                    TupleMap {
                        indices: None,
                        lanes,
                        remap: false,
                    },
                    spatial,
                    self.conversion,
                    &mut default,
                    c[2],
                    control,
                )?;
                let (bytes, allocations) = backing_totals([
                    finish(&indices, c[0])?,
                    values.finish(c[1])?,
                    default.finish(c[2])?,
                ])?;
                (
                    StoredAttributePayload::$variant {
                        indices,
                        values,
                        default,
                    },
                    bytes,
                    allocations,
                )
            }};
        }
        Ok(match attribute.payload.as_ref() {
            StoredAttributePayload::DenseF32(values) => dense_float!(values, DenseF32),
            StoredAttributePayload::DenseF64(values) => dense_float!(values, DenseF64),
            StoredAttributePayload::DenseU32(values) => dense!(values, DenseU32),
            StoredAttributePayload::DenseI32(values) => dense!(values, DenseI32),
            StoredAttributePayload::SparseF32 {
                indices,
                values,
                default,
            } => sparse_float!(indices, values, default, SparseF32),
            StoredAttributePayload::SparseF64 {
                indices,
                values,
                default,
            } => sparse_float!(indices, values, default, SparseF64),
            StoredAttributePayload::SparseU32 {
                indices,
                values,
                default,
            } => sparse!(indices, values, default, SparseU32),
            StoredAttributePayload::SparseI32 {
                indices,
                values,
                default,
            } => sparse!(indices, values, default, SparseI32),
        })
    }

    fn retain_topology<O, PP, U, D>(
        self,
        primitive: &StoredPrimitive,
        execution: &mut StoreOutputExecution<'_, O, PP, U, D>,
    ) -> Result<SharedRetainedStorage<StoredTopologyPayload>, StoreRuntimeError<D>>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        D: Copy + Debug + Send + Sync + 'static,
    {
        if primitive.polygon_face_sizes().is_some() {
            return Err(StoreRuntimeError::ConstructionInvariantUnverified);
        }
        let source = primitive.indices();
        let count = source.map_or(primitive.corner_count as usize, <[u32]>::len);
        let capacity = capacity::<u32>(count).map_err(StoreRuntimeError::Plan)?;
        execution
            .try_retain_storage::<_, Infallible, 1>([capacity], count as u64, 0, |control| {
                let built: BuildResult<_, StoreRuntimeError<D>> = (|| {
                    let mut values = GeometryU32Pool::allocate(capacity)?;
                    let indices = values.append_indices(
                        capacity,
                        primitive.vertex_count,
                        (0..count).map(|corner| {
                            let origin = corner_ordinal(corner, true)
                                .ok_or(TypedStorageBuildError::Invariant)?;
                            match source {
                                Some(values) => values
                                    .get(origin)
                                    .copied()
                                    .ok_or(TypedStorageBuildError::Invariant),
                                None => u32::try_from(origin)
                                    .map_err(|_| TypedStorageBuildError::Invariant),
                            }
                        }),
                        control,
                    )?;
                    let (bytes, allocations) = finish(&values, capacity)?;
                    Ok((
                        StoredTopologyPayload {
                            values,
                            indices: Some(indices),
                            polygon_boundaries: None,
                        },
                        bytes,
                        allocations,
                    ))
                })();
                built.map_err(|error| StoreOutputStorageBuildError::Runtime(map_build(error)))
            })
            .map_err(StoreOutputStorageBuildError::into_runtime)
    }

    /// Compare complete field slices and source-primitive streams, independently of allocation order.
    pub(in crate::canonical_scene::store) fn validate_correspondence<
        C: TypedStorageValidationControl,
    >(
        self,
        actual: &GeometryStorage,
        control: &mut C,
    ) -> Result<bool, C::Error> {
        if self.source.logical_meshes.len() != actual.logical_meshes.len()
            || self.source.primitives.len() != actual.primitives.len()
            || self.source.attributes.len() != actual.attributes.len()
            || self.source.mesh_instances.len() != actual.mesh_instances.len()
            || self.source.names.len() != actual.names.len()
        {
            return Ok(false);
        }
        for primitive in &self.source.primitives {
            let Some(Some((attributes, flip))) =
                control.run_unit(|| owner(self.source, primitive, self.conversion))?
            else {
                return Ok(false);
            };
            for index in attributes {
                let attribute = &self.source.attributes[index];
                let row = &actual.attributes[index];
                if control.run_unit(|| {
                    row.semantic == attribute.semantic
                        && row.tangent_conventions == attribute.tangent_conventions
                        && row.domain == attribute.domain
                        && row.lanes == attribute.lanes
                        && row.element_count == attribute.element_count
                })? != Some(true)
                {
                    return Ok(false);
                }
                if !self.compare_payload(attribute, row.payload.as_ref(), flip, control)? {
                    return Ok(false);
                }
            }
        }
        for (source, row) in self.source.primitives.iter().zip(&actual.primitives) {
            let expected_indices = source.indices().map(<[u32]>::len).or_else(|| {
                needs_implicit_indices(source, self.conversion)
                    .then_some(source.corner_count as usize)
            });
            if control.run_unit(|| {
                source.topology == row.topology
                    && source.vertex_count == row.vertex_count
                    && source.corner_count == row.corner_count
                    && source.face_count == row.face_count
                    && source.material == row.material
                    && source.attributes == row.attributes
                    && source.polygon_face_sizes().map(<[u32]>::len)
                        == row.polygon_face_sizes().map(<[u32]>::len)
                    && expected_indices == row.indices().map(<[u32]>::len)
                    && row.topology_payload().is_some()
                        == (source.topology_payload().is_some() || expected_indices.is_some())
            })? != Some(true)
            {
                return Ok(false);
            }
            if let (Some(source), Some(target)) =
                (source.polygon_face_sizes(), row.polygon_face_sizes())
            {
                for (&source, &target) in source.iter().zip(target) {
                    if control.run_unit(|| source == target)? != Some(true) {
                        return Ok(false);
                    }
                }
            }
            if let Some(values) = row.indices() {
                let source_indices = source.indices();
                for (corner, &value) in values.iter().enumerate() {
                    if control.run_unit(|| {
                        let Some(origin) =
                            corner_ordinal(corner, flip_triangles(source, self.conversion))
                        else {
                            return false;
                        };
                        source_indices.map_or_else(
                            || u32::try_from(origin).ok(),
                            |indices| indices.get(origin).copied(),
                        ) == Some(value)
                    })? != Some(true)
                    {
                        return Ok(false);
                    }
                }
            }
        }
        for (source, row) in self
            .source
            .logical_meshes
            .iter()
            .zip(&actual.logical_meshes)
        {
            if control
                .run_unit(|| source.primitives == row.primitives && source.name == row.name)?
                != Some(true)
            {
                return Ok(false);
            }
        }
        for (source, row) in self
            .source
            .mesh_instances
            .iter()
            .zip(&actual.mesh_instances)
        {
            if control.run_unit(|| {
                source.owner_node == row.owner_node && source.logical_mesh == row.logical_mesh
            })? != Some(true)
            {
                return Ok(false);
            }
        }
        for (&source, &byte) in self.source.names.iter().zip(&actual.names) {
            if control.run_unit(|| source == byte)? != Some(true) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn compare_payload<C: TypedStorageValidationControl>(
        self,
        attribute: &StoredAttribute,
        actual_payload: &StoredAttributePayload,
        flip: bool,
        control: &mut C,
    ) -> Result<bool, C::Error> {
        let lanes = attribute.lanes;
        let remap = flip && attribute.domain == AttributeDomain::Corner;
        let Some(spatial) = spatial_tuple(attribute) else {
            return Ok(false);
        };
        let map = TupleMap {
            indices: None,
            lanes,
            remap,
        };
        macro_rules! compare {
            ($source:expr, $actual:expr, $map:expr) => {
                if !compare_tuples($source, $actual, $map, control)? {
                    return Ok(false);
                }
            };
        }
        macro_rules! sparse {
            ($si:expr, $sv:expr, $sd:expr, $ai:expr, $av:expr, $ad:expr) => {{
                if !compare_sparse_indices($si, $ai, remap, control)? {
                    return Ok(false);
                }
                compare!(
                    $sv,
                    $av,
                    TupleMap {
                        indices: Some($si),
                        ..map
                    }
                );
                compare!(
                    $sd,
                    $ad,
                    TupleMap {
                        indices: None,
                        lanes,
                        remap: false
                    }
                );
            }};
        }
        macro_rules! compare_float {
            ($source:expr, $actual:expr, $map:expr) => {
                if !compare_float_tuples($source, $actual, $map, spatial, self.conversion, control)?
                {
                    return Ok(false);
                }
            };
        }
        macro_rules! sparse_float {
            ($si:expr, $sv:expr, $sd:expr, $ai:expr, $av:expr, $ad:expr) => {{
                if !compare_sparse_indices($si, $ai, remap, control)? {
                    return Ok(false);
                }
                compare_float!(
                    $sv,
                    $av,
                    TupleMap {
                        indices: Some($si),
                        ..map
                    }
                );
                compare_float!(
                    $sd,
                    $ad,
                    TupleMap {
                        indices: None,
                        lanes,
                        remap: false
                    }
                );
            }};
        }
        match (attribute.payload.as_ref(), actual_payload) {
            (
                StoredAttributePayload::DenseF32(source),
                StoredAttributePayload::DenseF32(target),
            ) => compare_float!(source, target, map),
            (
                StoredAttributePayload::DenseF64(source),
                StoredAttributePayload::DenseF64(target),
            ) => compare_float!(source, target, map),
            (
                StoredAttributePayload::DenseU32(source),
                StoredAttributePayload::DenseU32(target),
            ) => compare!(source, target, map),
            (
                StoredAttributePayload::DenseI32(source),
                StoredAttributePayload::DenseI32(target),
            ) => compare!(source, target, map),
            (
                StoredAttributePayload::SparseF32 {
                    indices: si,
                    values: sv,
                    default: sd,
                },
                StoredAttributePayload::SparseF32 {
                    indices: ai,
                    values: av,
                    default: ad,
                },
            ) => sparse_float!(si, sv, sd, ai, av, ad),
            (
                StoredAttributePayload::SparseF64 {
                    indices: si,
                    values: sv,
                    default: sd,
                },
                StoredAttributePayload::SparseF64 {
                    indices: ai,
                    values: av,
                    default: ad,
                },
            ) => sparse_float!(si, sv, sd, ai, av, ad),
            (
                StoredAttributePayload::SparseU32 {
                    indices: si,
                    values: sv,
                    default: sd,
                },
                StoredAttributePayload::SparseU32 {
                    indices: ai,
                    values: av,
                    default: ad,
                },
            ) => sparse!(si, sv, sd, ai, av, ad),
            (
                StoredAttributePayload::SparseI32 {
                    indices: si,
                    values: sv,
                    default: sd,
                },
                StoredAttributePayload::SparseI32 {
                    indices: ai,
                    values: av,
                    default: ad,
                },
            ) => sparse!(si, sv, sd, ai, av, ad),
            _ => return Ok(false),
        }
        Ok(true)
    }
}

fn map_build<D>(error: TypedStorageBuildError<StoreRuntimeError<D>>) -> StoreRuntimeError<D> {
    match error {
        TypedStorageBuildError::AllocationFailed => StoreRuntimeError::BatchAllocationFailed,
        TypedStorageBuildError::Capacity(error) => StoreRuntimeError::Plan(error.into()),
        TypedStorageBuildError::Invariant => StoreRuntimeError::ConstructionInvariantUnverified,
        TypedStorageBuildError::Control(error) => error,
    }
}

fn capacity<T>(count: usize) -> Result<CapacityPlan, StorePlanError> {
    CapacityPlan::for_type::<T>(0, 0, count).map_err(StorePlanError::Capacity)
}
fn plan_overflow<E>() -> GeometrySpacePlanError<E> {
    GeometrySpacePlanError::Plan(StorePlanError::SizeOverflow)
}
fn sum_counts<const N: usize>(counts: [usize; N]) -> Result<u64, StorePlanError> {
    counts.into_iter().try_fold(0_u64, |sum, count| {
        sum.checked_add(u64::try_from(count).map_err(|_| StorePlanError::SizeOverflow)?)
            .ok_or(StorePlanError::SizeOverflow)
    })
}
fn add_work(work: &mut u64, count: usize) -> Result<(), StorePlanError> {
    *work = work
        .checked_add(u64::try_from(count).map_err(|_| StorePlanError::SizeOverflow)?)
        .ok_or(StorePlanError::SizeOverflow)?;
    Ok(())
}
fn flip_triangles(primitive: &StoredPrimitive, conversion: SpaceConversion) -> bool {
    conversion.reverse_winding() && primitive.topology == TopologyKind::TriangleList
}
fn needs_implicit_indices(primitive: &StoredPrimitive, conversion: SpaceConversion) -> bool {
    flip_triangles(primitive, conversion)
        && primitive.indices().is_none()
        && primitive.corner_count != 0
}
fn owner(
    source: &GeometryStorage,
    primitive: &StoredPrimitive,
    conversion: SpaceConversion,
) -> Option<(std::ops::Range<usize>, bool)> {
    Some((
        primitive.attributes.checked(source.attributes.len())?,
        flip_triangles(primitive, conversion),
    ))
}
fn spatial_tuple(attribute: &StoredAttribute) -> Option<Option<SpatialTuple>> {
    let spatial = match attribute.semantic {
        StoredAttributeSemantic::Position if attribute.lanes == 3 => Some(SpatialTuple::Point),
        StoredAttributeSemantic::Normal if attribute.lanes == 3 => Some(SpatialTuple::Direction),
        StoredAttributeSemantic::Tangent if attribute.lanes == 4 => Some(SpatialTuple::Tangent),
        StoredAttributeSemantic::Position
        | StoredAttributeSemantic::Normal
        | StoredAttributeSemantic::Tangent => return None,
        _ => None,
    };
    (attribute.lanes != 0).then_some(spatial)
}
fn changed_spatial(
    attribute: &StoredAttribute,
    conversion: SpaceConversion,
) -> Option<Option<SpatialTuple>> {
    let spatial = spatial_tuple(attribute)?;
    let changes_direction = conversion.source().handedness() != conversion.target().handedness()
        || conversion.source().up_axis() != conversion.target().up_axis()
        || conversion.source().front_axis() != conversion.target().front_axis();
    Some(spatial.filter(|spatial| match spatial {
        SpatialTuple::Point => conversion.changes_coordinates(),
        SpatialTuple::Direction | SpatialTuple::Tangent => changes_direction,
    }))
}
fn attribute_work(attribute: &StoredAttribute) -> Option<u64> {
    let lanes = usize::from(attribute.lanes);
    if lanes == 0 {
        return None;
    }
    macro_rules! dense {
        ($values:expr) => {
            ($values.len() == (attribute.element_count as usize).checked_mul(lanes)?)
                .then_some(u64::from(attribute.element_count))
        };
    }
    macro_rules! sparse {
        ($indices:expr, $values:expr, $default:expr) => {{
            if $indices.len().checked_mul(lanes)? != $values.len() || $default.len() != lanes {
                return None;
            }
            u64::try_from($indices.len())
                .ok()?
                .checked_mul(2)?
                .checked_add(1)
        }};
    }
    match attribute.payload.as_ref() {
        StoredAttributePayload::DenseF32(values) => dense!(values),
        StoredAttributePayload::DenseF64(values) => dense!(values),
        StoredAttributePayload::DenseU32(values) => dense!(values),
        StoredAttributePayload::DenseI32(values) => dense!(values),
        StoredAttributePayload::SparseF32 {
            indices,
            values,
            default,
        } => sparse!(indices, values, default),
        StoredAttributePayload::SparseF64 {
            indices,
            values,
            default,
        } => sparse!(indices, values, default),
        StoredAttributePayload::SparseU32 {
            indices,
            values,
            default,
        } => sparse!(indices, values, default),
        StoredAttributePayload::SparseI32 {
            indices,
            values,
            default,
        } => sparse!(indices, values, default),
    }
}
fn payload_capacities(
    payload: &StoredAttributePayload,
) -> Result<[CapacityPlan; 3], StorePlanError> {
    macro_rules! dense {
        ($values:expr, $scalar:ty) => {
            [
                capacity::<u32>(0)?,
                capacity::<$scalar>($values.len())?,
                capacity::<$scalar>(0)?,
            ]
        };
    }
    macro_rules! sparse {
        ($indices:expr, $values:expr, $default:expr, $scalar:ty) => {
            [
                capacity::<u32>($indices.len())?,
                capacity::<$scalar>($values.len())?,
                capacity::<$scalar>($default.len())?,
            ]
        };
    }
    Ok(match payload {
        StoredAttributePayload::DenseF32(values) => dense!(values, f32),
        StoredAttributePayload::DenseF64(values) => dense!(values, f64),
        StoredAttributePayload::DenseU32(values) => dense!(values, u32),
        StoredAttributePayload::DenseI32(values) => dense!(values, i32),
        StoredAttributePayload::SparseF32 {
            indices,
            values,
            default,
        } => sparse!(indices, values, default, f32),
        StoredAttributePayload::SparseF64 {
            indices,
            values,
            default,
        } => sparse!(indices, values, default, f64),
        StoredAttributePayload::SparseU32 {
            indices,
            values,
            default,
        } => sparse!(indices, values, default, u32),
        StoredAttributePayload::SparseI32 {
            indices,
            values,
            default,
        } => sparse!(indices, values, default, i32),
    })
}

/// Width dispatch stays private to this conversion; storage and Scene have one scalar family.
trait SpatialFloat: FiniteScalar {
    type Bits: Eq;
    fn bits(self) -> Self::Bits;
    fn convert(
        conversion: SpaceConversion,
        spatial: SpatialTuple,
        tuple: &[Self],
    ) -> Result<[Self; 4], NumericConversionError>;
}

impl SpatialFloat for f32 {
    type Bits = u32;
    fn bits(self) -> Self::Bits {
        self.to_bits()
    }
    fn convert(
        conversion: SpaceConversion,
        spatial: SpatialTuple,
        tuple: &[f32],
    ) -> Result<[f32; 4], NumericConversionError> {
        let xyz = [tuple[0], tuple[1], tuple[2]];
        let xyz = match spatial {
            SpatialTuple::Point => conversion.point(xyz)?,
            _ => conversion.direction(xyz)?,
        };
        let w = if matches!(spatial, SpatialTuple::Tangent) {
            if conversion.determinant_sign() < 0 {
                -tuple[3]
            } else {
                tuple[3]
            }
        } else {
            0.0
        };
        Ok([xyz[0], xyz[1], xyz[2], w])
    }
}

impl SpatialFloat for f64 {
    type Bits = u64;
    fn bits(self) -> Self::Bits {
        self.to_bits()
    }
    fn convert(
        conversion: SpaceConversion,
        spatial: SpatialTuple,
        tuple: &[f64],
    ) -> Result<[f64; 4], NumericConversionError> {
        let xyz = [tuple[0], tuple[1], tuple[2]];
        let xyz = match spatial {
            SpatialTuple::Point => conversion.point_f64(xyz)?,
            _ => conversion.direction_f64(xyz)?,
        };
        let w = if matches!(spatial, SpatialTuple::Tangent) {
            if conversion.determinant_sign() < 0 {
                -tuple[3]
            } else {
                tuple[3]
            }
        } else {
            0.0
        };
        Ok([xyz[0], xyz[1], xyz[2], w])
    }
}

fn corner_ordinal(corner: usize, remap: bool) -> Option<usize> {
    if !remap {
        return Some(corner);
    }
    match corner % 3 {
        1 => corner.checked_add(1),
        2 => corner.checked_sub(1),
        _ => Some(corner),
    }
}

/// Only two adjacent explicit entries within one triangle can exchange sorted order.
fn sparse_ordinal(ids: &[u32], ordinal: usize, remap: bool) -> Option<usize> {
    let id = *ids.get(ordinal)?;
    if remap {
        if id % 3 == 1 && ids.get(ordinal.checked_add(1)?) == id.checked_add(1).as_ref() {
            return ordinal.checked_add(1);
        }
        if id % 3 == 2
            && ordinal != 0
            && ids.get(ordinal - 1).and_then(|id| id.checked_add(1)) == Some(id)
        {
            return Some(ordinal - 1);
        }
    }
    Some(ordinal)
}

#[derive(Clone, Copy)]
struct TupleMap<'a> {
    indices: Option<&'a [u32]>,
    lanes: u8,
    remap: bool,
}
impl TupleMap<'_> {
    fn get<T>(self, values: &[T], ordinal: usize) -> Option<&[T]> {
        let origin = match self.indices {
            Some(ids) => sparse_ordinal(ids, ordinal, self.remap)?,
            None => corner_ordinal(ordinal, self.remap)?,
        };
        let lanes = usize::from(self.lanes);
        let start = origin.checked_mul(lanes)?;
        values.get(start..start.checked_add(lanes)?)
    }
}

fn room<T, E>(values: &Vec<T>, capacity: CapacityPlan, count: usize) -> BuildResult<(), E> {
    let end = values
        .len()
        .checked_add(count)
        .ok_or(TypedStorageBuildError::Invariant)?;
    if end > capacity.desired_capacity() || end > values.capacity() {
        return Err(TypedStorageBuildError::Invariant);
    }
    Ok(())
}
fn copy_tuples<T: Copy, C: TypedStorageBuildControl>(
    values: &[T],
    map: TupleMap<'_>,
    output: &mut Vec<T>,
    capacity: CapacityPlan,
    control: &mut C,
) -> BuildResult<(), C::Error> {
    let lanes = usize::from(map.lanes);
    for ordinal in 0..values.len() / lanes {
        room(output, capacity, lanes)?;
        control
            .run_unit(|| {
                output.extend_from_slice(
                    map.get(values, ordinal)
                        .ok_or(TypedStorageBuildError::Invariant)?,
                );
                Ok(())
            })
            .map_err(TypedStorageBuildError::Control)??;
    }
    Ok(())
}
fn copy_float_tuples<T: SpatialFloat, C: TypedStorageBuildControl>(
    values: &[T],
    map: TupleMap<'_>,
    spatial: Option<SpatialTuple>,
    conversion: SpaceConversion,
    output: &mut FiniteScalarPool<T>,
    capacity: CapacityPlan,
    control: &mut C,
) -> BuildResult<(), C::Error> {
    let lanes = usize::from(map.lanes);
    for ordinal in 0..values.len() / lanes {
        control
            .run_unit(|| {
                let tuple = map
                    .get(values, ordinal)
                    .ok_or(TypedStorageBuildError::Invariant)?;
                match spatial {
                    Some(spatial) => output.try_extend_tuple(
                        &T::convert(conversion, spatial, tuple)
                            .map_err(|_| TypedStorageBuildError::Invariant)?[..lanes],
                        capacity,
                    ),
                    None => output.try_extend_tuple(tuple, capacity),
                }
                .map_err(|_| TypedStorageBuildError::Invariant)
            })
            .map_err(TypedStorageBuildError::Control)??;
    }
    Ok(())
}
fn copy_sparse_indices<C: TypedStorageBuildControl>(
    ids: &[u32],
    element_count: u32,
    remap: bool,
    output: &mut Vec<u32>,
    capacity: CapacityPlan,
    control: &mut C,
) -> BuildResult<(), C::Error> {
    let mut previous = None;
    for ordinal in 0..ids.len() {
        room(output, capacity, 1)?;
        control
            .run_unit(|| {
                let source =
                    sparse_ordinal(ids, ordinal, remap).ok_or(TypedStorageBuildError::Invariant)?;
                let id = corner_ordinal(ids[source] as usize, remap)
                    .and_then(|id| u32::try_from(id).ok())
                    .ok_or(TypedStorageBuildError::Invariant)?;
                if id >= element_count || previous.is_some_and(|previous| previous >= id) {
                    return Err(TypedStorageBuildError::Invariant);
                }
                output.push(id);
                previous = Some(id);
                Ok(())
            })
            .map_err(TypedStorageBuildError::Control)??;
    }
    Ok(())
}
fn compare_sparse_indices<C: TypedStorageValidationControl>(
    source: &[u32],
    actual: &[u32],
    remap: bool,
    control: &mut C,
) -> Result<bool, C::Error> {
    if source.len() != actual.len() {
        return Ok(false);
    }
    for (ordinal, &actual) in actual.iter().enumerate() {
        if control.run_unit(|| {
            sparse_ordinal(source, ordinal, remap)
                .and_then(|ordinal| corner_ordinal(source[ordinal] as usize, remap))
                .and_then(|value| u32::try_from(value).ok())
                == Some(actual)
        })? != Some(true)
        {
            return Ok(false);
        }
    }
    Ok(true)
}
fn compare_tuples<T: Copy + Eq, C: TypedStorageValidationControl>(
    source: &[T],
    actual: &[T],
    map: TupleMap<'_>,
    control: &mut C,
) -> Result<bool, C::Error> {
    let lanes = usize::from(map.lanes);
    if lanes == 0 || source.len() != actual.len() || !actual.len().is_multiple_of(lanes) {
        return Ok(false);
    }
    for (ordinal, tuple) in actual.chunks_exact(lanes).enumerate() {
        if control.run_unit(|| map.get(source, ordinal) == Some(tuple))? != Some(true) {
            return Ok(false);
        }
    }
    Ok(true)
}
fn compare_float_tuples<T: SpatialFloat, C: TypedStorageValidationControl>(
    source: &[T],
    actual: &[T],
    map: TupleMap<'_>,
    spatial: Option<SpatialTuple>,
    conversion: SpaceConversion,
    control: &mut C,
) -> Result<bool, C::Error> {
    let lanes = usize::from(map.lanes);
    if lanes == 0 || source.len() != actual.len() || !actual.len().is_multiple_of(lanes) {
        return Ok(false);
    }
    for (ordinal, tuple) in actual.chunks_exact(lanes).enumerate() {
        if control.run_unit(|| {
            let Some(expected) = map.get(source, ordinal) else {
                return false;
            };
            match spatial {
                Some(spatial) => T::convert(conversion, spatial, expected).is_ok_and(|expected| {
                    expected[..lanes]
                        .iter()
                        .map(|value| value.bits())
                        .eq(tuple.iter().map(|value| value.bits()))
                }),
                None => expected
                    .iter()
                    .map(|value| value.bits())
                    .eq(tuple.iter().map(|value| value.bits())),
            }
        })? != Some(true)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests;
