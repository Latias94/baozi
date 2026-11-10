#![allow(
    clippy::result_large_err,
    reason = "validation propagates the original operation cause without a failure-path allocation"
)]

use baozi_operation::StoreWorkError;

use crate::identity::SceneGenerationId;

mod profile;
#[cfg(test)]
mod tests;

use super::super::construction::node_scene::SceneEvidenceCounts;
use super::super::construction::node_scene::{
    NodeSceneCentralValidationPlan, NodeSceneMeteredValidationScratch,
};
use super::super::typed_storage::SceneTables;
use super::super::typed_storage::validation::TypedStorageValidationControl;
pub(in crate::canonical_scene::store) use profile::{ProfileMeteredCounts, ProfileMeteredScratch};
pub(in crate::canonical_scene::store) struct NodeSceneValidationScratch;
impl NodeSceneValidationScratch {
    pub(in crate::canonical_scene::store) fn required_camera_placement_counts(
        counts: SceneEvidenceCounts,
    ) -> Option<usize> {
        usize::try_from(counts.camera_count).ok()
    }
    pub(in crate::canonical_scene::store) fn required_light_placement_counts(
        counts: SceneEvidenceCounts,
    ) -> Option<usize> {
        usize::try_from(counts.light_count).ok()
    }
}

/// Immutable semantic authority minted only by central node-scene validation.
/// Publication binds its generation before any semantic reader can use it.
#[derive(Clone, Copy)]
pub(in crate::canonical_scene::store) struct NodeSceneValidationProof {
    generation: Option<SceneGenerationId>,
    profile: ProfileMeteredCounts,
    maximum_provenance_depth: u32,
    source_node_count: usize,
    source_root_count: usize,
    source_edge_count: usize,
    central_validation_plan: NodeSceneCentralValidationPlan,
    counts: SceneEvidenceCounts,
}

impl NodeSceneValidationProof {
    /// Binds the validated candidate to the generation reserved for its final handoff.
    pub(in crate::canonical_scene::store) fn bind_generation(
        mut self,
        generation: SceneGenerationId,
    ) -> Self {
        self.generation = Some(generation);
        self
    }

    pub(in crate::canonical_scene::store) const fn generation(&self) -> Option<SceneGenerationId> {
        self.generation
    }

    pub(in crate::canonical_scene::store) const fn profile_counts(&self) -> ProfileMeteredCounts {
        self.profile
    }

    pub(in crate::canonical_scene::store) const fn profile_maximum_provenance_depth(&self) -> u32 {
        self.maximum_provenance_depth
    }

    pub(in crate::canonical_scene::store) const fn source_node_count(&self) -> usize {
        self.source_node_count
    }

    pub(in crate::canonical_scene::store) const fn source_root_count(&self) -> usize {
        self.source_root_count
    }

    pub(in crate::canonical_scene::store) const fn source_edge_count(&self) -> usize {
        self.source_edge_count
    }

    pub(in crate::canonical_scene::store) const fn counts(&self) -> SceneEvidenceCounts {
        self.counts
    }

    pub(in crate::canonical_scene::store) const fn central_validation_plan(
        &self,
    ) -> NodeSceneCentralValidationPlan {
        self.central_validation_plan
    }

    pub(in crate::canonical_scene::store) fn material_count(&self) -> usize {
        count_as_usize(self.counts.material_count)
    }

    pub(in crate::canonical_scene::store) fn camera_count(&self) -> usize {
        count_as_usize(self.counts.camera_count)
    }

    pub(in crate::canonical_scene::store) fn light_count(&self) -> usize {
        count_as_usize(self.counts.light_count)
    }

    pub(in crate::canonical_scene::store) fn image_count(&self) -> usize {
        count_as_usize(self.counts.image_count)
    }

    pub(in crate::canonical_scene::store) fn sampler_count(&self) -> usize {
        count_as_usize(self.counts.sampler_count)
    }

    pub(in crate::canonical_scene::store) fn texture_count(&self) -> usize {
        count_as_usize(self.counts.texture_count)
    }

    pub(in crate::canonical_scene::store) fn material_binding_count(&self) -> usize {
        count_as_usize(self.counts.material_binding_count)
    }

    pub(in crate::canonical_scene::store) fn logical_mesh_count(&self) -> usize {
        count_as_usize(self.counts.logical_mesh_count)
    }

    pub(in crate::canonical_scene::store) fn primitive_count(&self) -> usize {
        count_as_usize(self.counts.primitive_count)
    }

