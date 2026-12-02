use baozi_core::vrm::{
    VrmAvatar, VrmData, VrmExpression, VrmExpressions, VrmMaterialColorBind, VrmMaterialColorKind,
    VrmMeta, VrmSpecVersion, VrmTextureTransformBind,
};
use baozi_core::*;
use baozi_postprocess::*;

use super::{animate_visibility, scene_with};

fn triangle() -> Primitive {
    {
        let mut primitive = Primitive::new(
            TopologyKind::Triangles,
            Positions::F32(vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]),
        );
        primitive.texcoords = vec![TexcoordChannel {
            name: Some("TEXCOORD_0".into()),
            domain: AttributeDomain::Corner,
            values: TexcoordValues::Vec3(vec![[0.0, 0.0, 0.1], [1.0, 0.0, 0.2], [0.0, 1.0, 0.3]]),
        }];
        primitive.material = Some(MaterialId(0));
        primitive
    }
}

fn binding(transform: TextureTransform) -> TextureBinding {
    {
        let mut binding = TextureBinding::new(TextureRole::BaseColor, TextureId(0));
        binding.blend_op = TextureBlendOp::Replace;
        binding.transform = transform;
        binding.uv_set = 0;
        binding.swizzle = TextureChannelSwizzle::RGB;
        binding.color_interpretation = ColorInterpretation::SrgbColor;
        binding.strength = 1.0;
        binding
    }
}

fn tangent_binding(role: TextureRole, transform: TextureTransform) -> TextureBinding {
    {
        let mut binding = binding(transform);
        binding.role = role;
        binding.color_interpretation = ColorInterpretation::Data;
        binding
    }
}

fn authored_bitangents() -> TypedAttribute<[f32; 3]> {
    TypedAttribute {
        domain: AttributeDomain::Vertex,
        values: vec![[0.0, 1.0, 0.0]; 3],
    }
}

fn assert_tangents(primitive: &Primitive, uv_set: u32, expected: [f32; 4]) {
    let tangents = primitive.tangents.as_ref().unwrap();
    assert_eq!(tangents.basis, TangentBasis::MikkTSpace(uv_set));
    assert!(!tangents.values.is_empty());
    for tangent in &tangents.values {
        assert!(
            tangent
                .iter()
                .zip(expected)
                .all(|(actual, expected)| (actual - expected).abs() < 1e-6),
            "expected {expected:?}, got {tangent:?}"
        );
    }
}

fn image(name: &str) -> Image {
    {
        let mut image = Image::new(ImageData::External {
            uri: format!("{name}.png"),
            media_type: None,
        });
        image.name = Some(name.into());
        image.metadata = MetadataMap::new();
        image
    }
}

fn add_texture(scene: &mut Scene, name: &str) -> TextureId {
    let image_id = ImageId(scene.images.len() as u32);
    scene.images.push(image(name));
    let sampler = SamplerId(scene.samplers.len() as u32);
    scene.samplers.push({
        let mut sampler = Sampler::default();
        sampler.name = Some(name.into());
        sampler
    });
    let texture = TextureId(scene.textures.len() as u32);
    scene.textures.push({
        let mut texture = Texture::new(image_id);
        texture.sampler = Some(sampler);
        texture.name = Some(name.into());
        texture.metadata = MetadataMap::new();
        texture
    });
    texture
}

fn avatar_with_expression(expression: VrmExpression) -> VrmAvatar {
    let mut expressions = VrmExpressions::default();
    expressions.custom.insert("smile".into(), expression);
    let mut avatar = VrmAvatar::new("1.0");
    avatar.expressions = Some(expressions);
    avatar
}

