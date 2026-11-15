use std::cell::{Cell, RefCell};
use std::convert::Infallible;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use baozi_operation::__retained_store_integration::authority::{
    DirectStoreOperation, StoreExecutionPolicy, StoreOutputExecution,
};
use baozi_operation::{
    CancellationOrigin, ControlCause, DimensionPolicy, LedgerLimits, LedgerSnapshot,
    MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS, OperationControl, ProgressDecision, ProgressEvent,
    StorePreparationFailureClass, StoreRuntimeError, StoreTerminalCause,
};

use super::{CancelOnSignalPoll, profile_fixture, single_trs_batch};
use crate::__scene_integration::integration::{
    SceneCandidate, SceneCommonFunctions, SceneConstruction, SceneConstructionRejection,
    SceneDirectCompletion,
};
use crate::SceneValidationLimits;
use crate::attribute::{AttributeDomain, AttributeSemantic, CustomAttributeSemantic};
use crate::canonical_scene::store::construction::{
    GENERATION_EXHAUSTED_CODE, SceneConstructionOwner, SceneConstructionPhase,
    SceneConstructionUnit, final_progress,
};
use crate::canonical_scene::store::production::{
    AnimationAuthoringBatch, AppearanceAuthoringBatch, AuthoringRange, DeformationAuthoringBatch,
    GeometryAttributeAuthoring, GeometryAuthoringBatch, GeometryLogicalMeshAuthoring,
    GeometryPrimitiveAuthoring, GeometryTopologyAuthoring, NodeAuthoringBatch, NodeAuthoringNode,
    NodeLocalId, Presence, SceneAuthoringBatch, SpatialAuthoringBatch,
};
use crate::canonical_scene::store::typed_storage::{SceneTables, StoredAttributePayload};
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
) -> SceneOperation {
    let (limits, policy) = execution_plan();
    DirectStoreOperation::try_new(control, limits, policy).unwrap()
}

fn sibling_operation() -> SceneOperation {
    let (limits, policy) = execution_plan();
    SceneOperation::try_new(OperationControl::default(), limits, policy).unwrap()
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
    materialize_geometry(operation, nodes, GeometryAuthoringBatch::empty())
}

fn materialize_geometry<E: Copy>(
    operation: &mut SceneOperation,
    nodes: NodeAuthoringBatch<'_>,
    geometry: GeometryAuthoringBatch<'_, E>,
) -> Result<SceneCandidate, SceneConstructionRejection<Dimension, E>> {
    let spatial = SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]);
    let appearance = AppearanceAuthoringBatch::empty();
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
            SceneCommonFunctions::core(),
            SceneConstructionPhase::Validation,
            SceneConstructionUnit::WorkUnits,
        )
    })
}

