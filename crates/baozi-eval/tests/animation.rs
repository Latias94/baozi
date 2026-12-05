use baozi_core::{
    AnimationChannel, AnimationClip, AnimationExtrapolation, AnimationInterpolation,
    AnimationPointerValue, AnimationTarget, AnimationValues, AuthoredTransform, CancellationToken,
    EulerOrder, GltfPointerHost, LogicalMesh, Mat4, Material, MorphTargetInfo, Node, NodeId,
    PbrMetallicRoughness, Quat, Scene, Vec3,
};
use baozi_eval::{EvalError, SceneEvaluator, ScenePose};

fn vector_channel(
    target: AnimationTarget,
    interpolation: AnimationInterpolation,
    extrapolation: AnimationExtrapolation,
    times: &[f64],
    values: &[f32],
) -> AnimationChannel {
    let mut channel = AnimationChannel::new(
        target,
        interpolation,
        times.to_vec(),
        AnimationValues::Vec3(values.iter().map(|&x| [x, 0.0, 0.0]).collect()),
    );
    channel.extrapolation = extrapolation;
    channel
}

fn trs(pose: &ScenePose, node: NodeId) -> (Vec3, Quat, Vec3) {
    let AuthoredTransform::Trs {
        translation,
        rotation,
        scale,
    } = pose.locals()[node.index()]
    else {
        panic!("expected a TRS transform");
    };
    (translation, rotation, scale)
}

fn axis_quat(axis: usize, angle: f32) -> Quat {
    let (sin, cos) = (angle * 0.5).sin_cos();
    let mut values = [0.0, 0.0, 0.0, cos];
    values[axis] = sin;
    Quat::from_array(values)
}

#[test]
fn both_pose_entry_points_respect_cancellation_and_allow_reuse() {
    let mut scene = Scene::new();
    let node = scene.add_root_node(Node::new());
    let clip = scene.add_animation(AnimationClip::new(
        1.0,
        vec![vector_channel(
            AnimationTarget::NodeTranslation(node),
            AnimationInterpolation::Linear,
            AnimationExtrapolation::Clamp,
            &[0.0, 1.0],
            &[0.0, 2.0],
        )],
    ));
    let token = CancellationToken::new();
    token.cancel();
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    assert!(matches!(
        evaluator.evaluate_rest_with_cancellation(&scene, &mut pose, Some(&token)),
        Err(EvalError::Cancelled)
    ));
    assert!(matches!(
        evaluator.evaluate_clip_with_cancellation(&scene, clip, 1.0, &mut pose, Some(&token)),
        Err(EvalError::Cancelled)
    ));
    evaluator
        .evaluate_clip(&scene, clip, 1.0, &mut pose)
        .unwrap();
    assert_eq!(pose.worlds()[node].transform_point3(Vec3::ZERO).x, 2.0);
}

#[test]
fn step_and_linear_resolve_f64_keys_and_hold_the_correct_endpoints() {
    let mut scene = Scene::new();
    let scale = Vec3::new(2.0, 3.0, 4.0);
    let rotation = axis_quat(2, 0.6);
    let mut node = Node::new();
    node.transform = AuthoredTransform::Trs {
        translation: Vec3::new(42.0, 0.0, 0.0),
        rotation,
        scale,
    };
    let linear = scene.add_root_node(node);
    let step = scene.add_root_node(Node::new());
    let first = 16_777_216.0;
    let times = [first, first + 0.25, first + 0.75];
    let clip = scene.add_animation(AnimationClip::new(
        first + 1.0,
        vec![
            vector_channel(
                AnimationTarget::NodeTranslation(linear),
                AnimationInterpolation::Linear,
                AnimationExtrapolation::Clamp,
                &times,
                &[2.0, 6.0, 10.0],
            ),
            vector_channel(
                AnimationTarget::NodeTranslation(step),
                AnimationInterpolation::Step,
                AnimationExtrapolation::Linear,
                &times,
                &[2.0, 6.0, 10.0],
            ),
        ],
    ));
    scene.validate().unwrap();
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    for (offset, linear_x, step_x) in [
        (-0.5, 2.0, 2.0),
        (0.125, 4.0, 2.0),
        (0.25, 6.0, 6.0),
        (0.5, 8.0, 6.0),
        (0.75, 10.0, 10.0),
        (1.0, 10.0, 10.0),
    ] {
        evaluator
            .evaluate_clip(&scene, clip, first + offset, &mut pose)
            .unwrap();
        assert_eq!(
            trs(&pose, linear),
            (Vec3::new(linear_x, 0.0, 0.0), rotation, scale)
        );
        assert_eq!(trs(&pose, step).0.x, step_x);
    }
}

