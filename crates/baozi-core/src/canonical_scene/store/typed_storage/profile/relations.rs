//! Close only actual retained source, origin and metadata relations.

use super::*;
use crate::canonical_scene::store::production::{
    ProfileAuthoringSemanticError, ProfileOwnerLayout,
};
use crate::canonical_scene::store::typed_storage::validation::TypedStorageValidationControl;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum ProfileRelationError {
    Invariant,
}

impl ProfileRelationError {
    pub(in crate::canonical_scene::store) fn into_authoring(
        self,
    ) -> Option<ProfileAuthoringSemanticError> {
        None
    }
}

pub(in crate::canonical_scene::store) fn profile_relation_work(
    profile: &ProfileStorage,
    _layout: ProfileOwnerLayout,
) -> Option<u64> {
    u64::try_from(profile.sources.as_ref().sources.len())
        .ok()?
        .checked_add(u64::try_from(profile.state.as_ref().source_origins.len()).ok()?)?
        .checked_add(u64::try_from(profile.state.as_ref().metadata_entries.len()).ok()?)
}

impl ProfileStorage {
    pub(in crate::canonical_scene::store) fn validate_relations<
        C: TypedStorageValidationControl,
    >(
        &self,
        control: &mut C,
        actual_layout: ProfileOwnerLayout,
    ) -> Result<Result<bool, ProfileRelationError>, C::Error> {
        let sources = self.sources.as_ref();
        for source in &sources.sources {
            match control.run_unit(|| (source.resource as usize) < sources.resources.len())? {
                Some(true) => {}
                Some(false) => return Ok(Err(ProfileRelationError::Invariant)),
                None => return Ok(Ok(false)),
            }
        }
        let state = self.state.as_ref();
        let mut previous = None;
        for origin in &state.source_origins {
            match control.run_unit(|| {
                let valid = actual_layout.contains(origin.owner)
                    && (origin.source as usize) < sources.sources.len()
                    && previous.is_none_or(|owner| owner < origin.owner);
                previous = Some(origin.owner);
                valid
            })? {
                Some(true) => {}
                Some(false) => return Ok(Err(ProfileRelationError::Invariant)),
                None => return Ok(Ok(false)),
            }
        }
        self.validate_metadata_relations(control, actual_layout)
    }

    pub(in crate::canonical_scene::store) fn validate_metadata_relations<
        C: TypedStorageValidationControl,
    >(
        &self,
        control: &mut C,
        actual_layout: ProfileOwnerLayout,
    ) -> Result<Result<bool, ProfileRelationError>, C::Error> {
        validate_metadata_owners(
            control,
            &self.state.as_ref().metadata_entries,
            actual_layout,
            self.sources.as_ref().sources.len(),
        )
    }
}

fn validate_metadata_owners<C: TypedStorageValidationControl>(
    control: &mut C,
    entries: &[StoredMetadataEntry],
    layout: ProfileOwnerLayout,
    source_count: usize,
) -> Result<Result<bool, ProfileRelationError>, C::Error> {
    for row in entries {
        match control.run_unit(|| match row.owner {
            CanonicalMetadataOwner::Entity(owner) => layout.contains(owner),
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