#[test]
fn direct_numeric_sources_keep_native_values_after_the_borrowed_owners_drop() {
    let mut operation = operation(OperationControl::default());
    let (candidate, expected_positions) = {
        let mut positions = vec![1.0_f64; 69];
        positions[..3].copy_from_slice(&[-0.0, f64::from_bits(1), 1.0e200]);
        let expected = positions
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>();
        let position_reads = RefCell::new(Vec::new());
        let position_source = |offset: usize, destination: &mut [f64]| {
            assert!(!destination.is_empty() && destination.len() <= 32);
            position_reads
                .borrow_mut()
                .push((offset, destination.len()));
            destination.copy_from_slice(&positions[offset..offset + destination.len()]);
            Ok::<_, Infallible>(destination.len())
        };
        let texcoords = [-0.0_f32; 46];
        let texcoord_source = |offset: usize, destination: &mut [f32]| {
            destination.copy_from_slice(&texcoords[offset..offset + destination.len()]);
            Ok::<_, Infallible>(destination.len())
        };
        let unsigned = [u32::MAX; 23];
        let unsigned_source = |offset: usize, destination: &mut [u32]| {
            destination.copy_from_slice(&unsigned[offset..offset + destination.len()]);
            Ok::<_, Infallible>(destination.len())
        };
        let signed = [i32::MIN; 23];
        let signed_source = |offset: usize, destination: &mut [i32]| {
            destination.copy_from_slice(&signed[offset..offset + destination.len()]);
            Ok::<_, Infallible>(destination.len())
        };
        let indices = (0..67).map(|index| index % 23).collect::<Vec<u32>>();
        let index_reads = RefCell::new(Vec::new());
        let index_source = |offset: usize, destination: &mut [u32]| {
            assert!(!destination.is_empty() && destination.len() <= 32);
            index_reads.borrow_mut().push((offset, destination.len()));
            destination.copy_from_slice(&indices[offset..offset + destination.len()]);
            Ok::<_, Infallible>(destination.len())
        };
        let attributes = [
            GeometryAttributeAuthoring::f64_source(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                23,
                &position_source,
            ),
            GeometryAttributeAuthoring::f32_source(
                AttributeSemantic::Texcoord(0),
                AttributeDomain::Vertex,
                2,
                23,
                &texcoord_source,
            ),
            GeometryAttributeAuthoring::u32_source(
                AttributeSemantic::Custom(CustomAttributeSemantic::new("fixture:a").unwrap()),
                AttributeDomain::Vertex,
                1,
                23,
                &unsigned_source,
            ),
            GeometryAttributeAuthoring::i32_source(
                AttributeSemantic::Custom(CustomAttributeSemantic::new("fixture:b").unwrap()),
                AttributeDomain::Vertex,
                1,
                23,
                &signed_source,
            ),
        ];
        let primitives = [GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Points,
            Presence::Absent,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(0, 4),
        )
        .with_indices_source(67, &index_source)];
        let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
        let candidate = materialize_geometry(
            &mut operation,
            single_trs_batch(),
            GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]),
        )
        .unwrap();
        assert_eq!(*position_reads.borrow(), [(0, 32), (32, 32), (64, 5)]);
        assert_eq!(*index_reads.borrow(), [(0, 32), (32, 32), (64, 3)]);
        (candidate, expected)
    };
    let stored = &candidate.candidate.tables.geometry;
    let StoredAttributePayload::DenseF64(positions) = stored.primitives()[0]
        .attributes()
        .get(0)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!("the F64 source must retain its original scalar width");
    };
    assert_eq!(
        positions
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>(),
        expected_positions
    );
    let StoredAttributePayload::DenseF32(texcoords) = stored.primitives()[0]
        .attributes()
        .get(1)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!("the F32 source must retain its original scalar width");
    };
    assert!(
        texcoords
            .iter()
            .all(|value| value.to_bits() == (-0.0_f32).to_bits())
    );
    let StoredAttributePayload::DenseU32(unsigned) = stored.primitives()[0]
        .attributes()
        .get(2)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!("the U32 source must retain its original scalar width");
    };
    assert_eq!(unsigned, &[u32::MAX; 23]);
    let StoredAttributePayload::DenseI32(signed) = stored.primitives()[0]
        .attributes()
        .get(3)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!("the I32 source must retain its original scalar width");
    };
    assert_eq!(signed, &[i32::MIN; 23]);
    assert_eq!(
        stored.primitives()[0].indices().unwrap(),
        (0..67).map(|index| index % 23).collect::<Vec<u32>>()
    );
    assert!(!std::ptr::eq(
        stored.primitives()[0].attributes()[0].payload.as_ref(),
        stored.primitives()[0].attributes()[1].payload.as_ref()
    ));
    let completed = candidate
        .complete_direct(operation, final_progress())
        .unwrap();
    let scene = completed
        .scene
        .as_ref()
        .expect("owned source values must publish");
    assert!(scene.as_node_scene().semantic_view().is_ok());
    assert_eq!(completed.terminal_cause, StoreTerminalCause::Success);
    drop(completed);
}

