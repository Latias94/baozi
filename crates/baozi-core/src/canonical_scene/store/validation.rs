//! Actual cross-table relations and their scoped algorithm storage.

use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::StoreOutputExecution;
use baozi_operation::{
    OperationOwner, ProgressPhase, ProgressUnit, StorePlanError, StoreRuntimeError,
};

use super::construction::node_scene::SceneEvidenceCounts;
use super::construction::node_scene::scratch::{
    ScopedSceneRelationScratch, envelope_bytes, initialization_work, relation_scratch_capacities,
};
use super::typed_storage::SceneTables;
use super::typed_storage::animation::validation::{AnimationRelationError, relation_work};
use super::typed_storage::appearance::error::AppearanceRelationError;
use super::typed_storage::appearance::relations::appearance_relation_work;
use super::typed_storage::deformation::error::{
    DeformationAuthoringLimit, DeformationAuthoringSemanticError,
};
use super::typed_storage::deformation::relations::DeformationRelationError;
use super::typed_storage::geometry::relations::{GeometryRelationError, geometry_relation_work};
use super::typed_storage::profile::relations::{ProfileRelationError, profile_relation_work};
use super::typed_storage::spatial::SpatialRelationError;
use super::typed_storage::spatial::relations::{
    spatial_relation_work, validate_placement_relations,
};
use crate::SceneValidationLimits;

#[derive(Debug)]
pub(in crate::canonical_scene::store) enum SceneRelationFailure<E> {
    Runtime(E),
    Appearance(AppearanceRelationError),
    Geometry(GeometryRelationError),
    Deformation(DeformationRelationError),
    Animation(AnimationRelationError),
    Profile(ProfileRelationError),
    Spatial(SpatialRelationError),
    Work { actual: u64, maximum: u64 },
    Scratch { actual: u64, maximum: u64 },
    Invariant,
}

/// The caller emits its real Validate event before entering this function.
/// Construction, sizing, initialization and relations share one cumulative Core work ceiling;
/// all actual effects still use the original operation's admission and completion counters.
pub(in crate::canonical_scene::store) fn validate_scene_relations<O, PP, U, P, D>(
    execution: &mut StoreOutputExecution<'_, O, PP, U, P, D>,
    tables: &SceneTables,
    limits: SceneValidationLimits,
    construction_work: u64,
) -> Result<(), SceneRelationFailure<StoreRuntimeError<P, D>>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + Debug + Send + Sync + 'static,
    D: Copy + Ord + Debug + Send + Sync + 'static,
{
    let maximum = limits.max_work();
    let counts = SceneEvidenceCounts::from_tables(tables)
        .and_then(SceneEvidenceCounts::profile_owner_layout)
        .ok_or(SceneRelationFailure::Invariant)?;
    let known_work = [
        spatial_relation_work(tables.nodes.as_ref(), tables.spatial.as_ref()),
        appearance_relation_work(tables.appearance.rows.as_ref()),
        geometry_relation_work(tables.geometry.as_ref()),
        relation_work(
            tables.animation.as_ref().clips.len(),
            tables.animation.as_ref().channels.len(),
        ),
        profile_relation_work(&tables.profile, counts),
    ]
    .into_iter()
    .try_fold(construction_work, |sum, work| sum.checked_add(work?))
    .ok_or(SceneRelationFailure::Runtime(StoreRuntimeError::Plan(
        StorePlanError::SizeOverflow,
    )))?;
    // These descriptor visits are inevitable before any data-sized CSR work. Reject a known
    // shortfall before executing that prefix; the later total includes actual scratch and groups.
    let sizing_floor = [
        tables.deformation.as_ref().logical_morphs.len(),
        tables.deformation.as_ref().primitives.len(),
    ]
    .into_iter()
    .try_fold(known_work, |sum, count| {
        sum.checked_add(u64::try_from(count).ok()?)
    })
    .ok_or(SceneRelationFailure::Runtime(StoreRuntimeError::Plan(
        StorePlanError::SizeOverflow,
    )))?;
    if sizing_floor > maximum {
        return Err(SceneRelationFailure::Work {
            actual: sizing_floor,
            maximum,
        });
    }
    let remaining = maximum - known_work;
    let deformation = tables
        .deformation
        .as_ref()
        .relation_requirements(execution, remaining)
        .map_err(|cause| SceneRelationFailure::Runtime(cause.into()))?
        .map_err(|cause| match cause {
            DeformationRelationError::Semantic(
                DeformationAuthoringSemanticError::LimitExceeded {
                    limit: DeformationAuthoringLimit::Work,
                    actual,
                    ..
                },
            ) => match known_work.checked_add(actual) {
                Some(actual) => SceneRelationFailure::Work { actual, maximum },
                None => SceneRelationFailure::Runtime(StoreRuntimeError::Plan(
                    StorePlanError::SizeOverflow,
                )),
            },
            cause => SceneRelationFailure::Deformation(cause),
        })?;
    let capacities = relation_scratch_capacities(tables, deformation)
        .map_err(|cause| SceneRelationFailure::Runtime(StoreRuntimeError::Plan(cause)))?;
    let work = [
        Some(deformation.sizing_work),
        initialization_work(&capacities),
        Some(deformation.relation_work()),
    ]
    .into_iter()
    .try_fold(known_work, |sum, work| sum.checked_add(work?))
    .ok_or(SceneRelationFailure::Runtime(StoreRuntimeError::Plan(
        StorePlanError::SizeOverflow,
    )))?;
    if work > maximum {
        return Err(SceneRelationFailure::Work {
            actual: work,
            maximum,
        });
    }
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
        tables.geometry.as_ref().validate_relations(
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
            tables.geometry.as_ref(),
            &mut scratch.deformation
        ),
        Deformation
    );
    relation!(
        tables.animation.as_ref().validate_relations(
            execution,
            tables.nodes.as_ref(),
            tables.geometry.as_ref(),
            tables.deformation.as_ref(),
            &mut scratch.animation
        ),
        Animation
    );
    relation!(
        tables.profile.validate_relations(execution, counts),
        Profile
    );
    Ok(())
}
