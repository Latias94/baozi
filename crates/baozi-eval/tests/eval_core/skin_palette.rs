use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    AuthoredTransform, InfluenceRows, LogicalMesh, Mat4, MeshInstanceId, Node, Primitive, Quat,
    Scene, Skin, TopologyKind, Vec3,
};
use baozi_eval::{EvalError, EvaluatedPrimitive, SceneEvaluator, ScenePose};

fn transform(translation: [f32; 3], scale: [f32; 3]) -> AuthoredTransform {
    AuthoredTransform::Trs {
        translation: translation.into(),
        rotation: Quat::IDENTITY,
        scale: scale.into(),
    }
}

fn node(transform: AuthoredTransform) -> Node {
    let mut node = Node::new();
    node.transform = transform;
    node
}

fn palette_scene(mesh_scale: [f32; 3], joint_translations: &[[f32; 3]]) -> (Scene, MeshInstanceId) {
    let mut scene = Scene::new();
    let mesh_node = scene.add_root_node(node(transform([0.0; 3], mesh_scale)));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![Primitive::new(
        TopologyKind::Points,
        vec![[0.0_f32; 3]].into(),
    )]));
    let instance = scene.add_mesh_instance(mesh_node, mesh).unwrap();
    let joints = joint_translations
        .iter()
        .map(|&translation| scene.add_root_node(node(transform(translation, [1.0; 3]))))
        .collect();
    let skin = scene.add_skin(Skin::new(
        joints,
        vec![Mat4::IDENTITY; joint_translations.len()],
    ));
    scene[instance].skin = Some(skin);
    scene.validate().unwrap();
    (scene, instance)
}