#[test]
fn direct_source_rejection_preserves_a_borrowed_non_debug_error_and_releases_prior_owners() {
    #[derive(Clone, Copy)]
    struct SourceFailure<'a>(&'a str);

    let context = String::from("borrowed decoder failure");
    let reads = RefCell::new(Vec::new());
    let position_source = |_: usize, destination: &mut [f64]| {
        destination.fill(0.0);
        Ok::<_, SourceFailure<'_>>(destination.len())
    };
    let failing_source = |offset: usize, destination: &mut [f64]| {
        reads.borrow_mut().push(offset);
        if offset == 32 {
            return Err(SourceFailure(context.as_str()));
        }
        destination.fill(0.0);
        Ok(destination.len())
    };
    let attributes = [
        GeometryAttributeAuthoring::f64_source(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            23,
            &position_source,
        ),
        GeometryAttributeAuthoring::f64_source(
            AttributeSemantic::Texcoord(0),
            AttributeDomain::Vertex,
            2,
            23,
            &failing_source,
        ),
    ];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 2),
    )];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let mut operation = operation(OperationControl::default());

    let rejection = materialize_geometry(
        &mut operation,
        single_trs_batch(),
        GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]),
    )
    .err()
    .expect("the original source error must reject construction");
    let source_error = rejection
        .source_error()
        .expect("the original source error must survive");
    assert!(std::ptr::eq(source_error.0, context.as_str()));
    assert_eq!(*reads.borrow(), [0, 32]);
    assert_eq!(rejection.stable_code(), 0x5343_1110);
    assert!(rejection.is_authoring_rejection());
    assert!(!rejection.is_draft_built());
    assert!(rejection.scene_validation_error().is_none());
    assert!(rejection.runtime_error().is_none());

    let completed = operation
        .finish_output::<(), ()>(
            None,
            Some(rejection.stable_code()),
            final_progress(),
            || panic!("source rejection cannot reserve a generation"),
        )
        .unwrap();
    let StoreTerminalCause::Failure(failure) = completed.terminal_cause else {
        panic!("source rejection must keep its requested failure");
    };
    assert_eq!(failure.class(), StorePreparationFailureClass::Requested);
    assert_eq!(failure.code(), 0x5343_1110);
    assert!(completed.output.is_none());

    drop(completed);
}

#[test]
fn direct_source_short_and_excess_counts_are_typed_geometry_rejections() {
    for excess in [false, true] {
        for index_stream in [false, true] {
            let attribute_source = |_: usize, destination: &mut [f32]| {
                destination.fill(0.0);
                Ok::<_, Infallible>(if excess {
                    destination.len() + 1
                } else {
                    destination.len() - 1
                })
            };
            let index_source = |_: usize, destination: &mut [u32]| {
                destination.fill(0);
                Ok::<_, Infallible>(if excess {
                    destination.len() + 1
                } else {
                    destination.len() - 1
                })
            };
            let attributes = [if index_stream {
                GeometryAttributeAuthoring::f32(
                    AttributeSemantic::Position,
                    AttributeDomain::Vertex,
                    3,
                    &[0.0; 9],
                    Presence::Absent,
                )
            } else {
                GeometryAttributeAuthoring::f32_source(
                    AttributeSemantic::Position,
                    AttributeDomain::Vertex,
                    3,
                    3,
                    &attribute_source,
                )
            }];
            let primitive = GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::Points,
                Presence::Absent,
                crate::MaterialAssignment::Unspecified,
                AuthoringRange::new(0, 1),
            );
            let primitives = [if index_stream {
                primitive.with_indices_source(3, &index_source)
            } else {
                primitive
            }];
            let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
            let mut operation = operation(OperationControl::default());

            let rejection = materialize_geometry(
                &mut operation,
                single_trs_batch(),
                GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]),
            )
            .err()
            .expect("a source must return exactly the requested count");
            let detail = rejection
                .scene_validation_error()
                .expect("count mismatch is a real Core semantic error");
            if index_stream {
                assert!(
                    matches!(detail, crate::SceneValidationError::IndexSourceCount {
                    primitive: 0, scalar_offset: 0, expected: 3, actual,
                } if actual == if excess { 4 } else { 2 })
                );
            } else {
                assert!(
                    matches!(detail, crate::SceneValidationError::AttributeSourceCount {
                    attribute: 0, scalar_offset: 0, expected: 9, actual,
                } if actual == if excess { 10 } else { 8 })
                );
            }
            assert!(rejection.source_error().is_none());
            assert!(!rejection.is_draft_built());

            drop(operation);
        }
    }
}