    pub(in crate::canonical_scene::store) fn attribute_count(&self) -> usize {
        count_as_usize(self.counts.attribute_count)
    }

    pub(in crate::canonical_scene::store) fn mesh_instance_count(&self) -> usize {
        count_as_usize(self.counts.mesh_instance_count)
    }

    pub(in crate::canonical_scene::store) fn skin_count(&self) -> usize {
        count_as_usize(self.counts.skin_count)
    }

    pub(in crate::canonical_scene::store) fn logical_morph_count(&self) -> usize {
        count_as_usize(self.counts.logical_morph_count)
    }

    pub(in crate::canonical_scene::store) fn morph_definition_count(&self) -> usize {
        count_as_usize(self.counts.morph_definition_count)
    }

    pub(in crate::canonical_scene::store) fn primitive_deformation_count(&self) -> usize {
        count_as_usize(self.counts.primitive_deformation_count)
    }

    pub(in crate::canonical_scene::store) fn morph_target_count(&self) -> usize {
        count_as_usize(self.counts.morph_target_count)
    }

    pub(in crate::canonical_scene::store) fn morph_delta_count(&self) -> usize {
        count_as_usize(self.counts.morph_delta_count)
    }

    pub(in crate::canonical_scene::store) fn animation_clip_count(&self) -> usize {
        count_as_usize(self.counts.animation_clip_count)
    }

    pub(in crate::canonical_scene::store) fn animation_channel_count(&self) -> usize {
        count_as_usize(self.counts.animation_channel_count)
    }

    #[cfg(test)]
    pub(in crate::canonical_scene::store) fn install_layout_fault_for_test(
        &mut self,
        source_node_count: usize,
        source_root_count: usize,
    ) -> bool {
        let Some(source_edge_count) = source_node_count.checked_sub(source_root_count) else {
            return false;
        };
        self.source_node_count = source_node_count;
        self.source_root_count = source_root_count;
        self.source_edge_count = source_edge_count;
        true
    }
}

struct NodeMeteredStructure {
    source_node_count: usize,
    source_root_count: usize,
    source_edge_count: usize,
}

fn validate_node_structure_metered<C>(
    control: &mut C,
    counts: SceneEvidenceCounts,
    expected_source_roots: usize,
    tables: &SceneTables,
    scratch: &mut NodeSceneMeteredValidationScratch<'_>,
) -> Result<Option<NodeMeteredStructure>, StoreWorkError>
where
    C: TypedStorageValidationControl<Error = StoreWorkError>,
{
    if scratch.camera_placement_counts.len() != counts.camera_count as usize
        || scratch.light_placement_counts.len() != counts.light_count as usize
    {
        return Ok(None);
    }
    let nodes = tables.nodes.as_ref();
    if !nodes.validate(
        control,
        counts.node_count as usize,
        expected_source_roots,
        nodes.names.len(),
        scratch.camera_placement_counts,
        scratch.light_placement_counts,
    )? {
        return Ok(None);
    }
    let Some(source_node_count) = (counts.node_count as usize).checked_sub(1) else {
        return Ok(None);
    };
    let Some(source_edge_count) = source_node_count.checked_sub(expected_source_roots) else {
        return Ok(None);
    };
    Ok(Some(NodeMeteredStructure {
        source_node_count,
        source_root_count: expected_source_roots,
        source_edge_count,
    }))
}

