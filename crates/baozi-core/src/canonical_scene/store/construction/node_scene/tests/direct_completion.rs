use std::sync::atomic::{AtomicU64, Ordering};

use baozi_operation::__retained_store_integration::authority::{
    DirectStoreOperation, RetainedStoreSharePlan, StoreOutputPolicy,
};
use baozi_operation::{
    CancellationOrigin, ControlCause, DimensionPolicy, LedgerLimits, OperationControl,
    PhysicalStorageAccountFactory, ProgressDecision, ProgressEvent, StoreKeyDomain,
    StoreLedgerEvidence, StoreLedgerPlan, StorePreparationFailureClass, StoreTerminalCause,
};

use super::{profile_fixture, single_trs_batch, test_account, test_factory};
use crate::SceneValidationLimits;
use crate::canonical_scene::store::api::integration::{
    SceneCandidate, SceneConstruction, SceneConstructionRejection,
};
use crate::canonical_scene::store::construction::{
    GENERATION_EXHAUSTED_CODE, STORE_CATALOG, STORE_DIMENSION, STORE_PHASE, SceneConstructionOwner,
    SceneConstructionPhase, SceneConstructionUnit, final_progress,
};
use crate::canonical_scene::store::production::{
    AnimationAuthoringBatch, AppearanceAuthoringBatch, DeformationAuthoringBatch,
    GeometryAuthoringBatch, SceneAuthoringBatch, SpatialAuthoringBatch,
};
use crate::identity::SceneGenerationId;
use crate::scene_space::SceneSpace;

type SceneOperation =
    DirectStoreOperation<SceneConstructionOwner, SceneConstructionPhase, SceneConstructionUnit>;

fn operation(
    control: OperationControl<SceneConstructionPhase, SceneConstructionUnit>,
) -> (PhysicalStorageAccountFactory, SceneOperation) {
    let domain = StoreKeyDomain::try_new(STORE_CATALOG).unwrap();
    let phase = domain.try_admit_phase(STORE_PHASE).unwrap();
    let dimension = domain.try_admit_dimension(STORE_DIMENSION).unwrap();
    let limits = LedgerLimits::new(
        u64::MAX,
        [(
            dimension,
            DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, 1, u64::MAX),
        )],
    )
    .unwrap();
    let plan = StoreLedgerPlan::try_new(domain, limits, &[phase]).unwrap();
    let policy = StoreOutputPolicy {
        phase,
        work_dimension: dimension,
        scratch_dimension: dimension,
        retained_dimension: dimension,
        output_dimension: dimension,
        evidence_dimension: dimension,
        semantic_bytes_dimension: None,
    };
    let factory = test_factory();
    let account = test_account(&factory, 256);
    let operation = DirectStoreOperation::try_new(
        control,
        plan,
        account,
        RetainedStoreSharePlan::new(dimension, dimension),
        policy,
    )
    .unwrap();
    (factory, operation)
}

fn materialize(
    operation: &mut SceneOperation,
) -> Result<SceneCandidate, SceneConstructionRejection> {
    let spatial = SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]);
    let nodes = single_trs_batch();
    let appearance = AppearanceAuthoringBatch::empty();
    let geometry = GeometryAuthoringBatch::empty();
    let deformation = DeformationAuthoringBatch::empty();
    let animation = AnimationAuthoringBatch::empty();
    let profile = profile_fixture(spatial, nodes, appearance, geometry, deformation, animation);
    let construction = SceneConstruction::try_new(
        SceneAuthoringBatch::new(
            spatial,
            nodes,
            appearance,
            geometry,
            deformation,
            animation,
            profile.batch(),
        ),
        SceneValidationLimits::default(),
    )
    .unwrap();
    operation.with_output_execution(|execution| {
        construction.materialize(
            execution,
            SceneConstructionPhase::Validation,
            SceneConstructionUnit::WorkUnits,
        )
    })
}

fn assert_no_output(ledger: &StoreLedgerEvidence) {
    assert!(matches!(
        ledger.header().terminal_cause(),
        StoreTerminalCause::Failure(_)
    ));
    assert_eq!(ledger.header().active_reservations(), 0);
    assert_eq!(
        ledger
            .dimension_by_semantic(STORE_DIMENSION)
            .unwrap()
            .committed_canonical_output(),
        0,
    );
}

#[test]
fn direct_completion_keeps_actual_tables_sources_generation_and_snapshot_owners() {
    let generations = AtomicU64::new(0);
    let mut previous_generation = None;
    for drop_scene_first in [true, false] {
        let (factory, mut operation) = operation(OperationControl::default());
        let candidate = materialize(&mut operation).unwrap();
        let nodes = candidate.candidate.tables.nodes.as_ref().nodes.as_ptr();
        let completed = candidate
            .complete_direct_with_generation_source(operation, final_progress(), || {
                SceneGenerationId::reserve_from(&generations)
            })
            .unwrap();
        assert!(completed.control_cause.is_none());
        let scene = completed
            .scene
            .expect("healthy direct completion owns one Scene");
        let stored = scene.as_node_scene();
        assert_eq!(stored.read_nodes().nodes.as_ptr(), nodes);
        assert_eq!(stored.read_proof().generation(), Some(scene.generation()));
        assert!(stored.semantic_view().is_ok());
        assert_ne!(previous_generation, Some(scene.generation()));
        previous_generation = Some(scene.generation());
        assert!(!stored.lineage().account().snapshot().poisoned());
        assert_eq!(scene.source_identity_count(), 1);
        let source = scene.source_identities().next().unwrap();
        assert_eq!(source.format(), "org.baozi.fixture");
        assert_eq!(source.resource().identity(), "fixtures/node-scene/input");
        assert_eq!(source.generation(), scene.generation());
        let ledger = completed.ledger_evidence;
        assert_eq!(
            ledger.header().terminal_cause(),
            StoreTerminalCause::Success
        );
        assert_eq!(ledger.header().active_reservations(), 0);
        assert_eq!(
            ledger
                .dimension_by_semantic(STORE_DIMENSION)
                .unwrap()
                .committed_canonical_output(),
            1,
        );
        if drop_scene_first {
            drop(scene);
            assert_eq!(factory.snapshot().live_accounts(), 1);
            assert_eq!(
                ledger.header().terminal_cause(),
                StoreTerminalCause::Success
            );
            drop(ledger);
        } else {
            drop(ledger);
            assert_eq!(factory.snapshot().live_accounts(), 1);
            assert_eq!(scene.source_identity_count(), 1);
            drop(scene);
        }
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }
    assert_eq!(generations.load(Ordering::Relaxed), 2);
}

