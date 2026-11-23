//! Compact metadata for the authored Tangents removed by a selected edit.

#[cfg(test)]
#[path = "normals_tests.rs"]
mod normals_tests;
#[cfg(test)]
#[path = "tangents_tests.rs"]
mod tangents_tests;

use super::SceneEditCompileError;
use super::transaction::SceneEditRejection;
use crate::canonical_scene::store::production::{CanonicalProfileOwner, StoredMetadataOwner};
use crate::canonical_scene::store::typed_storage::build::{
    BuildResult, TypedStorageBuildControl, TypedStorageBuildError, allocate, capacity, finish, push,
};
use crate::canonical_scene::store::typed_storage::edit::selected::GeometrySelectionPlan;
use crate::canonical_scene::store::typed_storage::indices::PrimitiveAttributeSlot;
use crate::canonical_scene::store::typed_storage::profile::edit_metadata::{
    MetadataEditCursor, MetadataEditPlan, MetadataOwnerRemoval,
};
use crate::canonical_scene::store::typed_storage::profile::{
    ProfileChanges, ProfileStorage, StoredMetadataEntry,
};
use baozi_operation::__retained_store_integration::authority::{
    StoreOutputStorage, StoreOutputStorageBuildError,
};
use baozi_operation::{
    CapacityPlan, MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS, OperationOwner, ProgressPhase, ProgressUnit,
    StoreRuntimeError,
};
use std::{cmp::Ordering, fmt::Debug};

fn removes_attribute_metadata<C: TypedStorageBuildControl>(
    geometry: &GeometrySelectionPlan<'_>,
    entries: &[StoredMetadataEntry],
    control: &mut C,
) -> BuildResult<bool, C::Error> {
    if geometry.field_effects().tangent_removals == 0 || entries.is_empty() {
        return Ok(false);
    }
    let selection_len = geometry.len();
    if entries.len() <= selection_len {
        // One owner read, at most ceil(log2(selection_len)) + 1 comparisons, and one removal check.
        let search_cost = (usize::BITS - (selection_len - 1).leading_zeros()) as u16 + 3;
        for entry in entries {
            if control
                .run_bounded_unit(search_cost, || geometry.removes_owner(entry.owner))
                .map_err(TypedStorageBuildError::Control)?
            {
                return Ok(true);
            }
        }
        return Ok(false);
    }

    let mut rows = 0..selection_len;
    while !rows.is_empty() {
        // A batch still needs control admission when it finds no removal.
        let batch_len = rows.len().min(MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS);
        let primitive = control
            .run_bounded_unit(batch_len as u16, || {
                rows.by_ref().take(batch_len).find_map(|index| {
                    #[cfg(test)]
                    tangents_tests::METADATA_REMOVAL_ROWS.with(|rows| rows.set(rows.get() + 1));
                    geometry.removed_tangent_primitive(index)
                })
            })
            .map_err(TypedStorageBuildError::Control)?;
        let Some(primitive) = primitive else {
            continue;
        };
        let primitive = u32::try_from(primitive).map_err(|_| TypedStorageBuildError::Invariant)?;
        // Selection qualification rejects ambiguous Tangent edits.
        let owner = StoredMetadataOwner::Entity(CanonicalProfileOwner::Attribute {
            primitive,
            local: PrimitiveAttributeSlot::Tangent(0),
        });
        let mut start = 0;
        let mut end = entries.len();
        while start < end {
            let middle = start + (end - start) / 2;
            match control
                .run_unit(|| entries[middle].owner.cmp(&owner))
                .map_err(TypedStorageBuildError::Control)?
            {
                Ordering::Less => start = middle + 1,
                Ordering::Greater => end = middle,
                Ordering::Equal => return Ok(true),
            }
        }
    }
    Ok(false)
}

pub(super) struct ProfileMetadataRewrite<'view, 'scene> {
    entries: CapacityPlan,
    metadata: MetadataEditPlan<&'view GeometrySelectionPlan<'scene>>,
}

impl<'view, 'scene> ProfileMetadataRewrite<'view, 'scene> {
    pub(super) fn plan<D>(
        source: &ProfileStorage,
        geometry: &'view GeometrySelectionPlan<'scene>,
        control: &mut impl TypedStorageBuildControl<Error = StoreRuntimeError<D>>,
    ) -> Result<Option<Self>, SceneEditRejection<D>> {
        let map_planning_error = |error| match error {
            TypedStorageBuildError::Control(cause) => SceneEditRejection::Runtime(cause),
            _ => SceneEditCompileError::InvalidSource.into(),
        };
        if !removes_attribute_metadata(geometry, &source.state.metadata_entries, control)
            .map_err(map_planning_error)?
        {
            return Ok(None);
        }
        let metadata =
            MetadataEditPlan::try_new(source, geometry, control).map_err(map_planning_error)?;
        let entries = capacity::<StoredMetadataEntry>(u64::from(metadata.output_entries()))
            .map_err(StoreRuntimeError::Plan)?;
        Ok(Some(Self { entries, metadata }))
    }

    fn build_entries<C: TypedStorageBuildControl>(
        self,
        source: &[StoredMetadataEntry],
        control: &mut C,
    ) -> BuildResult<(Vec<StoredMetadataEntry>, u64), C::Error> {
        let mut metadata_entries = allocate(self.entries)?;
        let mut cursor = MetadataEditCursor::new();
        for entry in source {
            let entry = control
                .run_unit(|| {
                    if self.metadata.removes_owner(entry.owner) {
                        return Ok(None);
                    }
                    cursor
                        .remap(*entry)
                        .map(Some)
                        .ok_or(TypedStorageBuildError::Invariant)
                })
                .map_err(TypedStorageBuildError::Control)??;
            if let Some(entry) = entry {
                push(&mut metadata_entries, self.entries, entry, control)?;
            }
        }
        let bytes = finish(&metadata_entries, self.entries)?;
        Ok((metadata_entries, bytes))
    }

    pub(super) fn retain<O, PP, U, D>(
        self,
        storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
        source: &ProfileStorage,
    ) -> Result<ProfileChanges, StoreRuntimeError<D>>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        D: Copy + Debug + Send + Sync + 'static,
    {
        let metadata = storage
            .build_inline(
                self.metadata.capacities(),
                self.metadata.text_bytes() as u64,
                |storage| {
                    self.metadata
                        .build_payloads(source, storage.execution())
                        .map_err(StoreOutputStorageBuildError::from)
                },
            )
            .map_err(StoreOutputStorageBuildError::into_runtime)?;
        let metadata_entries = storage
            .build_inline([self.entries], 0, |storage| {
                self.build_entries(&source.state.metadata_entries, storage.execution())
                    .map_err(StoreOutputStorageBuildError::from)
            })
            .map_err(StoreOutputStorageBuildError::into_runtime)?;
        Ok(ProfileChanges {
            metadata_entries,
            metadata,
        })
    }
}

impl MetadataOwnerRemoval for &GeometrySelectionPlan<'_> {
    fn removes_owner(self, owner: StoredMetadataOwner) -> bool {
        match owner {
            StoredMetadataOwner::Entity(CanonicalProfileOwner::Attribute {
                primitive,
                local: PrimitiveAttributeSlot::Tangent(0),
            }) => self.removes_tangent_at(primitive as usize),
            _ => false,
        }
    }
}
