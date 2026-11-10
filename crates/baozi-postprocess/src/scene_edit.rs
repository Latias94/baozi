//! Shared publication transaction for the closed set of concrete Scene operations.

#![allow(
    clippy::result_large_err,
    reason = "exact terminal errors retain their bounded evidence owners without a rejection-path allocation"
)]

use crate::direct_error::FailureOwner;
use crate::operation::PostProcessOwner;
use crate::operation::runtime::{
    EditInvocationError, EditOperation, EditOutputAssembly, REJECTION_CODE, RuntimeKeys,
    final_progress,
};
#[cfg(test)]
use crate::prepare::cleanup_tests::{self, Branch, Event};
use crate::{PostProcessControlCause, PostProcessResourceEvidence};
use baozi_core::__scene_integration::integration::{
    FiniteSceneEditPublication, ResolvedSceneSpaceConversion, SceneEditCandidate,
    SceneEditCompileError, SceneEditEvidence, SceneEditGenerationRejection, SceneEditRejection,
    SceneEditTransaction, SceneSpaceConversionIssue, build_finite_scene_edit,
    publish_finite_scene_edit,
};
use baozi_core::{SceneValidationLimits, ValidatedScene};
use baozi_operation::__retained_store_integration::authority::PreparedFiniteStoreFallback;
use baozi_operation::{
    FiniteStoreFacts, PublishedFiniteStoreFallbackParts, StorePreparationFailureClass,
    StoreRuntimeError, StoreTerminalCause,
};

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
        source: StoreRuntimeError,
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
impl From<StoreRuntimeError> for EditCause {
    fn from(source: StoreRuntimeError) -> Self {
        match source {
            StoreRuntimeError::Control(cause) => Self::control(cause),
            source => Self::Runtime { source },
        }
    }
}

#[expect(
    clippy::large_enum_variant,
    reason = "semantic rejection retains its exact facts and physical owner inline; invocation ownership stays in the entry"
)]
pub(crate) enum EditFailure {
    Invocation,
    Semantic(EditSemanticFailure),
}

pub(crate) struct EditSemanticFailure {
    pub(crate) cause: EditCause,
    pub(crate) resources: Option<PostProcessResourceEvidence>,
    pub(crate) owner: FailureOwner,
}
impl EditFailure {
    // Finalization stores the original owner only after preparation buffers have been released.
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

    fn terminal(
        cause: EditCause,
        resources: PostProcessResourceEvidence,
        owner: FailureOwner,
    ) -> Self {
        Self::Semantic(EditSemanticFailure {
            cause,
            resources: Some(resources),
            owner,
        })
    }
}

#[allow(
    clippy::large_enum_variant,
    reason = "terminal alternatives transfer their exact Scene and evidence owners without allocation"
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

// Construct an owning Operation result in this frame, then leave its error in the entry.
pub(crate) fn finish_step<T>(
    complete: impl FnOnce() -> Result<T, EditInvocationError>,
    invocation_error: &mut Option<EditInvocationError>,
) -> Result<T, EditFailure> {
    match complete() {
        Ok(value) => Ok(value),
        Err(error) => Err(EditFailure::invocation(error, invocation_error)),
    }
}

pub(crate) fn build_changed(
    input: &ValidatedScene,
    assembly: &mut EditOutputAssembly<'_>,
    keys: RuntimeKeys,
    mut data: PreparedEdit<'_>,
) -> Result<SceneEditCandidate, SceneEditRejection> {
    #[cfg(test)]
    cleanup_tests::record(Event::BuildStarted);
    let candidate =
        build_finite_scene_edit(data.transaction(input), assembly, keys.output_policy());
    drop(data);
    #[cfg(test)]
    cleanup_tests::record(Event::PreparedEditDropped);
    candidate
}

