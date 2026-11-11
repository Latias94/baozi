use std::fmt;

use baozi_operation::__retained_store_integration::authority::{
    RetainedStoreReservation, SharedRetainedStorage, StoreOutputExecution,
    StoreOutputStorageBuildError,
};
use baozi_operation::{
    OperationOwner, ProgressPhase, ProgressUnit, StoreDimensionKey, StorePhaseKey, StorePlanError,
    StoreRuntimeError,
};

use crate::SceneValidationLimits;
use crate::canonical_scene::store::production::{
    ProfileOwnerCatalog, SceneAuthoringBatch, ScopedAuthoringControl, ValidatedAppearanceBatch,
    ValidatedDeformationBatch, ValidatedNodeBatch, ValidatedProfileBatch, ValidatedSpatialBatch,
    animation_limits_after_deformation, appearance_limits_after_nodes,
    deformation_limits_after_geometry, geometry_limits_after_appearance, geometry_metrics,
    node_limits_after_spatial, profile_limits_after_animation,
    validate_appearance_batch_with_control, validate_deformation_batch_with_control,
    validate_node_batch_with_control, validate_profile_batch_with_control,
    validate_scene_aggregate, validate_scene_input_envelope, validate_spatial_batch_with_control,
};
use crate::canonical_scene::store::typed_storage::animation::build::{
    AnimationConstruction, AnimationStorageBuildError,
};
use crate::canonical_scene::store::typed_storage::appearance::{
    build::AppearanceStoragePlan, validation::AppearanceMeteredCounts,
};
use crate::canonical_scene::store::typed_storage::deformation::{
    build::DeformationStoragePlan, validation::DeformationMeteredCounts,
};
use crate::canonical_scene::store::typed_storage::geometry::build::GeometryConstruction;
use crate::canonical_scene::store::typed_storage::spatial::build::SpatialStoragePlan;
use crate::canonical_scene::store::typed_storage::{
    GeometryStorage, SceneTables, build::NodeStoragePlan,
};
use crate::canonical_scene::store::validation::{
    NodeSceneValidationFailure, validate_scene_tables_metered,
};

use super::super::SceneConstructionStartError;
#[cfg(test)]
use super::NodeSceneBuildFaults;
use super::geometry::{retain_geometry, retain_nodes};
use super::profile::{ProfileMaterializationPlans, retain_profile};
use super::scratch::{
    NodeSceneCentralValidationPlan, NodeSceneValidationScratchPlan,
    ScopedNodeSceneValidationScratchOwner,
};
use super::{NodeSceneCandidate, NodeSceneConstructionRejection, SceneEvidenceCounts};
mod validation;
#[cfg(test)]
use crate::canonical_scene::store::production::{
    AnimationAuthoringBatch, AppearanceAuthoringBatch, DeformationAuthoringBatch,
    GeometryAuthoringBatch, LineageAuthoringBatch, MetadataAuthoringBatch, NodeAuthoringBatch,
    NodeLocalId, OwnerProvenanceAuthoring, ProfileAuthoringBatch, ProfileOwner, ProvenanceLocalId,
    ProvenanceNodeAuthoring, ProvenanceOperationAuthoring, SpatialAuthoringBatch,
};
#[cfg(test)]
use crate::{
    provenance::{OperationKind, OptionsDigest},
    scene_space::SceneSpace,
};
#[cfg(test)]
const TEST_PROFILE_MAX_NODES: usize = 64;
#[cfg(test)]
const TEST_PROFILE_PROVENANCE: [ProvenanceLocalId; 1] = [ProvenanceLocalId::new(0)];
#[cfg(test)]
static TEST_PROFILE_OPERATION_KIND: OperationKind = OperationKind::Generated;
#[cfg(test)]
static TEST_PROFILE_PROVENANCE_NODES: [ProvenanceNodeAuthoring<'static>; 1] =
    [ProvenanceNodeAuthoring::operation(
        ProvenanceOperationAuthoring::new(
            &TEST_PROFILE_OPERATION_KIND,
            OptionsDigest::sha256([0; 32]),
            &[],
            &[],
        ),
    )];
#[cfg(test)]
static TEST_PROFILE_OWNER_PROVENANCE: [OwnerProvenanceAuthoring<'static>;
    TEST_PROFILE_MAX_NODES + 2] = test_profile_owner_provenance();

#[cfg(test)]
const fn test_profile_owner_provenance()
-> [OwnerProvenanceAuthoring<'static>; TEST_PROFILE_MAX_NODES + 2] {
    let mut rows = [OwnerProvenanceAuthoring::new(ProfileOwner::Scene, &TEST_PROFILE_PROVENANCE);
        TEST_PROFILE_MAX_NODES + 2];
    rows[1] = OwnerProvenanceAuthoring::new(ProfileOwner::SyntheticRoot, &TEST_PROFILE_PROVENANCE);
    let mut node = 0;
    while node < TEST_PROFILE_MAX_NODES {
        rows[node + 2] = OwnerProvenanceAuthoring::new(
            ProfileOwner::Node(NodeLocalId::new(node as u32)),
            &TEST_PROFILE_PROVENANCE,
        );
        node += 1;
    }
    rows
}

#[cfg(test)]
fn test_node_profile(node_count: usize) -> ProfileAuthoringBatch<'static> {
    assert!(
        node_count <= TEST_PROFILE_MAX_NODES,
        "node-only test profile supports at most {TEST_PROFILE_MAX_NODES} authored nodes"
    );
    ProfileAuthoringBatch::new(
        LineageAuthoringBatch::new(
            &[],
            &[],
            &TEST_PROFILE_PROVENANCE_NODES,
            &TEST_PROFILE_OWNER_PROVENANCE[..node_count + 2],
        ),
        MetadataAuthoringBatch::empty(),
    )
}

