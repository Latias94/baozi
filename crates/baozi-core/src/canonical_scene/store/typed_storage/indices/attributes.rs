use std::ops::Index;
use std::slice;

use baozi_operation::__retained_store_integration::authority::UniqueOutputStorage;

use super::super::{StoredAttribute, StoredAttributeSemantic};

/// Descriptors and block-local text have one physical owner.
pub(in crate::canonical_scene::store) struct StoredAttributeBlock {
    attributes: Vec<StoredAttribute>,
    names: Option<UniqueOutputStorage<Vec<u8>>>,
}

pub(in crate::canonical_scene::store) struct AttributeBlockChanges {
    pub(in crate::canonical_scene::store) attributes: Vec<StoredAttribute>,
    pub(in crate::canonical_scene::store) names: Option<Option<UniqueOutputStorage<Vec<u8>>>>,
}

impl AttributeBlockChanges {
    pub(super) fn swap(&mut self, target: &mut StoredAttributeBlock) {
        std::mem::swap(&mut self.attributes, &mut target.attributes);
        if let Some(names) = &mut self.names {
            std::mem::swap(names, &mut target.names);
        }
    }
}

impl StoredAttributeBlock {
    pub(in crate::canonical_scene::store) fn new(
        attributes: Vec<StoredAttribute>,
        names: Option<UniqueOutputStorage<Vec<u8>>>,
    ) -> Self {
        Self { attributes, names }
    }

    pub(in crate::canonical_scene::store) fn attributes(&self) -> &[StoredAttribute] {
        &self.attributes
    }

    pub(in crate::canonical_scene::store) fn names(&self) -> &[u8] {
        self.names
            .as_ref()
            .map_or(&[], |names| names.as_ref().as_slice())
    }

    #[cfg(test)]
    pub(in crate::canonical_scene::store) fn names_owner(
        &self,
    ) -> Option<&UniqueOutputStorage<Vec<u8>>> {
        self.names.as_ref()
    }

    pub(super) fn attributes_mut(&mut self) -> &mut Vec<StoredAttribute> {
        &mut self.attributes
    }

    #[cfg(test)]
    pub(in crate::canonical_scene::store) fn into_parts(
        self,
    ) -> (Vec<StoredAttribute>, Option<UniqueOutputStorage<Vec<u8>>>) {
        (self.attributes, self.names)
    }
}

impl std::fmt::Debug for StoredAttributeBlock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredAttributeBlock")
            .field("attributes", &self.attributes)
            .field("names", &self.names())
            .finish()
    }
}

/// A field's ordinal within its storage family. Variant order follows canonical local order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::canonical_scene::store) enum PrimitiveAttributeSlot {
    Position,
    Normal(u32),
    Tangent(u32),
    Secondary(u32),
}

/// Canonical local order over Position and the two descriptor slices.
#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) struct PrimitiveAttributes<'a> {
    position: Option<&'a StoredAttribute>,
    primary: &'a [StoredAttribute],
    secondary: &'a [StoredAttribute],
}

impl<'a> PrimitiveAttributes<'a> {
    pub(super) fn new(
        position: Option<&'a StoredAttribute>,
        primary: &'a [StoredAttribute],
        secondary: &'a [StoredAttribute],
    ) -> Self {
        Self {
            position,
            primary,
            secondary,
        }
    }

    pub(in crate::canonical_scene::store) fn len(&self) -> usize {
        usize::from(self.position.is_some()) + self.primary.len() + self.secondary.len()
    }

    pub(in crate::canonical_scene::store) fn is_empty(&self) -> bool {
        self.position.is_none() && self.primary.is_empty() && self.secondary.is_empty()
    }

