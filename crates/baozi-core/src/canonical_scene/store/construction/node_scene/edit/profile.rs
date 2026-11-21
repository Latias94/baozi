//! Stage selected attribute metadata rewrites while preserving source facts.

#[cfg(test)]
#[path = "normals_tests.rs"]
mod normals_tests;
#[cfg(test)]
#[path = "tangents_tests.rs"]
mod tangents_tests;

use super::super::geometry::map_storage_build;
use super::SceneEditCompileError;
use super::transaction::SceneEditRejection;
use crate::canonical_scene::store::production::{CanonicalMetadataOwner, CanonicalProfileOwner};
use crate::canonical_scene::store::typed_storage::build::{
    BuildResult, TypedStorageBuildControl, TypedStorageBuildError, allocate, capacity, finish, push,
};
use crate::canonical_scene::store::typed_storage::edit::selected::GeometrySelectionPlan;
use crate::canonical_scene::store::typed_storage::profile::edit_metadata::{
    MetadataEditCursor, MetadataEditPlan, MetadataOwnerEdit,
};
use crate::canonical_scene::store::typed_storage::profile::{
    ProfileChanges, ProfileStorage, StoredMetadataEntry,
};
use baozi_operation::__retained_store_integration::authority::{
    StoreOutputStorage, StoreOutputStorageBuildError,
};
use baozi_operation::{
    CapacityPlan, OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError,
};
use std::fmt::Debug;

fn changes_attribute_metadata<C: TypedStorageBuildControl>(
    geometry: &GeometrySelectionPlan<'_>,
    entries: &[StoredMetadataEntry],
    control: &mut C,
) -> BuildResult<bool, C::Error> {
    if entries.is_empty() {
        return Ok(false);
    }
    for index in 0..geometry.len() {
        let Some(local) = geometry.first_affected_attribute_slot(index) else {
            continue;
        };
        let primitive = u32::try_from(geometry.mapping(index).row)
            .map_err(|_| TypedStorageBuildError::Invariant)?;
        let first_owner =
            CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Attribute { primitive, local });
        let mut start = 0;
        let mut end = entries.len();
        while start < end {
            let middle = start + (end - start) / 2;
            let before = control
                .run_unit(|| entries[middle].owner < first_owner)
                .map_err(TypedStorageBuildError::Control)?;
            if before {
                start = middle + 1;
            } else {
                end = middle;
            }
        }
        for entry in &entries[start..] {
            let changed = control
                .run_unit(|| match entry.owner {
                    CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Attribute {
                        primitive: owner_primitive,
                        local,
                    }) if owner_primitive == primitive => {
                        Some(geometry.output_attribute(primitive, local) != Some(local))
                    }
                    _ => None,
                })
                .map_err(TypedStorageBuildError::Control)?;
            match changed {
                Some(true) => return Ok(true),
                Some(false) => {}
                None => break,
            }
        }
    }
    Ok(false)
}

pub(super) struct ProfileMetadataRewrite<'view, 'scene> {
    geometry: &'view GeometrySelectionPlan<'scene>,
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
        let changes_metadata =
            changes_attribute_metadata(geometry, &source.state.metadata_entries, control)
                .map_err(map_planning_error)?;
        if !changes_metadata {
            return Ok(None);
        }
        let metadata =
            MetadataEditPlan::try_new(source, geometry, control).map_err(map_planning_error)?;
        let entries = capacity::<StoredMetadataEntry>(u64::from(metadata.output_entries()))
            .map_err(StoreRuntimeError::Plan)?;
        Ok(Some(Self {
            geometry,
            entries,
            metadata,
        }))
    }

    fn build_entries<C: TypedStorageBuildControl>(
        self,
        source: &[StoredMetadataEntry],
        control: &mut C,
    ) -> BuildResult<(Vec<StoredMetadataEntry>, u64), C::Error> {
        let mut metadata_entries = allocate(self.entries)?;
        let mut cursor = MetadataEditCursor::new();
        for &entry in source {
            let entry = control
                .run_unit(|| {
                    let Some(owner) = self.geometry.output_owner(entry.owner) else {
                        return Ok(None);
                    };
                    // Retained owners were qualified with the source Scene.
                    if let CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Attribute {
                        primitive,
                        local,
                    }) = owner
                        && owner != entry.owner
                        && !self.geometry.contains_output_attribute(primitive, local)
                    {
                        return Err(TypedStorageBuildError::Invariant);
                    }
                    let mut entry = if self.metadata.rewrites_payloads() {
                        cursor
                            .remap(entry)
                            .ok_or(TypedStorageBuildError::Invariant)?
                    } else {
                        entry
                    };
                    entry.owner = owner;
                    Ok(Some(entry))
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
        let metadata = if self.metadata.rewrites_payloads() {
            Some(
                storage
                    .build_inline(
                        self.metadata.capacities(),
                        self.metadata.text_bytes() as u64,
                        |storage| {
                            self.metadata
                                .build_payloads(source, storage.execution())
                                .map_err(map_storage_build)
                        },
                    )
                    .map_err(StoreOutputStorageBuildError::into_runtime)?,
            )
        } else {
            None
        };
        let metadata_entries = storage
            .build_inline([self.entries], 0, |storage| {
                self.build_entries(&source.state.metadata_entries, storage.execution())
                    .map_err(map_storage_build)
            })
            .map_err(StoreOutputStorageBuildError::into_runtime)?;
        Ok(ProfileChanges {
            metadata_entries,
            metadata,
        })
    }
}

impl MetadataOwnerEdit for &GeometrySelectionPlan<'_> {
    fn output_owner(self, owner: CanonicalMetadataOwner) -> Option<CanonicalMetadataOwner> {
        match owner {
            CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Attribute {
                primitive,
                local,
            }) => self.output_attribute(primitive, local).map(|local| {
                CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Attribute {
                    primitive,
                    local,
                })
            }),
            _ => Some(owner),
        }
    }
}