#[test]
fn direct_generation_exhaustion_returns_terminal_numbers_without_a_fallback() {
    let (factory, mut operation) = operation(OperationControl::default());
    let candidate = materialize(&mut operation).unwrap();
    let generations = AtomicU64::new(u64::MAX);
    let completed = candidate
        .complete_direct_with_generation_source(operation, final_progress(), || {
            SceneGenerationId::reserve_from(&generations)
        })
        .unwrap();
    assert!(completed.scene.is_none());
    assert!(completed.control_cause.is_none());
    assert_no_output(&completed.ledger_evidence);
    let StoreTerminalCause::Failure(cause) = completed.ledger_evidence.header().terminal_cause()
    else {
        unreachable!()
    };
    assert_eq!(cause.class(), StorePreparationFailureClass::Requested);
    assert_eq!(cause.code(), GENERATION_EXHAUSTED_CODE);
    let work = completed
        .ledger_evidence
        .dimension_by_semantic(STORE_DIMENSION)
        .unwrap();
    assert!(work.consumed() > 0);
    assert_eq!(work.attempted(), work.consumed());
    assert_eq!(generations.load(Ordering::Relaxed), u64::MAX);
    assert_eq!(factory.snapshot().live_accounts(), 1);
    drop(completed);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn direct_final_cancellation_precedes_generation_and_returns_typed_control() {
    let control = OperationControl::default().with_progress_observer(
        |event: ProgressEvent<SceneConstructionPhase, SceneConstructionUnit>| {
            if event.phase() == SceneConstructionPhase::Publication {
                ProgressDecision::Cancel
            } else {
                ProgressDecision::Continue
            }
        },
    );
    let (factory, mut operation) = operation(control);
    let candidate = materialize(&mut operation).unwrap();
    let completed = candidate
        .complete_direct_with_generation_source(operation, final_progress(), || {
            panic!("final cancellation must precede generation reservation")
        })
        .unwrap();
    assert!(completed.scene.is_none());
    assert_eq!(
        completed.control_cause,
        Some(ControlCause::Cancelled {
            origin: CancellationOrigin::Observer,
        }),
    );
    assert_no_output(&completed.ledger_evidence);
    drop(completed);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn direct_foreign_operation_rejects_the_candidate_before_generation() {
    let (local_factory, mut local) = operation(OperationControl::default());
    let (foreign_factory, foreign) = operation(OperationControl::default());
    let candidate = materialize(&mut local).unwrap();
    let completed = candidate
        .complete_direct_with_generation_source(foreign, final_progress(), || {
            panic!("a foreign operation must not reserve a Scene generation")
        })
        .unwrap();
    assert!(completed.scene.is_none());
    assert!(completed.control_cause.is_none());
    assert_no_output(&completed.ledger_evidence);
    assert!(!local.account().snapshot().poisoned());
    let local = local
        .finish_output::<(), ()>(None, Some(7), final_progress(), || {
            panic!("a rejected invocation has no generation to reserve")
        })
        .unwrap();
    assert_no_output(&local.ledger_evidence);
    drop((completed, local));
    assert_eq!(local_factory.snapshot().live_accounts(), 0);
    assert_eq!(foreign_factory.snapshot().live_accounts(), 0);
}

#[test]
fn direct_validate_cancellation_keeps_draft_built_and_original_control() {
    let control = OperationControl::default().with_progress_observer(
        |event: ProgressEvent<SceneConstructionPhase, SceneConstructionUnit>| {
            if event.phase() == SceneConstructionPhase::Validation {
                assert_eq!(event.completed(), 0);
                assert!(event.total().is_some_and(|total| total > 0));
                ProgressDecision::Cancel
            } else {
                ProgressDecision::Continue
            }
        },
    );
    let (factory, mut operation) = operation(control);
    let rejection = match materialize(&mut operation) {
        Ok(_) => panic!("Validate cancellation cannot produce a candidate"),
        Err(rejection) => rejection,
    };
    assert!(rejection.is_draft_built());
    assert!(!rejection.is_authoring_rejection());
    let completed = operation
        .finish_output::<(), ()>(
            None,
            Some(rejection.stable_code()),
            final_progress(),
            || panic!("an interrupted validator has no generation to reserve"),
        )
        .unwrap();
    assert_eq!(completed.control_cause.as_ref(), rejection.control_cause());
    assert!(matches!(
        completed.control_cause,
        Some(ControlCause::Cancelled {
            origin: CancellationOrigin::Observer,
        })
    ));
    assert_no_output(&completed.ledger_evidence);
    drop(completed);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}