#[test]
fn direct_sources_cannot_bypass_finite_values_or_vertex_index_checks() {
    for f64_width in [false, true] {
        let source32 = |offset: usize, destination: &mut [f32]| {
            destination.fill(0.0);
            if offset == 32 {
                destination[0] = f32::NAN;
            }
            Ok::<_, Infallible>(destination.len())
        };
        let source64 = |offset: usize, destination: &mut [f64]| {
            destination.fill(0.0);
            if offset == 32 {
                destination[0] = f64::INFINITY;
            }
            Ok::<_, Infallible>(destination.len())
        };
        let attributes = [if f64_width {
            GeometryAttributeAuthoring::f64_source(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                11,
                &source64,
            )
        } else {
            GeometryAttributeAuthoring::f32_source(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                11,
                &source32,
            )
        }];
        let primitives = [GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Points,
            Presence::Absent,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(0, 1),
        )];
        let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
        let mut operation = operation(OperationControl::default());

        let rejection = materialize_geometry(
            &mut operation,
            single_trs_batch(),
            GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]),
        )
        .err()
        .unwrap();
        assert!(matches!(
            rejection.scene_validation_error(),
            Some(crate::SceneValidationError::NonFiniteAttributeValue {
                attribute: 0,
                scalar: 32,
            })
        ));
        assert!(rejection.source_error().is_none());
    }
    let index_source = |offset: usize, destination: &mut [u32]| {
        destination.fill(0);
        if offset == 32 {
            destination[0] = 1;
        }
        Ok::<_, Infallible>(destination.len())
    };
    let attributes = [GeometryAttributeAuthoring::f32(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        &[0.0; 3],
        Presence::Absent,
    )];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )
    .with_indices_source(33, &index_source)];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let mut operation = operation(OperationControl::default());

    let rejection = materialize_geometry(
        &mut operation,
        single_trs_batch(),
        GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]),
    )
    .err()
    .unwrap();
    assert!(matches!(
        rejection.scene_validation_error(),
        Some(crate::SceneValidationError::VertexIndexOutOfRange {
            primitive: 0,
            corner: 32,
            index: 1,
            vertex_count: 1,
        })
    ));
    assert!(rejection.source_error().is_none());
}

#[test]
fn direct_source_reads_stop_at_the_original_cancellation_frontier() {
    for cancel_before_read in [true, false] {
        let cancellation = baozi_operation::CancellationToken::new();
        let control = OperationControl::default().with_cancellation(cancellation.clone());
        let mut operation = operation(control);

        if cancel_before_read {
            cancellation.cancel();
        }
        let reads = Cell::new(0);
        let source = |_: usize, destination: &mut [f32]| {
            reads.set(reads.get() + 1);
            destination.fill(0.0);
            cancellation.cancel();
            Ok::<_, Infallible>(destination.len())
        };
        let attributes = [GeometryAttributeAuthoring::f32_source(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            512,
            &source,
        )];
        let primitives = [GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Points,
            Presence::Absent,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(0, 1),
        )];
        let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
        let rejection = materialize_geometry(
            &mut operation,
            single_trs_batch(),
            GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]),
        )
        .err()
        .expect("cancellation must interrupt the original source writer");
        if cancel_before_read {
            assert_eq!(reads.get(), 0);
        } else {
            assert!(
                (1..=4).contains(&reads.get()),
                "source reads must honor the existing bounded cancellation debt"
            );
        }
        assert!(matches!(
            rejection.control_cause(),
            Some(ControlCause::Cancelled {
                origin: CancellationOrigin::Signal,
            })
        ));
        assert!(!rejection.is_draft_built());
        assert!(rejection.source_error().is_none());

        let completed = operation
            .finish_output::<(), ()>(
                None,
                Some(rejection.stable_code()),
                final_progress(),
                || panic!("an interrupted source has no generation to reserve"),
            )
            .unwrap();
        assert_eq!(completed.control_cause.as_ref(), rejection.control_cause());
        assert!(completed.output.is_none());

        drop(completed);
    }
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
    assert!(snapshot.peak_live_bytes() > 0);
    let work = snapshot.dimension(Dimension::Work as usize).unwrap();
    assert!(work.attempted() >= work.consumed());
}

#[test]
fn direct_completion_keeps_actual_tables_sources_generation_and_snapshot_owners() {
    let generations = AtomicU64::new(0);
    let mut previous_generation = None;
    for drop_scene_first in [true, false] {
        let mut operation = operation(OperationControl::default());
        let candidate = materialize(&mut operation).unwrap();
        let nodes = candidate.candidate.tables.nodes.as_ref().nodes.as_ptr();
        let completed: SceneDirectCompletion = candidate
            .complete_direct_with_generation_source(operation, final_progress(), || {
                SceneGenerationId::reserve_from(&generations)
            })
            .unwrap();
        assert!(completed.control_cause.is_none());
        assert!(completed.scene.is_some());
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

            assert_eq!(scene.source_identity_count(), 1);
            drop(scene);
        }
    }
    assert_eq!(generations.load(Ordering::Relaxed), 2);
}

