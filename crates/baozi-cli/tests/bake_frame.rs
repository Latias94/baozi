#![forbid(unsafe_code)]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use baozi::eval::{ClipSelector, PoseRequest, SceneEvaluator, ScenePose};
use baozi::scene::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    AttributeDomain, AuthoredTransform, Camera, CameraProjection, InfluenceRows, Light, LightKind,
    LogicalMesh, MorphDelta, MorphTargetDeltas, MorphTargetInfo, Node, Primitive, Skin,
    TangentAttribute, TangentBasis, TopologyKind, TypedAttribute,
};
use baozi::{
    CancellationToken, ExportMode, Exporter, ImportLimits, ImportMode, Importer, Mat4, Quat, Scene,
    SceneSpace, Vec3,
};

#[path = "../src/commands/convert/bake.rs"]
mod bake;
#[path = "../src/commands/pose.rs"]
#[allow(dead_code, reason = "only the bake-facing pose helpers are used here")]
mod pose;

#[test]
fn bakes_the_first_clip_and_keeps_sampled_camera_and_light_placements() {
    let dir = tempfile::tempdir().unwrap();
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;

    let mut triangle = triangle();
    triangle
        .morph_deltas
        .push(
            MorphTargetDeltas::default().with_positions(Some(MorphDelta::Dense(vec![
                [0.0, 0.0, 2.0],
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 2.0],
            ]))),
        );
    let mut mesh = LogicalMesh::new(vec![triangle]);
    mesh.morph_targets.push(MorphTargetInfo::default());
    mesh.default_morph_weights.push(0.0);
    let mesh = scene.add_mesh(mesh);
    let root = scene.add_root_node(Node::new());
    let instance = scene.add_mesh_instance(root, mesh).unwrap();

    let mut rig = Node::new();
    rig.transform = translation(0.0, 2.0, 0.0);
    rig.cameras
        .push(scene.add_camera(Camera::new(CameraProjection::default())));
    rig.lights
        .push(scene.add_light(Light::new(LightKind::Directional, [1.0; 3], 2.0)));
    scene.add_child_node(root, rig).unwrap();

    scene.add_animation(AnimationClip::new(
        1.0,
        vec![
            AnimationChannel::new(
                AnimationTarget::MeshInstanceMorphWeights(instance),
                AnimationInterpolation::Linear,
                vec![0.0, 1.0],
                AnimationValues::MorphWeights {
                    target_count: 1,
                    values: vec![0.0, 1.0],
                },
            ),
            AnimationChannel::new(
                AnimationTarget::NodeTranslation(root),
                AnimationInterpolation::Linear,
                vec![0.0, 1.0],
                AnimationValues::Vec3(vec![[0.0; 3], [4.0, 0.0, 0.0]]),
            ),
        ],
    ));
    scene.add_animation(AnimationClip::new(
        0.0,
        vec![AnimationChannel::new(
            AnimationTarget::NodeTranslation(root),
            AnimationInterpolation::Step,
            vec![0.0],
            AnimationValues::Vec3(vec![[20.0, 0.0, 0.0]]),
        )],
    ));
    write_input(dir.path(), &scene);

    let baked = convert(dir.path(), "input.glb", "0.5");
    assert_static(&baked);
    assert_eq!(baked.meshes.len(), 1);
    assert_eq!(baked.mesh_instances.len(), 1);
    let (_, instance) = baked.mesh_instances_iter().next().unwrap();
    let worlds = baked.compute_world_transforms();
    let positions = baked[instance.mesh].primitives[0]
        .positions
        .as_f32()
        .unwrap();
    assert_eq!(
        positions,
        &[[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 1.0]]
    );
    assert_eq!(
        worlds[instance.node].transform_point3(positions[0].into()),
        Vec3::new(2.0, 0.0, 1.0)
    );
    assert_eq!(baked.cameras.len(), 1);
    assert_eq!(baked.lights.len(), 1);
    let (rig_id, rig) = baked
        .nodes_iter()
        .find(|(_, node)| !node.cameras.is_empty())
        .unwrap();
    assert_eq!(rig.parent, Some(instance.node));
    assert_eq!(rig.lights.len(), 1);
    assert_eq!(
        worlds[rig_id].transform_point3(Vec3::ZERO),
        Vec3::new(2.0, 2.0, 0.0)
    );
}

