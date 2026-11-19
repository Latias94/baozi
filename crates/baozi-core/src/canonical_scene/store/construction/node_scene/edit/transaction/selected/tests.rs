//! Exercise shared request composition and dependency refusal through the real core transaction.

use crate::canonical_scene::store::typed_storage::geometry::fixtures::{
    GeometryReplacementFixture as SceneGeometryReplacement, capture_geometry_fixtures,
};

use super::super::{SceneGeometrySelectionEvidence, materialize_geometry};
use super::SceneGeometryReplacement as CoreGeometryReplacement;
use super::*;
use crate::SceneValidationLimits;
use crate::attribute::{AttributeDomain, AttributeSemantic};
use crate::canonical_scene::store::construction::node_scene::edit::tests::{
    DEFAULT_EDIT_WORK_LIMIT, EditOperation, direct_scene_edit_operation, direct_scene_edit_runtime,
};
use crate::canonical_scene::store::construction::node_scene::tests::{
    profile_fixture, single_trs_batch, successful_parts, test_limits,
};
use crate::canonical_scene::store::construction::node_scene::{
    NodeSceneSuccessParts, NodeSceneTestTransaction,
};
use crate::canonical_scene::store::construction::{TestDimension, final_progress};
use crate::canonical_scene::store::production::*;
use crate::canonical_scene::store::typed_storage::build::TypedStorageBuildError;
use crate::canonical_scene::store::typed_storage::geometry::fixtures::f64_bits;
use crate::deform::MorphDeltaSemantic;
use crate::geometry::TopologyKind;
use crate::identity::SceneGenerationId;
use baozi_operation::OperationControl;

fn source(directions: bool, tangent_morph: bool) -> NodeSceneSuccessParts {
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
    let geometry = GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]);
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
        &geometry,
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
    let draft =
        NodeSceneTestTransaction::try_new(test_limits(), input, SceneValidationLimits::default())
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

#[test]
fn captured_selection_keeps_one_request_through_planning_and_evidence() {
    use std::cell::Cell;

    let source = source(false, false);
    let mut input = ValidatedScene::from_node_scene(source.scene);
    let targets: Vec<_> = input
        .meshes()
        .flat_map(|mesh| mesh.primitives().map(|primitive| primitive.id()))
        .take(2)
        .collect();
    let calls = Cell::new(0);
    let remove_tangents = Cell::new(false);
    let (mut operation, policy, evidence_dimension) =
        direct_scene_edit_operation(&mut input, OperationControl::default());
    let mut selection = operation
        .with_action_execution(|_, execution| {
            let mut remaining = targets.iter().copied();
            SceneGeometryPlanStorage::try_collect(execution, |execution| {
                let Some(target) = remaining.next() else {
                    return Ok(None);
                };
                calls.set(calls.get() + 1);
                let triangles = [[0, 1, 2], [1, 3, 2]];
                let face_offsets = [0, 1, 2];
                SceneGeometryReplacement {
                    origins: (target == targets[0]).then_some(SceneTriangleOrigins {
                        triangles: &triangles,
                        face_offsets: &face_offsets,
                    }),
                    remove_tangents: remove_tangents.get(),
                    ..SceneGeometryReplacement::new(target)
                }
                .admit(execution, policy.scratch_dimension)
                .map(Some)
            })
        })
        .unwrap();
    assert_eq!(calls.get(), 2);
    remove_tangents.set(true);
    for _ in 0..2 {
        let scratch = selection.scratch();
        assert!(
            scratch
                .replacements()
                .all(|replacement| !replacement.remove_tangents)
        );
        let origins = scratch.replacements().next().unwrap().origins().unwrap();
        assert_eq!(origins.triangles, &[[0, 1, 2], [1, 3, 2]]);
        assert_eq!(origins.face_offsets, &[0, 1, 2]);
    }
    let candidate = operation
        .build_geometry(selection, evidence_dimension)
        .unwrap()
        .expect("the selected edit changes geometry");
    assert_eq!(calls.get(), 2);

    let scratch_bytes = operation
        .operation
        .with_exclusive_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            execution
                .dimension_state(policy.scratch_dimension)
                .map(|state| state.live_bytes())
        })
        .unwrap();
    assert_eq!(scratch_bytes, 0);
    let completed = operation
        .complete_geometry(candidate, final_progress())
        .unwrap();
    let evidence = completed.evidence.unwrap();
    assert_eq!(evidence.field_effects(), GeometryFieldEffects::default());
    assert_eq!(evidence.remaps().len(), 1);
    assert_eq!(evidence.remaps().next().unwrap().input_target(), targets[0]);
    for target in targets {
        assert_eq!(
            evidence.resolve_primitive(&input, target).unwrap().id(),
            target.rebind(input.generation())
        );
    }
    assert_eq!(calls.get(), 2);
}