#[test]
fn quaternion_linear_and_slerp_follow_the_shortest_arc() {
    let mut scene = Scene::new();
    let node = scene.add_root_node(Node::new());
    let angle = 2.0 * std::f32::consts::PI / 3.0;
    let last = axis_quat(2, angle).to_array().map(|part| -part);
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    for mode in [
        AnimationInterpolation::Linear,
        AnimationInterpolation::Slerp,
    ] {
        let mut channel = AnimationChannel::new(
            AnimationTarget::NodeRotation(node),
            mode,
            vec![0.0, 1.0],
            AnimationValues::Quat(vec![Quat::IDENTITY.to_array(), last]),
        );
        channel.extrapolation = AnimationExtrapolation::Linear;
        let clip = scene.add_animation(AnimationClip::new(1.0, vec![channel]));
        scene.validate().unwrap();
        for time in [-0.5, 0.25, 1.5] {
            evaluator
                .evaluate_clip(&scene, clip, time, &mut pose)
                .unwrap();
            let (y, x) = ((time as f32) * angle).sin_cos();
            let transformed = pose.worlds()[node].transform_vector3(Vec3::new(1.0, 0.0, 0.0));
            assert!((transformed - Vec3::new(x, y, 0.0)).length() < 1e-6);
        }
    }
}

#[test]
fn cubic_curves_extend_their_endpoint_derivatives_in_seconds() {
    let mut scene = Scene::new();
    let node = scene.add_root_node(Node::new());
    let channels = vec![
        vector_channel(
            AnimationTarget::NodeTranslation(node),
            AnimationInterpolation::CubicSpline,
            AnimationExtrapolation::Linear,
            &[2.0, 6.0],
            &[90.0, 10.0, 2.0, -3.0, 20.0, 100.0],
        ),
        vector_channel(
            AnimationTarget::NodeScale(node),
            AnimationInterpolation::Bezier,
            AnimationExtrapolation::Linear,
            &[2.0, 6.0],
            &[90.0, 10.0, 14.0, 8.0, 20.0, 100.0],
        ),
    ];
    let clip = scene.add_animation(AnimationClip::new(6.0, channels));
    scene.validate().unwrap();
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    for (time, hermite, bezier) in [
        (1.0, 8.0, 7.0),
        (2.0, 10.0, 10.0),
        (4.0, 17.5, 12.0),
        (6.0, 20.0, 20.0),
        (7.0, 17.0, 29.0),
    ] {
        evaluator
            .evaluate_clip(&scene, clip, time, &mut pose)
            .unwrap();
        let (translation, _, scale) = trs(&pose, node);
        assert_eq!((translation.x, scale.x), (hermite, bezier));
    }
}

#[test]
fn cubic_quaternions_normalize_the_component_curve_after_sampling() {
    let mut scene = Scene::new();
    let node = scene.add_root_node(Node::new());
    let a = [0.0, 0.0, 0.0, 2.0];
    let b = [0.0, 0.0, -2.0, -2.0];
    let zero = [0.0; 4];
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    for (mode, samples) in [
        (
            AnimationInterpolation::CubicSpline,
            vec![zero, a, zero, zero, b, zero],
        ),
        (AnimationInterpolation::Bezier, vec![zero, a, a, b, b, zero]),
    ] {
        let channel = AnimationChannel::new(
            AnimationTarget::NodeRotation(node),
            mode,
            vec![0.0, 1.0],
            AnimationValues::Quat(samples),
        );
        let clip = scene.add_animation(AnimationClip::new(1.0, vec![channel]));
        scene.validate().unwrap();
        evaluator
            .evaluate_clip(&scene, clip, 0.5, &mut pose)
            .unwrap();
        assert_eq!(trs(&pose, node).1, Quat::from_xyzw(0.0, 0.0, -1.0, 0.0));
    }
}

