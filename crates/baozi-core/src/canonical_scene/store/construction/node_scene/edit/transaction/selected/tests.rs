//! Exercise shared request composition and dependency refusal through the real core transaction.

use super::super::{SceneEditEvidence, build_direct_scene_edit};
use super::*;
use crate::attribute::{AttributeDomain, AttributeSemantic};
use crate::canonical_scene::store::construction::node_scene::edit::tests::direct_scene_edit_operation;
use crate::canonical_scene::store::construction::node_scene::tests::{
    profile_fixture, single_trs_batch, successful_parts, test_account, test_factory, test_limits,
};
use crate::canonical_scene::store::construction::node_scene::{
    NodeSceneSuccessParts, NodeSceneTestTransaction,
};
use crate::canonical_scene::store::construction::{TestDimension, final_progress};
use crate::canonical_scene::store::production::*;
use crate::canonical_scene::store::typed_storage::geometry::fixtures::f64_bits;
use crate::deform::MorphDeltaSemantic;
use crate::geometry::TopologyKind;
use crate::identity::SceneGenerationId;
use baozi_operation::OperationControl;

fn source(
    account: baozi_operation::PhysicalStorageAccount,
    directions: bool,
    tangent_morph: bool,
) -> NodeSceneSuccessParts {
    let positions = [
        0.0_f64, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0,
    ];
    let normals = [0.0_f64, 0.0, 1.0].repeat(3);
    let tangents = [1.0_f64, 0.0, 0.0, 1.0].repeat(3);
    let mut attributes = vec![GeometryAttributeAuthoring::f64(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        if directions {
            &positions[..9]
        } else {
            &positions
        },
    )];
    let primitives = if directions {
        attributes.push(GeometryAttributeAuthoring::f64(
            AttributeSemantic::Normal,
            AttributeDomain::Vertex,
            3,
            &normals,
        ));
        attributes.push(GeometryAttributeAuthoring::f64(
            AttributeSemantic::Tangent,
            AttributeDomain::Vertex,
            4,
            &tangents,
        ));
        vec![GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::TriangleList,
            Presence::Absent,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(0, 3),
        )]
    } else {
        attributes.push(GeometryAttributeAuthoring::f64(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &positions,
        ));
        vec![
            GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::TriangleStrip,
                Presence::Absent,
                crate::MaterialAssignment::Unspecified,
                AuthoringRange::new(0, 1),
            ),
            GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::TriangleFan,
                Presence::Absent,
                crate::MaterialAssignment::Unspecified,
                AuthoringRange::new(1, 1),
            ),
            GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::TriangleList,
                Presence::Absent,
                crate::MaterialAssignment::Unspecified,
                AuthoringRange::new(2, 0),
            ),
        ]
    };
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(
        0,
        primitives.len() as u32,
    ))];
    let geometry = GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]);
    let definitions = [MorphTargetDefinitionAuthoring::new(
        MorphTargetIdentity::new(0),
        Presence::Absent,
    )];
    let logical = [LogicalMorphAuthoring::new(
        AuthoringRange::new(0, u32::from(tangent_morph)),
        if tangent_morph { &[0.0] } else { &[] },
    )];
    let deltas = [MorphDeltaAuthoring::new(
        MorphDeltaSemantic::Tangent,
        MorphDeltaPayloadAuthoring::Sparse {
            logical_count: 3,
            indices: &[1],
            values: &[0.0, 0.25, 0.0],
        },
    )];
    let targets = [PrimitiveMorphTargetAuthoring::new(&deltas)];
    let deformations: Vec<_> = (0..primitives.len())
        .map(|_| {
            PrimitiveDeformationAuthoring::new(
                Presence::Absent,
                if tangent_morph { &targets } else { &[] },
            )
        })
        .collect();
    let deformation = DeformationAuthoringBatch::new(
        &[],
        if tangent_morph { &definitions } else { &[] },
        &logical,
        &deformations,
        &[],
    );
    let spatial = SpatialAuthoringBatch::new(&crate::SceneSpace::STANDARD_TARGET, &[], &[]);
    let appearance = AppearanceAuthoringBatch::empty();
    let animation = AnimationAuthoringBatch::empty();
    let profile = profile_fixture(
        spatial,
        single_trs_batch(),
        appearance,
        geometry,
        deformation,
        animation,
    );
    let input = SceneAuthoringBatch::new(
        spatial,
        single_trs_batch(),
        appearance,
        geometry,
        deformation,
        animation,
        profile.batch(),
    );
    let draft = NodeSceneTestTransaction::with_account(
        account,
        test_limits(),
        input,
        SceneValidationLimits::default(),
    )
    .unwrap()
    .finish_draft()
    .unwrap();
    successful_parts(
        draft
            .complete_with_generation_source_for_test(SceneGenerationId::reserve)
            .unwrap(),
    )
}

