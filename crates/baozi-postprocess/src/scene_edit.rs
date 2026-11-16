//! One source-bound edit, complete evidence and a consuming direct finish.

use crate::operation::runtime::{
    DirectEditTransaction, EditInvocationError, REJECTION_CODE, final_progress,
};
use crate::operation::{PostProcessDimension, PostProcessOwner};
#[cfg(test)]
use crate::prepare::cleanup_tests::{self, Branch, Event};
use crate::{PostProcessControlCause, PostProcessResourceEvidence};
use baozi_core::__scene_integration::integration::{
    SceneEditCompileError, SceneEditDirectCompletion, SceneEditGenerationRejection,
    SceneEditRejection, SceneGeometryEditCandidate, SceneSpaceConversionIssue,
};
use baozi_core::SceneValidationLimits;
use baozi_operation::{
    StoreCompletionError, StorePreparationFailureClass, StoreRuntimeError, StoreTerminalCause,
};

pub(crate) struct PreparedEdit<'a> {
    pub(crate) selection: baozi_core::__scene_integration::integration::SceneGeometryPlanStorage<
        'a,
        PostProcessOwner,
        PostProcessDimension,
    >,
    pub(crate) limits: SceneValidationLimits,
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
    SourceSpace {
        source: baozi_core::SourceSpaceError,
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
    reason = "changed completion moves its concrete evidence without another physical allocation"
)]
pub(crate) enum EditTerminal<E> {
    Unchanged {
        resources: PostProcessResourceEvidence,
    },
    Changed {
        evidence: E,
        resources: PostProcessResourceEvidence,
    },
}

type EditResult<E> = Result<EditTerminal<E>, EditFailure>;

#[allow(
    clippy::result_large_err,
    reason = "completion moves original bounded causes and resources without allocating wrappers"
)]
pub(crate) fn build_changed(
    transaction: &mut DirectEditTransaction<'_>,
    mut data: PreparedEdit<'_>,
) -> Result<SceneGeometryEditCandidate, SceneEditRejection<PostProcessDimension>> {
    #[cfg(test)]
    cleanup_tests::record(Event::BuildStarted);
    let dimension = PostProcessDimension::OutcomeEvidence as usize;
    let candidate = transaction.build_geometry(data.selection.scratch(), data.limits, dimension);
    drop(data);
    #[cfg(test)]
    cleanup_tests::record(Event::PreparedEditDropped);
    candidate
}

