use baozi_core::{
    AnimationTarget, AttributeDomain, AuthoredTransform, InfluenceRows, LogicalMesh, Mat4,
    MeshInstanceId, MorphDelta, MorphTargetDeltas, MorphTargetInfo, Node, Primitive, Quat, Scene,
    SceneSpace, Skin, TopologyKind, Vec3,
};
use baozi_model::csg::CsgControl;
use baozi_model::external::MemoryAssetResolver;
use baozi_model::math::{cross, dot, length, sub};
use baozi_model::recipe::text::{
    NullResolver, ParsedBziRecipe, TextCheckReport, check_recipe_bzi, check_recipe_graph,
    format_recipe_bzi, format_source_bzi, parse_recipe_bzi,
};
use baozi_model::{CompileOptions, ModelBudget, ModelError, ModelLedger, Recipe, compile_recipe};

const PARTS: &str = r#"bzi 1
option up_axis = +Y
body = external_part("avatar.glb")
panel = box(2m, 1m, 1m)
"#;

const SHARED: &str = r#"
node { name: panel_outer, source: panel, skin: { from_placement: panel_inner, weights: { kind: rigid, joint: arm } } }
node { name: frame, transform: { translate: [4m, -1m, 2m] }, children: [
    { name: panel_inner, source: panel, transform: { translate: [2m, 3m, 5m], scale: [-1, 2, 1] },
      skin: { from_placement: avatar, skin_index: 0, weights: { kind: rigid, joint: arm } } },
    { name: avatar, source: body, morph_weights: { smile: 0.25 } },
    { name: marker },
] }
animation { clip: pose, target: "avatar/arm", timestamps: [0s, 1s],
    values: { axis_angle_deg: { axis: [0, 0, 1], angles_deg: [0deg, 90deg] } } }
animation { clip: pose, target: "avatar/#0", timestamps: [0s, 1s],
    values: { morph_weight: { channel: smile, values: [0, 1] } } }
"#;

fn parse(source: &str) -> ParsedBziRecipe {
    parse_recipe_bzi(
        source,
        &ModelBudget::default(),
        &Default::default(),
        &Default::default(),
    )
    .unwrap_or_else(|error| panic!("{error}\n{source}"))
}

fn check(source: &str) -> TextCheckReport {
    check_recipe_bzi(
        source,
        &Default::default(),
        &ModelBudget::default(),
        &Default::default(),
        &Default::default(),
        CsgControl::default(),
        &NullResolver,
    )
}

fn compile(recipe: &Recipe, asset: Scene) -> Result<Scene, ModelError> {
    let mut assets = MemoryAssetResolver::new();
    assets.insert("avatar.glb", asset);
    compile_recipe(
        recipe,
        &ModelBudget::default(),
        &CompileOptions::default(),
        &mut assets,
        CsgControl::default(),
    )
    .map(|model| model.scene)
}

fn build(source: &str, asset: Scene) -> Result<Scene, ModelError> {
    compile(parse(source).recipe(), asset)
}

fn node(name: &str, translation: Vec3) -> Node {
    let mut node = Node::new();
    node.name = Some(name.into());
    node.transform = AuthoredTransform::Trs {
        translation,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    node
}

fn asset(meshes: &[(&str, &str)]) -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let root = scene.add_root_node(node("ancestor", Vec3::new(1.0, 2.0, 3.0)));
    let arm = scene
        .add_child_node(root, node("arm", Vec3::new(0.0, 0.0, 2.0)))
        .unwrap();
    let skin = scene.add_skin(Skin::new(vec![arm], vec![inverse_bind()]));
    for &(mesh_name, node_name) in meshes {
        let mut primitive = Primitive::new(
            TopologyKind::Triangles,
            vec![[1.0_f32, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 0.0]].into(),
        );
        primitive.influences = Some(InfluenceRows::new(
            vec![0, 1, 2, 3],
            vec![0; 3],
            vec![1.0; 3],
        ));
        primitive.morph_deltas = vec![
            MorphTargetDeltas::default().with_positions(Some(MorphDelta::Dense(vec![
                [
                    1.0, 0.0, 0.0
                ];
                3
            ]))),
            MorphTargetDeltas::default().with_positions(Some(MorphDelta::Dense(vec![
                [
                    0.0, 0.0, 0.5
                ];
                3
            ]))),
        ];
        let mut mesh = LogicalMesh::new(vec![primitive]);
        mesh.name = Some(mesh_name.into());
        mesh.morph_targets = ["smile", "blink"]
            .map(|name| MorphTargetInfo::default().with_name(Some(name.into())))
            .into();
        mesh.default_morph_weights = vec![0.0, 0.125];
        let mesh = scene.add_mesh(mesh);
        let host = scene
            .add_child_node(root, node(node_name, Vec3::ZERO))
            .unwrap();
        let instance = scene.add_mesh_instance(host, mesh).unwrap();
        scene[instance].skin = Some(skin);
    }
    scene
}

