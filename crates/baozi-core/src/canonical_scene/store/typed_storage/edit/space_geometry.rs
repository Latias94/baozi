use std::convert::Infallible;
use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::{
    SharedOutputStorage, StoreOutputStorage, StoreOutputStorageBuildError, UniqueOutputStorage,
};
use baozi_operation::{
    CapacityPlan, OperationOwner, ProgressPhase, ProgressUnit, StorePlanError, StoreRuntimeError,
};

use crate::attribute::AttributeDomain;
use crate::geometry::TopologyKind;
use crate::space_conversion::{NumericConversionError, SpaceConversion};

use super::super::build::{
    BuildResult, TypedStorageBuildControl, TypedStorageBuildError, allocate, backing_bytes, finish,
    push,
};
use super::super::finite::{FiniteScalar, FiniteScalarPool};
use super::super::indices::{
    AttributeBlockChanges, GeometryIndexOutOfRange, GeometryIndexWriteError, GeometryU32Pool,
    PrimitiveFieldChanges, StoredAttributeBlock, StoredTopologyPayload,
};
use super::super::{
    GeometryChanges, GeometryStorage, PrimitiveRowChange, StoredAttribute, StoredAttributePayload,
    StoredAttributeSemantic, StoredPrimitive,
};
use super::GeometryEditBuildError;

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
    Plan(StorePlanError),
    Invariant,
}

