//! Import acceptance of core-owned typed Scene candidates on the original numerical root.

use baozi_core::__scene_integration::integration::{
    SceneCandidate, SceneConstruction, ScenePublicationError,
};
use baozi_operation::__retained_store_integration::authority::{
    PreparedStoreFallback, StoreOutputOpenFailure,
};
use baozi_operation::{ControlCause, FinalProgress, StoreRuntimeError};

use crate::ledger::{ImportProgressPhase, ImportProgressUnit};

use super::{
    ImportStoreActivationError, ImportStoreFailureCauseAuthority, ImportStoreFinish,
    ImportStoreHostError, ImportStoreMinimalFallback, ImportStoreSessionData,
    ImportStoreSessionOwner, ImportStoreTerminalEvidence, ImportStoreTerminalOutcome,
};

#[cfg(test)]
mod transition_tests;

pub(super) const IMPORT_SCENE_NOT_SUBMITTED_CODE: u32 = 0x494d_0002;
const IMPORT_SCENE_DUPLICATE_CODE: u32 = 0x494d_0003;
const IMPORT_SCENE_PARSER_REJECTED_CODE: u32 = 0x494d_0004;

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

pub(crate) struct ImportStoreFinishRequest {
    pending: ImportPendingScene,
    outcome: ImportParserOutcome,
    duplicate: bool,
    vocabulary: super::ImportStoreVocabulary,
}

fn terminal_fallback(
    store: PreparedStoreFallback,
    control_cause: Option<ControlCause>,
    cause_authority: ImportStoreFailureCauseAuthority,
) -> ImportStoreTerminalOutcome {
    let published = store.handoff();
    ImportStoreTerminalOutcome::MinimalFallback {
        fallback: ImportStoreMinimalFallback {
            _fallback: published.fallback,
        },
        evidence: ImportStoreTerminalEvidence::from_admitted_ledger(published.ledger_evidence),
        control_cause,
        cause_authority,
    }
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

fn runtime_control(cause: &StoreRuntimeError) -> Option<ControlCause> {
    match cause {
        StoreRuntimeError::Control(cause) => Some(cause.clone()),
        _ => None,
    }
}

#[allow(clippy::result_large_err)]
impl<'inv> ImportStoreSessionOwner<'inv> {
    pub(crate) fn completed_scene_boundary(
        &self,
    ) -> Result<Option<ImportStoreSceneBoundary>, ImportStoreHostError> {
        Ok(match &self.storage[0].pending {
            ImportPendingScene::Candidate(_) => Some(ImportStoreSceneBoundary::Validated),
            ImportPendingScene::Rejected {
                completed_boundary, ..
            } => *completed_boundary,
            ImportPendingScene::Unsubmitted | ImportPendingScene::Materializing => None,
        })
    }

    pub(crate) fn submit_scene(
        &mut self,
        construction: SceneConstruction<'_>,
    ) -> Result<(), ImportStoreActivationError> {
        let data = &mut self.storage[0];
        if !matches!(data.pending, ImportPendingScene::Unsubmitted) {
            data.submission_rejected.set(true);
            return Err(ImportStoreActivationError::StoreUnavailable(
                ImportStoreHostError::OperationConsumed,
            ));
        }
        // An unwinding construction leaves this concrete state permanently ineligible for success.
        data.pending = ImportPendingScene::Materializing;
        match data.operation.with_output_execution(
            data.vocabulary.output_policy(),
            None,
            |execution| {
                construction.materialize(
                    execution,
                    ImportProgressPhase::Validate,
                    ImportProgressUnit::WorkUnits,
                )
            },
        ) {
            Ok(candidate) => {
                data.pending = ImportPendingScene::Candidate(candidate);
                Ok(())
            }
            Err(rejection) => {
                // Preserve the actual rejection before later parser work or terminal control.
                data.operation
                    .record_requested_failure(rejection.stable_code());
                let detail = rejection.scene_validation_error();
                let control_cause = rejection.control_cause().cloned();
                let cause_authority = detail.map_or(
                    ImportStoreFailureCauseAuthority::OperationTerminal,
                    ImportStoreFailureCauseAuthority::SceneValidation,
                );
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
                } else if rejection.is_authoring_rejection() {
                    ImportStoreActivationError::AuthoringRejected
                } else {
                    ImportStoreActivationError::MaterializationFailed
                })
            }
        }
    }

    pub(crate) fn into_finish(
        self,
        outcome: ImportParserOutcome,
    ) -> Result<(ImportStoreFinish<'inv>, ImportStoreFinishRequest), ImportStoreActivationError>
    {
        let ImportStoreSessionData {
            operation,
            pending,
            submission_rejected,
            vocabulary,
            importer_boundary: _,
        } = self.into_body_state();
        Ok((
            operation,
            ImportStoreFinishRequest {
                pending,
                outcome,
                duplicate: submission_rejected.get(),
                vocabulary,
            },
        ))
    }

    #[cfg(test)]
    pub(crate) fn request_finish(
        self,
        disposition: super::ImportStoreDisposition<'_, 'inv>,
        outcome: ImportParserOutcome,
    ) -> Result<ImportStoreFinishRequest, ImportStoreActivationError> {
        let (operation, request) = self.into_finish(outcome)?;
        *disposition.operation = Some(operation);
        Ok(request)
    }
}

