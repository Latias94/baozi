use std::sync::atomic::{AtomicU64, Ordering};

use baozi_operation::__retained_store_integration::authority::{
    DirectStoreOperation, RetainedStoreSharePlan, StoreExecutionPolicy,
};
use baozi_operation::{
    CancellationOrigin, ControlCause, DimensionPolicy, LedgerLimits, LedgerSnapshot,
    OperationControl, PhysicalStorageAccountFactory, ProgressDecision, ProgressEvent,
    StorePreparationFailureClass, StoreTerminalCause,
};

use super::{CancelOnSignalPoll, profile_fixture, single_trs_batch, test_account, test_factory};
use crate::__scene_integration::integration::{
    SceneCandidate, SceneConstruction, SceneConstructionRejection, SceneDirectCompletion,
};
use crate::SceneValidationLimits;
use crate::canonical_scene::store::construction::{
    GENERATION_EXHAUSTED_CODE, SceneConstructionOwner, SceneConstructionPhase,
    SceneConstructionUnit, final_progress,
};
use crate::canonical_scene::store::production::{
    AnimationAuthoringBatch, AppearanceAuthoringBatch, DeformationAuthoringBatch,
    GeometryAuthoringBatch, NodeAuthoringBatch, NodeAuthoringNode, NodeLocalId, Presence,
    SceneAuthoringBatch, SpatialAuthoringBatch,
};
use crate::entity::AuthoredTransform;
use crate::identity::SceneGenerationId;
use crate::scene_space::SceneSpace;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum LedgerPhase {
    Construction,
    OutcomeFinalization,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Dimension {
    Work,
    ScratchBytes,
    RetainedBytes,
}

type SceneOperation = DirectStoreOperation<
    SceneConstructionOwner,
    SceneConstructionPhase,
    SceneConstructionUnit,
    LedgerPhase,
    Dimension,
>;

fn operation(
    control: OperationControl<SceneConstructionPhase, SceneConstructionUnit>,
) -> (PhysicalStorageAccountFactory, SceneOperation) {
    let limits = LedgerLimits::new(
        u64::MAX,
        [
            Dimension::Work,
            Dimension::ScratchBytes,
            Dimension::RetainedBytes,
        ]
        .map(|dimension| {
            (
                dimension,
                DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, 0, u64::MAX),
            )
        }),
    )
    .unwrap();
    let policy = StoreExecutionPolicy {
        phase: LedgerPhase::Construction,
        work_dimension: Dimension::Work,
        scratch_dimension: Dimension::ScratchBytes,
        retained_dimension: Dimension::RetainedBytes,
        semantic_bytes_dimension: None,
    };
    let factory = test_factory();
    let account = test_account(&factory, 256);
    let operation = DirectStoreOperation::try_new(
        control,
        limits,
        &[LedgerPhase::Construction, LedgerPhase::OutcomeFinalization],
        account,
        RetainedStoreSharePlan::new(Dimension::Work, Dimension::Work),
        policy,
        LedgerPhase::OutcomeFinalization,
    )
    .unwrap();
    (factory, operation)
}

fn materialize(
    operation: &mut SceneOperation,
) -> Result<SceneCandidate, SceneConstructionRejection<LedgerPhase, Dimension>> {
    materialize_nodes(operation, single_trs_batch())
}

fn materialize_nodes(
    operation: &mut SceneOperation,
    nodes: NodeAuthoringBatch<'_>,
) -> Result<SceneCandidate, SceneConstructionRejection<LedgerPhase, Dimension>> {
    let spatial = SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]);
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

fn assert_failed_snapshot(
    snapshot: &LedgerSnapshot<LedgerPhase, Dimension>,
    terminal_cause: StoreTerminalCause,
) {
    assert!(matches!(terminal_cause, StoreTerminalCause::Failure(_)));
    assert_eq!(snapshot.active_reservations(), 0);
    assert_eq!(snapshot.current_live_bytes(), 0);
}

