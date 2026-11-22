//! Capacity-qualified checked writes into actual typed profile tables.

use baozi_operation::{CapacityPlan, StorePlanError};

use crate::canonical_scene::store::production::{ProfileOwner, ResourceIdentityStability};
use crate::canonical_scene::store::typed_storage::build::{
    BYTE_COPY_CHUNK_BYTES, BuildResult, TypedStorageBuildControl, TypedStorageBuildError, allocate,
    backing_bytes, capacity, finish, push,
};
use crate::provenance::SourceObjectLocator;

use super::construction::ProfileConstruction;
use super::*;

mod metadata;
pub(in crate::canonical_scene::store) use metadata::MetadataStoragePlan;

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
type BuiltSourceStorage = (SourcePayloads, Vec<StoredSourceOrigin>);

#[derive(Debug)]
pub(in crate::canonical_scene::store) struct SourceStoragePlan {
    capacities: [CapacityPlan; 4],
}

impl SourceStoragePlan {
    pub(super) fn new(lengths: [u64; 3], origins: u64) -> Result<Self, StorePlanError> {
        Ok(Self {
            capacities: [
                capacity::<StoredResource>(lengths[0])?,
                capacity::<StoredSource>(lengths[1])?,
                capacity::<u8>(lengths[2])?,
                capacity::<StoredSourceOrigin>(origins)?,
            ],
        })
    }

    pub(in crate::canonical_scene::store) const fn capacities(&self) -> [CapacityPlan; 4] {
        self.capacities
    }
    pub(in crate::canonical_scene::store) const fn text_bytes(&self) -> usize {
        self.capacities[2].desired_capacity()
    }
}

impl ProfileConstruction<'_, '_> {
    pub(in crate::canonical_scene::store) fn build_sources<C: TypedStorageBuildControl>(
        &self,
        control: &mut C,
    ) -> ProfileBuildResult<(BuiltSourceStorage, u64), C::Error> {
        let p = &self.source_plan().capacities;
        let batch = self.input;
        let mut storage = SourcePayloads {
            resources: allocate(p[0])?,
            sources: allocate(p[1])?,
            text: allocate_text(p[2])?,
        };
        for resource in batch.resources().iter().copied() {
            let identity = text(&mut storage.text, p[2], resource.identity(), control)?;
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
        let resource_count = u32::try_from(storage.resources.len())
            .map_err(|_| TypedStorageBuildError::Invariant)?;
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
        let source_count =
            u32::try_from(storage.sources.len()).map_err(|_| TypedStorageBuildError::Invariant)?;
        let source_origins = self.build_source_origins(p[3], source_count, control)?;
        let bytes = backing_bytes([
            finish(&storage.resources, p[0])?,
            finish(&storage.sources, p[1])?,
            finish_text(&storage.text, p[2])?,
            finish(&source_origins, p[3])?,
        ])?;
        Ok(((storage, source_origins), bytes))
    }

    fn build_source_origins<C: TypedStorageBuildControl>(
        &self,
        plan: CapacityPlan,
        source_count: u32,
        control: &mut C,
    ) -> ProfileBuildResult<Vec<StoredSourceOrigin>, C::Error> {
        let mut source_origins: Vec<StoredSourceOrigin> = allocate(plan)?;
        let mut canonical_order = true;
        for origin in self.input.source_origins().iter().copied() {
            ensure_room(&source_origins, plan)?;
            semantic_unit(control, || {
                let authored_owner = origin.owner();
                if let ProfileOwner::Attribute { primitive, local } = authored_owner {
                    return Err(
                        ProfileAuthoringSemanticError::AttributeSourceOriginInProfile {
                            primitive,
                            local,
                        },
                    );
                }
                let owner = self.owners.normalize(authored_owner)?;
                let source_index = origin.source().index();
                if source_index >= source_count {
                    return Err(ProfileAuthoringSemanticError::SourceOriginOutOfRange {
                        owner,
                        source_index,
                        source_count,
                    });
                }
                canonical_order = canonical_order
                    && source_origins
                        .last()
                        .is_none_or(|previous| previous.owner < owner);
                source_origins.push(StoredSourceOrigin {
                    owner,
                    source: source_index,
                });
                Ok(())
            })?;
        }
        if !canonical_order {
            sort_rows(&mut source_origins, |row| row.owner, control)?;
            for pair in source_origins.windows(2) {
                semantic_unit(control, || {
                    if pair[0].owner == pair[1].owner {
                        return Err(ProfileAuthoringSemanticError::DuplicateSourceOrigin {
                            owner: pair[1].owner,
                        });
                    }
                    Ok(())
                })?;
            }
        }
        Ok(source_origins)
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
    let mut remaining = value;
    while !remaining.is_empty() {
        let bytes = remaining.floor_char_boundary(BYTE_COPY_CHUNK_BYTES);
        let (chunk, rest) = remaining.split_at(bytes);
        let end = pool
            .len()
            .checked_add(bytes)
            .ok_or(TypedStorageBuildError::Invariant)?;
        if end > plan.desired_capacity() || end > pool.capacity() {
            return Err(TypedStorageBuildError::Invariant);
        }
        control
            .run_string_units(bytes as u16, || pool.push_str(chunk))
            .map_err(TypedStorageBuildError::Control)?;
        remaining = rest;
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

pub(super) fn finish_text<E>(value: &String, plan: CapacityPlan) -> BuildResult<u64, E> {
    if value.len() != plan.desired_capacity() {
        return Err(TypedStorageBuildError::Invariant);
    }
    let bytes = plan
        .finish(0, value.capacity())
        .map_err(TypedStorageBuildError::Capacity)?;
    Ok(bytes)
}

/// In-place heapsort keeps sparse normalization fallible, cancellable and allocation-free.
/// Only fixed-size origin/metadata descriptors with numeric owner/range keys may use this helper.
/// Key extraction must not read source text or metadata payloads.
fn sort_rows<T, K: Ord, C: TypedStorageBuildControl>(
    rows: &mut [T],
    key: impl Fn(&T) -> K,
    control: &mut C,
) -> BuildResult<(), C::Error> {
    fn repair_cost(end: usize) -> u16 {
        // A nonempty usize-sized heap has at most 31/63 edges on 32/64-bit targets.
        // Charge two numeric comparisons and one descriptor swap per level, plus the
        // extraction swap: 3 * floor(log2(end)) + 1, at most 190 credits on 64-bit.
        3 * (usize::BITS - end.leading_zeros() - 1) as u16 + 1
    }

    fn sift<T, K: Ord>(rows: &mut [T], mut root: usize, end: usize, key: &impl Fn(&T) -> K) {
        while root < end / 2 {
            let mut child = root * 2 + 1;
            if child + 1 < end && key(&rows[child]) < key(&rows[child + 1]) {
                child += 1;
            }
            if key(&rows[root]) >= key(&rows[child]) {
                break;
            }
            rows.swap(root, child);
            root = child;
        }
    }

    let length = rows.len();
    if length <= 1 {
        return Ok(());
    }
    let max_cost = repair_cost(length);
    for start in (0..length / 2).rev() {
        control
            .run_bounded_unit(max_cost, || sift(rows, start, length, &key))
            .map_err(TypedStorageBuildError::Control)?;
    }
    for end in (1..length).rev() {
        control
            .run_bounded_unit(repair_cost(end), || {
                rows.swap(0, end);
                sift(rows, 0, end, &key);
            })
            .map_err(TypedStorageBuildError::Control)?;
    }
    Ok(())
}
