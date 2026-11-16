use super::super::super::build::{TEXT_COPY_CHUNK_BYTES, backing_bytes, finish};
use super::super::super::finite::{FiniteScalar, FiniteScalarPool};
use super::super::super::indices::{GeometryU32Pool, StoredTopologyPayload};
use super::*;

pub(super) fn retain_primitive<O, PP, U, D>(
    plan: GeometrySelectionPlan<'_>,
    index: usize,
    storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
) -> Result<SharedOutputStorage<StoredPrimitive>, StoreRuntimeError<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    let mapping = plan.mapping(index);
    let source = &plan.source.primitives()[mapping.row];
    let primary = source.primary();
    let edit = plan
        .replacement(index)
        .ok_or(StoreRuntimeError::ConstructionInvariantUnverified)?;
    let share_names = mapping.primary_name_bytes == primary.names().len();
    let capacities = [
        capacity::<StoredAttribute, StoreRuntimeError<D>>(mapping.primary_output_count)
            .map_err(map_build)?,
        capacity::<u8, StoreRuntimeError<D>>(if share_names {
            0
        } else {
            mapping.primary_name_bytes
        })
        .map_err(map_build)?,
    ];
    storage
        .build_shared_prepared::<_, _, std::convert::Infallible, 1>(
            [capacities[0]],
            0,
            0,
            |storage| {
                let mut attributes = super::super::allocate(capacities[0]).map_err(map_build)?;
                let names = if share_names || mapping.primary_name_bytes == 0 {
                    let mut names = Vec::new();
                    Writer::new(
                        &mut attributes,
                        if share_names { None } else { Some(&mut names) },
                        capacities,
                        storage,
                    )
                    .write_primary(primary, edit)
                    .map_err(map_build)?;
                    if share_names {
                        primary
                            .names_owner()
                            .map(|owner| storage.share_storage(owner))
                            .transpose()?
                    } else {
                        finish(&names, capacities[1]).map_err(map_build)?;
                        None
                    }
                } else {
                    Some(
                        storage
                            .build_shared_prepared::<_, _, std::convert::Infallible, 1>(
                                [capacities[1]],
                                0,
                                0,
                                |storage| {
                                    storage
                                        .execution()
                                        .charge_semantic_bytes(mapping.primary_name_bytes as u64)?;
                                    let mut names =
                                        super::super::allocate(capacities[1]).map_err(map_build)?;
                                    Writer::new(
                                        &mut attributes,
                                        Some(&mut names),
                                        capacities,
                                        storage,
                                    )
                                    .write_primary(primary, edit)
                                    .map_err(map_build)?;
                                    let bytes = finish(&names, capacities[1]).map_err(map_build)?;
                                    Ok((names, bytes))
                                },
                                |prepared, _| Ok(prepared),
                            )
                            .map_err(StoreOutputStorageBuildError::into_runtime)?,
                    )
                };
                let bytes = finish(&attributes, capacities[0]).map_err(map_build)?;
                let secondary = match source.secondary() {
                    Some(owner) if mapping.project_secondary => {
                        Some(retain_secondary(owner.as_ref(), edit, storage)?)
                    }
                    Some(owner) => Some(storage.share_storage(owner)?),
                    None => None,
                };
                let mut row = source.view();
                let topology = if let Some(origins) = edit.origins {
                    let count = origins
                        .triangles
                        .len()
                        .checked_mul(3)
                        .ok_or_else(|| map_build(overflow()))?;
                    row.topology = TopologyKind::TriangleList;
                    row.corner_count = u32::try_from(count).map_err(|_| map_build(overflow()))?;
                    row.face_count = u32::try_from(origins.triangles.len())
                        .map_err(|_| map_build(overflow()))?;
                    Some(retain_topology(source, origins, storage)?)
                } else {
                    source
                        .topology_payload()
                        .map(|payload| storage.share_storage(payload))
                        .transpose()?
                };
                storage
                    .execution()
                    .run_unit(|| {
                        StoredPrimitive::new(
                            row,
                            topology,
                            StoredAttributeBlock::new(attributes, names),
                            secondary,
                        )
                        .map(|primitive| (primitive, bytes))
                    })?
                    .map_err(map_build)
            },
            |built, _| Ok(built),
        )
        .map_err(StoreOutputStorageBuildError::into_runtime)
}