#[allow(clippy::result_large_err)]
pub(crate) fn finish_scene(
    operation: ImportStoreFinish<'_>,
    request: ImportStoreFinishRequest,
) -> Result<ImportStoreTerminalOutcome, ImportStoreActivationError> {
    let ImportStoreFinishRequest {
        pending,
        outcome,
        duplicate,
        vocabulary,
    } = request;
    if matches!(pending, ImportPendingScene::Candidate(_))
        && outcome == ImportParserOutcome::Accepted
        && !duplicate
    {
        let ImportPendingScene::Candidate(candidate) = pending else {
            unreachable!()
        };
        let assembly = match operation.try_output_assembly(vocabulary.output_policy(), None) {
            Ok(assembly) => assembly,
            Err(error) => {
                let control_cause = runtime_control(error.cause());
                drop(candidate);
                let store = error
                    .reject(IMPORT_SCENE_PARSER_REJECTED_CODE)
                    .map_err(|error| match error {
                        StoreOutputOpenFailure::Prepare(cause) => {
                            ImportStoreActivationError::Preparation(cause)
                        }
                        StoreOutputOpenFailure::Open(cause) => {
                            ImportStoreActivationError::StoreUnavailable(
                                super::project_store_runtime_error(&vocabulary, cause),
                            )
                        }
                    })?;
                return Ok(terminal_fallback(
                    store,
                    control_cause,
                    ImportStoreFailureCauseAuthority::OperationTerminal,
                ));
            }
        };
        return match candidate.publish(assembly, scene_final_progress()) {
            Ok(publication) => {
                let (scene, ledger) = publication.into_parts();
                Ok(ImportStoreTerminalOutcome::Success {
                    scene,
                    evidence: ImportStoreTerminalEvidence::from_admitted_ledger(ledger),
                })
            }
            Err(ScenePublicationError::Rejected {
                cause,
                code: _,
                fallback,
            }) => Ok(terminal_fallback(
                fallback,
                runtime_control(&cause),
                ImportStoreFailureCauseAuthority::OperationTerminal,
            )),
            Err(ScenePublicationError::Prepare(cause)) => {
                Err(ImportStoreActivationError::Preparation(cause))
            }
        };
    }
    let (code, control_cause, cause_authority) = match pending {
        ImportPendingScene::Rejected {
            code,
            control_cause,
            cause_authority,
            ..
        } => (code, control_cause, cause_authority),
        ImportPendingScene::Candidate(candidate) => {
            // Drop every actual output owner before observing terminal control or taking fallback.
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
    let (store, final_control) = operation
        .prepare_minimal_fallback_with_progress(code, scene_final_progress())
        .map_err(ImportStoreActivationError::Preparation)?;
    Ok(terminal_fallback(
        store,
        control_cause.or(final_control),
        cause_authority,
    ))
}
