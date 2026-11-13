//! Source-error-independent construction around the typed geometry writer.

use std::fmt;

use baozi_operation::__retained_store_integration::authority::{
    RetainedStoreReservation, SharedRetainedStorage as RetainedStorage, StoreOutputExecution,
    StoreOutputStorageBuildError,
};
use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError};

use crate::SceneValidationLimits;
use crate::canonical_scene::store::production::input::{
    NodeAuthoringBatch, ProfileAuthoringBatch, animation::AnimationAuthoringBatch,
    appearance::AppearanceAuthoringBatch, deformation::DeformationAuthoringBatch,
    spatial::SpatialAuthoringBatch,
};
use crate::canonical_scene::store::production::{
    AnimationAuthoringFailure, AppearanceConstruction, DeformationConstruction,
    NodeAuthoringFailure, NodeConstruction, ProfileOwnerCatalog, ProfileOwnerCounts,
    ProfileOwnerLayout, ScopedAuthoringControl, SpatialAuthoringFailure, SpatialConstruction,
    animation_metrics, appearance_metrics, deformation_metrics, node_metrics, profile_metrics,
    remaining_limits_after, spatial_metrics,
};
use crate::canonical_scene::store::typed_storage::animation::build::{
    AnimationConstruction, AnimationStorageBuildError,
};
use crate::canonical_scene::store::typed_storage::appearance::AppearanceStorage;
use crate::canonical_scene::store::typed_storage::profile::construction::ProfileConstruction;
use crate::canonical_scene::store::typed_storage::spatial::SpatialStorage;
use crate::canonical_scene::store::typed_storage::{GeometryStorage, NodeStorage, SceneTables};
use crate::canonical_scene::store::validation::{SceneRelationFailure, validate_scene_relations};

#[cfg(test)]
use super::super::NodeSceneBuildFaults;
use super::super::appearance::retain_appearance;
use super::super::deformation::retain_deformation;
use super::super::node_spatial::{NodeSpatialSemanticError, retain_nodes, retain_spatial};
use super::super::profile::retain_profile;
use super::super::{NodeSceneCandidate, NodeSceneConstructionRejection, SceneCandidate};
use super::SceneConstructionRejection;

/// The six actual authoring batches that do not contain numerical source errors.
pub struct SceneCommonInput<'input> {
    pub(super) spatial: SpatialAuthoringBatch<'input>,
    pub(super) nodes: NodeAuthoringBatch<'input>,
    pub(super) appearance: AppearanceAuthoringBatch<'input>,
    pub(super) deformation: DeformationAuthoringBatch<'input>,
    pub(super) animations: AnimationAuthoringBatch<'input>,
    pub(super) profile: ProfileAuthoringBatch<'input>,
}

/// Existing head owners and the live node compiler needed by later domains.
pub struct SceneHead<'input, O, D>
where
    O: OperationOwner,
    D: Copy + fmt::Debug + Send + Sync + 'static,
{
    input: SceneCommonInput<'input>,
    limits: SceneValidationLimits,
    pub(super) remaining: SceneValidationLimits,
    // Preserve owner cleanup before releasing the compiler's real scratch reservation.
    appearance: AppearanceStorage,
    nodes: RetainedStorage<NodeStorage>,
    spatial: RetainedStorage<SpatialStorage>,
    pub(super) compiled: NodeConstruction<'input, RetainedStoreReservation<O, D>>,
    #[cfg(test)]
    pub(super) faults: NodeSceneBuildFaults,
}

/// The actual retained geometry owner and the limits left by its construction.
pub struct SceneGeometryOutput {
    pub(super) geometry: RetainedStorage<GeometryStorage>,
    pub(super) remaining: SceneValidationLimits,
}

/// One concrete, source-error-independent construction head.
pub type SceneHeadFunction<O, PP, U, D> =
    for<'input, 'borrow, 'op> fn(
        &'borrow mut StoreOutputExecution<'op, O, PP, U, D>,
        SceneCommonInput<'input>,
        SceneValidationLimits,
    )
        -> Result<SceneHead<'input, O, D>, SceneConstructionRejection<D>>;

/// One concrete, source-error-independent construction and validation tail.
pub type SceneTailFunction<O, PP, U, D> =
    for<'input, 'borrow, 'op> fn(
        &'borrow mut StoreOutputExecution<'op, O, PP, U, D>,
        SceneHead<'input, O, D>,
        SceneGeometryOutput,
        PP,
        U,
    ) -> Result<SceneCandidate, SceneTailRejection<D>>;

/// Two fixed phase functions supplied by the concrete operation's owning crate.
pub struct SceneCommonFunctions<O, PP, U, D>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
{
    pub head: SceneHeadFunction<O, PP, U, D>,
    pub tail: SceneTailFunction<O, PP, U, D>,
}

impl<O, PP, U, D> SceneCommonFunctions<O, PP, U, D>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
{
    /// Binds the owning crate's two concrete forwarding functions.
    pub const fn new(
        head: SceneHeadFunction<O, PP, U, D>,
        tail: SceneTailFunction<O, PP, U, D>,
    ) -> Self {
        Self { head, tail }
    }

    /// Uses Core's same head and tail directly for a concrete operation family.
    pub const fn core() -> Self {
        Self::new(build_scene_head, finish_scene_tail)
    }
}

#[derive(Debug)]
pub(super) enum SceneTailFailure<D>
where
    D: fmt::Debug + Send + Sync + 'static,
{
    Construction(SceneConstructionRejection<D>),
    Relations(SceneRelationFailure<StoreRuntimeError<D>>),
}

