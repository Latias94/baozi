#![cfg(feature = "vrm")]

use VrmConstraintKind::{Aim, Roll, Rotation};
use baozi_core::{
    AnimationChannel, AnimationClip, AnimationClipId, AnimationInterpolation, AnimationTarget,
    AnimationValues, AuthoredTransform, Mat4, Node, NodeId, Quat, Scene, SceneSpace, Vec3,
    vrm::{
        VrmAimAxis, VrmConstraintKind, VrmData, VrmNodeConstraint, VrmNodeConstraintBinding,
        VrmRollAxis, VrmSpecVersion,
    },
};
use baozi_eval::{EvalError, SceneEvaluator, ScenePose};

const X: Vec3 = Vec3::new(1.0, 0.0, 0.0);
const Y: Vec3 = Vec3::new(0.0, 1.0, 0.0);
const Z: Vec3 = Vec3::new(0.0, 0.0, 1.0);

#[test]
fn roll_transfers_only_the_weighted_twist_in_the_destination_rest_frame() {
    let mut scene = Scene::new();
    let source_rest = turn(Z, 90.0);
    let target_rest = turn(Y, 90.0);
    let target = scene.add_root_node(node(Vec3::ONE, target_rest, Vec3::new(2.0, 3.0, 4.0)));
    let source = scene.add_root_node(node(Vec3::ZERO, source_rest, Vec3::ONE));
    let source_rotation =
        target_rest * turn(Y, 60.0) * turn(X, 90.0) * target_rest.conjugate() * source_rest;
    let clip = rotation_clip(&mut scene, source, source_rotation);
    set_vrm(
        &mut scene,
        vec![bind(target, source, Roll(VrmRollAxis::X), 0.5)],
    );

    let mut pose = ScenePose::default();
    SceneEvaluator::with_vrm_constraints(&scene)
        .unwrap()
        .evaluate_clip(&scene, clip, 1.0, &mut pose)
        .unwrap();
    assert_rotation(&pose, target, target_rest * turn(X, 45.0));
    near(
        pose.worlds()[target].transform_point3(Vec3::ZERO),
        Vec3::ONE,
    );
    near(
        pose.worlds()[target].transform_vector3(X),
        Vec3::new(0.0, 0.0, -2.0),
    );
}

#[test]
fn rotation_reads_constrained_local_rotations_in_reverse_arena_order() {
    let mut scene = Scene::new();
    let target_rest = turn(Y, 35.0);
    let intermediate_rest = turn(X, 30.0);
    let source_rest = turn(Y, 90.0);
    let target = scene.add_root_node(node(Vec3::ZERO, target_rest, Vec3::ONE));
    let intermediate = scene.add_root_node(node(Vec3::ZERO, intermediate_rest, Vec3::ONE));
    let source = scene.add_root_node(node(Vec3::ZERO, source_rest, Vec3::ONE));
    let clip = rotation_clip(&mut scene, source, source_rest * turn(Z, 90.0));
    set_vrm(
        &mut scene,
        vec![
            bind(target, intermediate, Rotation, 0.5),
            bind(intermediate, source, Rotation, 1.0),
        ],
    );

    let mut pose = ScenePose::default();
    let evaluator = SceneEvaluator::with_vrm_constraints(&scene).unwrap();
    evaluator
        .evaluate_clip(&scene, clip, 1.0, &mut pose)
        .unwrap();
    assert_rotation(&pose, intermediate, intermediate_rest * turn(Z, 90.0));
    assert_rotation(&pose, target, target_rest * turn(Z, 45.0));

    evaluator.evaluate_rest(&scene, &mut pose).unwrap();
    assert_rotation(&pose, intermediate, intermediate_rest);
    assert_rotation(&pose, target, target_rest);
}

