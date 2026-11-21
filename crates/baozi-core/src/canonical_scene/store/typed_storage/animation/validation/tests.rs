use super::*;
use crate::canonical_scene::store::production::input::animation::{
    AnimationChannelAuthoring, AnimationClipAuthoring, AnimationCurveAuthoring,
};
use crate::canonical_scene::store::production::input::deformation::MorphTargetIdentity;
use crate::canonical_scene::store::production::input::geometry::AuthoringRange;
use crate::canonical_scene::store::production::input::{NodeLocalId, Presence};
use crate::canonical_scene::store::typed_storage::deformation::{
    StoredLogicalMorph, StoredMeshInstanceDeformation, StoredMorphDefinition,
};
use crate::canonical_scene::store::typed_storage::geometry::fixtures::{
    GeometryFixtureData, GeometryFixtures,
};
use crate::canonical_scene::store::typed_storage::{
    StoredLogicalMesh, StoredLogicalMeshIndex, StoredMeshInstance, StoredNode, StoredNodeIndex,
};
use crate::entity::AuthoredTransform;
use crate::math::Mat4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Interrupted(u64);

#[derive(Default)]
struct Control {
    completed: u64,
    reject_before: Option<u64>,
    omit_before: Option<u64>,
}

impl TypedStorageValidationControl for Control {
    type Error = Interrupted;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<Option<R>, Self::Error> {
        if self.reject_before == Some(self.completed) {
            return Err(Interrupted(self.completed));
        }
        if self.omit_before == Some(self.completed) {
            return Ok(None);
        }
        let result = action();
        self.completed += 1;
        Ok(Some(result))
    }
}

struct Fixture {
    storage: AnimationStorage,
    nodes: NodeStorage,
    geometry: GeometryStorage,
    deformation: DeformationStorage,
}

impl Fixture {
    fn validate(
        &self,
        control: &mut Control,
    ) -> Result<Result<bool, AnimationRelationError>, Interrupted> {
        let mut marks = [0; 11];
        self.storage.validate_relations(
            control,
            &self.nodes,
            &self.geometry,
            &self.deformation,
            &mut AnimationValidationScratch::new(&mut marks),
        )
    }
}

fn fixture() -> Fixture {
    fixture_with_geometry(|_| {})
}

