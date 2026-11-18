use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use super::*;
use crate::{
    CancellationOrigin, ControlCause, GeometryFieldEffects, PostProcessCause, PostProcessDimension,
    PostProcessInvocationCause, StoreRuntimeError,
};
use baozi_core::AttributeSemanticRef;

use crate::test_fixtures as common;

mod qualification;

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
    let (mut scene, evidence) =
        common::import_obj(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\ns 1\nf 1 2 3\nf 1 4 2\n")
            .into_parts();
    let generation = scene.generation();
    let target = scene
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .id();
    let polls = Arc::new(AtomicUsize::new(0));
    let control = PostProcessControl::default().with_cancellation_signal(StopAtPoll {
        polls: polls.clone(),
        stop,
        panic,
    });
    let options = NormalOptions::default();
    let result = generate_normals(
        &mut scene,
        target,
        options,
        crate::TangentPolicy::Preserve,
        control,
    );
    if stop == usize::MAX {
        let report = result.expect("the baseline must publish normals");
        assert_ne!(scene.generation(), generation);
        assert!(report.matches_scene(&scene));
        let geometry = common::geometry(&report);
        assert!(
            geometry
                .resolve_primitive(&scene, target)
                .unwrap()
                .attributes()
                .any(|attribute| attribute.semantic() == AttributeSemanticRef::Normal)
        );
        drop(scene);
        assert_eq!(geometry.selected_target_count(), 1);
        assert_eq!(
            geometry.field_effects(),
            GeometryFieldEffects {
                normal_writes: 1,
                ..Default::default()
            }
        );
        assert_eq!(geometry.remaps().len(), 0);
    } else {
        let failure = result.expect_err("the selected poll must stop generation");
        assert_eq!(scene.generation(), generation);
        assert!(evidence.matches_scene(&scene));
        let original = scene.primitive(target).unwrap();
        assert!(
            original
                .normals(baozi_core::AttributeDomain::Corner)
                .is_none()
        );
        assert_eq!(original.indices(), Some([0, 1, 2, 0, 3, 1].as_slice()));
        assert_eq!(
            failure.operation(),
            PostProcessOperation::GenerateNormals { target, options }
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
fn cancellation_at_every_poll_keeps_ordinary_failure_evidence() {
    let polls = run(usize::MAX, false);
    for stop in 3..polls {
        run(stop, false);
    }
}

#[test]
fn success_cancellation_and_callback_panics_release_every_owner() {
    let polls = run(usize::MAX, false);
    // Sample the observed started-operation checkpoints without requiring historical cadence.
    let mut stops = vec![3, polls / 4, polls / 2, polls * 3 / 4, polls - 1];
    stops.retain(|stop| (3..polls).contains(stop));
    stops.sort_unstable();
    stops.dedup();
    assert_eq!(
        stops.first(),
        Some(&3),
        "success must reach the started operation"
    );
    assert_eq!(
        stops.last(),
        Some(&(polls - 1)),
        "the final poll must be cancellable"
    );
    // Warm up the caught-panic machinery before measuring invocation-owned allocations.
    run(3, true);
    for panic in [false, true] {
        // Initial inspection, scratch/kernel work, activation, validation, and publication.
        for &stop in &stops {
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

#[test]
fn caller_unwind_releases_scene_and_detached_normal_evidence() {
    let run = |detach| {
        let unwind_marker = "caller unwind after normal generation";
        let caught = std::panic::catch_unwind(|| {
            let mut scene = common::canonical_triangle_scene();
            let target = scene
                .meshes()
                .next()
                .unwrap()
                .primitives()
                .next()
                .unwrap()
                .id();
            let report = generate_normals(
                &mut scene,
                target,
                NormalOptions::default(),
                crate::TangentPolicy::Preserve,
                PostProcessControl::default(),
            )
            .unwrap();
            if detach {
                drop(scene);
                assert_eq!(common::geometry(&report).field_effects().normal_writes, 1);
            } else {
                std::hint::black_box((&scene, &report));
            }
            std::panic::panic_any(unwind_marker);
        });
        assert_eq!(
            caught.unwrap_err().downcast_ref::<&str>(),
            Some(&unwind_marker)
        );
    };
    run(false);
    for detach in [false, true] {
        let allocations = allocation_counter::measure(|| run(detach));
        assert_eq!(allocations.count_current, 0);
        assert_eq!(allocations.bytes_current, 0);
    }
}
