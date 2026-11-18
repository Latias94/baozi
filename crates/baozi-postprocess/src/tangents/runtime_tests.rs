use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use super::*;
use crate::test_fixtures;
use crate::{
    CancellationOrigin, ControlCause, GeometryFieldEffects, PostProcessCause, PostProcessDimension,
    PostProcessInvocationCause, StoreRuntimeError,
};
use baozi_core::{AttributeDomain, AttributeSemanticRef, SceneSnapshotLimits};

#[derive(Clone)]
struct StopAtPoll {
    polls: Arc<AtomicUsize>,
    stop: usize,
    panic: bool,
}

impl baozi_operation::CancellationSignal for StopAtPoll {
    fn is_cancelled(&self) -> bool {
        let stop = self.polls.fetch_add(1, Ordering::Relaxed) >= self.stop;
        assert!(
            !(stop && self.panic),
            "injected cancellation callback panic"
        );
        stop
    }
}

fn run(stop: usize, panic: bool) -> usize {
    let (mut scene, evidence) = test_fixtures::import_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nvn 0 0 1\nf 1/1/1 2/2/1 3/3/1\n",
    )
    .into_parts();
    let target = scene
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .id();
    let limits = SceneSnapshotLimits::try_new(4096, 32, 100_000).unwrap();
    let before = scene.capture_snapshot(limits).unwrap();
    let generation = scene.generation();
    let polls = Arc::new(AtomicUsize::new(0));
    let options = TangentOptions::new(AttributeDomain::Corner, 0, AttributeDomain::Corner);
    let result = generate_tangents(
        &mut scene,
        target,
        options,
        PostProcessControl::default().with_cancellation_signal(StopAtPoll {
            polls: polls.clone(),
            stop,
            panic,
        }),
    );
    if stop == usize::MAX {
        let report = result.expect("baseline must publish Tangents");
        assert_ne!(scene.generation(), generation);
        assert!(report.matches_scene(&scene));
        let geometry = test_fixtures::geometry(&report);
        assert!(
            geometry
                .resolve_primitive(&scene, target)
                .unwrap()
                .attribute(AttributeSemanticRef::Tangent, AttributeDomain::Corner)
                .is_some()
        );
        drop(scene);
        assert_eq!(geometry.selected_target_count(), 1);
        assert_eq!(
            geometry.field_effects(),
            GeometryFieldEffects {
                tangent_writes: 1,
                ..Default::default()
            }
        );
        assert_eq!(geometry.remaps().len(), 0);
    } else {
        let failure = result.expect_err("the selected poll must stop generation");
        assert_eq!(scene.generation(), generation);
        assert!(evidence.matches_scene(&scene));
        assert!(
            scene
                .primitive(target)
                .unwrap()
                .attributes()
                .all(|a| { a.semantic() != AttributeSemanticRef::Tangent })
        );
        let after = scene.capture_snapshot(limits).unwrap();
        assert_eq!(after.digest(), before.digest());
        assert_eq!(after.preview(), before.preview());
        assert_eq!(
            failure.operation(),
            PostProcessOperation::GenerateTangents { target, options }
        );
        let expected = if panic {
            ControlCause::CancellationSignalPanicked
        } else {
            ControlCause::Cancelled {
                origin: CancellationOrigin::Signal,
            }
        };
        match &failure {
            PostProcessRunError::Rejected {
                cause: PostProcessCause::Control(cause),
                ..
            } => assert_eq!(cause, &expected, "poll {stop}"),
            PostProcessRunError::Invocation { failure, .. } => {
                assert!(
                    matches!(
                        failure.cause(),
                        PostProcessInvocationCause::Runtime(StoreRuntimeError::Control(cause))
                            if cause == &expected
                    ),
                    "{failure:?}"
                );
                assert_eq!(failure.control_cause(), Some(&expected));
                let source = std::error::Error::source(failure.cause()).unwrap();
                assert!(source.is::<StoreRuntimeError<PostProcessDimension>>());
            }
            _ => panic!("poll {stop}: {failure:?}"),
        }
    }
    polls.load(Ordering::Relaxed)
}

#[test]
fn cancellation_at_every_poll_keeps_the_input_digest_and_ordinary_evidence() {
    let polls = run(usize::MAX, false);
    for stop in 3..polls {
        run(stop, false);
    }
}

#[test]
fn success_cancellation_and_callback_panics_release_all_allocations() {
    let polls = run(usize::MAX, false);
    let first = 3;
    assert!(polls >= first + 5);
    let span = polls - 1 - first;
    let stops = [0, span / 4, span / 2, span * 3 / 4, span].map(|offset| first + offset);
    run(first, true);
    for panic in [false, true] {
        for stop in stops {
            let allocations = allocation_counter::measure(|| {
                run(stop, panic);
            });
            assert_eq!(allocations.count_current, 0, "poll {stop}, panic {panic}");
            assert_eq!(allocations.bytes_current, 0, "poll {stop}, panic {panic}");
        }
    }
    let allocations = allocation_counter::measure(|| {
        run(usize::MAX, false);
    });
    assert!(allocations.count_total > 0);
    assert_eq!(allocations.count_current, 0);
    assert_eq!(allocations.bytes_current, 0);
}
