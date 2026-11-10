//! Exercise shared request composition and dependency refusal through the real core transaction.

use super::super::{
    FiniteSceneEditPublication, SceneEditEvidence, build_finite_scene_edit,
    publish_finite_scene_edit,
};
use super::*;
use crate::attribute::{AttributeDomain, AttributeSemantic};
use crate::canonical_scene::store::construction::node_scene::edit::tests::{
    finite_output_policy, finite_scene_edit_plans,
};
use crate::canonical_scene::store::construction::node_scene::tests::{
    profile_fixture, single_trs_batch, successful_parts, test_account, test_factory, test_limits,
};
use crate::canonical_scene::store::construction::node_scene::{
    NodeSceneSuccessParts, NodeSceneTestTransaction,
};
use crate::canonical_scene::store::construction::{
    SceneConstructionOwner, SceneConstructionPhase, SceneConstructionUnit, final_progress,
};
use crate::canonical_scene::store::production::*;
use crate::deform::MorphDeltaSemantic;
use crate::geometry::TopologyKind;
use crate::identity::SceneGenerationId;
use baozi_operation::__retained_store_integration::authority::{
    FiniteStoreInvocationRoot, RetainedStoreWriterPlan,
};
use baozi_operation::{OperationControl, RetainedStoreBatchLimits, RetainedStoreBlockTablePlan};

fn source(
    account: &baozi_operation::PhysicalStorageAccount,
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
    let mut invocation_root_1 =
        crate::canonical_scene::store::construction::SceneInvocationRoot::new();
    let draft = NodeSceneTestTransaction::with_account(
        &mut invocation_root_1,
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
            .publish_with_generation_source_for_test(SceneGenerationId::reserve)
            .unwrap(),
    )
}

struct FailAfter(u64);
impl TypedStorageBuildControl for FailAfter {
    type Error = StoreRuntimeError;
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
    let (ledger, start, dimensions, phases) = finite_scene_edit_plans(false);
    let policy = finite_output_policy(dimensions, phases);
    FiniteStoreInvocationRoot::<SceneConstructionOwner, SceneConstructionPhase, SceneConstructionUnit>::run_output_operation(
        OperationControl::default(), ledger, scene.as_node_scene().lineage().account(), start,
        |mut operation| {
            let mut mappings = operation.with_action_execution(policy.work_dimension, |execution| {
                SceneGeometryPlanStorage::try_new(execution, policy.phase, policy.scratch_dimension, edits.len())
            }).unwrap();
            let mut secondary = operation.with_action_execution(policy.work_dimension, |execution| {
                SceneGeometryPlanStorage::try_new(execution, policy.phase, policy.scratch_dimension, usize::from(replan))
            }).unwrap();
            let mut rejected = operation.with_action_execution(policy.work_dimension, |execution| {
                SceneGeometryPlanStorage::try_new(execution, policy.phase, policy.scratch_dimension, usize::from(replan))
            }).unwrap();
            let writer = RetainedStoreWriterPlan::new(policy.phase, policy.scratch_dimension, policy.retained_dimension, RetainedStoreBatchLimits::new(4, 4).unwrap());
            let evidence = RetainedStoreBlockTablePlan::new(writer, 3, 3).unwrap();
            let mut assembly = operation.try_output_assembly(policy, Some(evidence)).unwrap();
            let transaction = SceneEditTransaction::geometry(scene, edits, mappings.scratch(), OptionsDigest::sha256([91;32]), SceneValidationLimits::default());
            let candidate = match build_finite_scene_edit(transaction, &mut assembly, policy) {
                Ok(candidate) => { assert!(expected_rejection.is_none()); candidate },
                Err(cause) => {
                    match expected_rejection {
                        Some(false) => assert!(matches!(cause, SceneEditRejection::TangentDependency)),
                        Some(true) => assert!(matches!(cause, SceneEditRejection::MorphDependency { semantic: MorphDeltaSemantic::Tangent })),
                        None => panic!("unexpected selected rejection: {cause:?}"),
                    }
                    drop(mappings); drop(secondary); drop(rejected);
                    drop(assembly.reject(cause.stable_code()).unwrap().handoff());
                    return None;
                }
            };
            if replan {
                assembly.with_output_execution(policy, Some(scene.as_node_scene().lineage()), |execution| {
                    let b = GeometrySelectionPlan::try_new(scene.as_node_scene().read_geometry(), &edits[1..2], secondary.scratch(), execution).unwrap();
                    assert_eq!(target_words(b, 0)[11], 1);
                    assert_eq!(target_words(b, 0)[12], 18);
                    assert!(GeometrySelectionPlan::try_new(scene.as_node_scene().read_geometry(), &edits[1..2], rejected.scratch(), &mut FailAfter(5)).is_err());
                    Ok::<_, StoreRuntimeError>(())
                }).unwrap();
            }
            drop(mappings); drop(secondary); drop(rejected);
            let FiniteSceneEditPublication::Success(published) = publish_finite_scene_edit(candidate, assembly, final_progress()).unwrap() else { panic!("selected publication") };
            let (scene, evidence, _) = published.into_parts();
            Some((scene, evidence))
        },
    ).unwrap()
}

