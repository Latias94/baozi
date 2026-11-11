use std::fmt;

use baozi_operation::__retained_store_integration::authority::{
    StoreOutputExecution, StoreOutputStorageBuildError,
};
use baozi_operation::{
    OperationOwner, ProgressPhase, ProgressUnit, StoreDimensionKey, StorePhaseKey,
    StoreRuntimeError,
};

use crate::SceneValidationLimits;
use crate::canonical_scene::store::production::{
    AnimationAuthoringFailure, AppearanceConstruction, DeformationConstruction,
    GeometryAuthoringFailure, NodeAuthoringFailure, NodeConstruction, ProfileOwnerCatalog,
    ProfileOwnerCounts, ProfileOwnerLayout, SceneAuthoringBatch, ScopedAuthoringControl,
    SpatialAuthoringFailure, SpatialConstruction, animation_metrics, appearance_metrics,
    deformation_metrics, geometry_metrics, node_metrics, profile_metrics, remaining_limits_after,
    spatial_metrics, validate_scene_input_envelope,
};
use crate::canonical_scene::store::typed_storage::SceneTables;
use crate::canonical_scene::store::typed_storage::animation::build::{
    AnimationConstruction, AnimationStorageBuildError,
};
use crate::canonical_scene::store::typed_storage::geometry::build::GeometryConstruction;
use crate::canonical_scene::store::typed_storage::profile::construction::ProfileConstruction;
use crate::canonical_scene::store::validation::{SceneRelationFailure, validate_scene_relations};

use super::super::SceneConstructionStartError;
#[cfg(test)]
use super::NodeSceneBuildFaults;
use super::appearance::retain_appearance;
use super::deformation::retain_deformation;
use super::geometry::retain_geometry;
use super::node_spatial::{NodeSpatialSemanticError, retain_nodes, retain_spatial};
use super::profile::retain_profile;
use super::{NodeSceneCandidate, NodeSceneConstructionRejection};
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
    /// Rejects actual tables that do not satisfy mandatory destination relations.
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
                | NodeSceneConstructionRejection::AppearanceRelations(_)
                | NodeSceneConstructionRejection::GeometryRelations(_)
                | NodeSceneConstructionRejection::AnimationRelations(_)
                | NodeSceneConstructionRejection::ProfileRelations(_)
                | NodeSceneConstructionRejection::DeformationRelations(_)
                | NodeSceneConstructionRejection::SpatialRelations(_)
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
        let (tables, construction_work) = build_scene_tables(self.input, self.limits, execution)?;
        execution
            .report_progress(validation_phase, validation_unit, 0, None)
            .map_err(StoreRuntimeError::from)
            .map_err(SceneConstructionRejection::central_interrupted)?;
        #[cfg(test)]
        if faults.panic_relations {
            panic!("injected relation-validation panic");
        }
        validate_scene_relations(execution, &tables, self.limits, construction_work)
            .map_err(|failure| map_relation_failure(failure, self.input))?;
        Ok(NodeSceneCandidate::from_tables(tables))
    }
}

fn map_relation_failure<P, D>(
    failure: SceneRelationFailure<StoreRuntimeError<P, D>>,
    input: SceneAuthoringBatch<'_>,
) -> SceneConstructionRejection<P, D>
where
    P: fmt::Debug + Send + Sync + 'static,
    D: fmt::Debug + Send + Sync + 'static,
{
    use crate::canonical_scene::store::production::{
        SceneAuthoringAggregateError, SceneAuthoringAggregateLimit,
    };
    match failure {
        SceneRelationFailure::Runtime(cause) => {
            SceneConstructionRejection::central_interrupted(cause)
        }
        SceneRelationFailure::Appearance(cause) => {
            NodeSceneConstructionRejection::AppearanceRelations(cause.into_authoring()).into()
        }
        SceneRelationFailure::Geometry(cause) => match cause.into_authoring(input.geometry()) {
            Some(cause) => NodeSceneConstructionRejection::GeometryRelations(cause).into(),
            None => SceneConstructionRejection::construction_invariant(),
        },
        SceneRelationFailure::Deformation(cause) => match cause.into_authoring() {
            Some(cause) => NodeSceneConstructionRejection::DeformationRelations(cause).into(),
            None => SceneConstructionRejection::construction_invariant(),
        },
        SceneRelationFailure::Animation(cause) => match cause.into_authoring(input.animations()) {
            Some(cause) => NodeSceneConstructionRejection::AnimationRelations(cause).into(),
            None => SceneConstructionRejection::construction_invariant(),
        },
        SceneRelationFailure::Profile(cause) => match cause.into_authoring() {
            Some(cause) => NodeSceneConstructionRejection::ProfileRelations(cause).into(),
            None => SceneConstructionRejection::construction_invariant(),
        },
        SceneRelationFailure::Spatial(cause) => {
            NodeSceneConstructionRejection::SpatialRelations(cause.into_authoring()).into()
        }
        SceneRelationFailure::Work { actual, maximum } => {
            NodeSceneConstructionRejection::SceneRelations(
                SceneAuthoringAggregateError::LimitExceeded {
                    limit: SceneAuthoringAggregateLimit::Work,
                    actual,
                    maximum,
                },
            )
            .into()
        }
        SceneRelationFailure::Scratch { actual, maximum } => {
            NodeSceneConstructionRejection::SceneRelations(
                SceneAuthoringAggregateError::LimitExceeded {
                    limit: SceneAuthoringAggregateLimit::ScratchBytes,
                    actual,
                    maximum,
                },
            )
            .into()
        }
        SceneRelationFailure::Invariant => SceneConstructionRejection::construction_invariant(),
    }
}

