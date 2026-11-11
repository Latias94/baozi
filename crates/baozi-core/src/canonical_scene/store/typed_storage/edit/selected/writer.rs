//! Structural planning and bounded writes into the builder's geometry.

use super::super::super::indices::{GeometryU32Pool, PrimitiveIndices};
use super::*;

pub(super) enum Mode<'a> {
    Plan,
    Build(&'a mut GeometryStorage, &'a [CapacityPlan; 9]),
}

pub(super) struct Writer<'a, C> {
    mode: Mode<'a>,
    control: &'a mut C,
    pub(super) counts: [usize; 9],
    /// Exact materialization actions, including future actions during planning.
    /// Only work actually performed by the planner enters its control's consumed prefix.
    pub(super) build_work: u64,
}

impl<'a, C: TypedStorageBuildControl> Writer<'a, C> {
    pub(super) fn new(mode: Mode<'a>, control: &'a mut C) -> Self {
        Self {
            mode,
            control,
            counts: [0; 9],
            build_work: 0,
        }
    }

    pub(super) fn action<R>(&mut self, action: impl FnOnce() -> R) -> EditResult<R, C::Error> {
        self.build_work = self.build_work.checked_add(1).ok_or_else(overflow)?;
        self.control
            .run_unit(action)
            .map_err(TypedStorageBuildError::Control)
    }

    pub(super) fn planning(&self) -> bool {
        matches!(self.mode, Mode::Plan)
    }

    /// Account for a validated span without visiting its values. Projection work belongs to
    /// materialization; this admitted action only calculates its capacity and work envelope.
    pub(super) fn plan_span(
        &mut self,
        pool: usize,
        length: usize,
        projection_work: u64,
    ) -> EditResult<bool, C::Error> {
        let work = (length as u64)
            .checked_add(projection_work)
            .ok_or_else(overflow)?;
        self.plan_span_work(pool, length, work)
    }

    pub(super) fn plan_span_work(
        &mut self,
        pool: usize,
        length: usize,
        build_work: u64,
    ) -> EditResult<bool, C::Error> {
        if !self.planning() {
            return Ok(false);
        }
        self.control
            .run_unit(|| {
                let end = self.counts[pool].checked_add(length).ok_or_else(overflow)?;
                let work = self
                    .build_work
                    .checked_add(build_work)
                    .ok_or_else(overflow)?;
                self.counts[pool] = end;
                self.build_work = work;
                Ok(true)
            })
            .map_err(TypedStorageBuildError::Control)?
    }

    pub(super) fn indices(
        &mut self,
        vertex_count: u32,
        values: Option<(usize, impl Iterator<Item = EditResult<u32, C::Error>>)>,
    ) -> EditResult<Option<PrimitiveIndices>, C::Error> {
        let Some((length, values)) = values else {
            return Ok(None);
        };
        let start = self.counts[7];
        let indices = if self.plan_span(7, length, 0)? {
            None
        } else if let Mode::Build(output, capacities) = &mut self.mode {
            let indices = output.u32_values.append_indices(
                capacities[7],
                vertex_count,
                values,
                self.control,
            )?;
            self.build_work = self
                .build_work
                .checked_add(indices.len() as u64)
                .ok_or_else(overflow)?;
            self.counts[7] = start.checked_add(indices.len()).ok_or_else(overflow)?;
            Some(indices)
        } else {
            return Err(TypedStorageBuildError::Invariant);
        };
        Ok(indices)
    }

    pub(super) fn primitive(
        &mut self,
        row: StoredPrimitiveView,
        indices: Option<PrimitiveIndices>,
    ) -> EditResult<(), C::Error> {
        if self.plan_span(1, 1, 0)? {
            return Ok(());
        }
        let index = self.counts[1];
        let mode = &mut self.mode;
        self.build_work = self.build_work.checked_add(1).ok_or_else(overflow)?;
        self.control
            .run_unit(|| {
                match mode {
                    Mode::Plan => return Err(TypedStorageBuildError::Invariant),
                    Mode::Build(output, capacities) => {
                        let primitive = StoredPrimitive::new(row, indices)?;
                        if output.primitives.len() >= capacities[1].desired_capacity()
                            || output.primitives.len() == output.primitives.capacity()
                        {
                            return Err(TypedStorageBuildError::Invariant);
                        }
                        output.primitives.push(primitive);
                    }
                }
                Ok(())
            })
            .map_err(TypedStorageBuildError::Control)??;
        self.counts[1] = index.checked_add(1).ok_or_else(overflow)?;
        Ok(())
    }

