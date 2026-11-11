//! Core fixtures use the same direct operation and owned terminal snapshot as import.

use std::num::{NonZeroU32, NonZeroU64};

use baozi_operation::__retained_store_integration::authority::{
    RetainedStorage, RetainedStoreSharePlan, StoreExecutionPolicy,
};
use baozi_operation::{
    DimensionPolicy, LedgerLimits, LedgerSnapshot, OperationControl, PhysicalStorageAccount,
    StoreDimensionSemanticId, StoreKeyDomain, StorePhaseSemanticId, StoreSemanticCatalogId,
    StoreTerminalCause,
};

use crate::SceneValidationLimits;
use crate::identity::{ReservedSceneGeneration, SceneGenerationError, SceneGenerationId};

use super::super::super::production::SceneAuthoringBatch;
use super::super::{
    SceneConstructionError, SceneConstructionLimits, SceneConstructionPhase,
    SceneConstructionStartError, SceneConstructionUnit, SceneDirectOperation, final_progress,
};
use super::{
    NodeSceneBuildFaults, NodeSceneConstruction, NodeSceneConstructionRejection, SceneCandidate,
    SceneDirectCompletion, SceneStorage,
};

fn execution_plan(
    limits: SceneConstructionLimits,
) -> Result<
    (
        LedgerLimits<baozi_operation::StoreDimensionKey>,
        StoreExecutionPolicy<baozi_operation::StorePhaseKey, baozi_operation::StoreDimensionKey>,
    ),
    SceneConstructionStartError,
> {
    let catalog = StoreSemanticCatalogId::new(*b"baozi-core-scene", NonZeroU32::MIN);
    let domain = StoreKeyDomain::try_new(catalog)?;
    let phase = domain
        .try_admit_phase(StorePhaseSemanticId::new(catalog, NonZeroU64::MIN))
        .expect("fixture phase belongs to its new domain");
    let dimension = domain
        .try_admit_dimension(StoreDimensionSemanticId::new(catalog, NonZeroU64::MIN))
        .expect("fixture dimension belongs to its new domain");
    let ledger = LedgerLimits::new(
        limits.operation_live_bytes,
        [(
            dimension,
            DimensionPolicy::reservable_bytes(
                limits.attempted_work,
                limits.consumed_work,
                0,
                limits.dimension_live_bytes,
            ),
        )],
    )?;
    Ok((
        ledger,
        StoreExecutionPolicy {
            phase,
            work_dimension: dimension,
            scratch_dimension: dimension,
            retained_dimension: dimension,
            semantic_bytes_dimension: None,
        },
    ))
}

#[must_use = "the admitted Scene input must be materialized or deliberately dropped"]
pub(in crate::canonical_scene::store) struct NodeSceneTestTransaction<'input> {
    operation: SceneDirectOperation,
    construction: NodeSceneConstruction<'input>,
}

impl<'input> NodeSceneTestTransaction<'input> {
    pub(in crate::canonical_scene::store) fn with_account(
        account: PhysicalStorageAccount,
        limits: SceneConstructionLimits,
        input: SceneAuthoringBatch<'input>,
        validation_limits: SceneValidationLimits,
    ) -> Result<Self, SceneConstructionStartError> {
        Self::with_account_and_control(
            account,
            limits,
            OperationControl::default(),
            input,
            validation_limits,
        )
    }

    fn with_account_and_control(
        account: PhysicalStorageAccount,
        limits: SceneConstructionLimits,
        control: OperationControl<SceneConstructionPhase, SceneConstructionUnit>,
        input: SceneAuthoringBatch<'input>,
        validation_limits: SceneValidationLimits,
    ) -> Result<Self, SceneConstructionStartError> {
        let construction = NodeSceneConstruction::try_new(input, validation_limits)?;
        let (ledger, policy) = execution_plan(limits)?;
        let operation = SceneDirectOperation::try_new(
            control,
            ledger,
            &[policy.phase],
            account,
            RetainedStoreSharePlan::new(policy.work_dimension, policy.work_dimension),
            policy,
            policy.phase,
        )?;
        Ok(Self {
            operation,
            construction,
        })
    }

    pub(in crate::canonical_scene::store) fn with_account_and_cancellation(
        account: PhysicalStorageAccount,
        limits: SceneConstructionLimits,
        input: SceneAuthoringBatch<'input>,
        validation_limits: SceneValidationLimits,
        cancellation: impl baozi_operation::CancellationSignal,
    ) -> Result<Self, SceneConstructionStartError> {
        Self::with_account_and_control(
            account,
            limits,
            OperationControl::default().with_cancellation(cancellation),
            input,
            validation_limits,
        )
    }

    pub(in crate::canonical_scene::store) fn finish_draft(
        self,
    ) -> Result<NodeSceneDraftBuild, SceneConstructionError> {
        self.finish_draft_with_faults_and_observer(None, |_| {})
    }

    pub(super) fn finish_draft_with_observer(
        self,
        before_preflight: impl FnMut(&PhysicalStorageAccount),
    ) -> Result<NodeSceneDraftBuild, SceneConstructionError> {
        self.finish_draft_with_faults_and_observer(None, before_preflight)
    }

