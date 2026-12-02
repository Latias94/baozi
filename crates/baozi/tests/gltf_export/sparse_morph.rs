use baozi::eval::{SceneEvaluator, ScenePose};
use baozi_core::{AnimationClipId, AnimationExtrapolation};

use super::*;

const INSTANCE: MeshInstanceId = MeshInstanceId(0);
const QUARTERS: [f64; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];

fn track(
    target_index: u32,
    interpolation: AnimationInterpolation,
    times: &[f64],
    values: &[f32],
) -> AnimationChannel {
    AnimationChannel::new(
        AnimationTarget::SparseMorphWeight {
            instance: INSTANCE,
            target_index,
        },
        interpolation,
        times.to_vec(),
        AnimationValues::Scalar(values.to_vec()),
    )
}

fn scene(channels: Vec<AnimationChannel>) -> Scene {
    let mut primitive = primitive();
    for delta in [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]] {
        primitive
            .morph_deltas
            .push(
                MorphTargetDeltas::default().with_positions(Some(MorphDelta::Sparse {
                    indices: vec![0],
                    values: vec![delta],
                })),
            );
    }
    let mut scene = triangle_scene(primitive);
    let mesh = &mut scene.meshes[0];
    mesh.morph_targets = vec![MorphTargetInfo::default(); 3];
    mesh.default_morph_weights = vec![0.25, 0.5, 0.375];
    scene.add_animation(AnimationClip::new(1.0, channels));
    scene
}

fn assert_pose_parity(source: &Scene, copy: &Scene, times: &[f64]) {
    let eval = SceneEvaluator::new();
    let mut expected = ScenePose::from_rest(source).unwrap();
    let mut actual = ScenePose::from_rest(copy).unwrap();
    for &t in times {
        eval.evaluate_clip(source, AnimationClipId(0), t, &mut expected)
            .unwrap();
        eval.evaluate_clip(copy, AnimationClipId(0), t, &mut actual)
            .unwrap();
        let expected = expected.morph_weights(INSTANCE).unwrap();
        let actual = actual.morph_weights(INSTANCE).unwrap();
        assert_eq!(expected.len(), actual.len());
        for (index, (&a, &b)) in expected.iter().zip(actual).enumerate() {
            assert!((a - b).abs() <= 1e-5, "target {index} at {t}: {a} != {b}");
        }
    }
}

fn assert_channel(glb: &[u8], interpolation: &str) {
    let document = assert_glb(glb);
    let animation = &document["animations"][0];
    assert_eq!(animation["channels"].as_array().unwrap().len(), 1);
    assert_eq!(animation["channels"][0]["target"]["path"], "weights");
    assert_eq!(animation["samplers"].as_array().unwrap().len(), 1);
    assert_eq!(animation["samplers"][0]["interpolation"], interpolation);
}

fn only_morph(clip: &AnimationClip) -> &AnimationChannel {
    let [channel] = clip.channels.as_slice() else {
        panic!("expected one combined morph channel: {:?}", clip.channels);
    };
    assert_eq!(
        channel.target,
        AnimationTarget::MeshInstanceMorphWeights(INSTANCE)
    );
    channel
}

#[test]
fn independent_linear_morph_weights_round_trip_in_strict_mode() {
    let mut scene = scene(vec![
        track(
            1,
            AnimationInterpolation::Linear,
            &[0.25, 0.75],
            &[0.75, 0.25],
        ),
        track(
            0,
            AnimationInterpolation::Linear,
            &[0.0, 0.5, 1.0],
            &[0.0, 0.75, 0.5],
        ),
    ]);
    scene[INSTANCE].morph_weights = Some(vec![0.0, 0.0, 0.625]);
    let name = "linear-morph.glb";
    let (glb, report) = exporter().export_to_bytes(name, &scene).unwrap();
    assert!(report.diagnostics.is_empty());
    assert_channel(&glb, "LINEAR");
    let copy = validate_gltf_output(name, &glb);
    assert_eq!(copy.animations[0].duration, 1.0);
    assert_eq!(only_morph(&copy.animations[0]).timestamps, QUARTERS);
    assert_pose_parity(&scene, &copy, &QUARTERS);
    // Exercise interpolation on the union and both tracks' clamped intervals.
    assert_pose_parity(&scene, &copy, &[-0.125, 0.125, 0.375, 0.625, 0.875, 1.125]);
}

