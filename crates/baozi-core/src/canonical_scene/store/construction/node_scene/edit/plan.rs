use baozi_operation::StorePlanError;
use thiserror::Error;

use crate::provenance::{OperationIdentity, OperationKind};

use super::super::{SceneEvidenceCounts, SceneStorage};
use super::profile::{NodeSceneEditProfilePlan, ProfileEditTargets};
use crate::canonical_scene::store::typed_storage::edit::space::SceneSpacePlan;

/// A count proven to fit both retained-store plans and canonical `u32` fields.
#[derive(Debug, Clone, Copy)]
pub(super) struct CheckedCount {
    usize_value: usize,
    u32_value: u32,
}

impl CheckedCount {
    pub(super) fn try_from_usize<D>(
        value: usize,
        quantity: &'static str,
    ) -> Result<Self, NodeSceneEditPlanError<D>> {
        let u32_value =
            u32::try_from(value).map_err(|_| NodeSceneEditPlanError::SizeOverflow { quantity })?;
        Ok(Self {
            usize_value: value,
            u32_value,
        })
    }

    pub(super) fn try_from_u32<D>(
        value: u32,
        quantity: &'static str,
    ) -> Result<Self, NodeSceneEditPlanError<D>> {
        let usize_value = usize::try_from(value)
            .map_err(|_| NodeSceneEditPlanError::SizeOverflow { quantity })?;
        Ok(Self {
            usize_value,
            u32_value: value,
        })
    }

    pub(super) const fn as_usize(self) -> usize {
        self.usize_value
    }

    pub(super) const fn as_u32(self) -> u32 {
        self.u32_value
    }
}

/// The exact authored mutation consumed by one retained node-Scene edit transaction.
///
/// Keeping the program concrete and closed makes every new edit kind update planning,
/// materialization, validation, remapping, and provenance together. It deliberately does not use
/// a backend trait or an arbitrary payload.
#[allow(
    clippy::large_enum_variant,
    reason = "the closed source-bound program retains its typed plans inline"
)]
pub(super) enum NodeSceneEditProgram<'scene> {
    SelectedGeometry(
        crate::canonical_scene::store::typed_storage::edit::selected::GeometrySelectionPlan<'scene>,
    ),
    ConvertSpace(SceneSpacePlan<'scene>),
}

/// Every immutable cardinality needed to plan later operation-owned materialization.
///
fn profile_plan<'scene, D>(
    input: &SceneStorage,
    program: &NodeSceneEditProgram<'scene>,
    poll: &mut impl FnMut() -> Result<(), NodeSceneEditPlanError<D>>,
) -> Result<NodeSceneEditProfilePlan<'scene>, NodeSceneEditPlanError<D>> {
    let targets = match program {
        NodeSceneEditProgram::SelectedGeometry(plan) => ProfileEditTargets::Selection(*plan),
        NodeSceneEditProgram::ConvertSpace(plan) => ProfileEditTargets::Space(plan.conversion()),
    };
    let mut output = SceneEvidenceCounts::from_tables(&input.tables).ok_or(
        NodeSceneEditPlanError::InvalidSource {
            reason: "source Scene lengths exceed the canonical count domain",
        },
    )?;
    if let NodeSceneEditProgram::SelectedGeometry(plan) = program {
        output.attribute_count = plan.output_attribute_count();
    }
    NodeSceneEditProfilePlan::try_new(input, targets, output, poll)
}

/// Execution-local pairing of a sealed edit plan with its exact retained source.
pub(super) struct BoundPendingNodeSceneEdit<'scene> {
    _seal: BoundSourceSeal,
    pub(super) input: &'scene SceneStorage,
    pub(super) program: NodeSceneEditProgram<'scene>,
    pub(super) operation: OperationIdentity,
    pub(super) profile: NodeSceneEditProfilePlan<'scene>,
}

struct BoundSourceSeal;

impl<'scene> BoundPendingNodeSceneEdit<'scene> {
    pub(super) fn try_selected_geometry<D>(
        input: &'scene SceneStorage,
        geometry: crate::canonical_scene::store::typed_storage::edit::selected::GeometrySelectionPlan<'scene>,
        options: crate::provenance::OptionsDigest,
        poll: &mut impl FnMut() -> Result<(), NodeSceneEditPlanError<D>>,
    ) -> Result<Self, NodeSceneEditPlanError<D>> {
        if !std::ptr::eq(geometry.source_geometry(), input.read_geometry()) {
            return Err(NodeSceneEditPlanError::InvalidSource {
                reason: "selected geometry plan belongs to another Scene publication",
            });
        }
        let kind = if geometry.changes_fields() {
            OperationKind::Generated
        } else {
            OperationKind::Split
        };
        let program = NodeSceneEditProgram::SelectedGeometry(geometry);
        let profile = profile_plan(input, &program, poll)?;
        Ok(Self {
            _seal: BoundSourceSeal,
            input,
            program,
            operation: OperationIdentity::new(kind, options),
            profile,
        })
    }

    pub(super) fn try_space_conversion<D>(
        input: &'scene SceneStorage,
        plan: SceneSpacePlan<'scene>,
        options: crate::provenance::OptionsDigest,
        poll: &mut impl FnMut() -> Result<(), NodeSceneEditPlanError<D>>,
    ) -> Result<Self, NodeSceneEditPlanError<D>> {
        if !plan.matches_source(&input.tables) {
            return Err(NodeSceneEditPlanError::InvalidSource {
                reason: "space conversion plan belongs to another Scene publication",
            });
        }
        let program = NodeSceneEditProgram::ConvertSpace(plan);
        let profile = profile_plan(input, &program, poll)?;
        Ok(Self {
            _seal: BoundSourceSeal,
            input,
            program,
            operation: OperationIdentity::new(OperationKind::Transform, options),
            profile,
        })
    }
}

#[derive(Debug, Error)]
pub(in crate::canonical_scene::store) enum NodeSceneEditPlanError<D> {
    #[error("validated node Scene cannot support the requested edit: {reason}")]
    InvalidSource { reason: &'static str },
    #[error("node Scene edit size overflowed while computing {quantity}")]
    SizeOverflow { quantity: &'static str },
    #[error("node Scene edit could not seal its output validation plan")]
    ValidationPlan(#[from] StorePlanError),
    #[error("Scene edit semantic planning was interrupted")]
    Runtime(#[from] baozi_operation::StoreRuntimeError<D>),
}
