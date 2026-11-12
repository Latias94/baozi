//! One source-bound edit, complete evidence and a consuming direct finish.

use crate::operation::runtime::{
    DirectEditOperation, EditInvocationError, REJECTION_CODE, final_progress,
};
use crate::operation::{PostProcessDimension, PostProcessLedgerPhase, PostProcessOwner};
#[cfg(test)]
use crate::prepare::cleanup_tests::{self, Branch, Event};
use crate::{PostProcessControlCause, PostProcessResourceEvidence};
use baozi_core::__scene_integration::integration::{
    ResolvedSceneSpaceConversion, SceneEditCandidate, SceneEditCompileError, SceneEditEvidence,
    SceneEditGenerationRejection, SceneEditRejection, SceneEditTransaction,
    SceneSpaceConversionIssue, build_direct_scene_edit,
};
use baozi_core::{SceneValidationLimits, ValidatedScene};
use baozi_operation::{StorePreparationFailureClass, StoreRuntimeError, StoreTerminalCause};

#[allow(
    clippy::large_enum_variant,
    reason = "the selection owns its metered scratch inline and releases it before terminal preparation"
)]
pub(crate) enum PreparedEdit<'a> {
    Selection {
        replacements:
            &'a [baozi_core::__scene_integration::integration::SceneGeometryReplacement<'a>],
        mappings: baozi_core::__scene_integration::integration::SceneGeometryPlanStorage<
            PostProcessOwner,
            PostProcessLedgerPhase,
            PostProcessDimension,
        >,
        digest: baozi_core::__scene_integration::authoring::OptionsDigest,
        limits: SceneValidationLimits,
    },
    Space {
        resolved: ResolvedSceneSpaceConversion<'a>,
    },
}

impl PreparedEdit<'_> {
    fn transaction<'a>(
        &'a mut self,
        input: &'a ValidatedScene,
    ) -> baozi_core::__scene_integration::integration::SceneEditTransaction<'a> {
        match self {
            Self::Selection {
                replacements,
                mappings,
                digest,
                limits,
            } => SceneEditTransaction::geometry(
                input,
                replacements,
                mappings.scratch(),
                *digest,
                *limits,
            ),
            Self::Space { resolved } => {
                SceneEditTransaction::space(*resolved, SceneValidationLimits::default())
            }
        }
    }
}

#[derive(Debug)]
pub(crate) enum EditCause {
    Runtime {
        source: StoreRuntimeError<PostProcessDimension>,
    },
    Control {
        cause: PostProcessControlCause,
    },
    FinalControl,
    TangentDependency,
    Limit {
        resource: &'static str,
        unit: crate::SceneEditLimitUnit,
        actual: u64,
        maximum: u64,
    },
    CompileInvalidTarget,
    CompileSemanticRead,
    CompileInvalidSource,
    CompileSizeOverflow,
    PrecisionLoss {
        semantic: baozi_core::AttributeSemanticKind,
    },
    MorphDependency {
        semantic: baozi_core::MorphDeltaSemantic,
    },
    SpaceIssue {
        issue: SceneSpaceConversionIssue,
    },
    Publication,
    PublicationRejected {
        class: StorePreparationFailureClass,
        code: u32,
    },
    GenerationExhausted {
        code: u32,
    },
}

impl EditCause {
    fn control(cause: baozi_operation::ControlCause) -> Self {
        Self::Control {
            cause: crate::error::project_control_cause(cause),
        }
    }
}
impl From<StoreRuntimeError<PostProcessDimension>> for EditCause {
    fn from(source: StoreRuntimeError<PostProcessDimension>) -> Self {
        match source {
            StoreRuntimeError::Control(cause) => Self::control(cause),
            source => Self::Runtime { source },
        }
    }
}

#[allow(
    clippy::large_enum_variant,
    reason = "semantic rejection preserves its original inline cause and resources without allocating"
)]
pub(crate) enum EditFailure {
    Invocation,
    Semantic(EditSemanticFailure),
}

pub(crate) struct EditSemanticFailure {
    pub(crate) cause: EditCause,
    pub(crate) resources: Option<PostProcessResourceEvidence>,
}

impl EditFailure {
    pub(crate) fn invocation(
        error: EditInvocationError,
        destination: &mut Option<EditInvocationError>,
    ) -> Self {
        assert!(
            destination.is_none(),
            "one original invocation error per entry"
        );
        *destination = Some(error);
        Self::Invocation
    }

    fn terminal(cause: EditCause, resources: PostProcessResourceEvidence) -> Self {
        Self::Semantic(EditSemanticFailure {
            cause,
            resources: Some(resources),
        })
    }
}

#[allow(
    clippy::large_enum_variant,
    reason = "changed completion moves the staged Scene and evidence without another physical allocation"
)]
pub(crate) enum EditTerminal {
    Unchanged {
        resources: PostProcessResourceEvidence,
    },
    Changed {
        scene: ValidatedScene,
        evidence: SceneEditEvidence,
        resources: PostProcessResourceEvidence,
    },
}

type EditResult = Result<EditTerminal, EditFailure>;

