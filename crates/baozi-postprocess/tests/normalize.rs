use baozi_core::{
    Aabb, AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget,
    AnimationValues, AttributeDomain, AuthoredTransform, Axis, Camera, CameraProjection, Image,
    ImageData, InfluenceRows, LegacyAttenuation, Light, LightKind, LogicalMesh, Mat4, Material,
    MaterialVariant, MeshInstanceId, Node, Primitive, Quat, Scene, SceneSpace, Skin, Texture,
    TextureBinding, TextureRole, TopologyKind, TypedAttribute, VolumeFactors,
};
use baozi_postprocess::{
    CancellationToken, ConvertSpace, NormalizeAnchor, NormalizeMode, NormalizeScene, PassContext,
    PassStage, Pipeline, PostProcessErrorKind, PostProcessPass, PreTransformVertices,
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
fn static_bakes_keep_authored_hidden_branches_and_flatten_visible_draws() {
    let mut original = Scene::new();
    let mesh = original.add_mesh(LogicalMesh::new(vec![points()]));
    let mut node = Node::new();
    node.transform = trs([4.0, 0.0, 0.0], [1.0; 3]);
    let shown = original.add_root_node(node.clone());
    node.visible = false;
    let hidden = original.add_root_node(node);
    let child = original.add_child_node(hidden, Node::new()).unwrap();
    let leaf = original.add_child_node(child, Node::new()).unwrap();
    let shown_draw = original.add_mesh_instance(shown, mesh).unwrap();
    let hidden_draw = original.add_mesh_instance(hidden, mesh).unwrap();
    let inherited_draw = original.add_mesh_instance(leaf, mesh).unwrap();

    let normalize = NormalizeScene::new(NormalizeAnchor::None)
        .with_target_extent(2.0)
        .with_mode(NormalizeMode::BakeGeometry);
    let passes: [(&dyn PostProcessPass, f32); 2] =
        [(&PreTransformVertices, 1.0), (&normalize, 0.5)];
    for (pass, fit_scale) in passes {
        let mut scene = original.clone();
        pass.run(&mut scene, &mut PassContext::default()).unwrap();
        scene.validate().unwrap();

        assert_eq!(scene[mesh], original[mesh]);
        assert!(!scene[hidden].visible);
        assert!(scene[leaf].visible);
        assert_eq!(scene[child].parent, Some(hidden));
        assert_eq!(scene[leaf].parent, Some(child));
        let worlds = scene.compute_world_transforms();
        let first = [4.0 * fit_scale, 0.0, 0.0];
        for (owner, draw) in [(hidden, hidden_draw), (leaf, inherited_draw)] {
            assert_eq!(scene[draw], original[draw]);
            assert!(!scene.is_node_visible(owner));
            assert_eq!(
                worlds[owner].transform_point3([0.0; 3].into()).to_array(),
                first
            );
        }
        let baked = &scene[shown_draw];
        assert_ne!(baked.node, shown);
        assert_ne!(baked.mesh, mesh);
        assert!(scene.is_node_visible(baked.node));
        assert_eq!(worlds[baked.node], Mat4::IDENTITY);
        assert_eq!(scene[baked.mesh].primitives[0].positions.get_f32(0), first);
        assert!(scene[shown].mesh_instances.is_empty());

        scene[hidden].visible = true;
        assert!(scene.is_node_visible(leaf));
    }
}

#[test]
fn geometry_bakes_respect_visibility_animated_subtrees() {
    let mut scene = Scene::new();
    let mesh = scene.add_mesh(LogicalMesh::new(vec![points()]));
    let mut node = Node::new();
    node.transform = trs([4.0, 0.0, 0.0], [1.0; 3]);
    let animated = scene.add_root_node(node.clone());
    let shown = scene.add_root_node(node);
    let child = scene.add_child_node(animated, Node::new()).unwrap();
    let animated_draw = scene.add_mesh_instance(animated, mesh).unwrap();
    let inherited_draw = scene.add_mesh_instance(child, mesh).unwrap();
    let shown_draw = scene.add_mesh_instance(shown, mesh).unwrap();
    let clip = scene.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::Pointer("/nodes/0/extensions/KHR_node_visibility/visible".into()),
            AnimationInterpolation::Step,
            vec![0.0, 1.0],
            AnimationValues::Bool(vec![true, false]),
        )],
    ));
    scene.validate().unwrap();
    let original = scene.clone();
    let mut ctx = PassContext::default();
    let error = NormalizeScene::center()
        .with_mode(NormalizeMode::BakeGeometry)
        .run(&mut scene, &mut ctx)
        .unwrap_err();
    assert!(matches!(error.kind(), PostProcessErrorKind::Invalid(_)));
    assert_eq!(scene, original);

    PreTransformVertices.run(&mut scene, &mut ctx).unwrap();

    assert!(ctx.diagnostics().is_empty());
    assert_eq!(scene[clip], original[clip]);
    assert_eq!(scene[animated_draw], original[animated_draw]);
    assert_eq!(scene[inherited_draw], original[inherited_draw]);
    assert_eq!(scene[child].parent, Some(animated));
    assert_eq!(scene.compute_bounds(), original.compute_bounds());
    let baked = &scene[shown_draw];
    assert_ne!(baked.node, shown);
    assert_eq!(
        scene[baked.mesh].primitives[0].positions.get_f32(0),
        [4.0, 0.0, 0.0]
    );
    scene.validate().unwrap();
}