struct FailAfter(u64);
impl TypedStorageBuildControl for FailAfter {
    type Error = StoreRuntimeError<TestDimension>;
    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        if self.0 == 0 {
            return Err(StoreRuntimeError::ConstructionInvariantUnverified);
        }
        self.0 -= 1;
        Ok(action())
    }
    fn run_string_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        self.run_unit(action)
    }
}

/// Drives only the existing production transaction/validation/handoff APIs. Secondary plans share
/// the input requests, but their separately charged scratch owners cannot alter the sealed A plan.
fn run(
    scene: &ValidatedScene,
    edits: &[SceneGeometryReplacement<'_>],
    replan: bool,
    expected_rejection: Option<bool>,
) -> Option<(ValidatedScene, SceneEditEvidence)> {
    let (mut operation, policy, evidence_dimension) =
        direct_scene_edit_operation(scene, OperationControl::default());
    let mut mappings = operation
        .with_action_execution(|execution| {
            SceneGeometryPlanStorage::try_new(execution, policy.scratch_dimension, edits.len())
        })
        .unwrap();
    let mut secondary = operation
        .with_action_execution(|execution| {
            SceneGeometryPlanStorage::try_new(
                execution,
                policy.scratch_dimension,
                usize::from(replan),
            )
        })
        .unwrap();
    let mut rejected = operation
        .with_action_execution(|execution| {
            SceneGeometryPlanStorage::try_new(
                execution,
                policy.scratch_dimension,
                usize::from(replan),
            )
        })
        .unwrap();
    let transaction = SceneEditTransaction::geometry(
        scene,
        edits,
        mappings.scratch(),
        SceneValidationLimits::default(),
    );
    let candidate = match build_direct_scene_edit(transaction, &mut operation, evidence_dimension) {
        Ok(candidate) => {
            assert!(expected_rejection.is_none());
            candidate
        }
        Err(cause) => {
            match expected_rejection {
                Some(false) => assert!(matches!(cause, SceneEditRejection::TangentDependency)),
                Some(true) => assert!(matches!(
                    cause,
                    SceneEditRejection::MorphDependency {
                        semantic: MorphDeltaSemantic::Tangent
                    }
                )),
                None => panic!("unexpected selected rejection: {cause:?}"),
            }
            drop(mappings);
            drop(secondary);
            drop(rejected);
            drop(
                operation
                    .finish_without_output(Some(cause.stable_code()), final_progress())
                    .unwrap(),
            );
            return None;
        }
    };
    if replan {
        operation
            .with_output_execution_from(scene.as_node_scene().lineage(), |execution| {
                let b = GeometrySelectionPlan::try_new(
                    scene.as_node_scene().read_geometry(),
                    &edits[1..2],
                    secondary.scratch(),
                    execution,
                )
                .unwrap();
                let row = target_row(b, 0).unwrap();
                assert_eq!(row.corner_range, Some(0..6));
                assert_eq!(row.face_range, Some(0..3));
                assert!(
                    GeometrySelectionPlan::try_new(
                        scene.as_node_scene().read_geometry(),
                        &edits[1..2],
                        rejected.scratch(),
                        &mut FailAfter(5)
                    )
                    .is_err()
                );
                Ok::<_, StoreRuntimeError<TestDimension>>(())
            })
            .unwrap();
    }
    drop(mappings);
    drop(secondary);
    drop(rejected);
    let completion = candidate
        .complete_direct(operation, final_progress())
        .unwrap();
    assert_eq!(
        completion.terminal_cause,
        baozi_operation::StoreTerminalCause::Success
    );
    completion.output
}

#[test]
fn evidence_writer_charges_actual_typed_rows_and_preserves_cancelled_copy_prefix() {
    use super::super::evidence;
    use baozi_operation::{
        CancellationOrigin, CancellationSignal, ControlCause, StorePreparationFailureClass,
        StoreTerminalCause,
    };
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    struct Stop {
        polls: Arc<AtomicUsize>,
        at: Arc<AtomicUsize>,
    }
    impl CancellationSignal for Stop {
        fn is_cancelled(&self) -> bool {
            self.polls.fetch_add(1, Ordering::Relaxed) >= self.at.load(Ordering::Relaxed)
        }
    }
    let mut cancellation_at = usize::MAX;
    for cancelled in [false, true] {
        let factory = test_factory();
        let source = source(test_account(&factory, 2048), false, false);
        let input = ValidatedScene::from_node_scene(source.scene);
        let baseline = input.as_node_scene().lineage().account().snapshot();
        let targets: Vec<_> = input
            .meshes()
            .flat_map(|mesh| mesh.primitives().map(|primitive| primitive.id()))
            .take(2)
            .collect();
        let edits = [
            SceneGeometryReplacement {
                origins: Some(SceneTriangleOrigins {
                    triangles: &[[0, 1, 2], [1, 3, 2]],
                    face_offsets: &[0, 1, 2],
                }),
                ..SceneGeometryReplacement::new(targets[0])
            },
            SceneGeometryReplacement {
                origins: Some(SceneTriangleOrigins {
                    triangles: &[[1, 2, 0], [2, 3, 0]],
                    face_offsets: &[0, 1, 2],
                }),
                ..SceneGeometryReplacement::new(targets[1])
            },
        ];
        let polls = Arc::new(AtomicUsize::new(0));
        let at = Arc::new(AtomicUsize::new(usize::MAX));
        let (mut operation, policy, evidence_dimension) = direct_scene_edit_operation(
            &input,
            OperationControl::default().with_cancellation(Stop {
                polls: Arc::clone(&polls),
                at: Arc::clone(&at),
            }),
        );
        let mut mappings = operation
            .with_action_execution(|execution| {
                SceneGeometryPlanStorage::try_new(execution, policy.scratch_dimension, edits.len())
            })
            .unwrap();
        let built = operation
            .with_output_execution_from(input.as_node_scene().lineage(), |execution| {
                SceneEditTransaction::geometry(
                    &input,
                    &edits,
                    mappings.scratch(),
                    SceneValidationLimits::default(),
                )
                .build(execution)
            })
            .unwrap();
        let before_work = operation
            .with_action_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
                execution.work_counters(policy.work_dimension)
            })
            .unwrap();
        polls.store(0, Ordering::Relaxed);
        if cancelled {
            at.store(cancellation_at, Ordering::Relaxed);
        }
        let result = operation.with_action_execution(|execution| {
            evidence::build_evidence(
                execution,
                built.storage,
                built.facts,
                built.source_generation,
                evidence_dimension,
            )
        });
        if cancelled {
            assert!(matches!(
                result,
                Err(SceneEditRejection::Runtime(StoreRuntimeError::Control(
                    ControlCause::Cancelled {
                        origin: CancellationOrigin::Signal
                    }
                )))
            ));
        } else {
            let evidence::SceneEditEvidenceDraft::Selection { buffers, .. } = result.unwrap()
            else {
                panic!("selected evidence buffers")
            };
            assert_eq!(buffers.as_ref().retained_members(), 3);
            assert_eq!(
                buffers.as_ref().corners,
                [0, 1, 2, 1, 3, 2, 1, 2, 0, 2, 3, 0]
            );
            assert_eq!(buffers.as_ref().faces, [0, 1, 2, 0, 1, 2]);
            cancellation_at = polls.load(Ordering::Relaxed) - 2;
            drop(buffers);
        }
        drop(built);
        drop(mappings);
        let finished = operation
            .finish_without_output(Some(0x5343_1201), final_progress())
            .unwrap();
        let work = finished
            .snapshot
            .as_ref()
            .dimension(policy.work_dimension)
            .unwrap();
        let completed = work.consumed() - before_work.1;
        if cancelled {
            assert!(
                completed > 0 && completed < 20,
                "completed typed copy prefix: {completed}"
            );
            let StoreTerminalCause::Failure(cause) = finished.terminal_cause else {
                panic!("the original cancellation must survive cleanup")
            };
            assert_eq!(cause.class(), StorePreparationFailureClass::Control);
        } else {
            assert_eq!(completed, 2 + 12 + 6);
        }
        assert_eq!(work.attempted() - before_work.0, completed);
        drop(finished);
        let after = input.as_node_scene().lineage().account().snapshot();
        assert_eq!(after.live_retained_bytes(), baseline.live_retained_bytes());
        assert_eq!(
            after.live_retained_allocations(),
            baseline.live_retained_allocations()
        );
        assert_eq!(
            input.primitive(targets[0]).unwrap().topology(),
            TopologyKind::TriangleStrip
        );
        drop(input);
        drop(source.report);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }
}