#[allow(
    clippy::result_large_err,
    reason = "completion moves original bounded causes and resources without allocating wrappers"
)]
pub(crate) fn build_changed(
    input: &ValidatedScene,
    operation: &mut DirectEditOperation,
    mut data: PreparedEdit<'_>,
) -> Result<SceneEditCandidate, SceneEditRejection<PostProcessDimension>> {
    #[cfg(test)]
    cleanup_tests::record(Event::BuildStarted);
    let candidate = build_direct_scene_edit(
        data.transaction(input),
        operation,
        PostProcessLedgerPhase::Publication,
        PostProcessDimension::OutcomeEvidence,
    );
    drop(data);
    #[cfg(test)]
    cleanup_tests::record(Event::PreparedEditDropped);
    candidate
}

#[allow(
    clippy::result_large_err,
    reason = "completion moves original bounded causes and resources without allocating wrappers"
)]
pub(crate) fn finish_changed(
    candidate: Result<SceneEditCandidate, SceneEditRejection<PostProcessDimension>>,
    operation: DirectEditOperation,
    invocation_error: &mut Option<EditInvocationError>,
) -> EditResult {
    let candidate = match candidate {
        Ok(candidate) => candidate,
        Err(rejection) => {
            let code = rejection.stable_code();
            let cause = core_requested(&rejection);
            #[cfg(test)]
            cleanup_tests::record(Event::Preparing(Branch::Rejected));
            return finish_no_output(operation, Some(code), Some(cause), invocation_error);
        }
    };
    #[cfg(test)]
    cleanup_tests::record(Event::Preparing(Branch::Candidate));
    let direct = operation;
    let completed = match candidate.complete_direct(direct, final_progress()) {
        Ok(completed) => completed,
        Err(cause) => {
            return Err(EditFailure::invocation(
                EditInvocationError::finalization(cause),
                invocation_error,
            ));
        }
    };
    #[cfg(test)]
    cleanup_tests::record(Event::Frozen(completed.terminal_cause));
    let members = completed
        .output
        .as_ref()
        .map_or(0, |(_, evidence)| evidence.retained_members());
    let resources = PostProcessResourceEvidence::from_snapshot(
        completed.snapshot,
        u64::from(completed.output.is_some()),
        members,
    );
    if let StoreTerminalCause::Failure(failure) = completed.terminal_cause {
        let cause = if failure.code() == SceneEditGenerationRejection.stable_code() {
            EditCause::GenerationExhausted {
                code: failure.code(),
            }
        } else {
            EditCause::Publication
        };
        return Err(EditFailure::terminal(
            terminal_cause(cause, completed.terminal_cause, completed.control_cause),
            resources,
        ));
    }
    match completed.output {
        Some((scene, evidence)) => Ok(EditTerminal::Changed {
            scene,
            evidence,
            resources,
        }),
        None => Err(EditFailure::terminal(EditCause::Publication, resources)),
    }
}

#[allow(
    clippy::result_large_err,
    reason = "completion moves original bounded causes and resources without allocating wrappers"
)]
pub(crate) fn finish_read_only(
    operation: DirectEditOperation,
    requested: Option<u32>,
    invocation_error: &mut Option<EditInvocationError>,
) -> EditResult {
    finish_no_output(operation, requested, None, invocation_error)
}

#[allow(
    clippy::result_large_err,
    reason = "completion moves original bounded causes and resources without allocating wrappers"
)]
fn finish_no_output(
    operation: DirectEditOperation,
    requested: Option<u32>,
    original: Option<EditCause>,
    invocation_error: &mut Option<EditInvocationError>,
) -> EditResult {
    let direct = operation;
    let finished = match direct.finish_without_output(requested, final_progress()) {
        Ok(finished) => finished,
        Err(cause) => {
            return Err(EditFailure::invocation(
                EditInvocationError::finalization(cause),
                invocation_error,
            ));
        }
    };
    #[cfg(test)]
    cleanup_tests::record(Event::Frozen(finished.terminal_cause));
    let resources = PostProcessResourceEvidence::from_snapshot(finished.snapshot, 0, 0);
    match finished.terminal_cause {
        StoreTerminalCause::Success => Ok(EditTerminal::Unchanged { resources }),
        cause @ StoreTerminalCause::Failure(_) => Err(EditFailure::terminal(
            terminal_cause(
                original.unwrap_or(EditCause::Publication),
                cause,
                finished.control_cause,
            ),
            resources,
        )),
    }
}

#[allow(
    clippy::result_large_err,
    reason = "completion moves original bounded causes and resources without allocating wrappers"
)]
pub(crate) fn reject_operation(
    operation: DirectEditOperation,
    invocation_error: &mut Option<EditInvocationError>,
) -> EditResult {
    finish_no_output(operation, Some(REJECTION_CODE), None, invocation_error)
}

