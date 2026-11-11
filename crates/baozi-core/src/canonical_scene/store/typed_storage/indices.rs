//! Append-only integer storage and primitive-local index spans.

use std::ops::Deref;

use baozi_operation::CapacityPlan;

use super::build::{
    BuildResult, TypedStorageBuildControl, TypedStorageBuildError, allocate, append,
};
use super::geometry::build::GeometryStorageBuildError;
use super::geometry::error::GeometryAuthoringSemanticError;
use super::{StoredPrimitiveView, TableRange};
use crate::canonical_scene::store::production::Presence;

/// The vertex domain was checked before this span was written. Pool values cannot be mutated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) struct PrimitiveIndices {
    range: TableRange<u32>,
    vertex_count: u32,
}

impl PrimitiveIndices {
    pub(in crate::canonical_scene::store) const fn range(self) -> TableRange<u32> {
        self.range
    }
}

impl Deref for PrimitiveIndices {
    type Target = TableRange<u32>;

    fn deref(&self) -> &Self::Target {
        &self.range
    }
}

/// Readers borrow the descriptor; writers must supply a qualified index span with its domain.
#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) struct StoredPrimitive {
    row: StoredPrimitiveView,
}

impl StoredPrimitive {
    pub(in crate::canonical_scene::store) fn new<E>(
        mut row: StoredPrimitiveView,
        indices: Option<PrimitiveIndices>,
    ) -> BuildResult<Self, E> {
        if indices.is_some_and(|indices| indices.vertex_count != row.vertex_count) {
            return Err(TypedStorageBuildError::Invariant);
        }
        row.indices = indices.map(PrimitiveIndices::range);
        Ok(Self { row })
    }
}

impl Deref for StoredPrimitive {
    type Target = StoredPrimitiveView;

    fn deref(&self) -> &Self::Target {
        &self.row
    }
}

#[cfg(test)]
impl From<StoredPrimitiveView> for StoredPrimitive {
    fn from(row: StoredPrimitiveView) -> Self {
        Self { row }
    }
}

#[cfg(test)]
impl std::ops::DerefMut for StoredPrimitive {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.row
    }
}

/// Attributes and polygon boundaries share this pool with sealed primitive index spans.
/// Only append operations are exposed, so later non-index writes cannot change an index span.
#[derive(Debug)]
pub(in crate::canonical_scene::store) struct GeometryU32Pool {
    values: Vec<u32>,
}

impl GeometryU32Pool {
    pub(in crate::canonical_scene::store) const INDICES_PER_ACTION: usize = 32;

    pub(in crate::canonical_scene::store) fn allocate<E>(
        plan: CapacityPlan,
    ) -> BuildResult<Self, E> {
        Ok(Self {
            values: allocate(plan)?,
        })
    }

    pub(in crate::canonical_scene::store) fn append<C: TypedStorageBuildControl>(
        &mut self,
        plan: CapacityPlan,
        values: &[u32],
        control: &mut C,
    ) -> BuildResult<TableRange<u32>, C::Error> {
        append(&mut self.values, plan, values, control)
    }

    pub(in crate::canonical_scene::store) fn try_push(
        &mut self,
        value: u32,
        plan: CapacityPlan,
    ) -> bool {
        if self.values.len() >= plan.desired_capacity()
            || self.values.len() == self.values.capacity()
        {
            return false;
        }
        self.values.push(value);
        true
    }

    pub(in crate::canonical_scene::store) fn try_extend_tuple(
        &mut self,
        values: &[u32],
        plan: CapacityPlan,
    ) -> bool {
        if values.is_empty()
            || values.len() > usize::from(u8::MAX)
            || self
                .values
                .len()
                .checked_add(values.len())
                .is_none_or(|end| end > plan.desired_capacity() || end > self.values.capacity())
        {
            return false;
        }
        self.values.extend_from_slice(values);
        true
    }