#[test]
fn shared_strip_fan_requests_survive_successful_and_rejected_secondary_plans_through_publication() {
    let factory = test_factory();
    let account = test_account(&factory, 2048);
    let source = source(account, false, false);
    let scene = ValidatedScene::from_node_scene(source.scene);
    let ids: Vec<_> = scene
        .meshes()
        .flat_map(|m| m.primitives().map(|p| p.id()))
        .collect();
    let strip = [[0, 1, 2], [1, 3, 2]];
    let fan = [[1, 2, 0], [2, 3, 0]];
    let mut edits = [
        SceneGeometryReplacement::new(ids[0]),
        SceneGeometryReplacement::new(ids[1]),
    ];
    edits[0].origins = Some(SceneTriangleOrigins {
        triangles: &strip,
        face_offsets: &[0, 1, 2],
    });
    edits[1].origins = Some(SceneTriangleOrigins {
        triangles: &fan,
        face_offsets: &[0, 1, 2],
    });
    let generation = scene.generation();
    let (output, evidence) = run(&scene, &edits, true, None).unwrap();
    let SceneEditEvidence::Selection(evidence) = evidence else {
        panic!("selected evidence")
    };
    assert_ne!(output.generation(), generation);
    for (index, expected) in [strip, fan].iter().enumerate() {
        let target = evidence.target(index).unwrap();
        assert_eq!(target.input_target(), ids[index]);
        assert_eq!(target.output_target().generation(), output.generation());
        assert_eq!(target.corner_origins().unwrap(), expected.as_flattened());
        assert_eq!(target.face_offsets().unwrap(), [0, 1, 2]);
        assert_eq!(
            output
                .primitive(target.output_target())
                .unwrap()
                .indices()
                .unwrap(),
            expected.as_flattened()
        );
    }
    drop(output);
    drop(scene);
    drop(source.report);
    assert_eq!(
        evidence.target(1).unwrap().corner_origins().unwrap(),
        fan.as_flattened()
    );
    drop(evidence);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn common_normal_change_refuses_preserved_tangent_and_its_morph_before_publication() {
    for morph in [false, true] {
        let factory = test_factory();
        let account = test_account(&factory, 2048);
        let source = source(account, true, morph);
        let scene = ValidatedScene::from_node_scene(source.scene);
        let target = scene
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .id();
        let generation = scene.generation();
        let geometry = scene.as_node_scene().read_geometry();
        let bits = f64_bits(geometry);
        let morph_bits: Vec<_> = scene
            .as_node_scene()
            .read_deformation()
            .morph_values
            .iter()
            .map(|v| v.to_bits())
            .collect();
        let physical = scene.as_node_scene().lineage().account().snapshot();
        let mut edits = [SceneGeometryReplacement::new(target)];
        edits[0].normals = Some(VectorValues::F64(&[[1.0, 0.0, 0.0]; 3]));
        assert!(run(&scene, &edits, false, Some(morph)).is_none());
        assert_eq!(scene.generation(), generation);
        assert_eq!(f64_bits(scene.as_node_scene().read_geometry()), bits);
        assert_eq!(
            scene
                .as_node_scene()
                .read_deformation()
                .morph_values
                .iter()
                .map(|v| v.to_bits())
                .collect::<Vec<_>>(),
            morph_bits
        );
        assert!(std::ptr::eq(
            geometry,
            scene.as_node_scene().read_geometry()
        ));
        assert_eq!(
            scene
                .as_node_scene()
                .lineage()
                .account()
                .snapshot()
                .live_retained_bytes(),
            physical.live_retained_bytes()
        );
        assert_eq!(
            scene
                .as_node_scene()
                .lineage()
                .account()
                .snapshot()
                .live_retained_allocations(),
            physical.live_retained_allocations()
        );
        drop(scene);
        drop(source.report);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }
}

#[test]
fn implicit_defaults_are_shared_and_read_after_selected_normal_edits_release_the_source() {
    let factory = test_factory();
    let account = test_account(&factory, 2048);
    let positions = [0.0_f64, -0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let attributes = [GeometryAttributeAuthoring::f64(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        &positions,
    )];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::TriangleList,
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
    let deformation = DeformationAuthoringBatch::empty();
    let spatial = SpatialAuthoringBatch::new(&crate::SceneSpace::STANDARD_TARGET, &[], &[]);
    let appearance = AppearanceAuthoringBatch::empty();
    let animation = AnimationAuthoringBatch::empty();
    let profile = profile_fixture(
        spatial,
        single_trs_batch(),
        appearance,
        geometry,
        deformation,
        animation,
    );
    let input = SceneAuthoringBatch::new(
        spatial,
        single_trs_batch(),
        appearance,
        geometry,
        deformation,
        animation,
        profile.batch(),
    );
    let source = successful_parts(
        NodeSceneTestTransaction::with_account(
            account,
            test_limits(),
            input,
            SceneValidationLimits::default(),
        )
        .unwrap()
        .finish_draft()
        .unwrap()
        .complete_with_generation_source_for_test(SceneGenerationId::reserve)
        .unwrap(),
    );
    let scene = ValidatedScene::from_node_scene(source.scene);
    let stored = scene.as_node_scene().read_deformation();
    assert!(stored.logical_morphs.is_empty());
    assert!(stored.primitives.is_empty());
    assert!(stored.mesh_instances.is_empty());
    let target = scene
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .id();
    let source_instance = scene.mesh_instances().next().unwrap().id();
    let generation = scene.generation();
    let normals = [[0.0_f64, -0.0, 1.0]; 3];
    let edits = [SceneGeometryReplacement {
        normals: Some(VectorValues::F64(&normals)),
        ..SceneGeometryReplacement::new(target)
    }];
    let (output, evidence) = run(&scene, &edits, false, None).unwrap();
    assert_eq!(scene.generation(), generation);
    assert_ne!(output.generation(), generation);
    assert!(std::ptr::eq(
        stored,
        output.as_node_scene().read_deformation(),
    ));
    assert!(!std::ptr::eq(
        scene.as_node_scene().read_geometry(),
        output.as_node_scene().read_geometry(),
    ));
    assert!(std::ptr::eq(
        scene.as_node_scene().read_geometry().directory.as_ref(),
        output.as_node_scene().read_geometry().directory.as_ref(),
    ));
    assert!(!std::ptr::eq(
        scene.as_node_scene().read_geometry().fields.as_ref(),
        output.as_node_scene().read_geometry().fields.as_ref(),
    ));
    let SceneEditEvidence::Selection(evidence) = evidence else {
        panic!("selected evidence")
    };
    let row = evidence.target(0).unwrap();
    assert!(row.changed());
    assert_eq!(row.input_target(), target);
    let output_target = row.output_target();
    assert_eq!(output_target.generation(), output.generation());
    drop(scene);
    drop(source.report);
    assert_eq!(factory.snapshot().live_accounts(), 1);

    let mesh = output.meshes().next().unwrap();
    assert_eq!(mesh.morph_target_count(), 0);
    assert_eq!(mesh.morph_target_definitions().len(), 0);
    assert!(mesh.default_morph_weights().is_empty());
    let primitive = output.primitive(output_target).unwrap();
    assert!(primitive.influences().is_none());
    assert_eq!(primitive.morph_target_count(), 0);
    assert_eq!(primitive.morph_targets().len(), 0);
    let crate::AttributeData::DenseF64 { values, .. } =
        primitive.normals(AttributeDomain::Corner).unwrap().data()
    else {
        panic!("the generated normal must retain f64 precision")
    };
    assert_eq!(
        values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
        normals
            .as_flattened()
            .iter()
            .map(|v| v.to_bits())
            .collect::<Vec<_>>(),
    );
    let crate::AttributeData::DenseF64 { values, .. } = primitive.positions().unwrap().data()
    else {
        panic!("the source position must retain f64 precision")
    };
    assert_eq!(
        values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
        positions.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
    );
    let instance = output.mesh_instances().next().unwrap();
    assert!(instance.skin().is_none());
    assert!(instance.morph_weights().is_none());
    assert_eq!(instance.mesh().id(), mesh.id());
    assert!(matches!(
        output.primitive(target),
        Err(crate::SceneLookupError::GenerationMismatch { .. })
    ));
    assert!(matches!(
        output.mesh_instance(source_instance),
        Err(crate::SceneLookupError::GenerationMismatch { .. })
    ));
    drop(evidence);
    drop(output);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn selected_unchanged_fan_and_empty_list_keep_topology_and_final_identity() {
    let factory = test_factory();
    let account = test_account(&factory, 2048);
    let source = source(account, false, false);
    let scene = ValidatedScene::from_node_scene(source.scene);
    let ids: Vec<_> = scene
        .meshes()
        .flat_map(|m| m.primitives().map(|p| p.id()))
        .collect();
    let mut edits: Vec<_> = ids
        .iter()
        .copied()
        .map(SceneGeometryReplacement::new)
        .collect();
    edits[0].origins = Some(SceneTriangleOrigins {
        triangles: &[[0, 1, 2], [1, 3, 2]],
        face_offsets: &[0, 1, 2],
    });
    let (output, evidence) = run(&scene, &edits, false, None).unwrap();
    let SceneEditEvidence::Selection(evidence) = evidence else {
        panic!("selected evidence")
    };
    assert_eq!(evidence.len(), 3);
    assert!(evidence.target(0).unwrap().changed());
    for (index, topology) in [
        (1, TopologyKind::TriangleFan),
        (2, TopologyKind::TriangleList),
    ] {
        let target = evidence.target(index).unwrap();
        assert!(!target.changed());
        assert_eq!(target.input_target(), ids[index]);
        assert_eq!(target.output_target().generation(), output.generation());
        assert!(target.corner_origins().is_none());
        let primitive = output.primitive(target.output_target()).unwrap();
        assert_eq!(primitive.topology(), topology);
    }
    drop(output);
    drop(evidence);
    drop(scene);
    drop(source.report);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn selected_plan_rejects_an_equal_shape_foreign_geometry_before_profile_work() {
    let factory = test_factory();
    let account = test_account(&factory, 2048);
    let first = source(account, false, false);
    let second_factory = test_factory();
    let second = source(test_account(&second_factory, 2048), false, false);
    let input = ValidatedScene::from_node_scene(first.scene);
    let foreign = ValidatedScene::from_node_scene(second.scene);
    let target = input
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .id();
    let mut replacement = SceneGeometryReplacement::new(target);
    replacement.origins = Some(SceneTriangleOrigins {
        triangles: &[[0, 1, 2], [1, 3, 2]],
        face_offsets: &[0, 1, 2],
    });
    let replacements = [replacement];
    let mut mappings = Vec::with_capacity(1);
    let geometry = GeometrySelectionPlan::try_new(
        input.as_node_scene().read_geometry(),
        &replacements,
        SceneGeometryPlanScratch::for_test(&mut mappings),
        &mut FailAfter(u64::MAX),
    )
    .unwrap();
    let retained = input.as_node_scene().lineage().account().snapshot();
    let mut profile_polls = 0;
    let result = BoundPendingNodeSceneEdit::try_selected_geometry::<TestDimension>(
        foreign.as_node_scene(),
        geometry,
        &mut || {
            profile_polls += 1;
            Ok(())
        },
    );
    assert!(matches!(
        result,
        Err(NodeSceneEditPlanError::InvalidSource { .. })
    ));
    assert_eq!(profile_polls, 0);
    assert_eq!(
        input
            .as_node_scene()
            .lineage()
            .account()
            .snapshot()
            .live_retained_bytes(),
        retained.live_retained_bytes()
    );
    assert_eq!(
        input
            .as_node_scene()
            .lineage()
            .account()
            .snapshot()
            .live_retained_allocations(),
        retained.live_retained_allocations()
    );
    drop(result);
    drop(input);
    drop(foreign);
    drop(first.report);
    drop(second.report);
    assert_eq!(factory.snapshot().live_accounts(), 0);
    assert_eq!(second_factory.snapshot().live_accounts(), 0);
}

#[test]
fn field_only_evidence_retains_only_the_target_buffer_in_either_scene_drop_order() {
    for evidence_first in [false, true] {
        let factory = test_factory();
        let original = source(test_account(&factory, 2048), true, false);
        let input = ValidatedScene::from_node_scene(original.scene);
        let target = input
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .id();
        let normals = [[0.0_f64, 0.0, 1.0]; 3];
        let edits = [SceneGeometryReplacement {
            normals: Some(VectorValues::F64(&normals)),
            remove_tangents: true,
            ..SceneGeometryReplacement::new(target)
        }];
        let (output, evidence) = run(&input, &edits, false, None).unwrap();
        assert_eq!(evidence.retained_members(), 1);
        let SceneEditEvidence::Selection(evidence) = evidence else {
            panic!("selected evidence")
        };
        let row = evidence.target(0).unwrap();
        assert!(row.changed());
        assert!(row.removed_tangent());
        assert!(row.normal_attribute_index().is_some());
        assert!(row.corner_origins().is_none());
        assert!(row.face_offsets().is_none());
        if evidence_first {
            drop(evidence);
            assert!(output.primitive(target.rebind(output.generation())).is_ok());
            drop(output);
            drop(input);
            drop(original.report);
        } else {
            let output_generation = output.generation();
            drop(output);
            drop(input);
            drop(original.report);
            assert_eq!(factory.snapshot().live_accounts(), 1);
            assert_eq!(
                evidence.target(0).unwrap().output_target().generation(),
                output_generation
            );
            drop(evidence);
        }
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }
}

#[test]
fn an_empty_lowered_target_keeps_the_real_face_endpoint_without_a_corner_buffer() {
    let factory = test_factory();
    let original = source(test_account(&factory, 2048), false, false);
    let input = ValidatedScene::from_node_scene(original.scene);
    let target = input
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .nth(2)
        .unwrap()
        .id();
    let edits = [SceneGeometryReplacement {
        origins: Some(SceneTriangleOrigins {
            triangles: &[],
            face_offsets: &[0],
        }),
        ..SceneGeometryReplacement::new(target)
    }];
    let (output, evidence) = run(&input, &edits, false, None).unwrap();
    assert_eq!(evidence.retained_members(), 2);
    let SceneEditEvidence::Selection(evidence) = evidence else {
        panic!("selected evidence")
    };
    let row = evidence.target(0).unwrap();
    assert!(row.changed());
    assert!(row.lowered());
    assert_eq!(row.source_corner_count(), 0);
    assert_eq!(row.source_face_count(), 0);
    assert_eq!(row.output_corner_count(), 0);
    assert_eq!(row.output_face_count(), 0);
    assert_eq!(row.corner_origins(), Some([].as_slice()));
    assert_eq!(row.face_offsets(), Some([0].as_slice()));
    assert!(evidence.target(1).is_none());
    drop(output);
    drop(input);
    drop(original.report);
    assert_eq!(
        evidence.target(0).unwrap().face_offsets(),
        Some([0].as_slice())
    );
    drop(evidence);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn selected_construction_keeps_the_exact_core_work_ceiling() {
    let factory = test_factory();
    let original = source(test_account(&factory, 2048), false, false);
    let input = ValidatedScene::from_node_scene(original.scene);
    let generation = input.generation();
    let baseline = input.as_node_scene().lineage().account().snapshot();
    let targets: Vec<_> = input
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .map(|p| p.id())
        .collect();
    let normals = [[1.0_f64, 0.0, 0.0]; 6];
    let edits = [
        SceneGeometryReplacement {
            origins: Some(SceneTriangleOrigins {
                triangles: &[[0, 1, 2], [1, 3, 2]],
                face_offsets: &[0, 1, 2],
            }),
            normals: Some(VectorValues::F64(&normals)),
            ..SceneGeometryReplacement::new(targets[0])
        },
        SceneGeometryReplacement {
            origins: Some(SceneTriangleOrigins {
                triangles: &[[1, 2, 0], [2, 3, 0]],
                face_offsets: &[0, 1, 2],
            }),
            normals: Some(VectorValues::F64(&normals)),
            ..SceneGeometryReplacement::new(targets[1])
        },
    ];
    let work_started = std::cell::Cell::new(0);
    let execute = |maximum| {
        let (mut operation, policy, _) =
            direct_scene_edit_operation(&input, OperationControl::default());
        let mut mappings = operation
            .with_action_execution(|execution| {
                SceneGeometryPlanStorage::try_new(execution, policy.scratch_dimension, edits.len())
            })
            .unwrap();
        let result =
            operation.with_output_execution_from(input.as_node_scene().lineage(), |execution| {
                let before = execution.consumed_work()?;
                work_started.set(before);
                let built = SceneEditTransaction::geometry(
                    &input,
                    &edits,
                    mappings.scratch(),
                    SceneValidationLimits::default().with_max_work(maximum),
                )
                .build(execution)?;
                let work = execution.consumed_work()?.checked_sub(before).unwrap();
                drop(built);
                Ok::<_, SceneEditRejection<TestDimension>>(work)
            });
        drop(mappings);
        drop(
            operation
                .finish_without_output(Some(0x5343_1201), final_progress())
                .unwrap(),
        );
        let after = input.as_node_scene().lineage().account().snapshot();
        assert_eq!(after.live_retained_bytes(), baseline.live_retained_bytes());
        assert_eq!(
            after.live_retained_allocations(),
            baseline.live_retained_allocations()
        );
        assert_eq!(input.generation(), generation);
        result
    };
    let work = execute(u64::MAX).unwrap();
    assert!(work > 0);
    assert_eq!(execute(work).unwrap(), work);
    let rejected = execute(work - 1).unwrap_err();
    assert!(
        matches!(rejected, SceneEditRejection::Runtime(StoreRuntimeError::Ledger(
            baozi_operation::LedgerCause::LimitExceeded {
                class: baozi_operation::CounterClass::Attempted,
                dimension: TestDimension::Work,
                value,
                limit,
            }
        )) if value == work_started.get() + work && limit == work_started.get() + work - 1),
        "rejected={rejected:?}, work={work}, start={}",
        work_started.get(),
    );
    drop(input);
    drop(original.report);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn evidence_capacity_denial_keeps_the_source_and_original_ledger_cause() {
    use baozi_operation::{
        DimensionPolicy, LedgerCause, StorePreparationFailureClass, StoreTerminalCause,
    };

    let factory = test_factory();
    let original = source(test_account(&factory, 2048), false, false);
    let input = ValidatedScene::from_node_scene(original.scene);
    let generation = input.generation();
    let baseline = input.as_node_scene().lineage().account().snapshot();
    let geometry = input.as_node_scene().read_geometry();
    let directory = std::ptr::from_ref(geometry.directory.as_ref());
    let fields = std::ptr::from_ref(geometry.fields.as_ref());
    let original_bits = f64_bits(geometry);
    let target = input
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .id();
    let edits = [SceneGeometryReplacement {
        origins: Some(SceneTriangleOrigins {
            triangles: &[[0, 1, 2], [1, 3, 2]],
            face_offsets: &[0, 1, 2],
        }),
        ..SceneGeometryReplacement::new(target)
    }];
    let (mut operation, policy, evidence_dimension) =
        direct_scene_edit_operation(&input, OperationControl::default());
    let mut mappings = operation
        .with_action_execution(|execution| {
            execution.tighten_dimension_policy(
                evidence_dimension,
                DimensionPolicy::reservable_bytes(8 << 20, 8 << 20, 0),
            )?;
            SceneGeometryPlanStorage::try_new(execution, policy.scratch_dimension, edits.len())
        })
        .unwrap();
    let result = build_direct_scene_edit(
        SceneEditTransaction::geometry(
            &input,
            &edits,
            mappings.scratch(),
            SceneValidationLimits::default(),
        ),
        &mut operation,
        evidence_dimension,
    );
    let cause = match result {
        Ok(_) => panic!("evidence backing must fit its admitted byte role"),
        Err(cause) => cause,
    };
    assert!(matches!(
        cause,
        SceneEditRejection::Runtime(StoreRuntimeError::Ledger(LedgerCause::LimitExceeded {
            dimension: TestDimension::OutcomeEvidence,
            ..
        }))
    ));
    drop(mappings);
    let completed = operation
        .finish_without_output(Some(cause.stable_code()), final_progress())
        .unwrap();
    assert!(completed.output.is_none());
    assert!(
        matches!(completed.terminal_cause, StoreTerminalCause::Failure(cause) if cause.class() == StorePreparationFailureClass::Ledger)
    );
    assert_eq!(input.generation(), generation);
    let geometry = input.as_node_scene().read_geometry();
    assert_eq!(std::ptr::from_ref(geometry.directory.as_ref()), directory);
    assert_eq!(std::ptr::from_ref(geometry.fields.as_ref()), fields);
    assert_eq!(f64_bits(geometry), original_bits);
    assert_eq!(
        input.primitive(target).unwrap().topology(),
        TopologyKind::TriangleStrip
    );
    drop(completed);
    let after = input.as_node_scene().lineage().account().snapshot();
    assert_eq!(after.live_retained_bytes(), baseline.live_retained_bytes());
    assert_eq!(
        after.live_retained_allocations(),
        baseline.live_retained_allocations()
    );
    let (mut sibling, policy, evidence_dimension) =
        direct_scene_edit_operation(&input, OperationControl::default());
    let mut mappings = sibling
        .with_action_execution(|execution| {
            SceneGeometryPlanStorage::try_new(execution, policy.scratch_dimension, edits.len())
        })
        .unwrap();
    let candidate = build_direct_scene_edit(
        SceneEditTransaction::geometry(
            &input,
            &edits,
            mappings.scratch(),
            SceneValidationLimits::default(),
        ),
        &mut sibling,
        evidence_dimension,
    )
    .unwrap();
    drop(mappings);
    let completed = candidate
        .complete_direct(sibling, final_progress())
        .unwrap();
    assert_eq!(completed.terminal_cause, StoreTerminalCause::Success);
    assert!(completed.control_cause.is_none());
    let (scene, _) = completed.output.as_ref().unwrap();
    assert!(
        input
            .as_node_scene()
            .account()
            .is_same_account(scene.as_node_scene().account())
    );
    drop(completed);
    let after = input.as_node_scene().account().snapshot();
    assert_eq!(after.live_retained_bytes(), baseline.live_retained_bytes());
    assert_eq!(
        after.live_retained_allocations(),
        baseline.live_retained_allocations()
    );
    assert_eq!(input.generation(), generation);
    assert_eq!(
        input.primitive(target).unwrap().topology(),
        TopologyKind::TriangleStrip
    );
    drop(input);
    drop(original.report);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn final_cancellation_drops_retained_remaps_before_the_terminal_snapshot() {
    use baozi_operation::{CancellationOrigin, CancellationSignal, ControlCause};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    struct Stop(Arc<AtomicBool>);
    impl CancellationSignal for Stop {
        fn is_cancelled(&self) -> bool {
            self.0.load(Ordering::Relaxed)
        }
    }
    let factory = test_factory();
    let original = source(test_account(&factory, 2048), false, false);
    let input = ValidatedScene::from_node_scene(original.scene);
    let generation = input.generation();
    let baseline = input.as_node_scene().lineage().account().snapshot();
    let geometry = input.as_node_scene().read_geometry();
    let directory = std::ptr::from_ref(geometry.directory.as_ref());
    let fields = std::ptr::from_ref(geometry.fields.as_ref());
    let original_bits = f64_bits(geometry);
    let target = input
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .id();
    let edits = [SceneGeometryReplacement {
        origins: Some(SceneTriangleOrigins {
            triangles: &[[0, 1, 2], [1, 3, 2]],
            face_offsets: &[0, 1, 2],
        }),
        ..SceneGeometryReplacement::new(target)
    }];
    let stop = Arc::new(AtomicBool::new(false));
    let (mut operation, policy, evidence_dimension) = direct_scene_edit_operation(
        &input,
        OperationControl::default().with_cancellation(Stop(Arc::clone(&stop))),
    );
    let mut mappings = operation
        .with_action_execution(|execution| {
            SceneGeometryPlanStorage::try_new(execution, policy.scratch_dimension, edits.len())
        })
        .unwrap();
    let candidate = build_direct_scene_edit(
        SceneEditTransaction::geometry(
            &input,
            &edits,
            mappings.scratch(),
            SceneValidationLimits::default(),
        ),
        &mut operation,
        evidence_dimension,
    )
    .unwrap();
    drop(mappings);
    stop.store(true, Ordering::Relaxed);
    let completed = candidate
        .complete_direct(operation, final_progress())
        .unwrap();
    assert!(completed.output.is_none());
    assert!(matches!(
        completed.control_cause,
        Some(ControlCause::Cancelled {
            origin: CancellationOrigin::Signal
        })
    ));
    let evidence = completed
        .snapshot
        .as_ref()
        .dimension(evidence_dimension)
        .unwrap();
    assert!(evidence.peak_live_bytes() > 0);
    assert_eq!(evidence.current_live_bytes(), 0);
    assert_eq!(input.generation(), generation);
    let geometry = input.as_node_scene().read_geometry();
    assert_eq!(std::ptr::from_ref(geometry.directory.as_ref()), directory);
    assert_eq!(std::ptr::from_ref(geometry.fields.as_ref()), fields);
    assert_eq!(f64_bits(geometry), original_bits);
    assert_eq!(
        input.primitive(target).unwrap().topology(),
        TopologyKind::TriangleStrip
    );
    drop(completed);
    let after = input.as_node_scene().lineage().account().snapshot();
    assert_eq!(after.live_retained_bytes(), baseline.live_retained_bytes());
    assert_eq!(
        after.live_retained_allocations(),
        baseline.live_retained_allocations()
    );
    drop(input);
    drop(original.report);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}
