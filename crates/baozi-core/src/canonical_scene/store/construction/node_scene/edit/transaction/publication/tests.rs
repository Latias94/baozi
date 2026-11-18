//! The actual candidate/direct-operation seam owns evidence through terminal acceptance.

use crate::canonical_scene::store::typed_storage::geometry::fixtures::{
    GeometryReplacementFixture as SceneGeometryReplacement, capture_geometry_fixtures,
};

use super::super::super::tests::{
    EditOperation, direct_scene_edit_operation, publish_space_edit, try_build_geometry_scene,
};
use super::super::SceneEditRejection;
use super::*;
use crate::canonical_scene::store::construction::final_progress;
use crate::{SceneValidationLimits, ValidatedScene};

use baozi_operation::{
    CancellationOrigin, CancellationSignal, OperationControl, StorePreparationFailureClass,
    StoreRuntimeError,
};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
};

fn live_output_bytes(operation: &mut EditOperation<'_>) -> u64 {
    use crate::canonical_scene::store::construction::TestDimension;
    operation
        .operation
        .with_exclusive_execution::<_, StoreRuntimeError<TestDimension>>(|runtime| {
            runtime
                .dimension_state(TestDimension::SceneOutput as usize)
                .map(|state| state.live_bytes())
        })
        .unwrap()
}

fn build_space(operation: &mut EditOperation<'_>) -> super::super::SceneSpaceEditCandidate {
    operation
        .build_space(
            TargetSpace::STANDARD,
            Some(TargetSpace::STANDARD),
            SceneValidationLimits::default(),
        )
        .unwrap()
        .expect("the source declaration changes")
}

fn build_geometry(
    operation: &mut EditOperation<'_>,
    evidence_dimension: usize,
) -> super::super::SceneGeometryEditCandidate {
    use crate::canonical_scene::store::construction::TestDimension;
    use crate::canonical_scene::store::typed_storage::edit::VectorValues;

    let target = operation
        .with_action_execution::<_, StoreRuntimeError<TestDimension>>(|input, _| {
            Ok(input
                .meshes()
                .next()
                .unwrap()
                .primitives()
                .next()
                .unwrap()
                .id())
        })
        .unwrap();
    let replacements = [SceneGeometryReplacement {
        normals: Some(VectorValues::F64(&[[0.0, 0.0, 1.0]; 3])),
        ..SceneGeometryReplacement::new(target)
    }];
    let mut rows = operation
        .with_action_execution(|_, execution| {
            capture_geometry_fixtures(
                execution,
                TestDimension::ScratchBytes as usize,
                replacements.into_iter(),
            )
        })
        .unwrap();
    operation
        .build_geometry(
            rows.scratch(),
            SceneValidationLimits::default(),
            evidence_dimension,
        )
        .unwrap()
}

fn assert_original_source(input: &ValidatedScene, generation: SceneGenerationId) {
    assert_eq!(input.generation(), generation);
    assert_eq!(
        input.as_node_scene().tables.spatial.space,
        crate::SceneSpace::UNKNOWN
    );
    assert_eq!(input.as_node_scene().read_nodes().nodes.len(), 2);
    let primitive = input.meshes().next().unwrap().primitives().next().unwrap();
    assert!(
        primitive
            .normals(crate::attribute::AttributeDomain::Corner)
            .is_none()
    );
    let crate::AttributeData::DenseF64 { values, .. } = primitive.positions().unwrap().data()
    else {
        panic!("source positions retain F64");
    };
    assert_eq!(
        values
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>(),
        [-0.0_f64, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0].map(f64::to_bits)
    );
}

