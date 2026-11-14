//! Capacity-qualified checked writes into actual typed profile tables.

use baozi_operation::{CapacityPlan, StorePlanError};

use crate::canonical_scene::store::production::ResourceIdentityStability;
use crate::canonical_scene::store::typed_storage::build::{
    BuildResult, TypedStorageBuildControl, TypedStorageBuildError, allocate, backing_totals,
    capacity, count_work, finish, push,
};
use crate::provenance::SourceObjectLocator;

use super::construction::ProfileConstruction;
use super::*;

mod metadata;
pub(in crate::canonical_scene::store) use metadata::{
    MetadataDescriptorCursor, MetadataStoragePlan,
};
mod state;
pub(in crate::canonical_scene::store) use state::ProfileStatePlan;

#[cfg(test)]
use state::sort_rows;

#[cfg(test)]
mod tests;

#[derive(Debug)]
pub(in crate::canonical_scene::store) enum ProfileStorageBuildError<E> {
    Storage(TypedStorageBuildError<E>),
    Semantic(ProfileAuthoringSemanticError),
}

impl<E> From<TypedStorageBuildError<E>> for ProfileStorageBuildError<E> {
    fn from(error: TypedStorageBuildError<E>) -> Self {
        Self::Storage(error)
    }
}
impl<E> From<ProfileAuthoringSemanticError> for ProfileStorageBuildError<E> {
    fn from(error: ProfileAuthoringSemanticError) -> Self {
        Self::Semantic(error)
    }
}
pub(super) type ProfileBuildResult<T, E> = Result<T, ProfileStorageBuildError<E>>;

#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) struct SourceStoragePlan {
    capacities: [CapacityPlan; 3],
}

impl SourceStoragePlan {
    pub(super) fn new(lengths: [u64; 3]) -> Result<Self, StorePlanError> {
        Ok(Self {
            capacities: [
                capacity::<StoredResource>(lengths[0])?,
                capacity::<StoredSource>(lengths[1])?,
                capacity::<u8>(lengths[2])?,
            ],
        })
    }

    pub(in crate::canonical_scene::store) const fn capacities(self) -> [CapacityPlan; 3] {
        self.capacities
    }
    pub(in crate::canonical_scene::store) fn work(self) -> Result<u64, StorePlanError> {
        count_work(self.capacities)
    }
    pub(in crate::canonical_scene::store) const fn text_bytes(self) -> usize {
        self.capacities[2].desired_capacity()
    }

    pub(in crate::canonical_scene::store) fn build<C: TypedStorageBuildControl>(
        self,
        construction: &ProfileConstruction<'_, '_>,
        control: &mut C,
    ) -> ProfileBuildResult<(SourcePayloads, u64, u64), C::Error> {
        let p = self.capacities;
        let batch = construction.input;
        let mut storage = SourcePayloads {
            resources: allocate(p[0])?,
            sources: allocate(p[1])?,
            text: allocate_text(p[2])?,
        };
        let resource_count = u32::try_from(p[0].desired_capacity())
            .map_err(|_| TypedStorageBuildError::Invariant)?;
        for resource in batch.resources().iter().copied() {
            let identity = text(
                &mut storage.text,
                p[2],
                resource.identity().as_str(),
                control,
            )?;
            let stability = match resource.stability() {
                ResourceIdentityStability::Stable {
                    owner,
                    schema,
                    version,
                } => StoredResourceStability::Stable {
                    owner: text(&mut storage.text, p[2], owner.as_str(), control)?,
                    schema: text(&mut storage.text, p[2], schema.as_str(), control)?,
                    version: *version,
                },
                ResourceIdentityStability::SessionOpaque(reason) => {
                    StoredResourceStability::SessionOpaque(*reason)
                }
            };
            push(
                &mut storage.resources,
                p[0],
                StoredResource {
                    identity,
                    stability,
                },
                control,
            )?;
        }
        for (source_index, source) in batch.source_identities().iter().copied().enumerate() {
            let format = text(&mut storage.text, p[2], source.format().as_str(), control)?;
            let locator = match source.locator() {
                SourceObjectLocator::Indexed { kind, index } => StoredSourceLocator::Indexed {
                    kind: *kind,
                    index: *index,
                },
                SourceObjectLocator::Structural(locator) => {
                    StoredSourceLocator::Structural(*locator)
                }
                SourceObjectLocator::Namespaced(locator) => StoredSourceLocator::Namespaced {
                    schema: text(
                        &mut storage.text,
                        p[2],
                        locator.schema_id().name().as_str(),
                        control,
                    )?,
                    version: locator.schema_id().version(),
                    value: text(&mut storage.text, p[2], locator.value().as_str(), control)?,
                },
            };
            let display_name = source
                .display_name()
                .map(|value| text(&mut storage.text, p[2], value.as_str(), control))
                .transpose()?;
            ensure_room(&storage.sources, p[1])?;
            semantic_unit(control, || {
                if source.resource().index() >= resource_count {
                    return Err(ProfileAuthoringSemanticError::ResourceOutOfRange {
                        source_index,
                        resource: source.resource().index(),
                        resource_count,
                    });
                }
                storage.sources.push(StoredSource {
                    resource: source.resource().index(),
                    format,
                    locator,
                    display_name,
                    content_digest: source.content_digest(),
                });
                Ok(())
            })?;
        }
        let (bytes, allocations) = backing_totals([
            finish(&storage.resources, p[0])?,
            finish(&storage.sources, p[1])?,
            finish_text(&storage.text, p[2])?,
        ])?;
        Ok((storage, bytes, allocations))
    }
}