#[test]
fn bakes_weighted_vrm_aim_without_reapplying_it_on_readback() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("aim.gltf"),
        r#"{
            "asset": {"version": "2.0"},
            "extensionsUsed": ["VRMC_node_constraint"],
            "scene": 0,
            "scenes": [{"nodes": [0, 1]}],
            "nodes": [
                {"name": "Follower", "extensions": {"VRMC_node_constraint": {
                    "specVersion": "1.0",
                    "constraint": {"aim": {"source": 1, "aimAxis": "PositiveZ", "weight": 0.5}}
                }}},
                {"translation": [1, 0, 0]}
            ]
        }"#,
    )
    .unwrap();

    let baked = convert(dir.path(), "aim.gltf", "0");
    let (follower, _) = baked
        .nodes_iter()
        .find(|(_, node)| node.name.as_deref() == Some("Follower"))
        .unwrap();
    let mut replayed = ScenePose::default();
    SceneEvaluator::with_vrm_constraints(&baked)
        .unwrap()
        .evaluate_rest(&baked, &mut replayed)
        .unwrap();
    let axis = Vec3::new(0.0, 0.0, 1.0);
    let expected = Vec3::new(
        std::f32::consts::FRAC_1_SQRT_2,
        0.0,
        std::f32::consts::FRAC_1_SQRT_2,
    );
    let authored = baked.compute_world_transforms()[follower].transform_vector3(axis);
    let evaluated = replayed.worlds()[follower].transform_vector3(axis);
    assert!((authored - expected).length() < 1e-6, "{authored:?}");
    assert_eq!(evaluated, authored);
}