#[test]
fn direct_generation_callback_panic_keeps_original_payload_and_burns_generation() {
    #[derive(Debug)]
    struct GenerationFault(u32);

    let generations = AtomicU64::new(0);
    let mut source_operation = operation(OperationControl::default());
    let source = materialize(&mut source_operation)
        .unwrap()
        .complete_direct_with_generation_source(source_operation, final_progress(), || {
            SceneGenerationId::reserve_from(&generations)
        })
        .unwrap();
    let scene = source.scene.unwrap();
    drop(source.snapshot);
    let source_generation = scene.generation();

    let mut derived = sibling_operation();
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

    let mut sibling = sibling_operation();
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

    assert_eq!(generations.load(Ordering::Relaxed), 4);
    drop(completed);

    drop(scene);
}

#[test]
fn direct_generation_exhaustion_returns_terminal_numbers_without_a_fallback() {
    let source_generations = AtomicU64::new(0);
    let mut source_operation = operation(OperationControl::default());
    let source = materialize(&mut source_operation)
        .unwrap()
        .complete_direct_with_generation_source(source_operation, final_progress(), || {
            SceneGenerationId::reserve_from(&source_generations)
        })
        .unwrap();
    let scene = source.scene.unwrap();
    drop(source.snapshot);
    let source_generation = scene.generation();

    let mut operation = sibling_operation();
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

    drop(completed);
    assert_eq!(scene.generation(), source_generation);
    assert_eq!(scene.nodes().len(), 1);

    let mut sibling = sibling_operation();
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

    assert_eq!(source_generations.load(Ordering::Relaxed), 2);
    assert_eq!(generations.load(Ordering::Relaxed), u64::MAX);
    drop(completed);
    drop(scene);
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
    let mut operation = operation(control);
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
}

#[test]
fn direct_foreign_operation_rejects_the_candidate_before_generation() {
    let mut local = operation(OperationControl::default());
    let foreign = operation(OperationControl::default());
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
    assert_failed_snapshot(local.resources.as_ref(), local.terminal_cause);
    drop((completed, local));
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
        let mut operation = operation(control);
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
        assert_failed_snapshot(completed.resources.as_ref(), completed.terminal_cause);
        drop(completed);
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
    let mut operation = operation(OperationControl::default());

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
                SceneCommonFunctions::core(),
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
            .resources
            .as_ref()
            .dimension(Dimension::RetainedBytes as usize)
            .unwrap()
            .peak_live_bytes()
            > 0
    );
    assert_failed_snapshot(finished.resources.as_ref(), finished.terminal_cause);
    drop(finished);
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
    let mut operation = operation(control);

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
                SceneCommonFunctions::core(),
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

    let finished = operation
        .finish_output::<(), ()>(
            None,
            Some(rejection.stable_code()),
            final_progress(),
            || panic!("a rejected texture cannot reserve a generation"),
        )
        .unwrap();
    assert!(finished.output.is_none());
    assert_failed_snapshot(finished.resources.as_ref(), finished.terminal_cause);
    drop(finished);
}

