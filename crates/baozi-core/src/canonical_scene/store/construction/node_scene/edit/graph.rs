use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::{
    StoreOutputExecution, StoreOutputStorageBuildError,
};
use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError};

use super::super::geometry::map_storage_build;
use super::plan::{BoundPendingNodeSceneEdit, NodeSceneEditProgram};
use super::profile::retain_edited_profile;
use super::transaction::SceneEditRejection;
use crate::canonical_scene::store::typed_storage::SceneTableChanges;

/// Closes the destination owned by the actual source-bound edit program.
pub(super) fn construct_scene_edit<O, PP, U, D>(
    execution: &mut StoreOutputExecution<'_, O, PP, U, D>,
    pending: &BoundPendingNodeSceneEdit<'_>,
) -> Result<SceneTableChanges, SceneEditRejection<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    let changes = stage_changes(execution, pending)?;
    if let NodeSceneEditProgram::SelectedGeometry(_) = &pending.program {
        let state = changes
            .profile_state
            .as_ref()
            .map_or(pending.input.tables.profile.state.as_ref(), AsRef::as_ref);
        let valid = pending
            .profile
            .validate_selected_relations(
                state,
                pending.input.tables.profile.sources.as_ref().sources.len(),
                execution,
            )
            .map_err(StoreRuntimeError::from)?
            .map_err(|_| SceneEditRejection::construction_invariant())?;
        if !valid {
            return Err(SceneEditRejection::construction_invariant());
        }
    }
    Ok(changes)
}

fn stage_changes<O, PP, U, D>(
    execution: &mut StoreOutputExecution<'_, O, PP, U, D>,
    pending: &BoundPendingNodeSceneEdit<'_>,
) -> Result<SceneTableChanges, StoreRuntimeError<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    let mut changes = SceneTableChanges::default();
    let geometry = match &pending.program {
        NodeSceneEditProgram::SelectedGeometry(plan) => plan.retain(execution)?,
        NodeSceneEditProgram::ConvertSpace(plan) => {
            let nodes = plan.nodes();
            if nodes.changes_storage() {
                changes.nodes = Some(
                    execution
                        .try_retain_inline_storage(
                            nodes.capacities(),
                            nodes.work(),
                            nodes.name_bytes() as u64,
                            |control| nodes.materialize(control).map_err(map_storage_build),
                        )
                        .map_err(StoreOutputStorageBuildError::into_runtime)?,
                );
            }
            plan.geometry().retain(execution)?
        }
    };
    changes.geometry = geometry;
    if let NodeSceneEditProgram::ConvertSpace(plan) = &pending.program {
        let space = &pending.input.tables.spatial.as_ref().space;
        let target = plan.conversion().target();
        if space.handedness != target.handedness()
            || space.up_axis != target.up_axis()
            || space.front_axis != target.front_axis()
            || space.unit_scale_to_meters.map(f64::to_bits)
                != Some(target.unit_scale_to_meters().to_bits())
            || space.front_face_winding != target.front_face_winding()
        {
            let spatial = plan.spatial();
            changes.spatial = Some(
                execution
                    .try_retain_inline_storage(spatial.capacities(), spatial.work(), 0, |control| {
                        spatial.materialize(control).map_err(map_storage_build)
                    })
                    .map_err(StoreOutputStorageBuildError::into_runtime)?,
            );
        }
    }
    if let NodeSceneEditProgram::ConvertSpace(plan) = &pending.program
        && plan.appearance().changes_storage()
    {
        let appearance = plan.appearance();
        changes.appearance_rows = Some(
            execution
                .try_retain_inline_storage(
                    appearance.capacities().map_err(StoreRuntimeError::Plan)?,
                    appearance.work(),
                    appearance.name_bytes() as u64,
                    |control| appearance.materialize(control).map_err(map_storage_build),
                )
                .map_err(StoreOutputStorageBuildError::into_runtime)?,
        );
    }
    if let NodeSceneEditProgram::ConvertSpace(plan) = &pending.program
        && plan.deformation().changes_storage()
    {
        let deformation = plan.deformation();
        changes.deformation = Some(
            execution
                .try_retain_inline_storage(
                    deformation.capacities().map_err(StoreRuntimeError::Plan)?,
                    deformation.work(),
                    deformation.name_bytes() as u64,
                    |control| deformation.materialize(control).map_err(map_storage_build),
                )
                .map_err(StoreOutputStorageBuildError::into_runtime)?,
        );
    }
    if let NodeSceneEditProgram::ConvertSpace(plan) = &pending.program
        && plan.animation().changes_storage()
    {
        let animation = plan.animation();
        changes.animation = Some(
            execution
                .try_retain_inline_storage(
                    animation.capacities().map_err(StoreRuntimeError::Plan)?,
                    animation.work(),
                    animation.name_bytes() as u64,
                    |control| animation.materialize(control).map_err(map_storage_build),
                )
                .map_err(StoreOutputStorageBuildError::into_runtime)?,
        );
    }
    let profile = retain_edited_profile(execution, pending.input, pending.profile)?;
    changes.profile_state = profile.state;
    changes.profile_metadata = profile.metadata;
    Ok(changes)
}
