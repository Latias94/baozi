use baozi_operation::StorePlanError;
use thiserror::Error;

use crate::provenance::{OperationIdentity, OperationKind};

use super::super::scratch::NodeSceneCentralValidationPlan;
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
    pub(super) fn try_from_usize(
        value: usize,
        quantity: &'static str,
    ) -> Result<Self, NodeSceneEditPlanError> {
        let u32_value =
            u32::try_from(value).map_err(|_| NodeSceneEditPlanError::SizeOverflow { quantity })?;
        Ok(Self {
            usize_value: value,
            u32_value,
        })
    }

    pub(super) fn try_from_u32(
        value: u32,
        quantity: &'static str,
    ) -> Result<Self, NodeSceneEditPlanError> {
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
/// Counts are fixed before an operation starts, so admission never has to rediscover
/// semantic shape or perform a fallible integer conversion after mutation begins.
#[derive(Clone, Copy)]
pub(super) struct NodeSceneEditFixedCounts<'scene> {
    pub(super) evidence: SceneEvidenceCounts,
    pub(super) central_validation_plan: NodeSceneCentralValidationPlan,
    pub(super) source_root_rows: CheckedCount,
    pub(super) profile: NodeSceneEditProfilePlan<'scene>,
}

impl<'scene> NodeSceneEditFixedCounts<'scene> {
    fn try_new_for_program(
        input: &SceneStorage,
        program: &NodeSceneEditProgram<'scene>,
        source_node_rows: usize,
        source_root_rows: usize,
        source_edge_rows: usize,
        poll: &mut impl FnMut() -> Result<(), NodeSceneEditPlanError>,
    ) -> Result<Self, NodeSceneEditPlanError> {
        let targets = match program {
            NodeSceneEditProgram::SelectedGeometry(plan) => ProfileEditTargets::Selection(*plan),
            NodeSceneEditProgram::ConvertSpace(plan) => {
                ProfileEditTargets::Space(plan.conversion())
            }
        };
        let source_evidence = input.proof.counts();
        // The concrete operation supplies the final domain counts before profile planning.
        let mut evidence = source_evidence;
        if let NodeSceneEditProgram::SelectedGeometry(plan) = program {
            evidence.attribute_count = plan.output_attribute_count();
        }
        let profile = NodeSceneEditProfilePlan::try_new(input, targets, evidence, poll)?;
        let counts = profile.output_counts;
        evidence.profile_segment_count = counts.segment_count;
        evidence.profile_provenance_count = counts.provenance_count;
        evidence.profile_operation_count = counts.operation_count;
        evidence.profile_parent_count = counts.parent_count;
        evidence.profile_owner_count = counts.owner_count;
        evidence.profile_attachment_count = counts.attachment_count;
        evidence.profile_metadata_entry_count = counts.metadata_entry_count;
        let source_central_validation = input.proof.central_validation_plan();
        let mut central_validation_plan = source_central_validation.try_rebind_profile_edit(
            evidence,
            counts,
            profile.maximum_depth,
        )?;
        let geometry_work = match program {
            NodeSceneEditProgram::SelectedGeometry(plan) => plan.validation_work(),
            NodeSceneEditProgram::ConvertSpace(plan) => plan.geometry().validation_work(),
        };
        central_validation_plan = central_validation_plan.try_rebind_geometry(
            input
                .read_geometry()
                .validation_work()
                .ok_or(StorePlanError::SizeOverflow)?,
            geometry_work,
        )?;

        let source_node_rows =
            CheckedCount::try_from_usize(source_node_rows, "source node row count")?;
        let source_root_rows =
            CheckedCount::try_from_usize(source_root_rows, "source root row count")?;
        let source_edge_rows =
            CheckedCount::try_from_usize(source_edge_rows, "source edge row count")?;
        let canonical_node_rows =
            CheckedCount::try_from_u32(evidence.node_count, "canonical node row count")?;
        let expected_canonical_node_rows = source_node_rows.as_usize().checked_add(1).ok_or(
            NodeSceneEditPlanError::SizeOverflow {
                quantity: "canonical node row count",
            },
        )?;
        require_count(
            canonical_node_rows.as_usize(),
            expected_canonical_node_rows,
            "canonical node count does not include exactly one synthetic root",
        )?;
        let partitioned_source_rows = source_root_rows
            .as_usize()
            .checked_add(source_edge_rows.as_usize())
            .ok_or(NodeSceneEditPlanError::SizeOverflow {
                quantity: "source root-edge partition",
            })?;
        require_count(
            partitioned_source_rows,
            source_node_rows.as_usize(),
            "source root and edge counts do not partition the source nodes",
        )?;

        Ok(Self {
            evidence,
            central_validation_plan,
            source_root_rows,
            profile,
        })
    }
}