#[cfg(test)]
pub(super) fn test_scene_authoring_batch<'input>(
    input: NodeAuthoringBatch<'input>,
) -> SceneAuthoringBatch<'input> {
    let profile = test_node_profile(input.nodes().len());
    SceneAuthoringBatch::new(
        SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]),
        input,
        AppearanceAuthoringBatch::empty(),
        GeometryAuthoringBatch::empty(),
        DeformationAuthoringBatch::empty(),
        AnimationAuthoringBatch::empty(),
        profile,
    )
}

/// Semantic or physical rejection of the concrete Scene construction.
#[derive(Debug)]
pub struct SceneConstructionRejection<P = StorePhaseKey, D = StoreDimensionKey>(
    NodeSceneConstructionRejection<StoreRuntimeError<P, D>>,
)
where
    P: fmt::Debug + Send + Sync + 'static,
    D: fmt::Debug + Send + Sync + 'static;

impl<P, D> SceneConstructionRejection<P, D>
where
    P: fmt::Debug + Send + Sync + 'static,
    D: fmt::Debug + Send + Sync + 'static,
{
    /// Rejects actual tables that do not satisfy mandatory central validation.
    pub fn construction_invariant() -> Self {
        Self(NodeSceneConstructionRejection::CentralValidation)
    }

    pub const fn stable_code(&self) -> u32 {
        self.0.stable_code()
    }

    pub const fn is_authoring_rejection(&self) -> bool {
        !matches!(
            self.0,
            NodeSceneConstructionRejection::Materialization(_)
                | NodeSceneConstructionRejection::CentralValidation
                | NodeSceneConstructionRejection::CentralValidationInterrupted(_)
        )
    }

    /// Whether the actual table owners were built before this rejection was observed.
    pub const fn is_draft_built(&self) -> bool {
        matches!(
            self.0,
            NodeSceneConstructionRejection::CentralValidation
                | NodeSceneConstructionRejection::CentralValidationInterrupted(_)
                | NodeSceneConstructionRejection::GeometryRelations(_)
                | NodeSceneConstructionRejection::AnimationRelations(_)
                | NodeSceneConstructionRejection::SceneRelations(_)
        )
    }

    fn central_interrupted(cause: StoreRuntimeError<P, D>) -> Self {
        Self(NodeSceneConstructionRejection::CentralValidationInterrupted(cause))
    }

    /// Returns producer-local semantic detail without allocating on the rejection path.
    pub fn scene_validation_error(&self) -> Option<crate::SceneValidationError> {
        validation::scene_validation_error(&self.0)
    }

    /// Separates authoring-lane interruption from a producer semantic rejection.
    pub fn control_cause(&self) -> Option<&baozi_operation::ControlCause> {
        match self.runtime_error()? {
            StoreRuntimeError::Control(cause) => Some(cause),
            _ => None,
        }
    }

    /// Returns the original runtime failure from authoring, materialization or central validation.
    pub fn runtime_error(&self) -> Option<&StoreRuntimeError<P, D>> {
        use crate::canonical_scene::store::production::{
            AnimationAuthoringFailure, AppearanceAuthoringFailure, DeformationAuthoringFailure,
            GeometryAuthoringFailure, NodeAuthoringFailure, ProfileAuthoringFailure,
            SpatialAuthoringFailure,
        };

        match &self.0 {
            NodeSceneConstructionRejection::SpatialAuthoring(SpatialAuthoringFailure::Control(
                cause,
            ))
            | NodeSceneConstructionRejection::NodeAuthoring(NodeAuthoringFailure::Control(cause))
            | NodeSceneConstructionRejection::AppearanceAuthoring(
                AppearanceAuthoringFailure::Control(cause),
            )
            | NodeSceneConstructionRejection::GeometryAuthoring(
                GeometryAuthoringFailure::Control(cause),
            )
            | NodeSceneConstructionRejection::DeformationAuthoring(
                DeformationAuthoringFailure::Control(cause),
            )
            | NodeSceneConstructionRejection::AnimationAuthoring(
                AnimationAuthoringFailure::Control(cause),
            )
            | NodeSceneConstructionRejection::ProfileAuthoring(ProfileAuthoringFailure::Control(
                cause,
            ))
            | NodeSceneConstructionRejection::Materialization(cause)
            | NodeSceneConstructionRejection::CentralValidationInterrupted(cause) => Some(cause),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(super) fn into_inner(self) -> NodeSceneConstructionRejection<StoreRuntimeError<P, D>> {
        self.0
    }
}

impl<P, D> fmt::Display for SceneConstructionRejection<P, D>
where
    P: fmt::Debug + Send + Sync + 'static,
    D: fmt::Debug + Send + Sync + 'static,
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl<P, D> std::error::Error for SceneConstructionRejection<P, D>
where
    P: fmt::Debug + Send + Sync + 'static,
    D: fmt::Debug + Send + Sync + 'static,
{
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

impl<P, D> From<NodeSceneConstructionRejection<StoreRuntimeError<P, D>>>
    for SceneConstructionRejection<P, D>
where
    P: fmt::Debug + Send + Sync + 'static,
    D: fmt::Debug + Send + Sync + 'static,
{
    fn from(rejection: NodeSceneConstructionRejection<StoreRuntimeError<P, D>>) -> Self {
        Self(rejection)
    }
}

impl<P, D> From<StoreRuntimeError<P, D>> for SceneConstructionRejection<P, D>
where
    P: fmt::Debug + Send + Sync + 'static,
    D: fmt::Debug + Send + Sync + 'static,
{
    fn from(cause: StoreRuntimeError<P, D>) -> Self {
        NodeSceneConstructionRejection::Materialization(cause).into()
    }
}
/// A single-use, authority-free description for a fresh Scene.
pub(in crate::canonical_scene::store) struct NodeSceneConstruction<'input> {
    input: SceneAuthoringBatch<'input>,
    limits: SceneValidationLimits,
}

impl<'input> NodeSceneConstruction<'input> {
    pub(in crate::canonical_scene::store) fn try_new(
        input: SceneAuthoringBatch<'input>,
        limits: SceneValidationLimits,
    ) -> Result<Self, SceneConstructionStartError> {
        validate_scene_input_envelope(input, limits)?;
        Ok(Self { input, limits })
    }

    pub(in crate::canonical_scene::store) fn materialize<O, PP, U, P, D>(
        self,
        execution: &mut StoreOutputExecution<'_, O, PP, U, P, D>,
        validation_phase: PP,
        validation_unit: U,
    ) -> Result<NodeSceneCandidate, SceneConstructionRejection<P, D>>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        P: Copy + Ord + fmt::Debug + Send + Sync + 'static,
        D: Copy + Ord + fmt::Debug + Send + Sync + 'static,
    {
        self.materialize_inner(
            execution,
            validation_phase,
            validation_unit,
            #[cfg(test)]
            NodeSceneBuildFaults::none(),
        )
    }

    pub(super) fn materialize_inner<O, PP, U, P, D>(
        self,
        execution: &mut StoreOutputExecution<'_, O, PP, U, P, D>,
        validation_phase: PP,
        validation_unit: U,
        #[cfg(test)] faults: NodeSceneBuildFaults,
    ) -> Result<NodeSceneCandidate, SceneConstructionRejection<P, D>>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        P: Copy + Ord + fmt::Debug + Send + Sync + 'static,
        D: Copy + Ord + fmt::Debug + Send + Sync + 'static,
    {
        let batches = build_scene_batches(self.input, self.limits, execution)?;
        let plans = NodeSceneMaterializationPlans::new(&batches)
            .map_err(NodeSceneConstructionRejection::Planning)?;
        let scratch_plan = NodeSceneValidationScratchPlan::try_new(
            plans.evidence_counts(),
            AppearanceMeteredCounts::try_new(
                plans.appearance.row_counts(),
                plans.appearance.payload_counts(),
            )
            .ok_or(StorePlanError::SizeOverflow)
            .map_err(NodeSceneConstructionRejection::Planning)?,
            DeformationMeteredCounts::try_new(
                plans.deformation.row_counts(),
                plans.deformation.payload_counts(),
            )
            .ok_or(StorePlanError::SizeOverflow)
            .map_err(NodeSceneConstructionRejection::Planning)?,
            batches.deformation.maximum_uniqueness_capacity(),
            plans.profile.metered_counts(),
            plans.profile.maximum_provenance_depth(),
        )
        .map_err(NodeSceneConstructionRejection::Planning)?;
        let central_validation = NodeSceneCentralValidationPlan::try_new(
            scratch_plan,
            plans
                .validation_work_units(scratch_plan)
                .map_err(NodeSceneConstructionRejection::Planning)?,
        )
        .map_err(NodeSceneConstructionRejection::Planning)?;
        let tables = materialize_tables(
            execution,
            batches,
            &plans,
            #[cfg(test)]
            faults,
        )?;
        // Only the immutable input borrow remains for failed relation coordinates.
        let validation_work = central_validation
            .work_for(&tables)
            .map_err(StoreRuntimeError::Plan)
            .map_err(SceneConstructionRejection::central_interrupted)?;
        execution
            .report_progress(validation_phase, validation_unit, 0, Some(validation_work))
            .map_err(StoreRuntimeError::from)
            .map_err(SceneConstructionRejection::central_interrupted)?;
        let validation_scratch_bytes = scratch_plan
            .envelope_bytes_for(&tables)
            .map_err(StoreRuntimeError::Plan)
            .map_err(SceneConstructionRejection::central_interrupted)?;
        if validation_scratch_bytes > self.limits.max_scratch_bytes() {
            return Err(NodeSceneConstructionRejection::SceneRelations(
                crate::canonical_scene::store::production::SceneAuthoringAggregateError::LimitExceeded {
                    limit: crate::canonical_scene::store::production::SceneAuthoringAggregateLimit::ScratchBytes,
                    actual: validation_scratch_bytes,
                    maximum: self.limits.max_scratch_bytes(),
                }
            ).into());
        }
        let mut scratch =
            ScopedNodeSceneValidationScratchOwner::try_allocate(execution, scratch_plan, &tables)
                .map_err(SceneConstructionRejection::central_interrupted)?;
        if !scratch
            .initialize(execution, scratch_plan)
            .map_err(StoreRuntimeError::from)
            .map_err(SceneConstructionRejection::central_interrupted)?
        {
            return Err(SceneConstructionRejection::construction_invariant());
        }
        #[cfg(test)]
        if faults.panic_central_validator {
            panic!("injected central Scene validator panic");
        }
        let proof = validate_scene_tables_metered(
            execution,
            plans.evidence_counts(),
            plans.source_root_count as usize,
            &tables,
            central_validation,
            &mut scratch.metered_view(),
        )
        .map_err(|failure| match failure {
            NodeSceneValidationFailure::Control(cause) => {
                SceneConstructionRejection::central_interrupted(cause.into())
            }
            NodeSceneValidationFailure::Geometry(cause) => match cause
                .into_authoring(self.input.geometry())
            {
                Some(detail) => NodeSceneConstructionRejection::GeometryRelations(detail).into(),
                None => SceneConstructionRejection::construction_invariant(),
            },
            NodeSceneValidationFailure::Animation(cause) => match cause
                .into_authoring(self.input.animations())
            {
                Some(detail) => NodeSceneConstructionRejection::AnimationRelations(detail).into(),
                None => SceneConstructionRejection::construction_invariant(),
            },
        })?
        .ok_or_else(SceneConstructionRejection::construction_invariant)?;
        drop(scratch);
        Ok(NodeSceneCandidate::from_validated(tables, proof))
    }
}

#[allow(
    clippy::type_complexity,
    reason = "construction returns its original typed reservation and rejection without an extra wrapper"
)]
fn build_scene_batches<'input, O, PP, U, P, D>(
    input: SceneAuthoringBatch<'input>,
    limits: SceneValidationLimits,
    execution: &mut StoreOutputExecution<'_, O, PP, U, P, D>,
) -> Result<
    SceneStorageBatches<'input, RetainedStoreReservation<O, P, D>>,
    SceneConstructionRejection<P, D>,