pub(crate) fn finish_changed(
    candidate: Result<SceneEditCandidate, SceneEditRejection>,
    assembly: EditOutputAssembly<'_>,
    invocation_error: &mut Option<EditInvocationError>,
) -> EditResult {
    let candidate = match candidate {
        Ok(candidate) => candidate,
        Err(rejection) => {
            let cause = core_requested(&rejection);
            #[cfg(test)]
            cleanup_tests::record(Event::Preparing(Branch::Rejected));
            return match finish_step(|| assembly.reject(REJECTION_CODE), invocation_error) {
                Ok(prepared) => Err(publish_fallback(prepared, cause)),
                Err(error) => Err(error),
            };
        }
    };
    #[cfg(test)]
    cleanup_tests::record(Event::Preparing(Branch::Candidate));
    match finish_step(
        || publish_finite_scene_edit(candidate, assembly, final_progress()),
        invocation_error,
    )? {
        FiniteSceneEditPublication::Success(published) => {
            let (scene, evidence, facts) = published.into_parts();
            #[cfg(test)]
            cleanup_tests::record(Event::Frozen(facts.header().terminal_cause()));
            Ok(EditTerminal::Changed {
                scene,
                evidence,
                resources: PostProcessResourceEvidence::from_facts(facts),
            })
        }
        FiniteSceneEditPublication::MinimalFallback { store } => Err(publish_fallback(
            store,
            EditCause::GenerationExhausted {
                code: SceneEditGenerationRejection.stable_code(),
            },
        )),
    }
}

pub(crate) fn finish_read_only(facts: FiniteStoreFacts) -> EditResult {
    let cause = facts.header().terminal_cause();
    let resources = PostProcessResourceEvidence::from_facts(facts);
    match cause {
        StoreTerminalCause::Success => Ok(EditTerminal::Unchanged { resources }),
        StoreTerminalCause::Failure(cause) => Err(EditFailure::terminal(
            if cause.class() == StorePreparationFailureClass::Control {
                EditCause::FinalControl
            } else {
                EditCause::PublicationRejected {
                    class: cause.class(),
                    code: cause.code(),
                }
            },
            resources,
            FailureOwner::None,
        )),
    }
}

pub(crate) fn reject_operation(
    operation: EditOperation<'_>,
    invocation_error: &mut Option<EditInvocationError>,
) -> EditResult {
    let prepared = finish_step(
        || operation.prepare_minimal_fallback(REJECTION_CODE),
        invocation_error,
    )?;
    Err(publish_fallback(prepared, EditCause::Publication))
}

fn core_requested(cause: &SceneEditRejection) -> EditCause {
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

fn terminal_cause(cause: EditCause, terminal: StoreTerminalCause) -> EditCause {
    match terminal {
        StoreTerminalCause::Failure(failure)
            if failure.class() == StorePreparationFailureClass::Control =>
        {
            match cause {
                cause @ EditCause::Control { .. }
                | cause @ EditCause::PublicationRejected {
                    class: StorePreparationFailureClass::Control,
                    ..
                } => cause,
                _ => EditCause::FinalControl,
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

fn publish_fallback(prepared: PreparedFiniteStoreFallback, cause: EditCause) -> EditFailure {
    published_fallback(prepared.handoff(), cause)
}

fn published_fallback(
    published: PublishedFiniteStoreFallbackParts,
    cause: EditCause,
) -> EditFailure {
    let PublishedFiniteStoreFallbackParts {
        fallback,
        facts,
        terminal_account,
    } = published;
    #[cfg(test)]
    cleanup_tests::record(Event::Frozen(facts.header().terminal_cause()));
    let cause = match facts.original_freeze_control() {
        Some(control) => EditCause::control(control.clone()),
        None => terminal_cause(cause, facts.header().terminal_cause()),
    };
    EditFailure::terminal(
        cause,
        PostProcessResourceEvidence::from_facts(facts),
        FailureOwner::Fallback {
            _owner: fallback,
            _terminal_account: terminal_account,
        },
    )
}

#[cfg(test)]
mod error_tests {
    use super::*;
    use baozi_core::__scene_integration::integration::SceneEditCompileError;

    fn semantic(rejection: &SceneEditRejection) -> EditSemanticFailure {
        EditSemanticFailure {
            cause: core_requested(rejection),
            resources: None,
            owner: FailureOwner::None,
        }
    }

    #[test]
    fn known_edit_limits_reach_each_public_operation_cause() {
        use crate::SceneEditLimitUnit;

        for (resource, unit) in [
            ("central validation scratch", SceneEditLimitUnit::Bytes),
            ("provenance depth", SceneEditLimitUnit::Depth),
            ("central validation work", SceneEditLimitUnit::WorkActions),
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