struct Writer<'borrow, 'storage, 'op, O, PP, U, D>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    attributes: &'borrow mut Vec<StoredAttribute>,
    names: Option<&'borrow mut Vec<u8>>,
    capacities: [CapacityPlan; 2],
    storage: &'borrow mut StoreOutputStorage<'storage, 'op, O, PP, U, D>,
}

impl<'borrow, 'storage, 'op, O, PP, U, D> Writer<'borrow, 'storage, 'op, O, PP, U, D>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    fn new(
        attributes: &'borrow mut Vec<StoredAttribute>,
        names: Option<&'borrow mut Vec<u8>>,
        capacities: [CapacityPlan; 2],
        storage: &'borrow mut StoreOutputStorage<'storage, 'op, O, PP, U, D>,
    ) -> Self {
        Self {
            attributes,
            names,
            capacities,
            storage,
        }
    }

    fn write_primary(
        mut self,
        source: &StoredAttributeBlock,
        edit: &SceneGeometryReplacement<'_>,
    ) -> EditResult<(), StoreRuntimeError<D>> {
        for attribute in AttributeOutputs::new(source.attributes(), edit) {
            self.attribute(source, attribute, edit)?;
        }
        Ok(())
    }

    fn attribute(
        &mut self,
        source: &StoredAttributeBlock,
        attribute: AttributeOutput<'_>,
        edit: &SceneGeometryReplacement<'_>,
    ) -> EditResult<(), StoreRuntimeError<D>> {
        let attribute = match attribute {
            AttributeOutput::Source(attribute) => {
                let origins = projection_origins(attribute, edit);
                let element_count = origins.map_or(Ok(attribute.element_count), |origins| {
                    u32::try_from(projected_count(attribute.domain, origins)?)
                        .map_err(|_| overflow())
                })?;
                let payload = if let Some(origins) = origins {
                    PayloadProjection::try_new(attribute, origins, self.storage.execution())?
                        .retain(self.storage)
                        .map_err(TypedStorageBuildError::Control)?
                } else {
                    // Exact field ownership decides sharing.
                    self.storage
                        .share_storage(&attribute.payload)
                        .map_err(TypedStorageBuildError::Control)?
                };
                let semantic = match attribute.semantic {
                    Semantic::Custom(name) => Semantic::Custom(self.name(source, name)?),
                    semantic => semantic,
                };
                let mut tangent_conventions = attribute.tangent_conventions;
                if let Some(conventions) = &mut tangent_conventions {
                    if let StoredTangentBasis::Namespaced { name, .. } = &mut conventions.basis {
                        *name = self.name(source, *name)?;
                    }
                    if let StoredTangentEncoding::Namespaced { name, .. } =
                        &mut conventions.encoding
                    {
                        *name = self.name(source, *name)?;
                    }
                }
                StoredAttribute {
                    semantic,
                    tangent_conventions,
                    source_origin: attribute.source_origin,
                    domain: attribute.domain,
                    lanes: attribute.lanes,
                    element_count,
                    payload,
                }
            }
            AttributeOutput::Normal(domain, values) => StoredAttribute {
                semantic: Semantic::Normal,
                tangent_conventions: None,
                source_origin: None,
                domain,
                lanes: 3,
                element_count: u32::try_from(values.len()).map_err(|_| overflow())?,
                payload: retain_generated(values, self.storage)
                    .map_err(TypedStorageBuildError::Control)?,
            },
            AttributeOutput::Tangent(values) => StoredAttribute {
                semantic: Semantic::Tangent,
                tangent_conventions: Some(StoredTangentConventions {
                    basis: StoredTangentBasis::TriangleUvDerivative,
                    encoding: StoredTangentEncoding::SignInW,
                }),
                source_origin: None,
                domain: AttributeDomain::Corner,
                lanes: 4,
                element_count: u32::try_from(values.len()).map_err(|_| overflow())?,
                payload: retain_generated(values, self.storage)
                    .map_err(TypedStorageBuildError::Control)?,
            },
        };
        push_value(
            self.attributes,
            self.capacities[0],
            attribute,
            self.storage.execution(),
        )
    }

    fn name(
        &mut self,
        source: &StoredAttributeBlock,
        name: TextRange,
    ) -> EditResult<TextRange, StoreRuntimeError<D>> {
        let Some(names) = self.names.as_mut() else {
            return Ok(name);
        };
        let bytes = name
            .0
            .get(source.names())
            .ok_or(TypedStorageBuildError::Invariant)?;
        let start = names.len();
        for chunk in bytes.chunks(TEXT_COPY_CHUNK_BYTES) {
            self.storage
                .execution()
                .run_string_units(chunk.len() as u16, || {
                    let end = names
                        .len()
                        .checked_add(chunk.len())
                        .ok_or(TypedStorageBuildError::Invariant)?;
                    if end > self.capacities[1].desired_capacity() || end > names.capacity() {
                        return Err(TypedStorageBuildError::Invariant);
                    }
                    names.extend_from_slice(chunk);
                    Ok(())
                })
                .map_err(StoreRuntimeError::from)
                .map_err(TypedStorageBuildError::Control)??;
        }
        Ok(TextRange(TableRange::new(start, bytes.len())))
    }
}

