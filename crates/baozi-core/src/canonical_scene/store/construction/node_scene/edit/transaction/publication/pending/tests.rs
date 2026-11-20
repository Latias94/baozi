use super::*;
use crate::canonical_scene::store::construction::node_scene::edit::tests::{
    EditOperation, direct_scene_edit_operation, direct_scene_edit_runtime,
    try_build_geometry_scene_with_primitives, try_build_sparse_space_scene,
};
use crate::canonical_scene::store::construction::{
    SceneConstructionOwner, TestDimension, final_progress,
};
use crate::canonical_scene::store::typed_storage::edit::VectorValues;
use crate::canonical_scene::store::typed_storage::geometry::fixtures::f64_bits;
use crate::canonical_scene::store::typed_storage::geometry::fixtures::{
    GeometryReplacementFixture as SceneGeometryReplacement, capture_geometry_fixtures,
};
use baozi_operation::{
    CounterClass, DimensionPolicy, LedgerCause, OperationControl, ProgressDecision,
    StoreCompletionError,
};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Debug, PartialEq, Eq)]
struct Original {
    generation: SceneGenerationId,
    directory: usize,
    rows: usize,
    owners: Vec<usize>,
    position_descriptors: Vec<Option<usize>>,
    field_groups: Vec<[usize; 4]>,
    topology_owners: Vec<Option<usize>>,
    numeric_owners: Vec<Vec<usize>>,
    bits: Vec<u64>,
    attributes: usize,
    profile_state: usize,
    nodes: usize,
    transform_bits: Vec<u32>,
}

fn original(scene: &ValidatedScene) -> Original {
    let tables = &scene.as_node_scene().tables;
    let geometry = &tables.geometry;
    Original {
        generation: scene.generation(),
        directory: std::ptr::from_ref(&geometry.directory) as usize,
        rows: std::ptr::from_ref(&geometry.primitives[0]) as usize,
        owners: geometry
            .primitives
            .iter()
            .map(|row| row.primary().attributes().as_ptr() as usize)
            .collect(),
        position_descriptors: geometry
            .primitives
            .iter()
            .map(|row| {
                row.position()
                    .map(|position| std::ptr::from_ref(position) as usize)
            })
            .collect(),
        field_groups: geometry
            .primitives
            .iter()
            .map(|row| row.field_backings())
            .collect(),
        topology_owners: geometry
            .primitives
            .iter()
            .map(|row| {
                row.topology_payload()
                    .map(|owner| std::ptr::from_ref(owner.as_ref()) as usize)
            })
            .collect(),
        numeric_owners: geometry
            .primitives
            .iter()
            .map(|row| {
                row.attributes()
                    .iter()
                    .map(|attribute| std::ptr::from_ref(attribute.payload.as_ref()) as usize)
                    .collect()
            })
            .collect(),
        bits: f64_bits(geometry),
        attributes: geometry.attribute_count(),
        profile_state: tables.profile.state.metadata_entries.as_ptr() as usize,
        nodes: tables.nodes.nodes.as_ptr() as usize,
        transform_bits: scene
            .nodes()
            .flat_map(|node| {
                node.authored_transform()
                    .local_matrix()
                    .cols
                    .into_iter()
                    .flatten()
                    .map(f32::to_bits)
            })
            .collect(),
    }
}

fn scene() -> ValidatedScene {
    let built = try_build_geometry_scene_with_primitives(SceneGenerationId::reserve, 5).unwrap();
    ValidatedScene::from_node_scene(built.scene)
}

const BATCH_TARGETS: &[usize] = &[0, 4];

fn capture_targets(
    operation: &mut EditOperation<'_>,
    ordinals: &[usize],
) -> SceneGeometryPlanStorage<SceneConstructionOwner, TestDimension> {
    let targets = operation
        .with_action_execution::<_, StoreRuntimeError<TestDimension>>(|input, _| {
            let targets: Vec<_> = input
                .meshes()
                .next()
                .unwrap()
                .primitives()
                .map(|p| p.id())
                .collect();
            Ok(ordinals
                .iter()
                .map(|&ordinal| targets[ordinal])
                .collect::<Vec<_>>())
        })
        .unwrap();
    let normals = [[0.0_f64, -0.0, 1.0]; 3];
    let replacements = targets.into_iter().map(|target| SceneGeometryReplacement {
        normals: Some(VectorValues::F64(&normals)),
        ..SceneGeometryReplacement::new(target)
    });
    operation
        .with_action_execution(|_, execution| {
            capture_geometry_fixtures(
                execution,
                TestDimension::ScratchBytes as usize,
                replacements,
            )
        })
        .unwrap()
}

