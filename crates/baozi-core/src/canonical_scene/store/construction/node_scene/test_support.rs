//! Core fixtures use the same direct operation and compact resource facts as import.

use baozi_operation::__retained_store_integration::authority::StoreExecutionPolicy;
use baozi_operation::{
    DimensionPolicy, LedgerLimits, OperationControl, StoreResourceUsage, StoreRuntimeError,
    StoreTerminalCause,
};

use crate::SceneValidationLimits;
use crate::identity::{ReservedSceneGeneration, SceneGenerationError, SceneGenerationId};

use super::super::super::production::SceneAuthoringBatch;
use super::super::{
    SceneConstructionError, SceneConstructionLimits, SceneConstructionPhase,
    SceneConstructionStartError, SceneConstructionUnit, SceneDirectOperation, TestDimension,
    final_progress,
};
use super::{
    NodeSceneBuildFaults, NodeSceneConstruction, NodeSceneConstructionRejection, SceneCandidate,
    SceneCommonFunctions, SceneDirectCompletion, SceneStorage,
};

fn execution_plan(
    limits: SceneConstructionLimits,
) -> Result<(LedgerLimits<TestDimension>, StoreExecutionPolicy), SceneConstructionStartError> {
    let dimension: usize = 0;
    let ledger = LedgerLimits::new(
        limits.operation_live_bytes,
        [(
            TestDimension::SceneOutput,
            DimensionPolicy::reservable_bytes(
                limits.attempted_work,
                limits.consumed_work,
                limits.dimension_live_bytes,
            ),
        )]
        .into_iter(),
    )?;
    Ok((
        ledger,
        StoreExecutionPolicy {
            work_dimension: dimension,
            scratch_dimension: dimension,
            retained_dimension: dimension,
            semantic_bytes_dimension: None,
        },
    ))
}

#[must_use = "the admitted Scene input must be materialized or deliberately dropped"]
pub(in crate::canonical_scene::store) struct NodeSceneTestTransaction<'common, 'geometry, 'source> {
    operation: SceneDirectOperation,
    construction: NodeSceneConstruction<'common, 'geometry, 'source>,
}

impl<'common, 'geometry, 'source> NodeSceneTestTransaction<'common, 'geometry, 'source> {
    pub(in crate::canonical_scene::store) fn try_new(
        limits: SceneConstructionLimits,
        input: SceneAuthoringBatch<'common, 'geometry, 'source>,
        validation_limits: SceneValidationLimits,
    ) -> Result<Self, SceneConstructionStartError> {
        Self::with_control(
            limits,
            OperationControl::default(),
            input,
            validation_limits,
        )
    }

    fn with_control(
        limits: SceneConstructionLimits,
        control: OperationControl<SceneConstructionPhase, SceneConstructionUnit>,
        input: SceneAuthoringBatch<'common, 'geometry, 'source>,
        validation_limits: SceneValidationLimits,
    ) -> Result<Self, SceneConstructionStartError> {
        let construction = NodeSceneConstruction::try_new(input, validation_limits)?;
        let (ledger, policy) = execution_plan(limits)?;
        let operation = SceneDirectOperation::try_new(control, ledger, policy)?;
        Ok(Self {
            operation,
            construction,
        })
    }

    pub(in crate::canonical_scene::store) fn with_cancellation(
        limits: SceneConstructionLimits,
        input: SceneAuthoringBatch<'common, 'geometry, 'source>,
        validation_limits: SceneValidationLimits,
        cancellation: impl baozi_operation::CancellationSignal,
    ) -> Result<Self, SceneConstructionStartError> {
        Self::with_control(
            limits,
            OperationControl::default().with_cancellation(cancellation),
            input,
            validation_limits,
        )
    }

    pub(in crate::canonical_scene::store) fn finish_draft(
        self,
    ) -> Result<NodeSceneDraftBuild, SceneConstructionError> {
        self.finish_draft_with_optional_faults(None)
    }

    pub(super) fn finish_draft_with_faults(
        self,
        faults: NodeSceneBuildFaults,
    ) -> Result<NodeSceneDraftBuild, SceneConstructionError> {
        self.finish_draft_with_optional_faults(Some(faults))
    }