fn retain_secondary<O, PP, U, D>(
    source: &StoredAttributeBlock,
    edit: &SceneGeometryReplacement<'_>,
    storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
) -> Result<SharedOutputStorage<StoredAttributeBlock>, StoreRuntimeError<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    let plan = capacity::<StoredAttribute, StoreRuntimeError<D>>(source.attributes().len())
        .map_err(map_build)?;
    storage
        .build_shared_prepared::<_, _, std::convert::Infallible, 1>(
            [plan],
            0,
            0,
            |storage| {
                let mut attributes = super::super::allocate(plan).map_err(map_build)?;
                let mut writer = Writer::new(
                    &mut attributes,
                    None,
                    [
                        plan,
                        capacity::<u8, StoreRuntimeError<D>>(0).map_err(map_build)?,
                    ],
                    storage,
                );
                for attribute in source.attributes() {
                    writer
                        .attribute(source, AttributeOutput::Source(attribute), edit)
                        .map_err(map_build)?;
                }
                let names = source
                    .names_owner()
                    .map(|owner| storage.share_storage(owner))
                    .transpose()?;
                let bytes = finish(&attributes, plan).map_err(map_build)?;
                Ok((StoredAttributeBlock::new(attributes, names), bytes))
            },
            |built, _| Ok(built),
        )
        .map_err(StoreOutputStorageBuildError::into_runtime)
}

fn retain_topology<O, PP, U, D>(
    source: &StoredPrimitive,
    origins: SceneTriangleOrigins<'_>,
    storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
) -> Result<SharedOutputStorage<StoredTopologyPayload>, StoreRuntimeError<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    let count = origins
        .triangles
        .len()
        .checked_mul(3)
        .ok_or(StoreRuntimeError::AccountingOverflow)?;
    let plan = capacity::<u32, StoreRuntimeError<D>>(count).map_err(map_build)?;
    let work = u64::try_from(count).map_err(|_| StoreRuntimeError::AccountingOverflow)?;
    storage
        .build_shared::<_, std::convert::Infallible, 1>([plan], work, 0, |control| {
            let mut build = || {
                let mut values = GeometryU32Pool::allocate(plan)?;
                let indices = values.append_indices(
                    plan,
                    source.vertex_count,
                    origins.triangles.iter().flatten().map(|&corner| {
                        source.indices().map_or(Ok(corner), |indices| {
                            indices
                                .get(corner as usize)
                                .copied()
                                .ok_or(TypedStorageBuildError::Invariant)
                        })
                    }),
                    control,
                )?;
                let bytes = finish(&values, plan)?;
                Ok((
                    StoredTopologyPayload {
                        values,
                        indices: Some(indices),
                        polygon_boundaries: None,
                    },
                    bytes,
                ))
            };
            build().map_err(|cause| StoreOutputStorageBuildError::Runtime(map_build(cause)))
        })
        .map_err(StoreOutputStorageBuildError::into_runtime)
}