fn inverse_bind() -> Mat4 {
    Mat4::from_trs(Vec3::new(0.0, 0.0, -2.0), Quat::IDENTITY, Vec3::ONE)
}

fn instance(scene: &Scene, name: &str) -> MeshInstanceId {
    scene
        .mesh_instances_iter()
        .find(|(_, instance)| scene[instance.mesh].name.as_deref() == Some(name))
        .unwrap()
        .0
}

fn require_error(source: &str, scene: Scene, message: &str) {
    let error = build(source, scene).unwrap_err();
    assert!(error.message.contains(message), "{error}");
}

#[test]
fn external_skin_dependencies_preserve_authored_order_and_the_exact_mirrored_bind() {
    let source = format!("{PARTS}{SHARED}");
    let static_check = check(&source);
    assert!(static_check.passed(), "{:?}", static_check.diagnostics);
    let scene = build(&source, asset(&[("face", "Face")])).unwrap();
    assert_eq!(scene.skins.len(), 1);
    let [outer, frame] = scene.roots.as_slice() else {
        panic!("{:?}", scene.roots)
    };
    assert_eq!(scene[*outer].name.as_deref(), Some("panel_outer"));
    assert_eq!(scene[*frame].name.as_deref(), Some("frame"));
    assert_eq!(
        scene[*frame]
            .children
            .iter()
            .map(|&id| scene[id].name.as_deref())
            .collect::<Vec<_>>(),
        [Some("panel_inner"), Some("avatar"), Some("marker")]
    );
    let face = instance(&scene, "face");
    assert_eq!(
        scene[face].morph_weights.as_deref(),
        Some([0.25, 0.125].as_slice())
    );
    let skin = scene[face].skin.unwrap();
    let inner = instance(&scene, "panel_inner");
    assert_eq!(scene[inner].skin, Some(skin));
    assert_eq!(scene[instance(&scene, "panel_outer")].skin, Some(skin));
    assert_eq!(scene[skin].inverse_bind_matrices[0], inverse_bind());
    let channels = &scene.animations[0].channels;
    assert_eq!(
        channels[0].target,
        AnimationTarget::NodeRotation(scene[skin].joints[0])
    );
    assert_eq!(
        channels[1].target,
        AnimationTarget::SparseMorphWeight {
            instance: face,
            target_index: 0
        }
    );
    assert!(scene[scene[skin].joints[0]].joint.is_none());

    let worlds = scene.compute_world_transforms();
    let mut palette = Vec::new();
    scene[skin]
        .compute_palette(&worlds, None, &mut palette)
        .unwrap();
    let primitive = &scene[scene[inner].mesh].primitives[0];
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for index in 0..primitive.positions.len() {
        assert_eq!(
            primitive.influences.as_ref().unwrap().row(index),
            Some(([0].as_slice(), [1.0].as_slice()))
        );
        let q = primitive.positions.get_f64(index);
        let world = palette[0].transform_point3_f64(q);
        for axis in 0..3 {
            min[axis] = min[axis].min(world[axis]);
            max[axis] = max[axis].max(world[axis]);
        }
    }
    assert_eq!(min, [5.0, 1.0, 6.5]);
    assert_eq!(max, [7.0, 3.0, 7.5]);
    let normals = primitive.normals.as_ref().unwrap();
    assert_eq!(normals.domain, AttributeDomain::Corner);
    let (triangles, remaining_indices) = primitive.indices.as_ref().unwrap().as_chunks::<3>();
    let (corner_normals, remaining_normals) = normals.values.as_chunks::<3>();
    assert!(remaining_indices.is_empty());
    assert!(remaining_normals.is_empty());
    assert_eq!(triangles.len(), corner_normals.len());
    for (indices, normals) in triangles.iter().zip(corner_normals) {
        let [a, b, c] = indices.map(|index| primitive.positions.get_f64(index as usize));
        let geometric_normal = cross(sub(b, a), sub(c, a));
        for &normal in normals {
            assert!(dot(geometric_normal, normal.map(f64::from)) > 0.99 * length(geometric_normal));
        }
    }
}

