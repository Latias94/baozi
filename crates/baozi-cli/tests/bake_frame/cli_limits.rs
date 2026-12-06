use super::*;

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
