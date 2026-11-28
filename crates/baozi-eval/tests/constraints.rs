#![cfg(feature = "vrm")]

use baozi_core::{
    AnimationChannel, AnimationClip, AnimationClipId, AnimationInterpolation, AnimationTarget,
    AnimationValues, AuthoredTransform, Mat4, MetadataValue, Node, NodeId, Quat, Scene, SceneSpace,
    Vec3,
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
        &[(29, target), (71, source)],
        vec![(
            29,
            constraint("roll", 71, Some(("rollAxis", "X")), Some(0.5)),
        )],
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
        &[(0, target), (1, intermediate), (2, source)],
        vec![
            (0, constraint("rotation", 1, None, Some(0.5))),
            (1, constraint("rotation", 2, None, None)),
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
        &[
            (0, follower),
            (1, target),
            (2, target_ancestor),
            (3, source),
            (4, source_ancestor),
            (5, driver),
        ],
        vec![
            (0, constraint("rotation", 1, None, None)),
            (
                1,
                constraint("aim", 3, Some(("aimAxis", "NegativeX")), None),
            ),
            (2, constraint("rotation", 5, None, None)),
            (4, constraint("roll", 5, Some(("rollAxis", "Z")), None)),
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
        &[(0, target), (8, source)],
        vec![(
            0,
            constraint("aim", 8, Some(("aimAxis", "PositiveX")), None),
        )],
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
        &[(0, target), (1, source)],
        vec![(
            0,
            constraint("aim", 1, Some(("aimAxis", "PositiveZ")), None),
        )],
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
    set_vrm(
        &mut scene,
        &[(0, target), (1, source)],
        vec![(0, constraint("rotation", 1, None, None))],
    );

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
        &[(0, target), (1, source)],
        vec![(
            0,
            constraint("aim", 1, Some(("aimAxis", "PositiveX")), Some(0.0)),
        )],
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
    let projection = [(0, target), (1, parent), (2, source)];
    for target_constraint in [
        constraint("roll", 1, Some(("rollAxis", "Y")), None),
        constraint("aim", 2, Some(("aimAxis", "PositiveX")), None),
    ] {
        set_vrm(
            &mut scene,
            &projection,
            vec![
                (0, target_constraint),
                (1, constraint("rotation", 0, None, None)),
            ],
        );
        assert!(matches!(
            SceneEvaluator::with_vrm_constraints(&scene),
            Err(EvalError::InvalidData(message)) if message.contains("cycle")
        ));
    }
}

#[test]
fn reports_missing_or_out_of_range_projection_and_parent_ids() {
    let mut scene = Scene::new();
    let target = scene.add_root_node(Node::new());
    let source = scene.add_root_node(Node::new());
    let aim = || {
        vec![(
            0,
            constraint("aim", 1, Some(("aimAxis", "PositiveX")), None),
        )]
    };
    for projection in [
        vec![(0, target)],
        vec![(0, target), (1, NodeId(u32::MAX))],
        vec![(0, target), (1, target)],
    ] {
        set_vrm(&mut scene, &projection, aim());
        assert!(matches!(
            SceneEvaluator::with_vrm_constraints(&scene),
            Err(EvalError::InvalidData(_))
        ));
    }

    set_vrm(&mut scene, &[(0, target), (1, source)], aim());
    scene[target].parent = Some(NodeId(u32::MAX));
    assert!(matches!(
        SceneEvaluator::with_vrm_constraints(&scene),
        Err(EvalError::InvalidData(_))
    ));
}

#[test]
fn rejects_known_changes_to_the_authored_axis_basis() {
    let mut scene = Scene::new();
    let target = scene.add_root_node(Node::new());
    let source = scene.add_root_node(Node::new());
    set_vrm(
        &mut scene,
        &[(0, target), (1, source)],
        vec![(0, constraint("roll", 1, Some(("rollAxis", "X")), None))],
    );
    scene.space = SceneSpace::WGPU;
    assert!(matches!(
        SceneEvaluator::with_vrm_constraints(&scene),
        Err(EvalError::Unsupported(_))
    ));
}

fn set_vrm(
    scene: &mut Scene,
    projection: &[(u32, NodeId)],
    constraints: Vec<(u32, MetadataValue)>,
) {
    let nodes = MetadataValue::Map(
        projection
            .iter()
            .map(|(index, id)| (index.to_string(), MetadataValue::Uint(u64::from(id.0))))
            .collect(),
    );
    let constraints = MetadataValue::Map(
        constraints
            .into_iter()
            .map(|(index, value)| (index.to_string(), value))
            .collect(),
    );
    scene.metadata.insert(
        "vrm".into(),
        object([
            ("nodeConstraints", constraints),
            ("projection", object([("nodes", nodes)])),
        ]),
    );
}

fn constraint(
    kind: &str,
    source: u64,
    axis: Option<(&str, &str)>,
    weight: Option<f64>,
) -> MetadataValue {
    let mut properties =
        std::collections::BTreeMap::from([("source".into(), MetadataValue::Uint(source))]);
    if let Some((key, axis)) = axis {
        properties.insert(key.into(), MetadataValue::String(axis.into()));
    }
    if let Some(weight) = weight {
        properties.insert("weight".into(), MetadataValue::Float(weight));
    }
    object([
        ("specVersion", MetadataValue::String("1.0".into())),
        (
            "constraint",
            object([(kind, MetadataValue::Map(properties))]),
        ),
    ])
}

fn object<const N: usize>(fields: [(&str, MetadataValue); N]) -> MetadataValue {
    MetadataValue::Map(
        fields
            .into_iter()
            .map(|(key, value)| (key.into(), value))
            .collect(),
    )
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
