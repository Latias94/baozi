use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::{
    StoreOutputExecution, StoreOutputStorageBuildError,
};
use baozi_operation::{
    OperationOwner, ProgressPhase, ProgressUnit, StorePlanError, StoreRuntimeError,
};

use super::super::geometry::map_storage_build;
use super::super::{NodeSceneCandidate, SceneEvidenceCounts};
use super::plan::{BoundPendingNodeSceneEdit, NodeSceneEditProgram};
use super::profile::retain_edited_profile;
use super::transaction::{SceneEditLimitUnit, SceneEditRejection};
use crate::SceneValidationLimits;
use crate::canonical_scene::store::typed_storage::SceneTables;
use crate::canonical_scene::store::typed_storage::profile::relations::profile_relation_work;
use crate::canonical_scene::store::validation::validate_scene_relations;

/// Closes the destination owned by the actual source-bound edit program.
pub(super) fn construct_scene_edit<O, PP, U, P, D>(
    execution: &mut StoreOutputExecution<'_, O, PP, U, P, D>,
    pending: &BoundPendingNodeSceneEdit<'_>,
    limits: SceneValidationLimits,
    work_started: u64,
) -> Result<NodeSceneCandidate, SceneEditRejection<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + Debug + Send + Sync + 'static,
    D: Copy + Ord + Debug + Send + Sync + 'static,
{
    if u64::from(pending.profile.maximum_depth) > limits.max_provenance_depth() {
        return Err(SceneEditRejection::Limit {
            resource: "provenance depth",
            unit: SceneEditLimitUnit::Depth,
            actual: u64::from(pending.profile.maximum_depth),
            maximum: limits.max_provenance_depth(),
        });
    }
    let tables = rewrite_tables(execution, pending)?;
    match &pending.program {
        NodeSceneEditProgram::SelectedGeometry(_) => {
            // The closed writer preserves mesh/material/instance columns and shares the other
            // domains. Its target checks own morph/base dependencies; new profile addresses and
            // owners must still close against the actual destination, including shifted attributes.
            let layout = SceneEvidenceCounts::from_tables(&tables)
                .and_then(SceneEvidenceCounts::profile_owner_layout)
                .ok_or_else(SceneEditRejection::construction_invariant)?;
            let work = execution
                .consumed_work()?
                .checked_sub(work_started)
                .ok_or_else(SceneEditRejection::construction_invariant)?
                .checked_add(
                    profile_relation_work(&tables.profile, layout)
                        .ok_or(StoreRuntimeError::Plan(StorePlanError::SizeOverflow))?,
                )
                .ok_or(StoreRuntimeError::Plan(StorePlanError::SizeOverflow))?;
            require_work::<D>(work, limits)?;
            let valid = tables
                .profile
                .validate_relations(execution, layout)
                .map_err(StoreRuntimeError::from)?
                .map_err(|_| SceneEditRejection::construction_invariant())?;
            if !valid {
                return Err(SceneEditRejection::construction_invariant());
            }
        }
        NodeSceneEditProgram::ConvertSpace(plan) => {
            let work = execution
                .consumed_work()?
                .checked_sub(work_started)
                .and_then(|work| work.checked_add(plan.correspondence_work()))
                .ok_or(super::SceneEditCompileError::SizeOverflow)?;
            require_work::<D>(work, limits)?;
            if !plan.validate_correspondence(&tables, execution)? {
                return Err(SceneEditRejection::construction_invariant());
            }
            let construction_work = execution
                .consumed_work()?
                .checked_sub(work_started)
                .ok_or_else(SceneEditRejection::construction_invariant)?;
            validate_scene_relations(execution, &tables, limits, construction_work)
                .map_err(super::transaction::map_relation_failure)?;
        }
    }
    Ok(NodeSceneCandidate::from_tables(tables))
}

fn require_work<D>(
    actual: u64,
    limits: SceneValidationLimits,
) -> Result<(), SceneEditRejection<D>> {
    if actual > limits.max_work() {
        return Err(SceneEditRejection::Limit {
            resource: "Scene work",
            unit: SceneEditLimitUnit::WorkActions,
            actual,
            maximum: limits.max_work(),
        });
    }
    Ok(())
}

fn rewrite_tables<'scene, O, PP, U, P, D>(
    execution: &mut StoreOutputExecution<'_, O, PP, U, P, D>,
    pending: &BoundPendingNodeSceneEdit<'scene>,
) -> Result<SceneTables, StoreRuntimeError<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + Debug + Send + Sync + 'static,
    D: Copy + Ord + Debug + Send + Sync + 'static,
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
        pending.profile,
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
