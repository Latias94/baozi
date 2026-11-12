//! Sparse current-generation origins and metadata descriptors.

use super::super::construction::ProfileConstruction;
use super::super::*;
use super::{MetadataDescriptorCursor, ProfileBuildResult, semantic_unit};
use crate::canonical_scene::store::typed_storage::build::{
    BuildResult, TypedStorageBuildControl, TypedStorageBuildError, allocate, backing_totals,
    capacity, count_work, finish, push,
};
use baozi_operation::{CapacityPlan, StorePlanError};

#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) struct ProfileStatePlan {
    capacities: [CapacityPlan; 2],
}

impl ProfileStatePlan {
    pub(in crate::canonical_scene::store) fn for_output(
        origins: u64,
        entries: u64,
    ) -> Result<Self, StorePlanError> {
        Ok(Self {
            capacities: [
                capacity::<StoredSourceOrigin>(origins)?,
                capacity::<StoredMetadataEntry>(entries)?,
            ],
        })
    }

    pub(in crate::canonical_scene::store) const fn capacities(self) -> [CapacityPlan; 2] {
        self.capacities
    }

    pub(in crate::canonical_scene::store) fn work(self) -> Result<u64, StorePlanError> {
        let [origins, entries] = self.capacities.map(|p| p.desired_capacity());
        count_work(self.capacities)?
            .checked_add(sort_work(origins)?)
            .and_then(|work| work.checked_add(sort_work(entries).ok()?))
            .ok_or(StorePlanError::SizeOverflow)
    }

    pub(in crate::canonical_scene::store) fn fresh_work(self) -> Result<u64, StorePlanError> {
        self.work()?
            .checked_add(
                count_work(self.capacities)?
                    .checked_mul(4)
                    .ok_or(StorePlanError::SizeOverflow)?,
            )
            .ok_or(StorePlanError::SizeOverflow)
    }

    pub(in crate::canonical_scene::store) fn build_fresh<C: TypedStorageBuildControl>(
        self,
        construction: &ProfileConstruction<'_, '_>,
        metadata: &MetadataPayloads,
        control: &mut C,
    ) -> ProfileBuildResult<(ProfileState, u64, u64), C::Error> {
        let p = self.capacities;
        let source_count = u32::try_from(construction.input.source_identities().len())
            .map_err(|_| TypedStorageBuildError::Invariant)?;
        let mut source_origins = allocate(p[0])?;
        for origin in construction.input.source_origins().iter().copied() {
            let row = semantic_unit(control, || {
                let owner = construction.owners.normalize(origin.owner())?;
                let source_index = origin.source().index();
                if source_index >= source_count {
                    return Err(ProfileAuthoringSemanticError::SourceOriginOutOfRange {
                        owner,
                        source_index,
                        source_count,
                    });
                }
                Ok(StoredSourceOrigin {
                    owner,
                    source: source_index,
                })
            })?;
            push(&mut source_origins, p[0], row, control)?;
        }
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
        let mut metadata_entries = allocate(p[1])?;
        let mut cursor = MetadataDescriptorCursor::default();
        for (index, entry) in construction
            .input
            .metadata()
            .entries()
            .iter()
            .copied()
            .enumerate()
        {
            let owner = semantic_unit(control, || {
                construction
                    .owners
                    .normalize_metadata(entry.owner(), source_count, index)
            })?;
            let row = cursor
                .entry(owner, entry.key().as_str(), entry.value())
                .ok_or(TypedStorageBuildError::Invariant)?;
            push(&mut metadata_entries, p[1], row, control)?;
        }
        if !cursor.matches(metadata) {
            return Err(TypedStorageBuildError::Invariant.into());
        }
        // Pool offsets preserve author order within each owner without an all-owner directory.
        sort_rows(
            &mut metadata_entries,
            |row| (row.owner, row.key.0.start()),
            control,
        )?;
        for pair in metadata_entries.windows(2) {
            let order = control
                .run_unit(|| {
                    if pair[0].owner != pair[1].owner {
                        return Some(std::cmp::Ordering::Less);
                    }
                    Some(
                        pair[0]
                            .key
                            .get_str(&metadata.text)?
                            .cmp(pair[1].key.get_str(&metadata.text)?),
                    )
                })
                .map_err(TypedStorageBuildError::Control)?
                .ok_or(TypedStorageBuildError::Invariant)?;
            if order != std::cmp::Ordering::Less {
                let first = input_index(construction, pair[0].key, control)?;
                let duplicate = input_index(construction, pair[1].key, control)?;
                return Err(match order {
                    std::cmp::Ordering::Equal => {
                        ProfileAuthoringSemanticError::DuplicateMetadataKey { first, duplicate }
                    }
                    _ => ProfileAuthoringSemanticError::MetadataKeyOrder {
                        previous: first,
                        entry: duplicate,
                        owner: pair[1].owner,
                    },
                }
                .into());
            }
        }
        let (bytes, allocations) = backing_totals([
            finish(&source_origins, p[0])?,
            finish(&metadata_entries, p[1])?,
        ])?;
        Ok((
            ProfileState {
                source_origins,
                metadata_entries,
            },
            bytes,
            allocations,
        ))
    }
}

