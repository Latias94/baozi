use baozi_operation::{OperationOwner, StorePlanError};
use thiserror::Error;

use super::super::{SceneEvidenceCounts, SceneStorage};
use super::profile::{NodeSceneEditProfilePlan, ProfileEditTargets};
use crate::canonical_scene::store::typed_storage::edit::selected::GeometrySelectionPlan;
use crate::canonical_scene::store::typed_storage::edit::space::SceneSpacePlan;

/// Every immutable cardinality needed to plan later operation-owned materialization.
pub(super) fn profile_plan<'view, 'scene, 'input, O: OperationOwner, D: Copy>(
    input: &SceneStorage,
    targets: ProfileEditTargets<'view, 'scene, 'input, O, D>,
    poll: &mut impl FnMut() -> Result<(), NodeSceneEditPlanError<D>>,
) -> Result<NodeSceneEditProfilePlan<'view, 'scene, 'input, O, D>, NodeSceneEditPlanError<D>> {
    let output = SceneEvidenceCounts::from_tables(&input.tables).ok_or(
        NodeSceneEditPlanError::InvalidSource {
            reason: "source Scene lengths exceed the canonical count domain",
        },
    )?;
    NodeSceneEditProfilePlan::try_new(input, targets, output, poll)
}

pub(super) struct BoundSelectedGeometryEdit<'scene, 'input, O: OperationOwner, D: Copy> {
    pub(super) input: &'scene SceneStorage,
    pub(super) geometry: GeometrySelectionPlan<'scene, 'input, O, D>,
}

pub(super) struct BoundSpaceEdit<'scene, O: OperationOwner, D: Copy> {
    pub(super) input: &'scene SceneStorage,
    pub(super) space: SceneSpacePlan<'scene>,
    pub(super) profile: NodeSceneEditProfilePlan<'scene, 'scene, 'scene, O, D>,
}

impl<'scene, O: OperationOwner, D: Copy> BoundSpaceEdit<'scene, O, D> {
    pub(super) fn try_new(
        input: &'scene SceneStorage,
        space: SceneSpacePlan<'scene>,
        poll: &mut impl FnMut() -> Result<(), NodeSceneEditPlanError<D>>,
    ) -> Result<Self, NodeSceneEditPlanError<D>> {
        let profile = profile_plan(input, ProfileEditTargets::Space, poll)?;
        Ok(Self {
            input,
            space,
            profile,
        })
    }
}

#[derive(Debug, Error)]
pub(in crate::canonical_scene::store) enum NodeSceneEditPlanError<D> {
    #[error("validated node Scene cannot support the requested edit: {reason}")]
    InvalidSource { reason: &'static str },
    #[error("node Scene edit could not seal its output validation plan")]
    ValidationPlan(#[from] StorePlanError),
    #[error("Scene edit semantic planning was interrupted")]
    Runtime(#[from] baozi_operation::StoreRuntimeError<D>),
}
