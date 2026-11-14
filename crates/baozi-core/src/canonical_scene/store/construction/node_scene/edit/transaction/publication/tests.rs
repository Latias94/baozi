//! The actual candidate/direct-operation seam owns evidence through terminal acceptance.

use super::super::super::tests::{
    EditOperation, direct_scene_edit_operation, publish_space_edit, try_build_single_trs_scene,
};
use super::super::{SceneEditRejection, resolve_scene_space_conversion};
use super::*;
use crate::SceneValidationLimits;
use crate::canonical_scene::store::construction::final_progress;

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

fn build(
    input: &ValidatedScene,
    operation: &mut EditOperation<'_>,
    evidence_dimension: usize,
) -> SceneEditCandidate {
    let resolved =
        resolve_scene_space_conversion(input, TargetSpace::STANDARD, Some(TargetSpace::STANDARD))
            .unwrap();
    operation
        .build_space(
            resolved,
            SceneValidationLimits::default(),
            evidence_dimension,
        )
        .unwrap()
}

#[test]
fn inline_space_facts_survive_both_scenes_and_snapshot() {
    let original = try_build_single_trs_scene(SceneGenerationId::reserve).unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let input_generation = input.generation();
    let (mut operation, _, evidence_dimension) =
        direct_scene_edit_operation(&input, OperationControl::default());
    let candidate = build(&input, &mut operation, evidence_dimension);
    let completed = operation
        .complete_direct(candidate, final_progress())
        .unwrap();
    assert_eq!(completed.terminal_cause, StoreTerminalCause::Success);
    assert!(completed.control_cause.is_none());
    let (scene, evidence) = completed.output.unwrap();
    let output_generation = scene.generation();
    assert_ne!(input_generation, output_generation);

    drop(input);
    drop(original.report);
    drop(scene);

    drop(completed.snapshot);

    let SceneEditEvidence::SpaceConversion(evidence) = evidence else {
        panic!("space facts")
    };
    assert_eq!(evidence.input_generation(), input_generation);
    assert_eq!(evidence.output_generation(), output_generation);
    assert_eq!(evidence.source(), TargetSpace::STANDARD);
    assert_eq!(evidence.target(), TargetSpace::STANDARD);
    assert_eq!(evidence.triangle_corner_order(), [0, 1, 2]);
    assert!(evidence.assumed_source_field(SceneSpaceField::UnitScaleToMeters));
}

#[test]
fn foreign_direct_completion_discards_the_candidate_before_generation_reservation() {
    let original = try_build_single_trs_scene(SceneGenerationId::reserve).unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);

    let (mut first, _, evidence_dimension) =
        direct_scene_edit_operation(&input, OperationControl::default());
    let baseline = live_output_bytes(&mut first);
    let candidate = build(&input, &mut first, evidence_dimension);
    assert!(live_output_bytes(&mut first) > baseline);
    let (second, _, _) = direct_scene_edit_operation(&input, OperationControl::default());
    let finished = second
        .complete_direct_with_generation_source(candidate, final_progress(), || {
            panic!("foreign origin must reject before reserving a generation")
        })
        .unwrap();
    assert!(finished.output.is_none());
    assert!(
        matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
        if cause.class() == StorePreparationFailureClass::ProductGraph)
    );
    drop(finished);
    assert_eq!(live_output_bytes(&mut first), baseline);
    drop(
        first
            .finish_without_output(Some(0x5343_1201), final_progress())
            .unwrap(),
    );

    drop(input);
    drop(original.report);
}