#[test]
fn independent_step_morph_weights_round_trip_in_strict_mode() {
    let scene = scene(vec![
        track(0, AnimationInterpolation::Step, &[0.0, 0.5], &[0.0, 0.75]),
        track(
            1,
            AnimationInterpolation::Step,
            &[0.25, 0.75, 1.0],
            &[0.75, 0.25, 0.5],
        ),
    ]);
    let name = "step-morph.glb";
    let (glb, report) = exporter().export_to_bytes(name, &scene).unwrap();
    assert!(report.diagnostics.is_empty());
    assert_channel(&glb, "STEP");
    let copy = validate_gltf_output(name, &glb);
    assert_eq!(only_morph(&copy.animations[0]).timestamps, QUARTERS);
    assert_pose_parity(&scene, &copy, &QUARTERS);
    assert_pose_parity(&scene, &copy, &[0.125, 0.375, 0.625, 0.875]);
}

#[test]
fn identical_cubic_morph_timelines_round_trip_with_exact_tangents() {
    let scene = scene(vec![
        track(
            0,
            AnimationInterpolation::CubicSpline,
            &[0.0, 1.0],
            &[0.0, 0.25, 2.0, -1.0, 0.5, 0.0],
        ),
        track(
            1,
            AnimationInterpolation::CubicSpline,
            &[0.0, 1.0],
            &[0.0, 0.75, -2.0, 1.0, 0.25, 0.0],
        ),
    ]);
    let name = "cubic-morph.glb";
    let (glb, report) = exporter().export_to_bytes(name, &scene).unwrap();
    assert!(report.diagnostics.is_empty());
    assert_channel(&glb, "CUBICSPLINE");
    let copy = validate_gltf_output(name, &glb);
    let channel = only_morph(&copy.animations[0]);
    assert_eq!(channel.timestamps, [0.0, 1.0]);
    assert_eq!(
        channel.values,
        AnimationValues::MorphWeights {
            target_count: 3,
            #[rustfmt::skip]
            values: vec![
                0.0,  0.0, 0.0, 0.25, 0.75, 0.375, 2.0, -2.0, 0.0,
               -1.0,  1.0, 0.0, 0.5,  0.25, 0.375, 0.0,  0.0, 0.0,
            ],
        }
    );
    assert_pose_parity(&scene, &copy, &QUARTERS);
}

#[test]
fn a_single_cubic_key_is_a_constant_morph_track() {
    let scene = scene(vec![track(
        0,
        AnimationInterpolation::CubicSpline,
        &[1.0],
        &[-1.0, 0.25, 2.0],
    )]);
    let name = "constant-morph.glb";
    let (glb, report) = exporter().export_to_bytes(name, &scene).unwrap();
    assert!(report.diagnostics.is_empty());
    assert_channel(&glb, "STEP");
    assert_pose_parity(&scene, &validate_gltf_output(name, &glb), &QUARTERS);
}

fn resampled(name: &str, scene: &Scene, diagnostics: &[&str]) -> Scene {
    let error = exporter().export_to_bytes(name, scene).unwrap_err();
    assert_eq!(error.code(), "gltf.animation_morph_resample");
    let (glb, report) = Exporter::default().export_to_bytes(name, scene).unwrap();
    assert_eq!(
        report
            .diagnostics
            .iter()
            .map(|item| item.code)
            .collect::<Vec<_>>(),
        diagnostics
    );
    assert_channel(&glb, "LINEAR");
    validate_gltf_output(name, &glb)
}

#[test]
fn mixed_step_linear_morph_weights_report_resampling_and_keep_step_edges() {
    let scene = scene(vec![
        track(
            0,
            AnimationInterpolation::Step,
            &[0.0, 0.5, 1.0],
            &[0.0, 1.0, 0.0],
        ),
        track(1, AnimationInterpolation::Linear, &[0.0, 1.0], &[0.0, 1.0]),
    ]);
    let copy = resampled(
        "mixed-morph.glb",
        &scene,
        &["gltf.animation_morph_resample"],
    );
    assert_pose_parity(&scene, &copy, &QUARTERS);
    assert_pose_parity(
        &scene,
        &copy,
        &[
            f64::from(0.5_f32.next_down()),
            f64::from(1.0_f32.next_down()),
        ],
    );
}

#[test]
fn differing_cubic_morph_timelines_report_resampling_and_sample_hermite_curves() {
    let scene = scene(vec![
        track(
            0,
            AnimationInterpolation::CubicSpline,
            &[0.0, 1.0],
            &[0.0, 0.25, 2.0, -1.0, 0.5, 0.0],
        ),
        track(
            1,
            AnimationInterpolation::CubicSpline,
            &[0.25, 0.75],
            &[0.0, 0.75, -2.0, 1.0, 0.25, 0.0],
        ),
    ]);
    let copy = resampled(
        "hermite-morph.glb",
        &scene,
        &["gltf.animation_morph_resample"],
    );
    let channel = only_morph(&copy.animations[0]);
    assert!(channel.timestamps.len() > QUARTERS.len());
    assert_pose_parity(&scene, &copy, &channel.timestamps);
}