>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + fmt::Debug + Send + Sync + 'static,
    D: Copy + Ord + fmt::Debug + Send + Sync + 'static,
{
    let spatial = validate_spatial_batch_with_control(
        input.spatial(),
        input.nodes(),
        limits,
        &mut ScopedAuthoringControl::new(execution),
    )
    .map_err(NodeSceneConstructionRejection::SpatialAuthoring)?;
    let node_limits = node_limits_after_spatial(&spatial, limits)
        .map_err(NodeSceneConstructionRejection::Aggregate)?;
    let nodes = validate_node_batch_with_control(
        spatial.node_input(),
        node_limits,
        &mut ScopedAuthoringControl::new(execution),
    )
    .map_err(NodeSceneConstructionRejection::NodeAuthoring)?;
    let appearance_limits = appearance_limits_after_nodes(&nodes, node_limits)
        .map_err(NodeSceneConstructionRejection::Aggregate)?;
    let appearance = validate_appearance_batch_with_control(
        input.appearance(),
        input.profile().resource_snapshots(),
        appearance_limits,
        &mut ScopedAuthoringControl::new(execution),
    )
    .map_err(NodeSceneConstructionRejection::AppearanceAuthoring)?;
    let geometry_limits = geometry_limits_after_appearance(&appearance, appearance_limits)
        .map_err(NodeSceneConstructionRejection::Aggregate)?;
    let geometry_construction = GeometryConstruction::measure(
        input.geometry(),
        geometry_limits,
        &mut ScopedAuthoringControl::new(execution),
    )
    .map_err(NodeSceneConstructionRejection::GeometryAuthoring)?;
    let geometry_metrics = geometry_metrics(&geometry_construction);
    let deformation_limits = deformation_limits_after_geometry(geometry_metrics, geometry_limits)
        .map_err(NodeSceneConstructionRejection::Aggregate)?;
    let geometry = match retain_geometry(
        execution,
        geometry_construction,
        nodes.canonical_index_by_local(),
    ) {
        Ok(storage) => storage,
        Err(StoreOutputStorageBuildError::Runtime(cause)) => return Err(cause.into()),
        Err(StoreOutputStorageBuildError::Rejected(cause)) => {
            return Err(NodeSceneConstructionRejection::GeometryAuthoring(
                crate::canonical_scene::store::production::GeometryAuthoringFailure::Semantic(
                    cause,
                ),
            )
            .into());
        }
    };
    let deformation = validate_deformation_batch_with_control(
        input.deformation(),
        &nodes,
        geometry.as_ref(),
        deformation_limits,
        &mut ScopedAuthoringControl::new(execution),
    )
    .map_err(NodeSceneConstructionRejection::DeformationAuthoring)?;
    let animation_limits = animation_limits_after_deformation(&deformation, deformation_limits)
        .map_err(NodeSceneConstructionRejection::Aggregate)?;
    let animations = AnimationConstruction::measure(
        input.animations(),
        animation_limits,
        &mut ScopedAuthoringControl::new(execution),
    )
    .map_err(NodeSceneConstructionRejection::AnimationAuthoring)?;
    let profile_limits = profile_limits_after_animation(&animations, animation_limits)
        .map_err(NodeSceneConstructionRejection::Aggregate)?;
    let owners = ProfileOwnerCatalog::from_validated(
        &spatial,
        &nodes,
        &appearance,
        geometry.as_ref(),
        &deformation,
        animations.row_counts().map(|count| count as u32),
    )
    .map_err(NodeSceneConstructionRejection::ProfileOwnerCatalog)?;
    let profile = validate_profile_batch_with_control(
        input.profile(),
        owners,
        profile_limits,
        &mut ScopedAuthoringControl::new(execution),
    )
    .map_err(NodeSceneConstructionRejection::ProfileAuthoring)?;
    validate_scene_aggregate(
        &spatial,
        &nodes,
        &appearance,
        geometry_metrics,
        &deformation,
        &animations,
        &profile,
        limits,
    )
    .map_err(NodeSceneConstructionRejection::Aggregate)?;
    Ok(SceneStorageBatches {
        profile,
        animations,
        deformation,
        geometry,
        appearance,
        nodes,
        spatial,
    })
}