#[test]
fn bakes_texture_transforms_with_node_visibility_animation() {
    let mut scene = scene_with(triangle());
    add_texture(&mut scene, "tile");
    let mut material = Material::default();
    material.bindings.push(binding(TextureTransform {
        offset: Vec2::new(2.0, 3.0),
        ..Default::default()
    }));
    scene.add_material(material);
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, MeshId(0)).unwrap();
    animate_visibility(&mut scene, node);
    scene.validate().unwrap();
    let animations = scene.animations.clone();
    let mut material_driven = scene.clone();
    material_driven.animations[0].channels[0] = AnimationChannel::new(
        AnimationTarget::Pointer(
            "/materials/0/pbrMetallicRoughness/baseColorTexture/extensions/KHR_texture_transform/offset".into(),
        ),
        AnimationInterpolation::Step,
        vec![0.0, 1.0],
        AnimationValues::Vec2(vec![[2.0, 3.0], [3.0, 3.0]]),
    );

    let diagnostics = Pipeline::new()
        .with(BakeTextureTransforms)
        .run(&mut scene)
        .unwrap();

    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let draw = &scene.meshes[0].primitives[0];
    let baked = &scene[draw.material.unwrap()].bindings[0];
    assert_eq!(baked.transform, TextureTransform::IDENTITY);
    assert_eq!(
        draw.texcoords[baked.uv_set as usize].values,
        TexcoordValues::Vec3(vec![[2.0, 3.0, 0.1], [3.0, 3.0, 0.2], [2.0, 4.0, 0.3]])
    );
    assert_eq!(scene.animations, animations);
    scene.validate().unwrap();

    let before = material_driven.clone();
    let diagnostics = Pipeline::new()
        .with(BakeTextureTransforms)
        .run(&mut material_driven)
        .unwrap();
    assert_eq!(material_driven, before);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].pass, "bake_texture_transforms");
}

#[test]
fn bakes_distinct_transforms_once_across_base_and_variant_materials() {
    let mut primitive = triangle();
    primitive.material_variants = vec![(MaterialVariantId(0), MaterialId(1))];
    let original_uvs = primitive.texcoords[0].clone();
    let mut scene = scene_with(primitive);
    add_texture(&mut scene, "tile");
    scene.material_variants.push(MaterialVariant::default());
    let rotation = binding(TextureTransform {
        offset: Vec2::new(1.0, 2.0),
        rotation: std::f32::consts::FRAC_PI_2,
        scale: Vec2::new(2.0, 3.0),
        pivot: Vec2::new(0.5, 0.5),
    });
    let offset = binding(TextureTransform {
        offset: Vec2::new(2.0, 3.0),
        ..Default::default()
    });
    scene.materials = vec![
        {
            let mut material = Material::default();
            material.bindings = vec![rotation, offset];
            material
        },
        {
            let mut material = Material::default();
            material.bindings = vec![binding(TextureTransform::IDENTITY), rotation];
            material
        },
    ];

    Pipeline::new()
        .with(BakeTextureTransforms)
        .run(&mut scene)
        .unwrap();

    let primitive = &scene.meshes[0].primitives[0];
    let base = &scene[primitive.material.unwrap()];
    let variant = &scene[primitive.material_variants[0].1];
    assert_eq!(scene.materials.len(), 2);
    assert_eq!(primitive.texcoords.len(), 3);
    assert_eq!(primitive.texcoords[0], original_uvs);
    assert_eq!(base.bindings[0].uv_set, variant.bindings[1].uv_set);
    assert_ne!(base.bindings[0].uv_set, base.bindings[1].uv_set);
    assert_eq!(variant.bindings[0].uv_set, 0);
    for binding in base.bindings.iter().chain(&variant.bindings) {
        assert_eq!(binding.transform, TextureTransform::IDENTITY);
    }
    let channel = &primitive.texcoords[base.bindings[0].uv_set as usize];
    assert_eq!(channel.domain, AttributeDomain::Corner);
    let TexcoordValues::Vec3(values) = &channel.values else {
        panic!("3D UVs narrowed")
    };
    for (baked, expected) in values
        .iter()
        .zip([[3.0, 1.5, 0.1], [3.0, 3.5, 0.2], [0.0, 1.5, 0.3]])
    {
        assert!(
            baked
                .iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 1e-6),
            "{baked:?}"
        );
    }
    assert_eq!(
        primitive.texcoords[base.bindings[1].uv_set as usize].values,
        TexcoordValues::Vec3(vec![[2.0, 3.0, 0.1], [3.0, 3.0, 0.2], [2.0, 4.0, 0.3]])
    );
    let baked = scene.clone();
    Pipeline::new()
        .with(BakeTextureTransforms)
        .run(&mut scene)
        .unwrap();
    assert_eq!(scene, baked);
}

