//! Structural planning and exact streaming reconstruction and correspondence.

use super::super::super::indices::{GeometryU32Pool, PrimitiveIndices};
use super::*;

pub(super) enum Mode<'a> {
    Plan,
    Build(&'a mut GeometryStorage, &'a [CapacityPlan; 9]),
    Compare(&'a GeometryStorage),
}

/// Only the current referenced payload span is retained. Pool relocation changes addresses,
/// while every referenced scalar is still compared at its exact source-selected bit pattern.
#[derive(Clone, Copy)]
struct ComparisonSpan {
    pool: usize,
    expected_start: usize,
    actual_start: usize,
    length: usize,
}

impl ComparisonSpan {
    fn index(self, pool: usize, expected: usize) -> Option<usize> {
        let offset = expected.checked_sub(self.expected_start)?;
        if self.pool != pool || offset >= self.length {
            return None;
        }
        self.actual_start.checked_add(offset)
    }
}

#[derive(Clone, Copy)]
pub(super) enum NameKind {
    Custom,
    TangentBasis,
    TangentEncoding,
    Mesh,
}

pub(super) struct Writer<'a, C> {
    mode: Mode<'a>,
    control: &'a mut C,
    pub(super) counts: [usize; 9],
    /// Exact materialization/correspondence actions, including future actions during planning.
    /// Only work actually performed by the planner enters its control's consumed prefix.
    pub(super) replay_work: u64,
    pub(super) integer_attribute_scalar_count: u64,
    pub(super) primitive_index_count: u64,
    comparison: Option<ComparisonSpan>,
}

impl<'a, C: TypedStorageBuildControl> Writer<'a, C> {
    pub(super) fn new(mode: Mode<'a>, control: &'a mut C) -> Self {
        Self {
            mode,
            control,
            counts: [0; 9],
            replay_work: 0,
            integer_attribute_scalar_count: 0,
            primitive_index_count: 0,
            comparison: None,
        }
    }

    pub(super) fn action<R>(&mut self, action: impl FnOnce() -> R) -> EditResult<R, C::Error> {
        self.replay_work = self.replay_work.checked_add(1).ok_or_else(overflow)?;
        self.control
            .run_unit(action)
            .map_err(TypedStorageBuildError::Control)
    }

    pub(super) fn planning(&self) -> bool {
        matches!(self.mode, Mode::Plan)
    }

