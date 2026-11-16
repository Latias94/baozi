use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use baozi_operation::{
    CancellationOrigin, CancellationSignal, CancellationToken, ControlCause, FinalProgress,
    MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS, OperationControl, StorePreparationFailureClass,
    StoreRuntimeError, StoreTerminalCause,
};

use crate::SceneValidationLimits;
use crate::animation::AnimationTimeDomain;
use crate::canonical_scene::store::construction::node_scene::{
    NodeSceneConstructionRejection, SceneConstructionRejection,
};
use crate::canonical_scene::store::construction::{SceneConstructionPhase, SceneConstructionUnit};
use crate::canonical_scene::store::production::control::ScopedAuthoringControl;
use crate::canonical_scene::store::production::{
    AnimationAuthoringBatch, AnimationClipAuthoring, AppearanceAuthoringBatch, AuthoringRange,
    ImageAuthoring, NodeAuthoringBatch, NodeAuthoringFailure, NodeAuthoringSemanticError,
    NodeLocalId, Presence, ResourceSnapshotAuthoringTable,
};
use crate::canonical_scene::store::typed_storage::animation::build::AnimationConstruction;
use crate::canonical_scene::store::typed_storage::appearance::construction::AppearanceConstruction;
use crate::canonical_scene::store::typed_storage::geometry::fixtures::{
    Dimension, FixtureOperation, fixture_operation_with_control,
};
use crate::canonical_scene::store::typed_storage::node::build::measure_nodes;

/// Request cancellation immediately after a designated successful real checkpoint.
#[derive(Clone)]
pub(super) struct CancelAfterPoll {
    token: CancellationToken,
    polls: Arc<AtomicUsize>,
    request_after: Arc<AtomicUsize>,
}

impl CancelAfterPoll {
    pub(super) fn new() -> Self {
        Self {
            token: CancellationToken::new(),
            polls: Arc::new(AtomicUsize::new(0)),
            request_after: Arc::new(AtomicUsize::new(usize::MAX)),
        }
    }

    pub(super) fn arm_after_polls(&self, additional: usize) {
        self.request_after.store(
            self.polls.load(Ordering::Relaxed) + additional,
            Ordering::Relaxed,
        );
    }

    pub(super) fn is_requested(&self) -> bool {
        self.token.is_cancelled()
    }
}

impl CancellationSignal for CancelAfterPoll {
    fn is_cancelled(&self) -> bool {
        let requested = self.token.is_cancelled();
        let poll = self.polls.fetch_add(1, Ordering::Relaxed) + 1;
        if poll == self.request_after.load(Ordering::Relaxed) {
            self.token.cancel();
        }
        requested
    }
}

pub(super) fn finish_cancelled(operation: FixtureOperation, code: u32, work: u64) {
    let finished = operation
        .finish_output::<(), ()>(
            None,
            Some(code),
            FinalProgress::new(
                SceneConstructionPhase::Validation,
                SceneConstructionUnit::WorkUnits,
                1,
            ),
            || panic!("a cancelled operation must not reserve an output generation"),
        )
        .unwrap();
    assert!(finished.output.is_none());
    assert_eq!(
        finished.control_cause,
        Some(ControlCause::Cancelled {
            origin: CancellationOrigin::Signal,
        })
    );
    assert!(matches!(
        finished.terminal_cause,
        StoreTerminalCause::Failure(cause) if cause.class() == StorePreparationFailureClass::Control
    ));
    assert_eq!(finished.resources.attempted_work(), work);
    assert_eq!(finished.resources.consumed_work(), work);
}

#[test]
fn descriptor_cancellation_uses_the_original_operation_prefix_without_scratch() {
    let count = 2 * MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS + 3;
    let images = vec![ImageAuthoring::encoded(&[9], Presence::Absent); count];
    let clips = vec![
        AnimationClipAuthoring::new(
            1,
            0.0,
            AnimationTimeDomain::Seconds,
            AuthoringRange::new(0, 0),
        );
        count
    ];
    for appearance in [true, false] {
        for interval in [1, 2] {
            let signal = CancelAfterPoll::new();
            let mut operation = fixture_operation_with_control(
                OperationControl::default().with_cancellation(signal.clone()),
            );
            let mut consumed = 0;
            let mut code = 0;
            let allocations = allocation_counter::measure(|| {
                let rejection = operation
                    .with_output_execution::<(), SceneConstructionRejection<Dimension>>(
                        |execution| {
                            // The entry poll succeeds. Request before the selected due poll.
                            signal.arm_after_polls(interval);
                            let mut control = ScopedAuthoringControl::new(execution);
                            let result = if appearance {
                                AppearanceConstruction::measure(
                                    AppearanceAuthoringBatch::new(&images, &[], &[], &[], &[]),
                                    ResourceSnapshotAuthoringTable::empty(),
                                    SceneValidationLimits::default(),
                                    &mut control,
                                )
                                .map(drop)
                                .map_err(NodeSceneConstructionRejection::AppearanceAuthoring)
                            } else {
                                AnimationConstruction::measure(
                                    AnimationAuthoringBatch::new(&clips, &[]),
                                    SceneValidationLimits::default(),
                                    &mut control,
                                )
                                .map(drop)
                                .map_err(NodeSceneConstructionRejection::AnimationAuthoring)
                            };
                            consumed = execution.consumed_work().unwrap();
                            result.map_err(Into::into)
                        },
                    )
                    .unwrap_err();
                assert!(matches!(
                    rejection.runtime_error(),
                    Some(StoreRuntimeError::Control(ControlCause::Cancelled { .. }))
                ));
                code = rejection.stable_code();
            });
            let expected = (interval * MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS) as u64;
            assert_eq!(consumed, expected);
            assert!(signal.is_requested());
            assert_eq!(allocations.count_total, 0);
            assert_eq!(allocations.count_current, 0);
            assert_eq!(allocations.bytes_current, 0);
            finish_cancelled(operation, code, expected);
        }
    }
}