fn accepted_edit_work(ordinals: &[usize]) -> u64 {
    let mut input = scene();
    let (mut transaction, _, dimension) =
        direct_scene_edit_operation(&mut input, OperationControl::default());
    let selection = capture_targets(&mut transaction, ordinals);
    let completed = transaction
        .edit_geometry(selection, dimension, final_progress())
        .unwrap();
    assert!(completed.evidence.is_some());
    completed.resources.consumed_work()
}

#[test]
fn single_and_bulk_publication_keep_unchanged_groups_and_restore_on_late_rejection() {
    for ordinals in [&[0][..], &[0, 1, 2, 3, 4][..]] {
        let mut accepted_work = 0;
        for outcome in [0, 1, 2] {
            let mut scene = scene();
            let before = original(&scene);
            let armed = Arc::new(AtomicBool::new(false));
            let observer = Arc::clone(&armed);
            let control = OperationControl::default().with_progress_observer(move |_| {
                if observer.load(Ordering::Relaxed) {
                    ProgressDecision::Cancel
                } else {
                    ProgressDecision::Continue
                }
            });
            let (mut transaction, _, dimension) = direct_scene_edit_operation(&mut scene, control);
            let selection = capture_targets(&mut transaction, ordinals);
            armed.store(outcome == 1, Ordering::Relaxed);
            let completed = transaction
                .edit_geometry_with_generation_source(
                    selection,
                    dimension,
                    final_progress(),
                    || {
                        if outcome == 2 {
                            Err(crate::identity::SceneGenerationError::Exhausted)
                        } else {
                            SceneGenerationId::reserve()
                        }
                    },
                )
                .unwrap();
            let after = original(&scene);
            if outcome != 0 {
                assert_eq!(completed.resources.consumed_work(), accepted_work);
                assert!(completed.evidence.is_none());
                assert_eq!(after, before);
                continue;
            }
            assert!(completed.evidence.is_some());
            accepted_work = completed.resources.consumed_work();
            assert_ne!(after.generation, before.generation);
            assert_eq!(after.directory, before.directory);
            assert_eq!(after.rows, before.rows);
            assert_eq!(after.topology_owners, before.topology_owners);
            for index in 0..5 {
                assert_eq!(
                    after.numeric_owners[index][0],
                    before.numeric_owners[index][0]
                );
                if ordinals.contains(&index) {
                    assert_ne!(after.field_groups[index][0], before.field_groups[index][0]);
                    assert_eq!(
                        after.field_groups[index][1..],
                        before.field_groups[index][1..]
                    );
                } else {
                    assert_eq!(after.field_groups[index], before.field_groups[index]);
                }
            }
        }
    }
}

#[test]
fn bulk_second_field_group_swap_denial_restores_the_first_row() {
    let mut scene = scene();
    let before = original(&scene);
    let ordinals = &[0, 1, 2, 3, 4];
    let work = accepted_edit_work(ordinals) - ordinals.len() as u64;
    let (runtime, _, dimension) = direct_scene_edit_runtime(OperationControl::default(), work + 1);
    let mut transaction = EditOperation::from_operation(&mut scene, runtime);
    let selection = capture_targets(&mut transaction, ordinals);
    let completed = transaction
        .edit_geometry_with_generation_source(selection, dimension, final_progress(), || {
            panic!("rejected Bulk publication cannot reserve a generation")
        })
        .unwrap();
    assert_eq!(completed.resources.consumed_work(), work + 1);
    assert!(
        matches!(completed.rejection, Some(SceneEditRejection::Runtime(StoreRuntimeError::Ledger(LedgerCause::LimitExceeded {
            class: CounterClass::Attempted,
            dimension: TestDimension::Work,
            value,
            limit
        }))) if value == work + 2 && limit == work + 1)
    );
    assert_eq!(original(&scene), before);
}

fn completed_work(operation: &mut EditOperation<'_>) -> u64 {
    operation
        .with_action_execution::<_, StoreRuntimeError<TestDimension>>(|_, execution| {
            execution
                .work_counters(TestDimension::Work as usize)
                .map(|(_, completed)| completed)
        })
        .unwrap()
}

