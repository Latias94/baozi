use baozi_core::{
    AnimationChannel, AnimationClip, AnimationClipId, AnimationInterpolation, AnimationTarget,
    AnimationValues, AttributeDomain, AuthoredTransform, CancellationToken, CustomAttribute,
    CustomAttributeData, InfluenceRows, Light, LightKind, LogicalMesh, Mat4, Material, MorphDelta,
    MorphTargetDeltas, MorphTargetInfo, Node, NodeId, Primitive, Quat, Scene, SceneSpace, Skin,
    TangentAttribute, TangentBasis, TexcoordChannel, TexcoordValues, TopologyKind, TypedAttribute,
    Vec3,
    vrm::{
        VrmAimAxis, VrmConstraintKind, VrmData, VrmNodeConstraint, VrmNodeConstraintBinding,
        VrmSpecVersion,
    },
};
use baozi_eval::{BakeOptions, EvalError, SceneEvaluator, ScenePose, bake_frame};

#[test]
fn bakes_the_selected_clip_and_keeps_the_authored_scene() {
    let mut scene = Scene::new();
    let node = scene.add_root_node(Node::new());
    let mesh = scene.add_mesh(LogicalMesh::new(vec![triangle()]));
    scene.add_mesh_instance(node, mesh).unwrap();
    translation_clip(&mut scene, node, [4.0, 0.0, 0.0]);
    let clip = translation_clip(&mut scene, node, [0.0, 8.0, 0.0]);
    let original = scene.clone();
    let baked = bake_frame(&scene, clip, 0.25).unwrap();
    assert_eq!(
        baked[node].transform.to_matrix(),
        translated([0.0, 2.0, 0.0])
    );
    assert_eq!(baked.meshes, scene.meshes);
    assert!(baked.animations.is_empty());
    baked.validate().unwrap();
    assert_eq!(scene, original);

    let evaluator = SceneEvaluator::new();
    let first = evaluator
        .bake_clip(&scene, AnimationClipId::new(0), 0.5)
        .unwrap();
    assert_eq!(
        first[node].transform.to_matrix(),
        translated([2.0, 0.0, 0.0])
    );
    assert!(matches!(
        evaluator.bake_clip(&scene, clip, f64::NAN),
        Err(EvalError::NonFinite(_))
    ));
    assert!(matches!(
        bake_frame(&scene, AnimationClipId::new(2), 0.0),
        Err(EvalError::InvalidData(_))
    ));
}

#[test]
fn bake_clip_with_applies_limits_and_the_unifier_and_propagates_cancellation() {
    let mut primitive = bound_triangle();
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Corner,
        vec![[0.0, 0.0, 1.0]; 3],
    ));
    let mut scene = skinned(primitive);
    let clip = translation_clip(&mut scene, NodeId(0), [2.0, 0.0, 0.0]);
    let original = scene.clone();
    let evaluator = SceneEvaluator::new();
    let unify = |source: &Primitive, _, _| {
        let mut unified = source.clone();
        unified.normals.as_mut().unwrap().domain = AttributeDomain::Vertex;
        Ok(unified)
    };
    let mut options = BakeOptions::default().with_vertex_unifier(&unify);
    options.max_meshes = 0;
    assert_eq!(
        evaluator.bake_clip_with(&scene, clip, 0.5, &options),
        Err(EvalError::LimitExceeded("baked meshes"))
    );
    options.max_meshes = 1;
    let baked = evaluator
        .bake_clip_with(&scene, clip, 0.5, &options)
        .unwrap();
    let primitive = &baked.meshes[0].primitives[0];
    assert_eq!(
        primitive.normals.as_ref().unwrap().domain,
        AttributeDomain::Vertex
    );
    assert_eq!(primitive.positions.get_f64(0), [1.0, 0.0, 0.0]);
    assert!(baked.animations.is_empty());

    let token = CancellationToken::new();
    options.cancellation = Some(token.clone());
    let cancelling_unifier = |source: &Primitive, vertices, indices| {
        token.cancel();
        unify(source, vertices, indices)
    };
    let options = options.with_vertex_unifier(&cancelling_unifier);
    assert_eq!(
        evaluator.bake_clip_with(&scene, clip, 0.5, &options),
        Err(EvalError::Cancelled)
    );
    assert_eq!(
        evaluator.bake_clip_with(&scene, clip, 0.5, &options),
        Err(EvalError::Cancelled)
    );
    assert_eq!(scene, original);
}