#[test]
fn late_scene_attachment_keeps_original_work_and_live_scratch() {
    use super::super::super::tests::direct_scene_edit_runtime;
    use crate::canonical_scene::store::construction::TestDimension;

    let original = try_build_geometry_scene(SceneGenerationId::reserve).unwrap();
    let mut input = ValidatedScene::from_node_scene(original.scene);
    let generation = input.generation();
    let (mut original, policy, evidence_dimension) =
        direct_scene_edit_runtime(OperationControl::default());
    let target = original
        .with_action_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            execution.begin_action(1)?;
            let target = input
                .meshes()
                .next()
                .unwrap()
                .primitives()
                .next()
                .unwrap()
                .id();
            execution.complete_action()?;
            Ok(target)
        })
        .unwrap();
    let bytes = 64;
    let scratch = original
        .with_exclusive_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            Ok(execution
                .ordinary_storage()
                .reserve(policy.scratch_dimension, bytes)?
                .bind_storage([0_u8; 64]))
        })
        .unwrap();
    let mut transaction = EditOperation::from_operation(&mut input, original);
    transaction
        .operation
        .with_exclusive_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            assert_eq!(execution.work_counters(policy.work_dimension)?, (1, 1));
            assert_eq!(
                execution
                    .dimension_state(policy.scratch_dimension)?
                    .live_bytes(),
                bytes
            );
            Ok(())
        })
        .unwrap();
    drop(scratch);
    transaction
        .operation
        .with_exclusive_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            assert_eq!(
                execution
                    .dimension_state(policy.scratch_dimension)?
                    .live_bytes(),
                0
            );
            Ok(())
        })
        .unwrap();
    let candidate = build_geometry(&mut transaction, evidence_dimension);
    let finished = transaction
        .complete_geometry(candidate, final_progress())
        .unwrap();
    assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
    let evidence = finished.evidence.unwrap();
    assert_eq!(evidence.field_effects().normal_writes, 1);
    assert_eq!(evidence.remaps().len(), 0);
    assert_eq!(
        evidence.resolve_primitive(&input, target).unwrap().id(),
        target.rebind(input.generation())
    );
    assert!(finished.resources.consumed_work() > 1);
    assert!(finished.resources.peak_staging_bytes() >= bytes);
    assert_ne!(input.generation(), generation);
}

#[test]
fn inline_space_facts_survive_scene() {
    let original = try_build_geometry_scene(SceneGenerationId::reserve).unwrap();
    let mut input = ValidatedScene::from_node_scene(original.scene);
    let input_generation = input.generation();
    let (mut operation, _, _) =
        direct_scene_edit_operation(&mut input, OperationControl::default());
    let candidate = build_space(&mut operation);
    let completed = operation
        .complete_space(candidate, final_progress())
        .unwrap();
    assert_eq!(completed.terminal_cause, StoreTerminalCause::Success);
    assert!(completed.control_cause.is_none());
    let evidence = completed.evidence.unwrap();
    let output_generation = input.generation();
    assert_ne!(input_generation, output_generation);

    drop(input);

    assert!(completed.resources.consumed_work() > 0);

    assert_eq!(evidence.input_generation(), input_generation);
    assert_eq!(evidence.output_generation(), output_generation);
    assert_eq!(evidence.source(), TargetSpace::STANDARD);
    assert_eq!(evidence.target(), TargetSpace::STANDARD);
    assert_eq!(evidence.triangle_corner_order(), [0, 1, 2]);
    assert!(evidence.assumed_source_field(SceneSpaceField::UnitScaleToMeters));
}

#[test]
fn foreign_direct_completion_discards_the_candidate_before_generation_reservation() {
    let generations = AtomicU64::new(0);
    let original =
        try_build_geometry_scene(|| SceneGenerationId::reserve_from(&generations)).unwrap();
    let mut input = ValidatedScene::from_node_scene(original.scene);
    let generation = input.generation();

    let (mut first, _, evidence_dimension) =
        direct_scene_edit_operation(&mut input, OperationControl::default());
    let baseline = live_output_bytes(&mut first);
    let candidate = build_geometry(&mut first, evidence_dimension);
    assert!(live_output_bytes(&mut first) > baseline);
    let other_generations = AtomicU64::new(0);
    let other =
        try_build_geometry_scene(|| SceneGenerationId::reserve_from(&other_generations)).unwrap();
    let mut other_input = ValidatedScene::from_node_scene(other.scene);
    let other_generation = other_input.generation();
    assert_eq!(generation, other_generation);
    let (second, _, _) = direct_scene_edit_operation(&mut other_input, OperationControl::default());
    let finished = second
        .complete_geometry_with_generation_source(candidate, final_progress(), || {
            panic!("foreign origin must reject before reserving a generation")
        })
        .unwrap();
    assert!(finished.evidence.is_none());
    assert!(
        matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
        if cause.class() == StorePreparationFailureClass::ProductGraph)
    );
    drop(finished);
    assert_original_source(&other_input, other_generation);
    assert_eq!(live_output_bytes(&mut first), baseline);
    drop(
        first
            .finish_without_output(Some(0x5343_1201), final_progress())
            .unwrap(),
    );

    assert_original_source(&input, generation);
    drop(input);
}

