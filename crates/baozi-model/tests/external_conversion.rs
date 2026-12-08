use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    AttributeDomain, AuthoredTransform, FrontFaceWinding, Handedness, Image, ImageData,
    LogicalMesh, Material, MetadataValue, MorphDelta, MorphTargetDeltas, MorphTargetInfo, Node,
    Primitive, Scene, SceneSpace, TangentAttribute, TangentBasis, TexcoordChannel, TexcoordValues,
    Texture, TextureBinding, TextureRole, TextureTransform, TopologyKind, TypedAttribute, UvOrigin,
    Vec2, Vec3,
};
use baozi_model::csg::CsgControl;
use baozi_model::external::{MemoryAssetResolver, extract_closed_solid_from_scene};
use baozi_model::math::{cross, dot};
use baozi_model::recipe::{InstanceNode, NodeDef};
use baozi_model::{
    CompileOptions, CompiledModel, ModelBudget, ModelError, ModelErrorKind, ModelLedger, Recipe,
    RecipeBuilder, compile_recipe,
};

fn scene_with_primitive(primitive: Primitive) -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, mesh).unwrap();
    scene
}

fn tetrahedron() -> Scene {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [0.0_f32; 3],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ]
        .into(),
    );
    primitive.indices = Some(vec![0, 2, 1, 0, 1, 3, 0, 3, 2, 1, 2, 3]);
    scene_with_primitive(primitive)
}

fn external_recipe(solid: bool, placements: usize) -> Recipe {
    let node = if solid {
        NodeDef::ExternalSolid {
            logical_ref: "asset".into(),
            node_filter: None,
            material: None,
        }
    } else {
        NodeDef::ExternalPart {
            logical_ref: "asset".into(),
        }
    };
    let mut recipe = RecipeBuilder::new().define("part", node);
    for _ in 0..placements {
        recipe = recipe.root(InstanceNode::new("part"));
    }
    recipe.build().unwrap()
}

fn build(scene: Scene, recipe: &Recipe, budget: &ModelBudget) -> Result<CompiledModel, ModelError> {
    let mut resolver = MemoryAssetResolver::new();
    resolver.insert("asset", scene);
    compile_recipe(
        recipe,
        budget,
        &CompileOptions::default(),
        &mut resolver,
        CsgControl::default(),
    )
}

fn normal_override() -> Recipe {
    let mut recipe = external_recipe(false, 1);
    recipe.materials.insert(
        "coating".into(),
        baozi_model::material::MaterialDef {
            normal_texture: Some(baozi_model::texture::TextureSlotDef::new("relief")),
            ..Default::default()
        },
    );
    recipe.textures.insert(
        "relief".into(),
        serde_json::from_value::<baozi_model::recipe::TextureDef>(serde_json::json!({
            "kind":"normal_map", "width":2, "height":2,
            "height_source":{"kind":"sine","cycles":[1,1]}
        }))
        .unwrap(),
    );
    recipe.roots[0].material = Some("coating".into());
    recipe
}

fn triangle_with_uv() -> Primitive {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    );
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0, 0.0, 1.0]; 3],
    ));
    primitive.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
    ));
    primitive
}

#[test]
fn recipe_normal_override_validates_external_uv0_and_builds_corner_tangents() {
    let budget = ModelBudget::default();
    let recipe = normal_override();
    let primitive = triangle_with_uv();
    let mut missing_uv = primitive.clone();
    missing_uv.texcoords.clear();
    let err = build(scene_with_primitive(missing_uv), &recipe, &budget).unwrap_err();
    assert_eq!(err.kind, ModelErrorKind::InvalidRecipe);
    assert!(err.message.contains("UV set 0"));
    let model = build(scene_with_primitive(primitive), &recipe, &budget).unwrap();
    let tangents = model.scene.meshes[0].primitives[0]
        .tangents
        .as_ref()
        .unwrap();
    assert_eq!(tangents.domain, AttributeDomain::Corner);
    assert_eq!(tangents.values, [[1.0, 0.0, 0.0, -1.0]; 3]);
}