pub(super) fn semantic_unit<C: TypedStorageBuildControl, T>(
    control: &mut C,
    action: impl FnOnce() -> Result<T, ProfileAuthoringSemanticError>,
) -> ProfileBuildResult<T, C::Error> {
    control
        .run_unit(action)
        .map_err(TypedStorageBuildError::Control)?
        .map_err(ProfileStorageBuildError::Semantic)
}

pub(super) fn ensure_room<T, E>(values: &Vec<T>, plan: CapacityPlan) -> BuildResult<(), E> {
    if values.len() >= plan.desired_capacity() || values.len() == values.capacity() {
        Err(TypedStorageBuildError::Invariant)
    } else {
        Ok(())
    }
}

pub(super) fn text<C: TypedStorageBuildControl>(
    pool: &mut String,
    plan: CapacityPlan,
    value: &str,
    control: &mut C,
) -> BuildResult<TextRange, C::Error> {
    let start = pool.len();
    for character in value.chars() {
        let width = character.len_utf8();
        let end = pool
            .len()
            .checked_add(width)
            .ok_or(TypedStorageBuildError::Invariant)?;
        if end > plan.desired_capacity() || end > pool.capacity() {
            return Err(TypedStorageBuildError::Invariant);
        }
        // The shared control counts UTF-8 bytes. Admit every byte of one scalar before writing
        // it, keeping String valid even when a later control checkpoint rejects construction.
        for _ in 1..width {
            control
                .run_string_unit(|| ())
                .map_err(TypedStorageBuildError::Control)?;
        }
        control
            .run_string_unit(|| pool.push(character))
            .map_err(TypedStorageBuildError::Control)?;
    }
    Ok(TextRange(TableRange::new(start, value.len())))
}

pub(super) fn allocate_text<E>(plan: CapacityPlan) -> BuildResult<String, E> {
    let mut value = String::new();
    value
        .try_reserve_exact(plan.allocator_additional())
        .map_err(|_| TypedStorageBuildError::AllocationFailed)?;
    plan.finish(0, value.capacity())
        .map_err(TypedStorageBuildError::Capacity)?;
    Ok(value)
}

pub(super) fn finish_text<E>(value: &String, plan: CapacityPlan) -> BuildResult<(u64, u64), E> {
    if value.len() != plan.desired_capacity() {
        return Err(TypedStorageBuildError::Invariant);
    }
    let bytes = plan
        .finish(0, value.capacity())
        .map_err(TypedStorageBuildError::Capacity)?;
    Ok((bytes, u64::from(bytes != 0)))
}
