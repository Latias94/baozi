#![cfg(feature = "vrm")]

use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    AuthoredTransform, Mat4, Node, NodeId, Quat, Scene, SceneSpace, Skin, Vec3,
    vrm::{
        VrmCapsule, VrmCollider, VrmColliderGroup, VrmColliderShape, VrmData, VrmSpecVersion,
        VrmSphere, VrmSpring, VrmSpringBone, VrmSpringJoint,
    },
};
use baozi_eval::{EvalError, SceneEvaluator, ScenePose, VrmSpringBoneSolver};

fn node_at(translation: [f32; 3]) -> Node {
    let mut node = Node::new();
    node.transform = AuthoredTransform::Trs {
        translation: Vec3::from(translation),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    node
}

fn world_pos(pose: &ScenePose, node: NodeId) -> Vec3 {
    let [x, y, z, _] = pose.worlds()[node].columns[3];
    Vec3::new(x, y, z)
}

fn horizontal_chain_scene(
    spec_version: VrmSpecVersion,
    stiffness: f32,
    gravity_power: f32,
    drag_force: f32,
    center: bool,
) -> (Scene, NodeId, NodeId, NodeId) {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let root = scene.add_root_node(node_at([0.0, 1.0, 0.0]));
    let head = scene
        .add_child_node(root, node_at([0.0, 0.0, 0.0]))
        .unwrap();
    let mid = scene
        .add_child_node(head, node_at([1.0, 0.0, 0.0]))
        .unwrap();
    let tip = scene.add_child_node(mid, node_at([1.0, 0.0, 0.0])).unwrap();

    let mut joint_head = VrmSpringJoint::new(head);
    joint_head.stiffness = stiffness;
    joint_head.gravity_power = gravity_power;
    joint_head.gravity_dir = [0.0, -1.0, 0.0];
    joint_head.drag_force = drag_force;
    joint_head.hit_radius = 0.05;

    let mut joint_mid = VrmSpringJoint::new(mid);
    joint_mid.stiffness = stiffness;
    joint_mid.gravity_power = gravity_power;
    joint_mid.gravity_dir = [0.0, -1.0, 0.0];
    joint_mid.drag_force = drag_force;
    joint_mid.hit_radius = 0.05;

    let joint_tip = VrmSpringJoint::new(tip);

    let mut spring = VrmSpring::new(vec![joint_head, joint_mid, joint_tip]);
    if center {
        spring.center = Some(root);
    }
    let mut sb = VrmSpringBone::new(if spec_version == VrmSpecVersion::V1 {
        "1.0"
    } else {
        "0.0"
    });
    sb.springs.push(spring);
    let mut vrm = VrmData::new(spec_version);
    vrm.spring_bone = Some(sb);
    scene.vrm = Some(Box::new(vrm));
    scene.validate().unwrap();
    (scene, root, head, tip)
}

#[test]
fn gravity_bends_chain_downward_and_preserves_exact_bone_lengths_for_v1_and_v0() {
    for spec in [VrmSpecVersion::V1, VrmSpecVersion::V0] {
        let (scene, _root, head, tip) = horizontal_chain_scene(spec, 0.5, 2.0, 0.4, false);
        let mid = scene[head].children[0];
        let mut pose = ScenePose::from_rest(&scene).unwrap();
        let mut solver = VrmSpringBoneSolver::new(&scene, &pose).unwrap();

        let initial_tip_y = world_pos(&pose, tip).y;
        for _ in 0..30 {
            solver.step(&scene, &mut pose, 1.0 / 60.0).unwrap();
            let len0 = (world_pos(&pose, mid) - world_pos(&pose, head)).length();
            let len1 = (world_pos(&pose, tip) - world_pos(&pose, mid)).length();
            assert!(
                (len0 - 1.0).abs() < 1e-4,
                "segment 0 length drifted: {len0}"
            );
            assert!(
                (len1 - 1.0).abs() < 1e-4,
                "segment 1 length drifted: {len1}"
            );
        }
        assert!(
            world_pos(&pose, tip).y < initial_tip_y - 0.3,
            "gravity should droop tip downward for {spec:?}, got y={}",
            world_pos(&pose, tip).y
        );
    }
}

#[test]
fn v0_terminal_joint_uses_a_seven_centimeter_tail_and_resets() {
    for joint_count in [1, 3] {
        let (mut scene, _root, _head, tip) =
            horizontal_chain_scene(VrmSpecVersion::V0, 0.0, 0.0, 0.0, true);
        let spring = &mut scene
            .vrm
            .as_mut()
            .unwrap()
            .spring_bone
            .as_mut()
            .unwrap()
            .springs[0];
        if joint_count == 1 {
            spring.joints.retain(|joint| joint.node == tip);
        }
        let terminal = spring.joints.last_mut().unwrap();
        terminal.stiffness = 0.0;
        terminal.gravity_power = 0.07;
        scene.validate().unwrap();

        let mut pose = ScenePose::from_rest(&scene).unwrap();
        let mut solver = VrmSpringBoneSolver::new(&scene, &pose).unwrap();
        let axis = Vec3::new(1.0, 0.0, 0.0);
        let gravity = Vec3::new(0.0, -0.07, 0.0);

        solver.step(&scene, &mut pose, 1.0).unwrap();
        let first_world = pose.worlds()[tip];
        let expected = (axis * 0.07 + gravity).normalize_or_zero();
        assert!(
            (first_world.transform_vector3(axis) - expected).length() < 1e-4,
            "terminal joint of {joint_count}-joint chain should bend 45 degrees"
        );

        solver.reset(&scene, &pose).unwrap();
        solver.step(&scene, &mut pose, 1.0).unwrap();
        let expected_after_reset = (expected * 0.07 + gravity).normalize_or_zero();
        assert!(
            (pose.worlds()[tip].transform_vector3(axis) - expected_after_reset).length() < 1e-4,
            "reset should start from the bent pose with zero velocity"
        );

        pose.reset_to_rest(&scene).unwrap();
        solver.reset(&scene, &pose).unwrap();
        solver.step(&scene, &mut pose, 1.0).unwrap();
        assert_eq!(pose.worlds()[tip], first_world);
    }
}

#[test]
fn standalone_spring_bone_keeps_v1_terminal_behavior_on_a_v0_avatar() {
    let (mut scene, _root, _head, tip) =
        horizontal_chain_scene(VrmSpecVersion::V0, 0.0, 0.0, 0.0, false);
    let spring_bone = scene.vrm.as_mut().unwrap().spring_bone.as_mut().unwrap();
    spring_bone.spec_version = "1.0".into();
    spring_bone.springs[0]
        .joints
        .last_mut()
        .unwrap()
        .gravity_power = 0.07;

    let mut pose = ScenePose::from_rest(&scene).unwrap();
    let rest = pose.worlds()[tip];
    let mut solver = VrmSpringBoneSolver::new(&scene, &pose).unwrap();
    solver.step(&scene, &mut pose, 1.0).unwrap();
    assert_eq!(pose.worlds()[tip], rest);
}

#[test]
fn intermediate_node_worlds_match_a_direct_chain() {
    let (direct, _root, head, tip) =
        horizontal_chain_scene(VrmSpecVersion::V1, 0.5, 2.0, 0.4, false);
    let mid = direct[head].children[0];

    let mut indirect = direct.clone();
    let helper = indirect
        .add_child_node(head, node_at([0.25, 0.0, 0.0]))
        .unwrap();
    indirect[head].children.retain(|&child| child != mid);
    indirect[helper].children.push(mid);
    indirect[mid].parent = Some(helper);
    indirect[mid].transform = node_at([0.75, 0.0, 0.0]).transform;
    indirect.validate().unwrap();

    let mut direct_pose = ScenePose::from_rest(&direct).unwrap();
    let mut indirect_pose = ScenePose::from_rest(&indirect).unwrap();
    let mut direct_solver = VrmSpringBoneSolver::new(&direct, &direct_pose).unwrap();
    let mut indirect_solver = VrmSpringBoneSolver::new(&indirect, &indirect_pose).unwrap();

    for frame in 1..=12 {
        direct_solver
            .step(&direct, &mut direct_pose, 1.0 / 60.0)
            .unwrap();
        indirect_solver
            .step(&indirect, &mut indirect_pose, 1.0 / 60.0)
            .unwrap();
        for joint in [head, mid, tip] {
            let expected = direct_pose.worlds()[joint].columns.into_iter().flatten();
            let actual = indirect_pose.worlds()[joint].columns.into_iter().flatten();
            assert!(
                expected.zip(actual).all(|(a, b)| (a - b).abs() < 1e-4),
                "joint {joint:?} should match the direct chain on frame {frame}"
            );
        }
    }
}

#[test]
fn animated_intermediate_supplies_live_tail_but_not_the_stiffness_direction() {
    let (mut scene, _root, head, tip) =
        horizontal_chain_scene(VrmSpecVersion::V1, 1.0, 0.0, 1.0, false);
    let helper = scene[head].children[0];
    scene
        .vrm
        .as_mut()
        .unwrap()
        .spring_bone
        .as_mut()
        .unwrap()
        .springs[0]
        .joints
        .remove(1);
    let quarter_turn = std::f32::consts::FRAC_1_SQRT_2;
    let clip = scene.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::NodeRotation(helper),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Quat(vec![
                Quat::IDENTITY.to_array(),
                [0.0, 0.0, quarter_turn, quarter_turn],
            ]),
        )],
    ));
    let mut pose = ScenePose::from_rest(&scene).unwrap();
    let mut solver = VrmSpringBoneSolver::new(&scene, &pose).unwrap();
    SceneEvaluator::new()
        .evaluate_clip(&scene, clip, 1.0, &mut pose)
        .unwrap();
    solver.reset(&scene, &pose).unwrap();
    solver.step(&scene, &mut pose, 1.0).unwrap();

    let expected = Vec3::new(2.0, 1.0, 0.0).normalize_or_zero() * 2.0_f32.sqrt();
    let actual = world_pos(&pose, tip) - world_pos(&pose, head);
    assert!((actual - expected).length() < 1e-4, "{actual:?}");
}