#[test]
fn euler_channels_sample_angles_before_composing_all_six_orders() {
    let mut scene = Scene::new();
    let orders = [
        (EulerOrder::Xyz, [0, 1, 2]),
        (EulerOrder::Xzy, [0, 2, 1]),
        (EulerOrder::Yxz, [1, 0, 2]),
        (EulerOrder::Yzx, [1, 2, 0]),
        (EulerOrder::Zxy, [2, 0, 1]),
        (EulerOrder::Zyx, [2, 1, 0]),
    ];
    let angles = [0.2, -0.7, 0.9];
    let axes = std::array::from_fn::<_, 3, _>(|axis| axis_quat(axis, angles[axis]));
    let channels = orders
        .iter()
        .map(|&(order, _)| {
            let node = scene.add_root_node(Node::new());
            AnimationChannel::new(
                AnimationTarget::NodeEulerRotation { node, order },
                AnimationInterpolation::Linear,
                vec![0.0, 1.0],
                AnimationValues::Vec3(vec![[0.0; 3], angles.map(|angle| 2.0 * angle)]),
            )
        })
        .collect();
    let clip = scene.add_animation(AnimationClip::new(1.0, channels));
    scene.validate().unwrap();
    let mut pose = ScenePose::default();
    SceneEvaluator::new()
        .evaluate_clip(&scene, clip, 0.5, &mut pose)
        .unwrap();
    for (index, (_, [x, y, z])) in orders.into_iter().enumerate() {
        let rotation = trs(&pose, NodeId::try_from(index).unwrap()).1;
        let expected = axes[x] * axes[y] * axes[z];
        for (actual, expected) in rotation.to_array().into_iter().zip(expected.to_array()) {
            assert!((actual - expected).abs() < 1e-6);
        }
    }
}

#[test]
fn repeat_and_ping_pong_use_the_key_range_on_both_sides() {
    let mut scene = Scene::new();
    let repeat = scene.add_root_node(Node::new());
    let ping_pong = scene.add_root_node(Node::new());
    let single = scene.add_root_node(Node::new());
    let mut channels = Vec::new();
    for (node, mode, times, values) in [
        (
            repeat,
            AnimationExtrapolation::Repeat,
            &[2.0, 5.0][..],
            &[2.0, 5.0][..],
        ),
        (
            ping_pong,
            AnimationExtrapolation::PingPong,
            &[2.0, 5.0],
            &[2.0, 5.0],
        ),
        (single, AnimationExtrapolation::PingPong, &[3.0], &[7.0]),
    ] {
        channels.push(vector_channel(
            AnimationTarget::NodeTranslation(node),
            AnimationInterpolation::Linear,
            mode,
            times,
            values,
        ));
    }
    let clip = scene.add_animation(AnimationClip::new(20.0, channels));
    scene.validate().unwrap();
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    for (time, repeated, reflected) in [
        (-2.0, 4.0, 4.0),
        (-1.0, 2.0, 5.0),
        (1.0, 4.0, 3.0),
        (5.0, 5.0, 5.0),
        (6.0, 3.0, 4.0),
        (8.0, 2.0, 2.0),
        (11.0, 2.0, 5.0),
    ] {
        evaluator
            .evaluate_clip(&scene, clip, time, &mut pose)
            .unwrap();
        assert_eq!(trs(&pose, repeat).0.x, repeated);
        assert_eq!(trs(&pose, ping_pong).0.x, reflected);
        assert_eq!(trs(&pose, single).0.x, 7.0);
    }
}