/// A complete changed field. No source owner is retained by this construction description.
pub(super) struct PayloadProjection<'a> {
    source: &'a StoredAttribute,
    origins: SceneTriangleOrigins<'a>,
    count: usize,
    capacities: [CapacityPlan; 3],
    factory_work: u64,
    preparation_work: u64,
}

impl<'a> PayloadProjection<'a> {
    pub(super) fn try_new<C: TypedStorageBuildControl>(
        source: &'a StoredAttribute,
        origins: SceneTriangleOrigins<'a>,
        control: &mut C,
    ) -> EditResult<Self, C::Error> {
        let count = projected_count(source.domain, origins)?;
        let lanes = usize::from(source.lanes);
        let scalar_count = count.checked_mul(lanes).ok_or_else(overflow)?;
        let mut preparation_work = 0_u64;
        let mut entries = 0_usize;
        let mut sparse = false;
        let mut defaults = 0;
        macro_rules! shape {
            ($indices:expr, $default:expr) => {{
                sparse = true;
                defaults = $default.len();
                let mut face = 0;
                for destination in 0..count {
                    let index =
                        source_element(source.domain, origins, destination, &mut face, control)?;
                    let (found, work) = lookup($indices, index, control)?;
                    preparation_work = preparation_work
                        .checked_add(1)
                        .and_then(|work_so_far| work_so_far.checked_add(work))
                        .ok_or_else(overflow)?;
                    if found.is_some() {
                        entries = entries.checked_add(1).ok_or_else(overflow)?;
                    }
                }
            }};
        }
        match source.payload.as_ref() {
            Payload::DenseF32(_)
            | Payload::DenseF64(_)
            | Payload::DenseU32(_)
            | Payload::DenseI32(_) => {}
            Payload::SparseF32 {
                indices, default, ..
            } => shape!(indices, default),
            Payload::SparseF64 {
                indices, default, ..
            } => shape!(indices, default),
            Payload::SparseU32 {
                indices, default, ..
            } => shape!(indices, default),
            Payload::SparseI32 {
                indices, default, ..
            } => shape!(indices, default),
        }
        let values = if sparse {
            entries.checked_mul(lanes).ok_or_else(overflow)?
        } else {
            scalar_count
        };
        macro_rules! scalar_plans {
            ($ty:ty) => {
                (
                    capacity::<$ty, C::Error>(values)?,
                    capacity::<$ty, C::Error>(defaults)?,
                )
            };
        }
        let (value_plan, default_plan) = match source.payload.as_ref() {
            Payload::DenseF32(_) | Payload::SparseF32 { .. } => scalar_plans!(f32),
            Payload::DenseF64(_) | Payload::SparseF64 { .. } => scalar_plans!(f64),
            Payload::DenseU32(_) | Payload::SparseU32 { .. } => scalar_plans!(u32),
            Payload::DenseI32(_) | Payload::SparseI32 { .. } => scalar_plans!(i32),
        };
        let factory_work = if sparse {
            preparation_work
                .checked_mul(2)
                .and_then(|work| work.checked_add(entries as u64))
                .and_then(|work| work.checked_add(values as u64))
                .and_then(|work| work.checked_add(defaults as u64))
                .ok_or_else(overflow)?
        } else {
            (count as u64)
                .checked_add(values as u64)
                .ok_or_else(overflow)?
        };
        Ok(Self {
            source,
            origins,
            count,
            capacities: [
                capacity::<u32, C::Error>(entries)?,
                value_plan,
                default_plan,
            ],
            factory_work,
            preparation_work,
        })
    }

    pub(super) fn retention_work<E>(&self) -> EditResult<u64, E> {
        self.factory_work
            .checked_add(self.preparation_work)
            .ok_or_else(overflow)
    }

