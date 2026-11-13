use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[derive(Clone)]
struct StopAt {
    polls: Arc<AtomicUsize>,
    at: usize,
}
impl baozi_operation::CancellationSignal for StopAt {
    fn is_cancelled(&self) -> bool {
        self.polls.fetch_add(1, Ordering::Relaxed) >= self.at
    }
}

fn fixture(mixed: bool) -> baozi_import::ImportReport {
    let mut obj = String::from("v 0 0 0\nv 1 0 0\nv 0 1 0\n");
    for i in 0..32 {
        obj.push_str(&format!("o selected-{i}\n"));
        if mixed {
            obj.push_str("p 1\nl 1 2\n");
        }
        obj.push_str("f 1 2 3\n");
    }
    crate::test_fixtures::import_obj(obj.as_bytes())
}

#[test]
fn cancellation_during_later_preparation_validation_and_publication_returns_original() {
    for whole_scene in [false, true] {
        let polls = Arc::new(AtomicUsize::new(0));
        let (mut scene, _) = fixture(whole_scene).into_parts();
        let targets: Vec<_> = scene
            .meshes()
            .flat_map(|m| m.primitives().map(|p| p.id()))
            .collect();
        let options = TrianglePreparationOptions {
            normals: Some(crate::NormalOptions::default()),
            ..Default::default()
        };
        let control = PostProcessControl::default().with_cancellation_signal(StopAt {
            polls: polls.clone(),
            at: usize::MAX,
        });
        let baseline = if whole_scene {
            prepare_scene_triangles(&mut scene, options, control)
        } else {
            prepare_triangles(&mut scene, &targets, options, control)
        }
        .unwrap();
        assert_eq!(
            baseline.geometry_preparation().unwrap().len(),
            targets.len()
        );
        drop(baseline);
        let completed = polls.load(Ordering::Relaxed);
        assert!(completed > 100);
        for at in [
            0,
            completed / 3,
            completed * 2 / 3,
            completed - 3,
            completed - 1,
        ] {
            let (mut scene, import) = fixture(whole_scene).into_parts();
            let targets: Vec<_> = scene
                .meshes()
                .flat_map(|m| m.primitives().map(|p| p.id()))
                .collect();
            let positions: Vec<_> = scene
                .meshes()
                .flat_map(|m| m.primitives())
                .map(|p| match p.positions().unwrap().data() {
                    baozi_core::AttributeData::DenseF32 { values, .. } => {
                        values.iter().map(|v| v.to_bits()).collect::<Vec<_>>()
                    }
                    _ => panic!("OBJ positions"),
                })
                .collect();
            let generation = scene.generation();
            let control = PostProcessControl::default().with_cancellation_signal(StopAt {
                polls: Arc::new(AtomicUsize::new(0)),
                at,
            });
            let failure = if whole_scene {
                prepare_scene_triangles(&mut scene, options, control)
            } else {
                prepare_triangles(&mut scene, &targets, options, control)
            }
            .unwrap_err();
            assert_eq!(scene.generation(), generation);
            assert!(import.matches_scene(&scene));
            for (p, expected) in scene.meshes().flat_map(|m| m.primitives()).zip(&positions) {
                assert!(p.normals(baozi_core::AttributeDomain::Corner).is_none());
                let baozi_core::AttributeData::DenseF32 { values, .. } =
                    p.positions().unwrap().data()
                else {
                    panic!()
                };
                assert_eq!(
                    values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
                    *expected
                );
            }
            let PostProcessRunError::Preparation { failure } = &failure else {
                if let PostProcessRunError::Invocation { failure } = &failure {
                    assert!(matches!(
                        failure.control_cause(),
                        Some(baozi_operation::ControlCause::Cancelled { .. })
                    ));
                    assert!(matches!(
                        failure.cause(),
                        crate::PostProcessInvocationCause::Runtime(
                            baozi_operation::StoreRuntimeError::Control(_)
                        )
                    ));
                    assert!(
                        std::error::Error::source(failure.cause())
                            .unwrap()
                            .downcast_ref::<baozi_operation::StoreRuntimeError<crate::PostProcessDimension>>()
                            .is_some()
                    );
                    continue;
                }
                panic!("preparation failure")
            };
            let resources = failure
                .resources()
                .expect("ordinary cancellation retains terminal facts");
            assert_eq!(resources.current_live_bytes(), 0);
            assert_eq!(resources.active_reservations(), 0);
            assert_eq!(resources.committed_scene_outputs(), 0);
            assert_eq!(resources.published_outcome_evidence_members(), 0);
        }
    }
}

