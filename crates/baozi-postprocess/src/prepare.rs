//! Triangle preparation: lowering, normals, tangents, and one direct completion.

#[cfg(test)]
mod cancellation_tests;
#[cfg(test)]
pub(crate) mod cleanup_tests;
mod input;
mod lean;
mod options;
mod report;

pub use options::{
    NormalOrientation, PostProcessBudgets, TangentPolicy, TriangleLowering,
    TrianglePreparationOptions,
};
pub use report::{GeometryFieldEffects, GeometryPreparationReport};

use crate::operation::runtime::REJECTION_CODE;
use crate::scene_edit::{
    EditFailure, EditTerminal, PreparedEdit, build_changed, finish_changed, finish_no_output,
};
use crate::{
    PostProcessCause, PostProcessControl, PostProcessDimension, PostProcessOperation,
    PostProcessReport, PostProcessResourceEvidence, PostProcessRunError,
};
use baozi_core::__scene_integration::integration::SceneGeometrySelectionEvidence;
use baozi_core::{PrimitiveId, TopologyKind, ValidatedScene};

/// Prepare a generation-qualified selection atomically with explicit policies and limits.
/// Source positions and retained attributes are borrowed only during bounded preparation.
/// Requested handles are resolved in caller order; the first failed lookup is reported before
/// duplicate-target or topology checks. Successfully resolved targets are processed in canonical
/// Scene mesh/primitive order, independently of the caller's order.
/// A changed success commits the changed domains once; unchanged success and every returned error
/// preserve the caller's original Scene. The report owns final-generation target IDs and evidence.
#[allow(clippy::result_large_err)]
#[inline(always)]
pub fn prepare_triangles(
    input: &mut ValidatedScene,
    targets: &[PrimitiveId],
    options: TrianglePreparationOptions,
    control: PostProcessControl,
) -> Result<PostProcessReport, PostProcessRunError> {
    #[cfg(feature = "tracing")]
    let _span = tracing::info_span!("baozi.postprocess.prepare_triangles").entered();
    let operation = PostProcessOperation::PrepareTriangles {
        input_generation: input.generation(),
        options,
    };
    run(
        input,
        Selection::Explicit(targets),
        options,
        control,
        operation,
    )
}

/// Prepare every surface primitive atomically in canonical Scene mesh/primitive order.
/// Points and lines retain their topology and all authored fields, including normals and tangents.
/// Discovery borrows primitives directly without target lookups. Changed preparation retains
/// the observed selection count, with payload rows only for actual changes. Surfaces use the
/// same policies and single transaction as [`prepare_triangles`]. A changed report summarizes
/// field writes and lends remaps for topology lowering. Empty and non-surface Scenes finish unchanged.
/// The topology summary also finishes list-only Scenes unchanged when normals are not requested
/// and tangents are preserved. These unchanged requests perform no discovery actions or allocation,
/// while retaining initial and final control checks.
/// Any returned error preserves the caller's original Scene and generation.
#[allow(clippy::result_large_err)]
#[inline(always)]
pub fn prepare_scene_triangles(
    input: &mut ValidatedScene,
    options: TrianglePreparationOptions,
    control: PostProcessControl,
) -> Result<PostProcessReport, PostProcessRunError> {
    #[cfg(feature = "tracing")]
    let _span = tracing::info_span!("baozi.postprocess.prepare_scene_triangles").entered();
    let operation = PostProcessOperation::PrepareTriangles {
        input_generation: input.generation(),
        options,
    };
    run(input, Selection::Scene, options, control, operation)
}

#[derive(Clone, Copy)]
pub(crate) enum Selection<'targets> {
    Explicit(&'targets [PrimitiveId]),
    Scene,
}

impl Selection<'_> {
    fn prepares(
        self,
        topology: TopologyKind,
        lowering: TriangleLowering,
    ) -> Result<bool, PostProcessCause> {
        if matches!(self, Self::Scene)
            && matches!(
                topology,
                TopologyKind::Points
                    | TopologyKind::LineList
                    | TopologyKind::LineStrip
                    | TopologyKind::LineLoop
            )
        {
            return Ok(false);
        }
        if !matches!(
            topology,
            TopologyKind::TriangleList
                | TopologyKind::TriangleStrip
                | TopologyKind::TriangleFan
                | TopologyKind::Polygons
        ) || lowering == TriangleLowering::Preserve && topology != TopologyKind::TriangleList
        {
            return Err(PostProcessCause::UnsupportedTopology(topology));
        }
        Ok(true)
    }
}

