//! Capacity-qualified checked writes into actual typed profile tables.

use baozi_operation::{CapacityPlan, StorePlanError};

use crate::canonical_scene::store::production::{
    ProvenanceNodeAuthoring, ResourceIdentityStability,
};
use crate::canonical_scene::store::typed_storage::build::{
    BuildResult, TypedStorageBuildControl, TypedStorageBuildError, allocate, backing_totals,
    capacity, count_work, finish, push,
};
use crate::provenance::{MAX_OPERATION_EVIDENCE_SUMMARIES, OperationKind, SourceObjectLocator};

use super::construction::{ProfileConstruction, require_limit};
use super::*;

mod metadata;
pub(in crate::canonical_scene::store) use metadata::{
    MetadataDescriptorCursor, MetadataStoragePlan,
};
mod state;
pub(in crate::canonical_scene::store) use state::ProfileStatePlan;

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
pub(in crate::canonical_scene::store) struct LineageStoragePlan {
    capacities: [CapacityPlan; 7],
    wide_values: usize,
    digest_bytes: usize,
}

impl LineageStoragePlan {
    pub(super) fn new(lengths: [u64; 7], wide: u64, digests: u64) -> Result<Self, StorePlanError> {
        Ok(Self {
            capacities: [
                capacity::<StoredResource>(lengths[0])?,
                capacity::<StoredSource>(lengths[1])?,
                capacity::<StoredProvenance>(lengths[2])?,
                capacity::<StoredOperation>(lengths[3])?,
                capacity::<StoredOperationEvidence>(lengths[4])?,
                capacity::<ProfileProvenanceRef>(lengths[5])?,
                capacity::<u8>(lengths[6])?,
            ],
            wide_values: usize::try_from(wide).map_err(|_| StorePlanError::SizeOverflow)?,
            digest_bytes: usize::try_from(digests).map_err(|_| StorePlanError::SizeOverflow)?,
        })
    }

    pub(in crate::canonical_scene::store) const fn capacities(self) -> [CapacityPlan; 7] {
        self.capacities
    }

    pub(in crate::canonical_scene::store) fn work(self) -> Result<u64, StorePlanError> {
        count_work(self.capacities)?
            .checked_add(self.capacities[2].desired_capacity() as u64)
            .ok_or(StorePlanError::SizeOverflow)
    }

    pub(in crate::canonical_scene::store) const fn text_bytes(self) -> usize {
        self.capacities[6].desired_capacity()
    }

