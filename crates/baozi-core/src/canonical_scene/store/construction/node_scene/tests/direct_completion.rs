use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use baozi_operation::__retained_store_integration::authority::{
    DirectStoreOperation, StoreExecutionPolicy,
};
use baozi_operation::{
    CancellationOrigin, ControlCause, DimensionPolicy, LedgerLimits, LedgerSnapshot,
    MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS, OperationControl, PhysicalStorageAccountFactory,
    ProgressDecision, ProgressEvent, StorePreparationFailureClass, StoreRuntimeError,
    StoreTerminalCause,
};

use super::super::materialization::build_scene_tables;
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
enum Dimension {
    Work,
    ScratchBytes,
    RetainedBytes,
}

type SceneOperation = DirectStoreOperation<
    SceneConstructionOwner,
    SceneConstructionPhase,
    SceneConstructionUnit,
    Dimension,
>;

fn execution_plan() -> (LedgerLimits<Dimension>, StoreExecutionPolicy) {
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
                DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, u64::MAX),
            )
        })
        .into_iter(),
    )
    .unwrap();
    let policy = StoreExecutionPolicy {
        work_dimension: Dimension::Work as usize,
        scratch_dimension: Dimension::ScratchBytes as usize,
        retained_dimension: Dimension::RetainedBytes as usize,
        semantic_bytes_dimension: None,
    };
    (limits, policy)
}

fn operation(
    control: OperationControl<SceneConstructionPhase, SceneConstructionUnit>,
) -> (PhysicalStorageAccountFactory, SceneOperation) {
    let (limits, policy) = execution_plan();
    let factory = test_factory();
    let account = test_account(&factory, 256);
    let operation = DirectStoreOperation::try_new(control, limits, account, policy).unwrap();
    (factory, operation)
}

fn derived_operation(scene: &crate::ValidatedScene) -> SceneOperation {
    let (limits, policy) = execution_plan();
    SceneOperation::try_new_derived(
        OperationControl::default(),
        limits,
        scene.as_node_scene().lineage(),
        policy,
    )
    .unwrap()
}

fn materialize(
    operation: &mut SceneOperation,
) -> Result<SceneCandidate, SceneConstructionRejection<Dimension>> {
    materialize_nodes(operation, single_trs_batch())
}

