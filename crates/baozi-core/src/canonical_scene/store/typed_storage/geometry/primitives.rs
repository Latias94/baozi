//! Append-only primitive rows with the topology set established by their actual writes.

use std::ops::Deref;

use baozi_operation::CapacityPlan;

use super::super::StoredPrimitive;
use super::super::build::{BuildResult, allocate};
use crate::PrimitiveTopologies;

pub(in crate::canonical_scene::store) struct PrimitiveTable {
    rows: Vec<StoredPrimitive>,
    topologies: PrimitiveTopologies,
}

impl PrimitiveTable {
    pub(in crate::canonical_scene::store) fn allocate<E>(
        capacity: CapacityPlan,
    ) -> BuildResult<Self, E> {
        Ok(Self {
            rows: allocate(capacity)?,
            topologies: PrimitiveTopologies::default(),
        })
    }

    pub(in crate::canonical_scene::store) fn push(&mut self, primitive: StoredPrimitive) {
        let topology = primitive.topology;
        self.rows.push(primitive);
        self.topologies.insert(topology);
    }

    pub(in crate::canonical_scene::store) const fn topologies(&self) -> PrimitiveTopologies {
        self.topologies
    }
}

impl Deref for PrimitiveTable {
    type Target = Vec<StoredPrimitive>;

    fn deref(&self) -> &Self::Target {
        &self.rows
    }
}

impl<'a> IntoIterator for &'a PrimitiveTable {
    type Item = &'a StoredPrimitive;
    type IntoIter = std::slice::Iter<'a, StoredPrimitive>;

    fn into_iter(self) -> Self::IntoIter {
        self.rows.iter()
    }
}

#[cfg(test)]
impl IntoIterator for PrimitiveTable {
    type Item = StoredPrimitive;
    type IntoIter = std::vec::IntoIter<StoredPrimitive>;

    fn into_iter(self) -> Self::IntoIter {
        self.rows.into_iter()
    }
}

#[cfg(test)]
impl From<Vec<StoredPrimitive>> for PrimitiveTable {
    fn from(rows: Vec<StoredPrimitive>) -> Self {
        let mut topologies = PrimitiveTopologies::default();
        for primitive in &rows {
            topologies.insert(primitive.topology);
        }
        Self { rows, topologies }
    }
}

#[cfg(test)]
impl std::ops::DerefMut for PrimitiveTable {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.rows
    }
}