#[test]
fn sparse_acceptance_keeps_directory_and_sibling_owners_and_detaches_evidence() {
    let mut scene = scene();
    let before = original(&scene);
    let (mut transaction, _, dimension) =
        direct_scene_edit_operation(&mut scene, OperationControl::default());
    let selection = capture_targets(&mut transaction, BATCH_TARGETS);
    let work = completed_work(&mut transaction);
    let completed = transaction
        .edit_geometry(selection, dimension, final_progress())
        .unwrap();
    assert_eq!(
        completed.terminal_cause,
        baozi_operation::StoreTerminalCause::Success
    );
    assert!(completed.resources.consumed_work() > work + 2);
    assert!(completed.rejection.is_none());
    let after = original(&scene);
    assert_ne!(after.generation, before.generation);
    assert_eq!(after.directory, before.directory);
    assert_eq!(after.rows, before.rows);
    assert_eq!(&after.owners[1..4], &before.owners[1..4]);
    assert_ne!(after.owners[0], before.owners[0]);
    assert_ne!(after.owners[4], before.owners[4]);
    assert_eq!(after.attributes, before.attributes + 2);
    for row in [0, 4] {
        let primitive = &scene.as_node_scene().tables.geometry.primitives[row];
        let attributes = primitive.attributes();
        let crate::canonical_scene::store::typed_storage::StoredAttributePayload::DenseF64(values) =
            attributes[1].payload.as_ref()
        else {
            panic!("generated normals retain F64")
        };
        assert_eq!(
            values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            [0.0_f64, -0.0, 1.0]
                .repeat(3)
                .iter()
                .map(|v| v.to_bits())
                .collect::<Vec<_>>()
        );
    }
    let evidence = completed.evidence.unwrap();
    drop(scene);
    assert_eq!(evidence.input_generation(), before.generation);
    assert_eq!(evidence.output_generation(), after.generation);
}

#[test]
fn sparse_second_swap_work_denial_restores_first_owner_and_retains_exact_ledger_detail() {
    let mut scene = scene();
    let before = original(&scene);
    let ordinals = BATCH_TARGETS;
    let work = accepted_edit_work(ordinals) - ordinals.len() as u64;
    let (runtime, _, dimension) = direct_scene_edit_runtime(OperationControl::default(), work + 1);
    let mut transaction = EditOperation::from_operation(&mut scene, runtime);
    let selection = capture_targets(&mut transaction, ordinals);
    let completed = transaction
        .edit_geometry_with_generation_source(selection, dimension, final_progress(), || {
            panic!("rejected sparse work cannot reserve a generation")
        })
        .unwrap();
    assert!(completed.evidence.is_none());
    assert_eq!(completed.resources.consumed_work(), work + 1);
    assert!(
        matches!(completed.rejection, Some(SceneEditRejection::Runtime(StoreRuntimeError::Ledger(LedgerCause::LimitExceeded { class: CounterClass::Attempted, dimension: TestDimension::Work, value, limit }))) if value == work + 2 && limit == work + 1)
    );
    assert_eq!(original(&scene), before);
}

#[test]
fn sparse_final_observer_cancellation_restores_all_applied_rows() {
    let work = accepted_edit_work(BATCH_TARGETS);
    let mut scene = scene();
    let before = original(&scene);
    let armed = Arc::new(AtomicBool::new(false));
    let observer = Arc::clone(&armed);
    let control = OperationControl::default().with_progress_observer(move |_| {
        if observer.load(Ordering::Relaxed) {
            ProgressDecision::Cancel
        } else {
            ProgressDecision::Continue
        }
    });
    let (mut transaction, _, dimension) = direct_scene_edit_operation(&mut scene, control);
    let selection = capture_targets(&mut transaction, BATCH_TARGETS);
    armed.store(true, Ordering::Relaxed);
    let completed = transaction
        .edit_geometry_with_generation_source(selection, dimension, final_progress(), || {
            panic!("final cancellation precedes generation admission")
        })
        .unwrap();
    assert!(completed.evidence.is_none());
    assert_eq!(completed.resources.consumed_work(), work);
    assert!(completed.control_cause.is_some());
    assert_eq!(original(&scene), before);
}

