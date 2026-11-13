//! Share real source facts and remap only actual origin and metadata records.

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
    CanonicalMetadataOwner, CanonicalProfileOwner, ProfileOwnerLayout,
};
use crate::canonical_scene::store::typed_storage::build::{
    BuildResult, TypedStorageBuildControl, TypedStorageBuildError, allocate, backing_totals,
    finish, push,
};
use crate::canonical_scene::store::typed_storage::profile::build::{ProfileStatePlan, sort_rows};
use crate::canonical_scene::store::typed_storage::profile::edit_metadata::{
    MetadataEditCursor, MetadataEditPlan, MetadataOwnerEdit,
};
use crate::canonical_scene::store::typed_storage::profile::{
    ProfileState, ProfileStorage, StoredSourceOrigin,
};
use baozi_operation::__retained_store_integration::authority::{
    StoreOutputExecution, StoreOutputStorageBuildError,
};
use baozi_operation::{
    OperationOwner, ProgressPhase, ProgressUnit, StorePlanError, StoreRuntimeError,
};
use std::fmt::Debug;

#[derive(Debug, Clone, Copy)]
#[allow(
    clippy::large_enum_variant,
    reason = "the source-bound geometry plan stays borrowed and allocation-free"
)]
pub(super) enum ProfileEditTargets<'scene> {
    Selection(
        crate::canonical_scene::store::typed_storage::edit::selected::GeometrySelectionPlan<'scene>,
    ),
    Space,
}

impl ProfileEditTargets<'_> {
    fn origin_owner(self, source: CanonicalProfileOwner) -> Option<CanonicalProfileOwner> {
        if let (Self::Selection(plan), CanonicalProfileOwner::Attribute(index)) = (self, source) {
            let next = plan
                .mappings()
                .partition_point(|mapping| mapping.source_start <= index as usize);
            if let Some(selected) = next.checked_sub(1) {
                let mapping = plan.mapping(selected);
                let edit = &plan.edits()[selected];
                if edit.normals.is_some() && mapping.normal == Some(index)
                    || edit.tangents.is_some() && mapping.tangent == Some(index)
                {
                    return None;
                }
            }
        }
        self.output_owner(source)
    }

    fn output_owner(self, source: CanonicalProfileOwner) -> Option<CanonicalProfileOwner> {
        match (self, source) {
            (Self::Selection(plan), CanonicalProfileOwner::Attribute(index)) => plan
                .output_attribute(index)
                .map(CanonicalProfileOwner::Attribute),
            _ => Some(source),
        }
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

    fn run_string_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        self.run_unit(action)
    }
}

#[derive(Clone, Copy)]
pub(super) struct NodeSceneEditProfilePlan<'scene> {
    output_layout: ProfileOwnerLayout,
    rewrite: Option<ProfileStateRewrite<'scene>>,
}

#[derive(Clone, Copy)]
struct ProfileStateRewrite<'scene> {
    targets: ProfileEditTargets<'scene>,
    state: ProfileStatePlan,
    metadata: MetadataEditPlan<ProfileEditTargets<'scene>>,
}