fn fixture_with_geometry(change: impl FnOnce(&mut GeometryFixtureData)) -> Fixture {
    let node = |transform, children| StoredNode {
        children,
        parent: StoredNodeIndex(0),
        transform,
        name: None,
        camera: None,
        light: None,
    };
    let trs = StoredTransform::from_authored(AuthoredTransform::identity_trs());
    let nodes = NodeStorage {
        nodes: vec![
            node(StoredTransform::Synthetic, TableRange::new(0, 3)),
            node(trs, TableRange::new(3, 0)),
            node(
                StoredTransform::from_authored(
                    AuthoredTransform::try_matrix(Mat4::IDENTITY).unwrap(),
                ),
                TableRange::new(3, 0),
            ),
            node(trs, TableRange::new(3, 0)),
        ],
        children: vec![StoredNodeIndex(1), StoredNodeIndex(2), StoredNodeIndex(3)],
        names: Vec::new(),
    };
    let mut geometry = GeometryFixtureData {
        logical_meshes: vec![
            StoredLogicalMesh {
                primitives: TableRange::new(0, 0),
                name: None,
            },
            StoredLogicalMesh {
                primitives: TableRange::new(0, 0),
                name: None,
            },
        ],
        primitives: Vec::new(),
        mesh_instances: vec![
            StoredMeshInstance {
                owner_node: StoredNodeIndex(1),
                logical_mesh: StoredLogicalMeshIndex(1),
            },
            StoredMeshInstance {
                owner_node: StoredNodeIndex(3),
                logical_mesh: StoredLogicalMeshIndex(0),
            },
        ],
        names: Vec::new(),
    };
    change(&mut geometry);
    let geometry = GeometryFixtures::new().finish(geometry).data;
    let instance = StoredMeshInstanceDeformation {
        skin: None,
        morph_weights: None,
    };
    let deformation = DeformationStorage {
        skins: Vec::new(),
        logical_morphs: vec![
            StoredLogicalMorph {
                definitions: TableRange::new(0, 2),
                default_weights: TableRange::new(0, 2),
            },
            StoredLogicalMorph {
                definitions: TableRange::new(2, 0),
                default_weights: TableRange::new(2, 0),
            },
        ],
        morph_definitions: vec![
            StoredMorphDefinition {
                logical_mesh: StoredLogicalMeshIndex(0),
                target_ordinal: 0,
                stable_identity: MorphTargetIdentity::new(1),
                name: None,
            },
            StoredMorphDefinition {
                logical_mesh: StoredLogicalMeshIndex(0),
                target_ordinal: 1,
                stable_identity: MorphTargetIdentity::new(0),
                name: None,
            },
        ],
        primitives: Vec::new(),
        morph_targets: Vec::new(),
        morph_deltas: Vec::new(),
        mesh_instances: vec![instance, instance],
        joints: Vec::new(),
        inverse_bind_matrices: Vec::new(),
        names: Vec::new(),
        influence_vertex_offsets: Vec::new(),
        influence_joints: Vec::new(),
        influence_weights: Vec::new(),
        influence_source_orders: Vec::new(),
        morph_weights: vec![0.0, 0.0],
        morph_values: Vec::new(),
        morph_sparse_indices: Vec::new(),
    };
    let mut storage = empty();
    storage.names = "λtail".as_bytes().to_vec();
    storage.clips = vec![
        StoredAnimationClip {
            source_index: 2,
            name: Some(TextRange(TableRange::new(0, 2))),
            duration: f64::from_bits(1.0_f64.to_bits() + 1),
            time_domain: AnimationTimeDomain::Seconds,
            channels: TableRange::new(0, 3),
        },
        StoredAnimationClip {
            source_index: 6,
            name: Some(TextRange(TableRange::new(2, 0))),
            duration: 2.5,
            time_domain: AnimationTimeDomain::Frames { rate: 24.5 },
            channels: TableRange::new(3, 2),
        },
        StoredAnimationClip {
            source_index: 9,
            name: None,
            duration: -0.0,
            time_domain: AnimationTimeDomain::Ticks { rate: None },
            channels: TableRange::new(5, 0),
        },
        StoredAnimationClip {
            source_index: 17,
            name: Some(TextRange(TableRange::new(2, 4))),
            duration: f64::MAX,
            time_domain: AnimationTimeDomain::Ticks {
                rate: Some(f64::from_bits(1)),
            },
            channels: TableRange::new(5, 1),
        },
    ];
    channel(
        &mut storage,
        3,
        StoredAnimationTarget::NodeTranslation(StoredNodeIndex(1)),
        AnimationInterpolation::Linear,
        &[1.0, f64::from_bits(1.0_f64.to_bits() + 1)],
        &[1.0, -0.0, 3.0, 4.0, 5.0, 6.0],
        None,
    );
    channel(
        &mut storage,
        8,
        StoredAnimationTarget::NodeRotation(StoredNodeIndex(3)),
        AnimationInterpolation::CubicSpline,
        &[0.0, 2.0_f64.powi(-60)],
        &[0.0, -0.0, 0.0, 1.0, -0.0, 0.0, -0.0, -1.0],
        Some((
            &[2.0, -3.0, 4.0, 5.0, 0.0, 7.0, 0.0, 0.0],
            &[0.0, 0.0, -0.0, 0.0, 2.0, 0.0, 0.0, 0.0],
        )),
    );
    channel(
        &mut storage,
        10,
        StoredAnimationTarget::MeshInstanceMorphWeights(StoredMeshInstanceIndex(1)),
        AnimationInterpolation::Step,
        &[0.0, 2.0],
        &[-1.0, 2.0, -0.0, 0.5],
        None,
    );
    channel(
        &mut storage,
        13,
        StoredAnimationTarget::NodeTranslation(StoredNodeIndex(1)),
        AnimationInterpolation::CubicSpline,
        &[0.25],
        &[2.0, 3.0, 4.0],
        Some((&[1.0, 2.0, 3.0], &[-1.0, -2.0, -3.0])),
    );
    channel(
        &mut storage,
        16,
        StoredAnimationTarget::NodeScale(StoredNodeIndex(3)),
        AnimationInterpolation::Step,
        &[0.0, 1.0],
        &[-2.0, -0.0, 0.0, 1.0, 2.0, 3.0],
        None,
    );
    channel(
        &mut storage,
        23,
        StoredAnimationTarget::NodeRotation(StoredNodeIndex(3)),
        AnimationInterpolation::Linear,
        &[f64::from_bits(1)],
        &[0.0, 0.0, 1.0, 0.0],
        None,
    );
    Fixture {
        storage,
        nodes,
        geometry,
        deformation,
    }
}