fn declared_construction_work(
    execution: &mut StoreOutputExecution<
        '_,
        SceneConstructionOwner,
        SceneConstructionPhase,
        SceneConstructionUnit,
        Dimension,
    >,
    input: SceneAuthoringBatch<'_>,
    tables: &SceneTables,
) -> u64 {
    use super::super::SceneEvidenceCounts;
    use crate::canonical_scene::store::production::{
        AppearanceConstruction, DeformationConstruction, NodeConstruction, ProfileOwnerCatalog,
        ScopedAuthoringControl, SpatialConstruction,
    };
    use crate::canonical_scene::store::typed_storage::animation::build::AnimationConstruction;
    use crate::canonical_scene::store::typed_storage::geometry::build::GeometryConstruction;
    use crate::canonical_scene::store::typed_storage::profile::construction::ProfileConstruction;

    // Read the existing domain budgets; successful writers may retire reserved work unused.
    // These measurements do not build another set of tables or replace materialization.
    let limits = SceneValidationLimits::default();
    let mut control = ScopedAuthoringControl::new(execution);
    let nodes = NodeConstruction::compile(input.nodes(), limits, &mut control).unwrap();
    let spatial = SpatialConstruction::measure(input.spatial(), limits, &mut control).unwrap();
    let appearance = AppearanceConstruction::measure(
        input.appearance(),
        input.profile().resource_snapshots(),
        limits,
        &mut control,
    )
    .unwrap();
    let geometry = GeometryConstruction::measure(input.geometry(), limits, &mut control).unwrap();
    let deformation = DeformationConstruction::measure(
        input.deformation(),
        &tables.geometry,
        nodes.canonical_index_by_local(),
        limits,
        &mut control,
    )
    .unwrap();
    let animation =
        AnimationConstruction::measure(input.animations(), limits, &mut control).unwrap();
    let owners = SceneEvidenceCounts::from_tables(tables)
        .and_then(SceneEvidenceCounts::profile_owner_layout)
        .unwrap();
    let profile = ProfileConstruction::measure(
        input.profile(),
        ProfileOwnerCatalog::new(nodes.canonical_index_by_local(), &tables.geometry, owners),
        limits,
        &mut control,
    )
    .unwrap();
    [
        nodes.construction_work(),
        spatial.construction_work(),
        appearance.construction_work(),
        geometry.construction_work(),
        deformation.construction_work(),
        animation.construction_work(),
        profile.construction_work(),
    ]
    .into_iter()
    .try_fold(0_u64, u64::checked_add)
    .unwrap()
}

fn actual_validation_work(
    execution: &mut StoreOutputExecution<
        '_,
        SceneConstructionOwner,
        SceneConstructionPhase,
        SceneConstructionUnit,
        Dimension,
    >,
    tables: &SceneTables,
) -> Result<(u64, u64), SceneConstructionRejection<Dimension>> {
    use super::super::scratch::{initialization_work, relation_scratch_capacities};
    use crate::canonical_scene::store::typed_storage::{
        animation::validation::relation_work as animation_relation_work,
        appearance::relations::appearance_relation_work,
        geometry::relations::geometry_relation_work, spatial::relations::spatial_relation_work,
    };

    let before_sizing = execution.consumed_work()?;
    let deformation = tables
        .deformation
        .as_ref()
        .relation_requirements(execution, u64::MAX)
        .map_err(StoreRuntimeError::from)?
        .expect("the actual skinned points must have valid sizing requirements");
    assert!(deformation.sizing_work > 0);
    assert_eq!(
        execution.consumed_work()? - before_sizing,
        deformation.sizing_work
    );
    let capacities = relation_scratch_capacities(tables, deformation).unwrap();
    let initialization = initialization_work(&capacities).unwrap();
    assert!(initialization > 0);
    // Measure the validation portion from actual tables, independently of Core admission.
    let relations = [
        spatial_relation_work(tables.nodes.as_ref(), tables.spatial.as_ref()).unwrap(),
        appearance_relation_work(tables.appearance.rows.as_ref()).unwrap(),
        geometry_relation_work(&tables.geometry).unwrap(),
        deformation.relation_work(),
        animation_relation_work(
            tables.animation.as_ref().clips.len(),
            tables.animation.as_ref().channels.len(),
        )
        .unwrap(),
    ]
    .into_iter()
    .sum::<u64>();
    assert!(relations > 0);
    Ok((
        deformation.sizing_work,
        deformation.sizing_work + initialization + relations,
    ))
}

