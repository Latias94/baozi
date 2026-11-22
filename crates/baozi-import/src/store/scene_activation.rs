use baozi_core::__scene_integration::integration::{
    SceneBuiltTables, SceneCandidate, SceneCommonFunctions, SceneCommonInput, SceneConstruction,
    SceneConstructionRejection, SceneGeometryOutput, SceneHead, finish_scene_tail,
};
use baozi_operation::__retained_store_integration::authority::StoreOutputStorage;
use baozi_operation::{ControlCause, FinalProgress, LedgerCause, StoreRuntimeError};

use crate::ledger::{
    ImportDimension, ImportOperationOwner, ImportProgressPhase, ImportProgressUnit,
    ImportResourceUsage,
};

use super::{
    ImportStoreActivationError, ImportStoreFailureCauseAuthority, ImportStoreHostError,
    ImportStoreOperation, ImportStoreSessionData, ImportStoreSessionOwner,
    ImportStoreTerminalOutcome,
};

#[cfg(test)]
mod transition_tests;

pub(super) const IMPORT_SCENE_NOT_SUBMITTED_CODE: u32 = 0x494d_0002;
const IMPORT_SCENE_DUPLICATE_CODE: u32 = 0x494d_0003;
const IMPORT_SCENE_PARSER_REJECTED_CODE: u32 = 0x494d_0004;

type ImportSceneStorage<'borrow, 'op> = StoreOutputStorage<
    'borrow,
    'op,
    ImportOperationOwner,
    ImportProgressPhase,
    ImportProgressUnit,
    ImportDimension,
>;

const IMPORT_SCENE_COMMON: SceneCommonFunctions<
    ImportOperationOwner,
    ImportProgressPhase,
    ImportProgressUnit,
    ImportDimension,
> = SceneCommonFunctions::new(build_scene_head, finish_import_scene_tail);

fn build_scene_head<'input>(
    execution: &mut ImportSceneStorage<'_, '_>,
    input: SceneCommonInput<'input>,
    limits: baozi_core::SceneValidationLimits,
) -> Result<SceneHead<'input>, SceneConstructionRejection<ImportDimension>> {
    SceneHead::build(execution, input, limits)
}