#[allow(clippy::too_many_arguments)]
fn channel(
    storage: &mut AnimationStorage,
    source_index: u32,
    target: StoredAnimationTarget,
    interpolation: AnimationInterpolation,
    times: &[f64],
    values: &[f32],
    tangents: Option<(&[f32], &[f32])>,
) {
    let time_track = storage.time_tracks.len() as u32;
    storage.time_tracks.push(append(&mut storage.times, times));
    let values = append(&mut storage.values, values);
    let (in_tangents, out_tangents) = match tangents {
        Some((input, output)) => (
            Some(append(&mut storage.in_tangents, input)),
            Some(append(&mut storage.out_tangents, output)),
        ),
        None => (None, None),
    };
    let curve = storage.curves.len() as u32;
    storage.curves.push(StoredAnimationCurve {
        time_track,
        first_channel: storage.channels.len() as u32,
        kind: target.kind(),
        interpolation,
        values,
        in_tangents,
        out_tangents,
    });
    storage.channels.push(StoredAnimationChannel {
        source_index,
        target,
        curve,
        pre_extrapolation: AnimationExtrapolation::Repeat,
        post_extrapolation: AnimationExtrapolation::SourceDefault,
    });
}

fn append<T: Copy>(pool: &mut Vec<T>, values: &[T]) -> TableRange<T> {
    let start = pool.len();
    pool.extend_from_slice(values);
    TableRange::new(start, values.len())
}

fn empty() -> AnimationStorage {
    AnimationStorage {
        clips: Vec::new(),
        channels: Vec::new(),
        curves: Vec::new(),
        time_tracks: Vec::new(),
        times: Vec::new(),
        values: Vec::new(),
        in_tangents: Vec::new(),
        out_tangents: Vec::new(),
        names: Vec::new(),
    }
}

fn authored_clips(storage: &AnimationStorage) -> Vec<AnimationClipAuthoring<'static>> {
    storage
        .clips
        .iter()
        .map(|clip| {
            AnimationClipAuthoring::new(
                clip.source_index,
                clip.duration,
                clip.time_domain,
                AuthoringRange::new(
                    u32::try_from(clip.channels.start()).unwrap(),
                    u32::try_from(clip.channels.len()).unwrap(),
                ),
            )
        })
        .collect()
}

fn authored_channels(storage: &AnimationStorage) -> Vec<AnimationChannelAuthoring> {
    // This fixture's actual mapping is local [0, 1, 2] -> canonical [2, 3, 1].
    // Producer identities are deliberately different from canonical-minus-one.
    let node = |index: StoredNodeIndex| {
        NodeLocalId::new(match index.0 {
            1 => 2,
            2 => 0,
            3 => 1,
            _ => panic!("unexpected fixture target"),
        })
    };
    storage
        .channels
        .iter()
        .map(|channel| {
            let target = match channel.target {
                StoredAnimationTarget::NodeTranslation(index) => {
                    AnimationTargetAuthoring::NodeTranslation(node(index))
                }
                StoredAnimationTarget::NodeRotation(index) => {
                    AnimationTargetAuthoring::NodeRotation(node(index))
                }
                StoredAnimationTarget::NodeScale(index) => {
                    AnimationTargetAuthoring::NodeScale(node(index))
                }
                StoredAnimationTarget::MeshInstanceMorphWeights(index) => {
                    AnimationTargetAuthoring::MeshInstanceMorphWeights(index.0)
                }
            };
            AnimationChannelAuthoring::new(
                channel.source_index,
                target,
                channel.curve,
                channel.pre_extrapolation,
                channel.post_extrapolation,
            )
        })
        .collect()
}

fn authored_curves(storage: &AnimationStorage) -> Vec<AnimationCurveAuthoring<'_>> {
    storage
        .curves
        .iter()
        .map(|curve| {
            AnimationCurveAuthoring::new(
                curve.time_track,
                curve.kind,
                curve.interpolation,
                curve.values.get(&storage.values).unwrap(),
                curve.in_tangents.map_or(Presence::Absent, |range| {
                    Presence::Present(range.get(&storage.in_tangents).unwrap())
                }),
                curve.out_tangents.map_or(Presence::Absent, |range| {
                    Presence::Present(range.get(&storage.out_tangents).unwrap())
                }),
            )
        })
        .collect()
}

