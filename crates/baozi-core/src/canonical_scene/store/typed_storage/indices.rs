//! Independently owned primitive fields and topology with checked Vertex-domain indices.

use std::ops::Deref;

use baozi_operation::__retained_store_integration::authority::{
    SharedOutputStorage, UniqueOutputStorage,
};
use baozi_operation::CapacityPlan;

#[cfg(test)]
use super::build::append;
use super::build::{BuildResult, TypedStorageBuildControl, TypedStorageBuildError, allocate};
use super::geometry::build::{
    GeometryConstructionError, GeometryStorageBuildError, append_source_chunks,
};
use super::geometry::error::GeometryAuthoringSemanticError;
use super::{StoredAttribute, StoredAttributePayload, StoredPrimitiveView, TableRange};
use crate::canonical_scene::store::production::Presence;
use crate::canonical_scene::store::production::input::geometry::GeometryValueSource;
use crate::geometry::TopologyKind;

mod attributes;

pub(in crate::canonical_scene::store) use attributes::{
    AttributeBlockChanges, PrimitiveAttributes, StoredAttributeBlock,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) struct GeometryIndexOutOfRange {
    pub primitive: usize,
    pub corner: usize,
    pub index: u32,
    pub vertex_count: u32,
}

#[derive(Debug)]
pub(in crate::canonical_scene::store) enum GeometryIndexWriteError<E> {
    Storage(TypedStorageBuildError<E>),
    OutOfRange(GeometryIndexOutOfRange),
}

impl<E> From<TypedStorageBuildError<E>> for GeometryIndexWriteError<E> {
    fn from(error: TypedStorageBuildError<E>) -> Self {
        Self::Storage(error)
    }
}

/// The vertex domain was checked before this span was written. Pool values cannot be mutated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) struct PrimitiveIndices {
    range: TableRange<u32>,
    vertex_count: u32,
}