fn input_index<C: TypedStorageBuildControl>(
    construction: &ProfileConstruction<'_, '_>,
    key: TextRange,
    control: &mut C,
) -> BuildResult<usize, C::Error> {
    let mut cursor = MetadataDescriptorCursor::default();
    for (index, entry) in construction
        .input
        .metadata()
        .entries()
        .iter()
        .copied()
        .enumerate()
    {
        let row = control
            .run_unit(|| {
                cursor.entry(
                    CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Scene),
                    entry.key().as_str(),
                    entry.value(),
                )
            })
            .map_err(TypedStorageBuildError::Control)?
            .ok_or(TypedStorageBuildError::Invariant)?;
        if row.key.0.start() == key.0.start() {
            return Ok(index);
        }
    }
    Err(TypedStorageBuildError::Invariant)
}

fn sort_work(length: usize) -> Result<u64, StorePlanError> {
    let length = u64::try_from(length).map_err(|_| StorePlanError::SizeOverflow)?;
    length
        .checked_mul(2 * u64::from(u64::BITS - length.leading_zeros()) + 2)
        .ok_or(StorePlanError::SizeOverflow)
}

/// In-place heapsort keeps sparse normalization fallible, cancellable and allocation-free.
pub(in crate::canonical_scene::store) fn sort_rows<T, K: Ord, C: TypedStorageBuildControl>(
    rows: &mut [T],
    key: impl Fn(&T) -> K,
    control: &mut C,
) -> BuildResult<(), C::Error> {
    fn sift<T, K: Ord, C: TypedStorageBuildControl>(
        rows: &mut [T],
        mut root: usize,
        end: usize,
        key: &impl Fn(&T) -> K,
        control: &mut C,
    ) -> BuildResult<(), C::Error> {
        while root < end / 2 {
            let next = control
                .run_unit(|| {
                    let mut child = root * 2 + 1;
                    if child + 1 < end && key(&rows[child]) < key(&rows[child + 1]) {
                        child += 1;
                    }
                    if key(&rows[root]) >= key(&rows[child]) {
                        return None;
                    }
                    rows.swap(root, child);
                    Some(child)
                })
                .map_err(TypedStorageBuildError::Control)?;
            let Some(next) = next else {
                break;
            };
            root = next;
        }
        Ok(())
    }
    let length = rows.len();
    for start in (0..length / 2).rev() {
        sift(rows, start, length, &key, control)?;
    }
    for end in (1..rows.len()).rev() {
        control
            .run_unit(|| rows.swap(0, end))
            .map_err(TypedStorageBuildError::Control)?;
        sift(rows, 0, end, &key, control)?;
    }
    Ok(())
}