#[test]
fn foreign_heap_selection_rejects_before_building_the_receiving_scene() {
    let mut input = ValidatedScene::from_node_scene(source(true, false).scene);
    let mut donor = ValidatedScene::from_node_scene(source(true, false).scene);
    let generation = input.generation();
    let donor_generation = donor.generation();
    let target = input
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .id();
    let (mut payer, _, _) = direct_scene_edit_operation(&mut donor, OperationControl::default());
    let selection = payer
        .with_action_execution::<_, StoreRuntimeError<TestDimension>>(|_, execution| {
            let mut replacements = (0..2).map(|_| CoreGeometryReplacement {
                remove_tangents: true,
                ..CoreGeometryReplacement::new(target)
            });
            SceneGeometryPlanStorage::try_collect(execution, |_| Ok(replacements.next()))
        })
        .unwrap();
    let (mut receiver, _, dimension) =
        direct_scene_edit_operation(&mut input, OperationControl::default());
    let result = receiver.build_geometry(selection, dimension);
    assert!(matches!(
        result,
        Err(SceneEditRejection::Runtime(StoreRuntimeError::Ledger(
            baozi_operation::LedgerCause::OwnerMismatch
        )))
    ));
    drop(result);
    let completed = receiver
        .finish_without_output(Some(0x5343_1201), final_progress())
        .unwrap();
    assert!(completed.evidence.is_none());
    assert_eq!(completed.resources.consumed_work(), 0);
    let paid = payer.finish_without_output(None, final_progress()).unwrap();
    assert_eq!(
        paid.terminal_cause,
        baozi_operation::StoreTerminalCause::Success
    );
    assert_eq!(input.generation(), generation);
    assert_eq!(donor.generation(), donor_generation);
    assert!(
        input
            .primitive(target)
            .unwrap()
            .attribute(
                crate::AttributeSemanticRef::Tangent,
                AttributeDomain::Vertex
            )
            .is_some()
    );
}

#[test]
fn live_heap_selection_prevents_no_output_completion() {
    use baozi_operation::{LedgerCause, StoreCompletionError, StoreTerminalCause};

    let mut input = ValidatedScene::from_node_scene(source(true, false).scene);
    let generation = input.generation();
    let original_bits = f64_bits(input.as_node_scene().read_geometry());
    let target = input
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .id();
    let replacement = SceneGeometryReplacement {
        remove_tangents: true,
        ..SceneGeometryReplacement::new(target)
    };

    for hold_selection in [true, false] {
        let (mut operation, policy, _) =
            direct_scene_edit_operation(&mut input, OperationControl::default());
        let selection = operation
            .with_action_execution(|_, execution| {
                capture_geometry_fixtures(
                    execution,
                    policy.scratch_dimension,
                    [replacement; 2].into_iter(),
                )
            })
            .unwrap();
        if hold_selection {
            let result = operation.finish_without_output(None, final_progress());
            assert!(matches!(
                result,
                Err(StoreCompletionError::Ledger(LedgerCause::LiveReservationsRemain { bytes }))
                    if bytes > 0
            ));
            drop(selection);
        } else {
            drop(selection);
            let completed = operation
                .finish_without_output(None, final_progress())
                .unwrap();
            assert_eq!(completed.terminal_cause, StoreTerminalCause::Success);
            assert!(completed.evidence.is_none());
        }
        assert_eq!(input.generation(), generation);
        assert_eq!(
            f64_bits(input.as_node_scene().read_geometry()),
            original_bits
        );
    }
}

#[test]
fn capture_admits_heap_scratch_only_when_the_second_row_exists() {
    use baozi_operation::{
        CounterClass, DimensionPolicy, LedgerCause, StorePreparationFailureClass,
        StoreTerminalCause,
    };

    for count in [1, 2] {
        let mut input = ValidatedScene::from_node_scene(source(true, false).scene);
        let generation = input.generation();
        let (mut operation, policy, evidence_dimension) =
            direct_scene_edit_operation(&mut input, OperationControl::default());
        let captured = operation.with_action_execution::<_, StoreRuntimeError<TestDimension>>(
            |source, execution| {
                execution.tighten_dimension_policy(
                    policy.scratch_dimension,
                    DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, 0),
                )?;
                let target = source
                    .meshes()
                    .next()
                    .unwrap()
                    .primitives()
                    .next()
                    .unwrap()
                    .id();
                let mut replacements = (0..count).map(|_| CoreGeometryReplacement {
                    remove_tangents: true,
                    ..CoreGeometryReplacement::new(target)
                });
                SceneGeometryPlanStorage::try_collect(execution, |_| Ok(replacements.next()))
            },
        );
        if count == 1 {
            let candidate = operation
                .build_geometry(captured.unwrap(), evidence_dimension)
                .unwrap()
                .unwrap();
            let completed = operation
                .complete_geometry(candidate, final_progress())
                .unwrap();
            assert_eq!(completed.terminal_cause, StoreTerminalCause::Success);
            assert_eq!(
                completed.evidence.unwrap().field_effects().tangent_removals,
                1
            );
            assert_ne!(input.generation(), generation);
        } else {
            assert!(matches!(
                captured,
                Err(StoreRuntimeError::Ledger(LedgerCause::LimitExceeded {
                    dimension: TestDimension::ScratchBytes,
                    class: CounterClass::Live,
                    value,
                    limit: 0,
                })) if value > 0
            ));
            let completed = operation
                .finish_without_output(None, final_progress())
                .unwrap();
            assert!(matches!(
                completed.terminal_cause,
                StoreTerminalCause::Failure(cause)
                    if cause.class() == StorePreparationFailureClass::Ledger
            ));
            assert!(completed.evidence.is_none());
            assert_eq!(completed.resources.attempted_work(), 1);
            assert_eq!(completed.resources.consumed_work(), 1);
            assert_eq!(input.generation(), generation);
        }
    }
}

#[test]
fn genuine_noop_consumes_selection_and_keeps_the_original_generation() {
    use baozi_operation::DimensionPolicy;

    for mode in 0..3 {
        let mut input = ValidatedScene::from_node_scene(source(mode != 2, false).scene);
        let generation = input.generation();
        let target = input
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .id();
        let original_bits = f64_bits(input.as_node_scene().read_geometry());
        let (mut operation, policy, dimension) =
            direct_scene_edit_operation(&mut input, OperationControl::default());
        let selection = operation
            .with_action_execution::<_, StoreRuntimeError<TestDimension>>(|_, execution| {
                execution.tighten_dimension_policy(
                    policy.retained_dimension,
                    DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, 0),
                )?;
                let mut replacement = (mode != 0).then(|| CoreGeometryReplacement {
                    remove_tangents: mode == 2,
                    ..CoreGeometryReplacement::new(target)
                });
                SceneGeometryPlanStorage::try_collect(execution, |_| Ok(replacement.take()))
            })
            .unwrap();
        assert!(
            operation
                .build_geometry(selection, dimension)
                .unwrap()
                .is_none()
        );
        let completed = operation
            .finish_without_output(None, final_progress())
            .unwrap();
        assert_eq!(
            completed.terminal_cause,
            baozi_operation::StoreTerminalCause::Success
        );
        assert!(completed.evidence.is_none());
        assert_eq!(input.generation(), generation);
        assert_eq!(
            f64_bits(input.as_node_scene().read_geometry()),
            original_bits
        );
    }
}

