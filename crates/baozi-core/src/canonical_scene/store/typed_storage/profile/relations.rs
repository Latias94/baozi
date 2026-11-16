//! Close rewritten metadata owners against actual retained destination domains.

use super::*;
use crate::canonical_scene::store::production::ProfileOwnerCounts;
use crate::canonical_scene::store::typed_storage::validation::TypedStorageValidationControl;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum ProfileRelationError {
    Invariant,
}

impl ProfileState {
    pub(in crate::canonical_scene::store) fn validate_metadata_relations<
        C: TypedStorageValidationControl,
    >(
        &self,
        control: &mut C,
        actual_counts: ProfileOwnerCounts,
        source_count: usize,
        contains_attribute: impl Fn(u32, u32) -> bool + Copy,
    ) -> Result<Result<bool, ProfileRelationError>, C::Error> {
        validate_metadata_owners(
            control,
            &self.metadata_entries,
            actual_counts,
            source_count,
            contains_attribute,
        )
    }
}

fn validate_metadata_owners<C: TypedStorageValidationControl>(
    control: &mut C,
    entries: &[StoredMetadataEntry],
    counts: ProfileOwnerCounts,
    source_count: usize,
    contains_attribute: impl Fn(u32, u32) -> bool + Copy,
) -> Result<Result<bool, ProfileRelationError>, C::Error> {
    for row in entries {
        match control.run_unit(|| match row.owner {
            CanonicalMetadataOwner::Entity(owner) => counts.contains(owner, contains_attribute),
            CanonicalMetadataOwner::SourceObject(index) => (index as usize) < source_count,
        })? {
            Some(true) => {}
            Some(false) => return Ok(Err(ProfileRelationError::Invariant)),
            None => return Ok(Ok(false)),
        }
    }
    Ok(Ok(true))
}

#[cfg(test)]
mod tests;