    pub(super) fn finish_draft_with_faults(
        self,
        faults: NodeSceneBuildFaults,
    ) -> Result<NodeSceneDraftBuild, SceneConstructionError> {
        self.finish_draft_with_faults_and_observer(Some(faults), |_| {})
    }

    fn finish_draft_with_faults_and_observer(
        self,
        faults: Option<NodeSceneBuildFaults>,
        mut before_preflight: impl FnMut(&PhysicalStorageAccount),
    ) -> Result<NodeSceneDraftBuild, SceneConstructionError> {
        let Self {
            mut operation,
            construction,
        } = self;
        before_preflight(operation.account());
        let result = operation.with_output_execution(|execution| {
            let candidate = match faults {
                Some(faults) => construction.materialize_inner(
                    execution,
                    SceneConstructionPhase::Validation,
                    SceneConstructionUnit::WorkUnits,
                    faults,
                ),
                None => construction.materialize(
                    execution,
                    SceneConstructionPhase::Validation,
                    SceneConstructionUnit::WorkUnits,
                ),
            }?;
            Ok::<_, super::SceneConstructionRejection>((candidate, execution.origin()))
        });
        before_preflight(operation.account());
        match result {
            Ok((candidate, origin)) => Ok(NodeSceneDraftBuild::Draft {
                owner: PendingNodeSceneDraft {
                    candidate: SceneCandidate { candidate, origin },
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
                        snapshot: finished.snapshot,
                        terminal_cause: finished.terminal_cause,
                        control_cause: finished.control_cause,
                    },
                })
            }
        }
    }
}

fn semantic_rejection(
    rejection: NodeSceneConstructionRejection,
) -> Option<NodeSceneConstructionRejection> {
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
        authoring_rejection: Option<NodeSceneConstructionRejection>,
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
    pub(in crate::canonical_scene::store) snapshot: RetainedStorage<
        LedgerSnapshot<baozi_operation::StorePhaseKey, baozi_operation::StoreDimensionKey>,
    >,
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
            snapshot,
            terminal_cause,
            control_cause,
        } = completed;
        match scene {
            Some(scene) => Self::Success(NodeSceneSuccessParts {
                scene: scene.into_node_scene(),
                report: NodeSceneSuccessReport {
                    snapshot,
                    terminal_cause,
                },
            }),
            None => Self::Rejected(SceneDirectCompletion {
                scene: None,
                snapshot,
                terminal_cause,
                control_cause,
            }),
        }
    }
}

pub(in crate::canonical_scene::store) struct SceneSpaceEditTestParts {
    pub(in crate::canonical_scene::store) scene: crate::ValidatedScene,
    pub(in crate::canonical_scene::store) report: SceneSpaceEditTestReport,
}

pub(in crate::canonical_scene::store) struct SceneSpaceEditTestReport {
    pub(in crate::canonical_scene::store) snapshot: RetainedStorage<
        LedgerSnapshot<baozi_operation::StorePhaseKey, baozi_operation::StoreDimensionKey>,
    >,
    pub(in crate::canonical_scene::store) terminal_cause: StoreTerminalCause,
    pub(in crate::canonical_scene::store) work_dimension: baozi_operation::StoreDimensionKey,
    pub(in crate::canonical_scene::store) evidence: super::edit::transaction::SceneEditEvidence,
}

/// Completes the actual direct space transaction and retains its real independent owners.
pub(in crate::canonical_scene::store) fn publish_space_edit_for_test(
    input: &crate::ValidatedScene,
    target: crate::space_conversion::TargetSpace,
    assumptions: Option<crate::space_conversion::TargetSpace>,
) -> SceneSpaceEditTestParts {
    use super::edit::transaction::{
        SceneEditTransaction, build_direct_scene_edit, resolve_scene_space_conversion,
    };

    let limits = SceneConstructionLimits {
        operation_live_bytes: u64::MAX,
        dimension_live_bytes: u64::MAX,
        attempted_work: u64::MAX,
        consumed_work: u64::MAX,
    };
    let (ledger, policy) = execution_plan(limits).expect("direct edit execution plan");
    let mut operation = SceneDirectOperation::try_new_derived(
        OperationControl::default(),
        ledger,
        &[policy.phase],
        input.as_node_scene().lineage(),
        RetainedStoreSharePlan::new(policy.work_dimension, policy.work_dimension),
        policy,
        policy.phase,
    )
    .expect("direct space edit startup");
    let resolved = resolve_scene_space_conversion(input, target, assumptions)
        .expect("direct space source resolution");
    assert!(
        !resolved.is_unchanged(),
        "the fixture must request a real space edit"
    );
    let candidate = build_direct_scene_edit(
        SceneEditTransaction::space(resolved, SceneValidationLimits::default()),
        &mut operation,
        policy.phase,
        policy.retained_dimension,
    )
    .expect("direct space materialization and central validation");
    let completed = candidate
        .complete_direct(operation, final_progress())
        .expect("direct space completion");
    let (scene, evidence) = completed
        .output
        .expect("the changed space fixture must return its Scene");
    SceneSpaceEditTestParts {
        scene,
        report: SceneSpaceEditTestReport {
            snapshot: completed.snapshot,
            terminal_cause: completed.terminal_cause,
            work_dimension: policy.work_dimension,
            evidence,
        },
    }
}