#[test]
fn space_resolution_observes_the_actual_mutable_source_and_unchanged_keeps_generation() {
    let original = try_build_geometry_scene(SceneGenerationId::reserve).unwrap();
    let mut input = ValidatedScene::from_node_scene(original.scene);
    let first = publish_space_edit(
        &mut input,
        TargetSpace::STANDARD,
        Some(TargetSpace::STANDARD),
    );
    let generation = input.generation();
    assert_eq!(
        input.as_node_scene().tables.spatial.space,
        crate::SceneSpace::STANDARD_TARGET
    );

    let (mut operation, _, _) =
        direct_scene_edit_operation(&mut input, OperationControl::default());
    let candidate = operation
        .build_space(
            TargetSpace::STANDARD,
            None,
            SceneValidationLimits::default(),
        )
        .unwrap();
    assert!(candidate.is_none());
    let completed = operation
        .finish_without_output(None, final_progress())
        .unwrap();
    assert!(completed.evidence.is_none());
    assert_eq!(completed.terminal_cause, StoreTerminalCause::Success);
    assert_eq!(input.generation(), generation);
    assert_eq!(
        input.as_node_scene().tables.spatial.space,
        crate::SceneSpace::STANDARD_TARGET
    );
    assert_eq!(first.evidence.output_generation(), generation);
}