#[test]
fn relations_borrow_actual_owners_and_charge_only_clip_and_channel_actions() {
    let fixture = fixture();
    let mut control = Control::default();
    let allocation = allocation_counter::measure(|| {
        assert_eq!(fixture.validate(&mut control), Ok(Ok(true)));
    });
    assert_eq!(allocation.count_total, 0);
    assert_eq!(allocation.bytes_total, 0);
    assert_eq!(control.completed, 10);
}

#[test]
fn matrix_target_failure_recovers_original_local_node_after_canonical_reordering() {
    let mut fixture = fixture();
    fixture.storage.channels[4].target = StoredAnimationTarget::NodeScale(StoredNodeIndex(2));
    let error = fixture
        .validate(&mut Control::default())
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error,
        AnimationRelationError {
            clip: 1,
            channel: 1,
            kind: AnimationRelationErrorKind::MatrixAuthoredNodeTarget,
        }
    );
    let clips = authored_clips(&fixture.storage);
    let channels = authored_channels(&fixture.storage);
    let curves = authored_curves(&fixture.storage);
    assert!(matches!(
        error.into_authoring(AnimationAuthoringBatch::new(
            &clips,
            &channels,
            &curves,
            &[]
        )),
        Some(AnimationAuthoringSemanticError::MatrixAuthoredNodeTarget {
            clip: 1,
            channel: 1,
            node: 0,
        })
    ));
}

#[test]
fn targets_must_exist_in_the_actual_node_and_instance_owners() {
    let mut fixture = fixture();
    fixture.storage.channels[0].target = StoredAnimationTarget::NodeTranslation(StoredNodeIndex(4));
    assert_eq!(
        fixture.validate(&mut Control::default()).unwrap(),
        Err(AnimationRelationError {
            clip: 0,
            channel: 0,
            kind: AnimationRelationErrorKind::NodeTargetOutOfRange { node_count: 3 },
        })
    );
    fixture.storage.channels[0].target = StoredAnimationTarget::NodeTranslation(StoredNodeIndex(1));
    fixture.storage.channels[2].target =
        StoredAnimationTarget::MeshInstanceMorphWeights(StoredMeshInstanceIndex(2));
    let error = fixture
        .validate(&mut Control::default())
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error.kind,
        AnimationRelationErrorKind::MeshInstanceTargetOutOfRange {
            mesh_instance: 2,
            mesh_instance_count: 2,
        }
    );
    let clips = authored_clips(&fixture.storage);
    let channels = authored_channels(&fixture.storage);
    let curves = authored_curves(&fixture.storage);
    assert!(matches!(
        error.into_authoring(AnimationAuthoringBatch::new(
            &clips,
            &channels,
            &curves,
            &[]
        )),
        Some(
            AnimationAuthoringSemanticError::MeshInstanceTargetOutOfRange {
                clip: 0,
                channel: 2,
                mesh_instance: 2,
                mesh_instance_count: 2,
            }
        )
    ));
}

#[test]
fn morph_width_comes_from_the_target_instances_actual_logical_mesh_definitions() {
    let mut fixture = fixture();
    fixture.storage.channels[2].target =
        StoredAnimationTarget::MeshInstanceMorphWeights(StoredMeshInstanceIndex(0));
    let error = fixture
        .validate(&mut Control::default())
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error.kind,
        AnimationRelationErrorKind::MorphTargetWidthZero { mesh_instance: 0 }
    );
    let clips = authored_clips(&fixture.storage);
    let channels = authored_channels(&fixture.storage);
    let curves = authored_curves(&fixture.storage);
    assert!(matches!(
        error.into_authoring(AnimationAuthoringBatch::new(
            &clips,
            &channels,
            &curves,
            &[]
        )),
        Some(AnimationAuthoringSemanticError::MorphTargetWidthZero {
            clip: 0,
            channel: 2,
            mesh_instance: 0,
        })
    ));
    fixture.storage.channels[2].target =
        StoredAnimationTarget::MeshInstanceMorphWeights(StoredMeshInstanceIndex(1));
    fixture.deformation.logical_morphs[0].definitions = TableRange::new(0, 1);
    let error = fixture
        .validate(&mut Control::default())
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error.kind,
        AnimationRelationErrorKind::ValueShape {
            expected: 2,
            actual: 4
        }
    );
    let clips = authored_clips(&fixture.storage);
    let channels = authored_channels(&fixture.storage);
    let curves = authored_curves(&fixture.storage);
    assert!(matches!(
        error.into_authoring(AnimationAuthoringBatch::new(
            &clips,
            &channels,
            &curves,
            &[]
        )),
        Some(AnimationAuthoringSemanticError::ValueShape {
            clip: 0,
            channel: 2,
            expected: 2,
            actual: 4,
        })
    ));
}