struct SceneStorageBatches<'input, R> {
    profile: ValidatedProfileBatch<'input, R>,
    animations: AnimationConstruction<'input>,
    deformation: ValidatedDeformationBatch<'input, R>,
    geometry: SharedRetainedStorage<GeometryStorage>,
    appearance: ValidatedAppearanceBatch<'input, R>,
    nodes: ValidatedNodeBatch<'input, R>,
    spatial: ValidatedSpatialBatch<'input, R>,
}

struct NodeSceneMaterializationPlans {
    nodes: NodeStoragePlan,
    spatial: SpatialStoragePlan,
    appearance: AppearanceStoragePlan,
    geometry_counts: [u32; 4],
    deformation: DeformationStoragePlan,
    animation_counts: [u32; 2],
    profile: ProfileMaterializationPlans,
    node_count: u32,
    source_root_count: u32,
}

impl NodeSceneMaterializationPlans {
    fn validation_work_units(
        &self,
        validation_scratch: NodeSceneValidationScratchPlan,
    ) -> Result<u64, StorePlanError> {
        [
            self.nodes.validation_work()?,
            self.spatial.validation_work()?,
            self.profile.validation_work_units()?,
            validation_scratch.initialization_work_units(),
            validation_scratch.semantic_validation_work_units(),
            u64::from(self.spatial.camera_count()),
            u64::from(self.spatial.light_count()),
        ]
        .into_iter()
        .try_fold(0_u64, |total, work| {
            total.checked_add(work).ok_or(StorePlanError::SizeOverflow)
        })
    }