#[test]
fn rest_morph_shares_geometry_and_keeps_reflected_and_empty_placements() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mut triangle = triangle();
    triangle.positions = vec![[0.0_f64, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into();
    triangle.normals = Some(TypedAttribute::new(
        AttributeDomain::Corner,
        vec![[0.0, 0.0, 1.0]; 3],
    ));
    triangle.morph_deltas.push(
        MorphTargetDeltas::default()
            .with_positions(Some(MorphDelta::Dense(vec![[0.0, 0.0, 2.0]; 3]))),
    );
    let mut mesh = LogicalMesh::new(vec![triangle]);
    mesh.morph_targets.push(MorphTargetInfo::default());
    mesh.default_morph_weights.push(0.5);
    let mesh = scene.add_mesh(mesh);
    let node = scene.add_root_node(Node::new());
    let instanced = scene.add_mesh_instance(node, mesh).unwrap();
    scene[instanced].instance_transforms = Some(vec![AuthoredTransform::IDENTITY, reflected()]);
    let same = scene.add_mesh_instance(node, mesh).unwrap();
    let rigid = scene.add_mesh_instance(node, mesh).unwrap();
    scene[rigid].morph_weights = Some(vec![0.0]);
    let hidden = scene.add_mesh_instance(node, mesh).unwrap();
    scene[hidden].instance_transforms = Some(vec![]);
    scene[hidden].morph_weights = Some(vec![0.0]);

    bake_first_clip(
        &mut scene,
        1.5,
        ImportLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    scene.validate().unwrap();
    assert_static(&scene);
    assert_eq!(scene.meshes.len(), 2);
    assert_eq!(scene[instanced].mesh, scene[same].mesh);
    assert_eq!(scene[hidden].mesh, scene[rigid].mesh);
    assert_ne!(scene[rigid].mesh, scene[same].mesh);
    assert_eq!(
        scene[instanced].instance_transforms.as_deref(),
        Some([AuthoredTransform::IDENTITY, reflected()].as_slice())
    );
    assert_eq!(
        scene[hidden].instance_transforms.as_deref(),
        Some([].as_slice())
    );
    assert!(
        scene[scene[rigid].mesh].primitives[0]
            .positions
            .as_f64()
            .is_some()
    );
    let deformed = &scene[scene[same].mesh].primitives[0];
    assert_eq!(deformed.positions.get_f32(0), [0.0, 0.0, 1.0]);
    assert_eq!(
        deformed.normals.as_ref().unwrap().domain,
        AttributeDomain::Corner
    );

    let (bytes, _) = Exporter::default()
        .export_to_bytes("pose.stl", &scene)
        .unwrap();
    let readback = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("pose.stl", &bytes)
        .unwrap()
        .scene;
    let triangles: Vec<_> = readback
        .meshes
        .iter()
        .flat_map(|mesh| &mesh.primitives)
        .collect();
    let mut faces = 0;
    for primitive in triangles {
        for face in 0..primitive.face_count() {
            let vertices = primitive.triangle_corners(face).unwrap().map(|corner| {
                Vec3::from(primitive.positions.get_f32(primitive.vertex_index(corner)))
            });
            let [a, b, c] = vertices;
            assert!((b - a).cross(c - a).z > 0.0, "{vertices:?}");
            faces += 1;
        }
    }
    assert_eq!(faces, 4);
}

#[test]
fn skinned_placements_keep_evaluated_frames_and_do_not_flatten_rigid_primitives() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mut joint = Node::new();
    joint.transform = translation(11.0, 0.0, 0.0);
    let joint = scene.add_root_node(joint);
    let skin = scene.add_skin(Skin::new(vec![joint], vec![Mat4::IDENTITY]));
    let mut owner = Node::new();
    owner.transform = translation(10.0, 0.0, 0.0);
    let owner = scene.add_root_node(owner);

    let mut skinned = triangle();
    skinned.indices = Some(vec![0, 1, 2]);
    skinned.influences = Some(InfluenceRows::new(
        vec![0, 1, 1, 2],
        vec![0, 0],
        vec![0.5, 1.0],
    ));
    skinned.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0, 0.0, 1.0]; 3],
    ));
    skinned.tangents = Some(TangentAttribute::new(
        AttributeDomain::Vertex,
        vec![[1.0, 0.0, 0.0, 1.0]; 3],
        TangentBasis::SignInW,
    ));
    let rigid = triangle();
    let mesh = scene.add_mesh(LogicalMesh::new(vec![skinned, rigid.clone()]));
    let instance = scene.add_mesh_instance(owner, mesh).unwrap();
    scene[instance].skin = Some(skin);
    scene[instance].instance_transforms = Some(vec![
        translation(2.0, 0.0, 0.0),
        reflected(),
        translation(2.0, 0.0, 0.0),
    ]);

    bake_first_clip(
        &mut scene,
        0.0,
        ImportLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    scene.validate().unwrap();
    assert_static(&scene);
    assert_eq!(scene[owner].transform, translation(10.0, 0.0, 0.0));
    assert_eq!(scene.meshes.len(), 3);
    assert_eq!(scene[owner].mesh_instances.len(), 3);
    let rigid_mesh = scene[scene[owner].mesh_instances[0]].mesh;
    assert_eq!(scene[rigid_mesh].primitives, [rigid]);
    let expected_locals = [
        vec![translation(2.0, 0.0, 0.0)],
        vec![reflected()],
        vec![translation(2.0, 0.0, 0.0)],
    ];
    for (&instance_id, expected_local) in scene[owner].mesh_instances.iter().zip(&expected_locals) {
        let rigid_instance = &scene[instance_id];
        assert_eq!(rigid_instance.mesh, rigid_mesh);
        assert_eq!(
            rigid_instance.instance_transforms.as_ref(),
            Some(expected_local)
        );
    }
    let ordered_is_rigid: Vec<bool> = scene
        .mesh_instances
        .iter()
        .map(|instance| instance.mesh == rigid_mesh)
        .collect();
    assert_eq!(ordered_is_rigid, [false, true, false, true, false, true]);

    let instances: Vec<_> = scene
        .mesh_instances_iter()
        .filter_map(|(_, instance)| (instance.mesh != rigid_mesh).then_some(instance))
        .collect();
    assert_eq!(instances.len(), 3);
    assert_eq!(instances[0].mesh, instances[2].mesh);
    let worlds = scene.compute_world_transforms();
    for (instance, (positions, indices, tangent)) in instances.iter().zip([
        (
            [[6.5, 0.0, 0.0], [13.0, 0.0, 0.0], [13.0, 1.0, 0.0]],
            [0, 1, 2],
            [1.0, 0.0, 0.0, 1.0],
        ),
        (
            [[5.5, 0.0, 0.0], [11.0, 0.0, 0.0], [11.0, 1.0, 0.0]],
            [0, 2, 1],
            [-1.0, 0.0, 0.0, -1.0],
        ),
    ]) {
        let primitive = &scene[instance.mesh].primitives[0];
        let world = worlds[instance.node];
        for (index, expected) in positions.into_iter().enumerate() {
            assert_eq!(
                world
                    .transform_point3(primitive.positions.get_f32(index).into())
                    .to_array(),
                expected
            );
        }
        assert_eq!(primitive.indices.as_deref(), Some(indices.as_slice()));
        assert_eq!(
            primitive.normals.as_ref().unwrap().values,
            [[0.0, 0.0, 1.0]; 3]
        );
        assert_eq!(primitive.tangents.as_ref().unwrap().values, [tangent; 3]);
    }
}

