use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    AttributeDomain, AuthoredTransform64, Image, ImageData, LogicalMesh, Material, MaterialVariant,
    Node, PbrMetallicRoughness, Primitive, Sampler, Scene, SceneSpace, TexcoordChannel,
    TexcoordValues, Texture, TextureBinding, TextureRole, TopologyKind,
};
use baozi_model::csg::CsgControl;
use baozi_model::external::{MemoryAssetResolver, NoopAssetResolver};
use baozi_model::recipe::TemplateBudget;
use baozi_model::recipe::text::{
    TextParseBudget, format_recipe_bzi, format_source_bzi, parse_recipe_bzi,
};
use baozi_model::{
    CompileOptions, ModelBudget, ModelError, ModelErrorKind, Recipe, compile_recipe,
};
use serde_json::{Value, json};

fn build(input: &Value) -> Result<Scene, ModelError> {
    let budget = ModelBudget::default();
    let recipe = Recipe::from_json_bounded(&serde_json::to_vec(input).unwrap(), &budget)?;
    compile_recipe(
        &recipe,
        &budget,
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .map(|model| model.scene)
}

#[test]
fn sourceless_pivot_round_trips_and_transforms_child_bounds() {
    let budget = ModelBudget::default();
    let text = TextParseBudget::default();
    let templates = TemplateBudget::default();
    for alias in ["node", "place", "root"] {
        let source = format!(
            r#"bzi 1
body = box(20mm, 40mm, 60mm)
{alias} {{ name: "front_frame", translate: [0, 72mm, 148mm], rotate: [-15deg, 0, 0],
    scale: [2, 1, 1], children: [node {{ source: body, name: "front_panel", translate: [10mm, 0, 0] }}] }}
animation {{target: front_frame, timestamps: [0, 1], values: {{translation: [[0, 72mm, 148mm], [0, 90mm, 148mm]]}}}}
"#
        );
        let formatted = format_source_bzi(&source, &budget, &text).unwrap();
        assert_eq!(
            format_source_bzi(&formatted, &budget, &text).unwrap(),
            formatted
        );
        let parsed = parse_recipe_bzi(&formatted, &budget, &text, &templates).unwrap();
        let canonical = format_recipe_bzi(parsed.recipe(), &budget, &text).unwrap();
        let recipe = parse_recipe_bzi(&canonical, &budget, &text, &templates).unwrap();
        assert_eq!(
            recipe.recipe().digest().unwrap(),
            parsed.recipe().digest().unwrap()
        );
        let model = recipe
            .compile(
                &canonical,
                &budget,
                &CompileOptions::default(),
                &mut NoopAssetResolver,
                CsgControl::default(),
            )
            .unwrap();
        let scene = &model.scene;
        let pivot = &scene[scene.roots[0]];
        assert_eq!(pivot.name.as_deref(), Some("front_frame"));
        assert!(pivot.mesh_instances.is_empty());
        assert_eq!(
            scene[pivot.children[0]].name.as_deref(),
            Some("front_panel")
        );
        assert_eq!(
            scene.animations[0].channels[0].target,
            AnimationTarget::NodeTranslation(scene.roots[0])
        );

        let (sin, cos) = 15_f64.to_radians().sin_cos();
        let dy = 0.020 * cos + 0.030 * sin;
        let dz = 0.030 * cos + 0.020 * sin;
        let (min, max) = scene.compute_bounds_f64().unwrap();
        for (actual, expected) in min.into_iter().chain(max).zip([
            0.0,
            0.072 - dy,
            0.148 - dz,
            0.040,
            0.072 + dy,
            0.148 + dz,
        ]) {
            assert!((actual - expected).abs() < 1e-15, "{actual} != {expected}");
        }
    }
}

#[test]
fn grounding_a_pivot_uses_child_bounds_and_source_only_fields_are_rejected() {
    let mut input = json!({
        "schema_version": 1,
        "defs": {"solid": {"op": "box", "size": [1, 2, 3]}},
        "roots": [{"name": "pivot", "ground": true, "children": [
            {"source": "solid", "transform": {"translate": [0, 0.25, 0]}}
        ]}]
    });
    assert_eq!(
        build(&input).unwrap().compute_bounds_f64().unwrap().0[1],
        0.0
    );

    for (root, message) in [
        (json!({"ground": true}), "without bounds"),
        (json!({"material": "paint"}), "`material` requires"),
        (
            json!({"skin": {"skeleton": "rig", "weights": {"kind": "rigid", "joint": "bone"}}}),
            "`skin` requires",
        ),
        (json!({"attach": {"kind": "on_top"}}), "`attach` requires"),
        (
            json!({"attach": {"kind": "socket", "parent_socket": {"anchor": "top_center"},
                "child_socket": {"anchor": "bottom_center"}}}),
            "`attach` requires",
        ),
    ] {
        input["roots"][0] = root;
        let error = build(&input).unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
        assert!(error.message.contains(message), "{error}");
    }
}

#[test]
fn link_local_offsets_keep_all_digits_under_a_distant_rotated_parent() {
    let scene = build(&json!({
        "schema_version": 1,
        "defs": {"solid": {"op": "box", "size": [1, 1, 1]}},
        "roots": [{"name": "pivot", "rigid_body": {"kind": "static"},
            "transform": {"translate": [10000000, 0, 0], "rotate_deg": [0, 0, 90]},
            "children": [
                {"name": "carriage", "source": "solid", "transform": {"translate": [0, 0.027, 0]},
                 "rigid_body": {"kind": "dynamic", "mass_kg": 1}, "joint": {"name": "travel", "kind": "prismatic"},
                 "children": [{"name": "tip", "transform": {"translate": [0, 0.015, 0]}, "joint": {"name": "tip", "kind": "fixed"}}]},
                {"name": "sibling", "source": "solid", "transform": {"translate": [0, 0.028, 0]}}
            ]}]
    })).unwrap();
    for (name, local_y, world_x) in [
        ("carriage", 0.027, 9999999.973),
        ("tip", 0.015, 9999999.958),
        ("sibling", 0.028, 9999999.972),
    ] {
        let (id, node) = scene
            .nodes_iter()
            .find(|(_, node)| node.name.as_deref() == Some(name))
            .unwrap();
        let AuthoredTransform64::Trs { translation, .. } = node.transform_f64.unwrap() else {
            panic!("expected authored TRS")
        };
        assert_eq!(translation, [0.0, local_y, 0.0]);
        assert!((scene.compute_world_transforms_f64()[id.index()][3][0] - world_x).abs() <= 2e-9);
    }
}

#[test]
fn sourceless_physics_integrates_solid_children_and_rejects_empty_dynamic_frames() {
    let mut input = json!({
        "schema_version": 1,
        "defs": {"solid": {"op": "box", "size": [1, 2, 3]}},
        "roots": [{"name": "body", "rigid_body": {"kind": "dynamic", "density_kg_m3": 2},
            "children": [{"name": "shape", "source": "solid", "transform": {"translate": [0, 0.027, 0]}}]}]
    });
    let scene = build(&input).unwrap();
    let body = &scene[scene.roots[0]];
    let physics = body.rigid_body.unwrap();
    assert_eq!(physics.mass_kg, 12.0);
    assert!((physics.center_of_mass[1] - 0.027).abs() < 1e-15);
    assert_eq!(scene[body.children[0]].name.as_deref(), Some("shape"));
    assert!(body.mesh_instances.is_empty());

    input["roots"][0]["children"] = json!([]);
    let error = build(&input).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(
        error.message.contains("no child geometry") && error.message.contains("mass_kg"),
        "{error}"
    );
}

#[test]
fn physical_descendants_reject_scaled_pivot_and_definition_ancestors() {
    for scale in [[2, 2, 2], [-1, 1, 1], [1, 2, 1]] {
        let mut input = json!({
            "schema_version": 1,
            "defs": {"solid": {"op": "box", "size": [1, 1, 1]}},
            "roots": [{"name": "root", "transform": {"scale": scale}, "children": [{
                "name": "joint_frame", "joint": {"kind": "fixed", "name": "fixed"}
            }]}]
        });
        let error = build(&input).unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
        assert!(
            error.message.contains("ancestors") && error.message.contains("unit scale"),
            "{error}"
        );
        input["roots"][0]["source"] = json!("solid");
        input["roots"][0]["children"][0] =
            json!({"source": "solid", "rigid_body": {"kind": "static"}});
        assert_eq!(
            build(&input).unwrap_err().kind,
            ModelErrorKind::InvalidRecipe
        );
    }
}

#[test]
fn baked_surface_releases_its_template_appearance() {
    let input = json!({
        "schema_version": 1,
        "textures": {"template_texture": {"kind": "gradient", "width": 8, "height": 8,
            "color_a": [0, 0, 0, 1], "color_b": [1, 1, 1, 1]}},
        "materials": {"template_material": {"base_color_texture": {"texture": "template_texture"}}},
        "defs": {
            "stock": {"op": "box", "size": [1, 1, 1]},
            "painted": {"op": "paint_material", "source": "stock", "selector": "all",
                         "material": "template_material"},
            "baked": {"op": "bake_surface_maps", "source": "painted", "resolution": 64}
        },
        "roots": [{"source": "baked"}]
    });
    let scene = build(&input).unwrap();
    scene.validate().unwrap();
    assert_eq!(scene.materials.len(), 1);
    assert_eq!(scene.images.len(), 2);
    assert_eq!(scene.textures.len(), 2);
    assert_eq!(scene.samplers.len(), 1);
    let base_color = scene.materials[0].binding(TextureRole::BaseColor).unwrap();
    assert_eq!(
        scene[scene[base_color.texture].image].name.as_deref(),
        Some("baked.base_color")
    );
    assert!(
        scene
            .images
            .iter()
            .all(|image| image.name.as_deref() != Some("template_texture"))
    );
}

#[test]
fn appearance_compaction_keeps_variant_and_animated_materials_from_external_parts() {
    let mut external = Scene::new();
    external.space = SceneSpace::GLTF;
    let mut materials = Vec::new();
    for name in ["discard", "variant", "animated"] {
        let image = external.add_image(Image::new(ImageData::External {
            uri: format!("{name}.png"),
            media_type: None,
        }));
        let mut texture = Texture::new(image);
        texture.sampler = Some(external.add_sampler(Sampler::default()));
        let texture = external.add_texture(texture);
        let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness::default());
        material.name = Some(name.into());
        material
            .bindings
            .push(TextureBinding::new(TextureRole::BaseColor, texture));
        materials.push(external.add_material(material));
    }
    let variant = external.add_material_variant(MaterialVariant::new("option"));
    let mut face = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    );
    face.material_variants.push((variant, materials[1]));
    face.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
    ));
    let mesh = external.add_mesh(LogicalMesh::new(vec![face]));
    let node = external.add_root_node(Node::new());
    external.add_mesh_instance(node, mesh).unwrap();
    external.animations.push(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::Pointer("/materials/2/pbrMetallicRoughness/roughnessFactor".into()),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Scalar(vec![0.0, 1.0]),
        )],
    ));
    let budget = ModelBudget::default();
    let recipe = Recipe::from_json_bounded(
        &serde_json::to_vec(&json!({
            "schema_version": 1,
            "defs": {"external": {"op": "external_part", "logical_ref": "part"}},
            "roots": [{"source": "external"}]
        }))
        .unwrap(),
        &budget,
    )
    .unwrap();
    let mut resolver = MemoryAssetResolver::new();
    resolver.insert("part", external);
    let scene = compile_recipe(
        &recipe,
        &budget,
        &CompileOptions::default(),
        &mut resolver,
        CsgControl::default(),
    )
    .unwrap()
    .scene;
    scene.validate().unwrap();
    assert_eq!(
        scene
            .materials
            .iter()
            .map(|material| material.name.as_deref())
            .collect::<Vec<_>>(),
        [Some("variant"), Some("animated")]
    );
    assert_eq!(
        scene.meshes[0].primitives[0].material_variants[0].1.index(),
        0
    );
    assert_eq!(
        scene.animations[0].channels[0].target,
        AnimationTarget::Pointer("/materials/1/pbrMetallicRoughness/roughnessFactor".into())
    );
    assert_eq!(
        [
            scene.images.len(),
            scene.textures.len(),
            scene.samplers.len()
        ],
        [2; 3]
    );
    assert_eq!(scene.textures[0].image.index(), 0);
    assert_eq!(scene.textures[1].sampler.unwrap().index(), 1);
}