    fn retain<O, PP, U, D>(
        self,
        storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
    ) -> Result<SharedOutputStorage<Payload>, StoreRuntimeError<D>>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        D: Copy + Debug + Send + Sync + 'static,
    {
        storage
            .build_shared::<_, std::convert::Infallible, 3>(
                self.capacities,
                self.factory_work,
                0,
                |control| {
                    self.build(control)
                        .map_err(|cause| StoreOutputStorageBuildError::Runtime(map_build(cause)))
                },
            )
            .map_err(StoreOutputStorageBuildError::into_runtime)
    }

    fn build<C: TypedStorageBuildControl>(
        self,
        control: &mut C,
    ) -> EditResult<(Payload, u64), C::Error> {
        let [index_plan, value_plan, default_plan] = self.capacities;
        let lanes = usize::from(self.source.lanes);
        macro_rules! dense {
            ($source:expr, $allocate:expr, $push:ident, $finish:expr, $variant:ident) => {{
                let mut values = $allocate;
                let mut face = 0;
                for destination in 0..self.count {
                    let index = source_element(
                        self.source.domain,
                        self.origins,
                        destination,
                        &mut face,
                        control,
                    )?;
                    let start = index.checked_mul(lanes).ok_or_else(overflow)?;
                    for &value in $source
                        .get(start..start.checked_add(lanes).ok_or_else(overflow)?)
                        .ok_or(TypedStorageBuildError::Invariant)?
                    {
                        $push(&mut values, value_plan, value, control)?;
                    }
                }
                let totals = ($finish)(&values, value_plan)?;
                (Payload::$variant(values), totals)
            }};
        }
        macro_rules! sparse {
            ($source_indices:expr, $source_values:expr, $source_default:expr,
             $allocate_values:expr, $allocate_default:expr, $push:ident, $finish:expr, $variant:ident) => {{
                let mut indices = super::super::allocate(index_plan)?;
                let mut values = $allocate_values;
                let mut default = $allocate_default;
                let mut face = 0;
                let mut previous = None;
                for destination in 0..self.count {
                    let source = source_element(
                        self.source.domain,
                        self.origins,
                        destination,
                        &mut face,
                        control,
                    )?;
                    if lookup($source_indices, source, control)?.0.is_some() {
                        append_selector(
                            &mut indices,
                            index_plan,
                            u32::try_from(destination).map_err(|_| overflow())?,
                            u32::try_from(self.count).map_err(|_| overflow())?,
                            &mut previous,
                            control,
                        )?;
                    }
                }
                let mut face = 0;
                for destination in 0..self.count {
                    let source = source_element(
                        self.source.domain,
                        self.origins,
                        destination,
                        &mut face,
                        control,
                    )?;
                    if let Some(index) = lookup($source_indices, source, control)?.0 {
                        let start = index.checked_mul(lanes).ok_or_else(overflow)?;
                        for &value in $source_values
                            .get(start..start.checked_add(lanes).ok_or_else(overflow)?)
                            .ok_or(TypedStorageBuildError::Invariant)?
                        {
                            $push(&mut values, value_plan, value, control)?;
                        }
                    }
                }
                for &value in $source_default.iter() {
                    $push(&mut default, default_plan, value, control)?;
                }
                let bytes = backing_bytes([
                    finish(&indices, index_plan)?,
                    ($finish)(&values, value_plan)?,
                    ($finish)(&default, default_plan)?,
                ])?;
                (
                    Payload::$variant {
                        indices,
                        values,
                        default,
                    },
                    bytes,
                )
            }};
        }
        Ok(match self.source.payload.as_ref() {
            Payload::DenseF32(source) => dense!(
                source,
                FiniteScalarPool::allocate(value_plan)?,
                push_finite,
                FiniteScalarPool::finish,
                DenseF32
            ),
            Payload::DenseF64(source) => dense!(
                source,
                FiniteScalarPool::allocate(value_plan)?,
                push_finite,
                FiniteScalarPool::finish,
                DenseF64
            ),
            Payload::DenseU32(source) => dense!(
                source,
                super::super::allocate(value_plan)?,
                push_value,
                finish,
                DenseU32
            ),
            Payload::DenseI32(source) => dense!(
                source,
                super::super::allocate(value_plan)?,
                push_value,
                finish,
                DenseI32
            ),
            Payload::SparseF32 {
                indices,
                values,
                default,
            } => sparse!(
                indices,
                values,
                default,
                FiniteScalarPool::allocate(value_plan)?,
                FiniteScalarPool::allocate(default_plan)?,
                push_finite,
                FiniteScalarPool::finish,
                SparseF32
            ),
            Payload::SparseF64 {
                indices,
                values,
                default,
            } => sparse!(
                indices,
                values,
                default,
                FiniteScalarPool::allocate(value_plan)?,
                FiniteScalarPool::allocate(default_plan)?,
                push_finite,
                FiniteScalarPool::finish,
                SparseF64
            ),
            Payload::SparseU32 {
                indices,
                values,
                default,
            } => sparse!(
                indices,
                values,
                default,
                super::super::allocate(value_plan)?,
                super::super::allocate(default_plan)?,
                push_value,
                finish,
                SparseU32
            ),
            Payload::SparseI32 {
                indices,
                values,
                default,
            } => sparse!(
                indices,
                values,
                default,
                super::super::allocate(value_plan)?,
                super::super::allocate(default_plan)?,
                push_value,
                finish,
                SparseI32
            ),
        })
    }
}