impl<'scene> NodeSceneEditProfilePlan<'scene> {
    pub(super) fn try_new<D>(
        input: &SceneStorage,
        targets: ProfileEditTargets<'scene>,
        output: SceneEvidenceCounts,
        poll: &mut impl FnMut() -> Result<(), NodeSceneEditPlanError<D>>,
    ) -> Result<Self, NodeSceneEditPlanError<D>> {
        let invalid = || NodeSceneEditPlanError::InvalidSource {
            reason: "profile records disagree with the final Scene layout",
        };
        let output_layout = output.profile_owner_layout().ok_or_else(invalid)?;
        if matches!(targets, ProfileEditTargets::Space) {
            return Ok(Self {
                output_layout,
                rewrite: None,
            });
        }
        let source = input.tables.profile.state.as_ref();
        let metadata = MetadataEditPlan::try_new(
            &input.tables.profile,
            targets,
            &mut ProfilePlanningControl(poll),
        )
        .map_err(|error| match error {
            TypedStorageBuildError::Control(cause) => cause,
            _ => invalid(),
        })?;
        let mut origins = 0_u64;
        let mut changes_state = metadata.changes_owners();
        for row in &source.source_origins {
            poll()?;
            let owner = targets.origin_owner(row.owner);
            changes_state |= owner != Some(row.owner);
            if let Some(owner) = owner {
                if !output_layout.contains(owner) {
                    return Err(invalid());
                }
                origins = origins.checked_add(1).ok_or(StorePlanError::SizeOverflow)?;
            }
        }
        Ok(Self {
            output_layout,
            rewrite: if changes_state {
                Some(ProfileStateRewrite {
                    targets,
                    state: ProfileStatePlan::for_output(
                        origins,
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

impl ProfileStateRewrite<'_> {
    fn build_state<C: TypedStorageBuildControl>(
        self,
        input: &SceneStorage,
        output_layout: ProfileOwnerLayout,
        control: &mut C,
    ) -> BuildResult<(ProfileState, u64, u64), C::Error> {
        let source = input.tables.profile.state.as_ref();
        let p = self.state.capacities();
        let mut source_origins = allocate(p[0])?;
        for row in &source.source_origins {
            let owner = control
                .run_unit(|| self.targets.origin_owner(row.owner))
                .map_err(TypedStorageBuildError::Control)?;
            if let Some(owner) = owner {
                if !output_layout.contains(owner) {
                    return Err(TypedStorageBuildError::Invariant);
                }
                push(
                    &mut source_origins,
                    p[0],
                    StoredSourceOrigin {
                        owner,
                        source: row.source,
                    },
                    control,
                )?;
            }
        }
        sort_rows(&mut source_origins, |row| row.owner, control)?;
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
                            if !output_layout.contains(owner) {
                                return Err(TypedStorageBuildError::Invariant);
                            }
                            CanonicalMetadataOwner::Entity(owner)
                        }
                        CanonicalMetadataOwner::SourceObject(index) => {
                            if index as usize >= input.tables.profile.sources.as_ref().sources.len()
                            {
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
        sort_rows(
            &mut metadata_entries,
            |row| (row.owner, row.key.0.start()),
            control,
        )?;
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

pub(super) fn retain_edited_profile<O, PP, U, D>(
    execution: &mut StoreOutputExecution<'_, O, PP, U, D>,
    input: &SceneStorage,
    plan: NodeSceneEditProfilePlan<'_>,
) -> Result<ProfileStorage, StoreRuntimeError<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    let sources = execution.try_share_storage(&input.tables.profile.sources)?;
    let output_layout = plan.output_layout;
    let Some(plan) = plan.rewrite else {
        return Ok(ProfileStorage {
            sources,
            state: execution.try_share_storage(&input.tables.profile.state)?,
            metadata: execution.try_share_storage(&input.tables.profile.metadata)?,
        });
    };
    let metadata = if plan.metadata.rewrites_payloads() {
        execution
            .try_retain_storage(
                plan.metadata.capacities(),
                plan.metadata.work().map_err(StoreRuntimeError::Plan)?,
                plan.metadata.text_bytes() as u64,
                |control| {
                    plan.metadata
                        .build_payloads(&input.tables.profile, control)
                        .map_err(map_storage_build)
                },
            )
            .map_err(StoreOutputStorageBuildError::into_runtime)?
    } else {
        execution.try_share_storage(&input.tables.profile.metadata)?
    };
    let state = execution
        .try_retain_storage_prepared(
            plan.state.capacities(),
            0,
            0,
            |execution| Ok(plan.build_state(input, output_layout, execution)),
            |prepared, _control| prepared.map_err(map_storage_build),
        )
        .map_err(StoreOutputStorageBuildError::into_runtime)?;
    Ok(ProfileStorage {
        sources,
        state,
        metadata,
    })
}

impl MetadataOwnerEdit for ProfileEditTargets<'_> {
    fn output_owner(self, owner: CanonicalMetadataOwner) -> Option<CanonicalMetadataOwner> {
        match owner {
            CanonicalMetadataOwner::Entity(owner) => {
                self.output_owner(owner).map(CanonicalMetadataOwner::Entity)
            }
            CanonicalMetadataOwner::SourceObject(_) => Some(owner),
        }
    }
}
