use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::{
    StoreOutputStorage, StoreOutputStorageBuildError,
};
use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError};

use super::plan::BoundSelectedGeometryEdit;
use super::profile::ProfileMetadataRewrite;
use super::transaction::SceneEditRejection;
use crate::canonical_scene::store::typed_storage::edit::GeometryEditBuildError;
use crate::canonical_scene::store::typed_storage::edit::space::SceneSpacePlan;
use crate::canonical_scene::store::typed_storage::{SceneTableChanges, SelectedSceneChanges};
use crate::scene_space::SceneSpace;

pub(super) fn construct_selected_edit<O, PP, U, D>(
    storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
    pending: &mut BoundSelectedGeometryEdit<'_>,
) -> Result<SelectedSceneChanges, SceneEditRejection<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    let geometry = pending.geometry.retain(storage)?;
    let source = pending.input.read_profile();
    let rewrite = ProfileMetadataRewrite::plan(source, &pending.geometry, storage.execution())?;
    let profile = rewrite
        .map(|rewrite| rewrite.retain(storage, source))
        .transpose()?;
    Ok(SelectedSceneChanges { geometry, profile })
}

pub(super) fn construct_space_edit<O, PP, U, D>(
    storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
    space: &SceneSpace,
    plan: &SceneSpacePlan<'_>,
) -> Result<SceneTableChanges, GeometryEditBuildError<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    let mut changes = SceneTableChanges::default();
    let nodes = plan.nodes();
    if nodes.changes_storage() {
        changes.nodes = Some(
            storage
                .build_inline(nodes.capacities(), nodes.name_bytes() as u64, |storage| {
                    nodes
                        .materialize(storage.execution())
                        .map_err(StoreOutputStorageBuildError::from)
                })
                .map_err(StoreOutputStorageBuildError::into_runtime)?,
        );
    }
    changes.geometry = plan.geometry().retain(storage)?;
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
            storage
                .build_inline(spatial.capacities(), 0, |storage| {
                    spatial
                        .materialize(storage.execution())
                        .map_err(StoreOutputStorageBuildError::from)
                })
                .map_err(StoreOutputStorageBuildError::into_runtime)?,
        );
    }
    if plan.appearance().changes_storage() {
        let appearance = plan.appearance();
        changes.appearance_rows = Some(
            storage
                .build_inline(
                    appearance.capacities().map_err(StoreRuntimeError::Plan)?,
                    appearance.name_bytes() as u64,
                    |storage| {
                        appearance
                            .materialize(storage.execution())
                            .map_err(StoreOutputStorageBuildError::from)
                    },
                )
                .map_err(StoreOutputStorageBuildError::into_runtime)?,
        );
    }
    if let Some(deformation) = plan.deformation().filter(|plan| plan.changes_storage()) {
        changes.deformation = Some(
            storage
                .build_unique(
                    deformation.capacities().map_err(StoreRuntimeError::Plan)?,
                    deformation.name_bytes() as u64,
                    |storage| {
                        deformation
                            .materialize(storage.execution())
                            .map_err(StoreOutputStorageBuildError::from)
                    },
                )
                .map_err(StoreOutputStorageBuildError::into_runtime)?,
        );
    }
    if let Some(animation) = plan.animation().filter(|plan| plan.changes_storage()) {
        changes.animation = Some(
            storage
                .build_unique(
                    animation.capacities().map_err(StoreRuntimeError::Plan)?,
                    animation.name_bytes() as u64,
                    |storage| {
                        animation
                            .materialize(storage.execution())
                            .map_err(StoreOutputStorageBuildError::from)
                    },
                )
                .map_err(StoreOutputStorageBuildError::into_runtime)?,
        );
    }
    Ok(changes)
}
