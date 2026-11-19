//! One source-bound edit, complete evidence and a consuming direct finish.

use crate::operation::runtime::{DirectEditTransaction, EditInvocationError, final_progress};
use crate::operation::{PostProcessDimension, PostProcessOwner};
#[cfg(test)]
use crate::prepare::cleanup_tests::{self, Branch, Event};
use crate::{
    PostProcessCause, PostProcessOperation, PostProcessResourceEvidence, PostProcessRunError,
};
use baozi_core::__scene_integration::integration::{
    SceneEditDirectCompletion, SceneEditGenerationRejection, SceneEditRejection,
    SceneGeometryEditCandidate,
};
use baozi_core::SceneValidationLimits;
use baozi_operation::{
    ControlCause, StoreCompletionError, StorePreparationFailure, StorePreparationFailureClass,
    StoreTerminalCause,
};

pub(crate) struct PreparedEdit {
    pub(crate) selection: baozi_core::__scene_integration::integration::SceneGeometryPlanStorage<
        PostProcessOwner,
        PostProcessDimension,
    >,
    pub(crate) limits: SceneValidationLimits,
}

#[allow(
    clippy::large_enum_variant,
    reason = "semantic rejection preserves its original inline cause and resources without allocating"
)]
pub(crate) enum EditFailure {
    Invocation,
    Rejected {
        cause: PostProcessCause,
        resources: PostProcessResourceEvidence,
    },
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