    pub(in crate::canonical_scene::store) fn build<C: TypedStorageBuildControl>(
        self,
        construction: &ProfileConstruction<'_, '_>,
        nonce: ProfileSegmentNonce,
        control: &mut C,
    ) -> ProfileBuildResult<(LineageSegment, u32, u64, u64), C::Error> {
        let p = self.capacities;
        let batch = construction.input.lineage();
        let mut storage = LineageSegment {
            nonce,
            resources: allocate(p[0])?,
            sources: allocate(p[1])?,
            provenance: allocate(p[2])?,
            operations: allocate(p[3])?,
            evidence: allocate(p[4])?,
            parents: allocate(p[5])?,
            text: allocate_text(p[6])?,
            wide_value_count: self.wide_values,
            digest_byte_count: self.digest_bytes,
        };
        let provenance_count = u32::try_from(p[2].desired_capacity())
            .map_err(|_| TypedStorageBuildError::Invariant)?;
        let source_count = u32::try_from(p[1].desired_capacity())
            .map_err(|_| TypedStorageBuildError::Invariant)?;
        let resource_count = u32::try_from(p[0].desired_capacity())
            .map_err(|_| TypedStorageBuildError::Invariant)?;
        let domain = ProfileSegmentAddressDomain::new(0, nonce, 0, provenance_count);
        for resource in batch.resources().iter().copied() {
            let identity = text(
                &mut storage.text,
                p[6],
                resource.identity().as_str(),
                control,
            )?;
            let stability = match resource.stability() {
                ResourceIdentityStability::Stable {
                    owner,
                    schema,
                    version,
                } => StoredResourceStability::Stable {
                    owner: text(&mut storage.text, p[6], owner.as_str(), control)?,
                    schema: text(&mut storage.text, p[6], schema.as_str(), control)?,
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
            let format = text(&mut storage.text, p[6], source.format().as_str(), control)?;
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
                        p[6],
                        locator.schema_id().name().as_str(),
                        control,
                    )?,
                    version: locator.schema_id().version(),
                    value: text(&mut storage.text, p[6], locator.value().as_str(), control)?,
                },
            };
            let display_name = source
                .display_name()
                .map(|value| text(&mut storage.text, p[6], value.as_str(), control))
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
        let mut maximum_depth = 0;
        for (index, node) in batch.provenance_nodes().iter().copied().enumerate() {
            let index = u32::try_from(index).map_err(|_| TypedStorageBuildError::Invariant)?;
            semantic_unit(control, || {
                require_limit(
                    ProfileAuthoringLimit::Depth,
                    1,
                    construction.limits.max_provenance_depth(),
                )?;
                match node {
                    ProvenanceNodeAuthoring::Source { identity, .. }
                        if identity.index() >= source_count =>
                    {
                        Err(ProfileAuthoringSemanticError::SourceIdentityOutOfRange {
                            node: index,
                            source_index: identity.index(),
                            source_count,
                        })
                    }
                    ProvenanceNodeAuthoring::Operation(operation)
                        if operation.evidence().len() > MAX_OPERATION_EVIDENCE_SUMMARIES =>
                    {
                        Err(ProfileAuthoringSemanticError::EvidenceLimitExceeded {
                            node: index,
                            actual: operation.evidence().len(),
                            maximum: MAX_OPERATION_EVIDENCE_SUMMARIES,
                        })
                    }
                    _ => Ok(()),
                }
            })?;
            let parents_start = storage.parents.len();
            let mut parent_maximum = 0_u32;
            let (parents, source_node) = match node {
                ProvenanceNodeAuthoring::Source { dependencies, .. } => (dependencies, true),
                ProvenanceNodeAuthoring::Operation(operation) => (operation.parents(), false),
            };
            let mut previous = None;
            for parent in parents.iter().copied() {
                ensure_room(&storage.parents, p[5])?;
                let depth = semantic_unit(control, || {
                    if let Some(previous) = previous {
                        if parent.index() == previous {
                            return Err(ProfileAuthoringSemanticError::DuplicateParent {
                                node: index,
                                parent: parent.index(),
                            });
                        }
                        if parent.index() < previous {
                            return Err(ProfileAuthoringSemanticError::ParentOrder {
                                node: index,
                                parent: parent.index(),
                            });
                        }
                    }
                    if parent.index() >= index {
                        return Err(ProfileAuthoringSemanticError::ParentNotBeforeChild {
                            node: index,
                            parent: parent.index(),
                        });
                    }
                    let row = &storage.provenance[parent.index() as usize];
                    if source_node && !matches!(row.kind, StoredProvenanceKind::Source(_)) {
                        return Err(ProfileAuthoringSemanticError::SourceParentNotSource {
                            node: index,
                            parent: parent.index(),
                        });
                    }
                    let depth = row.depth;
                    let reference = domain.reference(parent.index()).ok_or(
                        ProfileAuthoringSemanticError::AccountingOverflow {
                            dimension: "fresh provenance address",
                        },
                    )?;
                    storage.parents.push(reference);
                    previous = Some(parent.index());
                    Ok(depth)
                })?;
                parent_maximum = parent_maximum.max(depth);
            }
            let kind = match node {
                ProvenanceNodeAuthoring::Source { identity, .. } => {
                    StoredProvenanceKind::Source(identity.index())
                }
                ProvenanceNodeAuthoring::Operation(operation) => {
                    let kind = operation_kind(&mut storage.text, p[6], operation.kind(), control)?;
                    let evidence_start = storage.evidence.len();
                    let mut previous = None;
                    for (evidence_index, evidence) in operation.evidence().iter().enumerate() {
                        let code =
                            text(&mut storage.text, p[6], evidence.code().as_str(), control)?;
                        ensure_room(&storage.evidence, p[4])?;
                        semantic_unit(control, || {
                            if previous.is_some_and(|previous| previous >= evidence.code()) {
                                return Err(ProfileAuthoringSemanticError::EvidenceOrder {
                                    node: index,
                                    evidence: evidence_index,
                                });
                            }
                            previous = Some(evidence.code());
                            storage.evidence.push(StoredOperationEvidence {
                                code,
                                occurrences: evidence.occurrence_count(),
                                digest: evidence.digest().copied(),
                            });
                            Ok(())
                        })?;
                    }
                    let local = u32::try_from(storage.operations.len())
                        .map_err(|_| TypedStorageBuildError::Invariant)?;
                    let evidence =
                        TableRange::new(evidence_start, storage.evidence.len() - evidence_start);
                    push(
                        &mut storage.operations,
                        p[3],
                        StoredOperation {
                            kind,
                            options: operation.options_digest(),
                            evidence,
                        },
                        control,
                    )?;
                    StoredProvenanceKind::Operation(local)
                }
            };
            let depth = parent_maximum
                .checked_add(1)
                .ok_or(TypedStorageBuildError::Invariant)?;
            let parents = TableRange::new(parents_start, storage.parents.len() - parents_start);
            ensure_room(&storage.provenance, p[2])?;
            semantic_unit(control, || {
                require_limit(
                    ProfileAuthoringLimit::Depth,
                    u64::from(depth),
                    construction.limits.max_provenance_depth(),
                )?;
                storage.provenance.push(StoredProvenance {
                    kind,
                    depth,
                    parents,
                });
                maximum_depth = maximum_depth.max(depth);
                Ok(())
            })?;
        }
        let (bytes, allocations) = backing_totals([
            finish(&storage.resources, p[0])?,
            finish(&storage.sources, p[1])?,
            finish(&storage.provenance, p[2])?,
            finish(&storage.operations, p[3])?,
            finish(&storage.evidence, p[4])?,
            finish(&storage.parents, p[5])?,
            finish_text(&storage.text, p[6])?,
        ])?;
        Ok((storage, maximum_depth, bytes, allocations))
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

fn operation_kind<C: TypedStorageBuildControl>(
    pool: &mut String,
    plan: CapacityPlan,
    kind: &OperationKind,
    control: &mut C,
) -> BuildResult<StoredOperationKind, C::Error> {
    Ok(match kind {
        OperationKind::Generated => StoredOperationKind::Generated,
        OperationKind::Default => StoredOperationKind::Default,
        OperationKind::Normalize => StoredOperationKind::Normalize,
        OperationKind::Repair => StoredOperationKind::Repair,
        OperationKind::Split => StoredOperationKind::Split,
        OperationKind::Merge => StoredOperationKind::Merge,
        OperationKind::Convert => StoredOperationKind::Convert,
        OperationKind::Transform => StoredOperationKind::Transform,
        OperationKind::Optimize => StoredOperationKind::Optimize,
        OperationKind::Namespaced(name) => {
            StoredOperationKind::Namespaced(text(pool, plan, name.as_str(), control)?)
        }
    })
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
