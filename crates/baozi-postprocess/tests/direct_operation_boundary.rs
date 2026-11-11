mod common;

use baozi_core::{PrimitiveId, TopologyKind, ValidatedScene};
use baozi_operation::{LedgerEvidenceError, LedgerEvidencePurpose, LedgerLimitsError};
use baozi_postprocess::{
    PostProcessCancellationOrigin, PostProcessCancellationToken, PostProcessControl,
    PostProcessControlCause, PostProcessInvocationCause, PostProcessOperation, PostProcessReport,
    PostProcessResourceEvidence, PostProcessRunDisposition, PostProcessRunError,
    TriangulationCause, TriangulationFailure, TriangulationRemap, triangulate_primitive,
};
use common::{canonical_quad_import, canonical_triangle_import};
use std::error::Error;
use std::time::{Duration, Instant};

#[test]
fn unchanged_operation_preserves_input_identity_and_import_evidence() {
    let (mut scene, evidence) = canonical_triangle_import().into_parts();
    let generation = scene.generation();
    let target = primitive_id(&scene);

    let success = triangulate_primitive(&mut scene, target, PostProcessControl::default())
        .expect("an existing triangle list should be unchanged");
    assert_eq!(success.disposition(), PostProcessRunDisposition::Unchanged);
    let report = success;

    assert_eq!(scene.generation(), generation);
    assert!(evidence.matches_scene(&scene));
    assert_eq!(evidence.scene_generation(), generation);
    assert_eq!(
        report.operation(),
        PostProcessOperation::Triangulate { target }
    );
    assert_eq!(report.input_generation(), generation);
    assert_eq!(report.output_generation(), generation);
    assert!(report.matches_scene(&scene));
    assert!(report.triangulation_remap().is_none());
    assert_no_scene_publication(report.resources());
    assert_eq!(
        report.resources().work_action_contract(),
        "typed-scene-preparation-actions/v14"
    );
    assert!(report.resources().consumed_work_actions() > 0);

    drop(scene);
    drop(evidence);
    assert_eq!(report.input_generation(), generation);
    assert_eq!(report.resources().peak_administrative_bytes(), 0);
    assert_eq!(report.resources().peak_staging_bytes(), 0);
    assert_eq!(report.resources().published_outcome_evidence_members(), 0);
}

#[test]
fn expired_deadline_returns_the_original_scene_and_terminal_control_evidence() {
    let (mut scene, evidence) = canonical_quad_import().into_parts();
    let generation = scene.generation();
    let target = primitive_id(&scene);
    let deadline = Instant::now()
        .checked_sub(Duration::from_secs(1))
        .expect("the monotonic clock should have at least one second of history");

    let failure = triangulate_primitive(
        &mut scene,
        target,
        PostProcessControl::default().with_deadline(deadline),
    )
    .expect_err("an expired deadline must stop the direct operation");
    assert_eq!(scene.generation(), generation);
    let error = failure;

    assert_eq!(scene.generation(), generation);
    assert!(evidence.matches_scene(&scene));
    assert_eq!(
        scene.primitive(target).unwrap().topology(),
        TopologyKind::Polygons
    );
    let PostProcessRunError::Triangulation { failure } = error else {
        panic!("a started operation must retain its triangulation failure");
    };
    assert!(matches!(
        failure.cause(),
        TriangulationCause::Control {
            cause: PostProcessControlCause::DeadlineExceeded
        }
    ));
    assert_no_scene_publication(
        failure
            .resources()
            .expect("deadline rejection must retain real terminal evidence"),
    );
    assert_eq!(failure.resources().unwrap().peak_administrative_bytes(), 0);
}