#[test]
fn sampled_visibility_is_baked_on_nodes_and_relocated_skin_hosts() {
    let mut scene = Scene::new();
    let parent = scene.add_root_node(Node::new());
    scene[parent].visible = false;
    let child = scene.add_child_node(parent, Node::new()).unwrap();
    scene[child].transform = AuthoredTransform::Matrix(translated([4.0, 0.0, 0.0]));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![bound_triangle()]));
    let skin = scene.add_skin(Skin::new(vec![child], vec![Mat4::IDENTITY]));
    let instance = scene.add_mesh_instance(child, mesh).unwrap();
    scene[instance].skin = Some(skin);
    let clip = scene.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::Pointer("/nodes/0/extensions/KHR_node_visibility/visible".into()),
            AnimationInterpolation::Step,
            vec![0.0, 1.0],
            AnimationValues::Bool(vec![false, true]),
        )],
    ));

    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    for (time, shown) in [(0.0, false), (1.0_f64.next_down(), false), (1.0, true)] {
        evaluator
            .evaluate_clip(&scene, clip, time, &mut pose)
            .unwrap();
        for baked in [
            bake_frame(&scene, clip, time).unwrap(),
            evaluator.bake_pose(&scene, &pose).unwrap(),
        ] {
            assert_eq!(baked[parent].visible, shown);
            assert!(baked[child].visible);
            assert_eq!(baked.is_node_visible(child), shown);
            assert_ne!(baked[instance].node, child);
            assert_eq!(baked.is_node_visible(baked[instance].node), shown);
        }
    }
    evaluator.evaluate_rest(&scene, &mut pose).unwrap();
    let rest = evaluator.bake_pose(&scene, &pose).unwrap();
    assert!(!rest.is_node_visible(rest[instance].node));
    assert!(!scene[parent].visible);
}

#[test]
fn bake_pose_checks_provenance_and_remaps_mixed_skin_placements() {
    let mut scene = Scene::new();
    let mut joint = Node::new();
    joint.transform = AuthoredTransform::Matrix(translated([4.0, 0.0, 0.0]));
    let joint = scene.add_root_node(joint);
    let mut owner = Node::new();
    owner.transform = AuthoredTransform::Matrix(translated([1.0, 0.0, 0.0]));
    let owner = scene.add_root_node(owner);
    let mesh = scene.add_mesh(LogicalMesh::new(vec![bound_triangle(), triangle()]));
    let unattached = scene.add_mesh(LogicalMesh::new(vec![triangle()]));
    scene[unattached].name = Some("Unattached".into());
    let instance = scene.add_mesh_instance(owner, mesh).unwrap();
    scene[instance].skin = Some(scene.add_skin(Skin::new(vec![joint], vec![Mat4::IDENTITY])));
    let extra = AuthoredTransform::Matrix(translated([2.0, 0.0, 0.0]));
    scene[instance].instance_transforms = Some(vec![extra, extra]);

    let evaluator = SceneEvaluator::new();
    assert!(matches!(
        evaluator.bake_pose(&scene, &ScenePose::default()),
        Err(EvalError::InvalidData(_))
    ));
    let pose = ScenePose::from_rest(&scene).unwrap();
    assert!(matches!(
        evaluator.bake_pose(&scene.clone(), &pose),
        Err(EvalError::InvalidData(_))
    ));

    let baked = evaluator.bake_pose(&scene, &pose).unwrap();
    baked.validate().unwrap();
    assert_eq!(baked.meshes.len(), 3);
    assert_eq!(baked.meshes[1].primitives, [triangle()]);
    assert_eq!(
        baked.meshes[0].primitives[0].positions.get_f32(0),
        [6.0, 0.0, 0.0]
    );
    assert_eq!(baked.meshes[2].name.as_deref(), Some("Unattached"));
    assert_eq!(
        baked.mesh_instances[1].instance_transforms.as_deref(),
        Some([extra].as_slice())
    );
    assert_eq!(baked[owner].mesh_instances.len(), 2);
    let host = *baked.roots.last().unwrap();
    assert_eq!(baked.compute_world_transforms()[host], Mat4::IDENTITY);
    assert_eq!(baked[host].mesh_instances.len(), 2);
    assert_eq!(baked.mesh_instances[0], baked.mesh_instances[2]);
    assert_eq!(baked.mesh_instances[1], baked.mesh_instances[3]);
    assert!(baked.skins.is_empty());
    assert!(baked.meshes[0].primitives[0].influences.is_none());
}