/// Validates the actual retained tables against one sealed construction or edit plan.
/// The source-root count comes from that plan; a successful proof remains unbound.
pub(in crate::canonical_scene::store) fn validate_scene_tables_metered<C>(
    control: &mut C,
    expected_counts: SceneEvidenceCounts,
    expected_source_roots: usize,
    tables: &SceneTables,
    validation_plan: NodeSceneCentralValidationPlan,
    scratch: &mut NodeSceneMeteredValidationScratch<'_>,
) -> Result<Option<NodeSceneValidationProof>, StoreWorkError>
where
    C: TypedStorageValidationControl<Error = StoreWorkError>,
{
    if !tables.spatial.as_ref().validate(
        control,
        expected_counts.camera_count as usize,
        expected_counts.light_count as usize,
    )? {
        return Ok(None);
    }
    let Some(node) = validate_node_structure_metered(
        control,
        expected_counts,
        expected_source_roots,
        tables,
        scratch,
    )?
    else {
        return Ok(None);
    };
    let scratch_plan = validation_plan.scratch_plan();
    let appearance_counts = scratch_plan.appearance_counts();
    if !tables.appearance.rows.as_ref().validate(
        tables.appearance.payloads.as_ref(),
        control,
        appearance_counts,
    )? {
        return Ok(None);
    }

    let geometry = tables.geometry.as_ref();
    if !geometry.validate(
        control,
        [
            expected_counts.logical_mesh_count as usize,
            expected_counts.primitive_count as usize,
            expected_counts.attribute_count as usize,
            expected_counts.mesh_instance_count as usize,
        ],
        expected_counts.node_count as usize,
        expected_counts.material_count as usize,
    )? {
        return Ok(None);
    }
    let deformation_counts = scratch_plan.deformation_counts();
    let Some(deformation) = tables.deformation.as_ref().validate(
        control,
        deformation_counts,
        tables.nodes.as_ref(),
        geometry,
        &mut scratch.deformation,
    )?
    else {
        return Ok(None);
    };
    if deformation.maximum_uniqueness_count
        > scratch_plan.deformation_requirements().uniqueness_marks
    {
        return Ok(None);
    }

    let animation_counts = scratch_plan.animation_counts();
    if !tables.animation.as_ref().validate(
        control,
        animation_counts,
        tables.nodes.as_ref(),
        geometry,
        tables.deformation.as_ref(),
        &mut scratch.animation,
    )? {
        return Ok(None);
    }

    let profile_counts = scratch_plan.profile_counts();
    let Some(profile_owners) = expected_counts.profile_owner_layout() else {
        return Ok(None);
    };
    let Some(profile) = tables.profile.validate(
        control,
        profile_counts,
        profile_owners,
        scratch_plan.profile_maximum_depth(),
        &mut scratch.profile,
    )?
    else {
        return Ok(None);
    };
    for (actual, expected) in [
        (appearance_counts.image_count, expected_counts.image_count),
        (
            appearance_counts.sampler_count,
            expected_counts.sampler_count,
        ),
        (
            appearance_counts.texture_count,
            expected_counts.texture_count,
        ),
        (
            appearance_counts.material_count,
            expected_counts.material_count,
        ),
        (
            appearance_counts.binding_count,
            expected_counts.material_binding_count,
        ),
        (deformation_counts.skin_count, expected_counts.skin_count),
        (
            deformation_counts.logical_morph_count,
            expected_counts.logical_morph_count,
        ),
        (
            deformation_counts.morph_definition_count,
            expected_counts.morph_definition_count,
        ),
        (
            deformation_counts.primitive_count,
            expected_counts.primitive_deformation_count,
        ),
        (
            deformation_counts.morph_target_count,
            expected_counts.morph_target_count,
        ),
        (
            deformation_counts.morph_delta_count,
            expected_counts.morph_delta_count,
        ),
        (
            deformation_counts.mesh_instance_count,
            expected_counts.mesh_instance_count,
        ),
        (
            animation_counts.clip_count,
            expected_counts.animation_clip_count,
        ),
        (
            animation_counts.channel_count,
            expected_counts.animation_channel_count,
        ),
        (
            profile_counts.segment_count,
            expected_counts.profile_segment_count,
        ),
        (
            profile_counts.resource_count,
            expected_counts.profile_resource_count,
        ),
        (
            profile_counts.source_count,
            expected_counts.profile_source_count,
        ),
        (
            profile_counts.provenance_count,
            expected_counts.profile_provenance_count,
        ),
        (
            profile_counts.operation_count,
            expected_counts.profile_operation_count,
        ),
        (
            profile_counts.parent_count,
            expected_counts.profile_parent_count,
        ),
        (
            profile_counts.owner_count,
            expected_counts.profile_owner_count,
        ),
        (
            profile_counts.attachment_count,
            expected_counts.profile_attachment_count,
        ),
        (
            profile_counts.metadata_entry_count,
            expected_counts.profile_metadata_entry_count,
        ),
    ] {
        if actual != expected {
            return Ok(None);
        }
    }
    Ok(Some(NodeSceneValidationProof {
        generation: None,
        profile: profile_counts,
        maximum_provenance_depth: profile.maximum_provenance_depth,
        source_node_count: node.source_node_count,
        source_root_count: node.source_root_count,
        source_edge_count: node.source_edge_count,
        central_validation_plan: validation_plan,
        counts: expected_counts,
    }))
}

fn count_as_usize(count: u32) -> usize {
    count as usize
}