struct Cancel(Arc<AtomicBool>);
impl CancellationSignal for Cancel {
    fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

#[test]
fn cancellation_after_build_keeps_source_and_prevents_generation_reservation() {
    let generations = AtomicU64::new(0);
    let original =
        try_build_geometry_scene(|| SceneGenerationId::reserve_from(&generations)).unwrap();
    let mut input = ValidatedScene::from_node_scene(original.scene);
    let generation = input.generation();

    let stop = Arc::new(AtomicBool::new(false));
    let (mut operation, _, evidence_dimension) = direct_scene_edit_operation(
        &mut input,
        OperationControl::default().with_cancellation(Cancel(Arc::clone(&stop))),
    );
    let candidate = build_geometry(&mut operation, evidence_dimension);
    stop.store(true, Ordering::Relaxed);
    let completed = operation
        .complete_geometry_with_generation_source(candidate, final_progress(), || {
            panic!("final cancellation precedes generation reservation")
        })
        .unwrap();
    assert!(completed.evidence.is_none());
    assert!(matches!(
        completed.control_cause,
        Some(ControlCause::Cancelled {
            origin: CancellationOrigin::Signal
        })
    ));
    assert_eq!(generations.load(Ordering::Relaxed), 1);
    assert_original_source(&input, generation);
    drop(completed);

    drop(input);
}

#[test]
fn space_final_cancellation_preserves_the_actual_source_and_generation() {
    let original = try_build_geometry_scene(SceneGenerationId::reserve).unwrap();
    let mut input = ValidatedScene::from_node_scene(original.scene);
    let generation = input.generation();
    let stop = Arc::new(AtomicBool::new(false));
    let (mut operation, _, _) = direct_scene_edit_operation(
        &mut input,
        OperationControl::default().with_cancellation(Cancel(Arc::clone(&stop))),
    );
    let candidate = build_space(&mut operation);
    stop.store(true, Ordering::Relaxed);
    let completed = operation
        .complete_space(candidate, final_progress())
        .unwrap();
    assert!(completed.evidence.is_none());
    assert!(matches!(
        completed.control_cause,
        Some(ControlCause::Cancelled {
            origin: CancellationOrigin::Signal
        })
    ));
    assert_original_source(&input, generation);
}

#[test]
fn foreign_space_candidate_is_rejected_without_updating_either_actual_source() {
    let first_generations = AtomicU64::new(0);
    let second_generations = AtomicU64::new(0);
    let first =
        try_build_geometry_scene(|| SceneGenerationId::reserve_from(&first_generations)).unwrap();
    let second =
        try_build_geometry_scene(|| SceneGenerationId::reserve_from(&second_generations)).unwrap();
    let mut first_input = ValidatedScene::from_node_scene(first.scene);
    let mut second_input = ValidatedScene::from_node_scene(second.scene);
    let first_generation = first_input.generation();
    let second_generation = second_input.generation();
    assert_eq!(first_generation, second_generation);
    let (mut operation, _, _) =
        direct_scene_edit_operation(&mut first_input, OperationControl::default());
    let baseline = live_output_bytes(&mut operation);
    let target = TargetSpace::try_new(
        crate::Handedness::Right,
        crate::Axis::PositiveY,
        crate::Axis::NegativeZ,
        0.5,
        crate::FrontFaceWinding::CounterClockwise,
    )
    .unwrap();
    // Scaling Position values stages real backing charged to the originating operation.
    let candidate = operation
        .build_space(
            target,
            Some(TargetSpace::STANDARD),
            SceneValidationLimits::default(),
        )
        .unwrap()
        .expect("unit conversion changes the source geometry");
    assert!(live_output_bytes(&mut operation) > baseline);
    let (foreign, _, _) =
        direct_scene_edit_operation(&mut second_input, OperationControl::default());
    let completed = foreign.complete_space(candidate, final_progress()).unwrap();
    assert!(completed.evidence.is_none());
    assert!(
        matches!(completed.terminal_cause, StoreTerminalCause::Failure(cause)
        if cause.class() == StorePreparationFailureClass::ProductGraph)
    );
    assert_eq!(live_output_bytes(&mut operation), baseline);
    drop(
        operation
            .finish_without_output(Some(0x5343_1201), final_progress())
            .unwrap(),
    );
    assert_original_source(&first_input, first_generation);
    assert_original_source(&second_input, second_generation);
}

#[test]
fn final_ledger_failure_releases_staged_domains_and_preserves_source_and_generation() {
    use crate::canonical_scene::store::construction::TestDimension;
    use baozi_operation::{LedgerCause, StoreCompletionError};
    for geometry in [false, true] {
        let original = try_build_geometry_scene(SceneGenerationId::reserve).unwrap();
        let mut input = ValidatedScene::from_node_scene(original.scene);
        let generation = input.generation();
        let (mut operation, policy, evidence_dimension) =
            direct_scene_edit_operation(&mut input, OperationControl::default());
        let selected = geometry.then(|| build_geometry(&mut operation, evidence_dimension));
        let space = (!geometry).then(|| build_space(&mut operation));
        let scratch_bytes = 4;
        let scratch = operation
            .operation
            .with_exclusive_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
                Ok(execution
                    .ordinary_storage()
                    .reserve(policy.scratch_dimension, scratch_bytes)?
                    .bind_storage([0_u8; 4]))
            })
            .unwrap();
        let failure = if let Some(candidate) = selected {
            operation
                .complete_geometry_with_generation_source(candidate, final_progress(), || {
                    panic!("terminal ledger failure precedes generation reservation")
                })
                .err()
                .expect("escaped scratch must reject finalization")
        } else {
            operation
                .complete_space(space.unwrap(), final_progress())
                .err()
                .expect("escaped scratch must reject finalization")
        };
        assert!(
            matches!(failure, StoreCompletionError::Ledger(LedgerCause::LiveReservationsRemain { bytes }) if bytes == scratch_bytes)
        );
        assert_original_source(&input, generation);
        drop(scratch);
        assert_original_source(&input, generation);
    }
}

