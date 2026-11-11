//! Current-generation owner layout, shared lineage descriptors, and metadata descriptors.

use baozi_operation::{CapacityPlan, StorePlanError};

use super::super::construction::{MetadataOwnerBucket, ProfileConstruction};
use crate::canonical_scene::store::typed_storage::build::{
    BuildResult, TypedStorageBuildControl, TypedStorageBuildError, allocate, backing_totals,
    capacity, count_work, finish, push,
};

use super::super::*;
use super::{MetadataDescriptorCursor, ProfileBuildResult, semantic_unit};

#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) struct ProfileStatePlan {
    capacities: [CapacityPlan; 4],
}

impl ProfileStatePlan {
    pub(in crate::canonical_scene::store) fn for_output(
        segments: u64,
        owners: u64,
        attachments: u64,
        metadata_entries: u64,
    ) -> Result<Self, StorePlanError> {
        Ok(Self {
            capacities: [
                capacity::<StoredProfileSegment>(segments)?,
                capacity::<StoredProfileOwner>(owners)?,
                capacity::<ProfileProvenanceRef>(attachments)?,
                capacity::<StoredMetadataEntry>(metadata_entries)?,
            ],
        })
    }

    pub(in crate::canonical_scene::store) const fn capacities(self) -> [CapacityPlan; 4] {
        self.capacities
    }

    pub(in crate::canonical_scene::store) fn work(self) -> Result<u64, StorePlanError> {
        count_work(self.capacities)
    }

    /// The caller holds this exact central admission while preparing the shared segment handles.
    pub(in crate::canonical_scene::store) fn allocate_segments<E>(
        self,
    ) -> BuildResult<Vec<StoredProfileSegment>, E> {
        allocate(self.capacities[0])
    }

    pub(in crate::canonical_scene::store) fn fresh_work(
        self,
        authored_owners: u64,
        buckets: u64,
    ) -> Result<u64, StorePlanError> {
        self.work()?
            .checked_add(self.capacities[3].desired_capacity() as u64)
            .and_then(|work| {
                authored_owners
                    .checked_mul(2)
                    .and_then(|owners| work.checked_add(owners))
            })
            .and_then(|work| work.checked_add(buckets))
            .ok_or(StorePlanError::SizeOverflow)
    }