#[test]
fn grouped_and_sparse_morph_channels_restore_authored_defaults() {
    let mut scene = Scene::new();
    let node = scene.add_root_node(Node::new());
    scene[node].transform = AuthoredTransform::Trs {
        translation: Vec3::new(9.0, 0.0, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    let mut mesh = LogicalMesh::default();
    mesh.morph_targets = vec![MorphTargetInfo::default(); 2];
    mesh.default_morph_weights = vec![0.125, 0.875];
    let mesh = scene.add_mesh(mesh);
    let grouped = scene.add_mesh_instance(node, mesh).unwrap();
    let sparse = scene.add_mesh_instance(node, mesh).unwrap();
    scene[sparse].morph_weights = Some(vec![0.25, 0.75]);
    let mut grouped_channel = AnimationChannel::new(
        AnimationTarget::MeshInstanceMorphWeights(grouped),
        AnimationInterpolation::CubicSpline,
        vec![1.0, 3.0],
        AnimationValues::MorphWeights {
            target_count: 2,
            values: vec![
                90.0, 90.0, -0.5, 0.5, 2.0, 4.0, -2.0, 8.0, 0.5, 1.5, 90.0, 90.0,
            ],
        },
    );
    grouped_channel.extrapolation = AnimationExtrapolation::SourceDefault;
    let mut sparse_channel = AnimationChannel::new(
        AnimationTarget::SparseMorphWeight {
            instance: sparse,
            target_index: 1,
        },
        AnimationInterpolation::Linear,
        vec![1.0, 3.0],
        AnimationValues::Scalar(vec![0.0, 1.0]),
    );
    sparse_channel.extrapolation = AnimationExtrapolation::SourceDefault;
    let translation = vector_channel(
        AnimationTarget::NodeTranslation(node),
        AnimationInterpolation::Step,
        AnimationExtrapolation::SourceDefault,
        &[2.0],
        &[4.0],
    );
    let clip = scene.add_animation(AnimationClip::new(
        3.0,
        vec![grouped_channel, sparse_channel, translation],
    ));
    scene.validate().unwrap();
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    for (time, grouped_expected, sparse_expected, x) in [
        (2.0, [1.0, 0.0], [0.25, 0.5], 4.0),
        (4.0, [0.125, 0.875], [0.25, 0.75], 9.0),
        (0.0, [0.125, 0.875], [0.25, 0.75], 9.0),
    ] {
        evaluator
            .evaluate_clip(&scene, clip, time, &mut pose)
            .unwrap();
        assert_eq!(pose.morph_weights(grouped).unwrap(), grouped_expected);
        assert_eq!(pose.morph_weights(sparse).unwrap(), sparse_expected);
        assert_eq!(trs(&pose, node).0.x, x);
    }
}

#[test]
fn malformed_channel_slices_and_indices_return_errors() {
    let mut scene = Scene::new();
    let node = scene.add_root_node(Node::new());
    let matrix_node = scene.add_root_node(Node::new());
    scene[matrix_node].transform = AuthoredTransform::Matrix(Mat4::IDENTITY);
    let mut mesh = LogicalMesh::default();
    mesh.morph_targets = vec![MorphTargetInfo::default()];
    mesh.default_morph_weights = vec![0.0];
    let mesh = scene.add_mesh(mesh);
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    for (target, times, values) in [
        (
            AnimationTarget::NodeTranslation(node),
            vec![],
            AnimationValues::Vec3(vec![]),
        ),
        (
            AnimationTarget::NodeTranslation(node),
            vec![0.0, 1.0],
            AnimationValues::Vec3(vec![[0.0; 3]]),
        ),
        (
            AnimationTarget::NodeScale(NodeId::new(u32::MAX)),
            vec![0.0],
            AnimationValues::Vec3(vec![[1.0; 3]]),
        ),
        (
            AnimationTarget::NodeTranslation(matrix_node),
            vec![0.0],
            AnimationValues::Vec3(vec![[0.0; 3]]),
        ),
        (
            AnimationTarget::MeshInstanceMorphWeights(instance),
            vec![0.0],
            AnimationValues::MorphWeights {
                target_count: 1,
                values: vec![],
            },
        ),
        (
            AnimationTarget::SparseMorphWeight {
                instance,
                target_index: u32::MAX,
            },
            vec![0.0],
            AnimationValues::Scalar(vec![1.0]),
        ),
    ] {
        let channel = AnimationChannel::new(target, AnimationInterpolation::Linear, times, values);
        let clip = scene.add_animation(AnimationClip::new(1.0, vec![channel]));
        assert!(matches!(
            evaluator.evaluate_clip(&scene, clip, 0.5, &mut pose),
            Err(EvalError::InvalidData(_))
        ));
    }
}

#[test]
fn pointer_interpolation_preserves_finite_overshoot_and_linear_extrapolation() {
    let mut scene = Scene::new();
    scene.add_material(Material::pbr_metallic_roughness(
        PbrMetallicRoughness::default(),
    ));
    let mut channel = AnimationChannel::new(
        AnimationTarget::Pointer("/materials/0/pbrMetallicRoughness/roughnessFactor".into()),
        AnimationInterpolation::CubicSpline,
        vec![0.0, 1.0],
        AnimationValues::Scalar(vec![0.0, 0.5, 4.0, -4.0, 0.5, 4.0]),
    );
    channel.extrapolation = AnimationExtrapolation::Linear;
    let constant = AnimationChannel::new(
        AnimationTarget::Pointer("/materials/0/pbrMetallicRoughness/metallicFactor".into()),
        AnimationInterpolation::Step,
        vec![0.0],
        AnimationValues::Scalar(vec![0.25]),
    );
    let clip = scene.add_animation(AnimationClip::new(1.0, vec![constant, channel]));
    let evaluator = SceneEvaluator::new();
    let mut reused = Vec::with_capacity(2);
    let buffer = reused.as_ptr();
    for (time, expected) in [(0.0, 0.5), (0.5, 1.5), (1.0, 0.5), (1.5, -1.5)] {
        let samples = evaluator.evaluate_pointers_at(&scene, clip, time).unwrap();
        assert_eq!(samples[0].1, AnimationPointerValue::Scalar(0.25));
        assert_eq!(samples[1].1, AnimationPointerValue::Scalar(expected));
        evaluator
            .evaluate_pointers_into(&scene, clip, time, &mut reused)
            .unwrap();
        assert_eq!(reused, samples);
        assert_eq!(reused.as_ptr(), buffer);
    }
    assert!(matches!(
        evaluator.evaluate_pointers_into(&scene, clip, f64::MAX, &mut reused),
        Err(EvalError::NonFinite("animation sample")),
    ));
    assert!(reused.is_empty());
    assert_eq!(reused.as_ptr(), buffer);
    let AnimationValues::Scalar(rows) = &mut scene.animations[0].channels[1].values else {
        unreachable!();
    };
    rows[1] = 1.25;
    assert!(matches!(
        evaluator.evaluate_pointers_at(&scene, clip, 0.0),
        Err(EvalError::InvalidData(
            "animation pointer value is outside its property range"
        )),
    ));
}

#[test]
fn pointer_is_unsupported_and_nonfinite_samples_are_errors() {
    let mut scene = Scene::new();
    let mut pointer = AnimationChannel::new(
        AnimationTarget::Pointer("/materials/0/roughness".into()),
        AnimationInterpolation::Step,
        vec![1.0],
        AnimationValues::Scalar(vec![0.5]),
    );
    pointer.extrapolation = AnimationExtrapolation::SourceDefault;
    let pointer_clip = scene.add_animation(AnimationClip::new(1.0, vec![pointer]));
    let node = scene.add_root_node(Node::new());
    let channel = vector_channel(
        AnimationTarget::NodeTranslation(node),
        AnimationInterpolation::Linear,
        AnimationExtrapolation::Linear,
        &[0.0, 1.0],
        &[0.0, f32::MAX],
    );
    let overflow_clip = scene.add_animation(AnimationClip::new(1.0, vec![channel]));
    scene.validate().unwrap();
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    for time in [0.0, 1.0] {
        assert!(matches!(
            evaluator.evaluate_clip(&scene, pointer_clip, time, &mut pose),
            Err(EvalError::Unsupported(message)) if message.contains("pointer")
        ));
    }
    assert!(matches!(
        evaluator.evaluate_clip(&scene, overflow_clip, 2.0, &mut pose),
        Err(EvalError::NonFinite(_))
    ));
}

#[test]
fn pointer_evaluation_supports_dispersion_and_diffuse_transmission() {
    let mut scene = Scene::new();
    let mut material = Material::default();
    material.dispersion = Some(0.2);
    material.diffuse_transmission = Some(baozi_core::DiffuseTransmissionFactors::new(
        0.5,
        [0.25, 0.5, 0.75],
    ));
    scene.add_material(material);
    let mut dispersion = AnimationChannel::new(
        AnimationTarget::Pointer(
            "/materials/0/extensions/KHR_materials_dispersion/dispersion".into(),
        ),
        AnimationInterpolation::Linear,
        vec![1.0, 2.0],
        AnimationValues::Scalar(vec![0.4, 0.8]),
    );
    dispersion.extrapolation = AnimationExtrapolation::SourceDefault;
    let mut dt_factor = AnimationChannel::new(
        AnimationTarget::Pointer(
            "/materials/0/extensions/KHR_materials_diffuse_transmission/diffuseTransmissionFactor"
                .into(),
        ),
        AnimationInterpolation::Linear,
        vec![1.0, 2.0],
        AnimationValues::Scalar(vec![0.25, 0.75]),
    );
    dt_factor.extrapolation = AnimationExtrapolation::SourceDefault;
    let mut dt_color = AnimationChannel::new(
        AnimationTarget::Pointer(
            "/materials/0/extensions/KHR_materials_diffuse_transmission/diffuseTransmissionColorFactor"
                .into(),
        ),
        AnimationInterpolation::Linear,
        vec![1.0, 2.0],
        AnimationValues::Vec3(vec![[0.0, 0.5, 1.0], [1.0, 0.5, 0.0]]),
    );
    dt_color.extrapolation = AnimationExtrapolation::SourceDefault;
    let clip = scene.add_animation(AnimationClip::new(
        2.0,
        vec![dispersion, dt_factor, dt_color],
    ));
    let evaluator = SceneEvaluator::new();
    let before = evaluator.evaluate_pointers_at(&scene, clip, 0.0).unwrap();
    assert_eq!(before[0].1, AnimationPointerValue::Scalar(0.2));
    assert_eq!(before[1].1, AnimationPointerValue::Scalar(0.5));
    assert_eq!(before[2].1, AnimationPointerValue::Vec3([0.25, 0.5, 0.75]));
    let mid = evaluator.evaluate_pointers_at(&scene, clip, 1.5).unwrap();
    assert_eq!(mid[0].1, AnimationPointerValue::Scalar(0.6));
    assert_eq!(mid[1].1, AnimationPointerValue::Scalar(0.5));
    assert_eq!(mid[2].1, AnimationPointerValue::Vec3([0.5, 0.5, 0.5]));
}

#[test]
fn visibility_pointer_holds_step_keys_and_falls_back_to_authored_visibility() {
    let mut scene = Scene::new();
    let parent = scene.add_root_node(Node::new());
    scene[parent].visible = false;
    let child = scene.add_child_node(parent, Node::new()).unwrap();
    let mut channel = AnimationChannel::new(
        AnimationTarget::Pointer("/nodes/1/extensions/KHR_node_visibility/visible".into()),
        AnimationInterpolation::Step,
        vec![1.0, 2.0, 3.0],
        AnimationValues::Bool(vec![false, true, false]),
    );
    channel.extrapolation = AnimationExtrapolation::SourceDefault;
    let clip = scene.add_animation(AnimationClip::new(3.0, vec![channel]));
    scene.validate().unwrap();
    let evaluator = SceneEvaluator::new();
    for (time, expected) in [
        (0.0, true),
        (1.0, false),
        (1.5, false),
        (2.0, true),
        (2.5, true),
        (3.0, false),
        (4.0, true),
    ] {
        let samples = evaluator.evaluate_pointers_at(&scene, clip, time).unwrap();
        let [(pointer, value)] = samples.as_slice() else {
            panic!("expected one visibility sample");
        };
        assert_eq!(pointer.host(), GltfPointerHost::Node(child));
        assert_eq!(value.as_bool(), Some(expected));
    }
    assert!(scene[child].visible);
    assert!(!scene.is_node_visible(child));
}

#[test]
fn visibility_pointer_rejects_nonstep_interpolation_and_invalid_key_payloads() {
    let mut scene = Scene::new();
    scene.add_root_node(Node::new());
    scene.add_material(Material::pbr_metallic_roughness(
        PbrMetallicRoughness::default(),
    ));
    let numeric = AnimationChannel::new(
        AnimationTarget::Pointer("/materials/0/pbrMetallicRoughness/roughnessFactor".into()),
        AnimationInterpolation::Step,
        vec![1.0],
        AnimationValues::Scalar(vec![0.5]),
    );
    let evaluator = SceneEvaluator::new();
    let mut output = Vec::new();
    for (interpolation, values) in [
        (
            AnimationInterpolation::Linear,
            AnimationValues::Bool(vec![false, true]),
        ),
        (
            AnimationInterpolation::CubicSpline,
            AnimationValues::Bool(vec![false; 6]),
        ),
        (
            AnimationInterpolation::Step,
            AnimationValues::Bool(vec![false]),
        ),
        (
            AnimationInterpolation::Step,
            AnimationValues::Bool(vec![false, true, false]),
        ),
        (
            AnimationInterpolation::Step,
            AnimationValues::Scalar(vec![0.0, 1.0]),
        ),
    ] {
        let mut channel = AnimationChannel::new(
            AnimationTarget::Pointer("/nodes/0/extensions/KHR_node_visibility/visible".into()),
            interpolation,
            vec![1.0, 2.0],
            values,
        );
        channel.extrapolation = AnimationExtrapolation::SourceDefault;
        let clip = scene.add_animation(AnimationClip::new(2.0, vec![numeric.clone(), channel]));
        for time in [0.0, 1.5] {
            assert!(matches!(
                evaluator.evaluate_pointers_into(&scene, clip, time, &mut output),
                Err(EvalError::InvalidData(_))
            ));
            assert!(output.is_empty());
        }
    }
}