fn projected_count<E>(
    domain: AttributeDomain,
    origins: SceneTriangleOrigins<'_>,
) -> EditResult<usize, E> {
    match domain {
        AttributeDomain::Corner => origins.triangles.len().checked_mul(3).ok_or_else(overflow),
        AttributeDomain::Face => Ok(origins.triangles.len()),
        _ => Err(TypedStorageBuildError::Invariant),
    }
}

fn source_element<C: TypedStorageBuildControl>(
    domain: AttributeDomain,
    origins: SceneTriangleOrigins<'_>,
    destination: usize,
    face: &mut usize,
    control: &mut C,
) -> EditResult<usize, C::Error> {
    control
        .run_unit(|| match domain {
            AttributeDomain::Corner => origins.triangles[destination / 3][destination % 3] as usize,
            AttributeDomain::Face => {
                while destination >= origins.face_offsets[*face + 1] as usize {
                    *face += 1;
                }
                *face
            }
            _ => unreachable!("only changed Corner and Face fields are projected"),
        })
        .map_err(TypedStorageBuildError::Control)
}

fn lookup<C: TypedStorageBuildControl>(
    indices: &[u32],
    index: usize,
    control: &mut C,
) -> EditResult<(Option<usize>, u64), C::Error> {
    let mut first = 0;
    let mut last = indices.len();
    let mut work = 0;
    while first < last {
        let middle = first + (last - first) / 2;
        let ordering = control
            .run_unit(|| (indices[middle] as usize).cmp(&index))
            .map_err(TypedStorageBuildError::Control)?;
        work += 1;
        match ordering {
            std::cmp::Ordering::Less => first = middle + 1,
            std::cmp::Ordering::Greater => last = middle,
            std::cmp::Ordering::Equal => return Ok((Some(middle), work)),
        }
    }
    Ok((None, work))
}

fn push_value<T, C: TypedStorageBuildControl>(
    values: &mut Vec<T>,
    plan: CapacityPlan,
    value: T,
    control: &mut C,
) -> EditResult<(), C::Error> {
    control
        .run_unit(|| {
            if values.len() >= plan.desired_capacity() || values.len() == values.capacity() {
                return Err(TypedStorageBuildError::Invariant);
            }
            values.push(value);
            Ok(())
        })
        .map_err(TypedStorageBuildError::Control)?
}

fn push_finite<T: FiniteScalar, C: TypedStorageBuildControl>(
    values: &mut FiniteScalarPool<T>,
    plan: CapacityPlan,
    value: T,
    control: &mut C,
) -> EditResult<(), C::Error> {
    control
        .run_unit(|| {
            values
                .try_push(value, plan)
                .map_err(|_| TypedStorageBuildError::Invariant)
        })
        .map_err(TypedStorageBuildError::Control)?
}