#[test]
fn bake_pose_preserves_authored_and_inherited_visibility_for_skinned_draws() {
    let mut node = Node::new();
    node.transform = AuthoredTransform::Matrix(translated([4.0, 0.0, 0.0]));
    let mut scene = Scene::new();
    let visible = scene.add_root_node(node.clone());
    node.visible = false;
    let hidden = scene.add_root_node(node);
    let child = scene.add_child_node(hidden, Node::new()).unwrap();
    let identity = scene.add_root_node(Node::new());
    scene[identity].visible = false;
    let mesh = scene.add_mesh(LogicalMesh::new(vec![bound_triangle()]));
    let skin = scene.add_skin(Skin::new(vec![hidden], vec![Mat4::IDENTITY]));
    for owner in [visible, hidden, child, identity] {
        let instance = scene.add_mesh_instance(owner, mesh).unwrap();
        scene[instance].skin = Some(skin);
    }

    let pose = ScenePose::from_rest(&scene).unwrap();
    let baked = SceneEvaluator::new()
        .bake_pose_with(&scene, &pose, &BakeOptions::default())
        .unwrap();
    baked.validate().unwrap();
    assert_eq!(baked.nodes.len(), scene.nodes.len() + 2);
    for (id, node) in scene.nodes_iter() {
        assert_eq!(baked[id].visible, node.visible);
        assert_eq!(baked[id].parent, node.parent);
    }
    let [shown, local_hidden, inherited_hidden, identity_hidden] = baked.mesh_instances.as_slice()
    else {
        panic!("expected all four skinned draws");
    };
    assert_ne!(shown.node, visible);
    assert_ne!(local_hidden.node, hidden);
    assert_ne!(local_hidden.node, shown.node);
    assert_eq!(inherited_hidden.node, local_hidden.node);
    assert_eq!(identity_hidden.node, identity);
    assert!(!baked[local_hidden.node].visible);

    let effective = baked.compute_effective_visibility();
    let worlds = baked.compute_world_transforms();
    for (draw, visible) in [
        (shown, true),
        (local_hidden, false),
        (inherited_hidden, false),
        (identity_hidden, false),
    ] {
        assert_eq!(effective[draw.node.index()], visible);
        assert_eq!(worlds[draw.node], Mat4::IDENTITY);
        assert_eq!(
            baked[draw.mesh].primitives[0].positions.get_f32(0),
            [4.0, 0.0, 0.0]
        );
    }
}

