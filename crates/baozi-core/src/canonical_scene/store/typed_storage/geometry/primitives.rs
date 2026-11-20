use std::ops::Index;

use baozi_operation::CapacityPlan;

use super::super::StoredPrimitive;
use super::super::build::{
    BuildResult, TypedStorageBuildControl, TypedStorageBuildError, allocate, finish, push,
};
use super::super::indices::{PrimitiveFieldChanges, PrimitiveTopologyChange};
use crate::PrimitiveTopologies;

#[derive(Clone, Copy, Default)]
pub(in crate::canonical_scene::store) struct PrimitiveTableStats {
    pub(in crate::canonical_scene::store) attribute_count: usize,
    // Logical mesh ranges already address the complete primitive table with u32 ends.
    topology_counts: [u32; 8],
    topologies: PrimitiveTopologies,
}

pub(in crate::canonical_scene::store) type BuiltPrimitiveRows =
    (Vec<StoredPrimitive>, PrimitiveTableStats, u64);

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
        self.topologies.insert(primitive.topology);
        Some(self)
    }

    pub(in crate::canonical_scene::store) fn with_changed(
        mut self,
        original: &StoredPrimitive,
        replacement: &PrimitiveFieldChanges,
    ) -> Option<Self> {
        self.attribute_count = self
            .attribute_count
            .checked_sub(original.attributes().len())?;
        self.attribute_count = self
            .attribute_count
            .checked_add(replacement.attribute_count(original))?;
        if let Some(PrimitiveTopologyChange::Shape { kind, .. }) = &replacement.topology
            && original.topology != *kind
        {
            let count = &mut self.topology_counts[original.topology as usize];
            *count = count.checked_sub(1)?;
            if *count == 0 {
                self.topologies.remove(original.topology);
            }
            let count = &mut self.topology_counts[*kind as usize];
            *count = count.checked_add(1)?;
            self.topologies.insert(*kind);
        }
        Some(self)
    }
}

pub(in crate::canonical_scene::store) struct PrimitiveTable {
    rows: Vec<StoredPrimitive>,
    stats: PrimitiveTableStats,
}

impl PrimitiveTable {
    pub(in crate::canonical_scene::store) const fn new(
        rows: Vec<StoredPrimitive>,
        stats: PrimitiveTableStats,
    ) -> Self {
        Self { rows, stats }
    }

    pub(in crate::canonical_scene::store) fn len(&self) -> usize {
        self.rows.len()
    }

    #[cfg(test)]
    pub(in crate::canonical_scene::store) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    #[cfg(test)]
    pub(in crate::canonical_scene::store) fn capacity(&self) -> usize {
        self.rows.capacity()
    }

    pub(in crate::canonical_scene::store) fn get(&self, index: usize) -> Option<&StoredPrimitive> {
        self.rows.get(index)
    }

    pub(in crate::canonical_scene::store) fn iter(
        &self,
    ) -> impl ExactSizeIterator<Item = &StoredPrimitive> + DoubleEndedIterator {
        self.rows.iter()
    }

    pub(in crate::canonical_scene::store) const fn stats(&self) -> PrimitiveTableStats {
        self.stats
    }

    #[inline]
    pub(in crate::canonical_scene::store) fn topologies(&self) -> PrimitiveTopologies {
        self.stats.topologies
    }

    pub(in crate::canonical_scene::store) fn swap_fields(
        &mut self,
        row: usize,
        replacement: &mut PrimitiveFieldChanges,
    ) {
        self.rows[row].swap_fields(replacement);
    }

    pub(in crate::canonical_scene::store) fn replace_stats(
        &mut self,
        stats: PrimitiveTableStats,
    ) -> PrimitiveTableStats {
        std::mem::replace(&mut self.stats, stats)
    }
}

impl Index<usize> for PrimitiveTable {
    type Output = StoredPrimitive;

    fn index(&self, index: usize) -> &Self::Output {
        &self.rows[index]
    }
}

impl<'a> IntoIterator for &'a PrimitiveTable {
    type Item = &'a StoredPrimitive;
    type IntoIter = std::slice::Iter<'a, StoredPrimitive>;

    fn into_iter(self) -> Self::IntoIter {
        self.rows.iter()
    }
}

pub(in crate::canonical_scene::store) struct PrimitiveTableBuilder {
    rows: Vec<StoredPrimitive>,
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
        primitive: StoredPrimitive,
        capacity: CapacityPlan,
        control: &mut C,
    ) -> BuildResult<(), C::Error> {
        let stats = self
            .stats
            .with_added(&primitive)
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