#[test]
fn converts_the_sampled_usd_skin_with_face_varying_normals_to_glb() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("animated_skin.usda"),
        include_bytes!("fixtures/animated_skin.usda"),
    )
    .unwrap();
    let source = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_file(dir.path().join("animated_skin.usda"))
        .unwrap()
        .scene;
    assert_eq!(
        source.meshes[0].primitives[0]
            .normals
            .as_ref()
            .unwrap()
            .domain,
        AttributeDomain::Corner
    );

    let baked = convert(dir.path(), "animated_skin.usda", "0.5");
    assert_static(&baked);
    let bounds = baked.compute_bounds().unwrap();
    assert_eq!(bounds.min.to_array(), [2.0, 0.375, 0.0]);
    assert_eq!(bounds.max.to_array(), [3.0, 1.375, 0.0]);
    let normals = baked.meshes[0].primitives[0].normals.as_ref().unwrap();
    assert_eq!(normals.domain, AttributeDomain::Vertex);
    assert_eq!(normals.values, [[0.0, 0.0, 1.0]; 3]);
}

#[test]
fn skins_authored_face_and_corner_normals_with_morphs_and_split_vertices() {
    let x = [1.0, 0.0, 0.0];
    let y = [0.0, 1.0, 0.0];
    let z = [0.0, 0.0, 1.0];
    for domain in [AttributeDomain::Face, AttributeDomain::Corner] {
        let mut scene = Scene::new();
        let mut rotated_joint = Node::new();
        rotated_joint.transform = AuthoredTransform::Matrix(Mat4::from([
            [0.0, 1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ]));
        let rotated_joint = scene.add_root_node(rotated_joint);
        let mut translated_joint = Node::new();
        translated_joint.transform = translation(10.0, 0.0, 0.0);
        let translated_joint = scene.add_root_node(translated_joint);
        let skin = scene.add_skin(Skin::new(
            vec![rotated_joint, translated_joint],
            vec![Mat4::IDENTITY; 2],
        ));
        let mut owner = Node::new();
        owner.transform = translation(3.0, 0.0, 0.0);
        let owner = scene.add_root_node(owner);

        let mut primitive = Primitive::new(
            TopologyKind::Triangles,
            vec![[0.0, 0.0, 0.0], x, y, [1.0, 1.0, 0.0]].into(),
        );
        let normals = if domain == AttributeDomain::Face {
            primitive.topology = TopologyKind::TriangleStrip;
            primitive.indices = Some(vec![0, 1, 2, 3]);
            vec![x, y]
        } else {
            primitive.indices = Some(vec![0, 1, 2, 2, 1, 3]);
            vec![x, x, z, y, y, y]
        };
        primitive.normals = Some(TypedAttribute::new(domain, normals));
        primitive.influences = Some(InfluenceRows::new(
            vec![0, 1, 2, 3, 3],
            vec![0, 1, 0],
            vec![1.0; 3],
        ));
        primitive
            .morph_deltas
            .push(
                MorphTargetDeltas::default().with_positions(Some(MorphDelta::Sparse {
                    indices: vec![1],
                    values: vec![[0.0, 0.0, 2.0]],
                })),
            );
        let mut mesh = LogicalMesh::new(vec![primitive]);
        mesh.morph_targets.push(MorphTargetInfo::default());
        mesh.default_morph_weights.push(0.0);
        let mesh = scene.add_mesh(mesh);
        let instance = scene.add_mesh_instance(owner, mesh).unwrap();
        scene[instance].skin = Some(skin);
        scene[instance].instance_transforms = Some(vec![translation(2.0, 0.0, 0.0)]);
        scene.add_animation(AnimationClip::new(
            1.0,
            vec![AnimationChannel::new(
                AnimationTarget::MeshInstanceMorphWeights(instance),
                AnimationInterpolation::Linear,
                vec![0.0, 1.0],
                AnimationValues::MorphWeights {
                    target_count: 1,
                    values: vec![0.0, 1.0],
                },
            )],
        ));

        let token = CancellationToken::new();
        let original = scene.clone();
        for (limits, resource) in [
            (
                ImportLimits::default().with_max_vertices(5),
                "output vertex limit",
            ),
            (
                ImportLimits::default().with_max_indices(5),
                "output index limit",
            ),
        ] {
            let error = bake_first_clip(&mut scene, 0.5, limits, &token)
                .unwrap_err()
                .to_string();
            assert!(
                error.contains("vertex unification") && error.contains(resource),
                "{error}"
            );
            assert_eq!(scene, original);
        }
        bake_first_clip(
            &mut scene,
            0.5,
            ImportLimits::default()
                .with_max_vertices(6)
                .with_max_indices(6)
                .with_max_meshes(1),
            &token,
        )
        .unwrap();
        scene.validate().unwrap();
        assert_static(&scene);
        let result = &scene.meshes[0].primitives[0];
        assert_eq!(result.topology, TopologyKind::Triangles);
        assert_eq!(result.positions.len(), 6);
        assert_eq!(result.indices.as_ref().unwrap().len(), 6);
        let normals = result.normals.as_ref().unwrap();
        assert_eq!(normals.domain, AttributeDomain::Vertex);
        let corners: Vec<_> = (0..result.corner_count())
            .map(|corner| {
                let vertex = result.vertex_index(corner);
                (result.positions.get_f32(vertex), normals.values[vertex])
            })
            .collect();
        assert_eq!(
            corners,
            vec![
                ([2.0, 0.0, 0.0], y),
                ([13.0, 0.0, 1.0], x),
                (
                    [1.0, 0.0, 0.0],
                    if domain == AttributeDomain::Face {
                        y
                    } else {
                        z
                    }
                ),
                ([1.0, 0.0, 0.0], [-1.0, 0.0, 0.0]),
                ([13.0, 0.0, 1.0], y),
                ([6.0, 1.0, 0.0], y),
            ]
        );
    }
}

#[test]
fn budgets_welded_vertices_and_does_not_charge_repeated_placements_twice() {
    let mut scene = Scene::new();
    let node = scene.add_root_node(Node::new());
    let skin = scene.add_skin(Skin::new(vec![node], vec![Mat4::IDENTITY]));
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [0.0_f32, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
        ]
        .into(),
    );
    primitive.indices = Some(vec![0, 1, 2, 3, 2, 1]);
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Face,
        vec![[0.0, 0.0, 1.0]; 2],
    ));
    primitive.influences = Some(InfluenceRows::new(
        vec![0, 1, 2, 3, 4],
        vec![0; 4],
        vec![1.0; 4],
    ));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    scene[instance].skin = Some(skin);
    scene[instance].instance_transforms = Some(vec![AuthoredTransform::IDENTITY; 2]);

    let limits = ImportLimits::default()
        .with_max_vertices(4)
        .with_max_indices(6)
        .with_max_meshes(1);
    bake_first_clip(&mut scene, 0.0, limits, &CancellationToken::new()).unwrap();
    scene.validate().unwrap();
    assert_static(&scene);
    assert_eq!(scene.meshes.len(), 1);
    assert_eq!(scene.mesh_instances.len(), 2);
    assert_eq!(scene.mesh_instances[0].mesh, scene.mesh_instances[1].mesh);
    let primitive = &scene.meshes[0].primitives[0];
    assert_eq!(primitive.positions.len(), 4);
    assert_eq!(
        primitive.indices.as_deref(),
        Some([0, 1, 2, 3, 2, 1].as_slice())
    );
}