#[test]
fn source_bound_build_rejects_another_publication() {
    let original = try_build_single_trs_scene(SceneGenerationId::reserve).unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let sibling = publish_space_edit(&input, TargetSpace::STANDARD, Some(TargetSpace::STANDARD));

    let (mut operation, _, evidence_dimension) =
        direct_scene_edit_operation(&input, OperationControl::default());

    let resolved =
        resolve_scene_space_conversion(&sibling.scene, TargetSpace::STANDARD, None).unwrap();
    let result = operation.build_space(
        resolved,
        SceneValidationLimits::default(),
        evidence_dimension,
    );
    let cause = match result {
        Ok(_) => panic!("the direct edit accepted a foreign source publication"),
        Err(cause) => cause,
    };
    assert!(
        matches!(
            cause,
            SceneEditRejection::Compile(super::super::super::SceneEditCompileError::InvalidSource)
        ),
        "unexpected foreign-source rejection: {cause:?}",
    );

    drop(
        operation
            .finish_without_output(Some(0x5343_1201), final_progress())
            .unwrap(),
    );
    drop(sibling);
    drop(input);
    drop(original.report);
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
        try_build_single_trs_scene(|| SceneGenerationId::reserve_from(&generations)).unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let generation = input.generation();

    let stop = Arc::new(AtomicBool::new(false));
    let (mut operation, _, evidence_dimension) = direct_scene_edit_operation(
        &input,
        OperationControl::default().with_cancellation(Cancel(Arc::clone(&stop))),
    );
    let candidate = build(&input, &mut operation, evidence_dimension);
    stop.store(true, Ordering::Relaxed);
    let completed = operation
        .complete_direct_with_generation_source(candidate, final_progress(), || {
            panic!("final cancellation precedes generation reservation")
        })
        .unwrap();
    assert!(completed.output.is_none());
    assert!(matches!(
        completed.control_cause,
        Some(ControlCause::Cancelled {
            origin: CancellationOrigin::Signal
        })
    ));
    assert_eq!(generations.load(Ordering::Relaxed), 1);
    assert_eq!(input.generation(), generation);
    assert_eq!(input.as_node_scene().read_nodes().nodes.len(), 2);
    drop(completed);

    drop(input);
    drop(original.report);
}

#[test]
fn generation_exhaustion_returns_the_typed_code_and_releases_the_unpublished_candidate() {
    let original = try_build_single_trs_scene(SceneGenerationId::reserve).unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);

    let (mut operation, _, evidence_dimension) =
        direct_scene_edit_operation(&input, OperationControl::default());
    let candidate = build(&input, &mut operation, evidence_dimension);
    let completed = operation
        .complete_direct_with_generation_source(candidate, final_progress(), || {
            Err(SceneGenerationError::Exhausted)
        })
        .unwrap();
    assert!(completed.output.is_none());
    assert!(
        matches!(completed.terminal_cause, StoreTerminalCause::Failure(cause)
        if cause.class() == StorePreparationFailureClass::Requested
            && cause.code() == SceneEditGenerationRejection.stable_code())
    );
    drop(completed);

    let sibling = publish_space_edit(&input, TargetSpace::STANDARD, Some(TargetSpace::STANDARD));

    drop(sibling);
    drop(input);
    drop(original.report);
}