#[test]
fn aim_reads_the_updated_source_and_destination_parent_chains() {
    let mut scene = Scene::new();
    let follower = scene.add_root_node(Node::new());
    let target_ancestor = scene.add_root_node(Node::new());
    let target_parent = scene
        .add_child_node(target_ancestor, node(Y, Quat::IDENTITY, Vec3::ONE))
        .unwrap();
    let target = scene
        .add_child_node(target_parent, node(X, Quat::IDENTITY, Vec3::ONE))
        .unwrap();
    let source_ancestor = scene.add_root_node(Node::new());
    let source = scene
        .add_child_node(source_ancestor, node(X, Quat::IDENTITY, Vec3::ONE))
        .unwrap();
    let driver = scene.add_root_node(Node::new());
    let clip = rotation_clip(&mut scene, driver, turn(Z, 90.0));
    set_vrm(
        &mut scene,
        vec![
            bind(follower, target, Rotation, 1.0),
            bind(target, source, Aim(VrmAimAxis::NegativeX), 1.0),
            bind(target_ancestor, driver, Rotation, 1.0),
            bind(source_ancestor, driver, Roll(VrmRollAxis::Z), 1.0),
        ],
    );

    let mut pose = ScenePose::default();
    SceneEvaluator::with_vrm_constraints(&scene)
        .unwrap()
        .evaluate_clip(&scene, clip, 1.0, &mut pose)
        .unwrap();
    assert_rotation(&pose, follower, turn(Z, 90.0));
    near(pose.worlds()[target].transform_point3(Vec3::ZERO), Y - X);
    near(pose.worlds()[source].transform_point3(Vec3::ZERO), Y);
    near(pose.worlds()[target].transform_vector3(-X), X);
}

#[test]
fn aim_handles_opposite_and_coincident_directions() {
    let mut scene = Scene::new();
    let target_rest = turn(Z, 90.0);
    let parent = scene.add_root_node(node(X * 0.1, Quat::IDENTITY, Vec3::ONE));
    let target = scene
        .add_child_node(parent, node(X * 0.2, target_rest, Vec3::ONE))
        .unwrap();
    let source = scene
        .add_child_node(parent, node(X * 0.2 - Y, Quat::IDENTITY, Vec3::ONE))
        .unwrap();
    set_vrm(
        &mut scene,
        vec![bind(target, source, Aim(VrmAimAxis::PositiveX), 1.0)],
    );

    let mut pose = ScenePose::default();
    let evaluator = SceneEvaluator::with_vrm_constraints(&scene).unwrap();
    evaluator.evaluate_rest(&scene, &mut pose).unwrap();
    near(pose.worlds()[target].transform_vector3(X), -Y);

    scene[source].transform = node(X * 0.2, Quat::IDENTITY, Vec3::ONE).transform;
    evaluator.evaluate_rest(&scene, &mut pose).unwrap();
    assert_rotation(&pose, target, target_rest);
}

#[test]
fn aim_preserves_a_matrix_target_under_a_scaled_and_reflected_parent() {
    let mut scene = Scene::new();
    let parent = scene.add_root_node(node(X, turn(Z, 90.0), Vec3::new(-2.0, 3.0, 1.0)));
    let mut target_node = Node::new();
    target_node.transform =
        AuthoredTransform::Matrix(Mat4::from_trs(Y, turn(X, 35.0), Vec3::new(1.0, 2.0, -3.0)));
    let target = scene.add_child_node(parent, target_node).unwrap();
    let source = scene.add_root_node(node(Y * 2.0 + Z, Quat::IDENTITY, Vec3::ONE));
    set_vrm(
        &mut scene,
        vec![bind(target, source, Aim(VrmAimAxis::PositiveZ), 1.0)],
    );

    let mut pose = ScenePose::default();
    SceneEvaluator::with_vrm_constraints(&scene)
        .unwrap()
        .evaluate_rest(&scene, &mut pose)
        .unwrap();
    let AuthoredTransform::Matrix(sample) = pose.locals()[target.index()] else {
        panic!("constraint changed the transform representation");
    };
    let local_scale = [X, Y, Z].map(|axis| sample.transform_vector3(axis).length());
    near(Vec3::from(local_scale), Vec3::new(1.0, 2.0, 3.0));
    assert!(sample.determinant3x3_f64() < 0.0);
    assert_eq!(sample.transform_point3(Vec3::ZERO), Y);
    near(
        pose.worlds()[target]
            .transform_vector3(Z)
            .normalize_or_zero(),
        Vec3::new(2.0, 2.0, 1.0).normalize_or_zero(),
    );
}