#[test]
fn geometry_bake_keeps_expanded_placements_in_source_order() {
    let mut scene = Scene::new();
    let mesh_at = |x: f32| {
        LogicalMesh::new(vec![Primitive::new(
            TopologyKind::Points,
            vec![[x, 0.0, 0.0]].into(),
        )])
    };
    let mesh_a = scene.add_mesh(mesh_at(0.0));
    let mesh_b = scene.add_mesh(mesh_at(8.0));
    let root = scene.add_root_node(Node::new());
    let instance_a = scene.add_mesh_instance(root, mesh_a).unwrap();
    scene[instance_a].instance_transforms = Some(vec![
        AuthoredTransform::IDENTITY,
        trs([2.0, 0.0, 0.0], [1.0; 3]),
    ]);
    scene.add_mesh_instance(root, mesh_b).unwrap();

    NormalizeScene::center()
        .with_mode(NormalizeMode::BakeGeometry)
        .run(&mut scene, &mut PassContext::default())
        .unwrap();

    scene.validate().unwrap();
    let worlds = scene.compute_world_transforms();
    let xs: Vec<_> = scene
        .placements(&worlds)
        .map(|placement| {
            assert_eq!(placement.transform, Mat4::IDENTITY);
            scene[placement.mesh].primitives[0].positions.get_f32(0)[0]
        })
        .collect();
    assert_eq!(xs, [-4.0, -2.0, 4.0]);
    assert_eq!(
        scene[scene.mesh_instances[0].node].mesh_instances,
        [MeshInstanceId(0), MeshInstanceId(1), MeshInstanceId(2)]
    );
}

fn scene_with_shared_mesh_local_lengths(first_scale: f32, displacement_variant: bool) -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mut material = Material::default();
    material.volume = Some(VolumeFactors {
        thickness: if displacement_variant { 0.0 } else { 2.0 },
        attenuation_distance: Some(4.0),
        attenuation_color: [1.0; 3],
    });
    if displacement_variant {
        let image = scene.add_image(Image::new(ImageData::External {
            uri: "displacement.png".into(),
            media_type: None,
        }));
        let texture = scene.add_texture(Texture::new(image));
        let mut binding = TextureBinding::new(TextureRole::Displacement, texture);
        binding.strength = -0.5;
        material.bindings.push(binding);
    }
    let material = scene.add_material(material);
    let mut primitive = points();
    if displacement_variant {
        let variant = scene.add_material_variant(MaterialVariant::default());
        primitive.material_variants.push((variant, material));
    } else {
        primitive.material = Some(material);
    }
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    for transform in [
        trs([2.0, 0.0, 0.0], [first_scale; 3]),
        trs([0.0; 3], [0.5, 2.0, 1.0]),
    ] {
        let mut node = Node::new();
        node.transform = transform;
        let node = scene.add_root_node(node);
        scene.add_mesh_instance(node, mesh).unwrap();
    }
    scene.validate().unwrap();
    scene
}

#[test]
fn pretransform_keeps_scale_for_shared_mesh_local_lengths() {
    for displacement_variant in [false, true] {
        let mut scene = scene_with_shared_mesh_local_lengths(1.0, displacement_variant);
        let before = scene.clone();
        let bounds = scene.compute_bounds();
        PreTransformVertices
            .run(&mut scene, &mut PassContext::default())
            .unwrap();

        scene.validate().unwrap();
        let [baked, retained] = scene.mesh_instances.as_slice() else {
            panic!("expected a baked and a retained instance");
        };
        let worlds = scene.compute_world_transforms();
        assert_eq!(worlds[baked.node], Mat4::IDENTITY);
        assert_eq!(worlds[retained.node], before.nodes[1].transform.to_matrix());
        assert_eq!(retained, &before.mesh_instances[1]);
        assert_eq!(scene[retained.mesh], before[retained.mesh]);
        let source = &before[retained.mesh].primitives[0];
        let baked = &scene[baked.mesh].primitives[0];
        assert_eq!(baked.material, source.material);
        assert_eq!(baked.material_variants, source.material_variants);
        assert_eq!(scene.materials, before.materials);
        assert_eq!(scene.compute_bounds(), bounds);
    }
}