#[test]
fn bezier_morph_weights_report_resampling_and_non_clamp_extrapolation() {
    let tracks = vec![
        track(
            0,
            AnimationInterpolation::Bezier,
            &[0.25, 0.75],
            &[0.0, 0.25, 0.75, 1.0, 0.5, 0.0],
        ),
        track(
            1,
            AnimationInterpolation::Linear,
            &[0.0, 1.0],
            &[0.25, 0.75],
        ),
    ];
    let mut authored = scene(tracks);
    authored.animations[0].channels[0].extrapolation = AnimationExtrapolation::Repeat;
    let copy = resampled(
        "bezier-morph.glb",
        &authored,
        &[
            "gltf.animation_morph_resample",
            "gltf.animation_extrapolation",
        ],
    );
    let channel = only_morph(&copy.animations[0]);
    assert!(channel.timestamps.len() > QUARTERS.len());
    assert_pose_parity(&authored, &copy, &channel.timestamps);
}

#[test]
fn sparse_morph_keys_that_round_to_the_same_float_keep_the_clip() {
    let authored = scene(vec![
        track(
            0,
            AnimationInterpolation::Linear,
            &[0.0, 0.5, 1.0],
            &[0.0, 0.75, 1.0],
        ),
        track(
            1,
            AnimationInterpolation::Linear,
            &[0.25, 0.5 + f64::EPSILON, 0.75],
            &[0.25, 0.5, 0.75],
        ),
    ]);
    let name = "colliding-morph-keys.glb";
    assert_eq!(
        exporter()
            .export_to_bytes(name, &authored)
            .unwrap_err()
            .code(),
        "gltf.animation_time_precision"
    );
    let (glb, report) = Exporter::default()
        .export_to_bytes(name, &authored)
        .unwrap();
    assert_eq!(report.diagnostics.len(), 1, "{:?}", report.diagnostics);
    assert_eq!(report.diagnostics[0].code, "gltf.animation_time_precision");
    let copy = validate_gltf_output(name, &glb);
    assert_eq!(only_morph(&copy.animations[0]).timestamps, QUARTERS);
    assert_pose_parity(&authored, &copy, &QUARTERS);
}

#[test]
fn cubic_morph_keys_collapsing_to_one_float_keep_the_last_sample() {
    let authored = scene(vec![track(
        0,
        AnimationInterpolation::CubicSpline,
        &[0.5, 0.5 + f64::EPSILON],
        &[0.0, 0.125, 2.0, -1.0, 0.75, 0.0],
    )]);
    let name = "collapsed-cubic-morph.glb";
    assert_eq!(
        exporter()
            .export_to_bytes(name, &authored)
            .unwrap_err()
            .code(),
        "gltf.animation_time_precision"
    );
    let (glb, report) = Exporter::default()
        .export_to_bytes(name, &authored)
        .unwrap();
    let codes: Vec<_> = report.diagnostics.iter().map(|item| item.code).collect();
    assert_eq!(
        codes,
        ["gltf.animation_time_precision", "gltf.animation_duration"],
        "{:?}",
        report.diagnostics
    );
    assert_channel(&glb, "STEP");
    let copy = validate_gltf_output(name, &glb);
    let channel = only_morph(&copy.animations[0]);
    assert_eq!(channel.timestamps, [0.5]);
    assert_eq!(
        channel.values,
        AnimationValues::MorphWeights {
            target_count: 3,
            values: vec![0.75, 0.5, 0.375],
        }
    );
}

#[test]
fn sparse_morph_union_samples_linear_continuation_and_ping_pong_turns() {
    let mut ping_pong = track(
        0,
        AnimationInterpolation::Linear,
        &[0.25, 0.375],
        &[0.125, 0.25],
    );
    ping_pong.extrapolation = AnimationExtrapolation::PingPong;
    let mut linear = track(
        1,
        AnimationInterpolation::Linear,
        &[0.375, 0.625],
        &[0.375, 0.625],
    );
    linear.extrapolation = AnimationExtrapolation::Linear;
    let authored = scene(vec![
        ping_pong,
        linear,
        track(2, AnimationInterpolation::Linear, &[0.0, 1.0], &[0.0, 1.0]),
    ]);
    let copy = resampled(
        "extrapolated-morph.glb",
        &authored,
        &[
            "gltf.animation_morph_resample",
            "gltf.animation_extrapolation",
        ],
    );
    let channel = only_morph(&copy.animations[0]);
    assert_eq!(
        channel.timestamps,
        (0..=8).map(|i| f64::from(i) / 8.0).collect::<Vec<_>>()
    );
    assert_pose_parity(
        &authored,
        &copy,
        &(0..=16).map(|i| f64::from(i) / 16.0).collect::<Vec<_>>(),
    );
}