    /// Authored indices qualify in the bounded action that appends each slice. A failed prefix
    /// never yields a sealed span, and diagnostics retain original primitive/corner IDs.
    pub(in crate::canonical_scene::store) fn append_authored_indices<
        C: TypedStorageBuildControl,
    >(
        &mut self,
        plan: CapacityPlan,
        primitive: usize,
        vertex_count: u32,
        source: Presence<&[u32]>,
        control: &mut C,
    ) -> Result<Option<PrimitiveIndices>, GeometryStorageBuildError<C::Error>> {
        let Presence::Present(values) = source else {
            return Ok(None);
        };
        let start = self.values.len();
        for (chunk_index, chunk) in values.chunks(Self::INDICES_PER_ACTION).enumerate() {
            control
                .run_bounded_unit(
                    chunk.len() as u16,
                    || -> Result<(), GeometryStorageBuildError<C::Error>> {
                        if let Some(offset) = chunk.iter().position(|&index| index >= vertex_count)
                        {
                            return Err(GeometryAuthoringSemanticError::VertexIndexOutOfRange {
                                primitive,
                                corner: chunk_index * Self::INDICES_PER_ACTION + offset,
                                index: chunk[offset],
                                vertex_count,
                            }
                            .into());
                        }
                        if !self.try_extend_tuple(chunk, plan) {
                            return Err(TypedStorageBuildError::Invariant.into());
                        }
                        Ok(())
                    },
                )
                .map_err(TypedStorageBuildError::Control)??;
        }
        Ok(Some(PrimitiveIndices {
            range: TableRange::new(start, values.len()),
            vertex_count,
        }))
    }

    /// New or remapped indices qualify at the same action that writes each value.
    /// A failed or interrupted prefix never yields a span that can be attached to a primitive.
    pub(in crate::canonical_scene::store) fn append_indices<C: TypedStorageBuildControl>(
        &mut self,
        plan: CapacityPlan,
        vertex_count: u32,
        values: impl IntoIterator<Item = BuildResult<u32, C::Error>>,
        control: &mut C,
    ) -> BuildResult<PrimitiveIndices, C::Error> {
        let start = self.values.len();
        for value in values {
            control
                .run_unit(|| {
                    let value = value?;
                    if value >= vertex_count || !self.try_push(value, plan) {
                        return Err(TypedStorageBuildError::Invariant);
                    }
                    Ok(())
                })
                .map_err(TypedStorageBuildError::Control)??;
        }
        Ok(PrimitiveIndices {
            range: TableRange::new(start, self.values.len() - start),
            vertex_count,
        })
    }

    /// The immutable source owns both the sealed primitive and its append-only index pool.
    pub(in crate::canonical_scene::store) fn append_inherited_indices<
        C: TypedStorageBuildControl,
    >(
        &mut self,
        plan: CapacityPlan,
        source: &super::GeometryStorage,
        row: usize,
        control: &mut C,
    ) -> BuildResult<Option<PrimitiveIndices>, C::Error> {
        let primitive = source
            .primitives
            .get(row)
            .ok_or(TypedStorageBuildError::Invariant)?;
        let Some(range) = primitive.indices else {
            return Ok(None);
        };
        let values = range
            .get(&source.u32_values)
            .ok_or(TypedStorageBuildError::Invariant)?;
        let start = self.values.len();
        for chunk in values.chunks(Self::INDICES_PER_ACTION) {
            if !control
                .run_unit(|| self.try_extend_tuple(chunk, plan))
                .map_err(TypedStorageBuildError::Control)?
            {
                return Err(TypedStorageBuildError::Invariant);
            }
        }
        Ok(Some(PrimitiveIndices {
            range: TableRange::new(start, values.len()),
            vertex_count: primitive.vertex_count,
        }))
    }
}

impl Deref for GeometryU32Pool {
    type Target = Vec<u32>;

    fn deref(&self) -> &Self::Target {
        &self.values
    }
}

// Internal corruption tests deliberately bypass construction, as they do for table descriptors.
#[cfg(test)]
impl From<Vec<u32>> for GeometryU32Pool {
    fn from(values: Vec<u32>) -> Self {
        Self { values }
    }
}

#[cfg(test)]
impl std::ops::DerefMut for GeometryU32Pool {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.values
    }
}

#[cfg(test)]
mod tests {
    use super::super::build::capacity;
    use super::super::{StoredAttribute, StoredPrimitiveView};
    use super::*;
    use crate::geometry::TopologyKind;

    #[derive(Default)]
    struct Control {
        completed: usize,
        stop: Option<usize>,
    }

    impl TypedStorageBuildControl for Control {
        type Error = ();

        fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
            if self.stop == Some(self.completed) {
                return Err(());
            }
            self.completed += 1;
            Ok(action())
        }