#[test]
fn shared_material_is_specialized_only_for_distinct_primitive_layouts() {
    let mut primitive = triangle();
    primitive.texcoords.push(TexcoordChannel {
        name: Some("TEXCOORD_1".into()),
        ..primitive.texcoords[0].clone()
    });
    let mut scene = scene_with(primitive.clone());
    let mut with_variant = primitive;
    with_variant.material_variants = vec![(MaterialVariantId(0), MaterialId(1))];
    scene.meshes[0]
        .primitives
        .extend([with_variant.clone(), with_variant]);
    let mut missing_uv = triangle();
    missing_uv.texcoords.clear();
    scene.meshes[0].primitives.push(missing_uv);
    add_texture(&mut scene, "tile");
    scene.material_variants.push(MaterialVariant::default());
    let transform = TextureTransform {
        offset: Vec2::new(0.25, 0.5),
        ..Default::default()
    };
    let binding_on_uv1 = |transform| {
        let mut binding = binding(transform);
        binding.uv_set = 1;
        binding
    };
    scene.materials = vec![
        {
            let mut material = Material::default();
            material.bindings.push(binding_on_uv1(transform));
            material
        },
        {
            let mut material = Material::default();
            material
                .bindings
                .push(binding_on_uv1(TextureTransform::IDENTITY));
            material
        },
    ];

    let diagnostics = Pipeline::new()
        .with(BakeTextureTransforms)
        .run(&mut scene)
        .unwrap();

    let [simple, variant, reused, missing] = scene.meshes[0].primitives.as_slice() else {
        panic!()
    };
    assert_eq!(scene.materials.len(), 4);
    assert_eq!(simple.texcoords.len(), 2);
    assert_eq!(scene[simple.material.unwrap()].bindings[0].uv_set, 1);
    assert_eq!(variant.texcoords.len(), 3);
    assert_eq!(scene[variant.material.unwrap()].bindings[0].uv_set, 2);
    assert_eq!(variant.material, reused.material);
    assert_eq!(missing.material, Some(MaterialId(0)));
    assert_eq!(scene[MaterialId(0)].bindings[0].transform, transform);
    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("UV set 1"))
    );
}

#[test]
fn uv_baking_keeps_vrm_expression_targets_on_their_authored_material() {
    let mut primitive = triangle();
    primitive.material_variants = vec![(MaterialVariantId(0), MaterialId(1))];
    let mut scene = scene_with(primitive);
    add_texture(&mut scene, "tile");
    scene.material_variants.push(MaterialVariant::default());
    let authored = binding(TextureTransform {
        offset: Vec2::new(0.25, 0.5),
        ..Default::default()
    });
    let mut material = Material::default();
    material.bindings.push(authored);
    material.source_index = Some(9);
    scene.materials = vec![material.clone(), material];
    let mut expression = VrmExpression::default();
    expression
        .texture_transform_binds
        .push(VrmTextureTransformBind::new(
            MaterialId(0),
            [1.0; 2],
            [0.25, 0.0],
        ));
    let mut vrm = VrmData::new(VrmSpecVersion::V1);
    vrm.avatar = Some(avatar_with_expression(expression));
    scene.vrm = Some(Box::new(vrm.clone()));

    let diagnostics = Pipeline::new()
        .with(BakeTextureTransforms)
        .run(&mut scene)
        .unwrap();

    let primitive = &scene.meshes[0].primitives[0];
    assert_eq!(scene.vrm.as_deref(), Some(&vrm));
    assert_eq!(primitive.material, Some(MaterialId(0)));
    assert_eq!(scene[MaterialId(0)].bindings, [authored]);
    assert_eq!(scene[MaterialId(0)].source_index, Some(9));
    let baked = &scene[primitive.material_variants[0].1].bindings[0];
    assert_eq!(baked.transform, TextureTransform::IDENTITY);
    assert_eq!(baked.uv_set, 1);
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic
            .message
            .contains("retained an animated material's texture transform")
    }));
}