    pub(in crate::canonical_scene::store) fn build_fresh<C: TypedStorageBuildControl>(
        self,
        mut segments: Vec<StoredProfileSegment>,
        construction: &ProfileConstruction<'_, '_>,
        metadata: &MetadataPayloads,
        buckets: &mut [MetadataOwnerBucket],
        maximum_provenance_depth: u32,
        control: &mut C,
    ) -> ProfileBuildResult<(ProfileState, u64, u64), C::Error> {
        if segments.len() != 1 {
            return Err(TypedStorageBuildError::Invariant.into());
        }
        let (lineage_counts, segment_bytes, segment_allocations) =
            self.initialize_segments(&mut segments, control)?;
        let domain = segments[0]
            .domain(0)
            .ok_or(TypedStorageBuildError::Invariant)?;
        let lineage = segments[0].lineage.as_ref();
        let provenance_count = u32::try_from(lineage.provenance.len())
            .map_err(|_| TypedStorageBuildError::Invariant)?;
        let p = self.capacities;
        let mut owners: Vec<StoredProfileOwner> = allocate(p[1])?;
        let mut attachments = allocate(p[2])?;
        let mut metadata_entries = allocate(p[3])?;
        for ordinal in 0..construction.owners.owner_count() {
            let owner = construction
                .owners
                .owner_at(ordinal)
                .ok_or(TypedStorageBuildError::Invariant)?;
            push(
                &mut owners,
                p[1],
                StoredProfileOwner {
                    owner,
                    attachments: TableRange::new(0, 0),
                    maximum_depth: 0,
                },
                control,
            )?;
        }
        for authored in construction
            .input
            .lineage()
            .owner_provenance()
            .iter()
            .copied()
        {
            let (owner, ordinal) = semantic_unit(control, || {
                let (owner, ordinal) = construction.owners.normalize(authored.owner())?;
                if !owners[ordinal].attachments.is_empty() {
                    return Err(ProfileAuthoringSemanticError::DuplicateOwnerProvenance { owner });
                }
                if authored.provenance().is_empty() {
                    return Err(ProfileAuthoringSemanticError::EmptyOwnerProvenance { owner });
                }
                Ok((owner, ordinal))
            })?;
            let start = attachments.len();
            let mut maximum_depth = 0;
            let mut previous = None;
            for value in authored.provenance().iter().copied() {
                super::ensure_room(&attachments, p[2])?;
                semantic_unit(control, || {
                    if let Some(previous) = previous
                        && value.index() <= previous
                    {
                        return Err(ProfileAuthoringSemanticError::OwnerProvenanceOrder {
                            owner,
                            previous,
                            current: value.index(),
                        });
                    }
                    let node = lineage.provenance.get(value.index() as usize).ok_or(
                        ProfileAuthoringSemanticError::ProvenanceOutOfRange {
                            usage: "owner provenance attachment",
                            provenance: value.index(),
                            provenance_count,
                        },
                    )?;
                    let reference = domain.reference(value.index()).ok_or(
                        ProfileAuthoringSemanticError::AccountingOverflow {
                            dimension: "fresh owner provenance address",
                        },
                    )?;
                    attachments.push(reference);
                    maximum_depth = maximum_depth.max(node.depth);
                    previous = Some(value.index());
                    Ok(())
                })?;
            }
            control
                .run_unit(|| {
                    owners[ordinal] = StoredProfileOwner {
                        owner,
                        attachments: TableRange::new(start, attachments.len() - start),
                        maximum_depth,
                    };
                })
                .map_err(TypedStorageBuildError::Control)?;
        }
        let mut next = 0_u32;
        for bucket in buckets.iter_mut() {
            control
                .run_unit(|| {
                    bucket.cursor = next;
                    next = next
                        .checked_add(bucket.count)
                        .ok_or(TypedStorageBuildError::Invariant)?;
                    Ok::<_, TypedStorageBuildError<C::Error>>(())
                })
                .map_err(TypedStorageBuildError::Control)??;
        }
        if next as usize != p[3].desired_capacity() {
            return Err(TypedStorageBuildError::Invariant.into());
        }
        for _ in 0..p[3].desired_capacity() {
            push(
                &mut metadata_entries,
                p[3],
                StoredMetadataEntry {
                    owner: CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Scene),
                    key: TextRange(TableRange::new(0, 0)),
                    value: StoredMetadataValue::BoolArray(TableRange::new(0, 0)),
                },
                control,
            )?;
        }
        let source_count =
            u32::try_from(lineage.sources.len()).map_err(|_| TypedStorageBuildError::Invariant)?;
        let mut cursor = MetadataDescriptorCursor::default();
        for (index, entry) in construction
            .input
            .metadata()
            .entries()
            .iter()
            .copied()
            .enumerate()
        {
            semantic_unit(control, || {
                let (owner, ordinal) =
                    construction
                        .owners
                        .normalize_metadata(entry.owner(), source_count, index)?;
                let bucket = buckets.get_mut(ordinal).ok_or(
                    ProfileAuthoringSemanticError::AccountingOverflow {
                        dimension: "metadata scatter bucket",
                    },
                )?;
                let descriptor = cursor
                    .entry(owner, entry.key().as_str(), entry.value())
                    .ok_or(ProfileAuthoringSemanticError::AccountingOverflow {
                        dimension: "metadata descriptor ranges",
                    })?;
                let destination = metadata_entries.get_mut(bucket.cursor as usize).ok_or(
                    ProfileAuthoringSemanticError::AccountingOverflow {
                        dimension: "metadata scatter destination",
                    },
                )?;
                *destination = descriptor;
                bucket.cursor = bucket.cursor.checked_add(1).ok_or(
                    ProfileAuthoringSemanticError::AccountingOverflow {
                        dimension: "metadata scatter cursor",
                    },
                )?;
                Ok(())
            })?;
        }
        if !cursor.matches(metadata) {
            return Err(TypedStorageBuildError::Invariant.into());
        }
        let (bytes, allocations) = backing_totals([
            (segment_bytes, segment_allocations),
            finish(&owners, p[1])?,
            finish(&attachments, p[2])?,
            finish(&metadata_entries, p[3])?,
        ])?;
        Ok((
            ProfileState {
                segments,
                owners,
                attachments,
                metadata_entries,
                lineage_counts,
                maximum_provenance_depth,
            },
            bytes,
            allocations,
        ))
    }

    pub(in crate::canonical_scene::store) fn initialize_segments<C: TypedStorageBuildControl>(
        self,
        segments: &mut Vec<StoredProfileSegment>,
        control: &mut C,
    ) -> BuildResult<(LineageCounts, u64, u64), C::Error> {
        let (bytes, allocations) = finish(segments, self.capacities[0])?;
        let mut totals = LineageCounts::default();
        for segment in segments {
            let prefixes = totals;
            totals = control
                .run_unit(|| {
                    segment.prefixes = prefixes;
                    prefixes.checked_add(segment.lineage.as_ref().counts())
                })
                .map_err(TypedStorageBuildError::Control)?
                .ok_or(TypedStorageBuildError::Invariant)?;
        }
        Ok((totals, bytes, allocations))
    }
}
