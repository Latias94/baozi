//! Edit summaries and owned topology correspondence.

use std::{fmt::Debug, ops::Range};

use baozi_operation::__retained_store_integration::authority::{
    StoreActionExecution, StoreBuiltOutput,
};
use baozi_operation::{
    CapacityPlan, OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError,
};

use crate::identity::{PrimitiveId, SceneGenerationId};
use crate::space_conversion::TargetSpace;

use super::SceneEditRejection;
use super::selected::GeometryFieldEffects;
use crate::canonical_scene::store::construction::node_scene::SceneStorage;
use crate::canonical_scene::store::typed_storage::SelectedSceneChanges;
use crate::canonical_scene::store::typed_storage::edit::selected::GeometrySelectionPlan;

#[derive(Clone, Copy)]
pub(super) struct SelectionFacts {
    pub(super) selected_count: usize,
    pub(super) field_effects: GeometryFieldEffects,
    pub(super) reconstruction_work_items: u64,
    pub(super) reconstructed_primitive_count: u32,
    pub(super) removed_metadata: u32,
}

impl SelectionFacts {
    pub(super) fn from_changes<O: OperationOwner, D: Copy>(
        input: &SceneStorage,
        plan: &GeometrySelectionPlan<'_, '_, O, D>,
        output: &SelectedSceneChanges,
        reconstruction_work_items: u64,
    ) -> Option<Self> {
        Some(Self {
            selected_count: plan.len(),
            field_effects: plan.field_effects(),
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

pub(super) struct TopologyRemapRow {
    pub(super) input_target: PrimitiveId,
    pub(super) vertex_count: u32,
    pub(super) source_corner_count: u32,
    pub(super) preserves_source_fields: bool,
    pub(super) corner_range: Range<usize>,
    pub(super) face_range: Range<usize>,
}

#[derive(Default)]
pub(super) struct SelectionRemaps {
    pub(super) rows: Vec<TopologyRemapRow>,
    pub(super) corners: Vec<u32>,
    pub(super) faces: Vec<u32>,
}

pub(super) struct SelectionEvidenceDraft {
    pub(super) input_generation: SceneGenerationId,
    pub(super) facts: SelectionFacts,
    pub(super) remaps: Option<StoreBuiltOutput<SelectionRemaps>>,
}

pub(super) struct SpaceConversionEvidenceDraft {
    pub(super) input_generation: SceneGenerationId,
    pub(super) facts: SpaceConversionFacts,
}

pub(super) fn build_selection_remaps<O, PP, U, D>(
    execution: &mut StoreActionExecution<'_, O, PP, U, D>,
    plan: &GeometrySelectionPlan<'_, '_, O, D>,
    dimension: usize,
) -> Result<StoreBuiltOutput<SelectionRemaps>, SceneEditRejection<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    let (remap_count, corner_count, face_count) = plan.remap_counts();
    let capacities = [
        CapacityPlan::for_type::<TopologyRemapRow>(0, 0, remap_count),
        CapacityPlan::for_type::<u32>(0, 0, corner_count),
        CapacityPlan::for_type::<u32>(0, 0, face_count),
    ]
    .map(|plan| plan.map_err(|cause| StoreRuntimeError::Plan(cause.into())));
    let [rows, corners, faces] = capacities;
    let capacities = [rows?, corners?, faces?];
    let bytes = capacities
        .iter()
        .try_fold(0_u64, |total, plan| {
            total
                .checked_add(plan.envelope_delta_bytes()?)
                .ok_or(baozi_operation::CapacityPlanError::CapacityOverflow)
        })
        .map_err(|cause| StoreRuntimeError::Plan(cause.into()))?;
    let mut reservation = execution.reserve_retained(dimension, bytes)?;
    let mut buffers = SelectionRemaps::default();
    let result: Result<(), StoreRuntimeError<D>> = (|| {
        buffers
            .rows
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
                buffers.rows.capacity(),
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
            let edit = plan.replacement(index).expect("checked selection index");
            if edit.origins.is_some() {
                execution.checkpoint()?;
            }
            execution.begin_action(1)?;
            let Some(origins) = edit.origins else {
                execution.complete_action()?;
                continue;
            };
            let mapping = plan.mapping(index);
            let primitive = &plan.source_geometry().primitives()[mapping.row];
            let corner_start = buffers.corners.len();
            let face_start = buffers.faces.len();
            buffers.rows.push(TopologyRemapRow {
                input_target: edit.target,
                vertex_count: primitive.vertex_count,
                source_corner_count: primitive.corner_count,
                preserves_source_fields: !(mapping.generated_normal && mapping.normal.is_some()
                    || (mapping.generated_tangent || edit.remove_tangents)
                        && mapping.tangent.is_some()),
                corner_range: corner_start..corner_start + origins.triangles.len() * 3,
                face_range: face_start..face_start + origins.face_offsets.len(),
            });
            execution.complete_action()?;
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
        Ok(())
    })();
    if let Err(cause) = result {
        reservation.release_storage(buffers);
        return Err(cause.into());
    }
    Ok(reservation.bind_output_storage(buffers))
}