#[allow(
    clippy::result_large_err,
    reason = "completion moves original bounded causes and resources without allocating wrappers"
)]
pub(crate) fn finish_changed<'scene, C, E>(
    candidate: Result<C, SceneEditRejection<PostProcessDimension>>,
    transaction: DirectEditTransaction<'scene>,
    invocation_error: &mut Option<EditInvocationError>,
    complete: impl FnOnce(
        DirectEditTransaction<'scene>,
        C,
    ) -> Result<
        SceneEditDirectCompletion<PostProcessDimension, E>,
        StoreCompletionError<PostProcessDimension>,
    >,
) -> EditResult<E> {
    let candidate = match candidate {
        Ok(candidate) => candidate,
        Err(rejection) => {
            let code = rejection.stable_code();
            let cause = core_requested(&rejection);
            #[cfg(test)]
            cleanup_tests::record(Event::Preparing(Branch::Rejected));
            return finish_no_output(transaction, Some(code), Some(cause), invocation_error);
        }
    };
    #[cfg(test)]
    cleanup_tests::record(Event::Preparing(Branch::Candidate));
    let completed = match complete(transaction, candidate) {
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
    let resources = PostProcessResourceEvidence::from_usage(
        completed.resources,
        completed.control_cause.clone(),
    );
    if let StoreTerminalCause::Failure(failure) = completed.terminal_cause {
        let cause = if let Some(cause) = completed.runtime_cause {
            EditCause::from(cause)
        } else if failure.code() == SceneEditGenerationRejection.stable_code() {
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
    let evidence = completed
        .evidence
        .expect("successful changed completion owns its concrete evidence");
    Ok(EditTerminal::Changed {
        evidence,
        resources,
    })
}

#[allow(
    clippy::result_large_err,
    reason = "completion moves original bounded causes and resources without allocating wrappers"
)]
pub(crate) fn finish_read_only<E>(
    transaction: DirectEditTransaction<'_>,
    requested: Option<u32>,
    invocation_error: &mut Option<EditInvocationError>,
) -> EditResult<E> {
    finish_no_output(transaction, requested, None, invocation_error)
}

#[allow(
    clippy::result_large_err,
    reason = "completion moves original bounded causes and resources without allocating wrappers"
)]
fn finish_no_output<E>(
    transaction: DirectEditTransaction<'_>,
    requested: Option<u32>,
    original: Option<EditCause>,
    invocation_error: &mut Option<EditInvocationError>,
) -> EditResult<E> {
    let finished = match transaction.finish_without_output(requested, final_progress()) {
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
    let resources =
        PostProcessResourceEvidence::from_usage(finished.resources, finished.control_cause.clone());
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
pub(crate) fn reject_operation<E>(
    transaction: DirectEditTransaction<'_>,
    invocation_error: &mut Option<EditInvocationError>,
) -> EditResult<E> {
    finish_no_output(transaction, Some(REJECTION_CODE), None, invocation_error)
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
        SceneEditRejection::SourceSpace(source) => EditCause::SourceSpace { source: *source },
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
    fn source_space_rejection_keeps_its_owned_detailed_reason() {
        let (mut scene, import) = crate::test_fixtures::canonical_triangle_import().into_parts();
        let generation = scene.generation();
        let result = crate::convert_scene_space(
            &mut scene,
            crate::SpaceConversionOptions::default(),
            crate::PostProcessControl::default(),
        );
        let failure = match result {
            Err(crate::PostProcessRunError::SpaceConversion { failure }) => failure,
            _ => panic!("the source rejection must keep terminal evidence"),
        };
        assert_eq!(scene.generation(), generation);
        assert!(import.matches_scene(&scene));
        drop(scene);
        drop(import);
        let expected = baozi_core::SourceSpaceError::MissingSourceConvention {
            field: baozi_core::SceneSpaceField::Handedness,
        };
        assert!(matches!(
            failure.cause(),
            crate::SpaceConversionCause::Source { source } if *source == expected
        ));
        assert_eq!(
            std::error::Error::source(failure.cause())
                .unwrap()
                .downcast_ref::<baozi_core::SourceSpaceError>(),
            Some(&expected)
        );
        assert!(failure.resources().is_some());
    }

    #[test]
    fn rejected_work_keeps_the_first_ledger_cause_and_late_terminal_control() {
        let (mut scene, import) = crate::test_fixtures::canonical_triangle_import().into_parts();
        let generation = scene.generation();
        let cancellation = crate::PostProcessCancellationToken::new();
        let plan = crate::operation::runtime::plan_selected_runtime(crate::PostProcessBudgets {
            max_work_actions: 0,
            ..Default::default()
        })
        .unwrap();
        let mut transaction = plan
            .start(
                &mut scene,
                crate::PostProcessControl::default()
                    .with_cancellation(cancellation.clone())
                    .into_runtime(),
            )
            .unwrap();
        let cause = transaction
            .with_action_execution(|_, runtime| crate::operation::runtime::run_unit(runtime, || ()))
            .unwrap_err();
        cancellation.cancel();
        let mut invocation_error = None;
        let result = finish_changed(
            Err::<SceneGeometryEditCandidate, _>(SceneEditRejection::Runtime(cause)),
            transaction,
            &mut invocation_error,
            |transaction, candidate| transaction.complete_geometry(candidate, final_progress()),
        );
        let failure = match result {
            Err(EditFailure::Semantic(failure)) => crate::PreparationFailure::from(failure),
            _ => panic!("work rejection must retain its first cause and terminal facts"),
        };
        assert!(invocation_error.is_none());
        assert_eq!(scene.generation(), generation);
        assert!(import.matches_scene(&scene));
        drop(scene);
        drop(import);
        assert!(matches!(
            failure.cause(),
            crate::PreparationCause::Runtime(StoreRuntimeError::Ledger(
                baozi_operation::LedgerCause::LimitExceeded { .. }
            ))
        ));
        let resources = failure.resources().unwrap();
        assert_eq!(resources.attempted_work_actions(), 1);
        assert_eq!(resources.consumed_work_actions(), 0);
        assert_eq!(
            resources.terminal_control_cause(),
            Some(&baozi_operation::ControlCause::Cancelled {
                origin: baozi_operation::CancellationOrigin::Signal,
            })
        );
    }

    #[test]
    fn sparse_apply_denial_keeps_exact_runtime_cause_with_late_terminal_cancel() {
        const OBJ: &[u8] =
            b"o first\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\no retained\nf 1 2 3\no last\nf 1 2 3\n";
        let options = crate::TrianglePreparationOptions {
            normals: Some(crate::NormalOptions::default()),
            ..Default::default()
        };
        let (mut baseline, _) = crate::test_fixtures::import_obj(OBJ).into_parts();
        let targets: Vec<_> = baseline
            .meshes()
            .flat_map(|mesh| mesh.primitives().map(|primitive| primitive.id()))
            .collect();
        assert_eq!(targets.len(), 3);
        let report = crate::prepare_triangles(
            &mut baseline,
            &[targets[0], targets[2]],
            options,
            crate::PostProcessControl::default(),
        )
        .unwrap();
        let required = report.resources().consumed_work_actions();
        assert!(required > 2);
        drop(report);
        drop(baseline);

        let (mut scene, import) = crate::test_fixtures::import_obj(OBJ).into_parts();
        let generation = scene.generation();
        let targets: Vec<_> = scene
            .meshes()
            .flat_map(|mesh| mesh.primitives().map(|primitive| primitive.id()))
            .collect();
        let result = crate::prepare_triangles(
            &mut scene,
            &[targets[0], targets[2]],
            crate::TrianglePreparationOptions {
                budgets: crate::PostProcessBudgets {
                    max_work_actions: required - 1,
                    ..Default::default()
                },
                ..options
            },
            crate::PostProcessControl::default()
                .with_progress_observer(|_| baozi_operation::ProgressDecision::Cancel),
        );
        let failure = match result {
            Err(crate::PostProcessRunError::Preparation { failure }) => failure,
            _ => panic!("the second sparse swap must retain its actual work denial"),
        };
        assert_eq!(scene.generation(), generation);
        assert!(import.matches_scene(&scene));
        assert!(
            scene
                .meshes()
                .flat_map(|mesh| mesh.primitives())
                .all(|primitive| primitive
                    .normals(baozi_core::AttributeDomain::Corner)
                    .is_none())
        );
        // The Ledger detail is invocation-local; public resource totals also include the
        // preceding read-only discovery. Preserve that original domain instead of rewriting it.
        assert!(
            matches!(failure.cause(), crate::PreparationCause::Runtime(StoreRuntimeError::Ledger(baozi_operation::LedgerCause::LimitExceeded {
            dimension: PostProcessDimension::Work,
            class: baozi_operation::CounterClass::Attempted,
            value,
            limit,
        })) if *value == *limit + 1 && *limit < required - 1),
            "actual={failure:?}; required={required}"
        );
        let resources = failure.resources().unwrap();
        assert_eq!(resources.attempted_work_actions(), required);
        assert_eq!(resources.consumed_work_actions(), required - 1);
        assert_eq!(
            resources.terminal_control_cause(),
            Some(&baozi_operation::ControlCause::Cancelled {
                origin: baozi_operation::CancellationOrigin::Observer,
            })
        );
    }

    #[test]
    fn actual_report_storage_rejection_keeps_the_original_scene_and_completed_usage() {
        use baozi_core::__scene_integration::integration::{
            SceneGeometryPlanStorage, SceneGeometryReplacement, SceneVectorValues,
        };
        use baozi_operation::{CounterClass, DimensionPolicy, LedgerCause};

        let (mut scene, import) = crate::test_fixtures::canonical_triangle_import().into_parts();
        let generation = scene.generation();
        let target = scene
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .id();
        let plan = crate::operation::runtime::plan_runtime().unwrap();
        let mut transaction = plan
            .start(
                &mut scene,
                crate::PostProcessControl::default().into_runtime(),
            )
            .unwrap();
        let replacements = [SceneGeometryReplacement {
            normals: Some(SceneVectorValues::F64(&[[0.0, 0.0, 1.0]; 3])),
            ..SceneGeometryReplacement::new(target)
        }];
        let selection = transaction
            .with_action_execution(|_, runtime| {
                runtime.tighten_dimension_policy(
                    PostProcessDimension::OutcomeEvidence as usize,
                    DimensionPolicy::reservable_bytes(0, 0, 0),
                )?;
                SceneGeometryPlanStorage::try_new(
                    runtime,
                    PostProcessDimension::ScratchBytes as usize,
                    replacements.into_iter(),
                )
            })
            .unwrap();
        let candidate = build_changed(
            &mut transaction,
            PreparedEdit {
                selection,
                limits: SceneValidationLimits::default(),
            },
        );
        assert!(matches!(
            &candidate,
            Err(SceneEditRejection::Runtime(StoreRuntimeError::Ledger(
                LedgerCause::LimitExceeded {
                    dimension: PostProcessDimension::OutcomeEvidence,
                    class: CounterClass::Live,
                    value,
                    limit: 0,
                }
            ))) if *value > 0
        ));
        let mut invocation_error = None;
        let result = finish_changed(
            candidate,
            transaction,
            &mut invocation_error,
            |transaction, candidate| transaction.complete_geometry(candidate, final_progress()),
        );
        let failure = match result {
            Err(EditFailure::Semantic(failure)) => crate::PreparationFailure::from(failure),
            _ => panic!("real report storage rejection must retain its original ledger cause"),
        };
        assert!(invocation_error.is_none());
        assert_eq!(scene.generation(), generation);
        assert!(import.matches_scene(&scene));
        assert!(
            scene
                .primitive(target)
                .unwrap()
                .normals(baozi_core::AttributeDomain::Corner)
                .is_none()
        );
        drop(scene);
        drop(import);
        assert!(matches!(
            failure.cause(),
            crate::PreparationCause::Runtime(StoreRuntimeError::Ledger(
                LedgerCause::LimitExceeded {
                    dimension: PostProcessDimension::OutcomeEvidence,
                    class: CounterClass::Live,
                    value,
                    limit: 0,
                }
            )) if *value > 0
        ));
        assert!(std::error::Error::source(failure.cause()).is_some());
        let resources = failure.resources().unwrap();
        assert!(resources.peak_staging_bytes() > 0);
        assert!(resources.peak_live_bytes() >= resources.peak_staging_bytes());
        assert!(resources.consumed_work_actions() > 0);
        assert_eq!(
            resources.attempted_work_actions(),
            resources.consumed_work_actions()
        );
        assert_eq!(resources.terminal_control_cause(), None);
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