impl PrimitiveIndices {
    #[cfg(test)]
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
pub(in crate::canonical_scene::store) struct StoredPrimitive {
    row: StoredPrimitiveView,
    topology: Option<UniqueOutputStorage<StoredTopologyPayload>>,
    position: Option<StoredAttribute>,
    primary: StoredAttributeBlock,
    secondary: Option<UniqueOutputStorage<StoredAttributeBlock>>,
}

pub(in crate::canonical_scene::store) struct PrimitiveFieldChanges {
    pub(in crate::canonical_scene::store) position:
        Option<SharedOutputStorage<StoredAttributePayload>>,
    pub(in crate::canonical_scene::store) primary: Option<AttributeBlockChanges>,
    pub(in crate::canonical_scene::store) secondary: Option<Vec<StoredAttribute>>,
    pub(in crate::canonical_scene::store) topology: Option<PrimitiveTopologyChange>,
}

/// Topology backing can be absent on either side of a reversible swap.
pub(in crate::canonical_scene::store) enum PrimitiveTopologyChange {
    Shape {
        kind: TopologyKind,
        corner_count: u32,
        face_count: u32,
        payload: Option<UniqueOutputStorage<StoredTopologyPayload>>,
    },
    Payload(Option<UniqueOutputStorage<StoredTopologyPayload>>),
}

impl PrimitiveFieldChanges {
    pub(in crate::canonical_scene::store) fn attribute_count(
        &self,
        source: &StoredPrimitive,
    ) -> usize {
        let primary = self
            .primary
            .as_ref()
            .map_or(source.primary.attributes().len(), |block| {
                block.attributes.len()
            });
        let secondary = self.secondary.as_ref().map_or_else(
            || {
                source
                    .secondary
                    .as_ref()
                    .map_or(0, |block| block.as_ref().attributes().len())
            },
            Vec::len,
        );
        usize::from(source.position.is_some()) + primary + secondary
    }
}

/// Both optional topology streams belong to this primitive, independently of all attributes.
#[derive(Debug)]
#[cfg_attr(test, derive(Clone))]
pub(in crate::canonical_scene::store) struct StoredTopologyPayload {
    pub(in crate::canonical_scene::store) values: GeometryU32Pool,
    pub(in crate::canonical_scene::store) indices: Option<PrimitiveIndices>,
    pub(in crate::canonical_scene::store) polygon_boundaries: Option<TableRange<u32>>,
}

impl StoredPrimitive {
    #[cfg(test)]
    #[expect(
        clippy::type_complexity,
        reason = "fixtures move each original owner without cloning"
    )]
    pub(in crate::canonical_scene::store) fn into_parts(
        self,
    ) -> (
        StoredPrimitiveView,
        Option<UniqueOutputStorage<StoredTopologyPayload>>,
        Option<StoredAttribute>,
        StoredAttributeBlock,
        Option<UniqueOutputStorage<StoredAttributeBlock>>,
    ) {
        (
            self.row,
            self.topology,
            self.position,
            self.primary,
            self.secondary,
        )
    }

    pub(in crate::canonical_scene::store) fn new<E>(
        row: StoredPrimitiveView,
        topology: Option<UniqueOutputStorage<StoredTopologyPayload>>,
        position: Option<StoredAttribute>,
        primary: StoredAttributeBlock,
        secondary: Option<UniqueOutputStorage<StoredAttributeBlock>>,
    ) -> BuildResult<Self, E> {
        if topology
            .as_ref()
            .and_then(|payload| payload.as_ref().indices)
            .is_some_and(|indices| indices.vertex_count != row.vertex_count)
        {
            return Err(TypedStorageBuildError::Invariant);
        }
        Ok(Self {
            row,
            topology,
            position,
            primary,
            secondary,
        })
    }

    pub(in crate::canonical_scene::store) fn position(&self) -> Option<&StoredAttribute> {
        self.position.as_ref()
    }

    pub(in crate::canonical_scene::store) fn primary(&self) -> &StoredAttributeBlock {
        &self.primary
    }

    pub(in crate::canonical_scene::store) fn secondary(
        &self,
    ) -> Option<&UniqueOutputStorage<StoredAttributeBlock>> {
        self.secondary.as_ref()
    }

    pub(in crate::canonical_scene::store) fn spatial_attributes(
        &self,
    ) -> impl ExactSizeIterator<Item = &StoredAttribute> + DoubleEndedIterator + Clone {
        PrimitiveAttributes::new(self.position(), self.primary.attributes(), &[]).into_iter()
    }

    pub(in crate::canonical_scene::store) fn attributes(&self) -> PrimitiveAttributes<'_> {
        PrimitiveAttributes::new(
            self.position(),
            self.primary.attributes(),
            self.secondary
                .as_ref()
                .map_or(&[], |block| block.as_ref().attributes()),
        )
    }

    pub(in crate::canonical_scene::store) fn attribute(
        &self,
        local: usize,
    ) -> Option<(&StoredAttribute, &[u8])> {
        let local = if let Some(position) = self.position() {
            if local == 0 {
                return Some((position, &[]));
            }
            local - 1
        } else {
            local
        };
        let (block, local) = if local < self.primary.attributes().len() {
            (&self.primary, local)
        } else {
            (
                self.secondary.as_ref()?.as_ref(),
                local - self.primary.attributes().len(),
            )
        };
        Some((block.attributes().get(local)?, block.names()))
    }

    /// Actual descriptor/text slice addresses for each block; absent secondary has no backing.
    #[cfg(test)]
    pub(in crate::canonical_scene::store) fn field_backings(&self) -> [usize; 4] {
        let secondary = self.secondary.as_ref().map(|block| block.as_ref());
        [
            self.primary.attributes().as_ptr() as usize,
            self.primary.names().as_ptr() as usize,
            secondary.map_or(0, |block| block.attributes().as_ptr() as usize),
            secondary.map_or(0, |block| block.names().as_ptr() as usize),
        ]
    }

    pub(in crate::canonical_scene::store) const fn view(&self) -> StoredPrimitiveView {
        self.row
    }

    #[cfg(test)]
    pub(in crate::canonical_scene::store) fn topology_payload(
        &self,
    ) -> Option<&UniqueOutputStorage<StoredTopologyPayload>> {
        self.topology.as_ref()
    }

    pub(super) fn swap_fields(&mut self, changes: &mut PrimitiveFieldChanges) {
        let secondary = if changes.secondary.is_some() {
            Some(
                self.secondary
                    .as_mut()
                    .expect("a checked secondary delta retains its source block")
                    .as_mut()
                    .attributes_mut(),
            )
        } else {
            None
        };
        if let Some(payload) = &mut changes.position {
            let position = self
                .position
                .as_mut()
                .expect("a checked Position delta retains its source descriptor");
            std::mem::swap(&mut position.payload, payload);
        }
        if let Some(primary) = &mut changes.primary {
            primary.swap(&mut self.primary);
        }
        if let (Some(values), Some(target)) = (&mut changes.secondary, secondary) {
            std::mem::swap(values, target);
        }
        if let Some(topology) = &mut changes.topology {
            let payload = match topology {
                PrimitiveTopologyChange::Shape {
                    kind,
                    corner_count,
                    face_count,
                    payload,
                } => {
                    std::mem::swap(&mut self.row.topology, kind);
                    std::mem::swap(&mut self.row.corner_count, corner_count);
                    std::mem::swap(&mut self.row.face_count, face_count);
                    payload
                }
                PrimitiveTopologyChange::Payload(payload) => payload,
            };
            std::mem::swap(&mut self.topology, payload);
        }
    }

    pub(in crate::canonical_scene::store) fn indices(&self) -> Option<&[u32]> {
        let topology = self.topology.as_ref()?.as_ref();
        topology.indices?.range.get(&topology.values)
    }

    pub(in crate::canonical_scene::store) fn polygon_face_sizes(&self) -> Option<&[u32]> {
        let topology = self.topology.as_ref()?.as_ref();
        topology.polygon_boundaries?.get(&topology.values)
    }
}