#[test]
fn direct_core_work_limit_includes_construction_sizing_initialization_and_relations() {
    use crate::{SceneValidationDomain, SceneValidationError, SceneValidationLimit};

    with_skinned_points(1, |input| {
        let limits = SceneValidationLimits::default();
        let mut baseline = operation(OperationControl::default());
        let (construction_work, sizing_work, scene_work) = baseline
            .with_output_execution(|execution| {
                let candidate = SceneConstruction::try_new(input, limits)
                    .unwrap()
                    .materialize(
                        execution,
                        SceneCommonFunctions::core(),
                        SceneConstructionPhase::Validation,
                        SceneConstructionUnit::WorkUnits,
                    )?;
                let (sizing_work, validation_work) =
                    actual_validation_work(execution, &candidate.candidate.tables)?;
                let construction_work =
                    declared_construction_work(execution, input, &candidate.candidate.tables);
                let scene_work = construction_work.checked_add(validation_work).unwrap();
                Ok::<_, SceneConstructionRejection<Dimension>>((
                    construction_work,
                    sizing_work,
                    scene_work,
                ))
            })
            .unwrap();
        drop(baseline);

        assert!(construction_work + sizing_work < scene_work - 1);

        for short_by in [0, 1] {
            let generations = AtomicU64::new(0);
            // The operation helper leaves its work cap at u64::MAX; only Core can deny this.
            let mut operation = operation(OperationControl::default());

            let maximum = scene_work - short_by;
            assert!(construction_work < maximum);
            let construction =
                SceneConstruction::try_new(input, limits.with_max_work(maximum)).unwrap();
            let result = operation.with_output_execution(|execution| {
                construction.materialize(
                    execution,
                    SceneCommonFunctions::core(),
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
                assert_failed_snapshot(completed.resources.as_ref(), completed.terminal_cause);
                drop(completed);
            }
        }
    });
}

#[test]
fn direct_validate_entry_precedes_actual_deformation_sizing_and_preserves_cancellation() {
    let vertex_count = 4 * MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS;
    with_skinned_points(vertex_count, |input| {
        let limits = SceneValidationLimits::default();
        let mut baseline = operation(OperationControl::default());
        let (construction_consumed, sizing_work) = baseline
            .with_output_execution(|execution| {
                let candidate = SceneConstruction::try_new(input, limits)
                    .unwrap()
                    .materialize(
                        execution,
                        SceneCommonFunctions::core(),
                        SceneConstructionPhase::Validation,
                        SceneConstructionUnit::WorkUnits,
                    )?;
                let scene_consumed = execution.consumed_work()?;
                let actual = candidate.candidate.tables.deformation.as_ref();
                assert_eq!(actual.influence_vertex_offsets.len(), vertex_count + 1);
                assert_eq!(actual.influence_joints.len(), vertex_count);
                let (sizing_work, validation_work) =
                    actual_validation_work(execution, &candidate.candidate.tables)?;
                assert!(sizing_work > vertex_count as u64);
                let construction_consumed = scene_consumed.checked_sub(validation_work).unwrap();
                Ok::<_, SceneConstructionRejection<Dimension>>((construction_consumed, sizing_work))
            })
            .unwrap();
        drop(baseline);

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
            let mut operation = operation(control);

            let generations = AtomicU64::new(0);
            let construction = SceneConstruction::try_new(input, limits).unwrap();
            let mut consumed_at_rejection = None;
            let rejection = operation
                .with_output_execution(|execution| {
                    let result = construction.materialize(
                        execution,
                        SceneCommonFunctions::core(),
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
            assert_failed_snapshot(completed.resources.as_ref(), completed.terminal_cause);
            drop(completed);
        }
    });
}

#[test]
fn direct_known_work_lower_bound_rejects_before_any_deformation_sizing_action() {
    use crate::{SceneValidationDomain, SceneValidationError, SceneValidationLimit};

    let vertex_count = 4 * MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS;
    with_skinned_points(vertex_count, |input| {
        let limits = SceneValidationLimits::default();
        let mut baseline = operation(OperationControl::default());
        let (construction_work, construction_consumed) = baseline
            .with_output_execution(|execution| {
                let candidate = SceneConstruction::try_new(input, limits)
                    .unwrap()
                    .materialize(
                        execution,
                        SceneCommonFunctions::core(),
                        SceneConstructionPhase::Validation,
                        SceneConstructionUnit::WorkUnits,
                    )?;
                let scene_consumed = execution.consumed_work()?;
                let actual = candidate.candidate.tables.deformation.as_ref();
                assert_eq!(actual.logical_morphs.len(), 1);
                assert_eq!(actual.primitives.len(), 1);
                assert_eq!(actual.influence_vertex_offsets.len(), vertex_count + 1);
                let (_, validation_work) =
                    actual_validation_work(execution, &candidate.candidate.tables)?;
                let construction_consumed = scene_consumed.checked_sub(validation_work).unwrap();
                let construction_work =
                    declared_construction_work(execution, input, &candidate.candidate.tables);
                Ok::<_, SceneConstructionRejection<Dimension>>((
                    construction_work,
                    construction_consumed,
                ))
            })
            .unwrap();
        drop(baseline);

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
        let mut operation = operation(control);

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
                    SceneCommonFunctions::core(),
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
        assert_failed_snapshot(completed.resources.as_ref(), completed.terminal_cause);
        drop(completed);
    });
}