#[test]
fn material_compaction_remaps_variants_resources_and_vrm_targets() {
    let mut scene = scene_with(triangle());
    let used_texture = {
        add_texture(&mut scene, "unused");
        add_texture(&mut scene, "used")
    };
    let mut modifiable = Material::default();
    modifiable.bindings.push({
        let mut binding = binding(TextureTransform::IDENTITY);
        binding.texture = used_texture;
        binding
    });
    modifiable.emissive = [-0.0; 3];
    modifiable.metadata = MetadataMap::from([("signedZero".into(), MetadataValue::Float(-0.0))]);
    modifiable.source_index = Some(1);
    let mut equivalent = modifiable.clone();
    equivalent.emissive = [0.0; 3];
    equivalent.metadata = MetadataMap::from([("signedZero".into(), MetadataValue::Float(0.0))]);
    equivalent.source_index = Some(2);
    let mut third = equivalent.clone();
    third.source_index = Some(3);
    scene.materials = vec![Material::default(), modifiable, equivalent, third];
    let primitive = &mut scene.meshes[0].primitives[0];
    primitive.material = Some(MaterialId(1));
    primitive.material_variants = vec![(MaterialVariantId(0), MaterialId(2))];
    scene.material_variants.push(MaterialVariant::default());
    let thumbnail = scene.add_image(image("thumbnail"));
    let mut expression = VrmExpression::default();
    expression
        .material_color_binds
        .push(VrmMaterialColorBind::new(
            MaterialId(3),
            VrmMaterialColorKind::Color,
            [0.5, 0.25, 1.0, 1.0],
        ));
    expression
        .texture_transform_binds
        .push(VrmTextureTransformBind::new(
            MaterialId(3),
            [2.0; 2],
            [0.25, 0.0],
        ));
    let mut avatar = avatar_with_expression(expression);
    let mut meta = VrmMeta::default();
    meta.thumbnail_image = Some(thumbnail);
    avatar.meta = Some(meta);
    let mut vrm = VrmData::new(VrmSpecVersion::V1);
    vrm.avatar = Some(avatar);
    scene.vrm = Some(Box::new(vrm));

    Pipeline::new()
        .with(RemoveRedundantMaterials::default())
        .run(&mut scene)
        .unwrap();

    assert_eq!(
        scene.materials.len(),
        2,
        "expression target keeps its own material ID"
    );
    let primitive = &scene.meshes[0].primitives[0];
    assert_eq!(primitive.material, Some(MaterialId(0)));
    assert_eq!(
        primitive.material_variants,
        [(MaterialVariantId(0), MaterialId(0))]
    );
    assert!(
        scene
            .materials
            .iter()
            .all(|material| material.bindings[0].texture == TextureId(0))
    );
    assert_eq!(scene.textures.len(), 1);
    assert_eq!(scene.textures[0].image, ImageId(0));
    assert_eq!(scene.textures[0].sampler, Some(SamplerId(0)));
    assert_eq!(scene.images.len(), 2);
    assert_eq!(scene.images[0].name.as_deref(), Some("used"));
    assert_eq!(scene.images[1].name.as_deref(), Some("thumbnail"));
    assert_eq!(scene.samplers[0].name.as_deref(), Some("used"));
    assert_eq!(scene[MaterialId(0)].source_index, None);
    assert_eq!(scene[MaterialId(1)].source_index, Some(3));
    let avatar = scene.vrm.as_ref().unwrap().avatar.as_ref().unwrap();
    let expression = &avatar.expressions.as_ref().unwrap().custom["smile"];
    assert_eq!(expression.material_color_binds[0].material, MaterialId(1));
    assert_eq!(
        expression.texture_transform_binds[0].material,
        MaterialId(1)
    );
    assert_eq!(
        avatar.meta.as_ref().unwrap().thumbnail_image,
        Some(ImageId(1))
    );
}