#[test]
fn implicit_deformation_keeps_finite_morph_target_errors_and_node_relations() {
    let mut fixture = fixture();
    fixture.deformation.logical_morphs.clear();
    fixture.deformation.morph_definitions.clear();
    fixture.deformation.mesh_instances.clear();
    fixture.deformation.morph_weights.clear();
    for mesh_instance in [0, 1, 2] {
        fixture.storage.channels[2].target =
            StoredAnimationTarget::MeshInstanceMorphWeights(StoredMeshInstanceIndex(mesh_instance));
        let error = fixture
            .validate(&mut Control::default())
            .unwrap()
            .unwrap_err();
        let kind = if mesh_instance < 2 {
            AnimationRelationErrorKind::MorphTargetWidthZero { mesh_instance }
        } else {
            AnimationRelationErrorKind::MeshInstanceTargetOutOfRange {
                mesh_instance,
                mesh_instance_count: 2,
            }
        };
        assert_eq!(
            error,
            AnimationRelationError {
                clip: 0,
                channel: 2,
                kind,
            }
        );
        let clips = authored_clips(&fixture.storage);
        let channels = authored_channels(&fixture.storage);
        let curves = authored_curves(&fixture.storage);
        let error = error
            .into_authoring(AnimationAuthoringBatch::new(
                &clips,
                &channels,
                &curves,
                &[],
            ))
            .unwrap();
        if mesh_instance < 2 {
            assert!(matches!(
                error,
                AnimationAuthoringSemanticError::MorphTargetWidthZero {
                    clip: 0,
                    channel: 2,
                    mesh_instance: actual,
                } if actual == mesh_instance
            ));
        } else {
            assert!(matches!(
                error,
                AnimationAuthoringSemanticError::MeshInstanceTargetOutOfRange {
                    clip: 0,
                    channel: 2,
                    mesh_instance: 2,
                    mesh_instance_count: 2,
                }
            ));
        }
    }
    fixture.storage.clips.truncate(1);
    fixture.storage.clips[0].channels = TableRange::new(0, 2);
    fixture.storage.channels.truncate(2);
    assert_eq!(fixture.validate(&mut Control::default()), Ok(Ok(true)));
}

#[test]
fn trs_value_shape_uses_the_target_width_and_retains_typed_scalar_counts() {
    let mut fixture = fixture();
    fixture.storage = empty();
    fixture.storage.clips.push(StoredAnimationClip {
        source_index: 17,
        name: None,
        duration: 0.0,
        time_domain: AnimationTimeDomain::Seconds,
        channels: TableRange::new(0, 1),
    });
    channel(
        &mut fixture.storage,
        29,
        StoredAnimationTarget::NodeTranslation(StoredNodeIndex(1)),
        AnimationInterpolation::Linear,
        &[0.0],
        &[0.0, 0.0, 0.0, 1.0],
        None,
    );
    let error = fixture
        .validate(&mut Control::default())
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error.kind,
        AnimationRelationErrorKind::ValueShape {
            expected: 3,
            actual: 4
        }
    );
    let clips = authored_clips(&fixture.storage);
    let channels = authored_channels(&fixture.storage);
    let curves = authored_curves(&fixture.storage);
    assert!(matches!(
        error.into_authoring(AnimationAuthoringBatch::new(
            &clips,
            &channels,
            &curves,
            &[]
        )),
        Some(AnimationAuthoringSemanticError::ValueShape {
            clip: 0,
            channel: 0,
            expected: 3,
            actual: 4,
        })
    ));
}