#[test]
fn bakes_contiguous_primitive_runs_in_instance_and_placement_order() {
    let mut scene = Scene::new();
    let second_owner = scene.add_root_node(Node::new());
    let owner = scene.add_root_node(Node::new());
    let skin = scene.add_skin(Skin::new(vec![owner], vec![Mat4::IDENTITY]));
    let [a, b, c, d, e] = std::array::from_fn(|_| scene.add_material(Material::default()));
    let part = |mut primitive: Primitive, material| {
        primitive.material = Some(material);
        primitive
    };
    let mesh = scene.add_mesh(LogicalMesh::new(vec![
        part(triangle(), a),
        part(bound_triangle(), b),
        part(bound_triangle(), c),
        part(triangle(), d),
    ]));
    let tail_mesh = scene.add_mesh(LogicalMesh::new(vec![part(triangle(), e)]));
    let instance = scene.add_mesh_instance(owner, mesh).unwrap();
    scene[instance].skin = Some(skin);
    scene[instance].instance_transforms = Some(
        [1.0, 2.0]
            .map(|x| AuthoredTransform::Matrix(translated([x, 0.0, 0.0])))
            .into(),
    );
    scene.add_mesh_instance(second_owner, tail_mesh).unwrap();

    let baked = SceneEvaluator::new().bake_rest(&scene).unwrap();
    baked.validate().unwrap();
    let worlds = baked.compute_world_transforms();
    let draws: Vec<_> = baked
        .mesh_instances_iter()
        .map(|(_, draw)| {
            let world = worlds[draw.node]
                * draw
                    .instance_transforms
                    .as_ref()
                    .map_or(Mat4::IDENTITY, |placements| {
                        assert_eq!(placements.len(), 1);
                        placements[0].to_matrix()
                    });
            let part = &baked[draw.mesh].primitives;
            (
                world
                    .transform_point3(part[0].positions.get_f32(0).into())
                    .x,
                part.iter().map(|p| p.material.unwrap()).collect::<Vec<_>>(),
            )
        })
        .collect();
    assert_eq!(
        draws,
        [
            (1.0, vec![a]),
            (1.0, vec![b, c]),
            (1.0, vec![d]),
            (2.0, vec![a]),
            (2.0, vec![b, c]),
            (2.0, vec![d]),
            (0.0, vec![e]),
        ]
    );
}

#[test]
fn mirrored_skin_bakes_reversed_faces_and_their_corner_attributes() {
    for topology in [TopologyKind::Triangles, TopologyKind::Polygons] {
        let mut primitive = bound_triangle();
        primitive.topology = topology;
        if topology == TopologyKind::Polygons {
            primitive.polygon_face_sizes = Some(vec![3]);
        }
        let corners = vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
        primitive.texcoords.push(TexcoordChannel::new(
            AttributeDomain::Corner,
            TexcoordValues::Vec2(corners.clone()),
        ));
        primitive.custom_attributes.push(CustomAttribute::new(
            "_CORNER",
            AttributeDomain::Corner,
            2,
            CustomAttributeData::U32(vec![0, 1, 2, 3, 4, 5]),
        ));
        let mut scene = skinned(primitive);
        scene.mesh_instances[0].instance_transforms = Some(vec![AuthoredTransform::Trs {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::new(-1.0, 1.0, 1.0),
        }]);
        let baked = SceneEvaluator::new().bake_rest(&scene).unwrap();
        baked.validate().unwrap();
        let primitive = &baked.meshes[0].primitives[0];
        assert_eq!(primitive.topology, topology);
        assert_eq!(primitive.positions.get_f32(1), [-1.0, 0.0, 0.0]);
        assert_eq!(primitive.indices.as_deref(), Some([0, 2, 1].as_slice()));
        assert_eq!(
            primitive.texcoords[0].values,
            TexcoordValues::Vec2(vec![corners[0], corners[2], corners[1]])
        );
        assert_eq!(
            primitive.custom_attributes[0].data,
            CustomAttributeData::U32(vec![0, 1, 4, 5, 2, 3])
        );
    }
}

#[test]
fn rest_bakes_position_morphs_without_changing_corner_frames() {
    let mut scene = Scene::new();
    let mut primitive = triangle();
    primitive.positions = vec![[0.0_f64; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into();
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Corner,
        vec![[0.0, 0.0, 1.0]; 3],
    ));
    primitive.morph_deltas.push(
        MorphTargetDeltas::default()
            .with_positions(Some(MorphDelta::Dense(vec![[0.0, 0.0, 2.0]; 3]))),
    );
    let mut mesh = LogicalMesh::new(vec![primitive]);
    mesh.morph_targets.push(MorphTargetInfo::default());
    mesh.default_morph_weights.push(0.5);
    let mesh = scene.add_mesh(mesh);

    let baked = SceneEvaluator::new().bake_rest(&scene).unwrap();
    baked.validate().unwrap();
    let primitive = &baked[mesh].primitives[0];
    assert!(primitive.positions.as_f32().is_some());
    assert_eq!(primitive.positions.get_f32(0), [0.0, 0.0, 1.0]);
    assert_eq!(primitive.normals, scene[mesh].primitives[0].normals);
    assert_eq!(baked[mesh].default_morph_weights, []);
    assert!(baked[mesh].morph_targets.is_empty());
    assert!(primitive.morph_deltas.is_empty());
}