#[test]
fn sparse_space_conversion_commits_or_restores_changed_rows_together() {
    let target = TargetSpace::try_new(
        crate::Handedness::Right,
        crate::Axis::PositiveY,
        crate::Axis::NegativeZ,
        0.5,
        crate::FrontFaceWinding::CounterClockwise,
    )
    .unwrap();
    for (cancel, deny_second_swap, generation_failure) in [
        (false, false, 0),
        (true, false, 0),
        (false, true, 0),
        (false, false, 1),
        (false, false, 2),
    ] {
        let built = try_build_sparse_space_scene().unwrap();
        let mut scene = ValidatedScene::from_node_scene(built.scene);
        let before = original(&scene);
        let armed = Arc::new(AtomicBool::new(false));
        let observer = Arc::clone(&armed);
        let control = OperationControl::default().with_progress_observer(move |_| {
            if observer.load(Ordering::Relaxed) {
                ProgressDecision::Cancel
            } else {
                ProgressDecision::Continue
            }
        });
        let (mut transaction, _, _) = direct_scene_edit_operation(&mut scene, control);
        let candidate = transaction
            .build_space(
                target,
                Some(TargetSpace::STANDARD),
                crate::LengthRounding::Allow,
            )
            .unwrap()
            .unwrap();
        let work = completed_work(&mut transaction);
        if deny_second_swap {
            transaction
                .with_action_execution::<_, StoreRuntimeError<TestDimension>>(|_, execution| {
                    execution.tighten_dimension_policy(
                        TestDimension::Work as usize,
                        DimensionPolicy::reservable_bytes(work + 1, work + 1, 8 << 20),
                    )
                })
                .unwrap();
        }
        armed.store(cancel, Ordering::Relaxed);
        let result = catch_unwind(AssertUnwindSafe(|| {
            transaction.complete_space_with_generation_source(candidate, final_progress(), || {
                match generation_failure {
                    0 => SceneGenerationId::reserve(),
                    1 => Err(crate::identity::SceneGenerationError::Exhausted),
                    _ => panic!("generation source panicked after sparse Space swaps"),
                }
            })
        }));
        if generation_failure == 2 {
            assert!(result.is_err());
            assert_eq!(original(&scene), before);
            assert_eq!(scene.space().unit_scale_to_meters, None);
            continue;
        }
        let completed = result.unwrap().unwrap();
        assert_eq!(
            completed.resources.consumed_work(),
            work + if deny_second_swap { 1 } else { 2 }
        );
        let after = original(&scene);
        if cancel || deny_second_swap || generation_failure != 0 {
            assert!(completed.evidence.is_none());
            assert_eq!(completed.control_cause.is_some(), cancel);
            if deny_second_swap {
                assert!(
                    matches!(completed.rejection, Some(SceneEditRejection::Runtime(StoreRuntimeError::Ledger(LedgerCause::LimitExceeded { class: CounterClass::Attempted, dimension: TestDimension::Work, value, limit }))) if value == work + 2 && limit == work + 1)
                );
            }
            assert_eq!(after, before);
            assert_eq!(scene.space().unit_scale_to_meters, None);
        } else {
            assert!(completed.evidence.is_some());
            assert_ne!(after.generation, before.generation);
            assert_eq!(after.rows, before.rows);
            assert_eq!(after.owners, before.owners);
            assert_eq!(after.position_descriptors, before.position_descriptors);
            assert_eq!(after.numeric_owners[1], before.numeric_owners[1]);
            assert_ne!(after.numeric_owners[0], before.numeric_owners[0]);
            assert_ne!(after.numeric_owners[2], before.numeric_owners[2]);
            assert_ne!(after.bits, before.bits);
            assert_eq!(after.attributes, before.attributes);
            assert_ne!(after.nodes, before.nodes);
            assert_ne!(after.transform_bits, before.transform_bits);
            assert_eq!(scene.space().unit_scale_to_meters, Some(0.5));
        }
    }
}

#[test]
fn sparse_generation_rejection_and_unwind_restore_all_applied_rows() {
    let work = accepted_edit_work(BATCH_TARGETS);
    for unwind in [false, true] {
        let mut scene = scene();
        let before = original(&scene);
        let (mut transaction, _, dimension) =
            direct_scene_edit_operation(&mut scene, OperationControl::default());
        let selection = capture_targets(&mut transaction, BATCH_TARGETS);
        let result = catch_unwind(AssertUnwindSafe(|| {
            transaction.edit_geometry_with_generation_source(
                selection,
                dimension,
                final_progress(),
                || {
                    if unwind {
                        panic!("generation source panicked after reversible work")
                    }
                    Err(crate::identity::SceneGenerationError::Exhausted)
                },
            )
        }));
        if unwind {
            assert!(result.is_err());
        } else {
            let completed = result.unwrap().unwrap();
            assert!(completed.evidence.is_none());
            assert_eq!(completed.resources.consumed_work(), work);
        }
        assert_eq!(original(&scene), before);
    }
}

#[test]
fn sparse_final_scratch_rejection_restores_all_applied_rows() {
    let mut scene = scene();
    let before = original(&scene);
    let (mut transaction, policy, dimension) =
        direct_scene_edit_operation(&mut scene, OperationControl::default());
    let selection = capture_targets(&mut transaction, BATCH_TARGETS);
    let scratch = transaction
        .operation
        .with_exclusive_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            Ok(execution
                .ordinary_storage()
                .reserve(policy.scratch_dimension, 4)?
                .bind_storage([0_u8; 4]))
        })
        .unwrap();
    let failure = transaction
        .edit_geometry_with_generation_source(selection, dimension, final_progress(), || {
            panic!("outstanding scratch precedes generation admission")
        })
        .err()
        .unwrap();
    assert!(matches!(
        failure,
        StoreCompletionError::Ledger(LedgerCause::LiveReservationsRemain { .. })
    ));
    assert_eq!(original(&scene), before);
    drop(scratch);
    assert_eq!(original(&scene), before);
}
