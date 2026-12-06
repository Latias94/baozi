use std::collections::{HashMap, hash_map::Entry};
use std::hash::BuildHasher;

use super::{
    KeyLayout, PostProcessError, PostProcessErrorKind, Primitive, VertexKey, VertexSource, index32,
};

const INITIAL_INDEXED_KEYS: usize = 4096;

pub(super) struct IndexedKeys {
    first: HashMap<u64, u32>,
    collisions: HashMap<u64, Vec<u32>>,
    max_vertices: usize,
}

impl IndexedKeys {
    pub(super) fn new(source: &Primitive, max_vertices: usize) -> Result<Self, PostProcessError> {
        let mut first = HashMap::new();
        if let Some(indices) = &source.indices {
            let seed = source
                .positions
                .len()
                .min(indices.len())
                .min(max_vertices)
                .min(INITIAL_INDEXED_KEYS);
            first.try_reserve(seed)?;
        }
        Ok(Self {
            first,
            collisions: HashMap::new(),
            max_vertices,
        })
    }

    pub(super) fn intern<T: Copy>(
        &mut self,
        layout: &KeyLayout<'_>,
        source: VertexSource,
        vertices: &[T],
        representative: impl Fn(T) -> VertexSource,
    ) -> Result<u32, PostProcessError> {
        let key = VertexKey { layout, source };
        self.intern_fingerprint(
            self.first.hasher().hash_one(&key),
            vertices.len(),
            |index| {
                key == VertexKey {
                    layout,
                    source: representative(vertices[index as usize]),
                }
            },
        )
    }

    fn intern_fingerprint(
        &mut self,
        fingerprint: u64,
        next: usize,
        equal: impl Fn(u32) -> bool,
    ) -> Result<u32, PostProcessError> {
        let max_vertices = self.max_vertices;
        let full = || {
            PostProcessErrorKind::LimitExceeded(format!(
                "output vertex limit exceeded (more than {max_vertices} unique vertices)"
            ))
            .into()
        };
        if next == max_vertices {
            return self
                .first
                .get(&fingerprint)
                .and_then(|&first| self.matching(fingerprint, first, equal))
                .ok_or_else(full);
        }
        if self.first.capacity() == self.first.len() && !self.first.contains_key(&fingerprint) {
            self.first.try_reserve(1)?;
        }
        let first = match self.first.entry(fingerprint) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => return Ok(*entry.insert(index32(next)?)),
        };
        if let Some(index) = self.matching(fingerprint, first, equal) {
            return Ok(index);
        }
        let index = index32(next)?;
        self.collisions.try_reserve(1)?;
        let others = self.collisions.entry(fingerprint).or_default();
        others.try_reserve(1)?;
        others.push(index);
        Ok(index)
    }

    fn matching(&self, fingerprint: u64, first: u32, equal: impl Fn(u32) -> bool) -> Option<u32> {
        if equal(first) {
            return Some(first);
        }
        self.collisions
            .get(&fingerprint)?
            .iter()
            .copied()
            .find(|&index| equal(index))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use baozi_core::TopologyKind;

    #[test]
    fn welding_distinguishes_colliding_fingerprints_at_the_output_limit() {
        let primitive = Primitive::new(TopologyKind::Points, Vec::<[f32; 3]>::new().into());
        let mut keys = IndexedKeys::new(&primitive, 2).unwrap();
        assert_eq!(keys.intern_fingerprint(42, 0, |_| false).unwrap(), 0);
        assert_eq!(keys.intern_fingerprint(42, 1, |_| false).unwrap(), 1);
        assert_eq!(
            keys.intern_fingerprint(42, 2, |index| index == 1).unwrap(),
            1
        );
        assert!(keys.intern_fingerprint(42, 2, |_| false).is_err());
    }
}