/// An ordinary by-value tail failure, before producer-coordinate recovery.
#[derive(Debug)]
pub struct SceneTailRejection<D>(pub(super) SceneTailFailure<D>)
where
    D: fmt::Debug + Send + Sync + 'static;

impl<D> From<SceneConstructionRejection<D>> for SceneTailRejection<D>
where
    D: fmt::Debug + Send + Sync + 'static,
{
    fn from(cause: SceneConstructionRejection<D>) -> Self {
        Self(SceneTailFailure::Construction(cause))
    }
}

impl<D> From<NodeSceneConstructionRejection<StoreRuntimeError<D>>> for SceneTailRejection<D>
where
    D: fmt::Debug + Send + Sync + 'static,
{
    fn from(cause: NodeSceneConstructionRejection<StoreRuntimeError<D>>) -> Self {
        SceneConstructionRejection::from(cause).into()
    }
}

impl<D> From<StoreRuntimeError<D>> for SceneTailRejection<D>
where
    D: fmt::Debug + Send + Sync + 'static,
{
    fn from(cause: StoreRuntimeError<D>) -> Self {
        SceneConstructionRejection::from(cause).into()
    }
}

impl<'input, O, D> SceneHead<'input, O, D>
where
    O: OperationOwner,
    D: Copy + fmt::Debug + Send + Sync + 'static,
{
    /// Compiles nodes and retains spatial, node and appearance owners in their original order.
    pub fn build<PP, U>(
        execution: &mut StoreOutputExecution<'_, O, PP, U, D>,
        input: SceneCommonInput<'input>,
        limits: SceneValidationLimits,
    ) -> Result<Self, SceneConstructionRejection<D>>
    where
        PP: ProgressPhase,
        U: ProgressUnit,
    {
        let compiled = NodeConstruction::compile(
            input.nodes,
            limits,
            &mut ScopedAuthoringControl::new(execution),
        )
        .map_err(NodeSceneConstructionRejection::NodeAuthoring)?;
        let node_facts = node_metrics(&compiled);
        let remaining = remaining_limits_after(node_facts, limits)
            .map_err(NodeSceneConstructionRejection::Aggregate)?;
        let spatial = SpatialConstruction::measure(
            input.spatial,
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
                    NodeSceneConstructionRejection::NodeAuthoring(NodeAuthoringFailure::Semantic(
                        cause,
                    ))
                }
                StoreOutputStorageBuildError::Rejected(NodeSpatialSemanticError::Spatial(
                    cause,
                )) => NodeSceneConstructionRejection::SpatialAuthoring(
                    SpatialAuthoringFailure::Semantic(cause),
                ),
            })?;
        let appearance = AppearanceConstruction::measure(
            input.appearance,
            input.profile.resource_snapshots(),
            remaining,
            &mut ScopedAuthoringControl::new(execution),
        )
        .map_err(NodeSceneConstructionRejection::AppearanceAuthoring)?;
        let appearance_facts = appearance_metrics(&appearance);
        let remaining = remaining_limits_after(appearance_facts, remaining)
            .map_err(NodeSceneConstructionRejection::Aggregate)?;
        let appearance = retain_appearance(execution, appearance)?;
        Ok(Self {
            input,
            limits,
            remaining,
            appearance,
            nodes,
            spatial,
            compiled,
            #[cfg(test)]
            faults: NodeSceneBuildFaults::none(),
        })
    }
}

fn build_scene_head<'input, O, PP, U, D>(
    execution: &mut StoreOutputExecution<'_, O, PP, U, D>,
    input: SceneCommonInput<'input>,
    limits: SceneValidationLimits,
) -> Result<SceneHead<'input, O, D>, SceneConstructionRejection<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
{
    SceneHead::build(execution, input, limits)
}

/// Finishes the actual table owners and validates them under the original operation.
pub fn finish_scene_tail<O, PP, U, D>(
    execution: &mut StoreOutputExecution<'_, O, PP, U, D>,
    head: SceneHead<'_, O, D>,
    geometry: SceneGeometryOutput,
    validation_phase: PP,
    validation_unit: U,
) -> Result<SceneCandidate, SceneTailRejection<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
{
    let SceneHead {
        input,
        limits,
        compiled,
        spatial,
        nodes,
        appearance,
        #[cfg(test)]
        faults,
        ..
    } = head;
    let SceneGeometryOutput {
        geometry,
        remaining,
    } = geometry;
    let deformation = DeformationConstruction::measure(
        input.deformation,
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
        input.animations,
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
                            StoreOutputStorageBuildError::Runtime(
                                super::super::geometry::map_build(cause),
                            )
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
        input.profile,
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
    let tables = SceneTables {
        nodes,
        spatial,
        appearance,
        geometry,
        deformation,
        animation,
        profile,
    };
    execution
        .report_progress(validation_phase, validation_unit, 0, None)
        .map_err(StoreRuntimeError::from)
        .map_err(SceneConstructionRejection::central_interrupted)?;
    #[cfg(test)]
    if faults.panic_relations {
        panic!("injected relation-validation panic");
    }
    validate_scene_relations(execution, &tables, limits, construction_work)
        .map_err(|failure| SceneTailRejection(SceneTailFailure::Relations(failure)))?;
    Ok(SceneCandidate {
        candidate: NodeSceneCandidate::from_tables(tables),
        origin: execution.origin(),
    })
}