#[test]
fn bindings_must_match_the_curve_kind_even_when_widths_agree() {
    let mut fixture = fixture();
    fixture.storage.curves[0].kind = AnimationCurveKind::Scale;
    let error = fixture
        .validate(&mut Control::default())
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error,
        AnimationRelationError {
            clip: 0,
            channel: 0,
            kind: AnimationRelationErrorKind::CurveTargetKindMismatch {
                curve_kind: AnimationCurveKind::Scale,
                target_kind: AnimationCurveKind::Translation,
            },
        },
    );
    let clips = authored_clips(&fixture.storage);
    let channels = authored_channels(&fixture.storage);
    let curves = authored_curves(&fixture.storage);
    assert!(matches!(
        error.into_authoring(AnimationAuthoringBatch::new(
            &clips,
            &channels,
            &curves,
            &[]
        )),
        Some(AnimationAuthoringSemanticError::CurveTargetKindMismatch {
            clip: 0,
            channel: 0,
            curve_kind: AnimationCurveKind::Scale,
            target_kind: AnimationCurveKind::Translation,
        }),
    ));
}

#[test]
fn duplicate_targets_retain_the_first_clip_local_channel_and_authored_target() {
    let mut fixture = fixture();
    // Earlier clips reuse the same target; only the two channels in clip 1 conflict.
    fixture.storage.channels[4].target = StoredAnimationTarget::NodeTranslation(StoredNodeIndex(1));
    fixture.storage.channels[4].curve = fixture.storage.channels[3].curve;
    let error = fixture
        .validate(&mut Control::default())
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error,
        AnimationRelationError {
            clip: 1,
            channel: 1,
            kind: AnimationRelationErrorKind::DuplicateTarget { first_channel: 0 },
        }
    );
    let clips = authored_clips(&fixture.storage);
    let channels = authored_channels(&fixture.storage);
    let curves = authored_curves(&fixture.storage);
    assert!(matches!(
        error.into_authoring(AnimationAuthoringBatch::new(&clips, &channels, &curves, &[])),
        Some(AnimationAuthoringSemanticError::DuplicateTarget {
            clip: 1,
            target: AnimationTargetAuthoring::NodeTranslation(node),
            first_channel: 0,
            duplicate_channel: 1,
        }) if node == NodeLocalId::new(2)
    ));
    assert!(
        error
            .into_authoring(AnimationAuthoringBatch::empty())
            .is_none()
    );
    fixture.storage.channels[4].target = StoredAnimationTarget::NodeScale(StoredNodeIndex(1));
    fixture.storage.channels[4].curve = 4;
    assert_eq!(fixture.validate(&mut Control::default()), Ok(Ok(true)));
}

#[test]
fn instances_sharing_one_logical_mesh_have_distinct_morph_targets() {
    let mut fixture = fixture_with_geometry(|geometry| {
        geometry.mesh_instances[0].logical_mesh = StoredLogicalMeshIndex(0)
    });
    fixture.storage = empty();
    fixture.storage.clips.push(StoredAnimationClip {
        source_index: 17,
        name: None,
        duration: 0.0,
        time_domain: AnimationTimeDomain::Seconds,
        channels: TableRange::new(0, 2),
    });
    channel(
        &mut fixture.storage,
        1,
        StoredAnimationTarget::MeshInstanceMorphWeights(StoredMeshInstanceIndex(0)),
        AnimationInterpolation::Linear,
        &[0.0],
        &[0.25, 0.75],
        None,
    );
    let first = fixture.storage.channels[0];
    let second = StoredAnimationChannel {
        source_index: 2,
        target: StoredAnimationTarget::MeshInstanceMorphWeights(StoredMeshInstanceIndex(1)),
        ..first
    };
    fixture.storage.channels.push(second);
    assert_eq!(fixture.validate(&mut Control::default()), Ok(Ok(true)));
    fixture.storage.channels.push(StoredAnimationChannel {
        source_index: 7,
        ..second
    });
    fixture.storage.clips[0].channels = TableRange::new(0, 3);
    assert_eq!(
        fixture.validate(&mut Control::default()).unwrap(),
        Err(AnimationRelationError {
            clip: 0,
            channel: 2,
            kind: AnimationRelationErrorKind::DuplicateTarget { first_channel: 1 },
        })
    );
}

