use baozi_core::{
    Aabb, AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget,
    AnimationValues, AttributeDomain, AuthoredTransform, Axis, Camera, CameraProjection,
    InfluenceRows, LegacyAttenuation, Light, LightKind, LogicalMesh, Mat4, Node, Primitive, Quat,
    Scene, SceneSpace, Skin, TopologyKind, TypedAttribute,
};
use baozi_postprocess::{
    CancellationToken, ConvertSpace, NormalizeAnchor, NormalizeMode, NormalizeScene, PassContext,
    PassStage, Pipeline, PostProcessErrorKind, PostProcessPass,
};

fn trs(translation: [f32; 3], scale: [f32; 3]) -> AuthoredTransform {
    AuthoredTransform::Trs {
        translation: translation.into(),
        rotation: Quat::IDENTITY,
        scale: scale.into(),
    }
}

fn points() -> Primitive {
    Primitive::new(
        TopologyKind::Points,
        vec![[0.0; 3], [4.0_f32, 2.0, 0.0]].into(),
    )
}

fn attached_scene() -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mut node = Node::new();
    node.transform = trs([6.0, 2.0, 0.0], [1.0; 3]);
    let root = scene.add_root_node(node);
    let geometry = scene.add_child_node(root, Node::new()).unwrap();
    let joint = scene.add_root_node(Node::new());
    let camera = scene.add_camera(Camera::default());
    let light = scene.add_light(Light::new(LightKind::Directional, [1.0; 3], 2.0));
    scene[joint].cameras.push(camera);
    scene[geometry].lights.push(light);
    let mut primitive = points();
    primitive.influences = Some(InfluenceRows::new(vec![0, 1, 2], vec![0, 0], vec![1.0; 2]));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let instance = scene.add_mesh_instance(geometry, mesh).unwrap();
    scene[instance].skin = Some(scene.add_skin(Skin::new(vec![joint], vec![Mat4::IDENTITY])));
    scene.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::NodeTranslation(joint),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Vec3(vec![[0.0; 3], [0.0, 6.0, 0.0]]),
        )],
    ));
    scene.validate().unwrap();
    scene
}

#[test]
fn pipeline_wraps_all_roots_and_preserves_animation_skin_and_attachments() {
    let mut scene = attached_scene();
    let before = scene.clone();
    Pipeline::new()
        .with_stage(PassStage::SpaceAndTransform, NormalizeScene::unit_box())
        .run(&mut scene)
        .unwrap();
    let [root] = scene.roots[..] else {
        panic!("expected a single root")
    };
    assert_eq!(scene.nodes.len(), before.nodes.len() + 1);
    assert_eq!(scene[root].children, before.roots);
    assert_eq!(scene[root].transform, trs([-2.0, -0.75, 0.0], [0.25; 3]));
    assert_eq!(scene.space.unit_scale_to_meters, Some(4.0));
    for (id, source) in before.nodes_iter() {
        let mut expected = source.clone();
        expected.parent = source.parent.or(Some(root));
        assert_eq!(scene[id], expected);
    }
    assert_eq!(scene.meshes, before.meshes);
    assert_eq!(scene.mesh_instances, before.mesh_instances);
    assert_eq!(scene.skins, before.skins);
    assert_eq!(scene.animations, before.animations);
    let mut expected_camera = before.cameras[0].clone();
    if let CameraProjection::Perspective { znear, .. } = &mut expected_camera.projection {
        *znear *= 0.25;
    }
    assert_eq!(scene.cameras, [expected_camera]);
    assert_eq!(scene.lights, before.lights);
    assert_eq!(
        scene.compute_bounds(),
        Some(Aabb::from([[-0.5, -0.25, 0.0], [0.5, 0.25, 0.0]]))
    );

    let fit = scene[root].transform.to_matrix();
    let mut locals: Vec<_> = before.nodes.iter().map(|node| node.transform).collect();
    locals[before.roots[1].index()] = trs([0.0, 6.0, 0.0], [1.0; 3]);
    let before_pose = before.compute_world_transforms_with(&locals);
    let after_pose = scene.compute_world_transforms_with(&locals);
    for (id, _) in before.nodes_iter() {
        assert_eq!(after_pose[id], fit * before_pose[id]);
    }
    let mut palette = Vec::new();
    scene.skins[0]
        .compute_palette(&after_pose, None, &mut palette)
        .unwrap();
    assert_eq!(palette, [fit * before_pose[before.roots[1]]]);
}

