//! Actual cross-table relations and their scoped algorithm storage.

use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::StoreOutputExecution;
use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError};

use super::construction::node_scene::scratch::{
    ScopedSceneRelationScratch, relation_scratch_capacities,
};
use super::typed_storage::SceneTables;
use super::typed_storage::animation::validation::AnimationRelationError;
use super::typed_storage::deformation::relations::{
    DeformationRelationError, DeformationRelationRequirements,
};
use super::typed_storage::spatial::SpatialRelationError;
use super::typed_storage::spatial::relations::validate_placement_relations;
use crate::SceneValidationLimits;

#[derive(Debug)]
pub(in crate::canonical_scene::store) enum SceneRelationFailure<E> {
    Runtime(E),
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
    // The node writer checks every attachment against the destination spatial rows.
    let has_spatial = !tables.spatial.cameras.is_empty() || !tables.spatial.lights.is_empty();
    let deformation = tables.deformation.as_ref().map(AsRef::as_ref);
    let animation = tables.animation.as_ref().map(AsRef::as_ref);
    if !has_spatial && deformation.is_none() && animation.is_none() {
        return Ok(());
    }
    let deformation_requirements = if let Some(deformation) = deformation {
        deformation
            .relation_requirements(execution)
            .map_err(|cause| SceneRelationFailure::Runtime(cause.into()))?
            .map_err(SceneRelationFailure::Deformation)?
    } else {
        DeformationRelationRequirements::default()
    };
    let (capacities, bytes) = relation_scratch_capacities(tables, deformation_requirements)
        .map_err(|cause| SceneRelationFailure::Runtime(StoreRuntimeError::Plan(cause)))?;
    if bytes > limits.max_scratch_bytes() {
        return Err(SceneRelationFailure::Scratch {
            actual: bytes,
            maximum: limits.max_scratch_bytes(),
        });
    }
    let reservation = execution
        .reserve(bytes)
        .map_err(|cause| SceneRelationFailure::Runtime(cause.into()))?;
    let mut owner = ScopedSceneRelationScratch::try_allocate(execution, capacities, reservation)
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
    if has_spatial {
        relation!(
            validate_placement_relations(
                &tables.nodes,
                &tables.spatial,
                scratch.camera_placements,
                scratch.light_placements,
                execution
            ),
            Spatial
        );
    }
    if let Some(deformation) = deformation {
        relation!(
            deformation.validate_relations(
                execution,
                &tables.nodes,
                &tables.geometry,
                &mut scratch.deformation
            ),
            Deformation
        );
    }
    if let Some(animation) = animation {
        relation!(
            animation.validate_relations(
                execution,
                &tables.nodes,
                &tables.geometry,
                tables.deformation_read(),
                &mut scratch.animation
            ),
            Animation
        );
    }
    Ok(())
}