#[test]
fn read_only_selection_cancellation_stops_at_the_bounded_work_frontier() {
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
    let interval = baozi_operation::MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS;
    let targets = vec![target; interval];
    let failure = prepare_triangles(
        &mut scene,
        &targets,
        TrianglePreparationOptions::default(),
        PostProcessControl::default().with_cancellation_signal(StopAt {
            polls: Arc::new(AtomicUsize::new(0)),
            at: 2,
        }),
    )
    .unwrap_err();
    assert_eq!(scene.generation(), generation);
    assert!(import.matches_scene(&scene));
    let PostProcessRunError::Preparation { failure } = &failure else {
        panic!("typed read-only control failure")
    };
    assert!(matches!(
        failure.cause(),
        PreparationCause::Control(crate::PostProcessControlCause::Cancelled {
            origin: crate::PostProcessCancellationOrigin::Signal,
        })
    ));
    let resources = failure.resources().unwrap();
    assert_eq!(resources.attempted_work_actions(), interval as u64);
    assert_eq!(resources.consumed_work_actions(), interval as u64);
    assert_eq!(resources.peak_staging_bytes(), 0);
    assert_eq!(resources.current_live_bytes(), 0);
    assert_eq!(resources.active_reservations(), 0);
    assert_eq!(resources.committed_scene_outputs(), 0);
    assert_eq!(resources.published_outcome_evidence_members(), 0);
}

#[test]
fn scene_non_surface_prefix_cancellation_stops_at_the_bounded_work_frontier() {
    let interval = baozi_operation::MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS;
    let mut obj = String::from("v 0 0 0\nv 1 0 0\nv 0 1 0\n");
    for index in 0..interval {
        obj.push_str(&format!("o retained-{index}\np 1\nl 1 2\n"));
    }
    obj.push_str("o surface\nf 1 2 3\n");
    let (mut scene, import) = crate::test_fixtures::import_obj(obj.as_bytes()).into_parts();
    let generation = scene.generation();
    let targets: Vec<_> = scene
        .meshes()
        .flat_map(|mesh| mesh.primitives().map(|p| p.id()))
        .collect();
    let error = prepare_scene_triangles(
        &mut scene,
        TrianglePreparationOptions {
            normals: Some(crate::NormalOptions::default()),
            ..Default::default()
        },
        PostProcessControl::default().with_cancellation_signal(StopAt {
            polls: Arc::new(AtomicUsize::new(0)),
            at: 1,
        }),
    )
    .unwrap_err();
    assert_eq!(scene.generation(), generation);
    assert!(import.matches_scene(&scene));
    assert_eq!(
        scene
            .meshes()
            .flat_map(|mesh| mesh.primitives().map(|p| p.id()))
            .collect::<Vec<_>>(),
        targets
    );
    let PostProcessRunError::Preparation { failure } = error else {
        panic!("retained primitives must remain inside bounded read-only control")
    };
    assert!(matches!(
        failure.cause(),
        PreparationCause::Control(crate::PostProcessControlCause::Cancelled {
            origin: crate::PostProcessCancellationOrigin::Signal,
        })
    ));
    let resources = failure.resources().unwrap();
    assert_eq!(resources.attempted_work_actions(), interval as u64);
    assert_eq!(resources.consumed_work_actions(), interval as u64);
    assert_eq!(resources.peak_staging_bytes(), 0);
    assert_eq!(resources.current_live_bytes(), 0);
    assert_eq!(resources.active_reservations(), 0);
    assert_eq!(resources.committed_scene_outputs(), 0);
    assert_eq!(resources.published_outcome_evidence_members(), 0);
}