#[test]
fn local_constraint_can_read_a_descendant_without_a_world_dependency() {
    let mut scene = Scene::new();
    let target = scene.add_root_node(Node::new());
    let source = scene.add_child_node(target, Node::new()).unwrap();
    let clip = rotation_clip(&mut scene, source, turn(Z, 90.0));
    set_vrm(&mut scene, vec![bind(target, source, Rotation, 1.0)]);

    let mut pose = ScenePose::default();
    SceneEvaluator::new()
        .evaluate_clip(&scene, clip, 1.0, &mut pose)
        .unwrap();
    assert_rotation(&pose, target, Quat::IDENTITY);
    SceneEvaluator::with_vrm_constraints(&scene)
        .unwrap()
        .evaluate_clip(&scene, clip, 1.0, &mut pose)
        .unwrap();
    assert_rotation(&pose, target, turn(Z, 90.0));
}

#[test]
fn aim_at_zero_weight_keeps_rest_rotation_even_with_a_singular_parent() {
    let mut scene = Scene::new();
    let parent = scene.add_root_node(node(Vec3::ZERO, Quat::IDENTITY, Vec3::new(1.0, 0.0, 1.0)));
    let rest = turn(X, 30.0);
    let target = scene
        .add_child_node(parent, node(Vec3::ZERO, rest, Vec3::ONE))
        .unwrap();
    let source = scene.add_root_node(node(Y, Quat::IDENTITY, Vec3::ONE));
    let clip = rotation_clip(&mut scene, target, turn(Z, 90.0));
    set_vrm(
        &mut scene,
        vec![bind(target, source, Aim(VrmAimAxis::PositiveX), 0.0)],
    );

    let mut pose = ScenePose::default();
    SceneEvaluator::with_vrm_constraints(&scene)
        .unwrap()
        .evaluate_clip(&scene, clip, 1.0, &mut pose)
        .unwrap();
    assert_rotation(&pose, target, rest);
}

#[test]
fn reports_cycles_in_local_and_mixed_world_dependencies() {
    let mut scene = Scene::new();
    let target = scene.add_root_node(Node::new());
    let parent = scene.add_root_node(Node::new());
    let source = scene.add_child_node(parent, Node::new()).unwrap();
    for target_constraint in [
        bind(target, parent, Roll(VrmRollAxis::Y), 1.0),
        bind(target, source, Aim(VrmAimAxis::PositiveX), 1.0),
    ] {
        set_vrm(
            &mut scene,
            vec![target_constraint, bind(parent, target, Rotation, 1.0)],
        );
        assert!(matches!(
            SceneEvaluator::with_vrm_constraints(&scene),
            Err(EvalError::InvalidData(message)) if message.contains("cycle")
        ));
    }
}

#[test]
fn rejects_invalid_bindings_and_parent_ids_before_scheduling() {
    let mut scene = Scene::new();
    let target = scene.add_root_node(Node::new());
    let source = scene.add_root_node(Node::new());
    let invalid = NodeId(u32::MAX);
    let aim = |target, source| bind(target, source, Aim(VrmAimAxis::PositiveX), 1.0);
    for (constraints, message) in [
        (
            vec![aim(invalid, source)],
            "VRM constraint target is out of range",
        ),
        (
            vec![aim(target, invalid)],
            "VRM constraint source is out of range",
        ),
        (
            vec![aim(target, target)],
            "VRM constraint dependency cycle: a node constrains itself",
        ),
        (
            vec![aim(target, source), bind(target, source, Rotation, 0.5)],
            "VRM node has multiple constraints",
        ),
    ] {
        set_vrm(&mut scene, constraints);
        assert_eq!(
            SceneEvaluator::with_vrm_constraints(&scene).unwrap_err(),
            EvalError::InvalidData(message)
        );
    }

    set_vrm(&mut scene, vec![aim(target, source)]);
    scene[target].parent = Some(invalid);
    assert_eq!(
        SceneEvaluator::with_vrm_constraints(&scene).unwrap_err(),
        EvalError::InvalidData("VRM hierarchy parent is out of range")
    );
}