#[test]
fn rest_bakes_direction_only_morphs_without_narrowing_wide_positions() {
    let mut scene = Scene::new();
    let mut primitive = triangle();
    let positions = vec![[1e40_f64, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    primitive.positions = positions.clone().into();
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0, 0.0, 1.0]; 3],
    ));
    primitive.morph_deltas.push(
        MorphTargetDeltas::default()
            .with_normals(Some(MorphDelta::Dense(vec![[0.0, 1.0, -1.0]; 3]))),
    );
    let mut mesh = LogicalMesh::new(vec![primitive]);
    mesh.morph_targets.push(MorphTargetInfo::default());
    mesh.default_morph_weights.push(1.0);
    let mesh = scene.add_mesh(mesh);

    let baked = SceneEvaluator::new().bake_rest(&scene).unwrap();
    baked.validate().unwrap();
    let primitive = &baked[mesh].primitives[0];
    assert_eq!(primitive.positions.as_f64().unwrap(), positions);
    assert_eq!(
        primitive.normals.as_ref().unwrap().values,
        [[0.0, 1.0, 0.0]; 3]
    );
}

#[test]
fn output_limits_count_explicit_indices_and_unique_placements() {
    let mut primitive = bound_triangle();
    primitive.indices = Some(vec![0, 1, 2]);
    let mut scene = skinned(primitive);
    scene.mesh_instances[0].instance_transforms = Some(vec![AuthoredTransform::IDENTITY; 2]);
    let original = scene.clone();
    let pose = ScenePose::from_rest(&scene).unwrap();
    let evaluator = SceneEvaluator::new();
    let mut options = BakeOptions::default();
    options.max_meshes = 1;
    options.max_vertices = 3;
    options.max_indices = 3;
    let baked = evaluator.bake_pose_with(&scene, &pose, &options).unwrap();
    assert_eq!(baked.meshes.len(), 1);
    assert_eq!(baked.mesh_instances.len(), 2);
    let mut low = options.clone();
    low.max_meshes = 0;
    assert_eq!(
        evaluator.bake_pose_with(&scene, &pose, &low),
        Err(EvalError::LimitExceeded("baked meshes"))
    );
    low = options.clone();
    low.max_vertices = 2;
    assert_eq!(
        evaluator.bake_pose_with(&scene, &pose, &low),
        Err(EvalError::LimitExceeded("baked vertices"))
    );
    options.max_indices = 2;
    assert_eq!(
        evaluator.bake_pose_with(&scene, &pose, &options),
        Err(EvalError::LimitExceeded("baked indices"))
    );
    assert_eq!(scene, original);
    assert_eq!(
        EvalError::LimitExceeded("baked indices").code(),
        "eval.limit_exceeded"
    );
    assert_eq!(EvalError::Cancelled.code(), "eval.cancelled");
}