#[test]
fn weight_strategies_use_inverse_binds_and_external_palette_order() {
    let source = format!(
        r##"{PARTS}
wide_panel = box(4m, 1m, 1m)
tagged_panel = wide_panel | tag_faces(top, "shoulder")
node {{ name: avatar, source: body, transform: {{ translate: [10m, 0, 0] }} }}
node {{ name: gradient, source: wide_panel, transform: {{ translate: [12m, 2m, 3m] }},
    skin: {{ from_placement: avatar, weights: {{ kind: axis_gradient, axis: [1, 0, 0],
        stops: [{{ coord: -3m, joint: torso }}, {{ coord: 5m, joint: "#0" }}] }} }} }}
node {{ name: proximity, source: wide_panel, transform: {{ translate: [12m, 2m, 3m] }},
    skin: {{ from_placement: avatar, weights: {{ kind: bone_proximity, falloff: 2, max_influences: 1 }} }} }}
node {{ name: tagged, source: tagged_panel, transform: {{ translate: [12m, 2m, 3m] }},
    skin: {{ from_placement: avatar, weights: {{ kind: by_face_tag,
        rules: {{ shoulder: hand }}, fallback_joint: torso }} }} }}
"##,
    );
    let mut input = asset(&[("face", "Face")]);
    let root = input.roots[0];
    let arm = input.skins[0].joints[0];
    input[arm].name = Some("torso".into());
    input[arm].transform = AuthoredTransform::IDENTITY;
    let helper = input
        .add_child_node(arm, node("helper", Vec3::new(0.5, 0.0, 0.0)))
        .unwrap();
    let hand = input
        .add_child_node(helper, node("hand", Vec3::new(1.5, 0.0, 0.0)))
        .unwrap();
    let inverse_hand = Mat4::from_trs(Vec3::new(-2.0, 0.0, 0.0), Quat::IDENTITY, Vec3::ONE);
    input.skins[0].joints = vec![hand, arm];
    input.skins[0].inverse_bind_matrices = vec![inverse_hand, Mat4::IDENTITY];
    assert_eq!(input[arm].parent, Some(root));
    let report = check(&source);
    assert!(report.passed(), "{report:?}");
    let scene = build(&source, input).unwrap();
    let skin = scene[instance(&scene, "face")].skin.unwrap();
    assert_eq!(scene.skins.len(), 1);
    assert_eq!(
        scene[skin].inverse_bind_matrices,
        [inverse_hand, Mat4::IDENTITY]
    );
    assert_eq!(scene[scene[skin].joints[0]].name.as_deref(), Some("hand"));
    for (name, left, right) in [
        (
            "gradient",
            vec![(1, 0.75), (0, 0.25)],
            vec![(0, 0.75), (1, 0.25)],
        ),
        ("proximity", vec![(1, 1.0)], vec![(0, 1.0)]),
    ] {
        let mesh_instance = instance(&scene, name);
        assert_eq!(scene[mesh_instance].skin, Some(skin));
        let primitive = &scene[scene[mesh_instance].mesh].primitives[0];
        let rows = primitive.influences.as_ref().unwrap();
        let mut left_count = 0;
        let mut right_count = 0;
        for vertex in 0..primitive.positions.len() {
            let [x, _, _] = primitive.positions.get_f64(vertex);
            let expected = if x == -1.0 {
                left_count += 1;
                &left
            } else {
                assert_eq!(x, 3.0);
                right_count += 1;
                &right
            };
            let (joints, weights) = rows.row(vertex).unwrap();
            assert!(
                joints
                    .iter()
                    .copied()
                    .zip(weights.iter().copied())
                    .eq(expected.iter().copied())
            );
        }
        assert_eq!((left_count, right_count), (4, 4));
    }
    let tagged = instance(&scene, "tagged");
    assert_eq!(scene[tagged].skin, Some(skin));
    let primitive = &scene[scene[tagged].mesh].primitives[0];
    let rows = primitive.influences.as_ref().unwrap();
    let mut top_triangles = 0;
    let (triangles, remainder) = primitive.indices.as_ref().unwrap().as_chunks::<3>();
    assert!(remainder.is_empty());
    for triangle in triangles {
        let is_top = triangle
            .iter()
            .all(|&i| primitive.positions.get_f64(i as usize)[1] == 0.5);
        top_triangles += usize::from(is_top);
        let joint = u32::from(!is_top);
        for &vertex in triangle {
            assert_eq!(
                rows.row(vertex as usize),
                Some(([joint].as_slice(), [1.0].as_slice()))
            );
        }
    }
    assert_eq!(top_triangles, 2);
}