    /// The descriptor borrows its source storage independently of this temporary view.
    pub(in crate::canonical_scene::store) fn get(
        &self,
        local: usize,
    ) -> Option<&'a StoredAttribute> {
        let local = if let Some(position) = self.position {
            if local == 0 {
                return Some(position);
            }
            local - 1
        } else {
            local
        };
        if local < self.primary.len() {
            self.primary.get(local)
        } else {
            self.secondary.get(local - self.primary.len())
        }
    }

    pub(in crate::canonical_scene::store) fn slot_for_local(
        &self,
        local: u32,
    ) -> Option<PrimitiveAttributeSlot> {
        let position_count = usize::from(self.position.is_some());
        let Some(index) = (local as usize).checked_sub(position_count) else {
            return Some(PrimitiveAttributeSlot::Position);
        };
        if let Some(attribute) = self.primary.get(index) {
            return Some(match attribute.semantic {
                StoredAttributeSemantic::Normal => PrimitiveAttributeSlot::Normal(index as u32),
                StoredAttributeSemantic::Tangent => {
                    PrimitiveAttributeSlot::Tangent(index.checked_sub(self.normal_count())? as u32)
                }
                _ => return None,
            });
        }
        let index = index - self.primary.len();
        (index < self.secondary.len()).then_some(PrimitiveAttributeSlot::Secondary(index as u32))
    }

    pub(in crate::canonical_scene::store) fn local_for_slot(
        &self,
        slot: PrimitiveAttributeSlot,
    ) -> Option<u32> {
        let index = match slot {
            PrimitiveAttributeSlot::Position => return self.position.map(|_| 0),
            PrimitiveAttributeSlot::Normal(index) => {
                let index = index as usize;
                (self.primary.get(index)?.semantic == StoredAttributeSemantic::Normal)
                    .then_some(index)?
            }
            PrimitiveAttributeSlot::Tangent(index) => {
                let index = self.normal_count().checked_add(index as usize)?;
                (self.primary.get(index)?.semantic == StoredAttributeSemantic::Tangent)
                    .then_some(index)?
            }
            PrimitiveAttributeSlot::Secondary(index) => {
                let index = index as usize;
                self.secondary.get(index)?;
                self.primary.len() + index
            }
        };
        u32::try_from(usize::from(self.position.is_some()) + index).ok()
    }

    fn normal_count(&self) -> usize {
        self.primary
            .partition_point(|attribute| attribute.semantic == StoredAttributeSemantic::Normal)
    }

    pub(in crate::canonical_scene::store) fn iter(&self) -> PrimitiveAttributesIter<'a> {
        PrimitiveAttributesIter {
            position: self.position,
            primary: self.primary.iter(),
            secondary: self.secondary.iter(),
        }
    }
}

impl Index<usize> for PrimitiveAttributes<'_> {
    type Output = StoredAttribute;

    fn index(&self, local: usize) -> &Self::Output {
        self.get(local)
            .expect("primitive attribute index is out of bounds")
    }
}

impl<'a> IntoIterator for PrimitiveAttributes<'a> {
    type Item = &'a StoredAttribute;
    type IntoIter = PrimitiveAttributesIter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a> IntoIterator for &PrimitiveAttributes<'a> {
    type Item = &'a StoredAttribute;
    type IntoIter = PrimitiveAttributesIter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

#[derive(Clone)]
pub(in crate::canonical_scene::store) struct PrimitiveAttributesIter<'a> {
    position: Option<&'a StoredAttribute>,
    primary: slice::Iter<'a, StoredAttribute>,
    secondary: slice::Iter<'a, StoredAttribute>,
}

impl<'a> Iterator for PrimitiveAttributesIter<'a> {
    type Item = &'a StoredAttribute;

    fn next(&mut self) -> Option<Self::Item> {
        self.position
            .take()
            .or_else(|| self.primary.next())
            .or_else(|| self.secondary.next())
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let len = self.len();
        (len, Some(len))
    }
}

impl DoubleEndedIterator for PrimitiveAttributesIter<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.secondary
            .next_back()
            .or_else(|| self.primary.next_back())
            .or_else(|| self.position.take())
    }
}

impl ExactSizeIterator for PrimitiveAttributesIter<'_> {
    fn len(&self) -> usize {
        usize::from(self.position.is_some()) + self.primary.len() + self.secondary.len()
    }
}