#[test]
fn unchanged_scene_final_progress_cancellation_keeps_original_generation() {
    let (mut scene, import) =
        crate::test_fixtures::import_obj(b"v 0 0 0\nv 1 0 0\no retained\np 1\nl 1 2\n")
            .into_parts();
    let generation = scene.generation();
    let observed = Arc::new(AtomicUsize::new(0));
    let observer_count = observed.clone();
    let error = prepare_scene_triangles(
        &mut scene,
        TrianglePreparationOptions {
            budgets: PostProcessBudgets {
                max_work_actions: 0,
                storage_bytes: 0,
            },
            ..Default::default()
        },
        PostProcessControl::default().with_progress_observer(
            move |event: baozi_operation::ProgressEvent<
                crate::operation::PostProcessProgressPhase,
                crate::operation::PostProcessProgressUnit,
            >| {
                assert_eq!(
                    event.phase(),
                    crate::operation::PostProcessProgressPhase::Publication
                );
                assert_eq!(
                    event.unit(),
                    crate::operation::PostProcessProgressUnit::Scene
                );
                assert_eq!((event.completed(), event.total()), (1, Some(1)));
                observer_count.fetch_add(1, Ordering::Relaxed);
                baozi_operation::ProgressDecision::Cancel
            },
        ),
    )
    .unwrap_err();
    assert_eq!(observed.load(Ordering::Relaxed), 1);
    assert_eq!(scene.generation(), generation);
    assert!(import.matches_scene(&scene));
    let PostProcessRunError::Preparation { failure } = error else {
        panic!("the unchanged entry retains its final-control rejection")
    };
    assert!(matches!(failure.cause(), PreparationCause::FinalControl));
    let resources = failure.resources().unwrap();
    assert_eq!(resources.attempted_work_actions(), 0);
    assert_eq!(resources.consumed_work_actions(), 0);
    assert_eq!(resources.peak_staging_bytes(), 0);
    assert_eq!(resources.current_live_bytes(), 0);
    assert_eq!(resources.active_reservations(), 0);
    assert_eq!(resources.committed_scene_outputs(), 0);
    assert_eq!(resources.published_outcome_evidence_members(), 0);
}

#[test]
fn preserved_surface_summary_keeps_initial_and_final_control() {
    for stop_at in [0, 1, 2, 3] {
        let (mut scene, import) = crate::test_fixtures::canonical_triangle_import().into_parts();
        let generation = scene.generation();
        let polls = Arc::new(AtomicUsize::new(0));
        let result = prepare_scene_triangles(
            &mut scene,
            TrianglePreparationOptions {
                budgets: PostProcessBudgets {
                    max_work_actions: 0,
                    storage_bytes: 0,
                },
                ..Default::default()
            },
            PostProcessControl::default().with_cancellation_signal(StopAt {
                polls: polls.clone(),
                at: stop_at,
            }),
        );
        assert_eq!(scene.generation(), generation);
        assert!(import.matches_scene(&scene));
        if stop_at == 3 {
            let report = result.expect("initial, final-event entry and final-event exit accept");
            assert_eq!(polls.load(Ordering::Relaxed), 3);
            assert_eq!(report.resources().attempted_work_actions(), 0);
            assert_eq!(report.resources().consumed_work_actions(), 0);
            assert_eq!(report.resources().peak_staging_bytes(), 0);
        } else {
            let PostProcessRunError::Preparation { failure } = result.unwrap_err() else {
                panic!("read-only control preserves the original preparation cause")
            };
            assert!(matches!(
                failure.cause(),
                PreparationCause::Control(_) | PreparationCause::FinalControl
            ));
            let resources = failure.resources().unwrap();
            assert_eq!(resources.attempted_work_actions(), 0);
            assert_eq!(resources.consumed_work_actions(), 0);
            assert_eq!(resources.current_live_bytes(), 0);
            assert_eq!(resources.active_reservations(), 0);
            assert_eq!(resources.committed_scene_outputs(), 0);
        }
    }
}