#[test]
fn caught_extension_panic_rejects_staged_geometry_without_changing_the_source() {
    use crate::canonical_scene::store::construction::TestDimension;
    let original = try_build_geometry_scene(SceneGenerationId::reserve).unwrap();
    let mut input = ValidatedScene::from_node_scene(original.scene);
    let generation = input.generation();
    let (mut operation, policy, evidence_dimension) =
        direct_scene_edit_operation(&mut input, OperationControl::default());
    let candidate = build_geometry(&mut operation, evidence_dimension);
    let result: Result<(), StoreRuntimeError<TestDimension>> =
        operation.operation.with_exclusive_execution(|execution| {
            let panic = catch_unwind(AssertUnwindSafe(|| {
                execution.run_observed_fallible_action(
                    policy.work_dimension,
                    1,
                    || -> Result<(), std::convert::Infallible> { panic!("edit extension failed") },
                )
            }));
            assert!(panic.is_err());
            execution.settle_returned_callback();
            Ok(())
        });
    assert!(result.is_err());
    let completed = operation
        .complete_geometry_with_generation_source(candidate, final_progress(), || {
            panic!("a caught extension panic cannot reserve a generation")
        })
        .unwrap();
    assert!(completed.evidence.is_none());
    assert!(
        matches!(completed.terminal_cause, StoreTerminalCause::Failure(cause)
        if cause.class() == StorePreparationFailureClass::ProductGraph)
    );
    assert_original_source(&input, generation);
}

#[test]
fn generation_exhaustion_returns_the_typed_code_and_releases_the_unpublished_candidate() {
    let original = try_build_geometry_scene(SceneGenerationId::reserve).unwrap();
    let mut input = ValidatedScene::from_node_scene(original.scene);
    let generation = input.generation();

    let (mut operation, _, evidence_dimension) =
        direct_scene_edit_operation(&mut input, OperationControl::default());
    let candidate = build_geometry(&mut operation, evidence_dimension);
    let completed = operation
        .complete_geometry_with_generation_source(candidate, final_progress(), || {
            Err(SceneGenerationError::Exhausted)
        })
        .unwrap();
    assert!(completed.evidence.is_none());
    assert!(
        matches!(completed.terminal_cause, StoreTerminalCause::Failure(cause)
        if cause.class() == StorePreparationFailureClass::Requested
            && cause.code() == SceneEditGenerationRejection.stable_code())
    );
    drop(completed);
    assert_original_source(&input, generation);

    publish_space_edit(
        &mut input,
        TargetSpace::STANDARD,
        Some(TargetSpace::STANDARD),
    );

    drop(input);
}

#[test]
fn generation_callback_panic_preserves_source_and_burns_only_its_actual_reservation() {
    let generations = AtomicU64::new(0);
    let original =
        try_build_geometry_scene(|| SceneGenerationId::reserve_from(&generations)).unwrap();
    let mut input = ValidatedScene::from_node_scene(original.scene);
    let generation = input.generation();

    let (mut operation, _, evidence_dimension) =
        direct_scene_edit_operation(&mut input, OperationControl::default());
    let candidate = build_geometry(&mut operation, evidence_dimension);
    let panic = catch_unwind(AssertUnwindSafe(|| {
        let _ =
            operation.complete_geometry_with_generation_source(candidate, final_progress(), || {
                let _generation = SceneGenerationId::reserve_from(&generations).unwrap();
                panic!("edit generation callback")
            });
    }))
    .expect_err("generation callback unwind must resume");
    assert_eq!(
        panic.downcast_ref::<&str>(),
        Some(&"edit generation callback")
    );
    assert_eq!(generations.load(Ordering::Relaxed), 2);
    assert_original_source(&input, generation);

    let (mut sibling, _, evidence_dimension) =
        direct_scene_edit_operation(&mut input, OperationControl::default());
    let candidate = build_geometry(&mut sibling, evidence_dimension);
    let completed = sibling
        .complete_geometry_with_generation_source(candidate, final_progress(), || {
            SceneGenerationId::reserve_from(&generations)
        })
        .unwrap();
    assert_eq!(completed.terminal_cause, StoreTerminalCause::Success);
    assert!(completed.control_cause.is_none());
    assert!(completed.evidence.is_some());
    assert!(input.generation() > generation);

    assert_eq!(generations.load(Ordering::Relaxed), 3);
    drop(completed);
    drop(input);
}

