use super::*;

#[test]
fn fitting_an_external_scene_preserves_skin_and_animation_local_frames() {
    use baozi_core::{
        AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
        InfluenceRows, Mat4, Skin,
    };

    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![[2.0_f64, 1.0, 0.0], [4.0, 1.0, 0.0], [2.0, 3.0, 0.0]].into(),
    );
    let weights = InfluenceRows::new(vec![0, 1, 2, 3], vec![0; 3], vec![1.0; 3]);
    primitive.influences = Some(weights.clone());
    let (node, _) = placed_mesh(&mut scene, primitive);
    let joint = scene.add_child_node(node, Node::new()).unwrap();
    let skin = scene.add_skin(Skin::new(vec![joint], vec![Mat4::IDENTITY]));
    let instance = scene[node].mesh_instances[0];
    scene[instance].skin = Some(skin);
    let animation_values = AnimationValues::Vec3(vec![[0.0; 3], [0.5, 0.0, 0.0]]);
    scene.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::NodeTranslation(joint),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            animation_values.clone(),
        )],
    ));
    let mut resolver = MemoryAssetResolver::new();
    resolver.insert("rigged", scene);
    let value = json!({
        "schema_version": 1,
        "defs": {
            "raw": {"op":"external_part", "logical_ref":"rigged"},
            "fitted": {"op":"fit_bounds", "source":"raw", "target_extent_m":4.0}
        },
        "roots": [{"source":"fitted"}]
    });
    let model = compile(&value, &mut resolver).unwrap();
    let scene = &model.scene;
    assert_eq!(
        bounds(&world_points(scene)[0]),
        [[-2.0, 0.0, 0.0], [2.0, 4.0, 0.0]]
    );
    let instance = &scene.mesh_instances[0];
    let skin = &scene[instance.skin.unwrap()];
    let channel = &scene.animations[0].channels[0];
    assert_eq!(
        channel.target,
        AnimationTarget::NodeTranslation(skin.joints[0])
    );
    assert_eq!(channel.values, animation_values);
    assert_eq!(skin.inverse_bind_matrices, [Mat4::IDENTITY]);
    assert_eq!(
        scene[instance.mesh].primitives[0].influences.as_ref(),
        Some(&weights)
    );
    let worlds = scene.compute_world_transforms();
    let mut palette = Vec::new();
    let mesh_inverse = worlds[instance.node].inverse().unwrap();
    skin.compute_palette(&worlds, Some(mesh_inverse), &mut palette)
        .unwrap();
    assert_eq!(palette, [Mat4::IDENTITY]);
}