#[test]
fn stiffness_pulls_chain_back_and_reset_is_deterministic() {
    let (scene, _root, _head, tip) =
        horizontal_chain_scene(VrmSpecVersion::V1, 2.0, 1.0, 0.5, false);
    let rest = ScenePose::from_rest(&scene).unwrap();
    let mut solver_a = VrmSpringBoneSolver::new(&scene, &rest).unwrap();
    let mut pose_a = ScenePose::from_rest(&scene).unwrap();
    for _ in 0..10 {
        solver_a.step(&scene, &mut pose_a, 1.0 / 60.0).unwrap();
    }
    let after_10_first = world_pos(&pose_a, tip);

    // Step 20 more frames, then reset and replay 10 frames: must be bit-identical!
    for _ in 0..20 {
        solver_a.step(&scene, &mut pose_a, 1.0 / 60.0).unwrap();
    }
    pose_a.reset_to_rest(&scene).unwrap();
    solver_a.reset(&scene, &pose_a).unwrap();
    for _ in 0..10 {
        solver_a.step(&scene, &mut pose_a, 1.0 / 60.0).unwrap();
    }
    assert_eq!(world_pos(&pose_a, tip), after_10_first);
}

#[test]
fn center_node_eliminates_world_translation_lag() {
    let (mut scene_world, root_w, head_w, tip_w) =
        horizontal_chain_scene(VrmSpecVersion::V1, 0.5, 0.0, 0.1, false);
    let (mut scene_center, root_c, head_c, tip_c) =
        horizontal_chain_scene(VrmSpecVersion::V1, 0.5, 0.0, 0.1, true);

    let rest_w = ScenePose::from_rest(&scene_world).unwrap();
    let rest_c = ScenePose::from_rest(&scene_center).unwrap();
    let mut solver_w = VrmSpringBoneSolver::new(&scene_world, &rest_w).unwrap();
    let mut solver_c = VrmSpringBoneSolver::new(&scene_center, &rest_c).unwrap();

    // Translate root +5m in Z (perpendicular to the X-axis bone) and evaluate a frame.
    let shifted = AuthoredTransform::Trs {
        translation: Vec3::new(0.0, 1.0, 5.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    scene_world[root_w].transform = shifted;
    scene_center[root_c].transform = shifted;
    let mut pose_w = ScenePose::from_rest(&scene_world).unwrap();
    let mut pose_c = ScenePose::from_rest(&scene_center).unwrap();

    solver_w
        .step(&scene_world, &mut pose_w, 1.0 / 60.0)
        .unwrap();
    solver_c
        .step(&scene_center, &mut pose_c, 1.0 / 60.0)
        .unwrap();

    // Without center node, world translation leaves the old tail behind in -Z.
    let lag_world = (world_pos(&pose_w, tip_w).z - world_pos(&pose_w, head_w).z).abs();
    let lag_center = (world_pos(&pose_c, tip_c).z - world_pos(&pose_c, head_c).z).abs();
    assert!(
        lag_world > 0.5,
        "world-space spring should lag behind root motion: {lag_world}"
    );
    assert!(
        lag_center < 1e-5,
        "center-space spring should have zero fake lag: {lag_center}"
    );
}

#[test]
fn a_simulated_head_center_preserves_tail_history_in_world_space() {
    for drag in [0.25, 1.0] {
        let (world, _root, head, tip) =
            horizontal_chain_scene(VrmSpecVersion::V1, 0.0, 1.0, drag, false);
        let mid = world[head].children[0];
        let mut centered = world.clone();
        centered
            .vrm
            .as_mut()
            .unwrap()
            .spring_bone
            .as_mut()
            .unwrap()
            .springs[0]
            .center = Some(head);
        centered.validate().unwrap();
        let mut world_pose = ScenePose::from_rest(&world).unwrap();
        let mut centered_pose = ScenePose::from_rest(&centered).unwrap();
        let mut world_solver = VrmSpringBoneSolver::new(&world, &world_pose).unwrap();
        let mut centered_solver = VrmSpringBoneSolver::new(&centered, &centered_pose).unwrap();

        for dt in [1.0, 1e-6, 1e-6] {
            world_solver.step(&world, &mut world_pose, dt).unwrap();
            centered_solver
                .step(&centered, &mut centered_pose, dt)
                .unwrap();
            for node in [mid, tip] {
                let expected = world_pos(&world_pose, node);
                let actual = world_pos(&centered_pose, node);
                assert!(
                    (actual - expected).length() < 1e-4,
                    "node {node:?} at dt {dt} with drag {drag}: {actual:?} != {expected:?}"
                );
            }
        }
    }
}

#[test]
fn a_simulated_head_center_preserves_bending_across_animation_resampling() {
    let (mut scene, root, head, tip) =
        horizontal_chain_scene(VrmSpecVersion::V1, 0.0, 1.0, 0.25, true);
    let clip = scene.add_animation(AnimationClip::new(
        2.0,
        vec![AnimationChannel::new(
            AnimationTarget::NodeTranslation(root),
            AnimationInterpolation::Linear,
            vec![0.0, 2.0],
            AnimationValues::Vec3(vec![[0.0, 1.0, 0.0], [0.0, 1.0, 2.0]]),
        )],
    ));
    let mid = scene[head].children[0];
    let mut head_centered = scene.clone();
    head_centered
        .vrm
        .as_mut()
        .unwrap()
        .spring_bone
        .as_mut()
        .unwrap()
        .springs[0]
        .center = Some(head);
    let evaluator = SceneEvaluator::new();
    let mut root_pose = ScenePose::from_rest(&scene).unwrap();
    let mut head_pose = ScenePose::from_rest(&head_centered).unwrap();
    let mut root_solver = VrmSpringBoneSolver::new(&scene, &root_pose).unwrap();
    let mut head_solver = VrmSpringBoneSolver::new(&head_centered, &head_pose).unwrap();
    for step in 0..=20 {
        let time = f64::from(step) / 10.0;
        evaluator
            .evaluate_clip(&scene, clip, time, &mut root_pose)
            .unwrap();
        evaluator
            .evaluate_clip(&head_centered, clip, time, &mut head_pose)
            .unwrap();
        root_solver.step(&scene, &mut root_pose, 0.1).unwrap();
        head_solver
            .step(&head_centered, &mut head_pose, 0.1)
            .unwrap();
        for node in [mid, tip] {
            let expected = world_pos(&root_pose, node);
            let actual = world_pos(&head_pose, node);
            assert!(
                (actual - expected).length() < 1e-4,
                "at time {time}: {actual:?} != {expected:?}"
            );
        }
    }
    assert!(world_pos(&head_pose, tip).y < 0.0);
}

#[test]
fn sphere_and_capsule_colliders_push_spring_tail_outside_radius() {
    for use_capsule in [false, true] {
        let mut scene = Scene::new();
        scene.space = SceneSpace::GLTF;
        let root = scene.add_root_node(node_at([0.0, 0.0, 0.0]));
        let head = scene
            .add_child_node(root, node_at([0.0, 1.0, 0.0]))
            .unwrap();
        let tip = scene
            .add_child_node(head, node_at([0.0, -1.0, 0.0]))
            .unwrap();
        // Place collider directly where gravity pulls the bone, shifted slightly in +X so it pushes away cleanly.
        let obstacle = scene
            .add_child_node(root, node_at([0.05, 0.0, 0.0]))
            .unwrap();

        let collider = if use_capsule {
            let mut capsule = VrmCapsule::default();
            capsule.offset = [0.0, -0.2, 0.0];
            capsule.tail = [0.0, 0.2, 0.0];
            capsule.radius = 0.25;
            VrmCollider::new(obstacle, VrmColliderShape::new(None, Some(capsule)))
        } else {
            let mut sphere = VrmSphere::default();
            sphere.offset = [0.0, 0.0, 0.0];
            sphere.radius = 0.25;
            VrmCollider::new(obstacle, VrmColliderShape::new(Some(sphere), None))
        };

        let mut joint = VrmSpringJoint::new(head);
        joint.hit_radius = 0.1;
        joint.stiffness = 0.2;
        joint.gravity_power = 4.0;
        joint.gravity_dir = [0.0, -1.0, 0.0];
        joint.drag_force = 0.4;

        let mut spring = VrmSpring::new(vec![joint, VrmSpringJoint::new(tip)]);
        spring.collider_groups.push(0);

        let mut sb = VrmSpringBone::new("1.0");
        sb.colliders.push(collider);
        sb.collider_groups.push(VrmColliderGroup::new(vec![0]));
        sb.springs.push(spring);

        let mut vrm = VrmData::new(VrmSpecVersion::V1);
        vrm.spring_bone = Some(sb);
        scene.vrm = Some(Box::new(vrm));
        scene.validate().unwrap();

        let mut pose = ScenePose::from_rest(&scene).unwrap();
        let mut solver = VrmSpringBoneSolver::new(&scene, &pose).unwrap();
        for _ in 0..30 {
            solver.step(&scene, &mut pose, 1.0 / 60.0).unwrap();
        }
        let tip_p = world_pos(&pose, tip);
        let head_p = world_pos(&pose, head);
        let bone_len = (tip_p - head_p).length();
        assert!(
            (bone_len - 1.0).abs() < 1e-4,
            "bone length preserved: {bone_len}"
        );
        let min_dist = 0.25 + 0.1;
        let obs_p = world_pos(&pose, obstacle);
        let dist = if use_capsule {
            let a = obs_p + Vec3::new(0.0, -0.2, 0.0);
            let b = obs_p + Vec3::new(0.0, 0.2, 0.0);
            let ab = b - a;
            let t = ((tip_p - a).dot(ab) / ab.dot(ab)).clamp(0.0, 1.0);
            (tip_p - (a + ab * t)).length()
        } else {
            (tip_p - obs_p).length()
        };
        assert!(
            dist >= min_dist - 1e-3,
            "use_capsule={use_capsule}: tail penetrated collider (dist={dist} < min={min_dist})"
        );
    }
}

#[test]
fn step_updates_skin_palette_and_handles_degenerate_and_invalid_inputs() {
    let (mut scene, _root, head, tip) =
        horizontal_chain_scene(VrmSpecVersion::V1, 0.2, 3.0, 0.3, false);
    // Add a degenerate zero-length chain and a 1-joint chain alongside the real chain.
    let zero_head = scene.add_root_node(node_at([0.0, 0.0, 0.0]));
    let zero_tail = scene
        .add_child_node(zero_head, node_at([0.0, 0.0, 0.0]))
        .unwrap();
    let solo = scene.add_root_node(node_at([2.0, 0.0, 0.0]));
    {
        let sb = scene.vrm.as_mut().unwrap().spring_bone.as_mut().unwrap();
        sb.springs.push(VrmSpring::new(vec![
            VrmSpringJoint::new(zero_head),
            VrmSpringJoint::new(zero_tail),
        ]));
        let mut solo_joint = VrmSpringJoint::new(solo);
        solo_joint.gravity_power = 1.0;
        solo_joint.gravity_dir = [1.0, 0.0, 0.0];
        sb.springs.push(VrmSpring::new(vec![solo_joint]));
    }
    let skin = scene.add_skin(Skin::new(vec![head, tip], vec![Mat4::IDENTITY; 2]));
    scene.validate().unwrap();

    let mut pose = ScenePose::from_rest(&scene).unwrap();
    let initial_palette = pose.skin_palette_world(skin).unwrap().to_vec();
    let mut solver = VrmSpringBoneSolver::new(&scene, &pose).unwrap();

    // dt == 0.0 is a clean no-op.
    solver.step(&scene, &mut pose, 0.0).unwrap();
    assert_eq!(
        pose.skin_palette_world(skin).unwrap(),
        initial_palette.as_slice()
    );

    // Negative / non-finite dt errors cleanly.
    assert!(matches!(
        solver.step(&scene, &mut pose, -0.01),
        Err(EvalError::InvalidData(_))
    ));
    assert!(matches!(
        solver.step(&scene, &mut pose, f32::NAN),
        Err(EvalError::NonFinite(_))
    ));
    assert!(matches!(
        solver.step(&scene, &mut pose, f32::INFINITY),
        Err(EvalError::NonFinite(_))
    ));

    // Real step updates skin palette without panicking on zero-length or 1-joint chains.
    solver.step(&scene, &mut pose, 1.0 / 30.0).unwrap();
    assert_ne!(
        pose.skin_palette_world(skin).unwrap(),
        initial_palette.as_slice()
    );
    assert_eq!(pose.locals()[solo.index()], scene[solo].transform);

    // Empty scene without VRM succeeds as a validated no-op.
    let mut empty = Scene::new();
    empty.space = SceneSpace::GLTF;
    let mut empty_pose = ScenePose::default();
    SceneEvaluator::new()
        .evaluate_rest(&empty, &mut empty_pose)
        .unwrap();
    let mut empty_solver = VrmSpringBoneSolver::new(&empty, &empty_pose).unwrap();
    empty_solver
        .step(&empty, &mut empty_pose, 1.0 / 60.0)
        .unwrap();
    empty_solver.reset(&empty, &empty_pose).unwrap();

    // Valid non-glTF coordinate systems (such as Unity and WGPU) are supported.
    let mut unity_scene = Scene::new();
    unity_scene.space = SceneSpace::UNITY;
    let unity_pose = ScenePose::from_rest(&unity_scene).unwrap();
    VrmSpringBoneSolver::new(&unity_scene, &unity_pose).unwrap();

    // Preserve EvalError compact size invariant.
    assert!(std::mem::size_of::<EvalError>() <= 24);
}

#[test]
fn spring_bones_require_positive_finite_scene_units() {
    let (mut scene, _root, _head, _tip) =
        horizontal_chain_scene(VrmSpecVersion::V0, 0.5, 2.0, 0.4, true);
    let mut pose = ScenePose::from_rest(&scene).unwrap();
    for scale in [None, Some(1.0), Some(0.01), Some(0.001)] {
        scene.space.unit_scale_to_meters = scale;
        let mut solver = VrmSpringBoneSolver::new(&scene, &pose).unwrap();
        solver.reset(&scene, &pose).unwrap();
        solver.step(&scene, &mut pose, 0.0).unwrap();
    }

    scene.space.unit_scale_to_meters = Some(1.0);
    let mut solver = VrmSpringBoneSolver::new(&scene, &pose).unwrap();
    let expected = EvalError::InvalidData("VRM spring bones require a positive finite unit scale");
    for scale in [0.0, -0.01, f64::NAN, f64::INFINITY] {
        scene.space.unit_scale_to_meters = Some(scale);
        assert_eq!(
            VrmSpringBoneSolver::new(&scene, &pose).unwrap_err(),
            expected
        );
        assert_eq!(solver.reset(&scene, &pose).unwrap_err(), expected);
        assert_eq!(solver.step(&scene, &mut pose, 0.0).unwrap_err(), expected);
    }
}