    pub(super) fn inherited_indices(
        &mut self,
        source: &GeometryStorage,
        row: usize,
    ) -> EditResult<Option<PrimitiveIndices>, C::Error> {
        let primitive = source
            .primitives
            .get(row)
            .ok_or(TypedStorageBuildError::Invariant)?;
        let Some(indices) = primitive.indices else {
            return Ok(None);
        };
        let length = indices.len();
        let work = length.div_ceil(GeometryU32Pool::INDICES_PER_ACTION) as u64;
        let start = self.counts[7];
        let indices = if self.plan_span_work(7, length, work)? {
            None
        } else if let Mode::Build(output, capacities) = &mut self.mode {
            let indices = output.u32_values.append_inherited_indices(
                capacities[7],
                source,
                row,
                self.control,
            )?;
            self.build_work = self.build_work.checked_add(work).ok_or_else(overflow)?;
            self.counts[7] = start.checked_add(length).ok_or_else(overflow)?;
            indices
        } else {
            return Err(TypedStorageBuildError::Invariant);
        };
        Ok(indices)
    }

    pub(super) fn name(
        &mut self,
        source: &GeometryStorage,
        name: TextRange,
    ) -> EditResult<TextRange, C::Error> {
        let start = self.counts[4];
        let bytes = name
            .0
            .get(&source.names)
            .ok_or(TypedStorageBuildError::Invariant)?;
        if !self.plan_span(4, bytes.len(), 0)? {
            for &byte in bytes {
                self.byte(byte)?;
            }
        }
        Ok(TextRange(TableRange::new(start, self.counts[4] - start)))
    }

    pub(super) fn sparse_index(
        &mut self,
        value: u32,
        element_count: u32,
        previous: &mut Option<u32>,
    ) -> EditResult<(), C::Error> {
        let index = self.counts[7];
        self.build_work = self.build_work.checked_add(1).ok_or_else(overflow)?;
        let mode = &mut self.mode;
        self.control
            .run_unit(|| {
                if value >= element_count || previous.is_some_and(|prior| prior >= value) {
                    return Err(TypedStorageBuildError::Invariant);
                }
                let Mode::Build(output, capacities) = mode else {
                    return Err(TypedStorageBuildError::Invariant);
                };
                if !output.u32_values.try_push(value, capacities[7]) {
                    return Err(TypedStorageBuildError::Invariant);
                }
                *previous = Some(value);
                Ok(())
            })
            .map_err(TypedStorageBuildError::Control)??;
        self.counts[7] = index.checked_add(1).ok_or_else(overflow)?;
        Ok(())
    }

    pub(super) fn boundaries(
        &mut self,
        source: &GeometryStorage,
        primitive: &StoredPrimitive,
    ) -> EditResult<Option<TableRange<u32>>, C::Error> {
        let Some(range) = primitive.polygon_boundaries else {
            return Ok(None);
        };
        let values = range
            .get(&source.u32_values)
            .ok_or(TypedStorageBuildError::Invariant)?;
        let start = self.counts[7];
        if !self.plan_span(7, values.len(), 0)? {
            let mut corners = 0_u32;
            for &value in values {
                let mode = &mut self.mode;
                self.build_work = self.build_work.checked_add(1).ok_or_else(overflow)?;
                self.control
                    .run_unit(|| {
                        if value < 3 {
                            return Err(TypedStorageBuildError::Invariant);
                        }
                        let total = corners
                            .checked_add(value)
                            .ok_or(TypedStorageBuildError::Invariant)?;
                        let Mode::Build(output, capacities) = mode else {
                            return Err(TypedStorageBuildError::Invariant);
                        };
                        if !output.u32_values.try_push(value, capacities[7]) {
                            return Err(TypedStorageBuildError::Invariant);
                        }
                        corners = total;
                        Ok(())
                    })
                    .map_err(TypedStorageBuildError::Control)??;
                self.counts[7] = self.counts[7].checked_add(1).ok_or_else(overflow)?;
            }
            if primitive.topology != TopologyKind::Polygons
                || values.len() != primitive.face_count as usize
                || corners != primitive.corner_count
            {
                return Err(TypedStorageBuildError::Invariant);
            }
        }
        Ok(Some(TableRange::new(start, self.counts[7] - start)))
    }
}

