//! Preserve source facts in place and stage only changed origin and metadata records.

#[cfg(test)]
#[path = "normals_tests.rs"]
mod normals_tests;
#[cfg(test)]
#[path = "tangents_tests.rs"]
mod tangents_tests;

use super::super::geometry::map_storage_build;
use super::super::{SceneEvidenceCounts, SceneStorage};
use super::plan::NodeSceneEditPlanError;
use crate::canonical_scene::store::production::{
    CanonicalMetadataOwner, CanonicalProfileOwner, ProfileOwnerCounts,
};
use crate::canonical_scene::store::typed_storage::build::{
    BuildResult, TypedStorageBuildControl, TypedStorageBuildError, allocate, backing_bytes, finish,
    push,
};
use crate::canonical_scene::store::typed_storage::profile::build::ProfileStatePlan;
use crate::canonical_scene::store::typed_storage::profile::edit_metadata::{
    MetadataEditCursor, MetadataEditPlan, MetadataOwnerEdit,
};
use crate::canonical_scene::store::typed_storage::profile::{
    ProfileChanges, ProfileState, StoredMetadataEntry,
};
use baozi_operation::__retained_store_integration::authority::{
    StoreOutputStorage, StoreOutputStorageBuildError,
};
use baozi_operation::{
    OperationOwner, ProgressPhase, ProgressUnit, StorePlanError, StoreRuntimeError,
};
use std::fmt::Debug;

#[derive(Debug)]
pub(super) enum ProfileEditTargets<'view, 'scene, 'input, O: OperationOwner, D: Copy> {
    Selection(
        &'view crate::canonical_scene::store::typed_storage::edit::selected::GeometrySelectionPlan<
            'scene,
            'input,
            O,
            D,
        >,
    ),
    Space,
}

impl<O: OperationOwner, D: Copy> Copy for ProfileEditTargets<'_, '_, '_, O, D> {}
impl<O: OperationOwner, D: Copy> Clone for ProfileEditTargets<'_, '_, '_, O, D> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<O: OperationOwner, D: Copy> ProfileEditTargets<'_, '_, '_, O, D> {
    fn output_owner(self, source: CanonicalProfileOwner) -> Option<CanonicalProfileOwner> {
        match (self, source) {
            (Self::Selection(plan), CanonicalProfileOwner::Attribute { primitive, local }) => plan
                .output_attribute(primitive, local)
                .map(|local| CanonicalProfileOwner::Attribute { primitive, local }),
            _ => Some(source),
        }
    }

    fn contains_output_attribute(self, primitive: u32, local: u32) -> bool {
        let Self::Selection(plan) = self else {
            return false;
        };
        plan.contains_output_attribute(primitive, local)
    }

    fn changes_attribute_metadata<C: TypedStorageBuildControl>(
        self,
        entries: &[StoredMetadataEntry],
        control: &mut C,
    ) -> BuildResult<bool, C::Error> {
        let Self::Selection(plan) = self else {
            return Ok(false);
        };
        if entries.is_empty() {
            return Ok(false);
        }
        for index in 0..plan.len() {
            let primitive = u32::try_from(plan.mapping(index).row)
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
                        CanonicalMetadataOwner::Entity(
                            owner @ CanonicalProfileOwner::Attribute {
                                primitive: owner_primitive,
                                ..
                            },
                        ) if owner_primitive == primitive => {
                            Some(self.output_owner(owner) != Some(owner))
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
}

struct ProfilePlanningControl<'a, F>(&'a mut F);

impl<D, F: FnMut() -> Result<(), NodeSceneEditPlanError<D>>> TypedStorageBuildControl
    for ProfilePlanningControl<'_, F>
{
    type Error = NodeSceneEditPlanError<D>;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        (self.0)()?;
        Ok(action())
    }

    fn run_string_units<R>(
        &mut self,
        bytes: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, Self::Error> {
        for _ in 0..bytes {
            (self.0)()?;
        }
        Ok(action())
    }
}

pub(super) struct NodeSceneEditProfilePlan<'view, 'scene, 'input, O: OperationOwner, D: Copy> {
    output_counts: ProfileOwnerCounts,
    rewrite: Option<ProfileStateRewrite<'view, 'scene, 'input, O, D>>,
}

struct ProfileStateRewrite<'view, 'scene, 'input, O: OperationOwner, D: Copy> {
    targets: ProfileEditTargets<'view, 'scene, 'input, O, D>,
    state: ProfileStatePlan,
    metadata: MetadataEditPlan<ProfileEditTargets<'view, 'scene, 'input, O, D>>,
}

