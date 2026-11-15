use std::ops::Index;
use std::slice;

use baozi_operation::__retained_store_integration::authority::SharedRetainedStorage;

use super::super::StoredAttribute;

/// Descriptors and their block-local immutable text have independent retained backing.
pub(in crate::canonical_scene::store) struct StoredAttributeBlock {
    attributes: Vec<StoredAttribute>,
    names: Option<SharedRetainedStorage<Vec<u8>>>,
}

impl StoredAttributeBlock {
    pub(in crate::canonical_scene::store) fn new(
        attributes: Vec<StoredAttribute>,
        names: Option<SharedRetainedStorage<Vec<u8>>>,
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

    pub(in crate::canonical_scene::store) fn names_owner(
        &self,
    ) -> Option<&SharedRetainedStorage<Vec<u8>>> {
        self.names.as_ref()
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

/// Canonical total-local order over two independently backed descriptor slices.
#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) struct PrimitiveAttributes<'a> {
    primary: &'a [StoredAttribute],
    secondary: &'a [StoredAttribute],
}

impl<'a> PrimitiveAttributes<'a> {
    pub(super) fn new(primary: &'a [StoredAttribute], secondary: &'a [StoredAttribute]) -> Self {
        Self { primary, secondary }
    }

    pub(in crate::canonical_scene::store) fn len(&self) -> usize {
        self.primary.len() + self.secondary.len()
    }

    pub(in crate::canonical_scene::store) fn is_empty(&self) -> bool {
        self.primary.is_empty() && self.secondary.is_empty()
    }

    /// The descriptor borrows its source storage independently of this temporary view.
    pub(in crate::canonical_scene::store) fn get(
        &self,
        local: usize,
    ) -> Option<&'a StoredAttribute> {
        if local < self.primary.len() {
            self.primary.get(local)
        } else {
            self.secondary.get(local - self.primary.len())
        }
    }

    pub(in crate::canonical_scene::store) fn iter(&self) -> PrimitiveAttributesIter<'a> {
        PrimitiveAttributesIter {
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
    primary: slice::Iter<'a, StoredAttribute>,
    secondary: slice::Iter<'a, StoredAttribute>,
}

impl<'a> Iterator for PrimitiveAttributesIter<'a> {
    type Item = &'a StoredAttribute;

    fn next(&mut self) -> Option<Self::Item> {
        self.primary.next().or_else(|| self.secondary.next())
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
    }
}

impl ExactSizeIterator for PrimitiveAttributesIter<'_> {
    fn len(&self) -> usize {
        self.primary.len() + self.secondary.len()
    }
}