#[test]
fn discarded_generated_candidate_leaves_source_intact_and_a_fresh_selection_publishes_once() {
    let mut input = ValidatedScene::from_node_scene(source(true, false).scene);
    let generation = input.generation();
    let target = input
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .id();
    let original_bits = f64_bits(input.as_node_scene().read_geometry());
    let (mut operation, policy, dimension) =
        direct_scene_edit_operation(&mut input, OperationControl::default());
    let edits = [SceneGeometryReplacement {
        normals: Some(VectorValues::F64(&[[0.0, 1.0, 0.0]; 3])),
        remove_tangents: true,
        ..SceneGeometryReplacement::new(target)
    }];
    let selection = operation
        .with_action_execution(|_, execution| {
            capture_geometry_fixtures(execution, policy.scratch_dimension, edits.iter().copied())
        })
        .unwrap();
    let discarded = operation
        .build_geometry(selection, dimension)
        .unwrap()
        .unwrap();
    drop(discarded);
    operation
        .with_action_execution::<_, StoreRuntimeError<TestDimension>>(|source, _| {
            assert_eq!(source.generation(), generation);
            assert_eq!(
                f64_bits(source.as_node_scene().read_geometry()),
                original_bits
            );
            Ok(())
        })
        .unwrap();
    let selection = operation
        .with_action_execution(|_, execution| {
            capture_geometry_fixtures(execution, policy.scratch_dimension, edits.iter().copied())
        })
        .unwrap();
    let candidate = operation
        .build_geometry(selection, dimension)
        .unwrap()
        .unwrap();
    let completed = operation
        .complete_geometry(candidate, final_progress())
        .unwrap();
    assert_eq!(
        completed.terminal_cause,
        baozi_operation::StoreTerminalCause::Success
    );
    let evidence = completed.evidence.unwrap();
    assert_ne!(input.generation(), generation);
    assert_eq!(
        evidence.field_effects(),
        GeometryFieldEffects {
            normal_writes: 1,
            normal_replacements: 1,
            tangent_removals: 1,
            ..Default::default()
        }
    );
    let primitive = evidence.resolve_primitive(&input, target).unwrap();
    let crate::AttributeData::DenseF64 { values, .. } =
        primitive.normals(AttributeDomain::Corner).unwrap().data()
    else {
        panic!("the freshly generated normals must be published");
    };
    assert_eq!(values, [0.0, 1.0, 0.0].repeat(3));
}

#[test]
fn producer_error_releases_storage_and_preserves_completed_prefix_work() {
    for (prefix_len, prefix_work) in [(1, 1), (2, 3)] {
        let source = source(false, false);
        let mut input = ValidatedScene::from_node_scene(source.scene);
        let generation = input.generation();
        let [strip, fan] = {
            let mesh = input.meshes().next().unwrap();
            let mut targets = mesh.primitives().map(|primitive| primitive.id());
            [targets.next().unwrap(), targets.next().unwrap()]
        };
        let edits = [
            SceneGeometryReplacement {
                origins: Some(SceneTriangleOrigins {
                    triangles: &[[0, 1, 2], [1, 3, 2]],
                    face_offsets: &[0, 1, 2],
                }),
                ..SceneGeometryReplacement::new(strip)
            },
            SceneGeometryReplacement {
                origins: Some(SceneTriangleOrigins {
                    triangles: &[[1, 2, 0], [2, 3, 0]],
                    face_offsets: &[0, 1, 2],
                }),
                ..SceneGeometryReplacement::new(fan)
            },
        ];
        let mut remaining = edits.iter().copied().take(prefix_len);
        let mut calls = 0;
        let (mut operation, policy, _) =
            direct_scene_edit_operation(&mut input, OperationControl::default());
        let mut recovered = operation
            .with_action_execution(|_, execution| {
                let rejected = SceneGeometryPlanStorage::try_collect(
                    execution,
                    |execution| -> Result<_, SceneEditRejection<TestDimension>> {
                        calls += 1;
                        let edit = remaining
                            .next()
                            .ok_or(SceneEditCompileError::InvalidSource)?;
                        Ok(Some(edit.admit(execution, policy.scratch_dimension)?))
                    },
                );
                assert!(matches!(
                    rejected,
                    Err(SceneEditRejection::Compile(
                        SceneEditCompileError::InvalidSource
                    ))
                ));
                assert_eq!(
                    execution.work_counters(policy.work_dimension)?,
                    (prefix_work, prefix_work)
                );
                let reservation = execution.reserve_retained(policy.scratch_dimension, 8 << 20)?;
                reservation.release_storage(());
                capture_geometry_fixtures(
                    execution,
                    policy.scratch_dimension,
                    std::iter::once(edits[0]),
                )
            })
            .unwrap();
        assert_eq!(calls, prefix_len + 1);
        let scratch = recovered.scratch();
        assert_eq!(scratch.replacements().len(), 1);
        assert_eq!(scratch.replacements().next().unwrap().target, strip);
        drop(recovered);
        let completed = operation
            .finish_without_output(None, final_progress())
            .unwrap();
        assert_eq!(
            completed.terminal_cause,
            baozi_operation::StoreTerminalCause::Success
        );
        assert!(completed.evidence.is_none());
        assert_eq!(completed.resources.attempted_work(), prefix_work + 1);
        assert_eq!(completed.resources.consumed_work(), prefix_work + 1);
        assert_eq!(input.generation(), generation);
        assert_eq!(
            input.primitive(strip).unwrap().topology(),
            TopologyKind::TriangleStrip
        );
    }
}