fn materialize_nodes(
    operation: &mut SceneOperation,
    nodes: NodeAuthoringBatch<'_>,
) -> Result<SceneCandidate, SceneConstructionRejection<Dimension>> {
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

fn with_skinned_points<R>(
    vertex_count: usize,
    test: impl FnOnce(SceneAuthoringBatch<'_>) -> R,
) -> R {
    use crate::attribute::{AttributeDomain, AttributeSemantic};
    use crate::canonical_scene::store::production::{
        AuthoringRange, GeometryAttributeAuthoring, GeometryLogicalMeshAuthoring,
        GeometryMeshInstanceAuthoring, GeometryPrimitiveAuthoring, GeometryTopologyAuthoring,
        InfluenceAuthoring, InfluenceRowsAuthoring, LogicalMeshLocalId, LogicalMorphAuthoring,
        MeshInstanceDeformationAuthoring, PrimitiveDeformationAuthoring, SkinAuthoring,
        SkinLocalId,
    };
    use crate::deform::SkinMatrixSpaces;
    use crate::math::Mat4;

    let spatial = SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]);
    let nodes = single_trs_batch();
    let appearance = AppearanceAuthoringBatch::empty();
    let positions = vec![0.0; vertex_count * 3];
    let attributes = [GeometryAttributeAuthoring::f32(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        &positions,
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
    let geometry = GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &instances);
    let joints = [NodeLocalId::new(0)];
    let inverse_bind_matrices = [Mat4::IDENTITY];
    let skins = [SkinAuthoring::new(
        Presence::Absent,
        &joints,
        &inverse_bind_matrices,
        Presence::Present(NodeLocalId::new(0)),
        SkinMatrixSpaces::canonical(),
    )];
    let offsets: Vec<_> = (0..=vertex_count)
        .map(|offset| u32::try_from(offset).expect("test influence offset"))
        .collect();
    let influences = vec![InfluenceAuthoring::new(0, 1.0, 0); vertex_count];
    let logical_morphs = [LogicalMorphAuthoring::new(AuthoringRange::new(0, 0), &[])];
    let deformations = [PrimitiveDeformationAuthoring::new(
        Presence::Present(InfluenceRowsAuthoring::new(&offsets, &influences)),
        &[],
    )];
    let instance_deformations = [MeshInstanceDeformationAuthoring::new(
        Presence::Present(SkinLocalId::new(0)),
        Presence::Absent,
    )];
    let deformation = DeformationAuthoringBatch::new(
        &skins,
        &[],
        &logical_morphs,
        &deformations,
        &instance_deformations,
    );
    let animation = AnimationAuthoringBatch::empty();
    let profile = profile_fixture(spatial, nodes, appearance, geometry, deformation, animation);
    test(SceneAuthoringBatch::new(
        spatial,
        nodes,
        appearance,
        geometry,
        deformation,
        animation,
        profile.batch(),
    ))
}

fn assert_failed_snapshot(snapshot: &LedgerSnapshot, terminal_cause: StoreTerminalCause) {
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
        let completed: SceneDirectCompletion = candidate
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
        assert!(stored.semantic_view().is_ok());
        assert_ne!(previous_generation, Some(scene.generation()));
        previous_generation = Some(scene.generation());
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
                .dimension(Dimension::RetainedBytes as usize)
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
                    .dimension(Dimension::Work as usize)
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
fn direct_generation_callback_panic_keeps_original_payload_and_burns_generation() {
    #[derive(Debug)]
    struct GenerationFault(u32);

    let generations = AtomicU64::new(0);
    let (factory, mut source_operation) = operation(OperationControl::default());
    let source = materialize(&mut source_operation)
        .unwrap()
        .complete_direct_with_generation_source(source_operation, final_progress(), || {
            SceneGenerationId::reserve_from(&generations)
        })
        .unwrap();
    let scene = source.scene.unwrap();
    drop(source.snapshot);
    let source_generation = scene.generation();
    let baseline = scene.as_node_scene().account().snapshot();
    let mut derived = derived_operation(&scene);
    let candidate = materialize(&mut derived).unwrap();
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        candidate.complete_direct_with_generation_source(derived, final_progress(), || {
            let _reserved = SceneGenerationId::reserve_from(&generations).unwrap();
            std::panic::panic_any(GenerationFault(0x5343_1201));
        })
    }));
    let payload = match panic {
        Err(payload) => payload,
        Ok(_) => panic!("a generation callback panic must propagate without a completed Scene"),
    };
    assert_eq!(
        payload.downcast_ref::<GenerationFault>().unwrap().0,
        0x5343_1201
    );
    assert_eq!(generations.load(Ordering::Relaxed), 2);
    let next = SceneGenerationId::reserve_from(&generations).unwrap();
    assert!(next.id() > scene.generation());
    assert_eq!(generations.load(Ordering::Relaxed), 3);
    assert_eq!(scene.generation(), source_generation);
    assert_eq!(scene.nodes().len(), 1);
    let after = scene.as_node_scene().account().snapshot();
    assert_eq!(after.live_retained_bytes(), baseline.live_retained_bytes());
    assert_eq!(
        after.live_retained_allocations(),
        baseline.live_retained_allocations()
    );
    let mut sibling = derived_operation(&scene);
    let completed = materialize(&mut sibling)
        .unwrap()
        .complete_direct_with_generation_source(sibling, final_progress(), || {
            SceneGenerationId::reserve_from(&generations)
        })
        .unwrap();
    assert_eq!(completed.terminal_cause, StoreTerminalCause::Success);
    assert!(completed.control_cause.is_none());
    let output = completed.scene.as_ref().unwrap();
    assert!(output.generation() > next.id());
    assert!(
        scene
            .as_node_scene()
            .account()
            .is_same_account(output.as_node_scene().account())
    );
    assert_eq!(generations.load(Ordering::Relaxed), 4);
    drop(completed);
    let after = scene.as_node_scene().account().snapshot();
    assert_eq!(after.live_retained_bytes(), baseline.live_retained_bytes());
    assert_eq!(
        after.live_retained_allocations(),
        baseline.live_retained_allocations()
    );
    drop(scene);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn direct_generation_exhaustion_returns_terminal_numbers_without_a_fallback() {
    let source_generations = AtomicU64::new(0);
    let (factory, mut source_operation) = operation(OperationControl::default());
    let source = materialize(&mut source_operation)
        .unwrap()
        .complete_direct_with_generation_source(source_operation, final_progress(), || {
            SceneGenerationId::reserve_from(&source_generations)
        })
        .unwrap();
    let scene = source.scene.unwrap();
    drop(source.snapshot);
    let source_generation = scene.generation();
    let baseline = scene.as_node_scene().account().snapshot();
    let mut operation = derived_operation(&scene);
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
        .dimension(Dimension::Work as usize)
        .unwrap();
    assert!(work.consumed() > 0);
    assert_eq!(work.attempted(), work.consumed());
    assert_eq!(generations.load(Ordering::Relaxed), u64::MAX);
    assert_eq!(factory.snapshot().live_accounts(), 1);
    drop(completed);
    assert_eq!(scene.generation(), source_generation);
    assert_eq!(scene.nodes().len(), 1);
    let after = scene.as_node_scene().account().snapshot();
    assert_eq!(after.live_retained_bytes(), baseline.live_retained_bytes());
    assert_eq!(
        after.live_retained_allocations(),
        baseline.live_retained_allocations()
    );
    let mut sibling = derived_operation(&scene);
    let completed = materialize(&mut sibling)
        .unwrap()
        .complete_direct_with_generation_source(sibling, final_progress(), || {
            SceneGenerationId::reserve_from(&source_generations)
        })
        .unwrap();
    assert_eq!(completed.terminal_cause, StoreTerminalCause::Success);
    assert!(completed.control_cause.is_none());
    let output = completed.scene.as_ref().unwrap();
    assert!(output.generation() > source_generation);
    assert!(
        scene
            .as_node_scene()
            .account()
            .is_same_account(output.as_node_scene().account())
    );
    assert_eq!(source_generations.load(Ordering::Relaxed), 2);
    assert_eq!(generations.load(Ordering::Relaxed), u64::MAX);
    drop(completed);
    drop(scene);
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
                        assert_eq!(event.total(), None);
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
fn invalid_direct_origin_releases_previously_built_geometry() {
    use crate::attribute::{AttributeDomain, AttributeSemantic};
    use crate::canonical_scene::store::production::{
        AuthoringRange, GeometryAttributeAuthoring, GeometryLogicalMeshAuthoring,
        GeometryMeshInstanceAuthoring, GeometryPrimitiveAuthoring, GeometryTopologyAuthoring,
        LogicalMeshLocalId, LogicalMorphAuthoring, MeshInstanceDeformationAuthoring,
        MetadataAuthoringBatch, PrimitiveDeformationAuthoring, ProfileAuthoringBatch,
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
    let invalid_origins = [
        crate::canonical_scene::store::production::SourceOriginAuthoring::new(
            crate::canonical_scene::store::production::ProfileOwner::Scene,
            crate::canonical_scene::store::production::SourceIdentityLocalId::new(0),
        ),
    ];
    let input = SceneAuthoringBatch::new(
        SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]),
        nodes,
        AppearanceAuthoringBatch::empty(),
        GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &instances),
        DeformationAuthoringBatch::new(&[], &[], &morphs, &deformations, &instance_deformations),
        AnimationAuthoringBatch::empty(),
        ProfileAuthoringBatch::new(&[], &[], MetadataAuthoringBatch::empty())
            .with_source_origins(&invalid_origins),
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
        .expect("an invalid supplied origin must reject after actual geometry construction");
    assert!(matches!(
        rejection.scene_validation_error(),
        Some(crate::SceneValidationError::SourceOriginOutOfRange {
            owner: crate::SceneProfileOwner::Scene,
            source_index: 0,
            source_count: 0,
        })
    ));
    assert!(rejection.is_authoring_rejection());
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
            .dimension(Dimension::RetainedBytes as usize)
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

#[test]
fn direct_core_work_limit_includes_construction_sizing_initialization_and_relations() {
    use super::super::SceneEvidenceCounts;
    use super::super::scratch::{initialization_work, relation_scratch_capacities};
    use crate::canonical_scene::store::typed_storage::{
        animation::validation::relation_work as animation_relation_work,
        appearance::relations::appearance_relation_work,
        geometry::relations::geometry_relation_work, profile::relations::profile_relation_work,
        spatial::relations::spatial_relation_work,
    };
    use crate::{SceneValidationDomain, SceneValidationError, SceneValidationLimit};

    with_skinned_points(1, |input| {
        let limits = SceneValidationLimits::default();
        let (baseline_factory, mut baseline) = operation(OperationControl::default());
        let (construction_work, sizing_work, scene_work) = baseline
            .with_output_execution(|execution| {
                let (tables, construction_work) = build_scene_tables(input, limits, execution)?;
                execution
                    .report_progress(
                        SceneConstructionPhase::Validation,
                        SceneConstructionUnit::WorkUnits,
                        0,
                        None,
                    )
                    .map_err(StoreRuntimeError::from)?;
                let deformation = tables
                    .deformation
                    .as_ref()
                    .relation_requirements(execution, u64::MAX)
                    .map_err(StoreRuntimeError::from)?
                    .expect("the actual skinned point must have valid sizing requirements");
                assert!(deformation.sizing_work > 0);
                let capacities = relation_scratch_capacities(&tables, deformation).unwrap();
                let initialization = initialization_work(&capacities).unwrap();
                assert!(initialization > 0);

                let owners = SceneEvidenceCounts::from_tables(&tables)
                    .and_then(SceneEvidenceCounts::profile_owner_layout)
                    .unwrap();
                // Derive the boundary from actual domain helpers, independently of admission.
                let relations = [
                    spatial_relation_work(tables.nodes.as_ref(), tables.spatial.as_ref()).unwrap(),
                    appearance_relation_work(tables.appearance.rows.as_ref()).unwrap(),
                    geometry_relation_work(tables.geometry.as_ref()).unwrap(),
                    deformation.relation_work(),
                    animation_relation_work(
                        tables.animation.as_ref().clips.len(),
                        tables.animation.as_ref().channels.len(),
                    )
                    .unwrap(),
                    profile_relation_work(&tables.profile, owners).unwrap(),
                ]
                .into_iter()
                .sum::<u64>();
                assert!(relations > 0);
                let scene_work =
                    construction_work + deformation.sizing_work + initialization + relations;
                Ok::<_, SceneConstructionRejection<Dimension>>((
                    construction_work,
                    deformation.sizing_work,
                    scene_work,
                ))
            })
            .unwrap();
        drop(baseline);
        assert_eq!(baseline_factory.snapshot().live_accounts(), 0);
        assert!(construction_work + sizing_work < scene_work - 1);

        for short_by in [0, 1] {
            let generations = AtomicU64::new(0);
            // The operation helper leaves its work cap at u64::MAX; only Core can deny this.
            let (factory, mut operation) = operation(OperationControl::default());
            let physical_before = operation.account().snapshot();
            let maximum = scene_work - short_by;
            assert!(construction_work < maximum);
            let construction =
                SceneConstruction::try_new(input, limits.with_max_work(maximum)).unwrap();
            let result = operation.with_output_execution(|execution| {
                construction.materialize(
                    execution,
                    SceneConstructionPhase::Validation,
                    SceneConstructionUnit::WorkUnits,
                )
            });
            if short_by == 0 {
                let completed = result
                    .expect("the exact cumulative Core work limit must produce a candidate")
                    .complete_direct_with_generation_source(operation, final_progress(), || {
                        SceneGenerationId::reserve_from(&generations)
                    })
                    .unwrap();
                assert!(completed.scene.is_some());
                assert!(completed.control_cause.is_none());
                assert_eq!(completed.terminal_cause, StoreTerminalCause::Success);
                assert_eq!(generations.load(Ordering::Relaxed), 1);
                drop(completed);
            } else {
                let rejection = result
                    .err()
                    .expect("one missing Core work unit must reject the built draft");
                assert!(rejection.is_draft_built(), "{rejection:?}");
                assert!(rejection.runtime_error().is_none());
                assert!(matches!(
                    rejection.scene_validation_error(),
                    Some(SceneValidationError::LimitExceeded {
                        domain: SceneValidationDomain::Scene,
                        limit: SceneValidationLimit::Work,
                        actual,
                        maximum: rejected_maximum,
                    }) if actual == scene_work && rejected_maximum == maximum
                ));
                assert_eq!(
                    operation.account().snapshot().live_retained_bytes(),
                    physical_before.live_retained_bytes()
                );
                assert_eq!(
                    operation.account().snapshot().live_retained_allocations(),
                    physical_before.live_retained_allocations()
                );
                let completed = operation
                    .finish_output::<(), SceneGenerationId>(
                        None,
                        Some(rejection.stable_code()),
                        final_progress(),
                        || {
                            SceneGenerationId::reserve_from(&generations)
                                .map(|generation| generation.into_id())
                                .map_err(|_| GENERATION_EXHAUSTED_CODE)
                        },
                    )
                    .unwrap();
                assert!(completed.output.is_none());
                assert!(completed.control_cause.is_none());
                assert_eq!(generations.load(Ordering::Relaxed), 0);
                assert_failed_snapshot(completed.snapshot.as_ref(), completed.terminal_cause);
                drop(completed);
            }
            assert_eq!(factory.snapshot().live_accounts(), 0);
        }
    });
}

#[test]
fn direct_validate_entry_precedes_actual_deformation_sizing_and_preserves_cancellation() {
    let vertex_count = 4 * MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS;
    with_skinned_points(vertex_count, |input| {
        let limits = SceneValidationLimits::default();
        let (baseline_factory, mut baseline) = operation(OperationControl::default());
        let (construction_consumed, sizing_work) = baseline
            .with_output_execution(|execution| {
                let (tables, _) = build_scene_tables(input, limits, execution)?;
                let construction_consumed = execution.consumed_work()?;
                execution
                    .report_progress(
                        SceneConstructionPhase::Validation,
                        SceneConstructionUnit::WorkUnits,
                        0,
                        None,
                    )
                    .map_err(StoreRuntimeError::from)?;
                assert_eq!(execution.consumed_work()?, construction_consumed);
                let actual = tables.deformation.as_ref();
                assert_eq!(actual.influence_vertex_offsets.len(), vertex_count + 1);
                assert_eq!(actual.influence_joints.len(), vertex_count);
                let requirements = actual
                    .relation_requirements(execution, u64::MAX)
                    .map_err(StoreRuntimeError::from)?
                    .expect("the actual CSR groups must have valid sizing requirements");
                assert!(requirements.sizing_work > vertex_count as u64);
                assert_eq!(
                    execution.consumed_work()? - construction_consumed,
                    requirements.sizing_work
                );
                Ok::<_, SceneConstructionRejection<Dimension>>((
                    construction_consumed,
                    requirements.sizing_work,
                ))
            })
            .unwrap();
        drop(baseline);
        assert_eq!(baseline_factory.snapshot().live_accounts(), 0);

        for cancel_at_entry in [true, false] {
            let cancellation = CancelOnSignalPoll::new();
            let arm = cancellation.clone();
            let validation_entries = Arc::new(AtomicU64::new(0));
            let observed = validation_entries.clone();
            let control = OperationControl::default()
                .with_cancellation(cancellation)
                .with_progress_observer(
                    move |event: ProgressEvent<SceneConstructionPhase, SceneConstructionUnit>| {
                        if event.phase() == SceneConstructionPhase::Validation {
                            assert_eq!(observed.fetch_add(1, Ordering::Relaxed), 0);
                            assert_eq!(event.unit(), SceneConstructionUnit::WorkUnits);
                            assert_eq!(event.completed(), 0);
                            assert_eq!(event.total(), None);
                            if cancel_at_entry {
                                return ProgressDecision::Cancel;
                            }
                            // Both subsequent polls occur while visiting actual CSR groups.
                            arm.cancel_after_additional_polls(2);
                        }
                        ProgressDecision::Continue
                    },
                );
            let (factory, mut operation) = operation(control);
            let physical_before = operation.account().snapshot();
            let generations = AtomicU64::new(0);
            let construction = SceneConstruction::try_new(input, limits).unwrap();
            let mut consumed_at_rejection = None;
            let rejection = operation
                .with_output_execution(|execution| {
                    let result = construction.materialize(
                        execution,
                        SceneConstructionPhase::Validation,
                        SceneConstructionUnit::WorkUnits,
                    );
                    consumed_at_rejection = Some(execution.consumed_work().unwrap());
                    result
                })
                .err()
                .expect("Validate cancellation must reject the actual deformation draft");
            assert_eq!(validation_entries.load(Ordering::Relaxed), 1);
            let sizing_consumed = consumed_at_rejection
                .expect("the original output execution must observe the rejection")
                .checked_sub(construction_consumed)
                .expect("construction must finish before Validate entry");
            let origin = if cancel_at_entry {
                assert_eq!(sizing_consumed, 0, "Validate entry must precede all sizing");
                CancellationOrigin::Observer
            } else {
                // The two descriptor visits are complete, but the CSR sizing pass is not.
                assert!(sizing_consumed > 2);
                assert!(sizing_consumed < sizing_work);
                CancellationOrigin::Signal
            };
            assert!(rejection.is_draft_built(), "{rejection:?}");
            assert!(!rejection.is_authoring_rejection());
            assert!(rejection.scene_validation_error().is_none());
            let runtime: &StoreRuntimeError<Dimension> = rejection
                .runtime_error()
                .expect("cancellation must preserve the original typed runtime error");
            assert!(matches!(
                runtime,
                StoreRuntimeError::Control(ControlCause::Cancelled { origin: actual })
                    if *actual == origin
            ));
            assert_eq!(
                operation.account().snapshot().live_retained_bytes(),
                physical_before.live_retained_bytes()
            );
            assert_eq!(
                operation.account().snapshot().live_retained_allocations(),
                physical_before.live_retained_allocations()
            );
            let completed = operation
                .finish_output::<(), SceneGenerationId>(
                    None,
                    Some(rejection.stable_code()),
                    final_progress(),
                    || {
                        SceneGenerationId::reserve_from(&generations)
                            .map(|generation| generation.into_id())
                            .map_err(|_| GENERATION_EXHAUSTED_CODE)
                    },
                )
                .unwrap();
            assert!(completed.output.is_none());
            assert_eq!(completed.control_cause.as_ref(), rejection.control_cause());
            assert_eq!(
                completed.control_cause,
                Some(ControlCause::Cancelled { origin })
            );
            assert_eq!(generations.load(Ordering::Relaxed), 0);
            assert_failed_snapshot(completed.snapshot.as_ref(), completed.terminal_cause);
            drop(completed);
            assert_eq!(factory.snapshot().live_accounts(), 0);
        }
    });
}

#[test]
fn direct_known_work_lower_bound_rejects_before_any_deformation_sizing_action() {
    use crate::{SceneValidationDomain, SceneValidationError, SceneValidationLimit};

    let vertex_count = 4 * MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS;
    with_skinned_points(vertex_count, |input| {
        let limits = SceneValidationLimits::default();
        let (baseline_factory, mut baseline) = operation(OperationControl::default());
        let (construction_work, construction_consumed) = baseline
            .with_output_execution(|execution| {
                let (tables, construction_work) = build_scene_tables(input, limits, execution)?;
                let construction_consumed = execution.consumed_work()?;
                let actual = tables.deformation.as_ref();
                assert_eq!(actual.logical_morphs.len(), 1);
                assert_eq!(actual.primitives.len(), 1);
                assert_eq!(actual.influence_vertex_offsets.len(), vertex_count + 1);
                Ok::<_, SceneConstructionRejection<Dimension>>((
                    construction_work,
                    construction_consumed,
                ))
            })
            .unwrap();
        drop(baseline);
        assert_eq!(baseline_factory.snapshot().live_accounts(), 0);

        let validation_entries = Arc::new(AtomicU64::new(0));
        let observed = validation_entries.clone();
        let control = OperationControl::default().with_progress_observer(
            move |event: ProgressEvent<SceneConstructionPhase, SceneConstructionUnit>| {
                if event.phase() == SceneConstructionPhase::Validation {
                    assert_eq!(observed.fetch_add(1, Ordering::Relaxed), 0);
                    assert_eq!(event.unit(), SceneConstructionUnit::WorkUnits);
                    assert_eq!(event.completed(), 0);
                    assert_eq!(event.total(), None);
                }
                ProgressDecision::Continue
            },
        );
        let (factory, mut operation) = operation(control);
        let physical_before = operation.account().snapshot();
        let generations = AtomicU64::new(0);
        // Two units would admit the descriptor prefix if the known lower bound were ignored.
        let maximum = construction_work + 2;
        assert!(construction_work < maximum);
        let construction =
            SceneConstruction::try_new(input, limits.with_max_work(maximum)).unwrap();
        let mut consumed_at_rejection = None;
        let rejection = operation
            .with_output_execution(|execution| {
                let result = construction.materialize(
                    execution,
                    SceneConstructionPhase::Validation,
                    SceneConstructionUnit::WorkUnits,
                );
                consumed_at_rejection = Some(execution.consumed_work().unwrap());
                result
            })
            .err()
            .expect("known relation work must reject before any actual sizing action");
        assert_eq!(validation_entries.load(Ordering::Relaxed), 1);
        assert_eq!(consumed_at_rejection, Some(construction_consumed));
        assert!(rejection.is_draft_built(), "{rejection:?}");
        assert!(rejection.runtime_error().is_none());
        assert!(matches!(
            rejection.scene_validation_error(),
            Some(SceneValidationError::LimitExceeded {
                domain: SceneValidationDomain::Scene,
                limit: SceneValidationLimit::Work,
                actual,
                maximum: rejected_maximum,
            }) if actual > maximum && rejected_maximum == maximum
        ));
        assert_eq!(
            operation.account().snapshot().live_retained_bytes(),
            physical_before.live_retained_bytes()
        );
        assert_eq!(
            operation.account().snapshot().live_retained_allocations(),
            physical_before.live_retained_allocations()
        );
        let completed = operation
            .finish_output::<(), SceneGenerationId>(
                None,
                Some(rejection.stable_code()),
                final_progress(),
                || {
                    SceneGenerationId::reserve_from(&generations)
                        .map(|generation| generation.into_id())
                        .map_err(|_| GENERATION_EXHAUSTED_CODE)
                },
            )
            .unwrap();
        assert!(completed.output.is_none());
        assert!(completed.control_cause.is_none());
        assert_eq!(generations.load(Ordering::Relaxed), 0);
        assert_failed_snapshot(completed.snapshot.as_ref(), completed.terminal_cause);
        drop(completed);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    });
}