#[test]
fn deduplication_can_keep_unreferenced_materials_and_resources() {
    let mut scene = Scene::default();
    add_texture(&mut scene, "unused");
    let mut clearcoat = Material::default();
    clearcoat.clearcoat = Some(ClearcoatFactors::default());
    let mut named = Material::default();
    named.name = Some("named".into());
    let mut dispersed = Material::default();
    dispersed.dispersion = Some(0.1);
    let mut diffuse_tx = Material::default();
    diffuse_tx.diffuse_transmission = Some(baozi_core::DiffuseTransmissionFactors::new(
        0.5,
        [1.0, 0.5, 0.25],
    ));
    scene.materials = vec![
        Material::default(),
        Material::default(),
        clearcoat,
        named,
        dispersed,
        diffuse_tx,
    ];
    Pipeline::new()
        .with(RemoveRedundantMaterials::default().with_prune_unused(false))
        .run(&mut scene)
        .unwrap();
    assert_eq!(scene.materials.len(), 5);
    assert_eq!(
        (
            scene.textures.len(),
            scene.samplers.len(),
            scene.images.len()
        ),
        (1, 1, 1)
    );
}

#[test]
fn tangents_use_the_baked_normal_uv_when_color_keeps_the_original_set() {
    let mut primitive = triangle();
    primitive.normals = Some(TypedAttribute {
        domain: AttributeDomain::Vertex,
        values: vec![[0.0, 0.0, 1.0]; 3],
    });
    let mut scene = scene_with(primitive);
    add_texture(&mut scene, "tile");
    let normal = tangent_binding(
        TextureRole::Normal,
        TextureTransform {
            rotation: std::f32::consts::FRAC_PI_2,
            ..Default::default()
        },
    );
    let mut material = Material::default();
    material.bindings = vec![binding(TextureTransform::IDENTITY), normal];
    scene.materials.push(material);

    let mut manual = scene.clone();
    Pipeline::new()
        .with(BakeTextureTransforms)
        .with(GenerateBakedTextureTangents)
        .run(&mut manual)
        .unwrap();
    Pipeline::from_flags(
        PostProcessFlags::BAKE_TEXTURE_TRANSFORMS | PostProcessFlags::GENERATE_TANGENTS,
    )
    .run(&mut scene)
    .unwrap();
    assert_eq!(manual, scene);

    let primitive = &scene.meshes[0].primitives[0];
    assert_eq!(scene.materials[0].bindings[1].uv_set, 1);
    assert_tangents(primitive, 1, [0.0, -1.0, 0.0, -1.0]);

    scene.materials[0].bindings[1] = normal;
    let authored_frame = primitive.tangents.clone();
    let diagnostics = Pipeline::new()
        .with(BakeTextureTransforms)
        .run(&mut scene)
        .unwrap();
    assert_eq!(scene.materials[0].bindings[1], normal);
    assert_eq!(scene.meshes[0].primitives[0].tangents, authored_frame);
    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("tangent-space sampling"))
    );
}

#[test]
fn max_quality_retains_normal_transform_when_untextured_anisotropy_conflicts() {
    let rotated = TextureTransform {
        rotation: std::f32::consts::FRAC_PI_2,
        ..Default::default()
    };
    let mirrored = TextureTransform {
        scale: Vec2::new(-1.0, 1.0),
        ..Default::default()
    };
    for (transform, uv_set, bitangents_only, same_material) in [
        (rotated, 0, false, false),
        (mirrored, 1, false, false),
        (mirrored, 1, true, false),
        (rotated, 1, false, true),
    ] {
        let mut primitive = {
            let mut primitive = triangle();
            primitive.material_variants = vec![(MaterialVariantId(0), MaterialId(1))];
            primitive.bitangents = bitangents_only.then(authored_bitangents);
            primitive
        };
        if uv_set == 1 {
            primitive.texcoords.push(TexcoordChannel {
                name: Some("TEXCOORD_1".into()),
                domain: AttributeDomain::Corner,
                values: TexcoordValues::Vec2(vec![[0.0, 0.0], [0.0, 1.0], [1.0, 0.0]]),
            });
        }
        let original_uvs = primitive.texcoords.clone();
        let mut scene = scene_with(primitive);
        add_texture(&mut scene, "normal");
        scene.material_variants.push(MaterialVariant::default());
        let normal = {
            let mut binding = tangent_binding(TextureRole::Normal, transform);
            binding.uv_set = uv_set;
            binding
        };
        let anisotropy = AnisotropyFactors {
            strength: 0.5,
            rotation: 0.25,
        };
        scene.materials = vec![
            {
                let mut material = Material::default();
                material.bindings.push(normal);
                material.anisotropy = same_material.then_some(anisotropy);
                material
            },
            {
                let mut material = Material::default();
                material.anisotropy = (!same_material).then_some(anisotropy);
                material
            },
        ];

        let diagnostics = Pipeline::max_quality().run(&mut scene).unwrap();

        let primitive = &scene.meshes[0].primitives[0];
        assert_eq!(scene[primitive.material.unwrap()].bindings, [normal]);
        assert_eq!(primitive.texcoords.len(), original_uvs.len());
        for (channel, original) in primitive.texcoords.iter().zip(original_uvs) {
            assert_eq!(channel.values, original.values);
        }
        let expected = if uv_set == 0 {
            [1.0, 0.0, 0.0, -1.0]
        } else {
            [0.0, 1.0, 0.0, 1.0]
        };
        assert_tangents(primitive, uv_set, expected);
        assert!(primitive.bitangents.is_none());
        let expected_diagnostic = if bitangents_only {
            "preserve tangent-space sampling"
        } else {
            "conflicting tangent-space UV"
        };
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic.pass == "bake_texture_transforms"
                && diagnostic.message.contains(expected_diagnostic)
        }));
    }
}