impl TypedStorageBuildControl for FailAfter {
    type Error = StoreRuntimeError<TestDimension>;
    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        if self.0 == 0 {
            return Err(StoreRuntimeError::ConstructionInvariantUnverified);
        }
        self.0 -= 1;
        Ok(action())
    }
    fn run_string_units<R>(
        &mut self,
        bytes: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, Self::Error> {
        if bytes == 0 {
            return Ok(action());
        }
        for _ in 1..bytes {
            self.run_unit(|| ())?;
        }
        self.run_unit(action)
    }
}

/// Drives only the existing production transaction/validation/handoff APIs. Secondary plans share
/// the input requests, but their separately charged scratch owners cannot alter the sealed A plan.
fn run(
    scene: &mut ValidatedScene,
    edits: &[SceneGeometryReplacement<'_>],
    replan: bool,
    expected_rejection: Option<bool>,
) -> Option<SceneGeometrySelectionEvidence> {
    let (mut operation, policy, evidence_dimension) =
        direct_scene_edit_operation(scene, OperationControl::default());
    let mappings = operation
        .with_action_execution(|_, execution| {
            capture_geometry_fixtures(execution, policy.scratch_dimension, edits.iter().copied())
        })
        .unwrap();
    let mut secondary = operation
        .with_action_execution(|_, execution| {
            capture_geometry_fixtures(
                execution,
                policy.scratch_dimension,
                edits.iter().copied().skip(1).take(usize::from(replan)),
            )
        })
        .unwrap();
    let mut rejected = operation
        .with_action_execution(|_, execution| {
            capture_geometry_fixtures(
                execution,
                policy.scratch_dimension,
                edits.iter().copied().skip(1).take(usize::from(replan)),
            )
        })
        .unwrap();
    let candidate = match operation.build_geometry(mappings, evidence_dimension) {
        Ok(candidate) => {
            assert!(expected_rejection.is_none());
            candidate.expect("the fixture requests an effective edit")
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
        let source = &*operation.input;
        operation
            .operation
            .with_output_execution(|execution| {
                let b = GeometrySelectionPlan::try_new(
                    source.as_node_scene().read_geometry(),
                    source.as_node_scene().read_deformation(),
                    source.generation(),
                    secondary.scratch(),
                    execution,
                )
                .unwrap();
                assert_eq!(b.remap_counts(), (1, 6, 3));
                // Deny the final actual planning action after the rest of the plan can run.
                let mut work = FailAfter(u64::MAX);
                GeometrySelectionPlan::try_new(
                    source.as_node_scene().read_geometry(),
                    source.as_node_scene().read_deformation(),
                    source.generation(),
                    secondary.scratch(),
                    &mut work,
                )
                .unwrap();
                assert!(work.0 < u64::MAX);
                assert!(matches!(
                    GeometrySelectionPlan::try_new(
                        source.as_node_scene().read_geometry(),
                        source.as_node_scene().read_deformation(),
                        source.generation(),
                        rejected.scratch(),
                        &mut FailAfter(u64::MAX - work.0 - 1),
                    ),
                    Err(GeometrySelectionPlanError::Build(
                        TypedStorageBuildError::Control(
                            StoreRuntimeError::ConstructionInvariantUnverified,
                        )
                    ))
                ));
                Ok::<_, StoreRuntimeError<TestDimension>>(())
            })
            .unwrap();
    }

    drop(secondary);
    drop(rejected);
    let completion = operation
        .complete_geometry(candidate, final_progress())
        .unwrap();
    assert_eq!(
        completion.terminal_cause,
        baozi_operation::StoreTerminalCause::Success
    );
    completion.evidence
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
        let source = source(false, false);
        let mut input = ValidatedScene::from_node_scene(source.scene);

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
            &mut input,
            OperationControl::default().with_cancellation(Stop {
                polls: Arc::clone(&polls),
                at: Arc::clone(&at),
            }),
        );
        let mut mappings = operation
            .with_action_execution(|_, execution| {
                capture_geometry_fixtures(
                    execution,
                    policy.scratch_dimension,
                    edits.iter().copied(),
                )
            })
            .unwrap();
        let source_input = &*operation.input;
        let built = operation
            .operation
            .with_output_execution(|execution| {
                materialize_geometry(source_input, mappings.scratch(), execution)
            })
            .unwrap()
            .expect("the lowered selection changes geometry");
        let before_work = operation
            .operation
            .with_action_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
                execution.work_counters(policy.work_dimension)
            })
            .unwrap();
        polls.store(0, Ordering::Relaxed);
        if cancelled {
            at.store(cancellation_at, Ordering::Relaxed);
        }
        let result = operation.operation.with_action_execution(|execution| {
            evidence::build_selection_remaps(execution, &built.plan, evidence_dimension)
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
            let buffers = result.unwrap();
            assert_eq!(buffers.as_ref().rows.len(), 2);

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
        let completed = finished.resources.consumed_work() - before_work.1;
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
        assert_eq!(
            finished.resources.attempted_work() - before_work.0,
            completed
        );
        drop(finished);

        assert_eq!(
            input.primitive(targets[0]).unwrap().topology(),
            TopologyKind::TriangleStrip
        );
        drop(input);
    }
}