#[test]
fn only_deformed_frames_require_vertex_domains_and_cancel_before_publishing() {
    let mut primitive = bound_triangle();
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Corner,
        vec![[0.0, 0.0, 1.0]; 3],
    ));
    let mut scene = skinned(primitive);
    // Bake the rigid draw first, keeping its authored normals on the shared source.
    let mesh = scene.mesh_instances[0].mesh;
    let skin = scene.mesh_instances[0].skin.take();
    let owner = scene.add_root_node(Node::new());
    let instance = scene.add_mesh_instance(owner, mesh).unwrap();
    scene[instance].skin = skin;
    let original = scene.clone();
    let evaluator = SceneEvaluator::new();
    let pose = ScenePose::from_rest(&scene).unwrap();
    assert!(matches!(
        evaluator.bake_pose(&scene, &pose),
        Err(EvalError::Unsupported(_))
    ));

    let unify = |source: &Primitive, vertices, indices| {
        assert_eq!((vertices, indices), (3, 0));
        let mut primitive = source.clone();
        primitive.normals.as_mut().unwrap().domain = AttributeDomain::Vertex;
        Ok(primitive)
    };
    let mut options = BakeOptions::default().with_vertex_unifier(&unify);
    options.max_vertices = 6;
    options.max_indices = 0;
    let baked = evaluator.bake_pose_with(&scene, &pose, &options).unwrap();
    assert_eq!(
        baked.meshes[0].primitives[0]
            .normals
            .as_ref()
            .unwrap()
            .domain,
        AttributeDomain::Corner
    );
    assert_eq!(
        baked.meshes[1].primitives[0]
            .normals
            .as_ref()
            .unwrap()
            .domain,
        AttributeDomain::Vertex
    );

    let token = CancellationToken::new();
    let cancel_during_unification = |source: &Primitive, vertices, indices| {
        let primitive = unify(source, vertices, indices)?;
        token.cancel();
        Ok(primitive)
    };
    options.cancellation = Some(token.clone());
    let options = options.with_vertex_unifier(&cancel_during_unification);
    assert_eq!(
        evaluator.bake_pose_with(&scene, &pose, &options),
        Err(EvalError::Cancelled)
    );
    assert_eq!(
        evaluator.bake_pose_with(&scene, &pose, &options),
        Err(EvalError::Cancelled)
    );
    assert_eq!(scene, original);
}

#[test]
fn explicit_bitangents_and_collapsed_frames_fail_only_when_deformed() {
    let mut primitive = bound_triangle();
    primitive.bitangents = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0, 1.0, 0.0]; 3],
    ));
    let mut scene = skinned(primitive);
    let evaluator = SceneEvaluator::new();
    assert!(
        matches!(evaluator.bake_rest(&scene), Err(EvalError::Unsupported(message)) if message.contains("explicit bitangents"))
    );

    let primitive = &mut scene.meshes[0].primitives[0];
    primitive.bitangents = None;
    primitive.tangents = Some(TangentAttribute::new(
        AttributeDomain::Vertex,
        vec![[1.0, 0.0, 0.0, 1.0]; 3],
        TangentBasis::SignInW,
    ));
    assert!(
        matches!(evaluator.bake_rest(&scene), Err(EvalError::Unsupported(message)) if message.contains("without vertex normals"))
    );
    let primitive = &mut scene.meshes[0].primitives[0];
    primitive.tangents = None;
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0; 3]; 3],
    ));
    assert!(
        matches!(evaluator.bake_rest(&scene), Err(EvalError::InvalidData(message)) if message.contains("collapses a normal"))
    );

    let primitive = &mut scene.meshes[0].primitives[0];
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0, 0.0, 1.0]; 3],
    ));
    primitive.tangents = Some(TangentAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0, 0.0, 1.0, 1.0]; 3],
        TangentBasis::SignInW,
    ));
    assert!(
        matches!(evaluator.bake_rest(&scene), Err(EvalError::InvalidData(message)) if message.contains("collapses a tangent"))
    );
}

#[test]
fn baked_visibility_is_sampled_but_light_intensity_is_authored() {
    let mut scene = Scene::new();
    let node = scene.add_root_node(Node::new());
    scene[node].visible = false;
    let light = scene.add_light(Light::new(LightKind::Directional, [1.0; 3], 2.0));
    let clip = scene.add_animation(AnimationClip::new(
        1.0,
        vec![
            AnimationChannel::new(
                AnimationTarget::Pointer(
                    "/extensions/KHR_lights_punctual/lights/0/intensity".into(),
                ),
                AnimationInterpolation::Step,
                vec![1.0],
                AnimationValues::Scalar(vec![10.0]),
            ),
            AnimationChannel::new(
                AnimationTarget::Pointer("/nodes/0/extensions/KHR_node_visibility/visible".into()),
                AnimationInterpolation::Step,
                vec![1.0],
                AnimationValues::Bool(vec![true]),
            ),
        ],
    ));
    let evaluator = SceneEvaluator::new();
    let baked = evaluator.bake_clip(&scene, clip, 1.0).unwrap();
    assert_eq!(baked[light].intensity, 2.0);
    assert!(baked[node].visible);
    assert!(!scene[node].visible);
    assert!(baked.animations.is_empty());
}

