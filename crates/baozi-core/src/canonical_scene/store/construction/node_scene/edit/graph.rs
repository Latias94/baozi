use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::{
    StoreOutputStorage, StoreOutputStorageBuildError,
};
use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError};

use super::super::geometry::map_storage_build;
use super::plan::{
    BoundSelectedGeometryEdit, BoundSpaceEdit, NodeSceneEditPlanError, profile_plan,
};
use super::profile::{ProfileEditTargets, retain_edited_profile};
use super::transaction::{SceneEditRejection, map_plan};
use crate::canonical_scene::store::typed_storage::edit::GeometryEditBuildError;
use crate::canonical_scene::store::typed_storage::{SceneTableChanges, SelectedSceneChanges};

pub(super) fn construct_selected_edit<O, PP, U, D>(
    storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
    pending: &mut BoundSelectedGeometryEdit<'_, '_, O, D>,
) -> Result<SelectedSceneChanges, SceneEditRejection<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    let geometry = pending.geometry.retain(storage)?;
    let profile = profile_plan(
        pending.input,
        ProfileEditTargets::Selection(&pending.geometry),
        &mut || {
            storage
                .execution()
                .run_unit(|| ())
                .map_err(StoreRuntimeError::from)
                .map_err(NodeSceneEditPlanError::from)
        },
    )
    .map_err(map_plan)?;
    let profile = retain_edited_profile(storage, pending.input, profile)?;
    Ok(SelectedSceneChanges { geometry, profile })
}

pub(super) fn construct_space_edit<O, PP, U, D>(
    storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
    pending: &BoundSpaceEdit<'_, O, D>,
) -> Result<SceneTableChanges, GeometryEditBuildError<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    let mut changes = SceneTableChanges::default();
    let plan = &pending.space;
    let nodes = plan.nodes();
    if nodes.changes_storage() {
        changes.nodes = Some(
            storage
                .build_inline(nodes.capacities(), nodes.name_bytes() as u64, |control| {
                    nodes.materialize(control).map_err(map_storage_build)
                })
                .map_err(StoreOutputStorageBuildError::into_runtime)?,
        );
    }
    changes.geometry = plan.geometry().retain(storage)?;
    let space = &pending.input.tables.spatial.space;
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
                .build_inline(spatial.capacities(), 0, |control| {
                    spatial.materialize(control).map_err(map_storage_build)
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
                    |control| appearance.materialize(control).map_err(map_storage_build),
                )
                .map_err(StoreOutputStorageBuildError::into_runtime)?,
        );
    }
    if plan.deformation().changes_storage() {
        let deformation = plan.deformation();
        changes.deformation = Some(
            storage
                .build_inline(
                    deformation.capacities().map_err(StoreRuntimeError::Plan)?,
                    deformation.name_bytes() as u64,
                    |control| deformation.materialize(control).map_err(map_storage_build),
                )
                .map_err(StoreOutputStorageBuildError::into_runtime)?,
        );
    }
    if plan.animation().changes_storage() {
        let animation = plan.animation();
        changes.animation = Some(
            storage
                .build_inline(
                    animation.capacities().map_err(StoreRuntimeError::Plan)?,
                    animation.name_bytes() as u64,
                    |control| animation.materialize(control).map_err(map_storage_build),
                )
                .map_err(StoreOutputStorageBuildError::into_runtime)?,
        );
    }
    let profile = retain_edited_profile(storage, pending.input, pending.profile)?;
    changes.profile_state = profile.state;
    changes.profile_metadata = profile.metadata;
    Ok(changes)
}