#[derive(Clone, Copy)]
pub(in crate::canonical_scene::store) struct GeometrySpacePlan<'a> {
    source: &'a GeometryStorage,
    conversion: SpaceConversion,
    row_capacity: Option<CapacityPlan>,
    changed_primitives: usize,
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
        for (index, primitive) in source.primitives().iter().enumerate() {
            control
                .run_unit(|| -> Result<(), GeometrySpacePlanError<C::Error>> {
                    if conversion.reverse_winding()
                        && primitive.face_count != 0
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
                    Ok(())
                })
                .map_err(GeometrySpacePlanError::Control)??;
        }
        let mut changed_primitives = 0;
        let mut index = 0;
        for (primitive_index, primitive) in source.primitives().iter().enumerate() {
            let mut changed = flip_triangles(primitive, conversion) && primitive.corner_count != 0;
            if primitive.attributes().is_empty() {
                control
                    .run_unit(|| ())
                    .map_err(GeometrySpacePlanError::Control)?;
            }
            for attribute in primitive.attributes() {
                let spatial = control
                    .run_unit(|| -> Result<_, GeometrySpacePlanError<C::Error>> {
                        validate_attribute_shape(attribute)
                            .ok_or(GeometrySpacePlanError::Invariant)?;
                        spatial_tuple(attribute).ok_or(GeometrySpacePlanError::Invariant)
                    })
                    .map_err(GeometrySpacePlanError::Control)??;
                if let Some(spatial) = spatial {
                    let values_changed =
                        converted_values_changed(attribute, spatial, conversion, index, control)?;
                    changed |= values_changed && spatial_changes(spatial, conversion);
                    if values_changed && matches!(spatial, SpatialTuple::Point) {
                        qualify_rounded_faces(
                            primitive,
                            primitive_index,
                            attribute,
                            index,
                            conversion,
                            control,
                        )?;
                    }
                }
                index = index
                    .checked_add(1)
                    .ok_or(GeometrySpacePlanError::Invariant)?;
            }
            changed_primitives += usize::from(changed);
        }
        let row_capacity = match changed_primitives {
            0 | 1 => None,
            count if count == source.primitives().len() => Some(
                capacity::<PrimitiveFieldChanges>(count).map_err(GeometrySpacePlanError::Plan)?,
            ),
            count => {
                Some(capacity::<PrimitiveRowChange>(count).map_err(GeometrySpacePlanError::Plan)?)
            }
        };
        Ok(Self {
            source,
            conversion,
            row_capacity,
            changed_primitives,
        })
    }

    pub(in crate::canonical_scene::store) fn retain<O, PP, U, D>(
        self,
        storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
    ) -> Result<GeometryChanges, GeometryEditBuildError<D>>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        D: Copy + Debug + Send + Sync + 'static,
    {
        let source = self.source.primitives();
        let mut stats = source.stats();
        let Some(capacity) = self.row_capacity else {
            if self.changed_primitives == 0 {
                return Ok(GeometryChanges::Unchanged);
            }
            for (row, primitive) in source.iter().enumerate() {
                if let Some(fields) = self.retain_if_changed(row, primitive, storage)? {
                    stats = stats
                        .with_changed(primitive, &fields)
                        .ok_or(StoreRuntimeError::ConstructionInvariantUnverified)?;
                    return Ok(GeometryChanges::Single { row, fields, stats });
                }
            }
            return Err(StoreRuntimeError::ConstructionInvariantUnverified.into());
        };
        if self.changed_primitives == source.len() {
            let fields = storage.build_inline_prepared::<_, _, GeometryIndexOutOfRange, 1>(
                [capacity],
                0,
                |storage| {
                    let mut fields = allocate(capacity).map_err(map_build)?;
                    for (row, primitive) in source.iter().enumerate() {
                        let changed = self
                            .retain_if_changed(row, primitive, storage)?
                            .ok_or(StoreRuntimeError::ConstructionInvariantUnverified)?;
                        stats = stats
                            .with_changed(primitive, &changed)
                            .ok_or(StoreRuntimeError::ConstructionInvariantUnverified)?;
                        push(&mut fields, capacity, changed, storage.execution())
                            .map_err(map_build)?;
                    }
                    let bytes = finish(&fields, capacity).map_err(map_build)?;
                    Ok((fields, bytes))
                },
                |prepared, _| Ok(prepared),
            )?;
            Ok(GeometryChanges::Bulk { fields, stats })
        } else {
            let rows = storage.build_inline_prepared::<_, _, GeometryIndexOutOfRange, 1>(
                [capacity],
                0,
                |storage| {
                    let mut rows = allocate(capacity).map_err(map_build)?;
                    for (row, primitive) in source.iter().enumerate() {
                        if let Some(fields) = self.retain_if_changed(row, primitive, storage)? {
                            stats = stats
                                .with_changed(primitive, &fields)
                                .ok_or(StoreRuntimeError::ConstructionInvariantUnverified)?;
                            push(
                                &mut rows,
                                capacity,
                                PrimitiveRowChange { row, fields },
                                storage.execution(),
                            )
                            .map_err(map_build)?;
                        }
                    }
                    let bytes = finish(&rows, capacity).map_err(map_build)?;
                    Ok((rows, bytes))
                },
                |prepared, _| Ok(prepared),
            )?;
            Ok(GeometryChanges::Batch { rows, stats })
        }
    }

    fn retain_if_changed<O, PP, U, D>(
        self,
        row: usize,
        primitive: &StoredPrimitive,
        storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
    ) -> Result<Option<PrimitiveFieldChanges>, GeometryEditBuildError<D>>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        D: Copy + Debug + Send + Sync + 'static,
    {
        let flip = storage.execution().run_unit(|| {
            flip_triangles(primitive, self.conversion) && primitive.corner_count != 0
        })?;
        if !flip {
            for (local, attribute) in primitive.primary().attributes().iter().enumerate() {
                if self
                    .values_changed(attribute, storage.execution())
                    .map_err(map_build)?
                {
                    return self
                        .retain_fields(row, primitive, Some(local), storage)
                        .map(Some);
                }
            }
            return Ok(None);
        }
        self.retain_fields(row, primitive, None, storage).map(Some)
    }

    fn retain_fields<O, PP, U, D>(
        self,
        row: usize,
        primitive: &StoredPrimitive,
        first_changed: Option<usize>,
        storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
    ) -> Result<PrimitiveFieldChanges, GeometryEditBuildError<D>>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        D: Copy + Debug + Send + Sync + 'static,
    {
        let flip = flip_triangles(primitive, self.conversion);
        let primary = if primitive.primary().attributes().is_empty() {
            None
        } else {
            let capacity = capacity::<StoredAttribute>(primitive.primary().attributes().len())
                .map_err(StoreRuntimeError::Plan)?;
            let attributes = storage
                .build_inline_prepared::<_, _, Infallible, 1>(
                    [capacity],
                    0,
                    |storage| {
                        self.retain_attributes(
                            primitive.primary(),
                            capacity,
                            flip,
                            first_changed,
                            storage,
                        )
                        .map_err(StoreOutputStorageBuildError::Runtime)
                    },
                    |prepared, _| Ok(prepared),
                )
                .map_err(StoreOutputStorageBuildError::into_runtime)?;
            Some(AttributeBlockChanges {
                attributes,
                names: None,
            })
        };
        let secondary = match primitive.secondary() {
            Some(owner) => self.retain_secondary(owner.as_ref(), flip, storage)?,
            None => None,
        };
        let topology = if flip && primitive.corner_count != 0 {
            Some(Some(self.retain_topology(row, primitive, storage)?))
        } else {
            None
        };
        Ok(storage.execution().run_unit(|| PrimitiveFieldChanges {
            row: primitive.view(),
            primary,
            secondary,
            topology,
        })?)
    }

    fn retain_attributes<O, PP, U, D>(
        self,
        source: &StoredAttributeBlock,
        capacity: CapacityPlan,
        flip: bool,
        first_changed: Option<usize>,
        storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
    ) -> Result<(Vec<StoredAttribute>, u64), StoreRuntimeError<D>>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        D: Copy + Debug + Send + Sync + 'static,
    {
        let mut attributes = allocate(capacity).map_err(map_build)?;
        for (local, attribute) in source.attributes().iter().enumerate() {
            let known_change = match first_changed {
                Some(first) if local <= first => Some(local == first),
                _ => None,
            };
            let payload = self.retain_payload(attribute, flip, known_change, storage)?;
            push(
                &mut attributes,
                capacity,
                StoredAttribute {
                    semantic: attribute.semantic,
                    tangent_conventions: attribute.tangent_conventions,
                    source_origin: attribute.source_origin,
                    domain: attribute.domain,
                    lanes: attribute.lanes,
                    element_count: attribute.element_count,
                    payload,
                },
                storage.execution(),
            )
            .map_err(map_build)?;
        }
        let bytes = finish(&attributes, capacity).map_err(map_build)?;
        Ok((attributes, bytes))
    }

    fn retain_secondary<O, PP, U, D>(
        self,
        source: &StoredAttributeBlock,
        flip: bool,
        storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
    ) -> Result<Option<Vec<StoredAttribute>>, StoreRuntimeError<D>>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        D: Copy + Debug + Send + Sync + 'static,
    {
        // Only the primary prefix has spatial semantics. Triangle winding preserves Face order.
        let mut projects_corners = false;
        if flip {
            for attribute in source.attributes() {
                projects_corners = storage.execution().run_unit(|| {
                    attribute.domain == AttributeDomain::Corner && attribute.element_count != 0
                })?;
                if projects_corners {
                    break;
                }
            }
        }
        if !projects_corners {
            return Ok(None);
        }
        let capacity = capacity::<StoredAttribute>(source.attributes().len())
            .map_err(StoreRuntimeError::Plan)?;
        storage
            .build_inline_prepared::<_, _, Infallible, 1>(
                [capacity],
                0,
                |storage| {
                    self.retain_attributes(source, capacity, flip, None, storage)
                        .map_err(StoreOutputStorageBuildError::Runtime)
                },
                |prepared, _| Ok(prepared),
            )
            .map(Some)
            .map_err(StoreOutputStorageBuildError::into_runtime)
    }

    fn values_changed<C: TypedStorageBuildControl>(
        self,
        attribute: &StoredAttribute,
        control: &mut C,
    ) -> BuildResult<bool, C::Error> {
        let spatial = control
            .run_unit(|| changed_spatial(attribute, self.conversion))
            .map_err(TypedStorageBuildError::Control)?
            .ok_or(TypedStorageBuildError::Invariant)?;
        let Some(spatial) = spatial else {
            return Ok(false);
        };
        converted_values_changed(attribute, spatial, self.conversion, 0, control).map_err(|error| {
            match error {
                GeometrySpacePlanError::Control(error) => TypedStorageBuildError::Control(error),
                _ => TypedStorageBuildError::Invariant,
            }
        })
    }

    fn retain_payload<O, PP, U, D>(
        self,
        attribute: &StoredAttribute,
        flip: bool,
        known_change: Option<bool>,
        storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
    ) -> Result<SharedOutputStorage<StoredAttributePayload>, StoreRuntimeError<D>>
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
        let changed = match known_change {
            Some(changed) => changed,
            None => self
                .values_changed(attribute, storage.execution())
                .map_err(map_build)?,
        };
        if !changed && !remap {
            return Ok(attribute.payload.share());
        }
        let spatial = spatial.filter(|_| changed);
        let capacities =
            payload_capacities(attribute.payload.as_ref()).map_err(StoreRuntimeError::Plan)?;
        storage
            .build_shared::<_, Infallible, 3>(capacities, 0, |control| {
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
    ) -> BuildResult<(StoredAttributePayload, u64), C::Error> {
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
                let bytes = finish(&values, c[1])?;
                (StoredAttributePayload::$variant(values), bytes)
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
                let bytes = values.finish(c[1])?;
                (StoredAttributePayload::$variant(values), bytes)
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
                let bytes = backing_bytes([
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
                let bytes = backing_bytes([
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
        row: usize,
        primitive: &StoredPrimitive,
        storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
    ) -> Result<UniqueOutputStorage<StoredTopologyPayload>, GeometryEditBuildError<D>>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        D: Copy + Debug + Send + Sync + 'static,
    {
        if primitive.polygon_face_sizes().is_some() {
            return Err(StoreRuntimeError::ConstructionInvariantUnverified.into());
        }
        let source = primitive.indices();
        let count = source.map_or(primitive.corner_count as usize, <[u32]>::len);
        let capacity = capacity::<u32>(count).map_err(StoreRuntimeError::Plan)?;
        storage.build_unique::<_, GeometryIndexOutOfRange, 1>([capacity], 0, |control| {
            let mut values = GeometryU32Pool::allocate(capacity).map_err(map_build)?;
            let indices = values
                .append_indices(
                    capacity,
                    row,
                    primitive.vertex_count,
                    (0..count).map(|corner| {
                        let origin = corner_ordinal(corner, true)
                            .ok_or(TypedStorageBuildError::Invariant)?;
                        let value = match source {
                            Some(values) => values
                                .get(origin)
                                .copied()
                                .ok_or(TypedStorageBuildError::Invariant),
                            None => {
                                u32::try_from(origin).map_err(|_| TypedStorageBuildError::Invariant)
                            }
                        }?;
                        Ok((origin, value))
                    }),
                    control,
                )
                .map_err(|error| match error {
                    GeometryIndexWriteError::Storage(error) => {
                        StoreOutputStorageBuildError::Runtime(map_build(error))
                    }
                    GeometryIndexWriteError::OutOfRange(error) => {
                        control.reject_construction(error)
                    }
                })?;
            let bytes = finish(&values, capacity).map_err(map_build)?;
            Ok((
                StoredTopologyPayload {
                    values,
                    indices: Some(indices),
                    polygon_boundaries: None,
                },
                bytes,
            ))
        })
    }
}

/// Replays a changed position payload's unit rounding before retaining the destination.
fn qualify_rounded_faces<C: TypedStorageBuildControl>(
    primitive: &StoredPrimitive,
    primitive_index: usize,
    attribute: &StoredAttribute,
    attribute_index: usize,
    conversion: SpaceConversion,
    control: &mut C,
) -> Result<(), GeometrySpacePlanError<C::Error>> {
    // Signed axis permutations alone are exact at both retained widths.
    if !conversion.rescales_lengths()
        || primitive.face_count == 0
        || !matches!(
            primitive.topology,
            TopologyKind::TriangleList
                | TopologyKind::TriangleStrip
                | TopologyKind::TriangleFan
                | TopologyKind::Polygons
        )
    {
        return Ok(());
    }
    if attribute.domain != AttributeDomain::Vertex {
        return Err(GeometrySpacePlanError::Invariant);
    }
    let indices = primitive.indices();
    let vertex = |corner: usize| {
        let vertex = match indices {
            Some(indices) => *indices
                .get(corner)
                .ok_or(GeometrySpacePlanError::Invariant)? as usize,
            None => corner,
        };
        if vertex >= attribute.element_count as usize {
            return Err(GeometrySpacePlanError::Invariant);
        }
        Ok(vertex)
    };
    let numeric = |source| GeometrySpacePlanError::Numeric {
        attribute: attribute_index,
        source,
    };
    let orientation = |face| {
        numeric(NumericConversionError::RoundedFaceOrientation {
            primitive: primitive_index,
            face,
        })
    };
    let f32_points = match attribute.payload.as_ref() {
        StoredAttributePayload::DenseF32(values) => (&**values, None),
        StoredAttributePayload::SparseF32 {
            indices,
            values,
            default,
        } => (&**values, Some((indices.as_slice(), &**default))),
        payload => {
            let (values, sparse) = match payload {
                StoredAttributePayload::DenseF64(values) => (&**values, None),
                StoredAttributePayload::SparseF64 {
                    indices,
                    values,
                    default,
                } => (&**values, Some((indices.as_slice(), &**default))),
                _ => return Err(GeometrySpacePlanError::Invariant),
            };
            let qualify = |control: &mut C, face, corners: [usize; 3]| {
                control
                    .run_bounded_unit(256, || {
                        let mut source = [[0.0; 3]; 3];
                        let mut rounded = source;
                        for (lane, corner) in corners.into_iter().enumerate() {
                            source[lane] = position_tuple(values, sparse, vertex(corner)?)
                                .ok_or(GeometrySpacePlanError::Invariant)?;
                            rounded[lane] = conversion.point_f64(source[lane]).map_err(numeric)?;
                        }
                        if !conversion.retains_f64_triangle_orientation(source, rounded) {
                            return Err(orientation(face));
                        }
                        Ok(())
                    })
                    .map_err(GeometrySpacePlanError::Control)?
            };
            if let Some(sizes) = primitive.polygon_face_sizes() {
                let mut start = 0;
                for (face, &size) in sizes.iter().enumerate() {
                    // Wider rings keep their existing F64 conversion behavior. Advance their
                    // corner offsets under the same control as the surrounding face traversal.
                    if size == 3 {
                        qualify(control, face, [start, start + 1, start + 2])?;
                        start += 3;
                    } else {
                        control
                            .run_unit(|| start += size as usize)
                            .map_err(GeometrySpacePlanError::Control)?;
                    }
                }
            } else {
                for face in 0..primitive.face_count as usize {
                    let corners = triangle_corners(primitive.topology, face)
                        .ok_or(GeometrySpacePlanError::Invariant)?;
                    qualify(control, face, corners)?;
                }
            }
            return Ok(());
        }
    };
    let pair = |corner| {
        let source = position_tuple(f32_points.0, f32_points.1, vertex(corner)?)
            .ok_or(GeometrySpacePlanError::Invariant)?;
        Ok((source, conversion.point(source).map_err(numeric)?))
    };
    let areas = |points: [([f32; 3], [f32; 3]); 3]| {
        conversion.triangle_areas(points.map(|point| point.0), points.map(|point| point.1))
    };
    let require_orientation = |face, expected, actual| {
        if SpaceConversion::retains_area_orientation(expected, actual) {
            Ok(())
        } else {
            Err(orientation(face))
        }
    };
    if let Some(boundaries) = primitive.polygon_face_sizes() {
        let mut start = 0;
        for (face, &size) in boundaries.iter().enumerate() {
            let end = start + size as usize;
            let check_edge = |edge, a: ([f32; 3], [f32; 3]), b: ([f32; 3], [f32; 3])| {
                if size > 3 && a.0 != b.0 && a.1 == b.1 {
                    return Err(numeric(
                        NumericConversionError::RoundedPolygonEdgeCollapse {
                            primitive: primitive_index,
                            face,
                            edge,
                        },
                    ));
                }
                Ok(())
            };
            let (first, mut previous, (expected, actual)) = control
                .run_bounded_unit(256, || {
                    let first = pair(start)?;
                    let second = pair(start + 1)?;
                    let third = pair(start + 2)?;
                    check_edge(0, first, second)?;
                    check_edge(1, second, third)?;
                    Ok((first, third, areas([first, second, third])))
                })
                .map_err(GeometrySpacePlanError::Control)??;
            let [ex, ey, ez] = expected;
            let [ax, ay, az] = actual;
            let mut sums = [ex, ey, ez, ax, ay, az].map(|sum| (sum, 0.0_f64));
            // Read each corner once. Auxiliary triangles contribute to the ring's area.
            for corner in start + 3..end {
                previous = control
                    .run_bounded_unit(256, || {
                        let current = pair(corner)?;
                        check_edge(corner - start - 1, previous, current)?;
                        if corner + 1 == end {
                            check_edge(corner - start, current, first)?;
                        }
                        let (expected, actual) = areas([first, previous, current]);
                        for ((sum, correction), term) in
                            sums.iter_mut().zip(expected.into_iter().chain(actual))
                        {
                            let next = *sum + term;
                            *correction += if sum.abs() >= term.abs() {
                                (*sum - next) + term
                            } else {
                                (term - next) + *sum
                            };
                            *sum = next;
                        }
                        Ok(current)
                    })
                    .map_err(GeometrySpacePlanError::Control)??;
            }
            let areas = sums.map(|(sum, correction)| sum + correction);
            require_orientation(
                face,
                [areas[0], areas[1], areas[2]],
                [areas[3], areas[4], areas[5]],
            )?;
            start = end;
        }
    } else {
        for face in 0..primitive.face_count as usize {
            let [a, b, c] = triangle_corners(primitive.topology, face)
                .ok_or(GeometrySpacePlanError::Invariant)?;
            control
                .run_bounded_unit(256, || {
                    let (expected, actual) = areas([pair(a)?, pair(b)?, pair(c)?]);
                    require_orientation(face, expected, actual)
                })
                .map_err(GeometrySpacePlanError::Control)??;
        }
    }
    Ok(())
}

fn triangle_corners(topology: TopologyKind, face: usize) -> Option<[usize; 3]> {
    match topology {
        TopologyKind::TriangleList => Some([3 * face, 3 * face + 1, 3 * face + 2]),
        TopologyKind::TriangleStrip if face % 2 == 1 => Some([face + 1, face, face + 2]),
        TopologyKind::TriangleStrip => Some([face, face + 1, face + 2]),
        TopologyKind::TriangleFan => Some([0, face + 1, face + 2]),
        _ => None,
    }
}

fn position_tuple<T: Copy>(
    values: &[T],
    sparse: Option<(&[u32], &[T])>,
    vertex: usize,
) -> Option<[T; 3]> {
    let row = match sparse {
        Some((indices, default)) => match indices.binary_search(&(vertex as u32)) {
            Ok(row) => row,
            Err(_) => return default.try_into().ok(),
        },
        None => vertex,
    };
    values.get(3 * row..3 * row + 3)?.try_into().ok()
}

fn converted_values_changed<C: TypedStorageBuildControl>(
    attribute: &StoredAttribute,
    spatial: SpatialTuple,
    conversion: SpaceConversion,
    index: usize,
    control: &mut C,
) -> Result<bool, GeometrySpacePlanError<C::Error>> {
    let mut changed = false;
    macro_rules! check_float {
        ($values:expr, $default:expr, $scalar:ty) => {
            for values in [Some(&**$values), $default].into_iter().flatten() {
                for tuple in values.chunks_exact(usize::from(attribute.lanes)) {
                    changed |= control
                        .run_unit(|| {
                            <$scalar as SpatialFloat>::convert(conversion, spatial, tuple).map(
                                |converted| {
                                    converted.iter().zip(tuple).any(|(actual, source)| {
                                        actual.to_bits() != source.to_bits()
                                    })
                                },
                            )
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
        } => check_float!(values, Some(&**default), f32),
        StoredAttributePayload::SparseF64 {
            values, default, ..
        } => check_float!(values, Some(&**default), f64),
        _ => return Err(GeometrySpacePlanError::Invariant),
    }
    Ok(changed)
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
fn flip_triangles(primitive: &StoredPrimitive, conversion: SpaceConversion) -> bool {
    conversion.reverse_winding() && primitive.topology == TopologyKind::TriangleList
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
    Some(spatial_tuple(attribute)?.filter(|&spatial| spatial_changes(spatial, conversion)))
}
fn spatial_changes(spatial: SpatialTuple, conversion: SpaceConversion) -> bool {
    let changes_direction = conversion.source().handedness() != conversion.target().handedness()
        || conversion.source().up_axis() != conversion.target().up_axis()
        || conversion.source().front_axis() != conversion.target().front_axis();
    match spatial {
        SpatialTuple::Point => conversion.changes_coordinates(),
        SpatialTuple::Direction | SpatialTuple::Tangent => changes_direction,
    }
}
fn validate_attribute_shape(attribute: &StoredAttribute) -> Option<()> {
    let lanes = usize::from(attribute.lanes);
    if lanes == 0 {
        return None;
    }
    macro_rules! dense {
        ($values:expr) => {
            ($values.len() == (attribute.element_count as usize).checked_mul(lanes)?).then_some(())
        };
    }
    macro_rules! sparse {
        ($indices:expr, $values:expr, $default:expr) => {{
            if $indices.len().checked_mul(lanes)? != $values.len() || $default.len() != lanes {
                return None;
            }
            Some(())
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
    fn convert(
        conversion: SpaceConversion,
        spatial: SpatialTuple,
        tuple: &[Self],
    ) -> Result<[Self; 4], NumericConversionError>;
}

impl SpatialFloat for f32 {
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

#[cfg(test)]
mod tests;