/// Each bound construction is consumed into its actual owner before the next dependent domain.
/// Only the real forest compiler remains alive through its final source-map consumer.
pub(super) fn build_scene_tables<O, PP, U, P, D>(
    input: SceneAuthoringBatch<'_>,
    limits: SceneValidationLimits,
    execution: &mut StoreOutputExecution<'_, O, PP, U, P, D>,
) -> Result<(SceneTables, u64), SceneConstructionRejection<P, D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + fmt::Debug + Send + Sync + 'static,
    D: Copy + Ord + fmt::Debug + Send + Sync + 'static,
{
    let compiled = NodeConstruction::compile(
        input.nodes(),
        limits,
        &mut ScopedAuthoringControl::new(execution),
    )
    .map_err(NodeSceneConstructionRejection::NodeAuthoring)?;
    let node_facts = node_metrics(&compiled);
    let remaining = remaining_limits_after(node_facts, limits)
        .map_err(NodeSceneConstructionRejection::Aggregate)?;
    let spatial = SpatialConstruction::measure(
        input.spatial(),
        remaining,
        &mut ScopedAuthoringControl::new(execution),
    )
    .map_err(NodeSceneConstructionRejection::SpatialAuthoring)?;
    let spatial_facts = spatial_metrics(&spatial);
    let remaining = remaining_limits_after(spatial_facts, remaining)
        .map_err(NodeSceneConstructionRejection::Aggregate)?;
    let spatial = retain_spatial(execution, spatial).map_err(|cause| match cause {
        StoreOutputStorageBuildError::Runtime(cause) => {
            NodeSceneConstructionRejection::Materialization(cause)
        }
        StoreOutputStorageBuildError::Rejected(cause) => {
            NodeSceneConstructionRejection::SpatialAuthoring(SpatialAuthoringFailure::Semantic(
                cause,
            ))
        }
    })?;
    let nodes =
        retain_nodes(execution, &compiled, spatial.as_ref()).map_err(|cause| match cause {
            StoreOutputStorageBuildError::Runtime(cause) => {
                NodeSceneConstructionRejection::Materialization(cause)
            }
            StoreOutputStorageBuildError::Rejected(NodeSpatialSemanticError::Node(cause)) => {
                NodeSceneConstructionRejection::NodeAuthoring(NodeAuthoringFailure::Semantic(cause))
            }
            StoreOutputStorageBuildError::Rejected(NodeSpatialSemanticError::Spatial(cause)) => {
                NodeSceneConstructionRejection::SpatialAuthoring(SpatialAuthoringFailure::Semantic(
                    cause,
                ))
            }
        })?;
    let appearance = AppearanceConstruction::measure(
        input.appearance(),
        input.profile().resource_snapshots(),
        remaining,
        &mut ScopedAuthoringControl::new(execution),
    )
    .map_err(NodeSceneConstructionRejection::AppearanceAuthoring)?;
    let appearance_facts = appearance_metrics(&appearance);
    let remaining = remaining_limits_after(appearance_facts, remaining)
        .map_err(NodeSceneConstructionRejection::Aggregate)?;
    let appearance = retain_appearance(execution, appearance)?;
    let geometry = GeometryConstruction::measure(
        input.geometry(),
        remaining,
        &mut ScopedAuthoringControl::new(execution),
    )
    .map_err(NodeSceneConstructionRejection::GeometryAuthoring)?;
    let geometry_facts = geometry_metrics(&geometry);
    let remaining = remaining_limits_after(geometry_facts, remaining)
        .map_err(NodeSceneConstructionRejection::Aggregate)?;
    let geometry = retain_geometry(execution, geometry, compiled.canonical_index_by_local())
        .map_err(|cause| match cause {
            StoreOutputStorageBuildError::Runtime(cause) => {
                NodeSceneConstructionRejection::Materialization(cause)
            }
            StoreOutputStorageBuildError::Rejected(cause) => {
                NodeSceneConstructionRejection::GeometryAuthoring(
                    GeometryAuthoringFailure::Semantic(cause),
                )
            }
        })?;
    let deformation = DeformationConstruction::measure(
        input.deformation(),
        geometry.as_ref(),
        compiled.canonical_index_by_local(),
        remaining,
        &mut ScopedAuthoringControl::new(execution),
    )
    .map_err(NodeSceneConstructionRejection::DeformationAuthoring)?;
    let deformation_facts = deformation_metrics(&deformation);
    let remaining = remaining_limits_after(deformation_facts, remaining)
        .map_err(NodeSceneConstructionRejection::Aggregate)?;
    let deformation = retain_deformation(execution, deformation)?;
    let animation = AnimationConstruction::measure(
        input.animations(),
        remaining,
        &mut ScopedAuthoringControl::new(execution),
    )
    .map_err(NodeSceneConstructionRejection::AnimationAuthoring)?;
    let animation_facts = animation_metrics(&animation);
    let remaining = remaining_limits_after(animation_facts, remaining)
        .map_err(NodeSceneConstructionRejection::Aggregate)?;
    let animation = execution
        .try_retain_storage(
            animation.capacities().map_err(StoreRuntimeError::Plan)?,
            animation.work().map_err(StoreRuntimeError::Plan)?,
            animation.name_bytes() as u64,
            |control| {
                animation
                    .build(
                        compiled.canonical_index_by_local(),
                        geometry.as_ref(),
                        deformation.as_ref(),
                        control,
                    )
                    .map_err(|cause| match cause {
                        AnimationStorageBuildError::Storage(cause) => {
                            StoreOutputStorageBuildError::Runtime(super::geometry::map_build(cause))
                        }
                        AnimationStorageBuildError::Semantic(cause) => {
                            StoreOutputStorageBuildError::Rejected(cause)
                        }
                    })
            },
        )
        .map_err(|cause| match cause {
            StoreOutputStorageBuildError::Runtime(cause) => {
                NodeSceneConstructionRejection::Materialization(cause)
            }
            StoreOutputStorageBuildError::Rejected(cause) => {
                NodeSceneConstructionRejection::AnimationAuthoring(
                    AnimationAuthoringFailure::Semantic(cause),
                )
            }
        })?;
    let count = |value: usize| {
        u32::try_from(value).map_err(|_| {
            NodeSceneConstructionRejection::ProfileOwnerCatalog(
        crate::canonical_scene::store::production::ProfileOwnerCatalogError::AccountingOverflow,
    )
        })
    };
    let owners = ProfileOwnerLayout::try_new(ProfileOwnerCounts {
        nodes: count(nodes.as_ref().authored_node_count())?,
        cameras: count(spatial.as_ref().cameras.len())?,
        lights: count(spatial.as_ref().lights.len())?,
        images: count(appearance.rows.as_ref().images.len())?,
        samplers: count(appearance.rows.as_ref().samplers.len())?,
        textures: count(appearance.rows.as_ref().textures.len())?,
        texture_bindings: count(appearance.rows.as_ref().bindings.len())?,
        materials: count(appearance.rows.as_ref().materials.len())?,
        logical_meshes: count(geometry.as_ref().logical_meshes.len())?,
        primitives: count(geometry.as_ref().primitives.len())?,
        attributes: count(geometry.as_ref().attributes.len())?,
        mesh_instances: count(geometry.as_ref().mesh_instances.len())?,
        skins: count(deformation.as_ref().skins.len())?,
        morph_definitions: count(deformation.as_ref().morph_definitions.len())?,
        morph_deltas: count(deformation.as_ref().morph_deltas.len())?,
        animation_clips: count(animation.as_ref().clips.len())?,
        animation_channels: count(animation.as_ref().channels.len())?,
    })
    .map_err(NodeSceneConstructionRejection::ProfileOwnerCatalog)?;
    let profile = ProfileConstruction::measure(
        input.profile(),
        ProfileOwnerCatalog::new(compiled.canonical_index_by_local(), owners),
        remaining,
        &mut ScopedAuthoringControl::new(execution),
    )
    .map_err(NodeSceneConstructionRejection::ProfileAuthoring)?;
    let profile_facts = profile_metrics(&profile);
    let remaining = remaining_limits_after(profile_facts, remaining)
        .map_err(NodeSceneConstructionRejection::Aggregate)?;
    let profile = retain_profile(execution, profile)?;
    drop(compiled);
    let construction_work = limits
        .max_work()
        .checked_sub(remaining.max_work())
        .ok_or_else(SceneConstructionRejection::construction_invariant)?;
    Ok((
        SceneTables {
            nodes,
            spatial,
            appearance,
            geometry,
            deformation,
            animation,
            profile,
        },
        construction_work,
    ))
}
