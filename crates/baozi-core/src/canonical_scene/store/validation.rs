//! Actual cross-table relations and their scoped algorithm storage.

use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::StoreOutputExecution;
use baozi_operation::{
    OperationOwner, ProgressPhase, ProgressUnit, StorePlanError, StoreRuntimeError,
};

use super::construction::node_scene::scratch::{
    ScopedSceneRelationScratch, envelope_bytes, relation_scratch_capacities,
};
use super::typed_storage::SceneTables;
use super::typed_storage::animation::validation::AnimationRelationError;
use super::typed_storage::appearance::error::AppearanceRelationError;
use super::typed_storage::deformation::relations::DeformationRelationError;
use super::typed_storage::geometry::relations::GeometryRelationError;
use super::typed_storage::spatial::SpatialRelationError;
use super::typed_storage::spatial::relations::validate_placement_relations;
use crate::SceneValidationLimits;

#[derive(Debug)]
pub(in crate::canonical_scene::store) enum SceneRelationFailure<E> {
    Runtime(E),
    Appearance(AppearanceRelationError),
    Geometry(GeometryRelationError),
    Deformation(DeformationRelationError),
    Animation(AnimationRelationError),
    Spatial(SpatialRelationError),
    Scratch { actual: u64, maximum: u64 },
    Invariant,
}

/// The caller emits its real Validate event before entering this function.
/// Sizing, initialization and relations use the original operation's narrowed work row.
pub(in crate::canonical_scene::store) fn validate_scene_relations<O, PP, U, D>(
    execution: &mut StoreOutputExecution<'_, O, PP, U, D>,
    tables: &SceneTables,
    limits: SceneValidationLimits,
) -> Result<(), SceneRelationFailure<StoreRuntimeError<D>>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    let deformation = tables
        .deformation
        .as_ref()
        .relation_requirements(execution)
        .map_err(|cause| SceneRelationFailure::Runtime(cause.into()))?
        .map_err(SceneRelationFailure::Deformation)?;
    let capacities = relation_scratch_capacities(tables, deformation)
        .map_err(|cause| SceneRelationFailure::Runtime(StoreRuntimeError::Plan(cause)))?;
    let bytes = envelope_bytes(&capacities).ok_or(SceneRelationFailure::Runtime(
        StoreRuntimeError::Plan(StorePlanError::SizeOverflow),
    ))?;
    if bytes > limits.max_scratch_bytes() {
        return Err(SceneRelationFailure::Scratch {
            actual: bytes,
            maximum: limits.max_scratch_bytes(),
        });
    }
    let mut owner = ScopedSceneRelationScratch::try_allocate(execution, capacities)
        .map_err(SceneRelationFailure::Runtime)?;
    if !owner
        .initialize(execution)
        .map_err(|cause| SceneRelationFailure::Runtime(cause.into()))?
    {
        return Err(SceneRelationFailure::Invariant);
    }
    let mut scratch = owner.view();
    macro_rules! relation {
        ($call:expr, $variant:ident) => {
            if !$call
                .map_err(|cause| SceneRelationFailure::Runtime(cause.into()))?
                .map_err(SceneRelationFailure::$variant)?
            {
                return Err(SceneRelationFailure::Invariant);
            }
        };
    }
    relation!(
        validate_placement_relations(
            tables.nodes.as_ref(),
            tables.spatial.as_ref(),
            scratch.camera_placements,
            scratch.light_placements,
            execution
        ),
        Spatial
    );
    relation!(
        tables
            .appearance
            .rows
            .as_ref()
            .validate_relations(execution),
        Appearance
    );
    relation!(
        tables.geometry.validate_relations(
            execution,
            tables.nodes.as_ref(),
            tables.appearance.rows.as_ref()
        ),
        Geometry
    );
    relation!(
        tables.deformation.as_ref().validate_relations(
            execution,
            tables.nodes.as_ref(),
            &tables.geometry,
            &mut scratch.deformation
        ),
        Deformation
    );
    relation!(
        tables.animation.as_ref().validate_relations(
            execution,
            tables.nodes.as_ref(),
            &tables.geometry,
            tables.deformation.as_ref(),
            &mut scratch.animation
        ),
        Animation
    );
    Ok(())
}