#[test]
fn shared_strip_fan_requests_survive_successful_and_rejected_secondary_plans_through_publication() {
    let source = source(false, false);
    let mut scene = ValidatedScene::from_node_scene(source.scene);
    let ids: Vec<_> = scene
        .meshes()
        .flat_map(|m| m.primitives().map(|p| p.id()))
        .collect();
    let strip = [[0, 1, 2], [1, 3, 2]];
    let fan = [[1, 2, 0], [2, 3, 0]];
    let normals = [[0.0_f64, 0.0, 1.0]; 6];
    let unchanged_primitive =
        std::ptr::from_ref(&scene.as_node_scene().read_geometry().primitives()[2]);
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
    edits[0].normals = Some(VectorValues::F64(&normals));
    edits[1].normals = Some(VectorValues::F64(&normals));
    let generation = scene.generation();
    let evidence = run(&mut scene, &edits, true, None).unwrap();
    assert_ne!(scene.generation(), generation);
    assert_eq!(
        std::ptr::from_ref(&scene.as_node_scene().read_geometry().primitives()[2]),
        unchanged_primitive
    );
    assert_eq!(evidence.field_effects().normal_writes, 2);
    assert_eq!(evidence.field_effects().tangent_writes, 0);
    assert_eq!(evidence.remaps().len(), 2);
    for (index, (target, expected)) in evidence.remaps().zip([strip, fan]).enumerate() {
        assert_eq!(target.input_target(), ids[index]);
        assert_eq!(target.output_target().generation(), scene.generation());
        let primitive = evidence.resolve_primitive(&scene, ids[index]).unwrap();
        let normal = primitive.normals(AttributeDomain::Corner).unwrap().id();
        assert_eq!(normal, target.output_target().attribute(1));
        assert_eq!(
            scene.primitive(target.output_target()).unwrap().id(),
            primitive.id()
        );
        assert_eq!(
            scene.attribute(normal).unwrap().semantic(),
            crate::AttributeSemanticRef::Normal
        );
        assert!(matches!(
            scene.attribute(ids[index].attribute(1)),
            Err(crate::SceneLookupError::GenerationMismatch { .. })
        ));
        assert_eq!(target.corner_origins(), expected.as_flattened());
        assert_eq!(target.face_offsets(), [0, 1, 2]);
        assert_eq!(
            scene
                .primitive(target.output_target())
                .unwrap()
                .indices()
                .unwrap(),
            expected.as_flattened()
        );
    }
    drop(scene);
    let remap = evidence.remaps().nth(1).unwrap();
    assert_eq!(remap.corner_origins(), fan.as_flattened());
    assert_eq!(remap.face_offsets(), [0, 1, 2]);
    assert_eq!(
        remap.output_target(),
        ids[1].rebind(evidence.output_generation())
    );
    drop(evidence);
}

#[test]
fn earlier_shape_rejection_precedes_a_later_foreign_generation_and_preserves_the_source() {
    let original = source(false, false);
    let mut input = ValidatedScene::from_node_scene(original.scene);
    let generation = input.generation();
    let targets: Vec<_> = input
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .take(2)
        .map(|primitive| primitive.id())
        .collect();
    let geometry = input.as_node_scene().read_geometry();
    let original_bits = f64_bits(geometry);
    let fields = geometry.primitives()[0].field_backings();
    let edits = [
        SceneGeometryReplacement {
            origins: Some(SceneTriangleOrigins {
                triangles: &[[0, 1, 2], [1, 3, 2]],
                face_offsets: &[0, 1, 2],
            }),
            normals: Some(VectorValues::F64(&[[0.0, 0.0, 1.0]; 5])),
            ..SceneGeometryReplacement::new(targets[0])
        },
        SceneGeometryReplacement::new(targets[1].rebind(SceneGenerationId::allocate().unwrap())),
    ];
    let (mut operation, policy, evidence_dimension) =
        direct_scene_edit_operation(&mut input, OperationControl::default());
    let mappings = operation
        .with_action_execution(|_, execution| {
            capture_geometry_fixtures(execution, policy.scratch_dimension, edits.iter().copied())
        })
        .unwrap();
    let cause = match operation.build_geometry(mappings, evidence_dimension) {
        Ok(_) => panic!("five generated normals cannot cover six output corners"),
        Err(cause) => cause,
    };
    assert!(matches!(
        cause,
        SceneEditRejection::Runtime(StoreRuntimeError::ConstructionInvariantUnverified)
    ));

    let completed = operation
        .finish_without_output(Some(cause.stable_code()), final_progress())
        .unwrap();
    assert!(completed.evidence.is_none());
    // Two appends, one row move, one target resolution, one morph lookup, one descriptor
    // and two triangles.
    assert_eq!(completed.resources.attempted_work(), 8);
    assert_eq!(completed.resources.consumed_work(), 8);
    assert_eq!(input.generation(), generation);
    let geometry = input.as_node_scene().read_geometry();
    assert_eq!(f64_bits(geometry), original_bits);
    assert_eq!(geometry.primitives()[0].field_backings(), fields);
    assert_eq!(
        input.primitive(targets[0]).unwrap().topology(),
        TopologyKind::TriangleStrip
    );
    assert!(input.primitive(targets[1]).is_ok());
}

#[test]
fn common_normal_change_refuses_preserved_tangent_and_its_morph_before_publication() {
    for morph in [false, true] {
        let source = source(true, morph);
        let mut scene = ValidatedScene::from_node_scene(source.scene);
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
        let geometry_backing = geometry.primitives()[0].field_backings();
        let bits = f64_bits(geometry);
        let morph_bits: Vec<_> = scene
            .as_node_scene()
            .read_deformation()
            .morph_values
            .iter()
            .map(|v| v.to_bits())
            .collect();

        let mut edits = [SceneGeometryReplacement::new(target)];
        edits[0].normals = Some(VectorValues::F64(&[[1.0, 0.0, 0.0]; 3]));
        assert!(run(&mut scene, &edits, false, Some(morph)).is_none());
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
        assert_eq!(
            geometry_backing,
            scene.as_node_scene().read_geometry().primitives()[0].field_backings()
        );

        drop(scene);
    }
}