#[test]
fn bakes_vertex_tangent_morphs_with_authored_face_normals() {
    let mut scene = Scene::new();
    let mut primitive = triangle();
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Face,
        vec![[0.0, 0.0, 1.0]],
    ));
    primitive.tangents = Some(TangentAttribute::new(
        AttributeDomain::Vertex,
        vec![[1.0, 0.0, 0.0, 1.0]; 3],
        TangentBasis::SignInW,
    ));
    primitive.morph_deltas.push(
        MorphTargetDeltas::default()
            .with_tangents(Some(MorphDelta::Dense(vec![[-1.0, 1.0, 0.0]; 3]))),
    );
    let mut mesh = LogicalMesh::new(vec![primitive]);
    mesh.morph_targets.push(MorphTargetInfo::default());
    mesh.default_morph_weights.push(1.0);
    let mesh = scene.add_mesh(mesh);
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, mesh).unwrap();

    let token = CancellationToken::new();
    let original = scene.clone();
    let limits = ImportLimits::default().with_max_indices(2);
    let error = bake_first_clip(&mut scene, 0.0, limits, &token)
        .unwrap_err()
        .to_string();
    assert!(error.contains("output index limit"), "{error}");
    assert_eq!(scene, original);
    let limits = limits.with_max_indices(3);
    bake_first_clip(&mut scene, 0.0, limits, &token).unwrap();
    scene.validate().unwrap();
    assert_static(&scene);
    let result = &scene.meshes[0].primitives[0];
    assert_eq!(result.indices.as_deref(), Some([0, 1, 2].as_slice()));
    let normals = result.normals.as_ref().unwrap();
    assert_eq!(normals.domain, AttributeDomain::Vertex);
    assert_eq!(normals.values, [[0.0, 0.0, 1.0]; 3]);
    assert_eq!(
        result.tangents.as_ref().unwrap().values,
        [[0.0, 1.0, 0.0, 1.0]; 3]
    );
}