impl std::fmt::Debug for StoredPrimitive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredPrimitive")
            .field("row", &self.row)
            .field("position", &self.position)
            .field("primary", &self.primary)
            .field(
                "secondary",
                &self.secondary.as_ref().map(|block| block.as_ref()),
            )
            .field(
                "topology",
                &self.topology.as_ref().map(|payload| payload.as_ref()),
            )
            .finish()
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
        Self {
            row,
            topology: None,
            position: None,
            primary: StoredAttributeBlock::new(Vec::new(), None),
            secondary: None,
        }
    }
}

#[cfg(test)]
impl std::ops::DerefMut for StoredPrimitive {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.row
    }
}

/// Only this primitive's polygon boundaries and sealed index spans use this pool.
/// Later appends cannot change an already checked index span.
#[derive(Debug)]
#[cfg_attr(test, derive(Clone))]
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

    #[cfg(test)]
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
            self.append_authored_chunk(
                plan,
                primitive,
                vertex_count,
                chunk_index * Self::INDICES_PER_ACTION,
                chunk,
                control,
            )?;
        }
        Ok(Some(PrimitiveIndices {
            range: TableRange::new(start, values.len()),
            vertex_count,
        }))
    }

    pub(in crate::canonical_scene::store) fn append_authored_indices_source<
        C: TypedStorageBuildControl,
        E,
    >(
        &mut self,
        plan: CapacityPlan,
        primitive: usize,
        vertex_count: u32,
        count: u32,
        source: &dyn GeometryValueSource<u32, E>,
        control: &mut C,
    ) -> Result<PrimitiveIndices, GeometryConstructionError<C::Error, E>> {
        let start = self.values.len();
        append_source_chunks(
            source,
            count as usize,
            |scalar_offset, expected, actual| GeometryAuthoringSemanticError::IndexSourceCount {
                primitive,
                scalar_offset,
                expected,
                actual,
            },
            control,
            |offset, chunk, control| {
                self.append_authored_chunk(plan, primitive, vertex_count, offset, chunk, control)
            },
        )?;
        Ok(PrimitiveIndices {
            range: TableRange::new(start, count as usize),
            vertex_count,
        })
    }

    fn append_authored_chunk<C: TypedStorageBuildControl>(
        &mut self,
        plan: CapacityPlan,
        primitive: usize,
        vertex_count: u32,
        scalar_offset: usize,
        chunk: &[u32],
        control: &mut C,
    ) -> Result<(), GeometryStorageBuildError<C::Error>> {
        control
            .run_bounded_unit(chunk.len() as u16, || {
                if let Some(offset) = chunk.iter().position(|&index| index >= vertex_count) {
                    return Err(GeometryAuthoringSemanticError::VertexIndexOutOfRange {
                        primitive,
                        corner: scalar_offset + offset,
                        index: chunk[offset],
                        vertex_count,
                    }
                    .into());
                }
                if !self.try_extend_tuple(chunk, plan) {
                    return Err(TypedStorageBuildError::Invariant.into());
                }
                Ok(())
            })
            .map_err(TypedStorageBuildError::Control)?
    }

    /// New or remapped indices qualify at the same action that writes each value.
    /// A failed or interrupted prefix never yields a span that can be attached to a primitive.
    pub(in crate::canonical_scene::store) fn append_indices<C: TypedStorageBuildControl>(
        &mut self,
        plan: CapacityPlan,
        primitive: usize,
        vertex_count: u32,
        values: impl IntoIterator<Item = BuildResult<(usize, u32), C::Error>>,
        control: &mut C,
    ) -> Result<PrimitiveIndices, GeometryIndexWriteError<C::Error>> {
        let start = self.values.len();
        for value in values {
            control
                .run_unit(|| {
                    let (corner, value) = value?;
                    if value >= vertex_count {
                        return Err(GeometryIndexWriteError::OutOfRange(
                            GeometryIndexOutOfRange {
                                primitive,
                                corner,
                                index: value,
                                vertex_count,
                            },
                        ));
                    }
                    if !self.try_push(value, plan) {
                        return Err(TypedStorageBuildError::Invariant.into());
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
    use super::super::StoredPrimitiveView;
    use super::super::build::capacity;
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

        fn run_string_units<R>(
            &mut self,
            bytes: u16,
            action: impl FnOnce() -> R,
        ) -> Result<R, Self::Error> {
            if bytes == 0 {
                return Ok(action());
            }
            for _ in 1..bytes {
                self.run_unit(|| ())?;
            }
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
                pool.append_indices(
                    plan,
                    4,
                    3,
                    [Ok((5, 2)), Ok((9, 0)), Ok((17, invalid)), Ok((31, 1))],
                    &mut control,
                ),
                Err(GeometryIndexWriteError::OutOfRange(GeometryIndexOutOfRange {
                    primitive: 4,
                    corner: 17,
                    index,
                    vertex_count: 3,
                })) if index == invalid,
            ));
            assert_eq!(pool.as_slice(), &[2, 0]);
            assert_eq!(control.completed, 3);
        }
    }

    #[test]
    fn index_spans_survive_later_appends_and_cannot_bind_a_different_vertex_domain() {
        use super::super::geometry::fixtures::GeometryFixtures;

        let plan = capacity::<u32>(6).unwrap();
        let mut pool = GeometryU32Pool::allocate::<()>(plan).unwrap();
        let indices = pool
            .append_indices(
                plan,
                0,
                3,
                [Ok((0, 2)), Ok((1, 0)), Ok((2, 1))],
                &mut Control::default(),
            )
            .unwrap();
        pool.append(plan, &[u32::MAX, 0, 7], &mut Control::default())
            .unwrap();
        assert_eq!(indices.range().get(&pool), Some(&[2, 0, 1][..]));
        let row = StoredPrimitiveView {
            topology: TopologyKind::TriangleList,
            vertex_count: 2,
            corner_count: 3,
            face_count: 1,
            material: crate::MaterialAssignment::Unspecified,
        };
        let mut fixtures = GeometryFixtures::new();
        let topology = fixtures.topology(3, Some(&[2, 0, 1]), None);
        assert!(matches!(
            StoredPrimitive::new::<()>(
                row,
                topology,
                None,
                StoredAttributeBlock::new(Vec::new(), None),
                None
            ),
            Err(TypedStorageBuildError::Invariant)
        ));
        let topology = fixtures.topology(3, Some(&[2, 0, 1]), None);
        let primitive = StoredPrimitive::new::<()>(
            StoredPrimitiveView {
                vertex_count: 3,
                ..row
            },
            topology,
            None,
            StoredAttributeBlock::new(Vec::new(), None),
            None,
        )
        .unwrap();
        let primitive = fixtures.finish_value(primitive);
        assert_eq!(primitive.indices(), Some(&[2, 0, 1][..]));
    }

    #[test]
    fn index_writes_obey_capacity_and_cancellation_without_returning_a_partial_span() {
        let allocation = capacity::<u32>(8).unwrap();
        let admitted = capacity::<u32>(2).unwrap();
        let mut pool = GeometryU32Pool::allocate::<()>(allocation).unwrap();
        assert!(matches!(
            pool.append_indices(
                admitted,
                0,
                3,
                [Ok((0, 0)), Ok((1, 1)), Ok((2, 2))],
                &mut Control::default(),
            ),
            Err(GeometryIndexWriteError::Storage(
                TypedStorageBuildError::Invariant
            ))
        ));
        assert_eq!(pool.as_slice(), &[0, 1]);
        let mut control = Control {
            completed: 0,
            stop: Some(1),
        };
        assert!(matches!(
            pool.append_indices(
                allocation,
                0,
                3,
                [Ok((0, 2)), Ok((1, 0)), Ok((2, 1))],
                &mut control,
            ),
            Err(GeometryIndexWriteError::Storage(
                TypedStorageBuildError::Control(())
            ))
        ));
        assert_eq!(pool.as_slice(), &[0, 1, 2]);
        let empty = pool
            .append_indices(
                allocation,
                0,
                0,
                std::iter::empty(),
                &mut Control::default(),
            )
            .unwrap();
        assert!(empty.is_empty());
        assert!(matches!(
            pool.append_indices(allocation, 0, 0, [Ok((0, 0))], &mut Control::default(),),
            Err(GeometryIndexWriteError::OutOfRange(
                GeometryIndexOutOfRange {
                    primitive: 0,
                    corner: 0,
                    index: 0,
                    vertex_count: 0,
                }
            ))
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