    fn evidence_counts(&self) -> SceneEvidenceCounts {
        let profile = self.profile.metered_counts();
        SceneEvidenceCounts {
            node_count: self.node_count,
            camera_count: self.spatial.camera_count(),
            light_count: self.spatial.light_count(),
            image_count: self.appearance.row_counts()[0] as u32,
            sampler_count: self.appearance.row_counts()[1] as u32,
            texture_count: self.appearance.row_counts()[2] as u32,
            material_count: self.appearance.row_counts()[4] as u32,
            material_binding_count: self.appearance.row_counts()[3] as u32,
            logical_mesh_count: self.geometry_counts[0],
            primitive_count: self.geometry_counts[1],
            attribute_count: self.geometry_counts[2],
            mesh_instance_count: self.geometry_counts[3],
            skin_count: self.deformation.row_counts()[0] as u32,
            logical_morph_count: self.deformation.row_counts()[1] as u32,
            morph_definition_count: self.deformation.row_counts()[2] as u32,
            primitive_deformation_count: self.deformation.row_counts()[3] as u32,
            morph_target_count: self.deformation.row_counts()[4] as u32,
            morph_delta_count: self.deformation.row_counts()[5] as u32,
            animation_clip_count: self.animation_counts[0],
            animation_channel_count: self.animation_counts[1],
            profile_segment_count: profile.segment_count,
            profile_resource_count: profile.resource_count,
            profile_source_count: profile.source_count,
            profile_provenance_count: profile.provenance_count,
            profile_operation_count: profile.operation_count,
            profile_parent_count: profile.parent_count,
            profile_owner_count: profile.owner_count,
            profile_attachment_count: profile.attachment_count,
            profile_metadata_entry_count: profile.metadata_entry_count,
        }
    }