        fn run_string_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
            self.run_unit(action)
        }
    }

    #[test]
    fn index_writes_reject_the_first_out_of_range_value_before_it_reaches_the_pool() {
        for invalid in [3, u32::MAX] {
            let plan = capacity::<u32>(4).unwrap();
            let mut pool = GeometryU32Pool::allocate::<()>(plan).unwrap();
            let mut control = Control::default();
            assert!(matches!(
                pool.append_indices(plan, 3, [Ok(2), Ok(0), Ok(invalid), Ok(1)], &mut control),
                Err(TypedStorageBuildError::Invariant),
            ));
            assert_eq!(pool.as_slice(), &[2, 0]);
            assert_eq!(control.completed, 3);
        }
    }

    #[test]
    fn index_spans_survive_later_appends_and_cannot_bind_a_different_vertex_domain() {
        let plan = capacity::<u32>(6).unwrap();
        let mut pool = GeometryU32Pool::allocate::<()>(plan).unwrap();
        let indices = pool
            .append_indices(plan, 3, [Ok(2), Ok(0), Ok(1)], &mut Control::default())
            .unwrap();
        let row = StoredPrimitiveView {
            topology: TopologyKind::TriangleList,
            vertex_count: 2,
            corner_count: 3,
            face_count: 1,
            polygon_boundaries: None,
            indices: None,
            material: crate::MaterialAssignment::Unspecified,
            attributes: TableRange::<StoredAttribute>::new(0, 0),
        };
        assert!(matches!(
            StoredPrimitive::new::<()>(row, Some(indices)),
            Err(TypedStorageBuildError::Invariant)
        ));
        let primitive = StoredPrimitive::new::<()>(
            StoredPrimitiveView {
                vertex_count: 3,
                ..row
            },
            Some(indices),
        )
        .unwrap();
        pool.append(plan, &[u32::MAX, 0, 7], &mut Control::default())
            .unwrap();
        assert_eq!(primitive.indices.unwrap().get(&pool), Some(&[2, 0, 1][..]));
    }

    #[test]
    fn index_writes_obey_capacity_and_cancellation_without_returning_a_partial_span() {
        let allocation = capacity::<u32>(8).unwrap();
        let admitted = capacity::<u32>(2).unwrap();
        let mut pool = GeometryU32Pool::allocate::<()>(allocation).unwrap();
        assert!(matches!(
            pool.append_indices(admitted, 3, [Ok(0), Ok(1), Ok(2)], &mut Control::default(),),
            Err(TypedStorageBuildError::Invariant)
        ));
        assert_eq!(pool.as_slice(), &[0, 1]);
        let mut control = Control {
            completed: 0,
            stop: Some(1),
        };
        assert!(matches!(
            pool.append_indices(allocation, 3, [Ok(2), Ok(0), Ok(1)], &mut control,),
            Err(TypedStorageBuildError::Control(()))
        ));
        assert_eq!(pool.as_slice(), &[0, 1, 2]);
        let empty = pool
            .append_indices(allocation, 0, std::iter::empty(), &mut Control::default())
            .unwrap();
        assert!(empty.is_empty());
        assert!(matches!(
            pool.append_indices(allocation, 0, [Ok(0)], &mut Control::default(),),
            Err(TypedStorageBuildError::Invariant)
        ));
    }

    #[test]
    fn authored_indices_keep_original_coordinates_and_deny_before_observing_a_bad_value() {
        let plan = capacity::<u32>(300).unwrap();
        let mut values = [0; 300];
        values[257] = 3;
        let mut pool = GeometryU32Pool::allocate::<()>(plan).unwrap();
        let mut control = Control::default();
        assert!(matches!(
            pool.append_authored_indices(plan, 4, 3, Presence::Present(&values), &mut control),
            Err(GeometryStorageBuildError::Semantic(
                GeometryAuthoringSemanticError::VertexIndexOutOfRange {
                    primitive: 4,
                    corner: 257,
                    index: 3,
                    vertex_count: 3,
                }
            ))
        ));
        assert_eq!(pool.len(), 256);
        assert_eq!(control.completed, 9);
        let mut pool = GeometryU32Pool::allocate::<()>(plan).unwrap();
        let mut denied = Control {
            completed: 0,
            stop: Some(8),
        };
        assert!(matches!(
            pool.append_authored_indices(plan, 4, 3, Presence::Present(&values), &mut denied),
            Err(GeometryStorageBuildError::Storage(
                TypedStorageBuildError::Control(())
            ))
        ));
        assert_eq!(pool.len(), 256);
        assert_eq!(denied.completed, 8);
        let missing = pool
            .append_authored_indices(plan, 4, 3, Presence::Absent, &mut Control::default())
            .unwrap();
        let empty = pool
            .append_authored_indices(plan, 4, 3, Presence::Present(&[]), &mut Control::default())
            .unwrap();
        assert!(missing.is_none());
        assert!(empty.unwrap().is_empty());
    }
}