#[test]
fn changed_budget_rejection_keeps_actual_work_after_input_is_released() {
    let (mut scene, evidence) = canonical_quad_import().into_parts();
    let generation = scene.generation();
    let target = primitive_id(&scene);
    let snapshot_limits = baozi_core::SceneSnapshotLimits::try_new(4096, 16, 100_000).unwrap();
    let before = scene.capture_snapshot(snapshot_limits).unwrap();
    let failure = baozi_postprocess::prepare_triangles(
        &mut scene,
        &[target],
        baozi_postprocess::TrianglePreparationOptions {
            budgets: baozi_postprocess::PostProcessBudgets {
                storage_bytes: 0,
                ..Default::default()
            },
            ..Default::default()
        },
        PostProcessControl::default(),
    )
    .expect_err("a changed invocation cannot admit its real ledger storage with a zero budget");
    let error = failure;
    assert_eq!(scene.generation(), generation);
    assert!(evidence.matches_scene(&scene));
    let after = scene.capture_snapshot(snapshot_limits).unwrap();
    assert_eq!(after.digest(), before.digest());
    assert_eq!(after.preview(), before.preview());
    assert_eq!(
        scene.primitive(target).unwrap().topology(),
        TopologyKind::Polygons
    );
    drop(scene);
    drop(evidence);
    let PostProcessRunError::Invocation { failure } = &error else {
        panic!("the pre-invocation planning rejection must remain typed: {error:?}");
    };
    let invocation = error
        .source()
        .unwrap()
        .downcast_ref::<baozi_postprocess::PostProcessInvocationFailure>()
        .expect("the run error keeps the original invocation failure");
    assert!(std::ptr::eq(failure, invocation));
    let original = failure
        .source()
        .unwrap()
        .downcast_ref::<PostProcessInvocationCause>()
        .expect("the public invocation failure keeps its original cause");
    assert!(std::ptr::eq(failure.cause(), original));
    let PostProcessInvocationCause::Limits(limits) = original else {
        panic!("zero storage must retain the actual ledger policy rejection: {failure:?}");
    };
    let original_limits = original
        .source()
        .unwrap()
        .downcast_ref::<LedgerLimitsError<baozi_postprocess::StoreDimensionKey>>()
        .expect("the invocation cause keeps the original ledger limits error");
    assert!(std::ptr::eq(limits, original_limits));
    let LedgerLimitsError::Evidence { cause } = original_limits else {
        panic!("the first frozen dimension row must exceed the zero storage budget");
    };
    let evidence_cause = original_limits
        .source()
        .unwrap()
        .downcast_ref::<LedgerEvidenceError>()
        .expect("the ledger limits error keeps its original evidence cause");
    assert!(std::ptr::eq(cause, evidence_cause));
    // The original first-row admission exceeds zero before entering the allocator.
    assert!(matches!(
        evidence_cause,
        LedgerEvidenceError::LimitExceeded {
            purpose: LedgerEvidencePurpose::Dimensions,
            value,
            limit: 0,
        } if *value > 0
    ));
    assert!(evidence_cause.source().is_none());
    let domain = failure
        .domain()
        .expect("limits failures retain their original domain");
    assert_eq!(domain.catalog().namespace(), *b"baozi-postproc-3");
    assert_eq!(domain.catalog().revision().get(), 2);
    assert!(failure.control_cause().is_none());
    let resources = failure
        .preparation_resources()
        .expect("the original read-only preparation counters survive planning rejection");
    assert_eq!(
        resources.work_action_contract(),
        "typed-scene-preparation-actions/v14"
    );
    // The target and topology reads complete before the real ledger allocation is denied.
    assert_eq!(resources.attempted_work_actions(), 2);
    assert_eq!(resources.consumed_work_actions(), 2);
    assert_no_scene_publication(resources);
    assert_eq!(resources.peak_live_bytes(), 0);
    assert_eq!(resources.peak_staging_bytes(), 0);
    assert_eq!(resources.current_administrative_bytes(), 0);
    assert_eq!(resources.peak_administrative_bytes(), 0);
}

#[test]
fn reports_and_import_evidence_reject_other_generations() {
    let (mut scene_a, evidence_a) = canonical_triangle_import().into_parts();
    let (mut scene_b, evidence_b) = canonical_triangle_import().into_parts();
    let target_a = primitive_id(&scene_a);
    let target_b = primitive_id(&scene_b);
    assert_ne!(scene_a.generation(), scene_b.generation());
    assert!(!evidence_a.matches_scene(&scene_b));
    assert!(!evidence_b.matches_scene(&scene_a));

    let success_a = triangulate_primitive(&mut scene_a, target_a, PostProcessControl::default())
        .expect("the first triangle list should be unchanged");
    let success_b = triangulate_primitive(&mut scene_b, target_b, PostProcessControl::default())
        .expect("the second triangle list should be unchanged");

    assert_ne!(success_a.input_generation(), success_b.input_generation());
    assert!(evidence_a.matches_scene(&scene_a));
    assert!(evidence_b.matches_scene(&scene_b));
    assert!(success_a.matches_scene(&scene_a));
    assert!(success_b.matches_scene(&scene_b));
    assert!(!success_a.matches_scene(&scene_b));
    assert!(!success_b.matches_scene(&scene_a));
}