#[allow(clippy::result_large_err)]
#[inline(always)]
pub(crate) fn run(
    input: &mut ValidatedScene,
    selection: Selection<'_>,
    options: TrianglePreparationOptions,
    control: PostProcessControl,
    operation: PostProcessOperation,
) -> Result<PostProcessReport, PostProcessRunError> {
    let (prepared, runtime_options, prefix) = {
        let scene = &*input;
        let mut host = lean::Host::new(control.into_runtime(), options.budgets.max_work_actions);
        let inspected = host.inspect(scene, selection, options);
        let (control, prefix) = host.into_parts();
        #[cfg(test)]
        cleanup_tests::record(cleanup_tests::Event::PreparationPrefix {
            attempted: prefix.attempted_work_actions(),
            consumed: prefix.consumed_work_actions(),
        });
        match inspected {
            Ok(Some(discovery)) => {
                let mut options = options;
                options.budgets.max_work_actions -= prefix.attempted_work_actions();
                let prepared = prepare_unbound(scene, discovery, selection, options, control);
                (prepared, options, prefix)
            }
            result => {
                #[cfg(test)]
                if result.is_ok() {
                    cleanup_tests::preparation_returned(None);
                }
                let closed = control.finish_read_only(
                    result
                        .is_ok()
                        .then(crate::operation::runtime::final_progress),
                );
                let cause = match (result, closed) {
                    (_, Err(cause)) => Some(PostProcessCause::Control(cause)),
                    (Err(cause), Ok(())) => Some(cause),
                    (Ok(_), Ok(())) => None,
                };
                if let Some(cause) = cause {
                    return Err(PostProcessRunError::Rejected {
                        operation,
                        cause,
                        resources: prefix,
                    });
                }
                return Ok(PostProcessReport::geometry(
                    operation,
                    scene.generation(),
                    prefix,
                    None,
                ));
            }
        }
    };
    run_prepared(input, prepared, runtime_options, operation, prefix)
}

#[allow(clippy::result_large_err)]
fn prepare_unbound<'scene, I: Iterator<Item = baozi_core::PrimitiveRef<'scene>>>(
    scene: &'scene ValidatedScene,
    discovery: lean::Discovery<'scene, '_, I>,
    selection: Selection<'_>,
    options: TrianglePreparationOptions,
    control: crate::operation::RuntimePostProcessControl,
) -> Result<OwnedPreparation, crate::operation::runtime::EditInvocationError> {
    let plan = match crate::operation::runtime::plan_selected_runtime(options.budgets) {
        Ok(plan) => plan,
        Err(failure) => {
            drop(discovery);
            return Err(failure.finish_unstarted(control));
        }
    };
    let mut operation = match plan.start_operation(control) {
        Ok(operation) => operation,
        Err(failure) => {
            drop(discovery);
            return Err(failure);
        }
    };
    let prepared = operation.with_action_execution(|runtime| {
        let prepared = input::prepare(scene, discovery, selection, options, runtime)?;
        #[cfg(test)]
        cleanup_tests::preparation_returned(Some(&prepared));
        Ok::<_, PostProcessCause>(prepared)
    });
    Ok((operation, prepared))
}

type OwnedPreparation = (
    crate::operation::runtime::DirectEditOperation,
    Result<input::PreparedSelection, PostProcessCause>,
);

#[inline(never)]
#[allow(clippy::result_large_err)]
fn run_prepared(
    input: &mut ValidatedScene,
    prepared: Result<OwnedPreparation, crate::operation::runtime::EditInvocationError>,
    options: TrianglePreparationOptions,
    operation: PostProcessOperation,
    prefix: PostProcessResourceEvidence,
) -> Result<PostProcessReport, PostProcessRunError> {
    let selected_count = prepared
        .as_ref()
        .ok()
        .and_then(|(_, selection)| selection.as_ref().ok())
        .map_or(0, |selection| selection.selected_count);
    let (result, invocation_failure) = {
        let mut invocation_error = None;
        let mut result = match prepared {
            Ok((runtime, prepared)) => {
                execute_prepared(input, runtime, prepared, options, &mut invocation_error)
            }
            Err(cause) => Err(EditFailure::invocation(cause, &mut invocation_error)),
        };
        match &mut result {
            Ok(EditTerminal::Unchanged { resources } | EditTerminal::Changed { resources, .. })
            | Err(EditFailure::Rejected { resources, .. }) => {
                resources.prepend_preparation(&prefix);
            }
            Err(EditFailure::Invocation) => {}
        }
        (
            result,
            invocation_error.map(|error| error.with_preparation_resources(prefix)),
        )
    };
    finish_preparation(
        input.generation(),
        operation,
        result,
        invocation_failure,
        selected_count,
    )
}