#[test]
fn normal_override_preserves_compatible_vertex_tangents_and_their_morph() {
    let delta = [0.0, 0.5, 0.0];
    for basis in [TangentBasis::SignInW, TangentBasis::MikkTSpace(0)] {
        let mut primitive = triangle_with_uv();
        let tangents = TangentAttribute::new(
            AttributeDomain::Vertex,
            vec![[1.0, 0.0, 0.0, -1.0]; 3],
            basis,
        );
        primitive.tangents = Some(tangents.clone());
        primitive.morph_deltas.push(
            MorphTargetDeltas::default()
                .with_tangents(Some(MorphDelta::Dense(vec![delta, [0.0; 3], [0.0; 3]]))),
        );
        let mut source = scene_with_primitive(primitive);
        source.meshes[0]
            .morph_targets
            .push(MorphTargetInfo::default());
        source.meshes[0].default_morph_weights = vec![0.5];
        source.validate().unwrap();
        let model = build(source, &normal_override(), &ModelBudget::default()).unwrap();
        let mesh = &model.scene.meshes[0];
        let primitive = &mesh.primitives[0];
        assert_eq!(primitive.tangents.as_ref(), Some(&tangents));
        let Some(MorphDelta::Dense(rows)) = &primitive.morph_deltas[0].tangents else {
            panic!("expected dense vertex tangent offsets");
        };
        assert_eq!(rows, &[delta, [0.0; 3], [0.0; 3]]);
        let base = primitive.tangents.as_ref().unwrap().values[0];
        let posed =
            std::array::from_fn(|axis| base[axis] + mesh.default_morph_weights[0] * rows[0][axis]);
        assert_eq!(posed, [1.0, 0.25, 0.0]);
    }
}