#[test]
fn evidence_writer_charges_real_fields_and_preserves_the_cancelled_origin_prefix() {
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

    for cancelled in [false, true] {
        let factory = test_factory();
        let account = test_account(&factory, 2048);
        let source = source(&account, false, false);
        let input = ValidatedScene::from_node_scene(source.scene);
        let baseline = account.snapshot();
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
        let polls = Arc::new(AtomicUsize::new(0));
        let at = Arc::new(AtomicUsize::new(usize::MAX));
        let (ledger, start, dimensions, phases) = finite_scene_edit_plans(false);
        // Keep scalar work separate from both fixture handle-share dimensions.
        let policy = baozi_operation::__retained_store_integration::authority::StoreOutputPolicy {
            work_dimension: dimensions[0],
            ..finite_output_policy(dimensions, phases)
        };
        let mut root = FiniteStoreInvocationRoot::<
            SceneConstructionOwner,
            SceneConstructionPhase,
            SceneConstructionUnit,
        >::new();
        let mut entry =
            baozi_operation::__retained_store_integration::authority::FiniteStoreEntry::new(
                &account,
            );
        let mut operation = root
            .bind_output(
                &mut entry,
                OperationControl::default().with_cancellation(Stop {
                    polls: Arc::clone(&polls),
                    at: Arc::clone(&at),
                }),
                ledger,
                start,
            )
            .unwrap()
            .attach()
            .unwrap();
        let mut mappings = operation
            .with_action_execution(policy.work_dimension, |execution| {
                SceneGeometryPlanStorage::try_new(
                    execution,
                    policy.phase,
                    policy.scratch_dimension,
                    edits.len(),
                )
            })
            .unwrap();
        let built = operation
            .with_output_execution(policy, Some(input.as_node_scene().lineage()), |execution| {
                SceneEditTransaction::geometry(
                    &input,
                    &edits,
                    mappings.scratch(),
                    OptionsDigest::sha256([92; 32]),
                    SceneValidationLimits::default(),
                )
                .build(execution)
            })
            .unwrap();
        let before_work = operation
            .with_action_execution::<_, StoreRuntimeError>(policy.work_dimension, |execution| {
                execution.work_counters(policy.work_dimension)
            })
            .unwrap();
        let writer = RetainedStoreWriterPlan::new(
            policy.phase,
            policy.scratch_dimension,
            policy.retained_dimension,
            RetainedStoreBatchLimits::new(4, 4).unwrap(),
        );
        let mut assembly = operation
            .try_output_assembly(
                policy,
                Some(RetainedStoreBlockTablePlan::new(writer, 3, 3).unwrap()),
            )
            .unwrap();
        let recipe =
            evidence::SceneEditEvidenceRecipe::new(built.facts, built.replacement).unwrap();
        polls.store(0, Ordering::Relaxed);
        if cancelled {
            at.store(5, Ordering::Relaxed);
        }
        let result = evidence::build_evidence(
            &mut assembly.ordinary(),
            &recipe,
            built.storage,
            policy.work_dimension,
        );
        if cancelled {
            assert!(matches!(
                result,
                Err(StoreRuntimeError::Control(ControlCause::Cancelled {
                    origin: CancellationOrigin::Signal
                }))
            ));
            assert_eq!(assembly.ordinary().outcome_evidence_len(), 0);
        } else {
            let receipt = result.unwrap();
            assert_eq!(receipt.origin_fields(), (7, 21));
            assert_eq!(assembly.ordinary().outcome_evidence_len(), 3);
        }
        drop(built);
        drop(mappings);
        let failure = assembly.reject(0x5343_1201).unwrap().handoff();
        drop(root);
        let work = failure.facts.dimension(policy.work_dimension).unwrap();
        let completed = work.consumed() - before_work.1;
        if cancelled {
            assert!(
                completed > 0 && completed < 7,
                "copied corner prefix: {completed}"
            );
            assert_eq!(work.attempted() - before_work.0, completed);
            let StoreTerminalCause::Failure(cause) = failure.facts.header().terminal_cause() else {
                panic!("the original control failure must survive cleanup")
            };
            assert_eq!(cause.class(), StorePreparationFailureClass::Control);
        } else {
            assert_eq!(completed, 7 + 21 + 24);
            assert_eq!(work.attempted() - before_work.0, completed);
        }
        assert_eq!(failure.fallback.value().code(), 23);
        drop(failure);
        assert_eq!(
            account.snapshot().live_retained_bytes(),
            baseline.live_retained_bytes()
        );
        assert_eq!(
            account.snapshot().live_retained_allocations(),
            baseline.live_retained_allocations()
        );
        assert_eq!(
            input.primitive(target).unwrap().topology(),
            TopologyKind::TriangleStrip
        );
        drop(input);
        drop(source.report);
        assert_eq!(account.snapshot().live_retained_allocations(), 0);
        assert!(!account.snapshot().poisoned());
    }
}