    fn new<R>(batches: &SceneStorageBatches<'_, R>) -> Result<Self, StorePlanError> {
        let spatial_batch = &batches.spatial;
        let nodes_batch = &batches.nodes;
        let appearance_batch = &batches.appearance;
        let geometry_batch = &batches.geometry;
        let deformation_batch = &batches.deformation;
        let animation_batch = &batches.animations;
        let profile_batch = &batches.profile;
        let node_count = u32::try_from(nodes_batch.canonical_node_count())
            .map_err(|_| StorePlanError::SizeOverflow)?;
        let source_root_count = nodes_batch.source_root_count();
        let nodes = NodeStoragePlan::new(nodes_batch)?;
        let spatial = SpatialStoragePlan::new(spatial_batch)?;
        let appearance = AppearanceStoragePlan::new(appearance_batch)?;
        let geometry = geometry_batch.as_ref();
        let geometry_counts = [
            geometry.logical_meshes.len(),
            geometry.primitives.len(),
            geometry.attributes.len(),
            geometry.mesh_instances.len(),
        ]
        .map(|count| u32::try_from(count).map_err(|_| StorePlanError::SizeOverflow));
        let [a, b, c, d] = geometry_counts;
        let geometry_counts = [a?, b?, c?, d?];
        let deformation = DeformationStoragePlan::new(deformation_batch)?;
        let animation_counts = [
            animation_batch.clip_count(),
            animation_batch.channel_count(),
        ];
        let profile = ProfileMaterializationPlans::new(profile_batch)?;

        Ok(Self {
            nodes,
            spatial,
            appearance,
            geometry_counts,
            deformation,
            animation_counts,
            profile,
            node_count,
            source_root_count,
        })
    }
}

