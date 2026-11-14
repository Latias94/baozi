//! The actual candidate/direct-operation seam owns evidence through terminal acceptance.

use super::super::super::tests::{
    EditOperation, direct_scene_edit_operation, publish_space_edit, try_build_single_trs_scene,
};
use super::super::{
    SceneEditRejection, SceneEditTransaction, build_direct_scene_edit,
    resolve_scene_space_conversion,
};
use super::*;
use crate::SceneValidationLimits;
use crate::canonical_scene::store::construction::final_progress;
use crate::canonical_scene::store::construction::node_scene::tests::{test_account, test_factory};
use baozi_operation::{
    CancellationOrigin, CancellationSignal, OperationControl, StorePreparationFailureClass,
    StoreRuntimeError,
};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
};

fn build(
    input: &ValidatedScene,
    operation: &mut EditOperation,
    evidence_dimension: usize,
) -> SceneEditCandidate {
    let resolved =
        resolve_scene_space_conversion(input, TargetSpace::STANDARD, Some(TargetSpace::STANDARD))
            .unwrap();
    build_direct_scene_edit(
        SceneEditTransaction::space(resolved, SceneValidationLimits::default()),
        operation,
        evidence_dimension,
    )
    .unwrap()
}

#[test]
fn inline_space_facts_survive_both_scenes_and_snapshot_without_retaining_an_account() {
    let factory = test_factory();
    let original =
        try_build_single_trs_scene(test_account(&factory, 1024), SceneGenerationId::reserve)
            .unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let input_generation = input.generation();
    let (mut operation, _, evidence_dimension) =
        direct_scene_edit_operation(&input, OperationControl::default());
    let candidate = build(&input, &mut operation, evidence_dimension);
    let completed = candidate
        .complete_direct(operation, final_progress())
        .unwrap();
    assert_eq!(completed.terminal_cause, StoreTerminalCause::Success);
    assert!(completed.control_cause.is_none());
    let (scene, evidence) = completed.output.unwrap();
    let output_generation = scene.generation();
    assert_ne!(input_generation, output_generation);
    assert_eq!(evidence.retained_members(), 0);
    drop(input);
    drop(original.report);
    drop(scene);
    assert_eq!(
        factory.snapshot().live_accounts(),
        1,
        "the admitted snapshot still owns its backing"
    );
    drop(completed.snapshot);
    assert_eq!(factory.snapshot().live_accounts(), 0);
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
    let factory = test_factory();
    let original =
        try_build_single_trs_scene(test_account(&factory, 1024), SceneGenerationId::reserve)
            .unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let baseline = input.as_node_scene().lineage().account().snapshot();
    let (mut first, _, evidence_dimension) =
        direct_scene_edit_operation(&input, OperationControl::default());
    let candidate = build(&input, &mut first, evidence_dimension);
    let (second, _, _) = direct_scene_edit_operation(&input, OperationControl::default());
    let finished = candidate
        .complete_direct_with_generation_source(second, final_progress(), || {
            panic!("foreign origin must reject before reserving a generation")
        })
        .unwrap();
    assert!(finished.output.is_none());
    assert!(
        matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
        if cause.class() == StorePreparationFailureClass::ProductGraph)
    );
    drop(finished);
    drop(
        first
            .finish_without_output(Some(0x5343_1201), final_progress())
            .unwrap(),
    );
    let after = input.as_node_scene().lineage().account().snapshot();
    assert_eq!(after.live_retained_bytes(), baseline.live_retained_bytes());
    assert_eq!(
        after.live_retained_allocations(),
        baseline.live_retained_allocations()
    );
    drop(input);
    drop(original.report);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn source_bound_build_rejects_another_publication_on_the_same_account() {
    let factory = test_factory();
    let original =
        try_build_single_trs_scene(test_account(&factory, 1024), SceneGenerationId::reserve)
            .unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let sibling = publish_space_edit(&input, TargetSpace::STANDARD, Some(TargetSpace::STANDARD));
    assert!(
        input
            .as_node_scene()
            .lineage()
            .account()
            .is_same_account(sibling.scene.as_node_scene().lineage().account())
    );
    assert!(
        !input
            .as_node_scene()
            .lineage()
            .is_same_publication(sibling.scene.as_node_scene().lineage())
    );
    let (mut operation, _, evidence_dimension) =
        direct_scene_edit_operation(&input, OperationControl::default());
    let before = operation.account().snapshot();
    let resolved =
        resolve_scene_space_conversion(&sibling.scene, TargetSpace::STANDARD, None).unwrap();
    let result = build_direct_scene_edit(
        SceneEditTransaction::space(resolved, SceneValidationLimits::default()),
        &mut operation,
        evidence_dimension,
    );
    let cause = match result {
        Ok(_) => panic!("the direct edit accepted a foreign source publication"),
        Err(cause) => cause,
    };
    assert!(
        matches!(
            cause,
            SceneEditRejection::Runtime(StoreRuntimeError::OwnershipUnverified)
        ),
        "unexpected foreign-source rejection: {cause:?}",
    );
    assert_eq!(operation.account().snapshot(), before);
    drop(
        operation
            .finish_without_output(Some(0x5343_1201), final_progress())
            .unwrap(),
    );
    drop(sibling);
    drop(input);
    drop(original.report);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

struct Cancel(Arc<AtomicBool>);
impl CancellationSignal for Cancel {
    fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

#[test]
fn cancellation_after_build_keeps_source_and_prevents_generation_reservation() {
    let factory = test_factory();
    let generations = AtomicU64::new(0);
    let original = try_build_single_trs_scene(test_account(&factory, 1024), || {
        SceneGenerationId::reserve_from(&generations)
    })
    .unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let generation = input.generation();
    let baseline = input.as_node_scene().lineage().account().snapshot();
    let stop = Arc::new(AtomicBool::new(false));
    let (mut operation, _, evidence_dimension) = direct_scene_edit_operation(
        &input,
        OperationControl::default().with_cancellation(Cancel(Arc::clone(&stop))),
    );
    let candidate = build(&input, &mut operation, evidence_dimension);
    stop.store(true, Ordering::Relaxed);
    let completed = candidate
        .complete_direct_with_generation_source(operation, final_progress(), || {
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
    let after = input.as_node_scene().lineage().account().snapshot();
    assert_eq!(after.live_retained_bytes(), baseline.live_retained_bytes());
    assert_eq!(
        after.live_retained_allocations(),
        baseline.live_retained_allocations()
    );
    drop(input);
    drop(original.report);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn generation_exhaustion_returns_the_typed_code_and_releases_the_unpublished_candidate() {
    let factory = test_factory();
    let original =
        try_build_single_trs_scene(test_account(&factory, 1024), SceneGenerationId::reserve)
            .unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let baseline = input.as_node_scene().lineage().account().snapshot();
    let (mut operation, _, evidence_dimension) =
        direct_scene_edit_operation(&input, OperationControl::default());
    let candidate = build(&input, &mut operation, evidence_dimension);
    let completed = candidate
        .complete_direct_with_generation_source(operation, final_progress(), || {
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
    let after = input.as_node_scene().lineage().account().snapshot();
    assert_eq!(after.live_retained_bytes(), baseline.live_retained_bytes());
    assert_eq!(
        after.live_retained_allocations(),
        baseline.live_retained_allocations()
    );
    let sibling = publish_space_edit(&input, TargetSpace::STANDARD, Some(TargetSpace::STANDARD));
    assert!(
        input
            .as_node_scene()
            .account()
            .is_same_account(sibling.scene.as_node_scene().account())
    );
    drop(sibling);
    drop(input);
    drop(original.report);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn generation_callback_panic_preserves_source_and_burns_only_its_actual_reservation() {
    let factory = test_factory();
    let generations = AtomicU64::new(0);
    let original = try_build_single_trs_scene(test_account(&factory, 1024), || {
        SceneGenerationId::reserve_from(&generations)
    })
    .unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let generation = input.generation();
    let baseline = input.as_node_scene().account().snapshot();
    let (mut operation, _, evidence_dimension) =
        direct_scene_edit_operation(&input, OperationControl::default());
    let candidate = build(&input, &mut operation, evidence_dimension);
    let panic = catch_unwind(AssertUnwindSafe(|| {
        let _ =
            candidate.complete_direct_with_generation_source(operation, final_progress(), || {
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
    let after = input.as_node_scene().account().snapshot();
    assert_eq!(after.live_retained_bytes(), baseline.live_retained_bytes());
    assert_eq!(
        after.live_retained_allocations(),
        baseline.live_retained_allocations()
    );
    let (mut sibling, _, evidence_dimension) =
        direct_scene_edit_operation(&input, OperationControl::default());
    let completed = build(&input, &mut sibling, evidence_dimension)
        .complete_direct_with_generation_source(sibling, final_progress(), || {
            SceneGenerationId::reserve_from(&generations)
        })
        .unwrap();
    assert_eq!(completed.terminal_cause, StoreTerminalCause::Success);
    assert!(completed.control_cause.is_none());
    let (scene, _) = completed.output.as_ref().unwrap();
    assert!(scene.generation() > generation);
    assert!(
        input
            .as_node_scene()
            .account()
            .is_same_account(scene.as_node_scene().account())
    );
    assert_eq!(generations.load(Ordering::Relaxed), 3);
    assert_eq!(input.generation(), generation);
    drop(completed);
    drop(input);
    drop(original.report);
    assert_eq!(factory.snapshot().live_accounts(), 0);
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
    let factory = test_factory();
    let generations = AtomicU64::new(0);
    let original = try_build_single_trs_scene(test_account(&factory, 1024), || {
        SceneGenerationId::reserve_from(&generations)
    })
    .unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let generation = input.generation();
    let baseline = input.as_node_scene().account().snapshot();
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
            candidate.complete_direct_with_generation_source(operation, final_progress(), || {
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
    let after = input.as_node_scene().account().snapshot();
    assert_eq!(after.live_retained_bytes(), baseline.live_retained_bytes());
    assert_eq!(
        after.live_retained_allocations(),
        baseline.live_retained_allocations()
    );
    assert_eq!(input.generation(), generation);
    assert_eq!(input.as_node_scene().read_nodes().nodes.len(), 2);
    let (mut sibling, _, evidence_dimension) =
        direct_scene_edit_operation(&input, OperationControl::default());
    let completed = build(&input, &mut sibling, evidence_dimension)
        .complete_direct_with_generation_source(sibling, final_progress(), || {
            SceneGenerationId::reserve_from(&generations)
        })
        .unwrap();
    assert_eq!(completed.terminal_cause, StoreTerminalCause::Success);
    assert!(completed.control_cause.is_none());
    let (scene, _) = completed.output.as_ref().unwrap();
    assert!(scene.generation() > generation);
    assert!(
        input
            .as_node_scene()
            .account()
            .is_same_account(scene.as_node_scene().account())
    );
    assert_eq!(generations.load(Ordering::Relaxed), 3);
    assert_eq!(polls.load(Ordering::Relaxed), polls_at_drop.get());
    drop(completed);
    drop(input);
    drop(original.report);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn dropping_a_candidate_or_accepted_completion_releases_only_the_derived_branch() {
    for publish in [false, true] {
        let factory = test_factory();
        let generations = AtomicU64::new(0);
        let original = try_build_single_trs_scene(test_account(&factory, 1024), || {
            SceneGenerationId::reserve_from(&generations)
        })
        .unwrap();
        let input = ValidatedScene::from_node_scene(original.scene);
        let baseline = input.as_node_scene().lineage().account().snapshot();
        let (mut operation, _, evidence_dimension) =
            direct_scene_edit_operation(&input, OperationControl::default());
        let candidate = build(&input, &mut operation, evidence_dimension);
        assert_eq!(generations.load(Ordering::Relaxed), 1);
        if publish {
            let completion = candidate
                .complete_direct_with_generation_source(operation, final_progress(), || {
                    SceneGenerationId::reserve_from(&generations)
                })
                .unwrap();
            assert!(completion.output.is_some());
            assert_eq!(generations.load(Ordering::Relaxed), 2);
            drop(completion);
        } else {
            drop(candidate);
            drop(
                operation
                    .finish_without_output(Some(0x5343_1201), final_progress())
                    .unwrap(),
            );
            assert_eq!(generations.load(Ordering::Relaxed), 1);
        }
        let after = input.as_node_scene().lineage().account().snapshot();
        assert_eq!(after.live_retained_bytes(), baseline.live_retained_bytes());
        assert_eq!(
            after.live_retained_allocations(),
            baseline.live_retained_allocations()
        );
        assert_eq!(input.as_node_scene().read_nodes().nodes.len(), 2);
        drop(input);
        drop(original.report);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }
}

#[test]
fn direct_edit_keeps_the_cumulative_preflight_and_actual_write_work_limit() {
    let factory = test_factory();
    let original =
        try_build_single_trs_scene(test_account(&factory, 1024), SceneGenerationId::reserve)
            .unwrap();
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
    let cause = match build_direct_scene_edit(
        SceneEditTransaction::space(
            resolved,
            SceneValidationLimits::default().with_max_work(maximum),
        ),
        &mut operation,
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
    assert_eq!(factory.snapshot().live_accounts(), 0);
}