#[test]
fn sparse_morph_union_keeps_repeat_seams_and_reversed_step_edges() {
    let mut repeat = track(
        0,
        AnimationInterpolation::Linear,
        &[0.375, 0.625],
        &[0.125, 0.875],
    );
    repeat.extrapolation = AnimationExtrapolation::Repeat;
    let mut ping_pong = track(
        1,
        AnimationInterpolation::Step,
        &[0.375, 0.5, 0.625],
        &[0.875, 0.125, 0.5],
    );
    ping_pong.extrapolation = AnimationExtrapolation::PingPong;
    let authored = scene(vec![
        repeat,
        ping_pong,
        track(2, AnimationInterpolation::Linear, &[0.0, 1.0], &[0.0, 1.0]),
    ]);
    let copy = resampled(
        "periodic-morph.glb",
        &authored,
        &[
            "gltf.animation_morph_resample",
            "gltf.animation_extrapolation",
        ],
    );
    let keys = &only_morph(&copy.animations[0]).timestamps;
    assert_pose_parity(&authored, &copy, keys);
    assert_pose_parity(
        &authored,
        &copy,
        &[0.0625, 0.1875, 0.5625, 0.6875, 0.8125, 0.9375],
    );
    for guard in [
        0.625_f32.next_up(),
        0.75_f32.next_up(),
        0.875_f32.next_down(),
    ] {
        assert!(
            keys.contains(&f64::from(guard)),
            "missing guard near {guard}"
        );
    }
}

#[test]
fn conflicting_sparse_tracks_are_diagnosed_and_omitted() {
    let sparse = track(0, AnimationInterpolation::Linear, &[0.0, 1.0], &[0.0, 1.0]);
    let other = track(1, AnimationInterpolation::Linear, &[0.0, 1.0], &[0.0, 0.75]);
    let dense = AnimationChannel::new(
        AnimationTarget::MeshInstanceMorphWeights(INSTANCE),
        AnimationInterpolation::Linear,
        vec![0.0, 1.0],
        AnimationValues::MorphWeights {
            target_count: 3,
            values: vec![0.5, 0.75, 1.0, 0.25, 0.5, 1.0],
        },
    );
    for (channels, kept) in [
        (
            vec![sparse.clone(), other.clone(), sparse.clone()],
            other.clone(),
        ),
        (vec![dense.clone(), sparse.clone()], dense.clone()),
        (vec![sparse, dense.clone()], dense),
    ] {
        let mut authored = scene(channels);
        assert!(authored.validate().is_err());
        let name = "conflict-morph.glb";
        let error = exporter().export_to_bytes(name, &authored).unwrap_err();
        assert_eq!(error.code(), "gltf.animation_target");
        let (glb, report) = Exporter::default()
            .export_to_bytes(name, &authored)
            .unwrap();
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, "gltf.animation_target");
        assert_channel(&glb, "LINEAR");
        authored.animations[0].channels = vec![kept];
        assert_pose_parity(&authored, &validate_gltf_output(name, &glb), &QUARTERS);
    }

    let mut invalid = scene(vec![other.clone(), other]);
    invalid.animations[0].channels[1].timestamps.clear();
    let error = Exporter::default()
        .export_to_bytes("invalid-morph.glb", &invalid)
        .unwrap_err();
    assert!(
        matches!(error.kind(), ExportErrorKind::Validation(_)),
        "{error}"
    );
}