    pub(crate) fn into_error(
        self,
        operation: PostProcessOperation,
        invocation_error: Option<EditInvocationError>,
    ) -> PostProcessRunError {
        match self {
            Self::Invocation => PostProcessRunError::Invocation {
                operation,
                failure: invocation_error.expect("the entry owns its original invocation error"),
            },
            Self::Rejected { cause, resources } => PostProcessRunError::Rejected {
                operation,
                cause,
                resources,
            },
        }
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
    data: PreparedEdit,
) -> Result<Option<SceneGeometryEditCandidate>, SceneEditRejection<PostProcessDimension>> {
    #[cfg(test)]
    cleanup_tests::record(Event::BuildStarted);
    let dimension = PostProcessDimension::OutcomeEvidence as usize;
    let candidate = transaction.build_geometry(data.selection, data.limits, dimension);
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
            let cause = PostProcessCause::from(rejection);
            #[cfg(test)]
            cleanup_tests::record(Event::Preparing(Branch::Rejected));
            return finish_no_output(transaction, Some((code, cause)), invocation_error);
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
        return Err(EditFailure::Rejected {
            cause: terminal_cause(
                failure,
                completed.runtime_cause.map(PostProcessCause::from),
                completed.control_cause,
            ),
            resources,
        });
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
pub(crate) fn finish_no_output<E>(
    transaction: DirectEditTransaction<'_>,
    requested: Option<(u32, PostProcessCause)>,
    invocation_error: &mut Option<EditInvocationError>,
) -> EditResult<E> {
    let code = requested.as_ref().map(|(code, _)| *code);
    let finished = match transaction.finish_without_output(code, final_progress()) {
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
        StoreTerminalCause::Failure(failure) => Err(EditFailure::Rejected {
            cause: terminal_cause(
                failure,
                requested.map(|(_, cause)| cause),
                finished.control_cause,
            ),
            resources,
        }),
    }
}

impl From<SceneEditRejection<PostProcessDimension>> for PostProcessCause {
    fn from(cause: SceneEditRejection<PostProcessDimension>) -> Self {
        match cause {
            SceneEditRejection::TangentDependency => Self::InvalidatedTangent,
            SceneEditRejection::Limit {
                resource,
                unit,
                actual,
                maximum,
            } => Self::Limit {
                resource,
                unit,
                actual,
                maximum,
            },
            SceneEditRejection::Compile(source) => Self::Compile(source),
            SceneEditRejection::Runtime(cause) => cause.into(),
            SceneEditRejection::PrecisionLoss { semantic } => Self::PrecisionLoss(semantic),
            SceneEditRejection::Space(issue) => Self::Space(issue),
            SceneEditRejection::SourceSpace(source) => Self::SourceSpace(source),
            SceneEditRejection::MorphDependency { semantic } => Self::MorphDependency(semantic),
        }
    }
}

fn terminal_cause(
    failure: StorePreparationFailure,
    original: Option<PostProcessCause>,
    control: Option<ControlCause>,
) -> PostProcessCause {
    let class = failure.class();
    let code = failure.code();
    if class == StorePreparationFailureClass::Control {
        if let Some(control) = control {
            return PostProcessCause::Control(control);
        }
        return original
            .filter(|cause| matches!(cause, PostProcessCause::Control(_)))
            .unwrap_or(PostProcessCause::PublicationRejected { class, code });
    }
    original.unwrap_or_else(|| {
        if code == SceneEditGenerationRejection.stable_code() {
            PostProcessCause::GenerationExhausted { code }
        } else {
            PostProcessCause::PublicationRejected { class, code }
        }
    })
}

#[cfg(test)]
mod error_tests {
    use super::*;
    use crate::SceneEditCompileError;
    use baozi_operation::StoreRuntimeError;

    #[test]
    fn core_limits_retain_resource_unit_and_actual_values() {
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
            let cause = PostProcessCause::from(rejection);
            assert!(matches!(
                cause,
                PostProcessCause::Limit {
                    resource: actual_resource,
                    unit: actual_unit,
                    actual: 1_025,
                    maximum: 1_024,
                } if actual_resource == resource && actual_unit == unit
            ));
            assert_eq!(
                cause.to_string(),
                format!("Scene-edit {resource} value 1025 exceeds limit 1024 ({unit})")
            );
        }
    }

    #[test]
    fn compile_rejections_retain_the_specific_source_reason() {
        for source in [
            SceneEditCompileError::InvalidTarget,
            SceneEditCompileError::InvalidSource,
            SceneEditCompileError::VertexIndexOutOfRange {
                primitive: 7,
                corner: 11,
                index: 23,
                vertex_count: 13,
            },
        ] {
            let rejection = SceneEditRejection::Compile(source);
            let cause = PostProcessCause::from(rejection);
            assert_eq!(
                std::error::Error::source(&cause)
                    .and_then(|error| error.downcast_ref::<SceneEditCompileError>()),
                Some(&source)
            );
            if matches!(source, SceneEditCompileError::VertexIndexOutOfRange { .. }) {
                assert_eq!(
                    cause.to_string(),
                    "the Scene edit could not be constructed: source primitive 7 corner 11 index 23 is outside vertex count 13"
                );
            }
        }
    }

    #[test]
    fn unknown_terminal_rejection_keeps_class_code_and_original_scene() {
        let (mut scene, import) = crate::test_fixtures::canonical_triangle_import().into_parts();
        let generation = scene.generation();
        let transaction = crate::operation::runtime::plan_runtime()
            .unwrap()
            .start(
                &mut scene,
                crate::PostProcessControl::default().into_runtime(),
            )
            .unwrap();
        let code = 0x5050_00f1;
        let completed = transaction
            .finish_without_output(Some(code), final_progress())
            .unwrap();
        let StoreTerminalCause::Failure(failure) = completed.terminal_cause else {
            panic!("the original requested rejection must remain terminal")
        };
        let cause = terminal_cause(failure, None, completed.control_cause);
        assert!(matches!(
            cause,
            PostProcessCause::PublicationRejected {
                class: StorePreparationFailureClass::Requested,
                code: actual,
            } if actual == code
        ));
        assert_eq!(
            cause.to_string(),
            format!(
                "Scene edit publication failed: Requested, code {code}; further detail unavailable"
            )
        );
        assert!(std::error::Error::source(&cause).is_none());
        assert_eq!(scene.generation(), generation);
        assert!(import.matches_scene(&scene));
    }

    #[test]
    fn source_space_rejection_keeps_its_owned_detailed_reason() {
        let (mut scene, import) = crate::test_fixtures::canonical_triangle_import().into_parts();
        let generation = scene.generation();
        let options = crate::SpaceConversionOptions::default();
        let failure =
            crate::convert_scene_space(&mut scene, options, crate::PostProcessControl::default())
                .unwrap_err();
        assert_eq!(
            failure.operation(),
            PostProcessOperation::ConvertSpace {
                input_generation: generation,
                options
            },
        );
        assert_eq!(scene.generation(), generation);
        assert!(import.matches_scene(&scene));
        drop(scene);
        drop(import);
        let expected = baozi_core::SourceSpaceError::MissingSourceConvention {
            field: baozi_core::SceneSpaceField::Handedness,
        };
        let PostProcessRunError::Rejected {
            cause, resources, ..
        } = failure
        else {
            panic!("the source rejection must keep its cause and actual terminal usage")
        };
        assert!(matches!(cause, PostProcessCause::SourceSpace(source) if source == expected));
        assert_eq!(
            std::error::Error::source(&cause)
                .unwrap()
                .downcast_ref::<baozi_core::SourceSpaceError>(),
            Some(&expected)
        );
        assert!(resources.consumed_work_actions() > 0);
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
        let (cause, resources) = match result {
            Err(EditFailure::Rejected { cause, resources }) => (cause, resources),
            _ => panic!("work rejection must retain its first cause and terminal facts"),
        };
        assert!(invocation_error.is_none());
        assert_eq!(scene.generation(), generation);
        assert!(import.matches_scene(&scene));
        drop(scene);
        drop(import);
        assert!(matches!(
            cause,
            PostProcessCause::Runtime(StoreRuntimeError::Ledger(
                baozi_operation::LedgerCause::LimitExceeded { .. }
            ))
        ));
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
        let (cause, resources) = match result {
            Err(PostProcessRunError::Rejected {
                cause, resources, ..
            }) => (cause, resources),
            _ => panic!("the second sparse swap must retain its actual work denial"),
        };
        assert_eq!(scene.generation(), generation);
        assert!(import.matches_scene(&scene));
        assert!(
            scene
                .meshes()
                .flat_map(|mesh| mesh.primitives())
                .all(|primitive| {
                    primitive
                        .normals(baozi_core::AttributeDomain::Face)
                        .is_none()
                        && primitive
                            .normals(baozi_core::AttributeDomain::Corner)
                            .is_none()
                })
        );
        // The Ledger detail is invocation-local; public resource totals also include the
        // preceding read-only discovery. Preserve that original domain instead of rewriting it.
        assert!(
            matches!(&cause, PostProcessCause::Runtime(StoreRuntimeError::Ledger(baozi_operation::LedgerCause::LimitExceeded {
            dimension: PostProcessDimension::Work,
            class: baozi_operation::CounterClass::Attempted,
            value,
            limit,
        })) if *value == *limit + 1 && *limit < required - 1),
            "actual={cause:?}; required={required}"
        );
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
    fn topology_report_storage_rejection_keeps_the_original_scene_and_completed_usage() {
        use baozi_core::__scene_integration::integration::{
            SceneGeometryPlanStorage, SceneGeometryReplacement, SceneTriangleOriginBuffers,
        };
        use baozi_operation::{CounterClass, DimensionPolicy, LedgerCause};

        let (mut scene, import) = crate::test_fixtures::canonical_quad_import().into_parts();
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
        let selection = transaction
            .with_action_execution(|_, runtime| {
                runtime.tighten_dimension_policy(
                    PostProcessDimension::OutcomeEvidence as usize,
                    DimensionPolicy::reservable_bytes(0, 0, 0),
                )?;
                let mut triangles = crate::operation::runtime::ScratchVec::new(runtime, 2)?;
                triangles.values_mut().extend([[0, 1, 2], [0, 2, 3]]);
                let mut face_offsets = crate::operation::runtime::ScratchVec::new(runtime, 2)?;
                face_offsets.values_mut().extend([0, 2]);
                let mut replacement = Some(SceneGeometryReplacement {
                    origins: Some(SceneTriangleOriginBuffers {
                        triangles: triangles.into_storage(),
                        face_offsets: face_offsets.into_storage(),
                    }),
                    ..SceneGeometryReplacement::new(target)
                });
                SceneGeometryPlanStorage::try_collect(
                    runtime,
                    PostProcessDimension::ScratchBytes as usize,
                    |_| Ok::<_, StoreRuntimeError<_>>(replacement.take()),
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
            candidate.map(|candidate| candidate.expect("the topology edit changes geometry")),
            transaction,
            &mut invocation_error,
            |transaction, candidate| transaction.complete_geometry(candidate, final_progress()),
        );
        let (cause, resources) = match result {
            Err(EditFailure::Rejected { cause, resources }) => (cause, resources),
            _ => panic!("real report storage rejection must retain its original ledger cause"),
        };
        assert!(invocation_error.is_none());
        assert_eq!(scene.generation(), generation);
        assert!(import.matches_scene(&scene));
        let source = scene.primitive(target).unwrap();
        assert_eq!(source.topology(), baozi_core::TopologyKind::Polygons);
        assert_eq!(source.polygon_face_sizes(), Some([4].as_slice()));
        drop(scene);
        drop(import);
        assert!(matches!(
            &cause,
            PostProcessCause::Runtime(StoreRuntimeError::Ledger(
                LedgerCause::LimitExceeded {
                    dimension: PostProcessDimension::OutcomeEvidence,
                    class: CounterClass::Live,
                    value,
                    limit: 0,
                }
            )) if *value > 0
        ));
        assert!(std::error::Error::source(&cause).is_some());
        assert!(resources.peak_staging_bytes() > 0);
        assert!(resources.peak_live_bytes() >= resources.peak_staging_bytes());
        assert!(resources.consumed_work_actions() > 0);
        assert_eq!(
            resources.attempted_work_actions(),
            resources.consumed_work_actions()
        );
        assert_eq!(resources.terminal_control_cause(), None);
    }
}
