//! Source-error-independent construction around the typed geometry writer.

use std::fmt;

use baozi_operation::__retained_store_integration::authority::{
    StoreOutputStorage, StoreOutputStorageBuildError,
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
    ProfileOwnerCatalog, ProfileOwnerCounts, ScopedAuthoringControl, SpatialAuthoringFailure,
    SpatialConstruction, animation_metrics, appearance_metrics, deformation_metrics,
    remaining_limits_after, spatial_metrics,
};
use crate::canonical_scene::store::typed_storage::animation::build::{
    AnimationConstruction, AnimationStorageBuildError,
};
use crate::canonical_scene::store::typed_storage::appearance::AppearanceStorage;
use crate::canonical_scene::store::typed_storage::deformation::EMPTY_DEFORMATION_READ;
use crate::canonical_scene::store::typed_storage::profile::construction::ProfileConstruction;
use crate::canonical_scene::store::typed_storage::spatial::SpatialStorage;
use crate::canonical_scene::store::typed_storage::{GeometryStorage, NodeStorage, SceneTables};

use super::super::appearance::retain_appearance;
use super::super::deformation::retain_deformation;
use super::super::node_spatial::{retain_nodes, retain_spatial};
use super::super::profile::retain_profile;
use super::super::{NodeSceneConstructionRejection, SceneBuiltTables};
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

/// The final common owners built before geometry.
pub struct SceneHead<'input> {
    input: SceneCommonInput<'input>,
    pub(super) remaining: SceneValidationLimits,
    appearance: AppearanceStorage,
    pub(super) nodes: NodeStorage,
    spatial: SpatialStorage,
}

/// The actual retained geometry owner and the limits left by its construction.
pub struct SceneGeometryOutput {
    pub(super) geometry: GeometryStorage,
    pub(super) remaining: SceneValidationLimits,
}

/// One concrete, source-error-independent construction head.
pub type SceneHeadFunction<O, PP, U, D> = for<'input, 'borrow, 'storage, 'op> fn(
    &'borrow mut StoreOutputStorage<'storage, 'op, O, PP, U, D>,
    SceneCommonInput<'input>,
    SceneValidationLimits,
) -> Result<
    SceneHead<'input>,
    SceneConstructionRejection<D>,
>;

/// One concrete, source-error-independent construction and validation tail.
pub type SceneTailFunction<O, PP, U, D> = for<'input, 'borrow, 'storage, 'op> fn(
    &'borrow mut StoreOutputStorage<'storage, 'op, O, PP, U, D>,
    SceneHead<'input>,
    SceneGeometryOutput,
) -> Result<
    SceneBuiltTables,
    SceneConstructionRejection<D>,
>;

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

impl<'input> SceneHead<'input> {
    pub(super) fn appearance_material_count(&self) -> u32 {
        // The appearance storage plan fits every row count in u32.
        self.appearance.rows.materials.len() as u32
    }

    /// Builds spatial and final authored-order nodes without a retained graph compiler.
    pub fn build<O, PP, U, D>(
        execution: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
        input: SceneCommonInput<'input>,
        limits: SceneValidationLimits,
    ) -> Result<Self, SceneConstructionRejection<D>>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        D: Copy + fmt::Debug + Send + Sync + 'static,
    {
        let spatial = SpatialConstruction::measure(
            input.spatial,
            limits,
            &mut ScopedAuthoringControl::new(execution.execution()),
        )
        .map_err(NodeSceneConstructionRejection::SpatialAuthoring)?;
        let spatial_facts = spatial_metrics(&spatial);
        let remaining = remaining_limits_after(spatial_facts, limits)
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
        let (nodes, node_facts) = retain_nodes(execution, input.nodes, &spatial, remaining)?;
        let remaining = remaining_limits_after(node_facts, remaining)
            .map_err(NodeSceneConstructionRejection::Aggregate)?;
        let appearance = AppearanceConstruction::measure(
            input.appearance,
            input.profile.resources(),
            remaining,
            &mut ScopedAuthoringControl::new(execution.execution()),
        )
        .map_err(NodeSceneConstructionRejection::AppearanceAuthoring)?;
        let appearance_facts = appearance_metrics(&appearance);
        let remaining = remaining_limits_after(appearance_facts, remaining)
            .map_err(NodeSceneConstructionRejection::Aggregate)?;
        let appearance = retain_appearance(execution, appearance)?;
        Ok(Self {
            input,
            remaining,
            appearance,
            nodes,
            spatial,
        })
    }
}