#[test]
fn max_quality_only_bakes_a_shared_tangent_space_transform_across_variants() {
    let rotated = TextureTransform {
        rotation: std::f32::consts::FRAC_PI_2,
        ..Default::default()
    };
    let mirrored = TextureTransform {
        scale: Vec2::new(-1.0, 1.0),
        ..Default::default()
    };
    let shifted = TextureTransform {
        offset: Vec2::new(0.25, 0.5),
        ..rotated
    };
    for (variant_transform, conflicts) in [(mirrored, true), (shifted, true), (rotated, false)] {
        let mut primitive = triangle();
        primitive.material_variants = vec![(MaterialVariantId(0), MaterialId(1))];
        let mut scene = scene_with(primitive);
        add_texture(&mut scene, "normal");
        scene.material_variants.push(MaterialVariant::default());
        let normal = tangent_binding(TextureRole::Normal, rotated);
        let clearcoat = tangent_binding(TextureRole::ClearcoatNormal, variant_transform);
        let anisotropy = tangent_binding(TextureRole::Anisotropy, variant_transform);
        scene.materials = vec![
            {
                let mut material = Material::default();
                material.bindings = vec![normal, binding(TextureTransform::IDENTITY)];
                material
            },
            {
                let mut material = Material::default();
                material.bindings = vec![clearcoat, anisotropy];
                material.clearcoat = Some(ClearcoatFactors {
                    factor: 1.0,
                    roughness: 0.2,
                });
                material.anisotropy = Some(AnisotropyFactors {
                    strength: 0.5,
                    rotation: 0.25,
                });
                material
            },
        ];

        let diagnostics = Pipeline::max_quality().run(&mut scene).unwrap();

        let primitive = &scene.meshes[0].primitives[0];
        let base = &scene[primitive.material.unwrap()].bindings;
        let variant = &scene[primitive.material_variants[0].1].bindings;
        if conflicts {
            assert_eq!(base[0], normal);
            assert_eq!(variant, &[clearcoat, anisotropy]);
            assert_eq!(primitive.texcoords.len(), 1);
            assert_tangents(primitive, 0, [1.0, 0.0, 0.0, -1.0]);
        } else {
            assert_eq!(primitive.texcoords.len(), 2);
            for binding in std::iter::once(&base[0]).chain(variant) {
                assert_eq!(binding.uv_set, 1);
                assert_eq!(binding.transform, TextureTransform::IDENTITY);
            }
            assert_tangents(primitive, 1, [0.0, -1.0, 0.0, -1.0]);
        }
        assert_eq!(base[1].uv_set, 0);
        assert_eq!(
            diagnostics.iter().any(|diagnostic| {
                diagnostic.pass == "bake_texture_transforms"
                    && diagnostic.message.contains("conflicting tangent-space UV")
            }),
            conflicts
        );
    }
}

