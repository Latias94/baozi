//! Final owner membership and nonce-qualified addresses over the actual profile tables.

use crate::canonical_scene::store::production::{
    ProfileAuthoringSemanticError, ProfileOwnerLayout,
};
use crate::canonical_scene::store::typed_storage::validation::TypedStorageValidationControl;

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum ProfileRelationError {
    MissingOwner { owner: CanonicalProfileOwner },
    Invariant,
}

impl ProfileRelationError {
    pub(in crate::canonical_scene::store) fn into_authoring(
        self,
    ) -> Option<ProfileAuthoringSemanticError> {
        match self {
            Self::MissingOwner { owner } => {
                Some(ProfileAuthoringSemanticError::MissingOwnerProvenance { owner })
            }
            Self::Invariant => None,
        }
    }
}

/// Directory headers, real parent/attachment addresses, and destination owner membership only.
pub(in crate::canonical_scene::store) fn profile_relation_work(
    profile: &ProfileStorage,
    layout: ProfileOwnerLayout,
) -> Option<u64> {
    let state = profile.state.as_ref();
    let mut work = 1_u64.checked_add(layout.owner_count())?;
    for segment in &state.segments {
        let lineage = segment.lineage.as_ref();
        work = work
            .checked_add(1)?
            .checked_add(u64::try_from(lineage.provenance.len()).ok()?)?
            .checked_add(u64::try_from(lineage.parents.len()).ok()?)?;
    }
    work.checked_add(u64::try_from(state.attachments.len()).ok()?)?
        .checked_add(u64::try_from(state.metadata_entries.len()).ok()?)
}

impl ProfileStorage {
    pub(in crate::canonical_scene::store) fn validate_relations<
        C: TypedStorageValidationControl,
    >(
        &self,
        control: &mut C,
        actual_layout: ProfileOwnerLayout,
    ) -> Result<Result<bool, ProfileRelationError>, C::Error> {
        let state = self.state.as_ref();
        match control.run_unit(|| {
            u64::try_from(state.owners.len())
                .is_ok_and(|count| count <= actual_layout.owner_count())
        })? {
            Some(true) => {}
            Some(false) => return Ok(Err(ProfileRelationError::Invariant)),
            None => return Ok(Ok(false)),
        }

        let mut provenance_base = 0_usize;
        let mut source_count = 0_usize;
        let mut previous_nonce = None;
        for (ordinal, segment) in state.segments.iter().enumerate() {
            let lineage = segment.lineage.as_ref();
            let next = control.run_unit(|| {
                if segment.prefixes.provenance != provenance_base
                    || previous_nonce.is_some_and(|nonce| lineage.nonce <= nonce)
                {
                    return None;
                }
                segment.domain(ordinal)?;
                let next_provenance = provenance_base.checked_add(lineage.provenance.len())?;
                u32::try_from(next_provenance).ok()?;
                Some((
                    next_provenance,
                    source_count.checked_add(lineage.sources.len())?,
                ))
            })?;
            let (next_provenance, next_sources) = match next {
                Some(Some(next)) => next,
                Some(None) => return Ok(Err(ProfileRelationError::Invariant)),
                None => return Ok(Ok(false)),
            };
            match validate_parent_relations(
                control,
                &state.segments,
                ordinal,
                lineage,
                provenance_base,
            )? {
                Ok(true) => {}
                result => return Ok(result),
            }
            provenance_base = next_provenance;
            source_count = next_sources;
            previous_nonce = Some(lineage.nonce);
        }

        for ordinal in 0..actual_layout.owner_count() {
            let attachments = control.run_unit(|| {
                owner_attachments(&state.owners, &state.attachments, actual_layout, ordinal)
            })?;
            let attachments = match attachments {
                Some(Ok(attachments)) => attachments,
                Some(Err(error)) => return Ok(Err(error)),
                None => return Ok(Ok(false)),
            };
            let mut previous = None;
            for reference in attachments {
                let valid = control.run_unit(|| {
                    let Some((global, _)) = self.resolve(*reference) else {
                        return false;
                    };
                    if previous.is_some_and(|previous| global <= previous) {
                        return false;
                    }
                    previous = Some(global);
                    true
                })?;
                match valid {
                    Some(true) => {}
                    Some(false) => return Ok(Err(ProfileRelationError::Invariant)),
                    None => return Ok(Ok(false)),
                }
            }
        }
        validate_metadata_owners(
            control,
            &state.metadata_entries,
            actual_layout,
            source_count,
        )
    }
}

