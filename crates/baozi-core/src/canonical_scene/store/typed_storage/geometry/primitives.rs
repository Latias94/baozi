use std::ops::Index;

use baozi_operation::__retained_store_integration::authority::{
    RetainedStorage, SharedRetainedStorage,
};
use baozi_operation::CapacityPlan;

use super::super::StoredPrimitive;
use super::super::build::{
    BuildResult, TypedStorageBuildControl, TypedStorageBuildError, allocate, finish, push,
};
use crate::{PrimitiveTopologies, TopologyKind};

const TOPOLOGIES: [TopologyKind; 8] = [
    TopologyKind::Points,
    TopologyKind::LineList,
    TopologyKind::LineStrip,
    TopologyKind::LineLoop,
    TopologyKind::TriangleList,
    TopologyKind::TriangleStrip,
    TopologyKind::TriangleFan,
    TopologyKind::Polygons,
];

#[derive(Clone, Copy, Default)]
pub(in crate::canonical_scene::store) struct PrimitiveTableStats {
    pub(in crate::canonical_scene::store) attribute_count: usize,
    topology_counts: [usize; 8],
}

pub(in crate::canonical_scene::store) type BuiltPrimitiveRows = (
    Vec<SharedRetainedStorage<StoredPrimitive>>,
    PrimitiveTableStats,
    u64,
);

impl PrimitiveTableStats {
    pub(in crate::canonical_scene::store) fn with_added(
        mut self,
        primitive: &StoredPrimitive,
    ) -> Option<Self> {
        self.attribute_count = self
            .attribute_count
            .checked_add(primitive.attributes().len())?;
        let count = &mut self.topology_counts[primitive.topology as usize];
        *count = count.checked_add(1)?;
        Some(self)
    }

    pub(in crate::canonical_scene::store) fn with_replaced(
        mut self,
        original: &StoredPrimitive,
        replacement: &StoredPrimitive,
    ) -> Option<Self> {
        self.attribute_count = self
            .attribute_count
            .checked_sub(original.attributes().len())?;
        let count = &mut self.topology_counts[original.topology as usize];
        *count = count.checked_sub(1)?;
        self.with_added(replacement)
    }

    fn topologies(self) -> PrimitiveTopologies {
        let mut present = PrimitiveTopologies::default();
        for (topology, count) in TOPOLOGIES.into_iter().zip(self.topology_counts) {
            if count != 0 {
                present.insert(topology);
            }
        }
        present
    }
}

pub(in crate::canonical_scene::store) struct PrimitiveTable {
    rows: RetainedStorage<Vec<SharedRetainedStorage<StoredPrimitive>>>,
    stats: PrimitiveTableStats,
}

impl PrimitiveTable {
    pub(in crate::canonical_scene::store) const fn new(
        rows: RetainedStorage<Vec<SharedRetainedStorage<StoredPrimitive>>>,
        stats: PrimitiveTableStats,
    ) -> Self {
        Self { rows, stats }
    }

    pub(in crate::canonical_scene::store) fn len(&self) -> usize {
        self.rows.as_ref().len()
    }

    #[cfg(test)]
    pub(in crate::canonical_scene::store) fn is_empty(&self) -> bool {
        self.rows.as_ref().is_empty()
    }

    pub(in crate::canonical_scene::store) fn get(&self, index: usize) -> Option<&StoredPrimitive> {
        self.owner(index).map(AsRef::as_ref)
    }

    pub(in crate::canonical_scene::store) fn owner(
        &self,
        index: usize,
    ) -> Option<&SharedRetainedStorage<StoredPrimitive>> {
        self.rows.as_ref().get(index)
    }

    pub(in crate::canonical_scene::store) fn iter(
        &self,
    ) -> impl ExactSizeIterator<Item = &StoredPrimitive> + DoubleEndedIterator {
        self.rows.as_ref().iter().map(AsRef::as_ref)
    }

    pub(in crate::canonical_scene::store) const fn stats(&self) -> PrimitiveTableStats {
        self.stats
    }

    pub(in crate::canonical_scene::store) fn topologies(&self) -> PrimitiveTopologies {
        self.stats.topologies()
    }

    pub(in crate::canonical_scene::store) fn replace(
        &mut self,
        index: usize,
        replacement: SharedRetainedStorage<StoredPrimitive>,
        stats: PrimitiveTableStats,
    ) -> (SharedRetainedStorage<StoredPrimitive>, PrimitiveTableStats) {
        let original = self.rows.replace_member(index, replacement);
        let original_stats = std::mem::replace(&mut self.stats, stats);
        (original, original_stats)
    }
}

impl Index<usize> for PrimitiveTable {
    type Output = StoredPrimitive;

    fn index(&self, index: usize) -> &Self::Output {
        self.rows.as_ref()[index].as_ref()
    }
}

impl<'a> IntoIterator for &'a PrimitiveTable {
    type Item = &'a StoredPrimitive;
    type IntoIter = std::iter::Map<
        std::slice::Iter<'a, SharedRetainedStorage<StoredPrimitive>>,
        fn(&'a SharedRetainedStorage<StoredPrimitive>) -> &'a StoredPrimitive,
    >;

    fn into_iter(self) -> Self::IntoIter {
        self.rows.as_ref().iter().map(AsRef::as_ref)
    }
}

pub(in crate::canonical_scene::store) struct PrimitiveTableBuilder {
    rows: Vec<SharedRetainedStorage<StoredPrimitive>>,
    stats: PrimitiveTableStats,
}

impl PrimitiveTableBuilder {
    pub(in crate::canonical_scene::store) fn allocate<E>(
        capacity: CapacityPlan,
    ) -> BuildResult<Self, E> {
        Ok(Self {
            rows: allocate(capacity)?,
            stats: PrimitiveTableStats::default(),
        })
    }

    pub(in crate::canonical_scene::store) fn push<C: TypedStorageBuildControl>(
        &mut self,
        primitive: SharedRetainedStorage<StoredPrimitive>,
        capacity: CapacityPlan,
        control: &mut C,
    ) -> BuildResult<(), C::Error> {
        let stats = self
            .stats
            .with_added(primitive.as_ref())
            .ok_or(TypedStorageBuildError::Invariant)?;
        push(&mut self.rows, capacity, primitive, control)?;
        self.stats = stats;
        Ok(())
    }

    pub(in crate::canonical_scene::store) fn len(&self) -> usize {
        self.rows.len()
    }

    pub(in crate::canonical_scene::store) fn finish<E>(
        self,
        capacity: CapacityPlan,
    ) -> BuildResult<BuiltPrimitiveRows, E> {
        let bytes = finish(&self.rows, capacity)?;
        Ok((self.rows, self.stats, bytes))
    }
}