    fn finish_draft_with_optional_faults(
        self,
        faults: Option<NodeSceneBuildFaults>,
    ) -> Result<NodeSceneDraftBuild, SceneConstructionError> {
        let Self {
            mut operation,
            construction,
        } = self;
        let result = operation.with_output_execution(|execution| {
            construction
                .with_faults(faults.unwrap_or_else(NodeSceneBuildFaults::none))
                .materialize(
                    execution,
                    SceneCommonFunctions::core(),
                    SceneConstructionPhase::Validation,
                    SceneConstructionUnit::WorkUnits,
                )
        });
        match result {
            Ok(candidate) => Ok(NodeSceneDraftBuild::Draft {
                owner: PendingNodeSceneDraft {
                    candidate,
                    operation,
                },
            }),
            Err(rejection) => {
                let code = rejection.stable_code();
                let authoring_rejection = semantic_rejection(rejection.into_inner());
                let finished = operation.finish_without_output(Some(code), final_progress())?;
                Ok(NodeSceneDraftBuild::Failure {
                    authoring_rejection,
                    completed: SceneDirectCompletion {
                        scene: None,
                        resources: finished.resources,
                        terminal_cause: finished.terminal_cause,
                        control_cause: finished.control_cause,
                    },
                })
            }
        }
    }
}

fn semantic_rejection(
    rejection: NodeSceneConstructionRejection<StoreRuntimeError<TestDimension>>,
) -> Option<NodeSceneConstructionRejection<StoreRuntimeError<TestDimension>>> {
    use super::super::super::production::{
        AnimationAuthoringFailure, AppearanceAuthoringFailure, DeformationAuthoringFailure,
        GeometryAuthoringFailure, NodeAuthoringFailure, ProfileAuthoringFailure,
        SpatialAuthoringFailure,
    };
    match rejection {
        NodeSceneConstructionRejection::Materialization(_)
        | NodeSceneConstructionRejection::CentralValidation
        | NodeSceneConstructionRejection::CentralValidationInterrupted(_)
        | NodeSceneConstructionRejection::SpatialAuthoring(SpatialAuthoringFailure::Control(_))
        | NodeSceneConstructionRejection::NodeAuthoring(NodeAuthoringFailure::Control(_))
        | NodeSceneConstructionRejection::AppearanceAuthoring(
            AppearanceAuthoringFailure::Control(_),
        )
        | NodeSceneConstructionRejection::GeometryAuthoring(GeometryAuthoringFailure::Control(_))
        | NodeSceneConstructionRejection::DeformationAuthoring(
            DeformationAuthoringFailure::Control(_),
        )
        | NodeSceneConstructionRejection::AnimationAuthoring(AnimationAuthoringFailure::Control(
            _,
        ))
        | NodeSceneConstructionRejection::ProfileAuthoring(ProfileAuthoringFailure::Control(_)) => {
            None
        }
        rejection => Some(rejection),
    }
}

#[must_use = "the test draft owns its actual direct candidate or completed rejection"]
#[allow(
    clippy::large_enum_variant,
    reason = "fixtures retain the actual direct owners inline"
)]
pub(in crate::canonical_scene::store) enum NodeSceneDraftBuild {
    Draft {
        owner: PendingNodeSceneDraft,
    },
    Failure {
        authoring_rejection:
            Option<NodeSceneConstructionRejection<StoreRuntimeError<TestDimension>>>,
        completed: SceneDirectCompletion,
    },
}

pub(in crate::canonical_scene::store) struct PendingNodeSceneDraft {
    pub(super) candidate: SceneCandidate,
    pub(super) operation: SceneDirectOperation,
}

impl PendingNodeSceneDraft {
    pub(in crate::canonical_scene::store) fn complete_with_generation_source(
        self,
        reserve: impl FnOnce() -> Result<ReservedSceneGeneration, SceneGenerationError>,
    ) -> Result<NodeSceneConstructionTerminal, SceneConstructionError> {
        self.candidate
            .complete_direct_with_generation_source(self.operation, final_progress(), reserve)
            .map(NodeSceneConstructionTerminal::from_completion)
            .map_err(Into::into)
    }
}

impl NodeSceneDraftBuild {
    pub(in crate::canonical_scene::store) fn complete_for_test(
        self,
    ) -> Result<NodeSceneConstructionTerminal, SceneConstructionError> {
        self.complete_with_generation_source_for_test(SceneGenerationId::reserve)
    }

