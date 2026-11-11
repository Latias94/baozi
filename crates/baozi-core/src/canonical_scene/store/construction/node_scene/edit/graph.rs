use baozi_operation::__retained_store_integration::authority::{
    StoreOutputExecution, StoreOutputStorageBuildError,
};
use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError};

use super::super::geometry::map_storage_build;
use super::plan::{BoundPendingNodeSceneEdit, NodeSceneEditProgram};
use super::profile::retain_edited_profile;
use crate::canonical_scene::store::typed_storage::SceneTables;

pub(super) fn try_rewrite_node_scene<'scene, O, PP, U>(
    execution: &mut StoreOutputExecution<'_, O, PP, U>,
    pending: &BoundPendingNodeSceneEdit<'scene>,
) -> Result<SceneTables, StoreRuntimeError>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
{
    let (nodes, geometry) = match &pending.program {
        NodeSceneEditProgram::SelectedGeometry(plan) => {
            let nodes = execution.try_share_storage(&pending.input.tables.nodes)?;
            let geometry = execution
                .try_retain_storage(
                    plan.capacities(),
                    plan.work(),
                    plan.name_bytes() as u64,
                    |control| plan.materialize(control).map_err(map_storage_build),
                )
                .map_err(StoreOutputStorageBuildError::into_runtime)?;
            (nodes, geometry)
        }
        NodeSceneEditProgram::ConvertSpace(plan) => {
            let conversion = plan.conversion();
            let nodes = plan.nodes();
            let geometry = plan.geometry();
            let nodes = if conversion.changes_coordinates() {
                execution
                    .try_retain_storage(
                        nodes.capacities(),
                        nodes.work(),
                        nodes.name_bytes() as u64,
                        |control| nodes.materialize(control).map_err(map_storage_build),
                    )
                    .map_err(StoreOutputStorageBuildError::into_runtime)?
            } else {
                execution.try_share_storage(&pending.input.tables.nodes)?
            };
            let geometry = if conversion.is_identity() {
                execution.try_share_storage(&pending.input.tables.geometry)?
            } else {
                execution
                    .try_retain_storage(
                        geometry.capacities(),
                        geometry.work(),
                        geometry.name_bytes() as u64,
                        |control| geometry.materialize(control).map_err(map_storage_build),
                    )
                    .map_err(StoreOutputStorageBuildError::into_runtime)?
            };
            (nodes, geometry)
        }
    };
    let spatial = if let NodeSceneEditProgram::ConvertSpace(plan) = &pending.program {
        let spatial = plan.spatial();
        execution
            .try_retain_storage(spatial.capacities(), spatial.work(), 0, |control| {
                spatial.materialize(control).map_err(map_storage_build)
            })
            .map_err(StoreOutputStorageBuildError::into_runtime)?
    } else {
        execution.try_share_storage(&pending.input.tables.spatial)?
    };
    let appearance_rows = if let NodeSceneEditProgram::ConvertSpace(plan) = &pending.program
        && plan.appearance().changes_storage()
    {
        let appearance = plan.appearance();
        execution
            .try_retain_storage(
                appearance.capacities().map_err(StoreRuntimeError::Plan)?,
                appearance.work(),
                appearance.name_bytes() as u64,
                |control| appearance.materialize(control).map_err(map_storage_build),
            )
            .map_err(StoreOutputStorageBuildError::into_runtime)?
    } else {
        execution.try_share_storage(&pending.input.tables.appearance.rows)?
    };
    let appearance = crate::canonical_scene::store::typed_storage::appearance::AppearanceStorage {
        rows: appearance_rows,
        payloads: execution.try_share_storage(&pending.input.tables.appearance.payloads)?,
    };
    let deformation = if let NodeSceneEditProgram::ConvertSpace(plan) = &pending.program
        && plan.deformation().changes_storage()
    {
        let deformation = plan.deformation();
        execution
            .try_retain_storage(
                deformation.capacities().map_err(StoreRuntimeError::Plan)?,
                deformation.work(),
                deformation.name_bytes() as u64,
                |control| deformation.materialize(control).map_err(map_storage_build),
            )
            .map_err(StoreOutputStorageBuildError::into_runtime)?
    } else {
        execution.try_share_storage(&pending.input.tables.deformation)?
    };
    let animation = if let NodeSceneEditProgram::ConvertSpace(plan) = &pending.program
        && plan.animation().changes_storage()
    {
        let animation = plan.animation();
        execution
            .try_retain_storage(
                animation.capacities().map_err(StoreRuntimeError::Plan)?,
                animation.work(),
                animation.name_bytes() as u64,
                |control| animation.materialize(control).map_err(map_storage_build),
            )
            .map_err(StoreOutputStorageBuildError::into_runtime)?
    } else {
        execution.try_share_storage(&pending.input.tables.animation)?
    };
    let profile = retain_edited_profile(
        execution,
        pending.input,
        pending.counts.profile,
        &pending.operation,
    )?;
    Ok(SceneTables {
        nodes,
        spatial,
        geometry,
        deformation,
        animation,
        appearance,
        profile,
    })
}