fn build_scene_head<'input, O, PP, U, D>(
    execution: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
    input: SceneCommonInput<'input>,
    limits: SceneValidationLimits,
) -> Result<SceneHead<'input>, SceneConstructionRejection<D>>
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
    execution: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
    head: SceneHead<'_>,
    geometry: SceneGeometryOutput,
) -> Result<SceneBuiltTables, SceneConstructionRejection<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
{
    let SceneHead {
        input,
        spatial,
        nodes,
        appearance,
        ..
    } = head;
    let SceneGeometryOutput {
        geometry,
        remaining,
    } = geometry;
    let (deformation, remaining) = if input.deformation.is_empty() {
        (None, remaining)
    } else {
        let construction = DeformationConstruction::measure(
            input.deformation,
            &geometry,
            nodes.authored_node_count(),
            remaining,
            &mut ScopedAuthoringControl::new(execution.execution()),
        )
        .map_err(NodeSceneConstructionRejection::DeformationAuthoring)?;
        let remaining = remaining_limits_after(deformation_metrics(&construction), remaining)
            .map_err(NodeSceneConstructionRejection::Aggregate)?;
        (
            Some(retain_deformation(execution, construction)?),
            remaining,
        )
    };
    let deformation_read = deformation
        .as_ref()
        .map(AsRef::as_ref)
        .unwrap_or(&EMPTY_DEFORMATION_READ);
    let (animation, remaining) = if input.animations.is_empty() {
        (None, remaining)
    } else {
        let construction = AnimationConstruction::measure(
            input.animations,
            remaining,
            &mut ScopedAuthoringControl::new(execution.execution()),
        )
        .map_err(NodeSceneConstructionRejection::AnimationAuthoring)?;
        let remaining = remaining_limits_after(animation_metrics(&construction), remaining)
            .map_err(NodeSceneConstructionRejection::Aggregate)?;
        let animation = execution
            .build_unique(
                construction.capacities().map_err(StoreRuntimeError::Plan)?,
                construction.name_bytes() as u64,
                |storage| {
                    construction
                        .build(
                            nodes.authored_node_count(),
                            &geometry,
                            deformation_read,
                            storage.execution(),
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
        (Some(animation), remaining)
    };
    let animation_read = animation.as_ref().map(AsRef::as_ref);
    let count = |value: usize| {
        u32::try_from(value).map_err(|_| {
            NodeSceneConstructionRejection::ProfileOwnerCatalog(
                crate::canonical_scene::store::production::ProfileOwnerCatalogError::AccountingOverflow,
            )
        })
    };
    let owners = ProfileOwnerCounts {
        nodes: count(nodes.authored_node_count())?,
        cameras: count(spatial.cameras.len())?,
        lights: count(spatial.lights.len())?,
        images: count(appearance.rows.images.len())?,
        samplers: count(appearance.rows.samplers.len())?,
        textures: count(appearance.rows.textures.len())?,
        texture_bindings: count(appearance.rows.bindings.len())?,
        materials: count(appearance.rows.materials.len())?,
        logical_meshes: count(geometry.logical_meshes().len())?,
        primitives: count(geometry.primitives().len())?,

        mesh_instances: count(geometry.mesh_instances().len())?,
        skins: count(deformation_read.skins.len())?,
        morph_definitions: count(deformation_read.morph_definitions.len())?,
        morph_deltas: count(deformation_read.morph_deltas.len())?,
        animation_clips: count(animation_read.map_or(0, |storage| storage.clips.len()))?,
        animation_channels: count(animation_read.map_or(0, |storage| storage.channels.len()))?,
    };
    let profile = ProfileConstruction::measure(
        input.profile,
        ProfileOwnerCatalog::new(&geometry, owners),
        remaining,
        &mut ScopedAuthoringControl::new(execution.execution()),
    )
    .map_err(NodeSceneConstructionRejection::ProfileAuthoring)?;
    let profile = retain_profile(execution, profile)?;
    let tables = SceneTables {
        nodes,
        spatial,
        appearance,
        geometry,
        deformation,
        animation,
        profile,
    };
    Ok(SceneBuiltTables::from_tables(tables))
}