#[test]
fn fitted_camera_and_light_keep_their_physical_distances_after_unit_conversion() {
    let mut scene = attached_scene();
    scene.cameras[0].projection = CameraProjection::Orthographic {
        xmag: 2.0,
        ymag: 1.0,
        znear: 0.25,
        zfar: 8.0,
    };
    scene.lights[0].kind = LightKind::Point { range: Some(2.0) };
    scene.lights[0].attenuation = Some(LegacyAttenuation {
        constant: 1.0,
        linear: 0.5,
        quadratic: 0.25,
    });
    let mut mat = baozi_core::Material::default();
    mat.volume = Some(baozi_core::VolumeFactors {
        thickness: 0.5,
        attenuation_distance: Some(4.0),
        attenuation_color: [1.0; 3],
    });
    scene.add_material(mat);
    let before = scene.clone();
    let mut context = PassContext::new();
    NormalizeScene::unit_box()
        .run(&mut scene, &mut context)
        .unwrap();
    assert_eq!(
        scene.cameras[0].projection,
        CameraProjection::Orthographic {
            xmag: 0.5,
            ymag: 0.25,
            znear: 0.0625,
            zfar: 2.0,
        }
    );
    assert_eq!(scene.lights[0].kind, LightKind::Point { range: Some(0.5) });
    assert_eq!(
        scene.lights[0].attenuation,
        Some(LegacyAttenuation {
            constant: 1.0,
            linear: 2.0,
            quadratic: 4.0
        })
    );
    assert_eq!(
        scene.materials[0].volume.unwrap().attenuation_distance,
        Some(1.0)
    );
    assert_eq!(scene.materials[0].volume.unwrap().thickness, 0.5);
    // Repeated RootTransform on an already-fitted scene with no unplaced meshes is idempotent.
    let node_count = scene.nodes.len();
    NormalizeScene::unit_box()
        .run(&mut scene, &mut context)
        .unwrap();
    assert_eq!(scene.nodes.len(), node_count);
    ConvertSpace::gltf().run(&mut scene, &mut context).unwrap();
    assert_eq!(scene.cameras, before.cameras);
    assert_eq!(scene.lights, before.lights);
    assert_eq!(
        scene.materials[0].volume.unwrap().attenuation_distance,
        before.materials[0].volume.unwrap().attenuation_distance
    );
    // Mesh-local thickness stays physically invariant once multiplied by the fitted root scale (0.25).
    assert_eq!(
        scene.materials[0].volume.unwrap().thickness * 0.25,
        before.materials[0].volume.unwrap().thickness
    );
}

#[test]
fn ground_adds_unplaced_meshes_and_preserves_explicit_empty_placements() {
    let mut scene = Scene::new();
    scene.space.up_axis = Some(Axis::NegX);
    let mesh = scene.add_mesh(LogicalMesh::new(vec![points()]));
    let hidden = scene.add_mesh(LogicalMesh::new(vec![Primitive::new(
        TopologyKind::Points,
        vec![[100.0_f32, 100.0, 100.0]].into(),
    )]));
    let root = scene.add_root_node(Node::new());
    let hidden_instance = scene.add_mesh_instance(root, hidden).unwrap();
    scene[hidden_instance].instance_transforms = Some(Vec::new());

    NormalizeScene::ground()
        .run(&mut scene, &mut PassContext::default())
        .unwrap();
    scene.validate().unwrap();
    let [root] = scene.roots[..] else {
        panic!("expected a single root")
    };
    assert_eq!(scene[hidden_instance].instance_transforms, Some(Vec::new()));
    assert_eq!(scene[scene[root].mesh_instances[0]].mesh, mesh);
    assert_eq!(scene.space.unit_scale_to_meters, None);
    assert_eq!(
        scene.compute_bounds(),
        Some(Aabb::from([[-4.0, -1.0, 0.0], [0.0, 1.0, 0.0]]))
    );
}