#[test]
fn max_quality_bakes_color_without_changing_the_default_tangent_uv() {
    let rotated = TextureTransform {
        rotation: std::f32::consts::FRAC_PI_2,
        ..Default::default()
    };
    let collapsed = TextureTransform {
        scale: Vec2::new(0.0, 1.0),
        ..Default::default()
    };
    let shift = 16_777_216.0;
    let shifted = TextureTransform {
        offset: Vec2::new(shift, 0.0),
        ..Default::default()
    };
    let rotated_uvs = [[0.0, 0.0, 0.1], [0.0, 1.0, 0.2], [-1.0, 0.0, 0.3]];
    let collapsed_uvs = [[0.0, 0.0, 0.1], [0.0, 0.0, 0.2], [0.0, 1.0, 0.3]];
    let shifted_uvs = [[shift, 0.0, 0.1], [shift, 0.0, 0.2], [shift, 1.0, 0.3]];
    for (transform, expected_uvs, bitangents_only) in [
        (rotated, rotated_uvs, false),
        (collapsed, collapsed_uvs, false),
        (shifted, shifted_uvs, false),
        (rotated, rotated_uvs, true),
        (collapsed, collapsed_uvs, true),
    ] {
        let primitive = {
            let mut primitive = triangle();
            primitive.bitangents = bitangents_only.then(authored_bitangents);
            primitive
        };
        let original_uvs = primitive.texcoords[0].values.clone();
        let mut scene = scene_with(primitive);
        add_texture(&mut scene, "color");
        let mut material = Material::default();
        material.bindings.push(binding(transform));
        scene.materials.push(material);

        let diagnostics = Pipeline::max_quality().run(&mut scene).unwrap();

        let primitive = &scene.meshes[0].primitives[0];
        let color = &scene[primitive.material.unwrap()].bindings[0];
        assert_eq!(color.uv_set, 1);
        assert_eq!(color.transform, TextureTransform::IDENTITY);
        assert_eq!(primitive.texcoords.len(), 2);
        assert_eq!(primitive.texcoords[0].values, original_uvs);
        let TexcoordValues::Vec3(baked_uvs) = &primitive.texcoords[1].values else {
            panic!("3D UVs narrowed");
        };
        for (actual, expected) in baked_uvs.iter().zip(expected_uvs) {
            assert!(
                actual
                    .iter()
                    .zip(expected)
                    .all(|(actual, expected)| (actual - expected).abs() < 1e-6)
            );
        }
        assert_tangents(primitive, 0, [1.0, 0.0, 0.0, -1.0]);
        assert!(primitive.bitangents.is_none());
        assert!(
            diagnostics
                .iter()
                .all(|diagnostic| diagnostic.pass != "generate_tangents")
        );
    }
}

#[test]
fn max_quality_deduplicates_baked_materials_before_merging_draws() {
    let first = triangle();
    let mut second = first.clone();
    second.material = Some(MaterialId(1));
    let Positions::F32(positions) = &mut second.positions else {
        panic!()
    };
    for position in positions {
        position[0] += 2.0;
    }
    let mut scene = scene_with(first);
    scene.meshes[0].primitives.push(second);
    add_texture(&mut scene, "tile");
    let mut material = Material::default();
    material.bindings.push(binding(TextureTransform {
        offset: Vec2::new(0.5, 0.5),
        ..Default::default()
    }));
    scene.materials = vec![material.clone(), material];

    Pipeline::max_quality().run(&mut scene).unwrap();

    assert_eq!(scene.materials.len(), 1);
    assert_eq!(
        scene.materials[0].bindings[0].transform,
        TextureTransform::IDENTITY
    );
    let [primitive] = scene.meshes[0].primitives.as_slice() else {
        panic!("expected one merged draw")
    };
    assert_eq!(primitive.face_count(), 2);
    let bounds = primitive.bounds.unwrap();
    assert_eq!(bounds.min, Vec3::ZERO);
    assert_eq!(bounds.max, Vec3::new(3.0, 1.0, 0.0));
}