    /// Account for a validated span without visiting its values. Projection work belongs to
    /// the later replay; this admitted action only calculates its capacity and work envelope.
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
        replay_work: u64,
    ) -> EditResult<bool, C::Error> {
        if !self.planning() {
            return Ok(false);
        }
        self.control
            .run_unit(|| {
                let end = self.counts[pool].checked_add(length).ok_or_else(overflow)?;
                let work = self
                    .replay_work
                    .checked_add(replay_work)
                    .ok_or_else(overflow)?;
                self.counts[pool] = end;
                self.replay_work = work;
                Ok(true)
            })
            .map_err(TypedStorageBuildError::Control)?
    }

    pub(super) fn actual_payload(&mut self) -> EditResult<Option<Payload>, C::Error> {
        let index = self.counts[2];
        let mode = &self.mode;
        self.replay_work = self.replay_work.checked_add(1).ok_or_else(overflow)?;
        self.control
            .run_unit(|| match mode {
                Mode::Compare(output) => output
                    .attributes
                    .get(index)
                    .map(|a| Some(a.payload))
                    .ok_or(TypedStorageBuildError::Invariant),
                _ => Ok(None),
            })
            .map_err(TypedStorageBuildError::Control)?
    }

    pub(super) fn actual_primitive(&mut self) -> EditResult<Option<StoredPrimitive>, C::Error> {
        let index = self.counts[1];
        let mode = &self.mode;
        self.replay_work = self.replay_work.checked_add(1).ok_or_else(overflow)?;
        self.control
            .run_unit(|| match mode {
                Mode::Compare(output) => output
                    .primitives
                    .get(index)
                    .copied()
                    .map(Some)
                    .ok_or(TypedStorageBuildError::Invariant),
                _ => Ok(None),
            })
            .map_err(TypedStorageBuildError::Control)?
    }

    pub(super) fn project<T>(&mut self, pool: usize, actual: Option<TableRange<T>>) {
        self.comparison = actual.map(|range| ComparisonSpan {
            pool,
            expected_start: self.counts[pool],
            actual_start: range.start(),
            length: range.len(),
        });
    }

    pub(super) fn indices(
        &mut self,
        vertex_count: u32,
        actual: Option<TableRange<u32>>,
        values: Option<(usize, impl Iterator<Item = EditResult<u32, C::Error>>)>,
    ) -> EditResult<Option<PrimitiveIndices>, C::Error> {
        let Some((length, values)) = values else {
            if matches!(self.mode, Mode::Compare(_)) && actual.is_some() {
                return Err(TypedStorageBuildError::Invariant);
            }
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
            self.replay_work = self
                .replay_work
                .checked_add(indices.len() as u64)
                .ok_or_else(overflow)?;
            self.counts[7] = start.checked_add(indices.len()).ok_or_else(overflow)?;
            Some(indices)
        } else {
            self.project(7, actual);
            for value in values {
                self.u32(value?)?;
            }
            if matches!(self.mode, Mode::Compare(_))
                && actual.is_none_or(|indices| indices.len() != self.counts[7] - start)
            {
                return Err(TypedStorageBuildError::Invariant);
            }
            None
        };
        self.primitive_index_count = self
            .primitive_index_count
            .checked_add((self.counts[7] - start) as u64)
            .ok_or_else(overflow)?;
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
        self.replay_work = self.replay_work.checked_add(1).ok_or_else(overflow)?;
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
                    Mode::Compare(output) => {
                        if !output.primitives.get(index).is_some_and(|actual| {
                            actual.topology == row.topology
                                && actual.vertex_count == row.vertex_count
                                && actual.corner_count == row.corner_count
                                && actual.face_count == row.face_count
                                && same_optional_range(
                                    actual.polygon_boundaries,
                                    row.polygon_boundaries,
                                )
                                && actual.material == row.material
                                && actual.attributes == row.attributes
                        }) {
                            return Err(TypedStorageBuildError::Invariant);
                        }
                    }
                }
                Ok(())
            })
            .map_err(TypedStorageBuildError::Control)??;
        self.counts[1] = index.checked_add(1).ok_or_else(overflow)?;
        Ok(())
    }

    pub(super) fn name(
        &mut self,
        source: &GeometryStorage,
        name: TextRange,
        kind: NameKind,
    ) -> EditResult<TextRange, C::Error> {
        let attribute = self.counts[2];
        let mesh = self.counts[0];
        let mode = &self.mode;
        self.replay_work = self.replay_work.checked_add(1).ok_or_else(overflow)?;
        let actual = self
            .control
            .run_unit(|| match mode {
                Mode::Compare(output) => {
                    let name = match kind {
                        NameKind::Mesh => output.logical_meshes.get(mesh).and_then(|m| m.name),
                        _ => output.attributes.get(attribute).and_then(|a| match kind {
                            NameKind::Custom => match a.semantic {
                                Semantic::Custom(name) => Some(name),
                                _ => None,
                            },
                            NameKind::TangentBasis => match a.tangent_conventions?.basis {
                                StoredTangentBasis::Namespaced { name, .. } => Some(name),
                                _ => None,
                            },
                            NameKind::TangentEncoding => match a.tangent_conventions?.encoding {
                                StoredTangentEncoding::Namespaced { name, .. } => Some(name),
                                _ => None,
                            },
                            NameKind::Mesh => None,
                        }),
                    };
                    name.map(Some).ok_or(TypedStorageBuildError::Invariant)
                }
                _ => Ok(None),
            })
            .map_err(TypedStorageBuildError::Control)??;
        self.project(4, actual.map(|name| name.0));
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
}