fn finish_import_scene_tail(
    execution: &mut ImportSceneStorage<'_, '_>,
    head: SceneHead<'_>,
    geometry: SceneGeometryOutput,
) -> Result<SceneBuiltTables, SceneConstructionRejection<ImportDimension>> {
    finish_scene_tail(execution, head, geometry)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImportParserOutcome {
    Accepted,
    Rejected,
}

/// Only core can construct the candidate or access its private tables and proof.
#[allow(clippy::large_enum_variant)]
pub(super) enum ImportPendingScene {
    Unsubmitted,
    Materializing,
    Candidate(SceneCandidate),
    Rejected {
        code: u32,
        control_cause: Option<ControlCause>,
        cause_authority: ImportStoreFailureCauseAuthority,
        completed_boundary: Option<ImportStoreSceneBoundary>,
    },
}

/// The same operation and candidate move together after parser scratch has been destroyed.
pub(crate) struct ImportStoreFinish {
    operation: ImportStoreOperation,
    pending: ImportPendingScene,
    outcome: ImportParserOutcome,
    duplicate: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImportStoreSceneBoundary {
    DraftBuilt,
    Validated,
}

const fn scene_final_progress() -> FinalProgress<ImportProgressPhase, ImportProgressUnit> {
    FinalProgress::new(
        ImportProgressPhase::Finalize,
        ImportProgressUnit::CanonicalItems,
        1,
    )
}

#[allow(clippy::result_large_err)]
impl ImportStoreSessionOwner {
    pub(crate) fn completed_scene_boundary(&self) -> Option<ImportStoreSceneBoundary> {
        match &self.storage[0].pending {
            ImportPendingScene::Candidate(_) => Some(ImportStoreSceneBoundary::Validated),
            ImportPendingScene::Rejected {
                completed_boundary, ..
            } => *completed_boundary,
            ImportPendingScene::Unsubmitted | ImportPendingScene::Materializing => None,
        }
    }

    pub(crate) fn submit_scene<E: Copy>(
        &mut self,
        construction: SceneConstruction<'_, '_, '_, E>,
    ) -> Result<(), ImportStoreActivationError<E>> {
        let data = &mut self.storage[0];
        if !matches!(data.pending, ImportPendingScene::Unsubmitted) {
            data.submission_rejected.set(true);
            return Err(ImportStoreActivationError::StoreUnavailable(
                ImportStoreHostError::OperationConsumed,
            ));
        }
        // An unwinding construction leaves this concrete state permanently ineligible for success.
        data.pending = ImportPendingScene::Materializing;
        match data.operation.with_output_execution(|execution| {
            construction.materialize(
                execution,
                IMPORT_SCENE_COMMON,
                ImportProgressPhase::Validate,
                ImportProgressUnit::WorkUnits,
            )
        }) {
            Ok(candidate) => {
                data.pending = ImportPendingScene::Candidate(candidate);
                Ok(())
            }
            Err(rejection) => {
                // Preserve the actual rejection before later parser work or terminal control.
                data.operation
                    .record_requested_failure(rejection.stable_code());
                let detail = rejection.scene_validation_error();
                let source_error = rejection.source_error();
                let control_cause = rejection.control_cause().cloned();
                let runtime_cause = match rejection.runtime_error() {
                    Some(StoreRuntimeError::Ledger(cause)) => {
                        Some(ImportStoreActivationError::Ledger(cause.clone()))
                    }
                    Some(
                        cause @ (StoreRuntimeError::AllocationFailed
                        | StoreRuntimeError::BatchAllocationFailed),
                    ) => Some(ImportStoreActivationError::Allocation(cause.clone())),
                    _ => None,
                };
                let cause_authority =
                    match (detail, runtime_cause.is_some(), source_error.is_some()) {
                        (_, _, true) => ImportStoreFailureCauseAuthority::OriginalImport,
                        (Some(detail), _, false) => {
                            ImportStoreFailureCauseAuthority::SceneValidation(detail)
                        }
                        (None, true, false) => ImportStoreFailureCauseAuthority::OriginalImport,
                        (None, false, false) => ImportStoreFailureCauseAuthority::OperationTerminal,
                    };
                data.pending = ImportPendingScene::Rejected {
                    code: rejection.stable_code(),
                    control_cause: control_cause.clone(),
                    cause_authority,
                    completed_boundary: rejection
                        .is_draft_built()
                        .then_some(ImportStoreSceneBoundary::DraftBuilt),
                };
                Err(if let Some(cause) = control_cause {
                    ImportStoreActivationError::Control(cause)
                } else if let Some(detail) = detail {
                    ImportStoreActivationError::SceneValidation(detail)
                } else if let Some(cause) = runtime_cause {
                    cause
                } else if let Some(cause) = source_error {
                    ImportStoreActivationError::Source(cause)
                } else if rejection.is_authoring_rejection() {
                    ImportStoreActivationError::AuthoringRejected
                } else {
                    ImportStoreActivationError::MaterializationFailed
                })
            }
        }
    }

    pub(crate) fn into_finish(self, outcome: ImportParserOutcome) -> ImportStoreFinish {
        let ImportStoreSessionData {
            operation,
            pending,
            submission_rejected,
            importer_boundary: _,
        } = self.into_body_state();
        ImportStoreFinish {
            operation,
            pending,
            outcome,
            duplicate: submission_rejected.get(),
        }
    }
}

#[allow(clippy::result_large_err)]
pub(crate) fn finish_scene(
    finish: ImportStoreFinish,
) -> Result<ImportStoreTerminalOutcome, LedgerCause<ImportDimension>> {
    let ImportStoreFinish {
        operation,
        pending,
        outcome,
        duplicate,
    } = finish;
    let (requested, control_cause, cause_authority) = match pending {
        ImportPendingScene::Candidate(candidate)
            if outcome == ImportParserOutcome::Accepted && !duplicate =>
        {
            let finished = candidate.complete_direct(operation, scene_final_progress())?;
            let evidence =
                ImportResourceUsage::from_completed(finished.resources, finished.terminal_cause);
            return Ok(match finished.scene {
                Some(scene) => ImportStoreTerminalOutcome::Success { scene, evidence },
                None => ImportStoreTerminalOutcome::Failure {
                    evidence,
                    control_cause: finished.control_cause,
                    cause_authority: ImportStoreFailureCauseAuthority::OperationTerminal,
                },
            });
        }
        ImportPendingScene::Rejected {
            code,
            control_cause,
            cause_authority,
            ..
        } => (code, control_cause, cause_authority),
        ImportPendingScene::Candidate(candidate) => {
            drop(candidate);
            (
                if duplicate {
                    IMPORT_SCENE_DUPLICATE_CODE
                } else {
                    IMPORT_SCENE_PARSER_REJECTED_CODE
                },
                None,
                ImportStoreFailureCauseAuthority::OriginalImport,
            )
        }
        ImportPendingScene::Unsubmitted | ImportPendingScene::Materializing => (
            IMPORT_SCENE_NOT_SUBMITTED_CODE,
            None,
            ImportStoreFailureCauseAuthority::OriginalImport,
        ),
    };
    let finished = operation.finish_without_output(Some(requested), scene_final_progress())?;
    Ok(ImportStoreTerminalOutcome::Failure {
        evidence: ImportResourceUsage::from_completed(finished.resources, finished.terminal_cause),
        control_cause: control_cause.or(finished.control_cause),
        cause_authority,
    })
}
