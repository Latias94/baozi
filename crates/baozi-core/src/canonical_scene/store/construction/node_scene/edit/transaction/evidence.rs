//! Edit summaries and owned topology correspondence.

use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::{
    StoreOutputStorage, StoreOutputStorageBuildError,
};
use baozi_operation::{
    CapacityPlan, OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError,
};

use crate::identity::SceneGenerationId;
use crate::space_conversion::TargetSpace;

use super::selected::GeometryFieldEffects;
use crate::canonical_scene::store::construction::node_scene::SceneStorage;
use crate::canonical_scene::store::construction::node_scene::geometry::map_storage_build;
use crate::canonical_scene::store::typed_storage::SelectedSceneChanges;
use crate::canonical_scene::store::typed_storage::build::{allocate, finish, push};
use crate::canonical_scene::store::typed_storage::edit::selected::GeometrySelectionPlan;

#[derive(Clone, Copy)]
pub(super) struct SelectionFacts {
    pub(super) field_effects: GeometryFieldEffects,
    pub(super) reconstruction_work_items: u64,
    pub(super) reconstructed_primitive_count: u32,
    pub(super) removed_metadata: u32,
}

impl SelectionFacts {
    pub(super) fn from_changes(
        input: &SceneStorage,
        plan: &GeometrySelectionPlan<'_>,
        output: &SelectedSceneChanges,
        reconstruction_work_items: u64,
    ) -> Option<Self> {
        let source_metadata = input.tables.profile.state.metadata_entries.len();
        let output_metadata = output
            .profile
            .as_ref()
            .map_or(source_metadata, |profile| profile.metadata_entries.len());
        Some(Self {
            field_effects: plan.field_effects(),
            reconstruction_work_items,
            reconstructed_primitive_count: u32::try_from(plan.reconstructed_primitive_count())
                .ok()?,
            removed_metadata: u32::try_from(source_metadata.checked_sub(output_metadata)?).ok()?,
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
    pub(super) logical_mesh_index: u32,
    pub(super) primitive_index: u32,
    pub(super) vertex_count: u32,
    pub(super) source_corner_count: u32,
    pub(super) preserves_source_fields: bool,
    pub(super) triangles: Vec<[u32; 3]>,
    pub(super) face_offsets: Vec<u32>,
}

pub(super) struct SelectionEvidenceDraft {
    pub(super) input_generation: SceneGenerationId,
    pub(super) facts: SelectionFacts,
    pub(super) remaps: Vec<TopologyRemapRow>,
}

pub(super) struct SpaceConversionEvidenceDraft {
    pub(super) input_generation: SceneGenerationId,
    pub(super) facts: SpaceConversionFacts,
}

pub(super) fn build_selection_remaps<O, PP, U, D>(
    storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
    plan: &mut GeometrySelectionPlan<'_>,
) -> Result<Vec<TopologyRemapRow>, StoreRuntimeError<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    let remap_count = plan.remap_count();
    if remap_count == 0 {
        return Ok(Vec::new());
    }
    let capacity = CapacityPlan::for_type::<TopologyRemapRow>(0, 0, remap_count)
        .map_err(|cause| StoreRuntimeError::Plan(cause.into()))?;
    storage
        .build_inline([capacity], 0, |storage| {
            let mut rows = allocate(capacity).map_err(map_storage_build)?;
            let primitives = plan.source_geometry().primitives();
            for index in 0..plan.len() {
                let mapping = plan.mapping(index);
                let edit = plan.replacement_mut(index);
                if edit.origins.is_some() {
                    storage
                        .execution()
                        .checkpoint()
                        .map_err(StoreRuntimeError::from)?;
                }
                let remap = storage
                    .execution()
                    .run_unit(|| {
                        let origins = edit.origins.take()?;
                        let primitive = &primitives[mapping.row];
                        let preserves_source_fields = !(mapping.generated_normal
                            && mapping.normal.is_some()
                            || (mapping.generated_tangent || edit.remove_tangents)
                                && mapping.tangent.is_some());
                        Some((
                            origins,
                            edit.target,
                            primitive.vertex_count,
                            primitive.corner_count,
                            preserves_source_fields,
                        ))
                    })
                    .map_err(StoreRuntimeError::from)?;
                let Some((
                    origins,
                    input_target,
                    vertex_count,
                    source_corner_count,
                    preserves_source_fields,
                )) = remap
                else {
                    continue;
                };
                let triangles = storage.adopt_scratch_vec(origins.triangles)?;
                let face_offsets = storage.adopt_scratch_vec(origins.face_offsets)?;
                storage
                    .execution()
                    .checkpoint()
                    .map_err(StoreRuntimeError::from)?;
                let row = TopologyRemapRow {
                    logical_mesh_index: input_target.logical_mesh().index(),
                    primitive_index: input_target.local(),
                    vertex_count,
                    source_corner_count,
                    preserves_source_fields,
                    triangles,
                    face_offsets,
                };
                push(&mut rows, capacity, row, storage.execution()).map_err(map_storage_build)?;
            }
            storage
                .execution()
                .checkpoint()
                .map_err(StoreRuntimeError::from)?;
            // The transferred backing is already charged to this root.
            let bytes = finish(&rows, capacity).map_err(map_storage_build)?;
            Ok((rows, bytes))
        })
        .map_err(StoreOutputStorageBuildError::into_runtime)
}
