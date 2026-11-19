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
    BuildResult, TypedStorageBuildControl, TypedStorageBuildError, allocate, backing_bytes, finish,
    push,
};
use crate::canonical_scene::store::typed_storage::edit::selected::GeometrySelectionPlan;
use crate::canonical_scene::store::typed_storage::profile::build::ProfileStatePlan;
use crate::canonical_scene::store::typed_storage::profile::edit_metadata::{
    MetadataEditCursor, MetadataEditPlan, MetadataOwnerEdit,
};
use crate::canonical_scene::store::typed_storage::profile::{
    ProfileChanges, ProfileState, ProfileStorage, StoredMetadataEntry,
};
use baozi_operation::__retained_store_integration::authority::{
    StoreOutputStorage, StoreOutputStorageBuildError,
};
use baozi_operation::{
    OperationOwner, ProgressPhase, ProgressUnit, StorePlanError, StoreRuntimeError,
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
        let primitive = u32::try_from(geometry.mapping(index).row)
            .map_err(|_| TypedStorageBuildError::Invariant)?;
        let first_owner = CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Attribute {
            primitive,
            local: 0,
        });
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

pub(super) struct ProfileStateRewrite<'view, 'scene> {
    geometry: &'view GeometrySelectionPlan<'scene>,
    state: ProfileStatePlan,
    metadata: MetadataEditPlan<&'view GeometrySelectionPlan<'scene>>,
}

impl<'view, 'scene> ProfileStateRewrite<'view, 'scene> {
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
        let origins = u64::try_from(source.state.source_origins.len())
            .map_err(|_| StoreRuntimeError::Plan(StorePlanError::SizeOverflow))?;
        let state = ProfileStatePlan::for_output(origins, u64::from(metadata.output_entries()))
            .map_err(StoreRuntimeError::Plan)?;
        Ok(Some(Self {
            geometry,
            state,
            metadata,
        }))
    }

    fn build_state<C: TypedStorageBuildControl>(
        self,
        source: &ProfileState,
        control: &mut C,
    ) -> BuildResult<(ProfileState, u64), C::Error> {
        let p = self.state.capacities();
        let mut source_origins = allocate(p[0])?;
        for &row in &source.source_origins {
            push(&mut source_origins, p[0], row, control)?;
        }
        let mut metadata_entries = allocate(p[1])?;
        let mut cursor = MetadataEditCursor::new();
        for &entry in &source.metadata_entries {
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
                push(&mut metadata_entries, p[1], entry, control)?;
            }
        }
        let bytes = backing_bytes([
            finish(&source_origins, p[0])?,
            finish(&metadata_entries, p[1])?,
        ])?;
        Ok((
            ProfileState {
                source_origins,
                metadata_entries,
            },
            bytes,
        ))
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
                        |control| {
                            self.metadata
                                .build_payloads(source, control)
                                .map_err(map_storage_build)
                        },
                    )
                    .map_err(StoreOutputStorageBuildError::into_runtime)?,
            )
        } else {
            None
        };
        let state = storage
            .build_inline_prepared(
                self.state.capacities(),
                0,
                |storage| Ok(self.build_state(&source.state, storage.execution())),
                |prepared, _control| prepared.map_err(map_storage_build),
            )
            .map_err(StoreOutputStorageBuildError::into_runtime)?;
        Ok(ProfileChanges { state, metadata })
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