fn materialize_tables<R, O, PP, U, P, D>(
    execution: &mut StoreOutputExecution<'_, O, PP, U, P, D>,
    batches: SceneStorageBatches<'_, R>,
    plans: &NodeSceneMaterializationPlans,
    #[cfg(test)] mut faults: NodeSceneBuildFaults,
) -> Result<SceneTables, SceneConstructionRejection<P, D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + fmt::Debug + Send + Sync + 'static,
    D: Copy + Ord + fmt::Debug + Send + Sync + 'static,
{
    macro_rules! materialize {
        ($expression:expr) => {
            $expression.map_err(SceneConstructionRejection::from)?
        };
    }
    let spatial_work = materialize!(plans.spatial.work().map_err(StoreRuntimeError::Plan));
    let spatial = materialize!(
        execution
            .try_retain_storage(plans.spatial.capacities(), spatial_work, 0, |control| {
                #[allow(
                    unused_mut,
                    reason = "tests corrupt actual values before central validation"
                )]
                let (mut storage, backing_bytes, backing_allocations) = plans
                    .spatial
                    .build(&batches.spatial, control)
                    .map_err(super::geometry::map_build)?;
                #[cfg(test)]
                if let Some(fault) = faults.spatial {
                    fault.corrupt_spatial(&mut storage);
                }
                Ok((storage, backing_bytes, backing_allocations))
            },)
            .map_err(StoreOutputStorageBuildError::into_runtime)
    );
    let nodes = materialize!(retain_nodes(
        execution,
        plans.nodes,
        &batches.nodes,
        #[cfg(test)]
        &mut faults,
    ));
    let appearance_rows_capacities = materialize!(
        plans
            .appearance
            .rows_capacities()
            .map_err(StoreRuntimeError::Plan)
    );
    let appearance_rows_work = materialize!(
        plans
            .appearance
            .rows_work()
            .map_err(StoreRuntimeError::Plan)
    );
    let appearance_rows = materialize!(
        execution
            .try_retain_storage(
                appearance_rows_capacities,
                appearance_rows_work,
                0,
                |control| {
                    #[allow(
                        unused_mut,
                        reason = "tests corrupt actual rows before central validation"
                    )]
                    let (mut rows, backing_bytes, backing_allocations) = plans
                        .appearance
                        .build_rows(&batches.appearance, control)
                        .map_err(super::geometry::map_build)?;
                    #[cfg(test)]
                    if let Some(fault) = faults.appearance {
                        fault.corrupt(&mut rows);
                    }
                    Ok((rows, backing_bytes, backing_allocations))
                },
            )
            .map_err(StoreOutputStorageBuildError::into_runtime)
    );
    let appearance_payloads_capacities = materialize!(
        plans
            .appearance
            .payload_capacities()
            .map_err(StoreRuntimeError::Plan)
    );
    let appearance_payloads_work = materialize!(
        plans
            .appearance
            .payload_work()
            .map_err(StoreRuntimeError::Plan)
    );
    let appearance_payloads = materialize!(
        execution
            .try_retain_storage(
                appearance_payloads_capacities,
                appearance_payloads_work,
                plans.appearance.name_bytes() as u64,
                |control| {
                    #[allow(
                        unused_mut,
                        reason = "tests corrupt actual payloads before central validation"
                    )]
                    let (mut payloads, backing_bytes, backing_allocations) = plans
                        .appearance
                        .build_payloads(&batches.appearance, control)
                        .map_err(super::geometry::map_build)?;
                    #[cfg(test)]
                    if let Some(fault) = faults.appearance {
                        fault.corrupt_payloads(&mut payloads);
                    }
                    Ok((payloads, backing_bytes, backing_allocations))
                },
            )
            .map_err(StoreOutputStorageBuildError::into_runtime)
    );
    let appearance = crate::canonical_scene::store::typed_storage::appearance::AppearanceStorage {
        rows: appearance_rows,
        payloads: appearance_payloads,
    };
    let geometry = batches.geometry;
    let deformation_capacities = materialize!(
        plans
            .deformation
            .capacities()
            .map_err(StoreRuntimeError::Plan)
    );
    let deformation_work = materialize!(plans.deformation.work().map_err(StoreRuntimeError::Plan));
    let deformation = materialize!(
        execution
            .try_retain_storage(
                deformation_capacities,
                deformation_work,
                plans.deformation.name_bytes() as u64,
                |control| {
                    #[allow(
                        unused_mut,
                        reason = "tests corrupt actual values before central validation"
                    )]
                    let (mut storage, backing_bytes, backing_allocations) = plans
                        .deformation
                        .build(&batches.deformation, &batches.nodes, control)
                        .map_err(super::geometry::map_build)?;
                    #[cfg(test)]
                    if let Some(fault) = faults.deformation {
                        fault.corrupt(&mut storage);
                    }
                    Ok((storage, backing_bytes, backing_allocations))
                },
            )
            .map_err(StoreOutputStorageBuildError::into_runtime)
    );
    let animation_capacities = materialize!(
        batches
            .animations
            .capacities()
            .map_err(StoreRuntimeError::Plan)
    );
    let animation_work = materialize!(batches.animations.work().map_err(StoreRuntimeError::Plan));
    let name_bytes = batches.animations.name_bytes() as u64;
    let animation = match execution.try_retain_storage(
        animation_capacities,
        animation_work,
        name_bytes,
        |control| {
            batches
                .animations
                .build(
                    batches.nodes.canonical_index_by_local(),
                    geometry.as_ref(),
                    deformation.as_ref(),
                    control,
                )
                .map_err(|error| match error {
                    AnimationStorageBuildError::Storage(cause) => {
                        StoreOutputStorageBuildError::Runtime(super::geometry::map_build(cause))
                    }
                    AnimationStorageBuildError::Semantic(cause) => {
                        StoreOutputStorageBuildError::Rejected(cause)
                    }
                })
        },
    ) {
        Ok(storage) => storage,
        Err(StoreOutputStorageBuildError::Runtime(cause)) => return Err(cause.into()),
        Err(StoreOutputStorageBuildError::Rejected(cause)) => {
            return Err(NodeSceneConstructionRejection::AnimationAuthoring(
                crate::canonical_scene::store::production::AnimationAuthoringFailure::Semantic(
                    cause,
                ),
            )
            .into());
        }
    };
    let profile = materialize!(retain_profile(
        execution,
        &plans.profile,
        &batches.profile,
        #[cfg(test)]
        &mut faults.profile,
    ));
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