#[test]
fn dynamic_pivot_mass_uses_garment_rest_geometry_after_live_skin_resolution() {
    let source = format!(
        r#"{PARTS}
node {{ name: support, rigid_body: {{ kind: dynamic, mass: 8kg }}, children: [
    {{ name: coat, source: panel, transform: {{ translate: [2m, 3m, 4m] }},
       skin: {{ from_placement: avatar, weights: {{ kind: rigid, joint: arm }} }} }},
] }}
node {{ name: avatar, source: body }}
"#,
    );
    for (axis, bind_origin) in [("+Y", [1.0, 2.0, 3.0]), ("+Z", [1.0, -3.0, 2.0])] {
        let source = source.replace("+Y", axis);
        let scene = build(&source, asset(&[("face", "Face")])).unwrap();
        let physics = scene[scene.roots[0]].rigid_body.unwrap();
        assert_eq!(physics.mass_kg, 8.0);
        assert_eq!(physics.center_of_mass, [2.0, 3.0, 4.0]);
        for (actual, expected) in
            physics.inertia_tensor[..3]
                .iter()
                .zip([4.0 / 3.0, 10.0 / 3.0, 10.0 / 3.0])
        {
            assert!((actual - expected).abs() <= 1e-9, "{physics:?}");
        }
        let skin = scene[instance(&scene, "coat")].skin.unwrap();
        let mut palette = Vec::new();
        scene[skin]
            .compute_palette(&scene.compute_world_transforms(), None, &mut palette)
            .unwrap();
        assert_eq!(palette[0].transform_point3_f64([0.0; 3]), bind_origin);
    }
}