#[test]
fn direct_completion_keeps_actual_tables_sources_generation_and_snapshot_owners() {
    let generations = AtomicU64::new(0);
    let mut previous_generation = None;
    for drop_scene_first in [true, false] {
        let (factory, mut operation) = operation(OperationControl::default());
        let candidate = materialize(&mut operation).unwrap();
        let nodes = candidate.candidate.tables.nodes.as_ref().nodes.as_ptr();
        let completed: SceneDirectCompletion<LedgerPhase, Dimension> = candidate
            .complete_direct_with_generation_source(operation, final_progress(), || {
                SceneGenerationId::reserve_from(&generations)
            })
            .unwrap();
        assert!(completed.control_cause.is_none());
        let committed_scene_publications = u64::from(completed.scene.is_some());
        assert_eq!(committed_scene_publications, 1);
        assert_eq!(completed.terminal_cause, StoreTerminalCause::Success);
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
        let snapshot = completed.snapshot;
        assert_eq!(snapshot.as_ref().active_reservations(), 0);
        assert_eq!(snapshot.as_ref().current_live_bytes(), 0);
        assert!(
            snapshot
                .as_ref()
                .dimension(Dimension::RetainedBytes)
                .unwrap()
                .peak_live_bytes()
                > 0
        );
        if drop_scene_first {
            drop(scene);
            assert_eq!(factory.snapshot().live_accounts(), 1);
            assert!(
                snapshot
                    .as_ref()
                    .dimension(Dimension::Work)
                    .unwrap()
                    .consumed()
                    > 0
            );
            drop(snapshot);
        } else {
            drop(snapshot);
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
    assert_failed_snapshot(completed.snapshot.as_ref(), completed.terminal_cause);
    let StoreTerminalCause::Failure(cause) = completed.terminal_cause else {
        unreachable!()
    };
    assert_eq!(cause.class(), StorePreparationFailureClass::Requested);
    assert_eq!(cause.code(), GENERATION_EXHAUSTED_CODE);
    let work = completed
        .snapshot
        .as_ref()
        .dimension(Dimension::Work)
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
    assert_failed_snapshot(completed.snapshot.as_ref(), completed.terminal_cause);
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
    assert_failed_snapshot(completed.snapshot.as_ref(), completed.terminal_cause);
    assert!(!local.account().snapshot().poisoned());
    let local = local
        .finish_output::<(), ()>(None, Some(7), final_progress(), || {
            panic!("a rejected invocation has no generation to reserve")
        })
        .unwrap();
    assert!(local.output.is_none());
    assert_failed_snapshot(local.snapshot.as_ref(), local.terminal_cause);
    drop((completed, local));
    assert_eq!(local_factory.snapshot().live_accounts(), 0);
    assert_eq!(foreign_factory.snapshot().live_accounts(), 0);
}

#[test]
fn direct_validate_cancellation_keeps_draft_built_and_original_control() {
    for cancel_at_entry in [true, false] {
        let cancellation = CancelOnSignalPoll::new();
        let arm = cancellation.clone();
        let control = OperationControl::default()
            .with_cancellation(cancellation.clone())
            .with_progress_observer(
                move |event: ProgressEvent<SceneConstructionPhase, SceneConstructionUnit>| {
                    if event.phase() == SceneConstructionPhase::Validation {
                        assert_eq!(event.completed(), 0);
                        assert!(event.total().is_some_and(|total| total > 0));
                        if cancel_at_entry {
                            return ProgressDecision::Cancel;
                        }
                        // Allow scratch admission, then stop at an actual validation frontier.
                        arm.cancel_after_additional_polls(2);
                    }
                    ProgressDecision::Continue
                },
            );
        let (factory, mut operation) = operation(control);
        let nodes = vec![
            NodeAuthoringNode::new(
                Presence::Absent,
                AuthoredTransform::identity_trs(),
                Presence::Absent,
                Presence::Absent,
            );
            1024
        ];
        let roots: Vec<_> = (0..1024).map(NodeLocalId::new).collect();
        let rejection = match materialize_nodes(
            &mut operation,
            NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        ) {
            Ok(_) => panic!("Validate cancellation cannot produce a candidate"),
            Err(rejection) => rejection,
        };
        assert!(rejection.is_draft_built(), "{rejection:?}");
        assert!(!rejection.is_authoring_rejection());
        let origin = if cancel_at_entry {
            CancellationOrigin::Observer
        } else {
            CancellationOrigin::Signal
        };
        assert!(matches!(
            rejection.runtime_error(),
            Some(baozi_operation::StoreRuntimeError::Control(ControlCause::Cancelled {
                origin: actual,
            })) if *actual == origin
        ));
        let completed = operation
            .finish_output::<(), ()>(
                None,
                Some(rejection.stable_code()),
                final_progress(),
                || panic!("an interrupted validator has no generation to reserve"),
            )
            .unwrap();
        assert!(completed.output.is_none());
        assert_eq!(completed.control_cause.as_ref(), rejection.control_cause());
        assert_eq!(
            completed.control_cause,
            Some(ControlCause::Cancelled { origin }),
        );
        assert_failed_snapshot(completed.snapshot.as_ref(), completed.terminal_cause);
        drop(completed);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }
}

#[test]
fn late_profile_rejection_releases_geometry_built_before_deformation() {
    use crate::attribute::{AttributeDomain, AttributeSemantic};
    use crate::canonical_scene::store::production::{
        AuthoringRange, GeometryAttributeAuthoring, GeometryLogicalMeshAuthoring,
        GeometryMeshInstanceAuthoring, GeometryPrimitiveAuthoring, GeometryTopologyAuthoring,
        LineageAuthoringBatch, LogicalMeshLocalId, LogicalMorphAuthoring,
        MeshInstanceDeformationAuthoring, MetadataAuthoringBatch, PrimitiveDeformationAuthoring,
        ProfileAuthoringBatch,
    };
    let (factory, mut operation) = operation(OperationControl::default());
    let physical_before = operation.account().snapshot();
    let nodes = single_trs_batch();
    let attributes = [GeometryAttributeAuthoring::f32(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        &[1.0, 2.0, 3.0],
        Presence::Absent,
    )];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let instances = [GeometryMeshInstanceAuthoring::new(
        NodeLocalId::new(0),
        LogicalMeshLocalId::new(0),
    )];
    let morphs = [LogicalMorphAuthoring::new(AuthoringRange::new(0, 0), &[])];
    let deformations = [PrimitiveDeformationAuthoring::new(Presence::Absent, &[])];
    let instance_deformations = [MeshInstanceDeformationAuthoring::new(
        Presence::Absent,
        Presence::Absent,
    )];
    let input = SceneAuthoringBatch::new(
        SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]),
        nodes,
        AppearanceAuthoringBatch::empty(),
        GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &instances),
        DeformationAuthoringBatch::new(&[], &[], &morphs, &deformations, &instance_deformations),
        AnimationAuthoringBatch::empty(),
        ProfileAuthoringBatch::new(
            LineageAuthoringBatch::new(&[], &[], &[], &[]),
            MetadataAuthoringBatch::empty(),
        ),
    );
    let construction = SceneConstruction::try_new(input, SceneValidationLimits::default()).unwrap();
    let rejection = operation
        .with_output_execution(|execution| {
            construction.materialize(
                execution,
                SceneConstructionPhase::Validation,
                SceneConstructionUnit::WorkUnits,
            )
        })
        .err()
        .expect("missing profile coverage must reject after actual geometry construction");
    assert!(matches!(
        rejection.scene_validation_error(),
        Some(crate::SceneValidationError::MissingOwnerProvenance {
            owner: crate::SceneProfileOwner::Scene,
        })
    ));
    assert!(rejection.is_draft_built());
    assert_eq!(
        operation.account().snapshot().live_retained_bytes(),
        physical_before.live_retained_bytes()
    );
    assert_eq!(
        operation.account().snapshot().live_retained_allocations(),
        physical_before.live_retained_allocations()
    );
    let finished = operation
        .finish_output::<(), ()>(
            None,
            Some(rejection.stable_code()),
            final_progress(),
            || panic!("late profile rejection cannot reserve a generation"),
        )
        .unwrap();
    assert!(finished.output.is_none());
    assert!(
        finished
            .snapshot
            .as_ref()
            .dimension(Dimension::RetainedBytes)
            .unwrap()
            .peak_live_bytes()
            > 0
    );
    assert_failed_snapshot(finished.snapshot.as_ref(), finished.terminal_cause);
    drop(finished);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn direct_appearance_relation_failure_preserves_coordinate_and_draft_owners() {
    use crate::canonical_scene::store::production::{
        ImageLocalId, SamplerLocalId, TextureAuthoring,
    };

    let validation_events = std::sync::Arc::new(AtomicU64::new(0));
    let observed = validation_events.clone();
    let control = OperationControl::default().with_progress_observer(
        move |event: ProgressEvent<SceneConstructionPhase, SceneConstructionUnit>| {
            if event.phase() == SceneConstructionPhase::Validation {
                observed.fetch_add(1, Ordering::Relaxed);
            }
            ProgressDecision::Continue
        },
    );
    let (factory, mut operation) = operation(control);
    let physical_before = operation.account().snapshot();
    let spatial = SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]);
    let nodes = single_trs_batch();
    let textures = [TextureAuthoring::new(
        ImageLocalId::new(7),
        SamplerLocalId::new(0),
    )];
    let appearance = AppearanceAuthoringBatch::new(&[], &[], &textures, &[], &[]);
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
    let rejection = operation
        .with_output_execution(|execution| {
            construction.materialize(
                execution,
                SceneConstructionPhase::Validation,
                SceneConstructionUnit::WorkUnits,
            )
        })
        .err()
        .expect("actual texture relation must reject the original image target");
    assert_eq!(validation_events.load(Ordering::Relaxed), 1);
    assert!(rejection.is_draft_built());
    assert!(rejection.is_authoring_rejection());
    assert!(matches!(
        rejection.scene_validation_error(),
        Some(crate::SceneValidationError::TextureImageOutOfRange {
            texture: 0,
            image: 7,
            image_count: 0,
        })
    ));
    assert_eq!(
        operation.account().snapshot().live_retained_bytes(),
        physical_before.live_retained_bytes()
    );
    assert_eq!(
        operation.account().snapshot().live_retained_allocations(),
        physical_before.live_retained_allocations()
    );
    let finished = operation
        .finish_output::<(), ()>(
            None,
            Some(rejection.stable_code()),
            final_progress(),
            || panic!("a rejected texture cannot reserve a generation"),
        )
        .unwrap();
    assert!(finished.output.is_none());
    assert_failed_snapshot(finished.snapshot.as_ref(), finished.terminal_cause);
    drop(finished);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}