#[test]
fn rejects_nonfinite_and_out_of_range_constraint_weights() {
    let mut scene = Scene::new();
    let target = scene.add_root_node(Node::new());
    let source = scene.add_root_node(Node::new());
    let nonfinite = EvalError::NonFinite("VRM constraint weight");
    let out_of_range = EvalError::InvalidData("VRM constraint weight is outside [0, 1]");
    for (weight, expected) in [
        (f32::NAN, nonfinite.clone()),
        (f32::INFINITY, nonfinite),
        (-0.1, out_of_range.clone()),
        (1.1, out_of_range),
    ] {
        set_vrm(&mut scene, vec![bind(target, source, Rotation, weight)]);
        assert_eq!(
            SceneEvaluator::with_vrm_constraints(&scene).unwrap_err(),
            expected
        );
    }
}

#[test]
fn accepts_valid_non_gltf_spaces_and_rejects_non_orthogonal_axes() {
    let mut scene = Scene::new();
    let target = scene.add_root_node(Node::new());
    let source = scene.add_root_node(Node::new());
    set_vrm(
        &mut scene,
        vec![bind(target, source, Roll(VrmRollAxis::X), 1.0)],
    );
    for space in [SceneSpace::WGPU, SceneSpace::UNITY, SceneSpace::BLENDER] {
        scene.space = space;
        SceneEvaluator::with_vrm_constraints(&scene).unwrap();
    }
    scene.space = SceneSpace {
        up_axis: Some(baozi_core::Axis::PosY),
        front_axis: Some(baozi_core::Axis::PosY),
        ..SceneSpace::GLTF
    };
    assert!(matches!(
        SceneEvaluator::with_vrm_constraints(&scene),
        Err(EvalError::InvalidData(_))
    ));
}

fn set_vrm(scene: &mut Scene, constraints: Vec<VrmNodeConstraintBinding>) {
    let mut vrm = VrmData::new(VrmSpecVersion::V1);
    vrm.node_constraints = constraints;
    scene.vrm = Some(Box::new(vrm));
}

fn bind(
    target: NodeId,
    source: NodeId,
    kind: VrmConstraintKind,
    weight: f32,
) -> VrmNodeConstraintBinding {
    VrmNodeConstraintBinding::new(target, VrmNodeConstraint::new(source, weight, kind))
}

fn rotation_clip(scene: &mut Scene, target: NodeId, rotation: Quat) -> AnimationClipId {
    let AuthoredTransform::Trs { rotation: rest, .. } = scene[target].transform else {
        panic!("rotation clip requires a TRS-authored node")
    };
    let channel = AnimationChannel::new(
        AnimationTarget::NodeRotation(target),
        AnimationInterpolation::Slerp,
        vec![0.0, 1.0],
        AnimationValues::Quat(vec![rest.to_array(), rotation.to_array()]),
    );
    scene.add_animation(AnimationClip::new(1.0, vec![channel]))
}

fn node(translation: Vec3, rotation: Quat, scale: Vec3) -> Node {
    let mut node = Node::new();
    node.transform = AuthoredTransform::Trs {
        translation,
        rotation,
        scale,
    };
    node
}

fn turn(axis: Vec3, degrees: f32) -> Quat {
    let (sin, cos) = (degrees.to_radians() * 0.5).sin_cos();
    Quat::from_xyzw(axis.x * sin, axis.y * sin, axis.z * sin, cos)
}

fn assert_rotation(pose: &ScenePose, node: NodeId, expected: Quat) {
    let AuthoredTransform::Trs { rotation, .. } = pose.locals()[node.index()] else {
        panic!("constraint changed the transform representation")
    };
    let actual = Mat4::from_trs(Vec3::ZERO, rotation, Vec3::ONE);
    let expected = Mat4::from_trs(Vec3::ZERO, expected, Vec3::ONE);
    for axis in [X, Y, Z] {
        near(
            actual.transform_vector3(axis),
            expected.transform_vector3(axis),
        );
    }
}

fn near(actual: Vec3, expected: Vec3) {
    assert!(
        (actual - expected).length() < 2.0e-5,
        "actual {actual:?}, expected {expected:?}"
    );
}
