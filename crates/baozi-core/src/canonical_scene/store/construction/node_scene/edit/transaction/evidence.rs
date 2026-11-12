//! Concrete facts and admitted buffers copied from the source-bound selection plan.

use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::{
    RetainedStorage, StoreActionExecution,
};
use baozi_operation::{
    CapacityPlan, OperationOwner, ProgressPhase, ProgressUnit, StorePlanError, StoreRuntimeError,
};

use crate::identity::SceneGenerationId;
use crate::space_conversion::TargetSpace;

use super::selected::SceneGeometryTargetRow;
use super::{EditStoragePlan, SceneEditRejection};

#[derive(Clone, Copy)]
pub(super) struct SelectionFacts {
    pub(super) reconstruction_work_items: u64,
    pub(super) reconstructed_primitive_count: u32,
    pub(super) removed_metadata: u32,
}

#[derive(Clone, Copy)]
pub(super) struct SpaceConversionFacts {
    pub(super) source: TargetSpace,
    pub(super) target: TargetSpace,
    pub(super) assumed_mask: u8,
    pub(super) reverse_winding: bool,
}

#[derive(Clone, Copy)]
pub(super) enum SceneEditFacts {
    Selection(SelectionFacts),
    SpaceConversion(SpaceConversionFacts),
}

impl SceneEditFacts {
    pub(super) fn space(resolved: super::ResolvedSceneSpaceConversion<'_>) -> Self {
        Self::SpaceConversion(SpaceConversionFacts {
            source: resolved.source(),
            target: resolved.target(),
            assumed_mask: resolved.assumed_fields_mask(),
            reverse_winding: resolved.reverses_winding(),
        })
    }
}

pub(super) struct SelectionEvidenceBuffers {
    pub(super) targets: Vec<SceneGeometryTargetRow>,
    pub(super) corners: Vec<u32>,
    pub(super) faces: Vec<u32>,
}

impl SelectionEvidenceBuffers {
    pub(super) fn retained_members(&self) -> u64 {
        u64::from(!self.targets.is_empty())
            + u64::from(!self.corners.is_empty())
            + u64::from(!self.faces.is_empty())
    }
}

/// Fully owned before completion; generation binding only moves these admitted owners.
pub(super) enum SceneEditEvidenceDraft {
    Selection {
        input_generation: SceneGenerationId,
        facts: SelectionFacts,
        buffers: RetainedStorage<SelectionEvidenceBuffers>,
    },
    SpaceConversion {
        input_generation: SceneGenerationId,
        facts: SpaceConversionFacts,
    },
}

pub(super) fn build_evidence<O, PP, U, P, D>(
    execution: &mut StoreActionExecution<'_, O, PP, U, P, D>,
    storage: EditStoragePlan<'_>,
    facts: SceneEditFacts,
    input_generation: SceneGenerationId,
    phase: P,
    dimension: D,
) -> Result<SceneEditEvidenceDraft, SceneEditRejection<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + Debug + Send + Sync + 'static,
    D: Copy + Ord + Debug + Send + Sync + 'static,
{
    match (storage, facts) {
        (EditStoragePlan::ConvertSpace(_), SceneEditFacts::SpaceConversion(facts)) => {
            Ok(SceneEditEvidenceDraft::SpaceConversion {
                input_generation,
                facts,
            })
        }
        (EditStoragePlan::Selection(plan), SceneEditFacts::Selection(facts)) => {
            let (corner_count, face_count) = super::selected::evidence_counts(plan)
                .ok_or(StorePlanError::SizeOverflow)
                .map_err(StoreRuntimeError::Plan)?;
            let capacities = [
                CapacityPlan::for_type::<SceneGeometryTargetRow>(0, 0, plan.edits().len()),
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
            let allocations = capacities
                .iter()
                .filter(|plan| plan.desired_capacity() != 0)
                .count() as u64;
            let mut reservation =
                execution.reserve_retained(phase, dimension, bytes, allocations)?;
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
                for (index, edit) in plan.edits().iter().enumerate() {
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
            Ok(SceneEditEvidenceDraft::Selection {
                input_generation,
                facts,
                buffers: reservation.bind_storage(buffers)?,
            })
        }
        _ => Err(SceneEditRejection::construction_invariant()),
    }
}