#[test]
fn one_shared_mark_array_uses_actual_node_and_instance_indices_without_a_root_slot() {
    let mut fixture = fixture();
    fixture.nodes.nodes.push(fixture.nodes.nodes[3]);
    fixture.storage.channels[0].target = StoredAnimationTarget::NodeTranslation(StoredNodeIndex(4));
    let requirements = AnimationValidationScratchRequirements::try_new(
        fixture.storage.channels.len(),
        fixture.nodes.nodes.len(),
        fixture.geometry.mesh_instances().len(),
    )
    .unwrap();
    assert_eq!(requirements.target_marks, 14);
    let mut marks = [0; 14];
    let mut control = Control::default();
    assert_eq!(
        fixture.storage.validate_relations(
            &mut control,
            &fixture.nodes,
            &fixture.geometry,
            &fixture.deformation,
            &mut AnimationValidationScratch::new(&mut marks),
        ),
        Ok(Ok(true))
    );
    assert_eq!(control.completed, 10);
    assert_eq!(marks[9], 1);
    assert_eq!(marks[12], 0);
    assert_eq!(marks[13], 3);
}

#[test]
fn control_interruption_and_unexecuted_actions_are_distinct_from_semantic_failure() {
    let fixture = fixture();
    // The next action is the first channel relation, after the clip action completed.
    let mut interrupted = Control {
        reject_before: Some(1),
        ..Control::default()
    };
    assert_eq!(fixture.validate(&mut interrupted), Err(Interrupted(1)));
    assert_eq!(interrupted.completed, 1);
    let mut omitted = Control {
        omit_before: Some(1),
        ..Control::default()
    };
    assert_eq!(fixture.validate(&mut omitted), Ok(Ok(false)));
    assert_eq!(omitted.completed, 1);
    let mut omitted_clip = Control {
        omit_before: Some(0),
        ..Control::default()
    };
    assert_eq!(fixture.validate(&mut omitted_clip), Ok(Ok(false)));
}

#[test]
fn broken_private_ranges_and_synthetic_targets_remain_invariants() {
    let mut fixture = fixture();
    fixture.storage.curves[0].values = TableRange::new(usize::MAX, 3);
    let error = fixture
        .validate(&mut Control::default())
        .unwrap()
        .unwrap_err();
    assert_eq!(error.kind, AnimationRelationErrorKind::Invariant);
    assert!(
        error
            .into_authoring(AnimationAuthoringBatch::empty())
            .is_none()
    );
    fixture.storage.curves[0].values = TableRange::new(0, 6);
    fixture.storage.channels[0].target = StoredAnimationTarget::NodeTranslation(StoredNodeIndex(0));
    assert_eq!(
        fixture
            .validate(&mut Control::default())
            .unwrap()
            .unwrap_err()
            .kind,
        AnimationRelationErrorKind::Invariant
    );
}

#[test]
fn channel_free_storage_has_no_marks_or_payload_actions() {
    let dependencies = fixture();
    let mut storage = empty();
    let mut control = Control::default();
    let mut scratch = AnimationValidationScratch::new(&mut []);
    assert_eq!(
        storage.validate_relations(
            &mut control,
            &dependencies.nodes,
            &dependencies.geometry,
            &dependencies.deformation,
            &mut scratch,
        ),
        Ok(Ok(true))
    );
    assert_eq!(control.completed, 0);
    storage.names = b"named".to_vec();
    storage.clips.push(StoredAnimationClip {
        source_index: 12,
        name: Some(TextRange(TableRange::new(0, 5))),
        duration: -0.0,
        time_domain: AnimationTimeDomain::Ticks { rate: None },
        channels: TableRange::new(0, 0),
    });
    assert_eq!(
        storage.validate_relations(
            &mut control,
            &dependencies.nodes,
            &dependencies.geometry,
            &dependencies.deformation,
            &mut scratch,
        ),
        Ok(Ok(true))
    );
    assert_eq!(control.completed, 1);
    let requirements =
        AnimationValidationScratchRequirements::try_new(0, usize::MAX, usize::MAX).unwrap();
    assert_eq!(requirements.target_marks, 0);
    assert!(AnimationValidationScratchRequirements::try_new(1, 0, 2).is_none());
    assert!(AnimationValidationScratchRequirements::try_new(1, usize::MAX, 2).is_none());
}