#[allow(clippy::result_large_err)]
fn execute_prepared(
    source: &mut ValidatedScene,
    operation: crate::operation::runtime::DirectEditOperation,
    prepared: Result<input::PreparedSelection, PostProcessCause>,
    options: TrianglePreparationOptions,
    invocation_error: &mut Option<crate::operation::runtime::EditInvocationError>,
) -> Result<EditTerminal<SceneGeometrySelectionEvidence>, EditFailure> {
    let mut transaction =
        crate::operation::runtime::DirectEditTransaction::from_operation(source, operation);
    let mut prepared = match prepared {
        Ok(prepared) => prepared,
        Err(cause) => {
            return finish_no_output(transaction, Some((REJECTION_CODE, cause)), invocation_error);
        }
    };
    #[cfg(test)]
    cleanup_tests::capture_starting(&prepared);
    let candidate = {
        let selection = transaction.with_action_execution(|_, runtime| {
            baozi_core::__scene_integration::integration::SceneGeometryPlanStorage::try_new(
                runtime,
                PostProcessDimension::ScratchBytes as usize,
                prepared.replacements(),
            )
        });
        match selection {
            Ok(selection) => build_changed(
                &mut transaction,
                PreparedEdit {
                    selection,
                    limits: baozi_core::SceneValidationLimits::default()
                        .with_max_work(options.budgets.max_work_actions)
                        .with_max_scratch_bytes(options.budgets.storage_bytes),
                },
            ),
            Err(cause) => {
                drop(prepared);
                return finish_no_output(
                    transaction,
                    Some((REJECTION_CODE, cause.into())),
                    invocation_error,
                );
            }
        }
    };
    drop(prepared);
    let candidate = match candidate {
        Ok(Some(candidate)) => Ok(candidate),
        Ok(None) => return finish_no_output(transaction, None, invocation_error),
        Err(cause) => Err(cause),
    };
    finish_changed(
        candidate,
        transaction,
        invocation_error,
        |transaction, candidate| {
            transaction.complete_geometry(candidate, crate::operation::runtime::final_progress())
        },
    )
}

// Build the public result after materialization releases its nested stack frames.
#[expect(
    clippy::result_large_err,
    reason = "the public error owns its original invocation failure without allocating"
)]
fn finish_preparation(
    output_generation: baozi_core::SceneGenerationId,
    operation: PostProcessOperation,
    result: Result<EditTerminal<SceneGeometrySelectionEvidence>, EditFailure>,
    invocation_failure: Option<crate::PostProcessInvocationFailure>,
    selected_count: usize,
) -> Result<PostProcessReport, PostProcessRunError> {
    match result {
        Ok(EditTerminal::Unchanged { resources }) => Ok(PostProcessReport::geometry(
            operation,
            output_generation,
            resources,
            None,
        )),
        Ok(EditTerminal::Changed {
            evidence,
            resources,
        }) => Ok(PostProcessReport::geometry(
            operation,
            output_generation,
            resources,
            Some(GeometryPreparationReport::new(evidence, selected_count)),
        )),
        Err(error) => Err(error.into_error(operation, invocation_failure)),
    }
}

#[cfg(test)]
mod work_budget_tests {
    use super::*;

    #[test]
    fn default_work_and_storage_budgets_admit_empty_selection() {
        let mut scene = crate::test_fixtures::canonical_triangle_scene();
        let generation = scene.generation();
        let result = prepare_triangles(
            &mut scene,
            &[],
            TrianglePreparationOptions::default(),
            PostProcessControl::default(),
        )
        .unwrap();
        assert_eq!(scene.generation(), generation);
        assert_eq!(
            result.disposition(),
            crate::PostProcessRunDisposition::Unchanged
        );
    }

    #[test]
    fn default_work_and_storage_budgets_publish_the_actual_quad_evidence() {
        for whole_scene in [false, true] {
            let mut scene = crate::test_fixtures::canonical_quad_scene();
            let target = scene
                .meshes()
                .next()
                .unwrap()
                .primitives()
                .next()
                .unwrap()
                .id();
            let generation = scene.generation();
            let result = if whole_scene {
                prepare_scene_triangles(
                    &mut scene,
                    TrianglePreparationOptions::default(),
                    PostProcessControl::default(),
                )
            } else {
                prepare_triangles(
                    &mut scene,
                    &[target],
                    TrianglePreparationOptions::default(),
                    PostProcessControl::default(),
                )
            }
            .unwrap();
            assert_ne!(scene.generation(), generation);
            assert_eq!(
                result.disposition(),
                crate::PostProcessRunDisposition::Changed
            );
            let geometry = crate::test_fixtures::geometry(&result);
            assert_eq!(geometry.selected_target_count(), 1);
            assert_eq!(geometry.field_effects(), GeometryFieldEffects::default());
            assert_eq!(geometry.remaps().len(), 1);
            let remap = geometry.remaps().next().unwrap();
            assert_eq!(remap.input_target(), target);
            assert_eq!(
                remap.output_target(),
                geometry.resolve_primitive(&scene, target).unwrap().id()
            );
            let resources = result.resources();
            assert!(
                resources.attempted_work_actions()
                    <= PostProcessBudgets::default().max_work_actions
            );
            assert!(resources.consumed_work_actions() <= resources.attempted_work_actions());
        }
    }