fn owner_attachments<'a>(
    owners: &[StoredProfileOwner],
    attachments: &'a [ProfileProvenanceRef],
    layout: ProfileOwnerLayout,
    ordinal: u64,
) -> Result<&'a [ProfileProvenanceRef], ProfileRelationError> {
    let owner = layout
        .owner_at(ordinal)
        .ok_or(ProfileRelationError::Invariant)?;
    let row = owners
        .get(usize::try_from(ordinal).map_err(|_| ProfileRelationError::Invariant)?)
        .ok_or(ProfileRelationError::MissingOwner { owner })?;
    if row.owner != owner {
        return Err(ProfileRelationError::Invariant);
    }
    if row.attachments.is_empty() {
        return Err(ProfileRelationError::MissingOwner { owner });
    }
    row.attachments
        .get(attachments)
        .ok_or(ProfileRelationError::Invariant)
}

fn validate_parent_relations<C: TypedStorageValidationControl>(
    control: &mut C,
    segments: &[StoredProfileSegment],
    ordinal: usize,
    lineage: &LineageSegment,
    provenance_base: usize,
) -> Result<Result<bool, ProfileRelationError>, C::Error> {
    for (local, row) in lineage.provenance.iter().enumerate() {
        let parents = control.run_unit(|| {
            let parents = row.parents.get(&lineage.parents)?;
            if row.depth == 0 || parents.is_empty() && row.depth != 1 {
                return None;
            }
            Some((provenance_base.checked_add(local)?, parents))
        })?;
        let (global, parents) = match parents {
            Some(Some(parents)) => parents,
            Some(None) => return Ok(Err(ProfileRelationError::Invariant)),
            None => return Ok(Ok(false)),
        };
        let mut previous = None;
        let mut maximum_depth = 1;
        for (position, reference) in parents.iter().enumerate() {
            let valid = control.run_unit(|| {
                let Some((parent, parent_row)) =
                    resolve_parent(segments, ordinal, lineage, provenance_base, *reference)
                else {
                    return false;
                };
                if parent >= global || previous.is_some_and(|previous| parent <= previous) {
                    return false;
                }
                if matches!(row.kind, StoredProvenanceKind::Source(_))
                    && !matches!(parent_row.kind, StoredProvenanceKind::Source(_))
                {
                    return false;
                }
                let Some(depth) = parent_row.depth.checked_add(1) else {
                    return false;
                };
                maximum_depth = maximum_depth.max(depth);
                if position + 1 == parents.len() && row.depth != maximum_depth {
                    return false;
                }
                previous = Some(parent);
                true
            })?;
            match valid {
                Some(true) => {}
                Some(false) => return Ok(Err(ProfileRelationError::Invariant)),
                None => return Ok(Ok(false)),
            }
        }
    }
    Ok(Ok(true))
}

fn resolve_parent<'a>(
    segments: &'a [StoredProfileSegment],
    ordinal: usize,
    lineage: &'a LineageSegment,
    provenance_base: usize,
    reference: ProfileProvenanceRef,
) -> Option<(usize, &'a StoredProvenance)> {
    let parent_ordinal = usize::try_from(reference.segment()).ok()?;
    let (parent_lineage, domain) = if parent_ordinal == ordinal {
        (
            lineage,
            ProfileSegmentAddressDomain::new(
                u32::try_from(ordinal).ok()?,
                lineage.nonce,
                u32::try_from(provenance_base).ok()?,
                u32::try_from(lineage.provenance.len()).ok()?,
            ),
        )
    } else if parent_ordinal < ordinal {
        let segment = segments.get(parent_ordinal)?;
        (segment.lineage.as_ref(), segment.domain(parent_ordinal)?)
    } else {
        return None;
    };
    let global = usize::try_from(reference.resolve(domain)?).ok()?;
    let row = parent_lineage
        .provenance
        .get(usize::try_from(reference.local()).ok()?)?;
    Some((global, row))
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
            CanonicalMetadataOwner::SourceObject(index) => {
                usize::try_from(index).is_ok_and(|index| index < source_count)
            }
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