impl<O: OperationOwner, D: Copy> Copy for NodeSceneEditProfilePlan<'_, '_, '_, O, D> {}
impl<O: OperationOwner, D: Copy> Clone for NodeSceneEditProfilePlan<'_, '_, '_, O, D> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<O: OperationOwner, D: Copy> Copy for ProfileStateRewrite<'_, '_, '_, O, D> {}
impl<O: OperationOwner, D: Copy> Clone for ProfileStateRewrite<'_, '_, '_, O, D> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<'view, 'scene, 'input, O: OperationOwner, D: Copy>
    NodeSceneEditProfilePlan<'view, 'scene, 'input, O, D>
{
    pub(super) fn try_new(
        input: &SceneStorage,
        targets: ProfileEditTargets<'view, 'scene, 'input, O, D>,
        output: SceneEvidenceCounts,
        poll: &mut impl FnMut() -> Result<(), NodeSceneEditPlanError<D>>,
    ) -> Result<Self, NodeSceneEditPlanError<D>> {
        let invalid = || NodeSceneEditPlanError::InvalidSource {
            reason: "profile records disagree with the final Scene layout",
        };
        let output_counts = output.profile_owner_counts().ok_or_else(invalid)?;
        if matches!(targets, ProfileEditTargets::Space) {
            return Ok(Self {
                output_counts,
                rewrite: None,
            });
        }
        let source = &input.tables.profile.state;
        let mut planning_control = ProfilePlanningControl(poll);
        let changes_metadata = targets
            .changes_attribute_metadata(&source.metadata_entries, &mut planning_control)
            .map_err(|error| match error {
                TypedStorageBuildError::Control(cause) => cause,
                _ => invalid(),
            })?;
        if !changes_metadata {
            return Ok(Self {
                output_counts,
                rewrite: None,
            });
        }
        let metadata =
            MetadataEditPlan::try_new(&input.tables.profile, targets, &mut planning_control)
                .map_err(|error| match error {
                    TypedStorageBuildError::Control(cause) => cause,
                    _ => invalid(),
                })?;
        Ok(Self {
            output_counts,
            rewrite: if metadata.changes_owners() {
                Some(ProfileStateRewrite {
                    targets,
                    state: ProfileStatePlan::for_output(
                        u64::try_from(source.source_origins.len())
                            .map_err(|_| StorePlanError::SizeOverflow)?,
                        u64::from(metadata.output_entries()),
                    )?,
                    metadata,
                })
            } else {
                None
            },
        })
    }
}

impl<O: OperationOwner, D: Copy> ProfileStateRewrite<'_, '_, '_, O, D> {
    fn build_state<C: TypedStorageBuildControl>(
        self,
        input: &SceneStorage,
        output_counts: ProfileOwnerCounts,
        control: &mut C,
    ) -> BuildResult<(ProfileState, u64), C::Error> {
        let source = &input.tables.profile.state;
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
                    let owner = match entry.owner {
                        CanonicalMetadataOwner::Entity(owner) => {
                            let Some(owner) = self.targets.output_owner(owner) else {
                                return Ok(None);
                            };
                            if !output_counts.contains(owner, |primitive, local| {
                                self.targets.contains_output_attribute(primitive, local)
                            }) {
                                return Err(TypedStorageBuildError::Invariant);
                            }
                            CanonicalMetadataOwner::Entity(owner)
                        }
                        CanonicalMetadataOwner::SourceObject(index) => {
                            if index as usize >= input.tables.profile.sources.sources.len() {
                                return Err(TypedStorageBuildError::Invariant);
                            }
                            entry.owner
                        }
                    };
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
}

pub(super) fn retain_edited_profile<O, PP, U, D>(
    storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
    input: &SceneStorage,
    plan: NodeSceneEditProfilePlan<'_, '_, '_, O, D>,
) -> Result<ProfileChanges, StoreRuntimeError<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    let output_counts = plan.output_counts;
    let Some(plan) = plan.rewrite else {
        return Ok(ProfileChanges::default());
    };
    let metadata = if plan.metadata.rewrites_payloads() {
        Some(
            storage
                .build_inline(
                    plan.metadata.capacities(),
                    plan.metadata.text_bytes() as u64,
                    |control| {
                        plan.metadata
                            .build_payloads(&input.tables.profile, control)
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
            plan.state.capacities(),
            0,
            |storage| Ok(plan.build_state(input, output_counts, storage.execution())),
            |prepared, _control| prepared.map_err(map_storage_build),
        )
        .map_err(StoreOutputStorageBuildError::into_runtime)?;
    Ok(ProfileChanges {
        state: Some(state),
        metadata,
    })
}

impl<O: OperationOwner, D: Copy> MetadataOwnerEdit for ProfileEditTargets<'_, '_, '_, O, D> {
    fn output_owner(self, owner: CanonicalMetadataOwner) -> Option<CanonicalMetadataOwner> {
        match owner {
            CanonicalMetadataOwner::Entity(owner) => {
                self.output_owner(owner).map(CanonicalMetadataOwner::Entity)
            }
            CanonicalMetadataOwner::SourceObject(_) => Some(owner),
        }
    }
}