#[test]
fn generation_capture_drop_panic_burns_once_and_unwind_adds_no_control_polls() {
    struct PollCounter(Arc<AtomicUsize>);
    impl CancellationSignal for PollCounter {
        fn is_cancelled(&self) -> bool {
            self.0.fetch_add(1, Ordering::Relaxed);
            false
        }
    }
    struct Capture<'a> {
        drops: &'a std::cell::Cell<usize>,
        polls_at_drop: &'a std::cell::Cell<usize>,
        polls: &'a AtomicUsize,
    }
    impl Drop for Capture<'_> {
        fn drop(&mut self) {
            self.drops.set(self.drops.get() + 1);
            self.polls_at_drop.set(self.polls.load(Ordering::Relaxed));
            panic!("edit generation capture drop");
        }
    }
    let generations = AtomicU64::new(0);
    let original =
        try_build_geometry_scene(|| SceneGenerationId::reserve_from(&generations)).unwrap();
    let mut input = ValidatedScene::from_node_scene(original.scene);
    let generation = input.generation();

    let polls = Arc::new(AtomicUsize::new(0));
    let (mut operation, _, evidence_dimension) = direct_scene_edit_operation(
        &mut input,
        OperationControl::default().with_cancellation(PollCounter(Arc::clone(&polls))),
    );
    let candidate = build_geometry(&mut operation, evidence_dimension);
    let drops = std::cell::Cell::new(0);
    let polls_at_drop = std::cell::Cell::new(0);
    let capture = Capture {
        drops: &drops,
        polls_at_drop: &polls_at_drop,
        polls: &polls,
    };
    let panic = catch_unwind(AssertUnwindSafe(|| {
        let _ =
            operation.complete_geometry_with_generation_source(candidate, final_progress(), || {
                let _capture = capture;
                SceneGenerationId::reserve_from(&generations)
            });
    }))
    .expect_err("generation capture unwind must resume");
    assert_eq!(
        panic.downcast_ref::<&str>(),
        Some(&"edit generation capture drop")
    );
    assert_eq!(drops.get(), 1);
    assert_eq!(generations.load(Ordering::Relaxed), 2);
    assert!(polls_at_drop.get() > 0);
    assert_eq!(polls.load(Ordering::Relaxed), polls_at_drop.get());

    assert_original_source(&input, generation);
    let (mut sibling, _, evidence_dimension) =
        direct_scene_edit_operation(&mut input, OperationControl::default());
    let candidate = build_geometry(&mut sibling, evidence_dimension);
    let completed = sibling
        .complete_geometry_with_generation_source(candidate, final_progress(), || {
            SceneGenerationId::reserve_from(&generations)
        })
        .unwrap();
    assert_eq!(completed.terminal_cause, StoreTerminalCause::Success);
    assert!(completed.control_cause.is_none());
    assert!(completed.evidence.is_some());
    assert!(input.generation() > generation);

    assert_eq!(generations.load(Ordering::Relaxed), 3);
    assert_eq!(polls.load(Ordering::Relaxed), polls_at_drop.get());
    drop(completed);
    drop(input);
}

