use baozi_core::{
    AuthoredTransform, Axis, LogicalMesh, Material, MeshId, Node, Positions, Primitive, Scene,
    SceneSpace, TopologyKind,
};
use baozi_model::csg::{BooleanOp, CsgControl};
use baozi_model::external::{
    MemoryAssetResolver, NoopAssetResolver, extract_closed_solid_from_scene,
};
use baozi_model::recipe::{
    AnimationTrackDef, InstanceNode, NodeDef, TrackInterpolation, TrackValues, TransformDef,
};
use baozi_model::socket::{Socket, SocketRef};
use baozi_model::{
    CompileOptions, ModelBudget, ModelErrorKind, ModelLedger, Recipe, RecipeBuilder, compile_recipe,
};

fn compile(recipe: &Recipe) -> baozi_model::CompiledModel {
    compile_recipe(
        recipe,
        &ModelBudget::default(),
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap()
}

#[test]
fn canonical_roundtrip_and_key_order() {
    let recipe = RecipeBuilder::new()
        .named("assembly")
        .box_part("box", [2., 3., 4.])
        .root(InstanceNode::new("box").named("root").grounded())
        .build()
        .unwrap();
    let json = recipe.to_canonical_json().unwrap();
    let parsed = Recipe::from_json_bounded(json.as_bytes(), &ModelBudget::default()).unwrap();
    assert_eq!(json, parsed.to_canonical_json().unwrap());
    assert_eq!(parsed.digest().unwrap(), recipe.digest().unwrap());
    assert_eq!(compile(&parsed).scene, compile(&recipe).scene);
    let one = br#"{"schema_version":1,"defs":{"b":{"op":"box","size":[1,2,3]},"a":{"op":"transform","source":"b","transform":{"translate":[-0.0,0,0]}}},"roots":[{"source":"a"}]}"#;
    let two = br#"{"roots":[{"source":"a"}],"defs":{"a":{"transform":{"translate":[0,0,0]},"source":"b","op":"transform"},"b":{"size":[1,2,3],"op":"box"}},"schema_version":1}"#;
    let [a, b] = [one.as_slice(), two.as_slice()]
        .map(|bytes| Recipe::from_json_bounded(bytes, &ModelBudget::default()).unwrap());
    assert_eq!(a.digest().unwrap(), b.digest().unwrap());
    assert!(!a.to_canonical_json().unwrap().contains("-0.0"));
}

fn compile_error(recipe: Recipe, budget: &ModelBudget, options: &CompileOptions) -> ModelErrorKind {
    compile_recipe(
        &recipe,
        budget,
        options,
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap_err()
    .kind
}

#[test]
fn invalid_graph_and_budget_are_rejected() {
    let budget = ModelBudget::default();
    let options = CompileOptions::default();
    for (json, kind) in [
        (
            r#"{"schema_version":2}"#,
            ModelErrorKind::UnsupportedSchemaVersion,
        ),
        (
            r#"{"schema_version":1,"invalid":true}"#,
            ModelErrorKind::InvalidRecipe,
        ),
        (
            r#"{"schema_version":1,"defs":{"a":{"op":"box","size":[1,1,1],"invalid":1}}}"#,
            ModelErrorKind::InvalidRecipe,
        ),
        (
            r#"{"schema_version":1,"defs":{"a":{"op":"box","size":[1,1,1]},"a":{"op":"box","size":[1,1,1]}}}"#,
            ModelErrorKind::DuplicateName,
        ),
    ] {
        assert_eq!(
            Recipe::from_json_bounded(json.as_bytes(), &budget)
                .unwrap_err()
                .kind,
            kind
        );
    }
    let cycle = RecipeBuilder::new()
        .define(
            "A",
            NodeDef::Transform {
                source: "B".into(),
                transform: TransformDef::default(),
            },
        )
        .define(
            "B",
            NodeDef::Transform {
                source: "A".into(),
                transform: TransformDef::default(),
            },
        )
        .root(InstanceNode::new("A"))
        .build()
        .unwrap();
    assert_eq!(
        compile_error(cycle, &budget, &options),
        ModelErrorKind::CycleDetected
    );
    let unknown = RecipeBuilder::new()
        .root(InstanceNode::new("missing"))
        .build()
        .unwrap();
    assert_eq!(
        compile_error(unknown, &budget, &options),
        ModelErrorKind::UnknownReference
    );
    let array = RecipeBuilder::new()
        .box_part("box", [1.; 3])
        .define(
            "array",
            NodeDef::ArrayLinear {
                source: "box".into(),
                count: 1_000_000,
                step: [1., 0., 0.],
            },
        )
        .root(InstanceNode::new("array"))
        .build()
        .unwrap();
    assert_eq!(
        compile_error(array, &budget, &options),
        ModelErrorKind::BudgetExceeded
    );
    let short_budget = ModelBudget {
        max_recipe_bytes: 4,
        ..budget
    };
    assert_eq!(
        Recipe::from_json_bounded(b"invalid oversized json", &short_budget)
            .unwrap_err()
            .kind,
        ModelErrorKind::BudgetExceeded
    );
}

#[test]
fn thin_wall_precision_guard() {
    let recipe = RecipeBuilder::new()
        .box_part("box", [1., 2., 2.])
        .define(
            "wall",
            NodeDef::Transform {
                source: "box".into(),
                transform: TransformDef {
                    translate: [16777216.5, 0., 0.],
                    ..TransformDef::default()
                },
            },
        )
        .root(InstanceNode::new("wall"))
        .build()
        .unwrap();
    let model = compile(&recipe);
    assert!(
        model.scene.meshes[0].primitives[0]
            .positions
            .as_f64()
            .is_some()
    );
    let options = CompileOptions {
        validate_f32_export_precision: true,
        ..Default::default()
    };
    assert_eq!(
        compile_error(recipe, &ModelBudget::default(), &options),
        ModelErrorKind::PrecisionCollapse
    );
}

fn open_scene(height: f64) -> Scene {
    let primitive = Primitive::new(
        TopologyKind::Triangles,
        Positions::F64(vec![[0., 0., 0.], [1., 0., 0.], [0., height, 0.]]),
    );
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    scene.meshes.push(LogicalMesh::new(vec![primitive]));
    let mut node = Node::new();
    node.name = Some("decoration".into());
    let id = scene.add_root_node(node);
    scene.add_mesh_instance(id, MeshId::new(0)).unwrap();
    scene
}

#[test]
fn external_part_preserves_open_mesh_and_changes_build_key_with_content() {
    let recipe = RecipeBuilder::new()
        .define(
            "part",
            NodeDef::ExternalPart {
                logical_ref: "decor".into(),
            },
        )
        .root(InstanceNode::new("part"))
        .build()
        .unwrap();
    let mut resolver = MemoryAssetResolver::new();
    let mut build = |height| {
        resolver.insert("decor", open_scene(height));
        compile_recipe(
            &recipe,
            &ModelBudget::default(),
            &CompileOptions::default(),
            &mut resolver,
            CsgControl::default(),
        )
        .unwrap()
    };
    let a = build(1.);
    let b = build(2.);
    assert_eq!(a.recipe_digest, b.recipe_digest);
    assert_ne!(a.build_key, b.build_key);
    assert_eq!(a.scene.meshes[0].primitives[0].face_count(), 1);
    let err = extract_closed_solid_from_scene(
        &open_scene(1.),
        None,
        None,
        &mut ModelLedger::new(&ModelBudget::default()),
    )
    .unwrap_err();
    assert_eq!(err.kind, ModelErrorKind::NonManifoldInput);
    assert!(err.to_string().contains("decoration") && err.to_string().contains("primitive"));
}

#[test]
fn external_solid_welds_material_subsets_and_normalizes_cm_z_up() {
    let recipe = RecipeBuilder::new()
        .box_part("box", [200., 400., 600.])
        .root(InstanceNode::new("box"))
        .build()
        .unwrap();
    let mut external = compile(&recipe).scene;
    external.space = SceneSpace {
        up_axis: Some(Axis::PosZ),
        front_axis: Some(Axis::NegY),
        unit_scale_to_meters: Some(0.01),
        ..SceneSpace::GLTF
    };
    external.materials.push(Material::default());
    let primitive = &mut external.meshes[0].primitives[0];
    let mut other = primitive.clone();
    let end = primitive.indices.as_ref().unwrap().len() / 2;
    primitive.indices.as_mut().unwrap().truncate(end);
    other.indices.as_mut().unwrap().drain(..end);
    for attribute in [&mut primitive.normals, &mut other.normals] {
        *attribute = None;
    }
    primitive.texcoords.clear();
    other.texcoords.clear();
    other.material = Some(baozi_core::MaterialId::new(1));
    external.meshes[0].primitives.push(other);
    let mesh = extract_closed_solid_from_scene(
        &external,
        None,
        None,
        &mut ModelLedger::new(&ModelBudget::default()),
    )
    .unwrap();
    let bounds = mesh.aabb().unwrap();
    assert_eq!(bounds.min, [-1., -3., -2.]);
    assert_eq!(bounds.max, [1., 3., 2.]);
    assert!((mesh.validate_closed_manifold().unwrap().signed_volume - 48.).abs() < 1e-10);
    assert_eq!(
        mesh.faces
            .iter()
            .map(|f| f.meta.material)
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        2
    );
    let mut resolver = MemoryAssetResolver::new();
    resolver.insert("closed", external);
    let r = RecipeBuilder::new()
        .define(
            "solid",
            NodeDef::ExternalSolid {
                logical_ref: "closed".into(),
                node_filter: None,
                material: None,
            },
        )
        .root(InstanceNode::new("solid"))
        .build()
        .unwrap();
    let model = compile_recipe(
        &r,
        &ModelBudget::default(),
        &CompileOptions::default(),
        &mut resolver,
        CsgControl::default(),
    )
    .unwrap();
    assert_eq!(model.scene.meshes[0].primitives.len(), 2);
}

#[test]
fn placement_sockets_ground_and_animated_hinge() {
    let mount = Socket {
        name: "mount".into(),
        origin: [0., 1., 0.],
        up: [0., 1., 0.],
        forward: [0., 0., 1.],
    };
    let child_mount = Socket {
        name: "bottom".into(),
        origin: [0., -0.5, 0.],
        ..mount.clone()
    };
    let recipe = RecipeBuilder::new()
        .box_part("base", [2.; 3])
        .box_part("lid", [1.; 3])
        .define(
            "base_socket",
            NodeDef::DefineSockets {
                source: "base".into(),
                sockets: vec![mount],
            },
        )
        .define(
            "lid_socket",
            NodeDef::DefineSockets {
                source: "lid".into(),
                sockets: vec![child_mount],
            },
        )
        .define(
            "stack",
            NodeDef::PlaceOnTop {
                target_name: None,
                child_name: None,
                target: "base_socket".into(),
                child: "lid_socket".into(),
                gap: 0.,
                center_xy: None,
            },
        )
        .define(
            "attached",
            NodeDef::AttachSocket {
                target_name: None,
                child_name: None,
                target: "base_socket".into(),
                target_socket: SocketRef::Named("mount".into()),
                child: "lid_socket".into(),
                child_socket: SocketRef::Named("bottom".into()),
            },
        )
        .root(InstanceNode::new("stack").named("stack").grounded())
        .root(
            InstanceNode::new("attached")
                .named("attached")
                .transformed(TransformDef {
                    translate: [5., 0., 0.],
                    ..Default::default()
                }),
        )
        .root(
            InstanceNode::new("base").named("case").with_child(
                InstanceNode::new("lid")
                    .named("hinge")
                    .transformed(TransformDef {
                        translate: [0., 1., 0.],
                        ..Default::default()
                    }),
            ),
        )
        .animation(AnimationTrackDef {
            clip: Some("open".into()),
            target: "hinge".into(),
            timestamps: vec![0., 1.],
            interpolation: TrackInterpolation::Slerp,
            values: TrackValues::Rotation(vec![
                [0., 0., 0., 1.],
                [
                    0.,
                    0.,
                    std::f32::consts::FRAC_1_SQRT_2,
                    std::f32::consts::FRAC_1_SQRT_2,
                ],
            ]),
        })
        .build()
        .unwrap();
    let compiled = compile(&recipe);
    let socket_values: Vec<_> = compiled.sockets.values().map(|s| s.origin).collect();
    assert_eq!(
        socket_values.iter().filter(|&&p| p == [0., 2., 0.]).count(),
        2
    );
    assert_eq!(
        socket_values.iter().filter(|&&p| p == [5., 1., 0.]).count(),
        2
    );
    assert_eq!(compiled.scene.animations.len(), 1);
    assert_eq!(compiled.scene.animations[0].duration, 1.);
    assert!(
        compiled
            .scene
            .nodes
            .iter()
            .any(|node| node.name.as_deref() == Some("hinge")
                && matches!(node.transform, AuthoredTransform::Trs { .. }))
    );
    compiled.scene.validate().unwrap();
}

#[test]
fn boolean_feature_contract() {
    let recipe = RecipeBuilder::new()
        .box_part("a", [2.; 3])
        .box_part("b", [1.; 3])
        .define(
            "boolean",
            NodeDef::Boolean {
                op: BooleanOp::Difference,
                left: "a".into(),
                right: "b".into(),
                engine: None,
            },
        )
        .root(InstanceNode::new("boolean"))
        .build()
        .unwrap();
    let result = compile_recipe(
        &recipe,
        &ModelBudget::default(),
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    );
    if baozi_model::has_csg_backend() {
        result.unwrap().scene.validate().unwrap();
    } else {
        assert_eq!(
            result.unwrap_err().kind,
            ModelErrorKind::CsgBackendUnavailable
        );
    }
}

#[test]
fn chained_group_socket_attachment_and_ambiguity_rejection() {
    let make_socket = |name: &str, origin: [f64; 3]| Socket {
        name: name.into(),
        origin,
        up: [0.0, 1.0, 0.0],
        forward: [1.0, 0.0, 0.0],
    };
    let deck = RecipeBuilder::new()
        .box_part("deck_raw", [2.0, 0.2, 1.0])
        .box_part("wheel_raw", [0.4, 0.4, 0.2])
        .define(
            "deck",
            NodeDef::DefineSockets {
                source: "deck_raw".into(),
                sockets: vec![
                    make_socket("front", [0.6, -0.1, 0.0]),
                    make_socket("rear", [-0.6, -0.1, 0.0]),
                ],
            },
        )
        .define(
            "wheel",
            NodeDef::DefineSockets {
                source: "wheel_raw".into(),
                sockets: vec![make_socket("mount", [0.0, 0.2, 0.0])],
            },
        )
        .define(
            "with_front",
            NodeDef::AttachSocket {
                target_name: None,
                child_name: None,
                target: "deck".into(),
                target_socket: SocketRef::Named("front".into()),
                child: "wheel".into(),
                child_socket: SocketRef::Named("mount".into()),
            },
        )
        .define(
            "with_both",
            NodeDef::AttachSocket {
                target_name: None,
                child_name: None,
                target: "with_front".into(),
                target_socket: SocketRef::Named("rear".into()),
                child: "wheel".into(),
                child_socket: SocketRef::Named("mount".into()),
            },
        )
        .root(InstanceNode::new("with_both").grounded())
        .build()
        .unwrap();
    let compiled = compile(&deck);
    compiled.scene.validate().unwrap();
    assert_eq!(compiled.stats.mesh_count, 3);
    assert_eq!(compiled.sockets.len(), 4);

    // Both attached wheels define "mount"; targeting "mount" on `with_both` must fail as ambiguous.
    let ambiguous = RecipeBuilder::new()
        .box_part("deck_raw", [2.0, 0.2, 1.0])
        .box_part("wheel_raw", [0.4, 0.4, 0.2])
        .define(
            "deck",
            NodeDef::DefineSockets {
                source: "deck_raw".into(),
                sockets: vec![
                    make_socket("front", [0.6, -0.1, 0.0]),
                    make_socket("rear", [-0.6, -0.1, 0.0]),
                ],
            },
        )
        .define(
            "wheel",
            NodeDef::DefineSockets {
                source: "wheel_raw".into(),
                sockets: vec![make_socket("mount", [0.0, 0.2, 0.0])],
            },
        )
        .define(
            "with_front",
            NodeDef::AttachSocket {
                target_name: None,
                child_name: None,
                target: "deck".into(),
                target_socket: SocketRef::Named("front".into()),
                child: "wheel".into(),
                child_socket: SocketRef::Named("mount".into()),
            },
        )
        .define(
            "with_both",
            NodeDef::AttachSocket {
                target_name: None,
                child_name: None,
                target: "with_front".into(),
                target_socket: SocketRef::Named("rear".into()),
                child: "wheel".into(),
                child_socket: SocketRef::Named("mount".into()),
            },
        )
        .define(
            "ambiguous_attach",
            NodeDef::AttachSocket {
                target_name: None,
                child_name: None,
                target: "with_both".into(),
                target_socket: SocketRef::Named("mount".into()),
                child: "wheel".into(),
                child_socket: SocketRef::Named("mount".into()),
            },
        )
        .root(InstanceNode::new("ambiguous_attach"))
        .build()
        .unwrap();
    let err = compile_recipe(
        &ambiguous,
        &ModelBudget::default(),
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap_err();
    assert_eq!(err.kind, ModelErrorKind::DuplicateName);
}