#[test]
fn pretransform_bakes_a_pure_rotation_with_material_thickness() {
    let mut scene = scene_with_shared_mesh_local_lengths(1.0, false);
    let (sin, cos) = (std::f32::consts::FRAC_PI_4 * 0.5).sin_cos();
    scene.nodes[0].transform = AuthoredTransform::Trs {
        translation: [2.0, 0.0, 0.0].into(),
        rotation: Quat::from_xyzw(0.0, 0.0, sin, cos),
        scale: [1.0; 3].into(),
    };
    let before = scene.clone();

    PreTransformVertices
        .run(&mut scene, &mut PassContext::default())
        .unwrap();

    let [baked, retained] = scene.mesh_instances.as_slice() else {
        panic!("expected a baked and a retained instance");
    };
    assert_ne!(baked.node, before.mesh_instances[0].node);
    assert_eq!(scene.compute_world_transforms()[baked.node], Mat4::IDENTITY);
    assert_eq!(retained, &before.mesh_instances[1]);
    assert_eq!(scene.materials, before.materials);
    let draw = &scene[baked.mesh].primitives[0];
    let expected = [
        [2.0, 0.0, 0.0],
        [
            2.0 + std::f32::consts::SQRT_2,
            3.0 * std::f32::consts::SQRT_2,
            0.0,
        ],
    ];
    for (vertex, expected) in expected.into_iter().enumerate() {
        for (actual, expected) in draw.positions.get_f32(vertex).into_iter().zip(expected) {
            assert!((actual - expected).abs() < 1e-6, "{actual} != {expected}");
        }
    }
    scene.validate().unwrap();
}

#[test]
fn geometry_bake_keeps_fitted_scale_for_shared_mesh_local_lengths() {
    for displacement_variant in [false, true] {
        let mut scene = scene_with_shared_mesh_local_lengths(2.0, displacement_variant);
        scene.mesh_instances[0].instance_transforms = Some(vec![
            AuthoredTransform::IDENTITY,
            trs([0.0, 1.0, 0.0], [1.0; 3]),
        ]);
        let unplaced = scene.add_mesh(scene.meshes[0].clone());
        let before = scene.clone();

        NormalizeScene::new(NormalizeAnchor::None)
            .with_target_extent(5.0)
            .with_mode(NormalizeMode::BakeGeometry)
            .run(&mut scene, &mut PassContext::default())
            .unwrap();

        scene.validate().unwrap();
        let [first, second, retained, attached] = scene.mesh_instances.as_slice() else {
            panic!("expected two baked placements, a retained instance, and an attached mesh");
        };
        let worlds = scene.compute_world_transforms();
        for baked in [first, second] {
            assert_eq!(worlds[baked.node], Mat4::IDENTITY);
            let primitive = &scene[baked.mesh].primitives[0];
            let source = &before.meshes[0].primitives[0];
            assert_eq!(primitive.material, source.material);
            assert_eq!(primitive.material_variants, source.material_variants);
        }
        assert_eq!(retained, &before.mesh_instances[1]);
        assert_eq!(scene[retained.node].mesh_instances, [MeshInstanceId(2)]);
        assert_eq!(
            worlds[retained.node],
            trs([0.0; 3], [0.25, 1.0, 0.5]).to_matrix()
        );
        assert_eq!(scene[retained.mesh], before[retained.mesh]);
        assert_eq!(attached.mesh, unplaced);
        assert_eq!(worlds[attached.node], trs([0.0; 3], [0.5; 3]).to_matrix());
        assert_eq!(scene[unplaced], before[unplaced]);
        let mut expected = before.materials[0].clone();
        expected.volume.as_mut().unwrap().attenuation_distance = Some(2.0);
        assert_eq!(scene.materials, [expected]);
        assert_eq!(scene.space.unit_scale_to_meters, Some(2.0));
        assert_eq!(scene.compute_bounds().unwrap().max_extent(), 5.0);
    }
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

#[test]
fn shared_mesh_expansion_checks_all_bake_limits_before_commit() {
    use baozi_postprocess::PostProcessBudget;
    let mut original = Scene::new();
    let mut primitive = points();
    primitive.indices = Some(vec![0, 1, 0]);
    let mesh = original.add_mesh(LogicalMesh::new(vec![primitive]));
    for x in 1..=128 {
        let mut node = Node::new();
        node.transform = trs([x as f32, 0., 0.], [1.; 3]);
        let root = original.add_root_node(node);
        original.add_mesh_instance(root, mesh).unwrap();
        original.add_mesh_instance(root, mesh).unwrap();
    }
    let normalize = NormalizeScene::unit_box().with_mode(NormalizeMode::BakeGeometry);
    let passes: [&dyn PostProcessPass; 2] = [&PreTransformVertices, &normalize];
    let exact = PostProcessBudget::default()
        .with_max_vertices(256)
        .with_max_indices(384);
    for pass in passes {
        let mut scene = original.clone();
        for budget in [
            exact.with_max_vertices(255),
            exact.with_max_indices(383),
            exact.with_max_memory_bytes(4096),
        ] {
            let error = pass
                .run(&mut scene, &mut PassContext::new().with_budget(budget))
                .unwrap_err();
            assert!(matches!(
                error.kind(),
                PostProcessErrorKind::LimitExceeded(_)
            ));
            assert_eq!(scene, original);
        }
        pass.run(&mut scene, &mut PassContext::new().with_budget(exact))
            .unwrap();
        assert_eq!(scene.meshes.len(), 128);
        scene.validate().unwrap();
    }
}