#[test]
fn public_direct_operation_types_preserve_thread_transfer_contracts() {
    fn assert_send<T: Send>() {}
    fn assert_send_sync<T: Send + Sync>() {}

    assert_send_sync::<baozi_postprocess::CounterClass>();
    assert_send_sync::<baozi_postprocess::LedgerCause<baozi_postprocess::StoreDimensionKey>>();
    assert_send_sync::<baozi_postprocess::SceneEditLimitUnit>();
    assert_send_sync::<baozi_postprocess::StorePreparationFailureClass>();
    assert_send_sync::<baozi_postprocess::StoreRuntimeError>();
    assert_send_sync::<PostProcessOperation>();
    assert_send_sync::<PostProcessCancellationToken>();
    assert_send_sync::<PostProcessControlCause>();
    assert_send_sync::<PostProcessReport>();
    assert_send_sync::<PostProcessResourceEvidence>();
    assert_send_sync::<PostProcessInvocationCause>();
    assert_send_sync::<baozi_postprocess::PostProcessInvocationFailure>();
    assert_send_sync::<PostProcessRunError>();
    assert_send_sync::<TriangulationCause>();
    assert_send_sync::<TriangulationFailure>();
    assert_send_sync::<TriangulationRemap>();
    assert_send_sync::<baozi_postprocess::NormalMode>();
    assert_send_sync::<baozi_postprocess::NormalOptions>();
    assert_send_sync::<baozi_postprocess::NormalCause>();
    assert_send_sync::<baozi_postprocess::NormalFailure>();
    assert_send_sync::<baozi_postprocess::NormalGenerationReport>();
    assert_send_sync::<baozi_postprocess::SpaceConversionOptions>();
    assert_send_sync::<baozi_postprocess::SpaceConversionCause>();
    assert_send_sync::<baozi_postprocess::SpaceConversionFailure>();
    assert_send_sync::<baozi_postprocess::SpaceConversionReport>();
    assert_send::<PostProcessControl>();
}

#[test]
#[allow(
    clippy::result_large_err,
    reason = "thread transfer preserves the actual inline invocation failure owner"
)]
fn direct_operation_and_detached_report_can_move_between_threads() {
    let (mut scene, evidence) = canonical_quad_import().into_parts();
    let target = primitive_id(&scene);
    let control = PostProcessControl::default();

    let (scene, report) = std::thread::spawn(move || {
        let report = triangulate_primitive(&mut scene, target, control);
        (scene, report)
    })
    .join()
    .expect("the direct-operation thread must not panic");
    let report = report.expect("the quad should triangulate on another thread");
    assert_eq!(report.disposition(), PostProcessRunDisposition::Changed);
    assert_eq!(report.resources().committed_scene_outputs(), 1);
    assert!(!evidence.matches_scene(&scene));
    let output_generation = scene.generation();
    drop(scene);
    drop(evidence);

    std::thread::spawn(move || {
        assert_eq!(
            report.operation(),
            PostProcessOperation::Triangulate { target }
        );
        assert_eq!(report.input_generation(), target.generation());
        assert_eq!(report.output_generation(), output_generation);
        let remap = report
            .triangulation_remap()
            .expect("the detached report must retain actual origins");
        assert_eq!(remap.input_target(), target);
        assert_eq!(remap.output_target().generation(), output_generation);
        assert_eq!(remap.source_corner_origins().len(), 6);
        assert_eq!(remap.source_face_triangle_offsets(), &[0, 2]);
        assert_eq!(report.resources().published_outcome_evidence_members(), 3);
        assert_eq!(report.resources().current_live_bytes(), 0);
        assert_eq!(report.resources().active_reservations(), 0);
    })
    .join()
    .expect("the detached-evidence thread must not panic");
}

#[test]
fn failure_source_chain_retains_the_direct_cause_and_terminal_evidence() {
    let (mut scene, evidence) = canonical_quad_import().into_parts();
    let target = primitive_id(&scene);
    let cancellation = PostProcessCancellationToken::new();
    cancellation.cancel();
    let failure = triangulate_primitive(
        &mut scene,
        target,
        PostProcessControl::default().with_cancellation(cancellation),
    )
    .expect_err("pre-cancelled triangulation must fail");

    assert!(evidence.matches_scene(&scene));
    let operation = Error::source(&failure)
        .and_then(|source| source.downcast_ref::<TriangulationFailure>())
        .expect("the invocation error must retain direct-operation evidence");
    let cause = Error::source(operation)
        .and_then(|source| source.downcast_ref::<TriangulationCause>())
        .expect("direct-operation evidence must retain the typed cause");
    assert!(matches!(
        cause,
        TriangulationCause::Control {
            cause: PostProcessControlCause::Cancelled {
                origin: PostProcessCancellationOrigin::Signal
            }
        }
    ));
    assert_no_scene_publication(
        operation
            .resources()
            .expect("ordinary cancellation must retain terminal evidence"),
    );
}

fn primitive_id(scene: &ValidatedScene) -> PrimitiveId {
    scene
        .meshes()
        .next()
        .expect("the fixture must contain a mesh")
        .primitives()
        .next()
        .expect("the fixture must contain a primitive")
        .id()
}

fn assert_no_scene_publication(resources: &PostProcessResourceEvidence) {
    assert_eq!(resources.current_live_bytes(), 0);
    assert_eq!(resources.active_reservations(), 0);
    assert_eq!(resources.committed_scene_outputs(), 0);
    assert_eq!(resources.published_outcome_evidence_members(), 0);
    assert!(resources.peak_administrative_bytes() >= resources.current_administrative_bytes());
}