#[test]
fn normal_override_expands_strips_and_fans_with_either_winding() {
    for (topology, forward, backward) in [
        (TopologyKind::TriangleStrip, [0, 1, 3, 2], [0, 3, 1, 2]),
        (TopologyKind::TriangleFan, [0, 1, 2, 3], [0, 3, 2, 1]),
    ] {
        for (winding, indices) in [
            (FrontFaceWinding::CounterClockwise, forward),
            (FrontFaceWinding::Clockwise, backward),
        ] {
            let uv = [[0.0_f32, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
            let mut primitive =
                Primitive::new(topology, uv.map(|[u, v]| [u, v, 0.0]).to_vec().into());
            primitive.indices = Some(indices.to_vec());
            primitive.normals = Some(TypedAttribute::new(
                AttributeDomain::Corner,
                vec![[0.0, 0.0, 1.0]; 4],
            ));
            primitive.texcoords.push(TexcoordChannel::new(
                AttributeDomain::Corner,
                TexcoordValues::Vec2(indices.map(|index| uv[index as usize]).to_vec()),
            ));
            primitive.smoothing_groups = Some(vec![3, 5]);
            let mut source = scene_with_primitive(primitive);
            source.space.front_face_winding = Some(winding);
            let model = build(source, &normal_override(), &ModelBudget::default()).unwrap();
            let primitive = &model.scene.meshes[0].primitives[0];
            assert_eq!(primitive.topology, TopologyKind::Triangles);
            assert_eq!(primitive.smoothing_groups.as_deref(), Some(&[3, 5][..]));
            let output = primitive.indices.as_ref().unwrap();
            let TexcoordValues::Vec2(rows) = &primitive.texcoords[0].values else {
                panic!("expected two-component corner UVs");
            };
            assert_eq!(
                *rows,
                output.iter().map(|&id| uv[id as usize]).collect::<Vec<_>>()
            );
            assert_eq!(
                primitive.tangents.as_ref().unwrap().values,
                [[1.0, 0.0, 0.0, -1.0]; 6]
            );
        }
    }
}

fn bind_external_texture(scene: &mut Scene, role: TextureRole, uv_set: u32) {
    let image = scene.add_image(Image::new(ImageData::Pixels {
        width: 1,
        height: 1,
        format: baozi_core::PixelFormat::Rgba8,
        bytes: [128, 128, 255, 255].into(),
    }));
    let texture = scene.add_texture(Texture::new(image));
    let mut binding = TextureBinding::new(role, texture);
    binding.uv_set = uv_set;
    let mut material = Material::default();
    material.name = Some("imported".into());
    material.bindings.push(binding);
    let material = scene.add_material(material);
    scene.meshes[0].primitives[0].material = Some(material);
}

#[test]
fn retained_external_normal_map_gets_missing_tangents() {
    let mut scene = scene_with_primitive(triangle_with_uv());
    bind_external_texture(&mut scene, TextureRole::Normal, 0);
    let model = build(scene, &external_recipe(false, 1), &ModelBudget::default()).unwrap();
    let primitive = &model.scene.meshes[0].primitives[0];
    let material = &model.scene[primitive.material.unwrap()];
    assert_eq!(material.name.as_deref(), Some("imported"));
    assert_eq!(material.bindings[0].uv_set, 0);
    let tangents = primitive
        .tangents
        .as_ref()
        .expect("UV0 normal map requires tangents");
    assert_eq!(tangents.values, [[1.0, 0.0, 0.0, -1.0]; 3]);
}

#[test]
fn external_solid_rejects_any_final_binding_to_discarded_uv1() {
    for role in [TextureRole::Normal, TextureRole::BaseColor] {
        let mut scene = tetrahedron();
        let channel = TexcoordChannel::new(
            AttributeDomain::Vertex,
            TexcoordValues::Vec2(vec![[0.0; 2]; 4]),
        );
        scene.meshes[0].primitives[0].texcoords = vec![channel.clone(), channel];
        bind_external_texture(&mut scene, role, 1);
        let mut recipe = external_recipe(true, 1);
        let error = build(scene.clone(), &recipe, &ModelBudget::default()).unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
        assert!(
            error.message.contains("imported") && error.message.contains("UV set 1"),
            "{error}"
        );
        recipe.materials.insert("plain".into(), Default::default());
        recipe.roots[0].material = Some("plain".into());
        build(scene, &recipe, &ModelBudget::default()).unwrap();
    }
}

#[test]
fn external_winding_corrects_authored_order_and_reflections() {
    for (handedness, winding, authored_reverse) in [
        (Handedness::RightHanded, FrontFaceWinding::Clockwise, true),
        (Handedness::LeftHanded, FrontFaceWinding::Clockwise, false),
        (
            Handedness::LeftHanded,
            FrontFaceWinding::CounterClockwise,
            true,
        ),
    ] {
        for x_scale in [1.0, -1.0] {
            let mut scene = tetrahedron();
            scene.space.handedness = Some(handedness);
            scene.space.front_face_winding = Some(winding);
            scene.nodes[0].transform = AuthoredTransform::Trs {
                translation: Vec3::ZERO,
                rotation: Default::default(),
                scale: Vec3::new(x_scale, 1.0, 1.0),
            };
            if authored_reverse {
                for face in scene.meshes[0].primitives[0]
                    .indices
                    .as_mut()
                    .unwrap()
                    .as_chunks_mut::<3>()
                    .0
                    .iter_mut()
                {
                    face.swap(1, 2);
                }
            }
            let mesh = extract_closed_solid_from_scene(
                &scene,
                None,
                None,
                &mut ModelLedger::new(&ModelBudget::default()),
            )
            .unwrap();
            let volume = mesh.validate_closed_manifold().unwrap().signed_volume;
            assert!((volume - 1.0 / 6.0).abs() < 1e-12);

            let model = build(scene, &external_recipe(false, 1), &ModelBudget::default()).unwrap();
            let scene = &model.scene;
            let worlds = scene.compute_world_transforms();
            let placement = scene.placements(&worlds).next().unwrap();
            let primitive = &scene[placement.mesh].primitives[0];
            let mut volume = 0.0;
            for face in 0..primitive.face_count() {
                let [a, b, c] = primitive.triangle_corners(face).unwrap().map(|corner| {
                    let point = primitive.positions.get_f64(primitive.vertex_index(corner));
                    placement.transform.transform_point3_f64(point)
                });
                volume += dot(a, cross(b, c)) / 6.0;
            }
            // A glTF renderer toggles front-face winding when the node is mirrored.
            volume *= placement.transform.determinant3x3_f64().signum();
            assert!((volume - 1.0 / 6.0).abs() < 1e-12);
        }
    }
}

#[test]
fn part_corrects_clockwise_strip_winding_and_remaps_corner_attributes() {
    let mut primitive = Primitive::new(
        TopologyKind::TriangleStrip,
        vec![
            [0.0_f32, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
        ]
        .into(),
    );
    primitive.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Corner,
        TexcoordValues::Vec3(vec![
            [0.0, 0.25, 1.0],
            [0.0, 0.75, 2.0],
            [1.0, 0.25, 3.0],
            [1.0, 0.75, 4.0],
        ]),
    ));
    primitive.smoothing_groups = Some(vec![3, 9]);
    let mut scene = scene_with_primitive(primitive);
    scene.space.front_face_winding = Some(FrontFaceWinding::Clockwise);
    scene.space.uv_origin = Some(UvOrigin::BottomLeft);
    let model = build(scene, &external_recipe(false, 1), &ModelBudget::default()).unwrap();
    let primitive = &model.scene.meshes[0].primitives[0];
    assert_eq!(primitive.topology, TopologyKind::Triangles);
    assert_eq!(
        primitive.indices.as_deref(),
        Some([0, 2, 1, 2, 3, 1].as_slice())
    );
    assert_eq!(
        primitive.smoothing_groups.as_deref(),
        Some([3, 9].as_slice())
    );
    let TexcoordValues::Vec3(rows) = &primitive.texcoords[0].values else {
        panic!("expected vec3 UVs")
    };
    assert_eq!(
        rows,
        &[
            [0.0, 0.75, 1.0],
            [1.0, 0.75, 3.0],
            [0.0, 0.25, 2.0],
            [1.0, 0.75, 3.0],
            [1.0, 0.25, 4.0],
            [0.0, 0.25, 2.0],
        ]
    );
}

#[test]
fn part_and_solid_preserve_texture_sampling_when_rebasing_uvs() {
    for origin in [None, Some(UvOrigin::TopLeft), Some(UvOrigin::BottomLeft)] {
        for pivot in [Vec2::ZERO, Vec2::new(0.3, 0.7)] {
            let mut source = tetrahedron();
            source.space.uv_origin = origin;
            let image = source.add_image(Image::new(ImageData::Pixels {
                width: 1,
                height: 1,
                format: baozi_core::PixelFormat::Rgba8,
                bytes: [255; 4].into(),
            }));
            let texture = source.add_texture(Texture::new(image));
            let mut material = Material::default();
            let mut binding = TextureBinding::new(TextureRole::BaseColor, texture);
            binding.transform = TextureTransform {
                offset: Vec2::new(0.2, -0.4),
                rotation: 0.37,
                scale: Vec2::new(1.75, 0.5),
                pivot,
            };
            let authored_transform = binding.transform;
            material.bindings.push(binding);
            let material = source.add_material(material);
            let primitive = &mut source.meshes[0].primitives[0];
            primitive.material = Some(material);
            let authored_uv = [0.125, 0.25];
            primitive.texcoords.push(TexcoordChannel::new(
                AttributeDomain::Vertex,
                TexcoordValues::Vec2(vec![authored_uv; 4]),
            ));
            for solid in [false, true] {
                let model = build(
                    source.clone(),
                    &external_recipe(solid, 1),
                    &ModelBudget::default(),
                )
                .unwrap();
                assert_eq!(model.scene.space.uv_origin, Some(UvOrigin::TopLeft));
                let primitive = &model.scene.meshes[0].primitives[0];
                let transform = model.scene[primitive.material.unwrap()].bindings[0].transform;
                let TexcoordValues::Vec2(rows) = &primitive.texcoords[0].values else {
                    panic!("expected vec2 UVs")
                };
                let [u, v] = authored_transform.apply(authored_uv.into()).to_array();
                let (expected_uv, expected_sample) = if origin == Some(UvOrigin::BottomLeft) {
                    ([0.125, 0.75], [u, 1.0 - v])
                } else {
                    (authored_uv, [u, v])
                };
                assert!(!rows.is_empty());
                for &uv in rows {
                    assert_eq!(uv, expected_uv);
                    for (actual, expected) in transform
                        .apply(uv.into())
                        .to_array()
                        .into_iter()
                        .zip(expected_sample)
                    {
                        assert!((actual - expected).abs() < 1e-6);
                    }
                }
            }
        }
    }
}

#[test]
fn each_part_placement_bills_owned_payloads_and_shares_image_bytes() {
    let make_scene = |image_size, metadata_size, keys: usize| {
        let mut scene = tetrahedron();
        let image = scene.add_image(Image::new(ImageData::Encoded {
            bytes: vec![255; image_size].into(),
            media_type: Some("image/png".into()),
            uri: None,
        }));
        let texture = scene.add_texture(Texture::new(image));
        let mut material = Material::default();
        material
            .bindings
            .push(TextureBinding::new(TextureRole::BaseColor, texture));
        let material = scene.add_material(material);
        let primitive = &mut scene.meshes[0].primitives[0];
        primitive.material = Some(material);
        primitive.texcoords.push(TexcoordChannel::new(
            AttributeDomain::Vertex,
            TexcoordValues::Vec2(vec![[0.0; 2]; primitive.positions.len()]),
        ));
        scene.nodes[0].metadata.insert(
            "payload".into(),
            MetadataValue::Array(vec![MetadataValue::Bytes(vec![0; metadata_size])]),
        );
        scene.animations.push(AnimationClip::new(
            keys as f64,
            vec![AnimationChannel::new(
                AnimationTarget::NodeTranslation(scene.roots[0]),
                AnimationInterpolation::Linear,
                (0..keys).map(|key| key as f64).collect(),
                AnimationValues::Vec3(vec![[0.0; 3]; keys]),
            )],
        ));
        scene
    };
    let once = external_recipe(false, 1);
    let twice = external_recipe(false, 2);
    let budget = ModelBudget::default();
    let placement_cost = |scene: Scene| {
        let one = build(scene.clone(), &once, &budget).unwrap();
        let two = build(scene, &twice, &budget).unwrap();
        let delta = two.stats.usage.memory_bytes - one.stats.usage.memory_bytes;
        let bytes = |image: &Image| image.data.clone().into_bytes().unwrap();
        assert!(bytes(&two.scene.images[0]).ptr_eq(&bytes(&two.scene.images[1])));
        (delta, two.stats.usage.memory_bytes)
    };
    let (base, _) = placement_cost(make_scene(1, 0, 1));
    const PAYLOAD_SIZE: usize = 8192;
    const KEYS: usize = 512;
    let (image_only, _) = placement_cost(make_scene(PAYLOAD_SIZE, 0, 1));
    assert_eq!(image_only, base);
    let (owned, total) = placement_cost(make_scene(PAYLOAD_SIZE, PAYLOAD_SIZE, KEYS));
    assert_eq!(
        owned,
        base + PAYLOAD_SIZE + (KEYS - 1) * (size_of::<f64>() + size_of::<[f32; 3]>())
    );

    let budget = ModelBudget {
        max_memory_bytes: total - PAYLOAD_SIZE / 2,
        ..budget
    };
    let scene = make_scene(PAYLOAD_SIZE, PAYLOAD_SIZE, KEYS);
    build(scene.clone(), &once, &budget).unwrap();
    let err = build(scene, &twice, &budget).unwrap_err();
    assert_eq!(err.kind, ModelErrorKind::BudgetExceeded);
    assert!(err.message.contains("memory bytes"));
}