#[test]
fn animated_gpu_palette_matches_cpu_for_single_and_batched_draws() {
    let mut scene = Scene::new();
    let parent = scene.add_root_node(node(AuthoredTransform::Matrix(Mat4::from_cols_array_2d([
        [0.0, 2.0, 0.0, 0.0],
        [-3.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [10.0, -5.0, 2.0, 1.0],
    ]))));
    let mesh_node = scene
        .add_child_node(parent, node(transform([2.0, 1.0, 0.0], [1.0; 3])))
        .unwrap();
    let batch_node = scene
        .add_child_node(parent, node(transform([1.0, -1.0, -1.0], [1.0; 3])))
        .unwrap();
    let first_joint = scene.add_root_node(node(transform([5.0, 2.0, -2.0], [2.0, 1.0, 1.0])));
    let second_joint = scene.add_root_node(node(transform([0.0, 3.0, 2.0], [1.0; 3])));
    let skin = scene.add_skin(Skin::new(
        vec![first_joint, second_joint],
        vec![
            transform([1.0, 2.0, 0.0], [1.0; 3]).to_matrix(),
            Mat4::IDENTITY,
        ],
    ));
    let points = [[1.0_f32, 2.0, 1.0], [-2.0, 1.0, 3.0], [0.0; 3]];
    let mut primitive = Primitive::new(TopologyKind::Points, points.to_vec().into());
    let influences = InfluenceRows::new(vec![0, 2, 3, 3], vec![0, 1, 1], vec![0.25, 0.25, 1.0]);
    primitive.influences = Some(influences.clone());
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let single = scene.add_mesh_instance(mesh_node, mesh).unwrap();
    let batch = scene.add_mesh_instance(batch_node, mesh).unwrap();
    let empty_batch = scene.add_mesh_instance(batch_node, mesh).unwrap();
    for id in [single, batch, empty_batch] {
        scene[id].skin = Some(skin);
    }
    let placements = [
        transform([3.0, 2.0, 0.0], [1.0; 3]),
        transform([-1.0, 4.0, 2.0], [-2.0, 1.0, 1.0]),
    ];
    scene[batch].instance_transforms = Some(placements.to_vec());
    scene[empty_batch].instance_transforms = Some(Vec::new());
    let clip = scene.add_animation(AnimationClip::new(
        1.0,
        [
            (mesh_node, [[2.0, 1.0, 0.0], [4.0, 0.0, 0.0]]),
            (first_joint, [[5.0, 2.0, -2.0], [9.0, 0.0, 2.0]]),
        ]
        .into_iter()
        .map(|(node, values)| {
            AnimationChannel::new(
                AnimationTarget::NodeTranslation(node),
                AnimationInterpolation::Linear,
                vec![0.0, 1.0],
                AnimationValues::Vec3(values.to_vec()),
            )
        })
        .collect(),
    ));
    scene.validate().unwrap();

    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::from_rest(&scene).unwrap();
    let mut palette = vec![Mat4::IDENTITY; 4];
    let storage = palette.as_ptr();
    let mut draw = EvaluatedPrimitive::default();
    for (time, first_world_point) in [(None, [9.0, 6.0, -1.0]), (Some(0.5), [11.0, 5.0, 1.0])] {
        if let Some(time) = time {
            evaluator
                .evaluate_clip(&scene, clip, time, &mut pose)
                .unwrap();
        }
        let world_palette = pose.skin_palette_world(skin).unwrap();
        assert_eq!(
            world_palette[0]
                .transform_point3(Vec3::from(points[0]))
                .to_array(),
            first_world_point
        );
        pose.skin_palette_for_instance(&scene, empty_batch, &mut palette)
            .unwrap();
        let shared_palette = <[Mat4; 2]>::try_from(palette.as_slice()).unwrap();
        for (instance, placement, local) in [
            (single, 0, Mat4::IDENTITY),
            (batch, 0, placements[0].to_matrix()),
            (batch, 1, placements[1].to_matrix()),
        ] {
            pose.skin_palette_for_instance(&scene, instance, &mut palette)
                .unwrap();
            if instance == batch {
                assert_eq!(palette, shared_palette);
            } else {
                assert_ne!(palette, shared_palette);
            }
            assert_eq!(palette.as_ptr(), storage);
            evaluator
                .deform_primitive_at(&scene, &pose, instance, placement, 0, &mut draw)
                .unwrap();
            let model = pose.worlds()[scene[instance].node] * local;
            for (vertex, point) in points.into_iter().enumerate() {
                let point = point.map(f64::from);
                let (joints, weights) = influences.row(vertex).unwrap();
                let from_palette = if joints.is_empty() {
                    model.transform_point3_f64(point)
                } else {
                    let mut sum = [0.0; 3];
                    for (&joint, &weight) in joints.iter().zip(weights) {
                        let world_point =
                            (model * palette[joint as usize]).transform_point3_f64(point);
                        for (value, coordinate) in sum.iter_mut().zip(world_point) {
                            *value += f64::from(weight) * coordinate;
                        }
                    }
                    sum
                };
                for (actual, expected) in from_palette.into_iter().zip(draw.positions[vertex]) {
                    assert!(
                        (actual - f64::from(expected)).abs() < 1e-5,
                        "{time:?}, placement {placement}, vertex {vertex}: {actual} != {expected}"
                    );
                }
            }
        }
    }
}

#[test]
fn rejects_a_foreign_scene_with_the_same_arena_lengths() {
    let (scene, instance) = palette_scene([1.0; 3], &[[0.0; 3]]);
    let mut other_scene = scene.clone();
    other_scene[scene[instance].node].transform = transform([6.0, 0.0, 0.0], [1.0; 3]);
    let pose = ScenePose::from_rest(&scene).unwrap();
    let scene = Box::new(scene);
    let mut out = Vec::new();
    pose.skin_palette_for_instance(&scene, instance, &mut out)
        .unwrap();
    assert_eq!(out, [Mat4::IDENTITY]);
    assert!(matches!(
        pose.skin_palette_for_instance(&other_scene, instance, &mut out),
        Err(EvalError::InvalidData(_))
    ));
    assert!(out.is_empty());
}

#[test]
fn rejects_out_of_range_instances_and_unusable_poses() {
    let (mut scene, instance) = palette_scene([1.0; 3], &[[0.0; 3]]);
    let mut pose = ScenePose::default();
    let mut out = vec![Mat4::IDENTITY];
    assert!(matches!(
        pose.skin_palette_for_instance(&scene, instance, &mut out),
        Err(EvalError::InvalidData(_))
    ));
    assert!(out.is_empty());

    pose.reset_to_rest(&scene).unwrap();
    out.push(Mat4::IDENTITY);
    assert!(matches!(
        pose.skin_palette_for_instance(&scene, MeshInstanceId::new(u32::MAX), &mut out),
        Err(EvalError::InvalidData(_))
    ));
    assert!(out.is_empty());

    let mesh_node = scene[instance].node;
    scene[mesh_node].transform = transform([f32::NAN, 0.0, 0.0], [1.0; 3]);
    assert!(pose.reset_to_rest(&scene).is_err());
    out.push(Mat4::IDENTITY);
    assert!(matches!(
        pose.skin_palette_for_instance(&scene, instance, &mut out),
        Err(EvalError::InvalidData(_))
    ));
    assert!(out.is_empty());
}

#[test]
fn singular_mesh_world_errors_only_when_a_skin_is_selected() {
    let (mut scene, instance) = palette_scene([0.0, 1.0, 1.0], &[[0.0; 3]]);
    let mut pose = ScenePose::from_rest(&scene).unwrap();
    let mut out = vec![Mat4::IDENTITY];
    assert!(matches!(
        pose.skin_palette_for_instance(&scene, instance, &mut out),
        Err(EvalError::InvalidData(_))
    ));
    assert!(out.is_empty());

    scene[instance].skin = None;
    pose.reset_to_rest(&scene).unwrap();
    out.push(Mat4::IDENTITY);
    pose.skin_palette_for_instance(&scene, instance, &mut out)
        .unwrap();
    assert!(out.is_empty());
}

#[test]
fn overflow_in_a_later_joint_discards_the_entire_output() {
    let (scene, instance) =
        palette_scene([f32::MIN_POSITIVE, 1.0, 1.0], &[[0.0; 3], [8.0, 0.0, 0.0]]);
    let pose = ScenePose::from_rest(&scene).unwrap();
    let mut out = vec![Mat4::IDENTITY];
    assert!(matches!(
        pose.skin_palette_for_instance(&scene, instance, &mut out),
        Err(EvalError::NonFinite(_))
    ));
    assert!(out.is_empty());
}