#[test]
fn applies_cli_geometry_limits_to_materialized_skin_instances() {
    let dir = tempfile::tempdir().unwrap();
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mut primitive = triangle();
    primitive.indices = Some(vec![0, 1, 2]);
    primitive.influences = Some(InfluenceRows::new(
        vec![0, 1, 2, 3],
        vec![0; 3],
        vec![1.0; 3],
    ));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    for x in [0.0, 10.0] {
        let mut joint = Node::new();
        joint.transform = translation(x, 0.0, 0.0);
        let joint = scene.add_root_node(joint);
        let skin = scene.add_skin(Skin::new(vec![joint], vec![Mat4::IDENTITY]));
        let host = scene.add_root_node(Node::new());
        let instance = scene.add_mesh_instance(host, mesh).unwrap();
        scene[instance].skin = Some(skin);
    }
    write_input(dir.path(), &scene);

    for (flag, limit, resource) in [
        ("--max-vertices", "5", "baked vertices"),
        ("--max-indices", "5", "baked indices"),
        ("--max-meshes", "1", "baked meshes"),
    ] {
        let output = run_convert(dir.path(), "input.glb", "0", &[flag, limit]);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains("bake input.glb:"), "{error}");
        assert!(
            error.contains(resource) && error.contains("limit"),
            "{error}"
        );
        assert!(!dir.path().join("baked.glb").exists());
    }
    let output = run_convert(
        dir.path(),
        "input.glb",
        "0",
        &[
            "--max-vertices",
            "6",
            "--max-indices",
            "6",
            "--max-meshes",
            "2",
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let baked = read_baked(dir.path());
    assert_static(&baked);
    assert_eq!(baked.meshes.len(), 2);
    assert_eq!(
        baked.compute_bounds().unwrap().max.to_array(),
        [11.0, 1.0, 0.0]
    );
}

#[test]
fn cancelled_or_unrepresentable_skin_bakes_leave_the_scene_intact() {
    let mut scene = Scene::new();
    let node = scene.add_root_node(Node::new());
    scene[node].transform = AuthoredTransform::Trs {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::new(0.0, 1.0, 1.0),
    };
    let skin = scene.add_skin(Skin::new(vec![node], vec![Mat4::IDENTITY]));
    let mut primitive = triangle();
    primitive.influences = Some(InfluenceRows::new(
        vec![0, 1, 2, 3],
        vec![0; 3],
        vec![1.0; 3],
    ));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    scene[instance].skin = Some(skin);
    scene[instance].instance_transforms = Some(vec![AuthoredTransform::IDENTITY]);
    scene.validate().unwrap();
    let unchanged = scene.clone();

    let token = CancellationToken::new();
    token.cancel();
    let error = bake_first_clip(&mut scene, 0.0, ImportLimits::default(), &token).unwrap_err();
    assert!(error.to_string().contains("cancelled"), "{error}");
    assert_eq!(scene, unchanged);

    let error = bake_first_clip(
        &mut scene,
        0.0,
        ImportLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap_err();
    let message = error.to_string();
    assert!(
        message.contains("mesh instance 0, placement 0, primitive 0"),
        "{message}"
    );
    assert!(
        message.contains("instanced skin requires an invertible mesh node transform"),
        "{message}"
    );
    assert_eq!(scene, unchanged);
}

fn bake_first_clip(
    scene: &mut Scene,
    seconds: f64,
    limits: ImportLimits,
    cancellation: &CancellationToken,
) -> Result<(), Box<dyn std::error::Error>> {
    let request = PoseRequest::AtTime {
        clip: ClipSelector::DefaultFirst,
        time_seconds: seconds,
    };
    bake::bake(scene, &request, limits, cancellation)
}

fn triangle() -> Primitive {
    Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    )
}

fn reflected() -> AuthoredTransform {
    AuthoredTransform::Trs {
        translation: Vec3::new(2.0, 0.0, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::new(-1.0, 1.0, 1.0),
    }
}

fn translation(x: f32, y: f32, z: f32) -> AuthoredTransform {
    AuthoredTransform::Trs {
        translation: Vec3::new(x, y, z),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    }
}

fn write_input(dir: &Path, scene: &Scene) {
    Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_file(dir.join("input.glb"), scene)
        .unwrap();
}

fn convert(dir: &Path, input: &str, seconds: &str) -> Scene {
    let result = run_convert(dir, input, seconds, &[]);
    assert!(result.status.success(), "{result:?}");
    read_baked(dir)
}

fn run_convert(dir: &Path, input: &str, seconds: &str, options: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args([
            "convert",
            input,
            "baked.glb",
            "--strict",
            "--loss-policy",
            "strict",
            "--bake-frame",
            seconds,
        ])
        .args(options)
        .output()
        .expect("baozi starts")
}

fn read_baked(dir: &Path) -> Scene {
    let scene = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_file(dir.join("baked.glb"))
        .unwrap()
        .scene;
    scene.validate().unwrap();
    scene
}

fn assert_static(scene: &Scene) {
    assert!(scene.animations.is_empty());
    assert!(scene.skins.is_empty());
    for instance in &scene.mesh_instances {
        assert!(instance.skin.is_none());
        assert!(instance.morph_weights.is_none());
    }
    for mesh in &scene.meshes {
        assert!(mesh.morph_targets.is_empty());
        assert!(mesh.default_morph_weights.is_empty());
        assert!(mesh.primitives.iter().all(|primitive| {
            primitive.influences.is_none() && primitive.morph_deltas.is_empty()
        }));
    }
}