#[test]
fn bake_flattens_repeated_and_unplaced_static_geometry_into_identity_space() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32; 3], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0]].into(),
    );
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0; 3], [0.0, 0.0, 1.0], [0.0, 0.0, 1.0]],
    ));
    primitive.bounds = Some(Aabb::from([[0.0; 3], [2.0, 2.0, 0.0]]));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let unplaced = scene.add_mesh(LogicalMesh::new(vec![points()]));
    let mut node = Node::new();
    node.transform = trs([6.0, 2.0, 0.0], [-1.0, 1.0, 1.0]);
    let root = scene.add_root_node(node);
    let instance = scene.add_mesh_instance(root, mesh).unwrap();
    let offset = trs([2.0, 0.0, 0.0], [1.0; 3]);
    scene[instance].instance_transforms = Some(vec![AuthoredTransform::IDENTITY, offset, offset]);

    NormalizeScene::new(NormalizeAnchor::None)
        .with_target_extent(3.0)
        .with_mode(NormalizeMode::BakeGeometry)
        .run(&mut scene, &mut PassContext::default())
        .unwrap();
    scene.validate().unwrap();
    assert_eq!(scene.space.unit_scale_to_meters, Some(2.0));
    assert_eq!(scene.mesh_instances.len(), 4);
    assert_eq!(scene.mesh_instances[1].mesh, scene.mesh_instances[2].mesh);
    assert!(scene[root].mesh_instances.is_empty());
    let worlds = scene.compute_world_transforms();
    for instance in &scene.mesh_instances {
        assert_eq!(worlds[instance.node], Mat4::IDENTITY);
        assert_eq!(instance.instance_transforms, None);
    }
    let baked = &scene[scene[instance].mesh].primitives[0];
    assert_eq!(baked.try_vertex_index(0), Some(0));
    assert_eq!(
        baked.positions.get_f32(baked.vertex_index(1)),
        [3.0, 2.0, 0.0]
    );
    assert_eq!(baked.normals.as_ref().unwrap().values[0], [0.0; 3]);
    assert_eq!(
        baked.bounds,
        Some(Aabb::from([[2.0, 1.0, 0.0], [3.0, 2.0, 0.0]]))
    );
    assert_eq!(
        scene[unplaced].primitives[0].positions.get_f32(1),
        [2.0, 1.0, 0.0]
    );
    assert_eq!(scene.compute_bounds().unwrap().max_extent(), 3.0);
}

#[test]
fn invalid_fit_bake_and_cancellation_leave_input_unchanged() {
    let mut scene = attached_scene();
    let before = scene.clone();
    let bake = NormalizeScene::center().with_mode(NormalizeMode::BakeGeometry);
    let run =
        |pass: NormalizeScene, scene: &mut Scene| pass.run(scene, &mut PassContext::default());
    assert!(run(bake, &mut scene).is_err());
    assert_eq!(scene, before);
    scene.animations.clear();
    let skinned = scene.clone();
    assert!(run(bake, &mut scene).is_err());
    assert_eq!(scene, skinned);
    assert!(
        run(
            NormalizeScene::unit_box().with_target_extent(f32::NAN),
            &mut scene
        )
        .is_err()
    );
    assert_eq!(scene, skinned);
    scene.space.unit_scale_to_meters = Some(f64::MAX);
    let extreme = scene.clone();
    assert!(run(NormalizeScene::unit_box(), &mut scene).is_err());
    assert_eq!(scene, extreme);

    let token = CancellationToken::new();
    let progress = |event: baozi_postprocess::PostProcessProgress<'_>| {
        if event.pass == "normalize_scene" {
            token.cancel();
        }
    };
    let mut ctx = PassContext::new()
        .with_cancellation(token.clone())
        .with_progress(&progress);
    let error = Pipeline::new()
        .with_stage(PassStage::SpaceAndTransform, NormalizeScene::center())
        .run_with(&mut scene, &mut ctx)
        .unwrap_err();
    assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
    assert_eq!(scene, extreme);
    let error = NormalizeScene::center()
        .run(&mut scene, &mut ctx)
        .unwrap_err();
    assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));

    let mut empty = Scene::new();
    empty.add_root_node(Node::new());
    let before = empty.clone();
    run(NormalizeScene::unit_box(), &mut empty).unwrap();
    assert_eq!(empty, before);
    empty.validate().unwrap();
}

#[test]
fn geometry_bake_rolls_back_if_a_later_placement_fails() {
    let mut scene = Scene::new();
    let good = scene.add_mesh(LogicalMesh::new(vec![points()]));
    let bad = scene.add_mesh(LogicalMesh::new(vec![Primitive::new(
        TopologyKind::Triangles,
        vec![[1.0_f32; 3]; 4].into(),
    )]));
    let mut node = Node::new();
    node.transform = trs([5.0, 0.0, 0.0], [-1.0, 1.0, 1.0]);
    let root = scene.add_root_node(node);
    scene.add_mesh_instance(root, good).unwrap();
    scene.add_mesh_instance(root, bad).unwrap();
    let before = scene.clone();
    let error = NormalizeScene::center()
        .with_mode(NormalizeMode::BakeGeometry)
        .run(&mut scene, &mut PassContext::default())
        .unwrap_err();
    assert!(matches!(error.kind(), PostProcessErrorKind::Invalid(_)));
    assert_eq!(scene, before);
}