#[test]
fn morph_names_and_mesh_ordinals_resolve_only_within_the_named_placement() {
    let mut input = asset(&[("face", "FaceNode"), ("eyelashes", "LashNode")]);
    input.mesh_instances[0].morph_weights = Some(vec![0.1, 0.6]);
    let source =
        format!("{PARTS}node {{ name: avatar, source: body, morph_weights: {{ smile: 0.5 }} }}");
    assert!(check(&source).passed());
    require_error(
        &source,
        input.clone(),
        "candidates: face/smile (#0/#0), eyelashes/smile (#1/#0)",
    );
    require_error(
        &source.replace("smile: 0.5", "happy: 1"),
        input.clone(),
        "available targets: face/smile, face/blink, eyelashes/smile",
    );
    for selector in ["eyelashes", "LashNode", "#1"] {
        let source = source.replace(
            "smile: 0.5",
            &format!(r#""face/smile": 0.8, "{selector}/smile": 0.3"#),
        );
        let scene = build(&source, input.clone()).unwrap();
        assert_eq!(
            scene[instance(&scene, "face")].morph_weights,
            Some(vec![0.8, 0.6])
        );
        assert_eq!(
            scene[instance(&scene, "eyelashes")].morph_weights,
            Some(vec![0.3, 0.125])
        );
    }
    input.meshes[1].name = Some("face".into());
    require_error(
        &source.replace("smile: 0.5", r#""face/smile": 0.5"#),
        input.clone(),
        "ambiguous morph mesh",
    );
    let scene = build(&source.replace("smile: 0.5", r##""#1/smile": 0.5"##), input).unwrap();
    assert_eq!(scene.mesh_instances[0].morph_weights, Some(vec![0.1, 0.6]));
    assert_eq!(
        scene.mesh_instances[1].morph_weights,
        Some(vec![0.5, 0.125])
    );
}

#[test]
fn external_joint_addresses_disambiguate_palettes_and_share_truly_identical_nodes() {
    let mut input = asset(&[("face", "Face")]);
    let arm = input.skins[0].joints[0];
    let first = input.skins[0].clone();
    input.add_skin(first);
    let source = format!(
        r#"{PARTS}
node {{ name: avatar, source: body }}
node {{ name: panel, source: panel, skin: {{ from_placement: avatar, weights: {{ kind: rigid, joint: arm }} }} }}
animation {{ target: "avatar/arm", timestamps: [0], values: {{ translation: [[0, 0, 2]] }} }}
"#
    );
    assert!(check(&source).passed());
    require_error(&source, input.clone(), "has 2 skins; specify skin_index");
    let chosen = source.replace(
        "from_placement: avatar,",
        "from_placement: avatar, skin_index: 1,",
    );
    let scene = build(&chosen.replace("\"avatar/arm\"", "arm"), input.clone()).unwrap();
    assert_eq!(scene[instance(&scene, "panel")].skin.unwrap().index(), 1);
    assert_eq!(
        scene.animations[0].channels[0].target,
        AnimationTarget::NodeTranslation(scene.skins[0].joints[0])
    );
    let parent = input[arm].parent.unwrap();
    input.skins[1].joints[0] = input
        .add_child_node(parent, node("arm", Vec3::new(0.0, 0.0, 2.0)))
        .unwrap();
    require_error(
        &chosen,
        input.clone(),
        "candidates: avatar/#0/#0, avatar/#1/#0",
    );
    let scene = build(&chosen.replace("avatar/arm", "avatar/#1/#0"), input).unwrap();
    assert_eq!(
        scene.animations[0].channels[0].target,
        AnimationTarget::NodeTranslation(scene.skins[1].joints[0])
    );
}

#[test]
fn recipe_wire_roundtrips_static_weights_morph_tracks_and_external_skin_sources() {
    let source =
        format!("{PARTS}{SHARED}").replace("values: [0, 1]", "values: [0.123456789, -0.7654321]");
    let parsed = parse(&source);
    let budget = ModelBudget::default();
    let json = parsed.recipe().to_canonical_json().unwrap();
    let from_json = Recipe::from_json_bounded(json.as_bytes(), &budget).unwrap();
    let bzi = format_recipe_bzi(&from_json, &budget, &Default::default()).unwrap();
    let readback = parse(&bzi);
    assert_eq!(readback.recipe().to_canonical_json().unwrap(), json);
    let digest = parsed.recipe().digest().unwrap();
    assert_eq!(readback.recipe().digest().unwrap(), digest);
    assert_eq!(
        check(&source).lowered_digest.as_deref(),
        Some(digest.as_str())
    );
    assert_eq!(
        format_recipe_bzi(readback.recipe(), &budget, &Default::default()).unwrap(),
        bzi
    );
    let fmt = |source| format_source_bzi(source, &budget, &Default::default()).unwrap();
    assert_eq!(fmt(&fmt(&source)), fmt(&source));
    let input = asset(&[("face", "Face")]);
    assert_eq!(
        compile(&from_json, input.clone()).unwrap(),
        compile(readback.recipe(), input).unwrap()
    );
}

#[test]
fn malformed_dependencies_and_conflicting_resolved_tracks_are_rejected() {
    let input = asset(&[("face", "Face")]);
    let garment = |name, source| {
        format!(
            "node {{ name: {name}, source: panel, skin: {{ from_placement: {source}, weights: {{ kind: rigid, joint: arm }} }} }}\n"
        )
    };
    for (placements, message) in [
        (
            format!("{}{}", garment("A", "B"), garment("B", "A")),
            "A -> B -> A",
        ),
        (garment("A", "missing"), "unknown placement \"missing\""),
    ] {
        let source = format!("{PARTS}{placements}");
        let report = check(&source);
        assert!(
            !report.passed()
                && report
                    .diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.message.contains(message)),
            "{report:?}"
        );
        require_error(&source, input.clone(), message);
    }
    let source = format!(
        "{PARTS}node {{ name: avatar, source: body }}\n{}",
        garment("A", "avatar")
    );
    let mut no_skin = input.clone();
    no_skin.skins.clear();
    no_skin.mesh_instances[0].skin = None;
    no_skin.meshes[0].primitives[0].influences = None;
    assert!(check(&source).passed());
    require_error(&source, no_skin, "has no live external skin");
    let mutually_exclusive = source.replace(
        "from_placement: avatar",
        "from_placement: avatar, skeleton: other",
    );
    assert!(!check(&mutually_exclusive).passed());
    let mut recipe = parse(&source).recipe().clone();
    recipe.roots[1].skin.as_mut().unwrap().skeleton = Some("other".into());
    let error = compile(&recipe, input.clone()).unwrap_err();
    assert!(
        error
            .message
            .contains("exactly one of skeleton and from_placement")
    );
    let binding = recipe.roots[1].skin.as_mut().unwrap();
    binding.skeleton = None;
    binding.from_placement = None;
    let error = compile(&recipe, input.clone()).unwrap_err();
    assert!(
        error
            .message
            .contains("exactly one of skeleton and from_placement")
    );
    let invalid_index = source.replace(
        "from_placement: avatar",
        "from_placement: avatar, skin_index: 1",
    );
    require_error(
        &invalid_index,
        input.clone(),
        "skin_index 1 is out of range",
    );

    let duplicate = format!(
        r#"{source}
animation {{ clip: pose, target: avatar, timestamps: [0, 1], values: {{ morph_weight: {{ channel: smile, values: [0, 1] }} }} }}
animation {{ clip: pose, target: "avatar/Face", timestamps: [0, 1], values: {{ morph_weight: {{ channel: smile, values: [0.5, 1] }} }} }}
"#
    );
    assert!(check(&duplicate).passed());
    require_error(&duplicate, input.clone(), "conflicting animation channels");
    assert!(!check(&duplicate.replace("[0.5, 1]", "[1]")).passed());
    assert!(!check(&duplicate.replace("avatar/Face", "missing/Face")).passed());

    let mut inconsistent = input;
    let root = inconsistent.roots[0];
    let other = inconsistent
        .add_child_node(root, node("other", Vec3::new(1.0, 0.0, 0.0)))
        .unwrap();
    inconsistent.skins[0].joints.push(other);
    inconsistent.skins[0]
        .inverse_bind_matrices
        .push(Mat4::IDENTITY);
    require_error(&source, inconsistent, "inconsistent external bind frame");
}

#[test]
fn nonfinite_and_unrepresentable_morph_overrides_fail_before_asset_resolution() {
    let source =
        format!("{PARTS}node {{ name: avatar, source: body, morph_weights: {{ smile: 1 }} }}");
    for value in [f64::INFINITY, f64::NAN, f64::MAX] {
        let mut recipe = parse(&source).recipe().clone();
        recipe.roots[0].morph_weights.insert("smile".into(), value);
        let error = check_recipe_graph(
            &recipe,
            &mut ModelLedger::new(&ModelBudget::default()),
            CsgControl::default(),
        )
        .unwrap_err();
        assert!(error.message.contains("finite f32 weight"), "{error}");
    }
}

#[test]
fn repeated_placements_share_no_external_instance_skin_or_joint_ids() {
    let source = format!(
        r#"{PARTS}
node {{ name: hero_a, source: body, morph_weights: {{ smile: 0.2 }} }}
node {{ name: hero_b, source: body, morph_weights: {{ smile: 0.7 }}, transform: {{ translate: [5m, 0, 0] }} }}
animation {{ target: "hero_a/arm", timestamps: [0, 1], values: {{ axis_angle_deg: {{ axis: [0, 0, 1], angles_deg: [0, 90] }} }} }}
animation {{ target: "hero_b/arm", timestamps: [0, 1], values: {{ axis_angle_deg: {{ axis: [0, 0, 1], angles_deg: [0, -90] }} }} }}
animation {{ target: hero_a, timestamps: [0, 1], values: {{ morph_weight: {{ channel: smile, values: [0, 1] }} }} }}
animation {{ target: hero_b, timestamps: [0, 1], values: {{ morph_weight: {{ channel: smile, values: [0, 0.5] }} }} }}
"#
    );
    let input = asset(&[("face", "Face")]);
    let scene = build(&source, input.clone()).unwrap();
    assert_eq!(scene.skins.len(), 2);
    assert_ne!(scene.skins[0].joints, scene.skins[1].joints);
    assert_ne!(scene.mesh_instances[0].skin, scene.mesh_instances[1].skin);
    assert_eq!(
        scene.mesh_instances[0].morph_weights,
        Some(vec![0.2, 0.125])
    );
    assert_eq!(
        scene.mesh_instances[1].morph_weights,
        Some(vec![0.7, 0.125])
    );
    let channels = &scene.animations[0].channels;
    for (index, (id, instance)) in scene.mesh_instances_iter().enumerate() {
        assert_eq!(
            channels[index].target,
            AnimationTarget::NodeRotation(scene[instance.skin.unwrap()].joints[0])
        );
        assert_eq!(
            channels[index + 2].target,
            AnimationTarget::SparseMorphWeight {
                instance: id,
                target_index: 0
            }
        );
    }
    require_error(
        &source.replace("\"hero_a/arm\"", "arm"),
        input,
        "ambiguous joint target",
    );
}