pub(super) fn append_selector<C: TypedStorageBuildControl>(
    values: &mut Vec<u32>,
    plan: CapacityPlan,
    value: u32,
    count: u32,
    previous: &mut Option<u32>,
    control: &mut C,
) -> EditResult<(), C::Error> {
    control
        .run_unit(|| {
            if value >= count
                || previous.is_some_and(|previous| previous >= value)
                || values.len() >= plan.desired_capacity()
                || values.len() == values.capacity()
            {
                return Err(TypedStorageBuildError::Invariant);
            }
            values.push(value);
            *previous = Some(value);
            Ok(())
        })
        .map_err(TypedStorageBuildError::Control)?
}

fn retain_generated<const N: usize, O, PP, U, D>(
    values: VectorValues<'_, N>,
    storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
) -> Result<SharedOutputStorage<Payload>, StoreRuntimeError<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    let work = generated_work(values.len()).map_err(map_build)?;
    match values {
        VectorValues::F32(values) => {
            let plan = capacity::<f32, StoreRuntimeError<D>>(values.as_flattened().len())
                .map_err(map_build)?;
            storage
                .build_shared::<_, std::convert::Infallible, 1>([plan], work, 0, |control| {
                    let mut build = || {
                        let mut output = FiniteScalarPool::allocate(plan)?;
                        for batch in values.chunks(GENERATED_VECTORS_PER_ACTION) {
                            write_generated_f32(&mut output, plan, batch, control)?;
                        }
                        let bytes = output.finish(plan)?;
                        Ok((Payload::DenseF32(output), bytes))
                    };
                    build().map_err(|cause| StoreOutputStorageBuildError::Runtime(map_build(cause)))
                })
                .map_err(StoreOutputStorageBuildError::into_runtime)
        }
        VectorValues::F64(values) => {
            let plan = capacity::<f64, StoreRuntimeError<D>>(values.as_flattened().len())
                .map_err(map_build)?;
            storage
                .build_shared::<_, std::convert::Infallible, 1>([plan], work, 0, |control| {
                    let mut build = || {
                        let mut output = FiniteScalarPool::allocate(plan)?;
                        for batch in values.chunks(GENERATED_VECTORS_PER_ACTION) {
                            write_generated_f64(&mut output, plan, batch, control)?;
                        }
                        let bytes = output.finish(plan)?;
                        Ok((Payload::DenseF64(output), bytes))
                    };
                    build().map_err(|cause| StoreOutputStorageBuildError::Runtime(map_build(cause)))
                })
                .map_err(StoreOutputStorageBuildError::into_runtime)
        }
    }
}

macro_rules! generated_writer {
    ($name:ident, $ty:ty, $variant:ident) => {
        pub(super) fn $name<const N: usize, C: TypedStorageBuildControl>(
            output: &mut FiniteScalarPool<$ty>,
            plan: CapacityPlan,
            values: &[[$ty; N]],
            control: &mut C,
        ) -> EditResult<(), C::Error> {
            control
                .run_bounded_unit(values.as_flattened().len() as u16, || {
                    let tolerance = VectorValues::$variant(values).unit_length_tolerance();
                    if !matches!(N, 3 | 4)
                        || !values.iter().all(|value| {
                            let value = value.map(f64::from);
                            value.iter().all(|value| value.is_finite())
                                && (value[..3].iter().map(|value| value * value).sum::<f64>() - 1.0)
                                    .abs()
                                    <= tolerance
                                && (N == 3 || value[3].abs() == 1.0)
                        })
                    {
                        return Err(TypedStorageBuildError::Invariant);
                    }
                    output
                        .try_extend_tuple(values.as_flattened(), plan)
                        .map_err(|_| TypedStorageBuildError::Invariant)
                })
                .map_err(TypedStorageBuildError::Control)?
        }
    };
}

generated_writer!(write_generated_f32, f32, F32);
generated_writer!(write_generated_f64, f64, F64);