#[test]
fn bake_frame_uses_vrm_constraints_when_enabled() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let follower = scene.add_root_node(Node::new());
    let target = scene.add_root_node(Node::new());
    let clip = translation_clip(&mut scene, target, [2.0, 0.0, 0.0]);
    let mut vrm = VrmData::new(VrmSpecVersion::V1);
    vrm.node_constraints.push(VrmNodeConstraintBinding::new(
        follower,
        VrmNodeConstraint::new(target, 0.5, VrmConstraintKind::Aim(VrmAimAxis::PositiveZ)),
    ));
    scene.vrm = Some(Box::new(vrm));

    let baked = bake_frame(&scene, clip, 0.5).unwrap();
    let z = Vec3::new(0.0, 0.0, 1.0);
    let halfway = std::f32::consts::FRAC_1_SQRT_2;
    let expected = if cfg!(feature = "vrm") {
        Vec3::new(halfway, 0.0, halfway)
    } else {
        z
    };
    assert!(
        (baked[follower].transform.to_matrix().transform_vector3(z) - expected).length() < 1e-6
    );
    assert!(baked.vrm.unwrap().node_constraints.is_empty());
    assert_eq!(scene.vrm.unwrap().node_constraints.len(), 1);
}

#[test]
fn bake_pose_remaps_vrm_first_person_mesh_annotations_when_skinned_mesh_relocates() {
    use baozi_core::vrm::{VrmAvatar, VrmFirstPerson, VrmMeshAnnotation, VrmMeshAnnotationKind};

    let mut scene = skinned(bound_triangle());
    let host = NodeId(0);
    scene[host].transform = AuthoredTransform::Matrix(translated([1.0, 2.0, 3.0]));
    scene[host].visible = false;
    let mut vrm = VrmData::new(VrmSpecVersion::V1);
    let first_person = VrmFirstPerson::new(vec![VrmMeshAnnotation::new(
        host,
        VrmMeshAnnotationKind::FirstPersonOnly,
    )]);
    let mut avatar = VrmAvatar::new("1.0");
    avatar.first_person = Some(first_person);
    vrm.avatar = Some(avatar);
    scene.vrm = Some(Box::new(vrm));

    let baked = SceneEvaluator::new().bake_rest(&scene).unwrap();
    baked.validate().unwrap();
    let annotations = &baked
        .vrm
        .as_ref()
        .unwrap()
        .avatar
        .as_ref()
        .unwrap()
        .first_person
        .as_ref()
        .unwrap()
        .mesh_annotations;
    assert_eq!(annotations.len(), 1);
    let new_host = annotations[0].node;
    assert_ne!(new_host, host);
    assert!(baked[host].mesh_instances.is_empty());
    assert_eq!(baked[new_host].mesh_instances.len(), 1);
    assert!(baked.roots.contains(&new_host));
    assert!(!baked.is_node_visible(new_host));
}

fn triangle() -> Primitive {
    Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    )
}

fn bound_triangle() -> Primitive {
    let mut primitive = triangle();
    primitive.influences = Some(InfluenceRows::new(
        vec![0, 1, 2, 3],
        vec![0; 3],
        vec![1.0; 3],
    ));
    primitive
}

fn skinned(primitive: Primitive) -> Scene {
    let mut scene = Scene::new();
    let node = scene.add_root_node(Node::new());
    let skin = scene.add_skin(Skin::new(vec![node], vec![Mat4::IDENTITY]));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    scene[instance].skin = Some(skin);
    scene
}

fn translation_clip(scene: &mut Scene, node: NodeId, end: [f32; 3]) -> AnimationClipId {
    scene.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::NodeTranslation(node),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Vec3(vec![[0.0; 3], end]),
        )],
    ))
}

fn translated(delta: [f32; 3]) -> Mat4 {
    Mat4::from_trs(delta.into(), Quat::IDENTITY, Vec3::ONE)
}
