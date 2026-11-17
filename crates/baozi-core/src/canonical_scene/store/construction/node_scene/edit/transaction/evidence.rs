//! Concrete facts and admitted buffers copied from the source-bound selection plan.

use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::{
    StoreActionExecution, StoreBuiltOutput,
};
use baozi_operation::{
    CapacityPlan, OperationOwner, ProgressPhase, ProgressUnit, StorePlanError, StoreRuntimeError,
};

use crate::identity::SceneGenerationId;
use crate::space_conversion::TargetSpace;

use super::SceneEditRejection;
use super::selected::SceneGeometryTargetRow;
use crate::canonical_scene::store::construction::node_scene::SceneStorage;
use crate::canonical_scene::store::typed_storage::SelectedSceneChanges;
use crate::canonical_scene::store::typed_storage::edit::selected::GeometrySelectionPlan;

#[derive(Clone, Copy)]
pub(super) struct SelectionFacts {
    pub(super) reconstruction_work_items: u64,
    pub(super) reconstructed_primitive_count: u32,
    pub(super) removed_metadata: u32,
}

impl SelectionFacts {
    pub(super) fn from_changes(
        input: &SceneStorage,
        plan: GeometrySelectionPlan<'_>,
        output: &SelectedSceneChanges,
        reconstruction_work_items: u64,
    ) -> Option<Self> {
        Some(Self {
            reconstruction_work_items,
            reconstructed_primitive_count: u32::try_from(plan.reconstructed_primitive_count())
                .ok()?,
            removed_metadata: u32::try_from(
                input
                    .tables
                    .profile
                    .state
                    .metadata_entries
                    .len()
                    .checked_sub(
                        output
                            .profile
                            .state
                            .as_ref()
                            .map(|state| state.metadata_entries.len())
                            .unwrap_or_else(|| input.tables.profile.state.metadata_entries.len()),
                    )?,
            )
            .ok()?,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct SpaceConversionFacts {
    pub(super) source: TargetSpace,
    pub(super) target: TargetSpace,
    pub(super) assumed_mask: u8,
    pub(super) reverse_winding: bool,
}

impl SpaceConversionFacts {
    pub(super) fn from_resolved(resolved: super::ResolvedSceneSpaceConversion<'_>) -> Self {
        Self {
            source: resolved.source(),
            target: resolved.target(),
            assumed_mask: resolved.assumed_fields_mask(),
            reverse_winding: resolved.reverses_winding(),
        }
    }
}

pub(super) struct SelectionEvidenceBuffers {
    pub(super) targets: Vec<SceneGeometryTargetRow>,
    pub(super) corners: Vec<u32>,
    pub(super) faces: Vec<u32>,
}

/// Independently admitted until completion; the accepted handoff publishes ordinary buffers.
pub(super) struct SelectionEvidenceDraft {
    pub(super) input_generation: SceneGenerationId,
    pub(super) facts: SelectionFacts,
    pub(super) buffers: StoreBuiltOutput<SelectionEvidenceBuffers>,
}

pub(super) struct SpaceConversionEvidenceDraft {
    pub(super) input_generation: SceneGenerationId,
    pub(super) facts: SpaceConversionFacts,
}

pub(super) fn build_selection_evidence<O, PP, U, D>(
    execution: &mut StoreActionExecution<'_, O, PP, U, D>,
    plan: GeometrySelectionPlan<'_>,
    facts: SelectionFacts,
    input_generation: SceneGenerationId,
    dimension: usize,
) -> Result<SelectionEvidenceDraft, SceneEditRejection<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    let (corner_count, face_count) = super::selected::evidence_counts(plan)
        .ok_or(StorePlanError::SizeOverflow)
        .map_err(StoreRuntimeError::Plan)?;
    let capacities = [
        CapacityPlan::for_type::<SceneGeometryTargetRow>(0, 0, plan.len()),
        CapacityPlan::for_type::<u32>(0, 0, corner_count),
        CapacityPlan::for_type::<u32>(0, 0, face_count),
    ]
    .map(|plan| plan.map_err(|cause| StoreRuntimeError::Plan(cause.into())));
    let [targets, corners, faces] = capacities;
    let capacities = [targets?, corners?, faces?];
    let bytes = capacities
        .iter()
        .try_fold(0_u64, |total, plan| {
            total
                .checked_add(plan.envelope_delta_bytes()?)
                .ok_or(baozi_operation::CapacityPlanError::CapacityOverflow)
        })
        .map_err(|cause| StoreRuntimeError::Plan(cause.into()))?;
    let mut reservation = execution.reserve_retained(dimension, bytes)?;
    let mut buffers = SelectionEvidenceBuffers {
        targets: Vec::new(),
        corners: Vec::new(),
        faces: Vec::new(),
    };
    let result = (|| {
        buffers
            .targets
            .try_reserve_exact(capacities[0].allocator_additional())
            .map_err(|_| StoreRuntimeError::AllocationFailed)?;
        buffers
            .corners
            .try_reserve_exact(capacities[1].allocator_additional())
            .map_err(|_| StoreRuntimeError::AllocationFailed)?;
        buffers
            .faces
            .try_reserve_exact(capacities[2].allocator_additional())
            .map_err(|_| StoreRuntimeError::AllocationFailed)?;
        let actual = capacities
            .into_iter()
            .zip([
                buffers.targets.capacity(),
                buffers.corners.capacity(),
                buffers.faces.capacity(),
            ])
            .try_fold(0_u64, |total, (plan, capacity)| {
                total
                    .checked_add(plan.finish(0, capacity)?)
                    .ok_or(baozi_operation::CapacityPlanError::CapacityOverflow)
            })
            .map_err(|cause| StoreRuntimeError::Plan(cause.into()))?;
        execution.resize(&mut reservation, actual)?;
        for index in 0..plan.len() {
            let edit = plan
                .replacement(index)
                .ok_or(StoreRuntimeError::ConstructionInvariantUnverified)?;
            execution.checkpoint()?;
            execution.begin_action(1)?;
            let row = super::selected::target_row(plan, index)
                .ok_or(StoreRuntimeError::ConstructionInvariantUnverified)?;
            if row.input_target.generation() != input_generation
                || row.corner_range.as_ref().is_some_and(|range| {
                    range.start != buffers.corners.len() || range.end > corner_count
                })
                || row.face_range.as_ref().is_some_and(|range| {
                    range.start != buffers.faces.len() || range.end > face_count
                })
            {
                return Err(StoreRuntimeError::ConstructionInvariantUnverified);
            }
            buffers.targets.push(row);
            execution.complete_action()?;
            if let Some(origins) = edit.origins {
                for triangle in origins.triangles {
                    for &corner in triangle {
                        execution.begin_action(1)?;
                        buffers.corners.push(corner);
                        execution.complete_action()?;
                    }
                }
                for &offset in origins.face_offsets {
                    execution.begin_action(1)?;
                    buffers.faces.push(offset);
                    execution.complete_action()?;
                }
            }
        }
        if buffers.targets.len() != capacities[0].desired_capacity()
            || buffers.corners.len() != corner_count
            || buffers.faces.len() != face_count
        {
            return Err(StoreRuntimeError::ConstructionInvariantUnverified);
        }
        Ok(())
    })();
    if let Err(cause) = result {
        reservation.release_storage(buffers);
        return Err(cause.into());
    }
    Ok(SelectionEvidenceDraft {
        input_generation,
        facts,
        buffers: reservation.bind_output_storage(buffers),
    })
}