/// Execution-local pairing of a sealed edit plan with its exact retained source.
pub(super) struct BoundPendingNodeSceneEdit<'scene> {
    _seal: BoundSourceSeal,
    pub(super) input: &'scene SceneStorage,
    pub(super) program: NodeSceneEditProgram<'scene>,
    pub(super) operation: OperationIdentity,
    pub(super) counts: NodeSceneEditFixedCounts<'scene>,
}

struct BoundSourceSeal;

impl<'scene> BoundPendingNodeSceneEdit<'scene> {
    pub(super) fn try_selected_geometry(
        input: &'scene SceneStorage,
        geometry: crate::canonical_scene::store::typed_storage::edit::selected::GeometrySelectionPlan<'scene>,
        options: crate::provenance::OptionsDigest,
        poll: &mut impl FnMut() -> Result<(), NodeSceneEditPlanError>,
    ) -> Result<Self, NodeSceneEditPlanError> {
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
        let proof = input.proof;
        let counts = NodeSceneEditFixedCounts::try_new_for_program(
            input,
            &program,
            proof.source_node_count(),
            proof.source_root_count(),
            proof.source_edge_count(),
            poll,
        )?;
        Ok(Self {
            _seal: BoundSourceSeal,
            input,
            program,
            operation: OperationIdentity::new(kind, options),
            counts,
        })
    }

    pub(super) fn try_space_conversion(
        input: &'scene SceneStorage,
        plan: SceneSpacePlan<'scene>,
        options: crate::provenance::OptionsDigest,
        poll: &mut impl FnMut() -> Result<(), NodeSceneEditPlanError>,
    ) -> Result<Self, NodeSceneEditPlanError> {
        if !plan.matches_source(&input.tables) {
            return Err(NodeSceneEditPlanError::InvalidSource {
                reason: "space conversion plan belongs to another Scene publication",
            });
        }
        let program = NodeSceneEditProgram::ConvertSpace(plan);
        let proof = input.proof;
        let counts = NodeSceneEditFixedCounts::try_new_for_program(
            input,
            &program,
            proof.source_node_count(),
            proof.source_root_count(),
            proof.source_edge_count(),
            poll,
        )?;
        Ok(Self {
            _seal: BoundSourceSeal,
            input,
            program,
            operation: OperationIdentity::new(OperationKind::Transform, options),
            counts,
        })
    }
}

#[derive(Debug, Error)]
pub(in crate::canonical_scene::store) enum NodeSceneEditPlanError {
    #[error("validated node Scene cannot support the requested edit: {reason}")]
    InvalidSource { reason: &'static str },
    #[error("node Scene edit size overflowed while computing {quantity}")]
    SizeOverflow { quantity: &'static str },
    #[error("node Scene edit could not seal its output validation plan")]
    ValidationPlan(#[from] StorePlanError),
    #[error("Scene edit semantic planning was interrupted")]
    Runtime(#[from] baozi_operation::StoreRuntimeError),
}

fn require_count(
    actual: usize,
    expected: usize,
    reason: &'static str,
) -> Result<(), NodeSceneEditPlanError> {
    if actual == expected {
        Ok(())
    } else {
        Err(NodeSceneEditPlanError::InvalidSource { reason })
    }
}