#[test]
fn selected_normal_edits_preserve_implicit_defaults_and_exact_position_payload() {
    let positions = [0.0_f64, -0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let mut attributes = [GeometryAttributeAuthoring::f64(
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
    let geometry = GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &instances);
    let deformation = DeformationAuthoringBatch::empty();
    let spatial = SpatialAuthoringBatch::new(&crate::SceneSpace::STANDARD_TARGET, &[], &[]);
    let appearance = AppearanceAuthoringBatch::empty();
    let animation = AnimationAuthoringBatch::empty();
    let profile = profile_fixture(
        spatial,
        single_trs_batch(),
        appearance,
        &geometry,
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
        NodeSceneTestTransaction::try_new(test_limits(), input, SceneValidationLimits::default())
            .unwrap()
            .finish_draft()
            .unwrap()
            .complete_with_generation_source_for_test(SceneGenerationId::reserve)
            .unwrap(),
    );
    let mut scene = ValidatedScene::from_node_scene(source.scene);
    let stored = scene.as_node_scene().read_deformation();
    assert!(stored.logical_morphs.is_empty());
    assert!(stored.primitives.is_empty());
    assert!(stored.mesh_instances.is_empty());
    let directory = scene
        .as_node_scene()
        .read_geometry()
        .logical_meshes()
        .as_ptr();
    let fields = scene.as_node_scene().read_geometry().primitives()[0].field_backings();
    let position_payload = std::ptr::from_ref(
        scene.as_node_scene().read_geometry().primitives()[0].attributes()[0]
            .payload
            .as_ref(),
    );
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
    let evidence = run(&mut scene, &edits, false, None).unwrap();
    assert_ne!(scene.generation(), generation);
    let stored = scene.as_node_scene().read_deformation();
    assert!(stored.logical_morphs.is_empty());
    assert!(stored.primitives.is_empty());
    assert!(stored.mesh_instances.is_empty());
    let geometry = scene.as_node_scene().read_geometry();
    assert_eq!(geometry.logical_meshes().as_ptr(), directory);
    assert_ne!(geometry.primitives()[0].field_backings(), fields);
    assert_eq!(
        std::ptr::from_ref(geometry.primitives()[0].attributes()[0].payload.as_ref()),
        position_payload
    );
    assert_eq!(evidence.field_effects().normal_writes, 1);
    assert_eq!(evidence.remaps().len(), 0);
    let output_target = evidence.resolve_primitive(&scene, target).unwrap().id();
    assert_eq!(output_target.generation(), scene.generation());

    let mesh = scene.meshes().next().unwrap();
    assert_eq!(mesh.morph_target_count(), 0);
    assert_eq!(mesh.morph_target_definitions().len(), 0);
    assert!(mesh.default_morph_weights().is_empty());
    let primitive = scene.primitive(output_target).unwrap();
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
    let instance = scene.mesh_instances().next().unwrap();
    assert!(instance.skin().is_none());
    assert!(instance.morph_weights().is_none());
    assert_eq!(instance.mesh().id(), mesh.id());
    assert!(matches!(
        scene.primitive(target),
        Err(crate::SceneLookupError::GenerationMismatch { .. })
    ));
    assert!(matches!(
        scene.mesh_instance(source_instance),
        Err(crate::SceneLookupError::GenerationMismatch { .. })
    ));
    drop(scene);
    assert_eq!(evidence.output_generation(), output_target.generation());
    assert_eq!(evidence.field_effects().normal_writes, 1);
    drop(evidence);
}

#[test]
fn selected_unchanged_fan_and_empty_list_keep_topology_and_final_identity() {
    let source = source(false, false);
    let mut scene = ValidatedScene::from_node_scene(source.scene);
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
    let evidence = run(&mut scene, &edits, false, None).unwrap();
    assert_eq!(evidence.remaps().len(), 1);
    assert_eq!(evidence.remaps().next().unwrap().input_target(), ids[0]);
    for (index, topology) in [
        (1, TopologyKind::TriangleFan),
        (2, TopologyKind::TriangleList),
    ] {
        let primitive = evidence.resolve_primitive(&scene, ids[index]).unwrap();
        assert_eq!(primitive.id().generation(), scene.generation());
        assert_eq!(primitive.topology(), topology);
    }
    drop(evidence);
    drop(scene);
}

#[test]
fn field_only_edit_accepts_zero_evidence_capacity_and_reports_owned_counts() {
    use baozi_operation::DimensionPolicy;

    for evidence_first in [false, true] {
        let original = source(true, false);
        let mut input = ValidatedScene::from_node_scene(original.scene);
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
        let (mut operation, policy, evidence_dimension) =
            direct_scene_edit_operation(&mut input, OperationControl::default());
        let mappings = operation
            .with_action_execution(|_, execution| {
                execution.tighten_dimension_policy(
                    evidence_dimension,
                    DimensionPolicy::reservable_bytes(8 << 20, 8 << 20, 0),
                )?;
                capture_geometry_fixtures(
                    execution,
                    policy.scratch_dimension,
                    edits.iter().copied(),
                )
            })
            .unwrap();
        let candidate = operation
            .build_geometry(mappings, evidence_dimension)
            .unwrap()
            .expect("the selected edit changes geometry");
        assert!(candidate.evidence.remaps.is_none());

        let finished = operation
            .complete_geometry(candidate, final_progress())
            .unwrap();
        let evidence = finished.evidence.unwrap();

        let effects = evidence.field_effects();
        assert_eq!(effects.normal_writes, 1);
        assert_eq!(effects.tangent_writes, 0);
        assert_eq!(effects.tangent_removals, 1);
        let primitive = evidence.resolve_primitive(&input, target).unwrap();
        let normal = primitive.normals(AttributeDomain::Corner).unwrap().id();
        assert_eq!(normal, primitive.id().attribute(1));
        assert_eq!(
            input.attribute(normal).unwrap().semantic(),
            crate::AttributeSemanticRef::Normal
        );
        assert_eq!(evidence.remaps().len(), 0);
        if evidence_first {
            drop(evidence);
            assert!(input.primitive(target.rebind(input.generation())).is_ok());
            drop(input);
        } else {
            let output_generation = input.generation();
            drop(input);

            assert_eq!(evidence.output_generation(), output_generation);
            assert_eq!(evidence.field_effects(), effects);
            drop(evidence);
        }
    }
}

#[test]
fn an_empty_lowered_target_keeps_the_real_face_endpoint_without_a_corner_buffer() {
    let original = source(false, false);
    let mut input = ValidatedScene::from_node_scene(original.scene);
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
    let evidence = run(&mut input, &edits, false, None).unwrap();

    let row = evidence.remaps().next().unwrap();
    assert_eq!(row.input_target(), target);
    assert_eq!(row.source_corner_count(), 0);
    assert!(row.corner_origins().is_empty());
    assert_eq!(row.face_offsets(), [0]);
    assert_eq!(evidence.remaps().len(), 1);
    drop(input);
    assert_eq!(evidence.remaps().next().unwrap().face_offsets(), [0]);
    drop(evidence);
}

#[test]
fn selected_construction_keeps_the_exact_core_work_ceiling() {
    let original = source(false, false);
    let mut input = ValidatedScene::from_node_scene(original.scene);
    let generation = input.generation();
    let original_bits = f64_bits(input.as_node_scene().read_geometry());
    let directory = std::ptr::from_ref(&input.as_node_scene().read_geometry().directory);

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
    let mut execute = |work_limit| {
        let (runtime, policy, evidence_dimension) =
            direct_scene_edit_runtime(OperationControl::default(), work_limit);
        let mut operation = EditOperation::from_operation(&mut input, runtime);
        operation
            .with_action_execution::<_, StoreRuntimeError<TestDimension>>(|_, execution| {
                execution.begin_action(1)?;
                execution.complete_action()
            })
            .unwrap();
        let mappings = operation
            .with_action_execution(|_, execution| {
                capture_geometry_fixtures(
                    execution,
                    policy.scratch_dimension,
                    edits.iter().copied(),
                )
            })
            .unwrap();
        let before = operation
            .with_action_execution::<_, StoreRuntimeError<TestDimension>>(|_, execution| {
                let (attempted, consumed) = execution.work_counters(policy.work_dimension)?;
                assert_eq!(attempted, consumed);
                Ok(consumed)
            })
            .unwrap();
        let result = operation
            .build_geometry(mappings, evidence_dimension)
            .map(drop);

        let completed = operation
            .finish_without_output(Some(0x5343_1201), final_progress())
            .unwrap();
        let consumed = completed.resources.consumed_work();
        assert!((before..=work_limit).contains(&consumed));
        assert!(completed.evidence.is_none());
        drop(completed);

        assert_eq!(input.generation(), generation);
        let geometry = input.as_node_scene().read_geometry();
        assert_eq!(std::ptr::from_ref(&geometry.directory), directory);
        assert_eq!(f64_bits(geometry), original_bits);
        assert_eq!(
            geometry.primitives()[0].topology,
            TopologyKind::TriangleStrip
        );
        assert_eq!(geometry.primitives()[1].topology, TopologyKind::TriangleFan);
        (before, consumed, result)
    };
    let (prefix, total, probe) = execute(DEFAULT_EDIT_WORK_LIMIT);
    probe.unwrap();
    assert!(prefix > 0);
    assert!(total > prefix);

    let (before, consumed, exact) = execute(total);
    exact.unwrap();
    assert_eq!(before, prefix);
    assert_eq!(consumed, total);

    for work_limit in [prefix, total - 1] {
        let (before, consumed, result) = execute(work_limit);
        assert_eq!(before, prefix);
        if work_limit == prefix {
            assert_eq!(consumed, prefix);
        }
        let rejected = result.unwrap_err();
        assert!(
            matches!(rejected, SceneEditRejection::Runtime(StoreRuntimeError::Ledger(
                baozi_operation::LedgerCause::LimitExceeded {
                    class: baozi_operation::CounterClass::Attempted,
                    dimension: TestDimension::Work,
                    value,
                    limit,
                }
            )) if value == work_limit + 1 && limit == work_limit),
            "rejected={rejected:?}, work_limit={work_limit}, prefix={prefix}",
        );
    }
    drop(input);
}

#[test]
fn evidence_capacity_denial_keeps_the_source_and_original_ledger_cause() {
    use baozi_operation::{
        CapacityPlan, DimensionPolicy, LedgerCause, StorePreparationFailureClass,
        StoreTerminalCause,
    };

    let bytes = [
        CapacityPlan::for_type::<super::super::evidence::TopologyRemapRow>(0, 0, 1),
        CapacityPlan::for_type::<u32>(0, 0, 6),
        CapacityPlan::for_type::<u32>(0, 0, 3),
    ]
    .map(|capacity| capacity.unwrap().envelope_delta_bytes().unwrap())
    .into_iter()
    .sum::<u64>();
    let original = source(false, false);
    let mut input = ValidatedScene::from_node_scene(original.scene);
    let generation = input.generation();

    let geometry = input.as_node_scene().read_geometry();
    let directory = std::ptr::from_ref(&geometry.directory);
    let primitive = std::ptr::from_ref(&geometry.primitives()[0]);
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
        direct_scene_edit_operation(&mut input, OperationControl::default());
    let mappings = operation
        .with_action_execution(|_, execution| {
            execution.tighten_dimension_policy(
                evidence_dimension,
                DimensionPolicy::reservable_bytes(8 << 20, 8 << 20, bytes - 1),
            )?;
            capture_geometry_fixtures(execution, policy.scratch_dimension, edits.iter().copied())
        })
        .unwrap();
    let result = operation.build_geometry(mappings, evidence_dimension);
    let cause = match result {
        Ok(_) => panic!("evidence backing must fit its admitted byte role"),
        Err(cause) => cause,
    };
    assert!(matches!(
        cause,
        SceneEditRejection::Runtime(StoreRuntimeError::Ledger(LedgerCause::LimitExceeded {
            dimension: TestDimension::OutcomeEvidence,
            value,
            limit,
            ..
        })) if value == bytes && limit == bytes - 1
    ));

    let completed = operation
        .finish_without_output(Some(cause.stable_code()), final_progress())
        .unwrap();
    assert!(completed.evidence.is_none());
    assert!(
        matches!(completed.terminal_cause, StoreTerminalCause::Failure(cause) if cause.class() == StorePreparationFailureClass::Ledger)
    );
    assert_eq!(input.generation(), generation);
    let geometry = input.as_node_scene().read_geometry();
    assert_eq!(std::ptr::from_ref(&geometry.directory), directory);
    assert_eq!(std::ptr::from_ref(&geometry.primitives()[0]), primitive);
    assert_eq!(f64_bits(geometry), original_bits);
    assert_eq!(
        input.primitive(target).unwrap().topology(),
        TopologyKind::TriangleStrip
    );
    drop(completed);

    let (mut sibling, policy, evidence_dimension) =
        direct_scene_edit_operation(&mut input, OperationControl::default());
    let mappings = sibling
        .with_action_execution(|_, execution| {
            execution.tighten_dimension_policy(
                evidence_dimension,
                DimensionPolicy::reservable_bytes(8 << 20, 8 << 20, bytes),
            )?;
            capture_geometry_fixtures(execution, policy.scratch_dimension, edits.iter().copied())
        })
        .unwrap();
    let candidate = sibling
        .build_geometry(mappings, evidence_dimension)
        .unwrap()
        .expect("the selected edit changes geometry");

    let completed = sibling
        .complete_geometry(candidate, final_progress())
        .unwrap();
    assert_eq!(completed.terminal_cause, StoreTerminalCause::Success);
    assert!(completed.control_cause.is_none());
    let evidence = completed.evidence.as_ref().unwrap();
    assert_ne!(input.generation(), generation);
    let row = evidence.remaps().next().unwrap();
    assert_eq!(row.input_target(), target);
    assert_eq!(row.output_target().generation(), input.generation());
    assert_eq!(row.corner_origins(), [0, 1, 2, 1, 3, 2]);
    assert_eq!(row.face_offsets(), [0, 1, 2]);
    assert_eq!(
        input.primitive(row.output_target()).unwrap().topology(),
        TopologyKind::TriangleList
    );
    drop(completed);

    assert_ne!(input.generation(), generation);
    assert!(matches!(
        input.primitive(target),
        Err(crate::SceneLookupError::GenerationMismatch { .. })
    ));
    drop(input);
}

#[test]
fn final_cancellation_releases_retained_remaps_and_preserves_the_source() {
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
    let original = source(false, false);
    let mut input = ValidatedScene::from_node_scene(original.scene);
    let generation = input.generation();

    let geometry = input.as_node_scene().read_geometry();
    let directory = std::ptr::from_ref(&geometry.directory);
    let primitive = std::ptr::from_ref(&geometry.primitives()[0]);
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
    let mut completed = None;
    let released = allocation_counter::measure(|| {
        let (mut operation, policy, evidence_dimension) = direct_scene_edit_operation(
            &mut input,
            OperationControl::default().with_cancellation(Stop(Arc::clone(&stop))),
        );
        let mappings = operation
            .with_action_execution(|_, execution| {
                capture_geometry_fixtures(
                    execution,
                    policy.scratch_dimension,
                    edits.iter().copied(),
                )
            })
            .unwrap();
        let candidate = operation
            .build_geometry(mappings, evidence_dimension)
            .unwrap()
            .expect("the selected edit changes geometry");

        let evidence_bytes = operation
            .operation
            .with_exclusive_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
                execution
                    .dimension_state(evidence_dimension)
                    .map(|state| state.live_bytes())
            })
            .unwrap();
        assert!(evidence_bytes > 0);
        stop.store(true, Ordering::Relaxed);
        let finished = operation
            .complete_geometry(candidate, final_progress())
            .unwrap();
        assert!(finished.resources.peak_live_bytes() >= evidence_bytes);
        completed = Some(finished);
    });
    let completed = completed.unwrap();
    assert!(completed.evidence.is_none());
    assert!(matches!(
        completed.control_cause,
        Some(ControlCause::Cancelled {
            origin: CancellationOrigin::Signal
        })
    ));
    assert_eq!(released.count_current, 0);
    assert_eq!(released.bytes_current, 0);

    assert_eq!(input.generation(), generation);
    let geometry = input.as_node_scene().read_geometry();
    assert_eq!(std::ptr::from_ref(&geometry.directory), directory);
    assert_eq!(std::ptr::from_ref(&geometry.primitives()[0]), primitive);
    assert_eq!(f64_bits(geometry), original_bits);
    assert_eq!(
        input.primitive(target).unwrap().topology(),
        TopologyKind::TriangleStrip
    );
    drop(completed);

    drop(input);
}