#[test]
fn shared_strip_fan_requests_survive_successful_and_rejected_secondary_plans_through_publication() {
    let factory = test_factory();
    let account = test_account(&factory, 2048);
    let source = source(&account, false, false);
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
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert!(!account.snapshot().poisoned());
}

#[test]
fn common_normal_change_refuses_preserved_tangent_and_its_morph_before_publication() {
    for morph in [false, true] {
        let factory = test_factory();
        let account = test_account(&factory, 2048);
        let source = source(&account, true, morph);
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
        let bits: Vec<_> = geometry.f64_values.iter().map(|v| v.to_bits()).collect();
        let morph_bits: Vec<_> = scene
            .as_node_scene()
            .read_deformation()
            .morph_values
            .iter()
            .map(|v| v.to_bits())
            .collect();
        let physical = account.snapshot();
        let mut edits = [SceneGeometryReplacement::new(target)];
        edits[0].normals = Some(VectorValues::F64(&[[1.0, 0.0, 0.0]; 3]));
        assert!(run(&scene, &edits, false, Some(morph)).is_none());
        assert_eq!(scene.generation(), generation);
        assert_eq!(
            scene
                .as_node_scene()
                .read_geometry()
                .f64_values
                .iter()
                .map(|v| v.to_bits())
                .collect::<Vec<_>>(),
            bits
        );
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
            account.snapshot().live_retained_bytes(),
            physical.live_retained_bytes()
        );
        assert_eq!(
            account.snapshot().live_retained_allocations(),
            physical.live_retained_allocations()
        );
        assert!(!account.snapshot().poisoned());
        drop(scene);
        drop(source.report);
        assert_eq!(account.snapshot().live_retained_bytes(), 0);
    }
}

#[test]
fn selected_unchanged_fan_and_empty_list_keep_source_lineage_and_final_identity() {
    let factory = test_factory();
    let account = test_account(&factory, 2048);
    let source = source(&account, false, false);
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
        for parent in output.owner_provenance(primitive.metadata_owner()).unwrap() {
            assert!(matches!(parent.kind(), crate::ProvenanceKindRef::Source(_)));
        }
    }
    drop(output);
    drop(evidence);
    drop(scene);
    drop(source.report);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert!(!account.snapshot().poisoned());
}

#[test]
fn selected_plan_rejects_an_equal_shape_foreign_geometry_before_profile_work() {
    let factory = test_factory();
    let account = test_account(&factory, 2048);
    let first = source(&account, false, false);
    let second = source(&account, false, false);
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
    let retained = account.snapshot();
    let mut profile_polls = 0;
    let result = BoundPendingNodeSceneEdit::try_selected_geometry(
        foreign.as_node_scene(),
        geometry,
        OptionsDigest::sha256([91; 32]),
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
        account.snapshot().live_retained_bytes(),
        retained.live_retained_bytes()
    );
    assert_eq!(
        account.snapshot().live_retained_allocations(),
        retained.live_retained_allocations()
    );
    drop(result);
    drop(input);
    drop(foreign);
    drop(first.report);
    drop(second.report);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert!(!account.snapshot().poisoned());
}