#[test]
fn node_periodic_cancellation_releases_real_scratch_at_the_shared_prefix() {
    let count = (MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS / 2) as u32;
    let nodes: Vec<_> = (0..count)
        .map(|local| {
            super::trs(if local + 1 == count {
                Presence::Absent
            } else {
                super::parent(local + 1, 0)
            })
        })
        .collect();
    let roots = [NodeLocalId::new(count - 1)];
    let signal = CancelAfterPoll::new();
    let mut consumed = 0;
    // Root presence and N descriptors precede the scratch admission checkpoint.
    let descriptor_work = 1 + u64::from(count);
    let expected = descriptor_work + MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS as u64;
    let allocations = allocation_counter::measure(|| {
        let mut operation = fixture_operation_with_control(
            OperationControl::default().with_cancellation(signal.clone()),
        );
        let rejection = operation
            .with_output_execution::<(), SceneConstructionRejection<Dimension>>(|execution| {
                // The scratch checkpoint requests cancellation after descriptors complete.
                // Initialization and graph checks then use the same bounded action debt.
                signal.arm_after_polls(2);
                let result = measure_nodes(
                    NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
                    SceneValidationLimits::default(),
                    &mut ScopedAuthoringControl::new(execution),
                );
                consumed = execution.consumed_work().unwrap();
                result
                    .map(drop)
                    .map_err(NodeSceneConstructionRejection::NodeAuthoring)
                    .map_err(Into::into)
            })
            .unwrap_err();
        assert!(matches!(
            rejection.runtime_error(),
            Some(StoreRuntimeError::Control(ControlCause::Cancelled { .. }))
        ));
        finish_cancelled(operation, rejection.stable_code(), expected);
    });
    assert_eq!(consumed, expected);
    assert!(signal.is_requested());
    assert!(allocations.count_total > 0);
    assert_eq!(allocations.count_current, 0);
    assert_eq!(allocations.bytes_current, 0);
}

#[test]
fn completed_node_semantic_error_precedes_unobserved_cancellation_but_not_a_due_runtime_failure() {
    for count in [254, 255, 256] {
        let nodes = vec![super::trs(Presence::Absent); count];
        let roots = [NodeLocalId::new(count as u32)];
        let signal = CancelAfterPoll::new();
        let mut operation = fixture_operation_with_control(
            OperationControl::default().with_cancellation(signal.clone()),
        );
        let mut consumed = 0;
        let rejection = operation
            .with_output_execution::<(), SceneConstructionRejection<Dimension>>(|execution| {
                signal.arm_after_polls(2);
                let result = measure_nodes(
                    NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
                    SceneValidationLimits::default(),
                    &mut ScopedAuthoringControl::new(execution),
                );
                if count < 256 {
                    assert!(matches!(
                        &result,
                        Err(NodeAuthoringFailure::Semantic(
                            NodeAuthoringSemanticError::RootOutOfRange { root_index: 0, root, node_count }
                        )) if *root == count as u32 && *node_count == count
                    ));
                } else {
                    assert!(matches!(
                        &result,
                        Err(NodeAuthoringFailure::Control(StoreRuntimeError::Control(
                            ControlCause::Cancelled { .. }
                        )))
                    ));
                }
                consumed = execution.consumed_work().unwrap();
                result
                    .map(drop)
                    .map_err(NodeSceneConstructionRejection::NodeAuthoring)
                    .map_err(Into::into)
            })
            .unwrap_err();
        assert!(signal.is_requested());
        assert_eq!(rejection.control_cause().is_some(), count == 256);
        assert_eq!(rejection.scene_validation_error().is_some(), count < 256);
        // Measurement reads root presence and every node descriptor before scratch admission.
        // When admission succeeds, N VisitState initializations precede the invalid root read.
        let descriptor_work = 1 + count as u64;
        let expected = if count < 256 {
            descriptor_work + count as u64 + 1
        } else {
            descriptor_work
        };
        assert_eq!(consumed, expected);
        finish_cancelled(operation, rejection.stable_code(), expected);
    }
}