macro_rules! emit {
    ($method:ident, $field:ident, $pool:expr, $ty:ty) => {
        emit!(
            $method,
            $field,
            $pool,
            $ty,
            |values: &mut Vec<$ty>, value, _| {
                if values.len() == values.capacity() {
                    false
                } else {
                    values.push(value);
                    true
                }
            }
        );
    };
    ($method:ident, $field:ident, $pool:expr, $ty:ty, $write:expr) => {
        impl<C: TypedStorageBuildControl> Writer<'_, C> {
            pub(super) fn $method(&mut self, value: $ty) -> EditResult<usize, C::Error> {
                let index = self.counts[$pool];
                if $pool < 4 && self.plan_span($pool, 1, 0)? {
                    return Ok(index);
                }
                let mode = &mut self.mode;
                self.build_work = self.build_work.checked_add(1).ok_or_else(overflow)?;
                let valid = self
                    .control
                    .run_unit(|| match mode {
                        Mode::Plan => false,
                        Mode::Build(output, capacities) => {
                            ($write)(&mut output.$field, value, capacities[$pool])
                        }
                    })
                    .map_err(TypedStorageBuildError::Control)?;
                if !valid {
                    return Err(TypedStorageBuildError::Invariant);
                }
                self.counts[$pool] = index.checked_add(1).ok_or_else(overflow)?;
                Ok(index)
            }
        }
    };
}

emit!(mesh, logical_meshes, 0, StoredLogicalMesh);
emit!(attribute, attributes, 2, StoredAttribute);
emit!(instance, mesh_instances, 3, StoredMeshInstance);
emit!(
    f32,
    f32_values,
    5,
    f32,
    |values: &mut FiniteScalarPool<f32>, value, plan| values.try_push(value, plan).is_ok()
);
emit!(
    f64,
    f64_values,
    6,
    f64,
    |values: &mut FiniteScalarPool<f64>, value, plan| values.try_push(value, plan).is_ok()
);
emit!(
    u32,
    u32_values,
    7,
    u32,
    |values: &mut GeometryU32Pool, value, plan| values.try_push(value, plan)
);
emit!(i32, i32_values, 8, i32);

macro_rules! emit_tuple {
    ($method:ident, $field:ident, $pool:expr, $ty:ty, $variant:ident) => {
        impl<C: TypedStorageBuildControl> Writer<'_, C> {
            pub(super) fn $method<const N: usize>(
                &mut self,
                values: &[[$ty; N]],
            ) -> EditResult<(), C::Error> {
                let index = self.counts[$pool];
                let mode = &mut self.mode;
                self.build_work = self.build_work.checked_add(1).ok_or_else(overflow)?;
                let valid = self
                    .control
                    .run_unit(|| {
                        let tolerance = VectorValues::$variant(values).unit_length_tolerance();
                        if !matches!(N, 3 | 4)
                            || !values.iter().all(|value| {
                                let value = value.map(f64::from);
                                value.iter().all(|v| v.is_finite())
                                    && (value[..3].iter().map(|v| v * v).sum::<f64>() - 1.0).abs()
                                        <= tolerance
                                    && (N == 3 || value[3].abs() == 1.0)
                            })
                        {
                            return false;
                        }
                        match mode {
                            Mode::Build(output, capacities) => output
                                .$field
                                .try_extend_tuple(values.as_flattened(), capacities[$pool])
                                .is_ok(),
                            Mode::Plan => false,
                        }
                    })
                    .map_err(TypedStorageBuildError::Control)?;
                if !valid {
                    return Err(TypedStorageBuildError::Invariant);
                }
                self.counts[$pool] = index
                    .checked_add(values.as_flattened().len())
                    .ok_or_else(overflow)?;
                Ok(())
            }
        }
    };
}

emit_tuple!(f32_tuple, f32_values, 5, f32, F32);
emit_tuple!(f64_tuple, f64_values, 6, f64, F64);

impl<C: TypedStorageBuildControl> Writer<'_, C> {
    fn byte(&mut self, value: u8) -> EditResult<(), C::Error> {
        let index = self.counts[4];
        let mode = &mut self.mode;
        self.build_work = self.build_work.checked_add(1).ok_or_else(overflow)?;
        let valid = self
            .control
            .run_string_unit(|| match mode {
                Mode::Plan => false,
                Mode::Build(output, _) => {
                    if output.names.len() == output.names.capacity() {
                        false
                    } else {
                        output.names.push(value);
                        true
                    }
                }
            })
            .map_err(TypedStorageBuildError::Control)?;
        if !valid {
            return Err(TypedStorageBuildError::Invariant);
        }
        self.counts[4] = index.checked_add(1).ok_or_else(overflow)?;
        Ok(())
    }
}