fn core_requested(cause: &SceneEditRejection<PostProcessDimension>) -> EditCause {
    match cause {
        SceneEditRejection::TangentDependency => EditCause::TangentDependency,
        SceneEditRejection::Limit {
            resource,
            unit,
            actual,
            maximum,
        } => EditCause::Limit {
            resource,
            unit: *unit,
            actual: *actual,
            maximum: *maximum,
        },
        SceneEditRejection::Compile(source) => match source {
            SceneEditCompileError::InvalidTarget => EditCause::CompileInvalidTarget,
            SceneEditCompileError::SemanticRead => EditCause::CompileSemanticRead,
            SceneEditCompileError::InvalidSource => EditCause::CompileInvalidSource,
            SceneEditCompileError::SizeOverflow => EditCause::CompileSizeOverflow,
        },
        SceneEditRejection::Runtime(cause) => cause.clone().into(),
        SceneEditRejection::PrecisionLoss { semantic } => EditCause::PrecisionLoss {
            semantic: *semantic,
        },
        SceneEditRejection::Space(issue) => EditCause::SpaceIssue { issue: *issue },
        SceneEditRejection::MorphDependency { semantic } => EditCause::MorphDependency {
            semantic: *semantic,
        },
    }
}

fn terminal_cause(
    cause: EditCause,
    terminal: StoreTerminalCause,
    control: Option<baozi_operation::ControlCause>,
) -> EditCause {
    match terminal {
        StoreTerminalCause::Failure(failure)
            if failure.class() == StorePreparationFailureClass::Control =>
        {
            match control {
                Some(control) => EditCause::control(control),
                None => match cause {
                    cause @ EditCause::Control { .. } => cause,
                    _ => EditCause::FinalControl,
                },
            }
        }
        StoreTerminalCause::Failure(failure) => match cause {
            EditCause::Publication => EditCause::PublicationRejected {
                class: failure.class(),
                code: failure.code(),
            },
            cause => cause,
        },
        StoreTerminalCause::Success => cause,
    }
}

#[cfg(test)]
mod error_tests {
    use super::*;
    use baozi_core::__scene_integration::integration::SceneEditCompileError;

    fn semantic(rejection: &SceneEditRejection<PostProcessDimension>) -> EditSemanticFailure {
        EditSemanticFailure {
            cause: core_requested(rejection),
            resources: None,
        }
    }

    #[test]
    fn known_edit_limits_reach_each_public_operation_cause() {
        use crate::SceneEditLimitUnit;

        for (resource, unit) in [
            ("relation scratch", SceneEditLimitUnit::Bytes),
            ("provenance depth", SceneEditLimitUnit::Depth),
            ("Scene work", SceneEditLimitUnit::WorkActions),
        ] {
            let rejection = SceneEditRejection::Limit {
                resource,
                unit,
                actual: 1_025,
                maximum: 1_024,
            };
            let preparation = crate::PreparationFailure::from(semantic(&rejection));
            assert!(matches!(
                preparation.cause(),
                crate::PreparationCause::Limit {
                    resource: actual_resource,
                    unit: actual_unit,
                    actual: 1_025,
                    maximum: 1_024,
                } if *actual_resource == resource && *actual_unit == unit
            ));
            let triangulation = crate::TriangulationFailure::from(semantic(&rejection));
            assert!(matches!(
                triangulation.cause(),
                crate::TriangulationCause::Limit { unit: actual, .. } if *actual == unit
            ));
            let normals = crate::NormalFailure::from(semantic(&rejection));
            assert!(matches!(
                normals.cause(),
                crate::NormalCause::Limit { unit: actual, .. } if *actual == unit
            ));
            let tangents = crate::TangentFailure::from(semantic(&rejection));
            assert!(matches!(
                tangents.cause(),
                crate::TangentCause::Limit { unit: actual, .. } if *actual == unit
            ));
            let space = crate::SpaceConversionFailure::from(semantic(&rejection));
            assert!(matches!(
                space.cause(),
                crate::SpaceConversionCause::Limit { unit: actual, .. } if *actual == unit
            ));
            let expected = format!("Scene-edit {resource} value 1025 exceeds limit 1024 ({unit})");
            for message in [
                preparation.to_string(),
                triangulation.to_string(),
                normals.to_string(),
                tangents.to_string(),
                space.to_string(),
            ] {
                assert_eq!(message, expected);
            }
        }
    }

    #[test]
    fn compile_rejections_retain_the_specific_source_reason() {
        for source in [
            SceneEditCompileError::InvalidTarget,
            SceneEditCompileError::SemanticRead,
            SceneEditCompileError::InvalidSource,
            SceneEditCompileError::SizeOverflow,
        ] {
            let rejection = SceneEditRejection::Compile(source);
            let failure = crate::PreparationFailure::from(semantic(&rejection));
            assert_eq!(failure.to_string(), source.to_string());
        }
    }

    #[test]
    fn unknown_transaction_rejections_explicitly_report_unavailable_detail() {
        for message in [
            crate::PreparationCause::Transaction.to_string(),
            crate::TriangulationCause::CoreRejected.to_string(),
            crate::NormalCause::CoreRejected.to_string(),
            crate::TangentCause::CoreRejected.to_string(),
            crate::SpaceConversionCause::CoreRejected.to_string(),
        ] {
            assert!(message.contains("detail unavailable"), "{message}");
        }
    }
}