#[test]
fn generation_callback_panic_preserves_source_and_burns_only_its_actual_reservation() {
    let generations = AtomicU64::new(0);
    let original =
        try_build_single_trs_scene(|| SceneGenerationId::reserve_from(&generations)).unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let generation = input.generation();

    let (mut operation, _, evidence_dimension) =
        direct_scene_edit_operation(&input, OperationControl::default());
    let candidate = build(&input, &mut operation, evidence_dimension);
    let panic = catch_unwind(AssertUnwindSafe(|| {
        let _ =
            operation.complete_direct_with_generation_source(candidate, final_progress(), || {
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
    assert_eq!(input.generation(), generation);
    assert_eq!(input.as_node_scene().read_nodes().nodes.len(), 2);

    let (mut sibling, _, evidence_dimension) =
        direct_scene_edit_operation(&input, OperationControl::default());
    let candidate = build(&input, &mut sibling, evidence_dimension);
    let completed = sibling
        .complete_direct_with_generation_source(candidate, final_progress(), || {
            SceneGenerationId::reserve_from(&generations)
        })
        .unwrap();
    assert_eq!(completed.terminal_cause, StoreTerminalCause::Success);
    assert!(completed.control_cause.is_none());
    let (scene, _) = completed.output.as_ref().unwrap();
    assert!(scene.generation() > generation);

    assert_eq!(generations.load(Ordering::Relaxed), 3);
    assert_eq!(input.generation(), generation);
    drop(completed);
    drop(input);
    drop(original.report);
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
        try_build_single_trs_scene(|| SceneGenerationId::reserve_from(&generations)).unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let generation = input.generation();

    let polls = Arc::new(AtomicUsize::new(0));
    let (mut operation, _, evidence_dimension) = direct_scene_edit_operation(
        &input,
        OperationControl::default().with_cancellation(PollCounter(Arc::clone(&polls))),
    );
    let candidate = build(&input, &mut operation, evidence_dimension);
    let drops = std::cell::Cell::new(0);
    let polls_at_drop = std::cell::Cell::new(0);
    let capture = Capture {
        drops: &drops,
        polls_at_drop: &polls_at_drop,
        polls: &polls,
    };
    let panic = catch_unwind(AssertUnwindSafe(|| {
        let _ =
            operation.complete_direct_with_generation_source(candidate, final_progress(), || {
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

    assert_eq!(input.generation(), generation);
    assert_eq!(input.as_node_scene().read_nodes().nodes.len(), 2);
    let (mut sibling, _, evidence_dimension) =
        direct_scene_edit_operation(&input, OperationControl::default());
    let candidate = build(&input, &mut sibling, evidence_dimension);
    let completed = sibling
        .complete_direct_with_generation_source(candidate, final_progress(), || {
            SceneGenerationId::reserve_from(&generations)
        })
        .unwrap();
    assert_eq!(completed.terminal_cause, StoreTerminalCause::Success);
    assert!(completed.control_cause.is_none());
    let (scene, _) = completed.output.as_ref().unwrap();
    assert!(scene.generation() > generation);

    assert_eq!(generations.load(Ordering::Relaxed), 3);
    assert_eq!(polls.load(Ordering::Relaxed), polls_at_drop.get());
    drop(completed);
    drop(input);
    drop(original.report);
}

#[test]
fn dropping_a_candidate_or_accepted_completion_releases_only_the_derived_branch() {
    for publish in [false, true] {
        let generations = AtomicU64::new(0);
        let original =
            try_build_single_trs_scene(|| SceneGenerationId::reserve_from(&generations)).unwrap();
        let input = ValidatedScene::from_node_scene(original.scene);

        let (mut operation, _, evidence_dimension) =
            direct_scene_edit_operation(&input, OperationControl::default());
        let baseline = live_output_bytes(&mut operation);
        let candidate = build(&input, &mut operation, evidence_dimension);
        assert!(live_output_bytes(&mut operation) > baseline);
        assert_eq!(generations.load(Ordering::Relaxed), 1);
        if publish {
            let completion = operation
                .complete_direct_with_generation_source(candidate, final_progress(), || {
                    SceneGenerationId::reserve_from(&generations)
                })
                .unwrap();
            assert!(completion.output.is_some());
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

        assert_eq!(input.as_node_scene().read_nodes().nodes.len(), 2);
        drop(input);
        drop(original.report);
    }
}

#[test]
fn direct_edit_keeps_the_cumulative_preflight_and_actual_write_work_limit() {
    let original = try_build_single_trs_scene(SceneGenerationId::reserve).unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let (mut probe, policy, evidence_dimension) =
        direct_scene_edit_operation(&input, OperationControl::default());
    let candidate = build(&input, &mut probe, evidence_dimension);
    drop(candidate);
    let completed = probe
        .finish_without_output(Some(0x5343_1201), final_progress())
        .unwrap();
    let total = completed
        .snapshot
        .as_ref()
        .dimension(policy.work_dimension)
        .unwrap()
        .consumed();
    let maximum = total - 1;
    drop(completed);
    let (mut operation, _, evidence_dimension) =
        direct_scene_edit_operation(&input, OperationControl::default());
    let resolved =
        resolve_scene_space_conversion(&input, TargetSpace::STANDARD, Some(TargetSpace::STANDARD))
            .unwrap();
    let cause = match operation.build_space(
        resolved,
        SceneValidationLimits::default().with_max_work(maximum),
        evidence_dimension,
    ) {
        Ok(_) => panic!("preflight and actual writes must share one cumulative limit"),
        Err(cause) => cause,
    };
    assert!(matches!(
        cause,
        SceneEditRejection::Runtime(StoreRuntimeError::Ledger(
            baozi_operation::LedgerCause::LimitExceeded { value, limit, .. }
        )) if value > limit && limit == maximum
    ));
    let completed = operation
        .finish_without_output(Some(cause.stable_code()), final_progress())
        .unwrap();
    assert!(
        completed
            .snapshot
            .as_ref()
            .dimension(policy.work_dimension)
            .unwrap()
            .consumed()
            <= maximum
    );
    drop(completed);
    drop(input);
    drop(original.report);
}