macro_rules! emit {
    ($method:ident, $field:ident, $pool:expr, $ty:ty, $same:expr) => {
        emit!(
            $method,
            $field,
            $pool,
            $ty,
            $same,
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
    ($method:ident, $field:ident, $pool:expr, $ty:ty, $same:expr, $write:expr) => {
        impl<C: TypedStorageBuildControl> Writer<'_, C> {
            pub(super) fn $method(&mut self, value: $ty) -> EditResult<usize, C::Error> {
                let index = self.counts[$pool];
                if $pool < 4 && self.plan_span($pool, 1, 0)? {
                    return Ok(index);
                }
                let comparison = self.comparison;
                let mode = &mut self.mode;
                self.replay_work = self.replay_work.checked_add(1).ok_or_else(overflow)?;
                let valid = self
                    .control
                    .run_unit(|| match mode {
                        Mode::Plan => false,
                        Mode::Build(output, capacities) => {
                            ($write)(&mut output.$field, value, capacities[$pool])
                        }
                        Mode::Compare(output) => {
                            let index = if $pool < 4 {
                                Some(index)
                            } else {
                                comparison.and_then(|span| span.index($pool, index))
                            };
                            index
                                .and_then(|i| output.$field.get(i))
                                .is_some_and(|actual| ($same)(*actual, value))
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

emit!(
    mesh,
    logical_meshes,
    0,
    StoredLogicalMesh,
    |a: StoredLogicalMesh, b: StoredLogicalMesh| a.primitives == b.primitives
        && same_optional_range(a.name.map(|n| n.0), b.name.map(|n| n.0))
);
emit!(
    attribute_row,
    attributes,
    2,
    StoredAttribute,
    |a: StoredAttribute, b: StoredAttribute| same_semantic(a.semantic, b.semantic)
        && same_conventions(a.tangent_conventions, b.tangent_conventions)
        && a.domain == b.domain
        && a.lanes == b.lanes
        && a.element_count == b.element_count
        && same_payload(a.payload, b.payload)
);
emit!(
    instance,
    mesh_instances,
    3,
    StoredMeshInstance,
    |a: StoredMeshInstance, b: StoredMeshInstance| a.owner_node == b.owner_node
        && a.logical_mesh == b.logical_mesh
);
emit!(
    f32,
    f32_values,
    5,
    f32,
    |a: f32, b: f32| a.to_bits() == b.to_bits(),
    |values: &mut FiniteScalarPool<f32>, value, plan| values.try_push(value, plan).is_ok()
);
emit!(
    f64,
    f64_values,
    6,
    f64,
    |a: f64, b: f64| a.to_bits() == b.to_bits(),
    |values: &mut FiniteScalarPool<f64>, value, plan| values.try_push(value, plan).is_ok()
);
emit!(
    u32,
    u32_values,
    7,
    u32,
    |a, b| a == b,
    |values: &mut GeometryU32Pool, value, plan| values.try_push(value, plan)
);
emit!(i32, i32_values, 8, i32, |a, b| a == b);

macro_rules! emit_tuple {
    ($method:ident, $field:ident, $pool:expr, $ty:ty) => {
        impl<C: TypedStorageBuildControl> Writer<'_, C> {
            pub(super) fn $method(&mut self, values: &[$ty]) -> EditResult<(), C::Error> {
                let index = self.counts[$pool];
                let comparison = self.comparison;
                let mode = &mut self.mode;
                self.replay_work = self.replay_work.checked_add(1).ok_or_else(overflow)?;
                let valid = self
                    .control
                    .run_unit(|| match mode {
                        Mode::Build(output, capacities) => output
                            .$field
                            .try_extend_tuple(values, capacities[$pool])
                            .is_ok(),
                        Mode::Compare(output) => {
                            values.iter().enumerate().all(|(offset, value)| {
                                index
                                    .checked_add(offset)
                                    .and_then(|i| comparison.and_then(|span| span.index($pool, i)))
                                    .and_then(|i| output.$field.get(i))
                                    .is_some_and(|actual| actual.to_bits() == value.to_bits())
                            })
                        }
                        Mode::Plan => false,
                    })
                    .map_err(TypedStorageBuildError::Control)?;
                if !valid {
                    return Err(TypedStorageBuildError::Invariant);
                }
                self.counts[$pool] = index.checked_add(values.len()).ok_or_else(overflow)?;
                Ok(())
            }
        }
    };
}

emit_tuple!(f32_tuple, f32_values, 5, f32);
emit_tuple!(f64_tuple, f64_values, 6, f64);

impl<C: TypedStorageBuildControl> Writer<'_, C> {
    pub(super) fn attribute(&mut self, value: StoredAttribute) -> EditResult<usize, C::Error> {
        let integer_count = value
            .payload
            .integer_value_count()
            .and_then(|count| self.integer_attribute_scalar_count.checked_add(count))
            .ok_or_else(overflow)?;
        let index = self.attribute_row(value)?;
        self.integer_attribute_scalar_count = integer_count;
        Ok(index)
    }

    fn byte(&mut self, value: u8) -> EditResult<(), C::Error> {
        let index = self.counts[4];
        let comparison = self.comparison;
        let mode = &mut self.mode;
        self.replay_work = self.replay_work.checked_add(1).ok_or_else(overflow)?;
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
                Mode::Compare(output) => {
                    comparison
                        .and_then(|span| span.index(4, index))
                        .and_then(|i| output.names.get(i))
                        == Some(&value)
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

// Referenced bytes and scalars have already been compared by the streaming writer.
// Descriptors compare kind, shape and declarations, independently of pool addresses.
fn same_optional_range<T>(a: Option<TableRange<T>>, b: Option<TableRange<T>>) -> bool {
    a.map(|r| r.len()) == b.map(|r| r.len())
}

fn same_semantic(a: Semantic, b: Semantic) -> bool {
    match (a, b) {
        (Semantic::Custom(a), Semantic::Custom(b)) => a.0.len() == b.0.len(),
        _ => a == b,
    }
}

fn same_conventions(
    a: Option<StoredTangentConventions>,
    b: Option<StoredTangentConventions>,
) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => {
            let basis = match (a.basis, b.basis) {
                (
                    StoredTangentBasis::Namespaced {
                        name: a,
                        version: av,
                    },
                    StoredTangentBasis::Namespaced {
                        name: b,
                        version: bv,
                    },
                ) => a.0.len() == b.0.len() && av == bv,
                (a, b) => a == b,
            };
            let encoding = match (a.encoding, b.encoding) {
                (
                    StoredTangentEncoding::Namespaced {
                        name: a,
                        version: av,
                    },
                    StoredTangentEncoding::Namespaced {
                        name: b,
                        version: bv,
                    },
                ) => a.0.len() == b.0.len() && av == bv,
                (a, b) => a == b,
            };
            basis && encoding
        }
        (None, None) => true,
        _ => false,
    }
}

fn same_payload(a: Payload, b: Payload) -> bool {
    match (a, b) {
        (Payload::DenseF32(a), Payload::DenseF32(b)) => a.len() == b.len(),
        (Payload::DenseF64(a), Payload::DenseF64(b)) => a.len() == b.len(),
        (Payload::DenseU32(a), Payload::DenseU32(b)) => a.len() == b.len(),
        (Payload::DenseI32(a), Payload::DenseI32(b)) => a.len() == b.len(),
        (
            Payload::SparseF32 {
                indices: a,
                values: av,
                default: ad,
            },
            Payload::SparseF32 {
                indices: b,
                values: bv,
                default: bd,
            },
        ) => a.len() == b.len() && av.len() == bv.len() && ad.len() == bd.len(),
        (
            Payload::SparseF64 {
                indices: a,
                values: av,
                default: ad,
            },
            Payload::SparseF64 {
                indices: b,
                values: bv,
                default: bd,
            },
        ) => a.len() == b.len() && av.len() == bv.len() && ad.len() == bd.len(),
        (
            Payload::SparseU32 {
                indices: a,
                values: av,
                default: ad,
            },
            Payload::SparseU32 {
                indices: b,
                values: bv,
                default: bd,
            },
        ) => a.len() == b.len() && av.len() == bv.len() && ad.len() == bd.len(),
        (
            Payload::SparseI32 {
                indices: a,
                values: av,
                default: ad,
            },
            Payload::SparseI32 {
                indices: b,
                values: bv,
                default: bd,
            },
        ) => a.len() == b.len() && av.len() == bv.len() && ad.len() == bd.len(),
        _ => false,
    }
}