#[test]
fn grouped_morph_channels_follow_first_track_order_and_expand_to_all_placements() {
    let mut scene = scene(vec![track(
        0,
        AnimationInterpolation::Step,
        &[0.0, 1.0],
        &[0.25, 0.75],
    )]);
    let other_node = scene.add_root_node(Node::new());
    let other = scene.add_mesh_instance(other_node, MeshId(0)).unwrap();
    scene[other].instance_transforms = Some(vec![
        AuthoredTransform::Matrix(Mat4::IDENTITY),
        AuthoredTransform::Matrix(Mat4::IDENTITY),
    ]);
    let motion = &mut scene.animations[0].channels;
    for target_index in [0, 1] {
        let mut channel = track(
            target_index,
            AnimationInterpolation::Step,
            &[0.0, 1.0],
            &[0.0, 0.5],
        );
        channel.target = AnimationTarget::SparseMorphWeight {
            instance: other,
            target_index,
        };
        if target_index == 0 {
            motion.insert(0, channel);
        } else {
            motion.push(channel);
        }
    }

    let name = "placed-morphs.glb";
    let (glb, report) = exporter().export_to_bytes(name, &scene).unwrap();
    assert!(report.diagnostics.is_empty());
    let document = assert_glb(&glb);
    assert_eq!(
        document["animations"][0]["channels"],
        json!([
            {"sampler": 0, "target": {"path": "weights", "node": 2}},
            {"sampler": 0, "target": {"path": "weights", "node": 3}},
            {"sampler": 1, "target": {"path": "weights", "node": 0}},
        ])
    );
    assert_eq!(exporter().export_to_bytes(name, &scene).unwrap().0, glb);
    validate_gltf_output(name, &glb);

    scene[other].instance_transforms = Some(vec![]);
    let (glb, report) = Exporter::default().export_to_bytes(name, &scene).unwrap();
    assert_eq!(
        report
            .diagnostics
            .iter()
            .map(|item| item.code)
            .collect::<Vec<_>>(),
        ["gltf.zero_placements", "gltf.animation_placement"]
    );
    assert_channel(&glb, "STEP");
}

#[test]
fn sparse_morph_output_is_bounded_by_union_size_times_target_count() {
    const TRACK_KEYS: u32 = 1 << 18;
    let authored = scene(
        (0..2)
            .map(|lane| {
                AnimationChannel::new(
                    AnimationTarget::SparseMorphWeight {
                        instance: INSTANCE,
                        target_index: lane,
                    },
                    AnimationInterpolation::Linear,
                    (1..=TRACK_KEYS)
                        .map(|key| f64::from(2 * key - lane) / f64::from(2 * TRACK_KEYS))
                        .collect(),
                    AnimationValues::Scalar(vec![0.0; TRACK_KEYS as usize]),
                )
            })
            .collect(),
    );
    // Each track fits on its own. Their union times three targets exceeds the scalar budget.
    let error = exporter()
        .export_to_bytes("large-morph.glb", &authored)
        .unwrap_err();
    assert!(
        matches!(error.kind(), ExportErrorKind::InvalidData(message) if message.contains("combined morph animation")),
        "{error}"
    );
}

#[cfg(feature = "format-usd")]
#[test]
fn usd_skel_blend_shape_weights_survive_glb_round_trip() {
    let layer = br#"#usda 1.0
(
    defaultPrim = "Rig"
    upAxis = "Y"
    metersPerUnit = 1
    timeCodesPerSecond = 4
    startTimeCode = 0
    endTimeCode = 4
)
def SkelRoot "Rig" (prepend apiSchemas = ["SkelBindingAPI"]) {
    rel skel:animationSource = <Motion>
    def SkelAnimation "Motion" {
        uniform token[] blendShapes = ["Lift", "Slide"]
        float[] blendShapeWeights.timeSamples = {0: [0, 0.5], 2: [1, 0.25], 4: [0.5, 0.75]}
    }
    def Mesh "Triangle" (prepend apiSchemas = ["SkelBindingAPI"]) {
        uniform token subdivisionScheme = "none"
        point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
        int[] faceVertexCounts = [3]
        int[] faceVertexIndices = [0, 1, 2]
        uniform token[] skel:blendShapes = ["Slide", "Lift"]
        rel skel:blendShapeTargets = [<SlideShape>, <LiftShape>]
        def BlendShape "SlideShape" {
            uniform int[] pointIndices = [0]
            uniform vector3f[] offsets = [(1, 0, 0)]
        }
        def BlendShape "LiftShape" {
            uniform int[] pointIndices = [1]
            uniform vector3f[] offsets = [(0, 1, 0)]
        }
    }
}
"#;
    let scene = baozi::Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("usd-skel-morph.usda", layer)
        .unwrap()
        .scene;
    let name = "usd-skel-morph.glb";
    let (glb, report) = exporter().export_to_bytes(name, &scene).unwrap();
    assert!(report.diagnostics.is_empty());
    let copy = validate_gltf_output(name, &glb);
    assert_pose_parity(&scene, &copy, &QUARTERS);
    let mut pose = ScenePose::from_rest(&copy).unwrap();
    SceneEvaluator::new()
        .evaluate_clip(&copy, AnimationClipId(0), 0.75, &mut pose)
        .unwrap();
    assert_eq!(pose.morph_weights(INSTANCE), Some(&[0.5, 0.75][..]));
}