#[test]
fn dropping_a_candidate_or_completion_preserves_the_actual_source_owner() {
    for publish in [false, true] {
        let generations = AtomicU64::new(0);
        let original =
            try_build_geometry_scene(|| SceneGenerationId::reserve_from(&generations)).unwrap();
        let mut input = ValidatedScene::from_node_scene(original.scene);
        let generation = input.generation();

        let (mut operation, _, evidence_dimension) =
            direct_scene_edit_operation(&mut input, OperationControl::default());
        let baseline = live_output_bytes(&mut operation);
        let candidate = build_geometry(&mut operation, evidence_dimension);
        assert!(live_output_bytes(&mut operation) > baseline);
        assert_eq!(generations.load(Ordering::Relaxed), 1);
        if publish {
            let completion = operation
                .complete_geometry_with_generation_source(candidate, final_progress(), || {
                    SceneGenerationId::reserve_from(&generations)
                })
                .unwrap();
            assert!(completion.evidence.is_some());
            assert_eq!(generations.load(Ordering::Relaxed), 2);
            drop(completion);
        } else {
            drop(candidate);
            assert_eq!(live_output_bytes(&mut operation), baseline);
            drop(
                operation
                    .finish_without_output(Some(0x5343_1201), final_progress())
                    .unwrap(),
            );
            assert_eq!(generations.load(Ordering::Relaxed), 1);
        }

        if publish {
            assert!(input.generation() > generation);
            let primitive = input.meshes().next().unwrap().primitives().next().unwrap();
            assert!(
                primitive
                    .normals(crate::attribute::AttributeDomain::Corner)
                    .is_some()
            );
        } else {
            assert_original_source(&input, generation);
        }
        drop(input);
    }
}

#[test]
fn direct_edit_keeps_the_cumulative_preflight_and_actual_write_work_limit() {
    use crate::canonical_scene::store::construction::TestDimension;
    use baozi_operation::{CounterClass, LedgerCause};

    let original = try_build_geometry_scene(SceneGenerationId::reserve).unwrap();
    let mut input = ValidatedScene::from_node_scene(original.scene);
    let generation = input.generation();
    let (mut probe, _, _) = direct_scene_edit_operation(&mut input, OperationControl::default());
    let candidate = build_space(&mut probe);
    drop(candidate);
    let completed = probe
        .finish_without_output(Some(0x5343_1201), final_progress())
        .unwrap();
    let total = completed.resources.consumed_work();
    assert!(total > 0);
    drop(completed);
    assert_original_source(&input, generation);

    for prefix in [0, 3] {
        for maximum in [0, total, total - 1] {
            let (mut operation, _, _) =
                direct_scene_edit_operation(&mut input, OperationControl::default());
            operation
                .with_action_execution::<_, StoreRuntimeError<TestDimension>>(|_, execution| {
                    for _ in 0..prefix {
                        execution.begin_action(1)?;
                        execution.complete_action()?;
                    }
                    Ok(())
                })
                .unwrap();
            let result = operation.build_space(
                TargetSpace::STANDARD,
                Some(TargetSpace::STANDARD),
                SceneValidationLimits::default().with_max_work(maximum),
            );
            let failure_code = if maximum == total {
                drop(result.expect("the exact actual Core work allowance must accept the edit"));
                0x5343_1201
            } else {
                let cause = match result {
                    Ok(_) => panic!("preflight and actual writes must share one cumulative limit"),
                    Err(cause) => cause,
                };
                assert!(
                    matches!(
                        &cause,
                        SceneEditRejection::Runtime(StoreRuntimeError::Ledger(
                            LedgerCause::LimitExceeded {
                                class: CounterClass::Attempted,
                                dimension: TestDimension::Work,
                                value,
                                limit,
                            }
                        )) if value > limit && *limit == prefix + maximum
                    ),
                    "{cause:?}"
                );
                cause.stable_code()
            };
            let completed = operation
                .finish_without_output(Some(failure_code), final_progress())
                .unwrap();
            assert!(completed.evidence.is_none());
            assert!(completed.resources.consumed_work() <= prefix + maximum);
            if maximum == total {
                assert_eq!(completed.resources.consumed_work(), prefix + total);
            } else if maximum == 0 {
                assert_eq!(completed.resources.consumed_work(), prefix);
            }
            drop(completed);
            assert_original_source(&input, generation);
        }
    }
    drop(input);
}