    pub(in crate::canonical_scene::store) fn complete_with_generation_source_for_test(
        self,
        reserve: impl FnOnce() -> Result<ReservedSceneGeneration, SceneGenerationError>,
    ) -> Result<NodeSceneConstructionTerminal, SceneConstructionError> {
        match self {
            Self::Draft { owner } => owner.complete_with_generation_source(reserve),
            Self::Failure { completed, .. } => {
                drop(reserve);
                Ok(NodeSceneConstructionTerminal::from_completion(completed))
            }
        }
    }
}

pub(in crate::canonical_scene::store) struct NodeSceneSuccessReport {
    pub(in crate::canonical_scene::store) resources: StoreResourceUsage,
    pub(in crate::canonical_scene::store) terminal_cause: StoreTerminalCause,
}

pub(in crate::canonical_scene::store) struct NodeSceneSuccessParts {
    pub(in crate::canonical_scene::store) scene: SceneStorage,
    pub(in crate::canonical_scene::store) report: NodeSceneSuccessReport,
}

#[allow(
    clippy::large_enum_variant,
    reason = "fixtures move the actual Scene or direct terminal owners"
)]
pub(in crate::canonical_scene::store) enum NodeSceneConstructionTerminal {
    Success(NodeSceneSuccessParts),
    Rejected(SceneDirectCompletion),
}

impl NodeSceneConstructionTerminal {
    pub(super) fn from_completion(completed: SceneDirectCompletion) -> Self {
        let SceneDirectCompletion {
            scene,
            resources,
            terminal_cause,
            control_cause,
        } = completed;
        match scene {
            Some(scene) => Self::Success(NodeSceneSuccessParts {
                scene: scene.into_node_scene(),
                report: NodeSceneSuccessReport {
                    resources,
                    terminal_cause,
                },
            }),
            None => Self::Rejected(SceneDirectCompletion {
                scene: None,
                resources,
                terminal_cause,
                control_cause,
            }),
        }
    }
}

pub(in crate::canonical_scene::store) struct SceneSpaceEditTestReport {
    pub(in crate::canonical_scene::store) resources: StoreResourceUsage,
    pub(in crate::canonical_scene::store) terminal_cause: StoreTerminalCause,
    pub(in crate::canonical_scene::store) evidence:
        super::edit::transaction::SceneSpaceConversionEvidence,
}

/// Completes the actual direct space transaction and retains its real independent owners.
pub(in crate::canonical_scene::store) fn publish_space_edit_for_test(
    input: &mut crate::ValidatedScene,
    target: crate::space_conversion::TargetSpace,
    assumptions: Option<crate::space_conversion::TargetSpace>,
) -> SceneSpaceEditTestReport {
    use super::edit::transaction::SceneEditTransaction;

    let limits = SceneConstructionLimits {
        operation_live_bytes: u64::MAX,
        dimension_live_bytes: u64::MAX,
        attempted_work: u64::MAX,
        consumed_work: u64::MAX,
    };
    let ledger = LedgerLimits::with_evidence_byte_limit(
        limits.operation_live_bytes,
        baozi_operation::DEFAULT_LEDGER_EVIDENCE_BYTE_LIMIT,
        [(
            TestDimension::SceneOutput,
            DimensionPolicy::reservable_bytes(
                limits.attempted_work,
                limits.consumed_work,
                limits.dimension_live_bytes,
            ),
        )]
        .into_iter(),
    )
    .expect("direct edit execution plan");
    let policy = StoreExecutionPolicy {
        work_dimension: 0,
        scratch_dimension: 0,
        retained_dimension: 0,
        semantic_bytes_dimension: None,
    };
    let operation = SceneDirectOperation::try_new(OperationControl::default(), ledger, policy)
        .expect("direct space edit startup");
    let mut operation = SceneEditTransaction::from_operation(input, operation);
    let candidate = operation
        .build_space(target, assumptions, SceneValidationLimits::default())
        .expect("direct space materialization and central validation")
        .expect("the fixture must request a real space edit");
    let completed = operation
        .complete_space(candidate, final_progress())
        .expect("direct space completion");
    let evidence = completed
        .evidence
        .expect("the accepted space fixture must return its evidence");
    SceneSpaceEditTestReport {
        resources: completed.resources,
        terminal_cause: completed.terminal_cause,
        evidence,
    }
}