#[test]
fn external_bounds_use_instance_morphs_and_the_skinned_rest_pose() {
    use baozi_core::{
        InfluenceRows, Mat4, MorphDelta, MorphMode, MorphTargetDeltas, MorphTargetInfo, Skin,
    };
    use baozi_model::{ModelLedger, external::external_scene_bounds};

    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [0.0_f64, 1.0, 0.0],
            [2.0, 1.0, 0.0],
            [0.0, 3.0, 2.0],
            [900.0; 3],
        ]
        .into(),
    );
    primitive.indices = Some(vec![0, 1, 2]);
    primitive.morph_deltas = vec![
        MorphTargetDeltas::default().with_positions(Some(MorphDelta::Dense(vec![
            [0.0; 3],
            [4.0, 0.0, 0.0],
            [0.0, 2.0, 0.0],
            [100.0; 3],
        ]))),
        MorphTargetDeltas::default().with_positions(Some(MorphDelta::Sparse {
            indices: vec![2],
            values: vec![[0.0, 7.0, 4.0]],
        })),
    ];
    primitive.influences = Some(InfluenceRows::new(
        vec![0, 1, 2, 3, 4],
        vec![0; 4],
        vec![1.0; 4],
    ));
    let (first, mesh) = placed_mesh(&mut scene, primitive);
    scene[mesh].morph_targets = vec![
        MorphTargetInfo::default(),
        MorphTargetInfo::default().with_mode(MorphMode::Absolute),
    ];
    scene[mesh].default_morph_weights = vec![0.5, 0.0];
    let translation = |translation: [f32; 3]| AuthoredTransform::Trs {
        translation: translation.into(),
        rotation: Quat::IDENTITY,
        scale: [1.0; 3].into(),
    };
    let mut joint_parent = Node::new();
    joint_parent.transform = translation([10.0, 2.0, 1.0]);
    joint_parent.visible = false;
    let joint_parent = scene.add_root_node(joint_parent);
    let mut joint = Node::new();
    joint.transform = translation([0.0, 1.0, 0.0]);
    let joint = scene.add_child_node(joint_parent, joint).unwrap();
    let skin = scene.add_skin(Skin::new(
        vec![joint],
        vec![translation([-1.0, 0.0, 0.0]).to_matrix()],
    ));
    let instance = scene[first].mesh_instances[0];
    scene[instance].skin = Some(skin);
    let mut second = Node::new();
    second.transform = translation([5.0, 0.0, 0.0]);
    let second = scene.add_root_node(second);
    let second = scene.add_mesh_instance(second, mesh).unwrap();
    scene[second].skin = Some(skin);
    scene[second].morph_weights = Some(vec![1.0, 0.5]);
    scene[second].instance_transforms = Some(vec![translation([8.0, 0.0, 0.0])]);

    let rest = external_scene_bounds(
        &scene,
        &mut ModelLedger::new(&ModelBudget::default()),
        CsgControl::default(),
    )
    .unwrap()
    .unwrap();
    assert_eq!([rest.min, rest.max], [[9.0, 4.0, 1.0], [23.0, 10.0, 4.0]]);

    let mut resolver = MemoryAssetResolver::new();
    resolver.insert("rigged", scene);
    let model = compile(&json!({
        "schema_version": 1,
        "defs": {
            "raw": {"op":"external_part", "logical_ref":"rigged"},
            "fitted": {"op":"fit_bounds", "source":"raw", "target_extent_m":28.0},
            "block": {"op":"box", "size":[2,2,2]},
            "attached": {"op":"attach_socket", "target":"raw", "target_socket":{"anchor":"top_center"},
                         "child":"block", "child_socket":{"anchor":"center"}},
            "proxy": {"op":"collision_proxy", "source":"raw", "margin_m":0.5}
        },
        "roots":[{"source":"fitted"}, {"source":"attached"}, {"source":"proxy"}]
    }), &mut resolver).unwrap();

    let scene = &model.scene;
    let worlds = scene.compute_world_transforms();
    let mut palette = Vec::new();
    let mut fitted = Vec::new();
    for (instance, morphed) in scene.mesh_instances.iter().zip([
        [[0.0, 1.0, 0.0], [4.0, 1.0, 0.0], [0.0, 4.0, 2.0]],
        [[0.0, 1.0, 0.0], [6.0, 1.0, 0.0], [0.0, 7.0, 3.0]],
    ]) {
        let frame = if let Some(locals) = &instance.instance_transforms {
            let node_world = worlds[instance.node];
            node_world * locals[0].to_matrix() * node_world.inverse().unwrap()
        } else {
            Mat4::IDENTITY
        };
        scene[instance.skin.unwrap()]
            .compute_palette(&worlds, None, &mut palette)
            .unwrap();
        fitted.extend(morphed.map(|point| (frame * palette[0]).transform_point3_f64(point)));
    }
    assert_eq!(bounds(&fitted), [[-14.0, 0.0, -3.0], [14.0, 12.0, 3.0]]);
    let measured = world_points(scene);
    assert_eq!(bounds(&measured[4]), [[15.0, 9.0, 1.5], [17.0, 11.0, 3.5]]);
    assert_eq!(bounds(&measured[5]), [[8.5, 3.5, 0.5], [23.5, 10.5, 4.5]]);
}