    #[test]
    fn quad_evidence_uses_the_exact_real_work_budget_without_a_terminal_reserve() {
        let mut baseline = crate::test_fixtures::canonical_quad_scene();
        let target = baseline
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .id();
        let report = prepare_triangles(
            &mut baseline,
            &[target],
            TrianglePreparationOptions::default(),
            PostProcessControl::default(),
        )
        .unwrap();
        let completed_work = report.resources().consumed_work_actions();
        assert_eq!(report.resources().attempted_work_actions(), completed_work);
        let exact_budget = completed_work;

        for maximum in [exact_budget, exact_budget - 1] {
            let (mut scene, import) = crate::test_fixtures::canonical_quad_import().into_parts();
            let target = scene
                .meshes()
                .next()
                .unwrap()
                .primitives()
                .next()
                .unwrap()
                .id();
            let generation = scene.generation();
            let result = prepare_triangles(
                &mut scene,
                &[target],
                TrianglePreparationOptions {
                    budgets: PostProcessBudgets {
                        max_work_actions: maximum,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                PostProcessControl::default(),
            );
            if maximum == exact_budget {
                let actual = result.expect("the exact total of real work actions must fit");
                assert_eq!(
                    actual.disposition(),
                    crate::PostProcessRunDisposition::Changed
                );
                assert_ne!(scene.generation(), generation);
                assert!(actual.matches_scene(&scene));
                assert_eq!(actual.resources().attempted_work_actions(), completed_work);
                assert_eq!(actual.resources().consumed_work_actions(), completed_work);
                let expected = crate::test_fixtures::geometry(&report)
                    .remaps()
                    .next()
                    .unwrap();
                let actual = crate::test_fixtures::geometry(&actual)
                    .remaps()
                    .next()
                    .unwrap();
                assert_eq!(
                    actual.source_corner_origins(),
                    expected.source_corner_origins()
                );
                assert_eq!(actual.source_face_triangle_offsets(), &[0, 2]);
            } else {
                let PostProcessRunError::Rejected {
                    cause, resources, ..
                } = result.expect_err("one fewer ordinary work action must reject")
                else {
                    panic!("the exact boundary must retain its preparation failure")
                };
                assert_eq!(scene.generation(), generation);
                assert!(import.matches_scene(&scene));
                let PostProcessCause::Runtime(baozi_operation::StoreRuntimeError::Ledger(
                    baozi_operation::LedgerCause::LimitExceeded {
                        class: baozi_operation::CounterClass::Attempted,
                        dimension,
                        value,
                        limit,
                    },
                )) = &cause
                else {
                    panic!("one fewer work action must retain the actual ledger cause: {cause:?}")
                };
                assert_eq!(*value, limit + 1);
                assert_eq!(*dimension, PostProcessDimension::Work);
                assert_eq!(resources.consumed_work_actions(), maximum);
                assert_eq!(resources.attempted_work_actions(), maximum + 1);
                assert!(std::error::Error::source(&cause).is_some());
            }
        }
    }

    #[test]
    fn small_admitted_work_budget_returns_the_input_with_terminal_evidence() {
        let (mut scene, import) = crate::test_fixtures::canonical_quad_import().into_parts();
        let target = scene
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .id();
        let generation = scene.generation();
        let options = TrianglePreparationOptions {
            budgets: PostProcessBudgets {
                max_work_actions: 6,
                ..Default::default()
            },
            ..Default::default()
        };
        let failure = prepare_triangles(
            &mut scene,
            &[target],
            options,
            PostProcessControl::default(),
        )
        .unwrap_err();
        assert_eq!(scene.generation(), generation);
        assert!(import.matches_scene(&scene));
        let PostProcessRunError::Rejected {
            cause, resources, ..
        } = &failure
        else {
            panic!("selected preparation failure")
        };
        let PostProcessCause::Runtime(baozi_operation::StoreRuntimeError::Ledger(
            baozi_operation::LedgerCause::LimitExceeded {
                class: baozi_operation::CounterClass::Attempted,
                dimension,
                value,
                limit,
            },
        )) = cause
        else {
            panic!("the actual denied work admission must remain typed: {failure:?}")
        };
        assert_eq!(*value, limit + 1);
        // Lookup and effect discovery completed two actions before this canonical budget.
        assert_eq!(*limit, 4);
        assert_eq!(*dimension, PostProcessDimension::Work);
        assert!(std::error::Error::source(cause).is_some());
        assert_eq!(resources.attempted_work_actions(), 7);
        assert_eq!(resources.consumed_work_actions(), 6);
    }
}
