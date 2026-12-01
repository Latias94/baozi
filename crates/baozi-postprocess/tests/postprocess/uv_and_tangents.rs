use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    AttributeDomain, ColorInterpretation, Image, ImageData, ImageId, Material, MaterialId,
    Positions, Primitive, Scene, SceneSpace, TangentAttribute, TangentBasis, TexcoordChannel,
    TexcoordValues, Texture, TextureBinding, TextureBlendOp, TextureChannelSwizzle, TextureId,
    TextureRole, TextureTransform, TopologyKind, TypedAttribute, UvOrigin, Vec2,
};
use baozi_postprocess::{ConvertSpace, FlipUVs, GenerateTangents, PassContext, PostProcessPass};

use super::scene_with;

#[test]
fn uv_origin_changes_warn_about_retained_texture_transform_animation_values() {
    let source = Scene {
        space: SceneSpace::GLTF,
        animations: vec![AnimationClip::new(
            1.0,
            vec![AnimationChannel::new(
                AnimationTarget::Pointer(
                    "/materials/0/normalTexture/extensions/KHR_texture_transform/rotation".into(),
                ),
                AnimationInterpolation::Linear,
                vec![0.0, 1.0],
                AnimationValues::Scalar(vec![0.0, 0.5]),
            )],
        )],
        ..Default::default()
    };
    let convert = ConvertSpace::new(SceneSpace {
        uv_origin: Some(UvOrigin::BottomLeft),
        ..source.space
    });
    for pass in [&convert as &dyn PostProcessPass, &FlipUVs] {
        let mut scene = source.clone();
        let mut context = PassContext::default();
        pass.run(&mut scene, &mut context).unwrap();
        assert_eq!(scene.space.uv_origin, Some(UvOrigin::BottomLeft));
        assert_eq!(scene.animations, source.animations);
        let diagnostics = context.into_diagnostics();
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].code, "space.uv_animation_pointer");
        assert!(
            diagnostics[0]
                .message
                .contains("texture transform animation pointer")
        );
    }
}

#[test]
fn mikk_tangents_inherit_signed_frames_across_degenerate_uv_edges() {
    let primitive = {
        let mut primitive = Primitive::new(
            TopologyKind::Triangles,
            Positions::F32(vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [1.0, 1.0, 0.0],
            ]),
        );
        primitive.indices = Some(vec![0, 1, 2, 2, 1, 3]);
        primitive.normals = Some(TypedAttribute {
            domain: AttributeDomain::Vertex,
            values: vec![[0.0, 0.0, 1.0]; 4],
        });
        primitive.texcoords = vec![TexcoordChannel {
            name: None,
            domain: AttributeDomain::Vertex,
            values: TexcoordValues::Vec2(vec![[0.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [-0.5, 0.5]]),
        }];
        primitive
    };
    let mut scene = scene_with(primitive);
    GenerateTangents::default()
        .run(&mut scene, &mut PassContext::default())
        .unwrap();

    let tangents = scene.meshes[0].primitives[0].tangents.as_ref().unwrap();
    assert_eq!(tangents.domain, AttributeDomain::Corner);
    assert_eq!(tangents.basis, TangentBasis::MikkTSpace(0));
    assert_eq!(tangents.values[..5], [[-1.0, 0.0, 0.0, 1.0]; 5]);
    let [x, y, z, sign] = tangents.values[5];
    assert!((x * x + y * y + z * z - 1.0).abs() < 1e-5);
    assert!(z.abs() < 1e-5);
    assert_eq!(sign, 1.0);
    scene.validate().unwrap();
}

#[test]
fn generating_tangents_discards_bitangents_only_when_a_new_frame_is_written() {
    let primitive = {
        let mut primitive = Primitive::new(
            TopologyKind::Triangles,
            Positions::F32(vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]),
        );
        primitive.normals = Some(TypedAttribute {
            domain: AttributeDomain::Vertex,
            values: vec![[0.0, 0.0, 1.0]; 3],
        });
        primitive.tangents = Some(TangentAttribute {
            domain: AttributeDomain::Vertex,
            values: vec![[0.0, 1.0, 0.0, -1.0]; 3],
            basis: TangentBasis::SignInW,
        });
        primitive.bitangents = Some(TypedAttribute {
            domain: AttributeDomain::Vertex,
            values: vec![[1.0, 0.0, 0.0]; 3],
        });
        primitive.texcoords = vec![TexcoordChannel {
            name: None,
            domain: AttributeDomain::Vertex,
            values: TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
        }];
        primitive
    };
    let mut without_uvs = primitive.clone();
    without_uvs.texcoords.clear();
    let mut bitangents_only = primitive.clone();
    bitangents_only.tangents = None;
    let mut scene = scene_with(primitive.clone());
    scene.meshes[0].primitives.push(without_uvs.clone());
    scene.meshes[0].primitives.push(bitangents_only);
    let mut ctx = PassContext::default();

    GenerateTangents::default()
        .run(&mut scene, &mut ctx)
        .unwrap();
    assert_eq!(scene.meshes[0].primitives[0], primitive);
    let result = &scene.meshes[0].primitives[2];
    assert!(result.tangents.is_some());
    assert!(result.bitangents.is_none());

    GenerateTangents::default()
        .with_overwrite(true)
        .run(&mut scene, &mut ctx)
        .unwrap();
    let result = &scene.meshes[0].primitives[0];
    assert_eq!(
        result.tangents,
        Some(TangentAttribute {
            domain: AttributeDomain::Corner,
            values: vec![[1.0, 0.0, 0.0, -1.0]; 3],
            basis: TangentBasis::MikkTSpace(0),
        })
    );
    assert!(result.bitangents.is_none());
    assert_eq!(scene.meshes[0].primitives[1], without_uvs);
}

#[test]
fn flip_uvs_changes_origin_without_mirroring_the_tangent_frame() {
    for (basis, authored_w) in [
        (TangentBasis::SignInW, [1.0, -1.0]),
        (TangentBasis::MikkTSpace(0), [1.0, -1.0]),
        (TangentBasis::Unknown, [0.25, -0.75]),
    ] {
        let primitive = {
            let mut primitive = Primitive::new(
                TopologyKind::Points,
                Positions::F32(vec![[0.0; 3], [1.0, 0.0, 0.0]]),
            );
            primitive.tangents = Some(TangentAttribute {
                domain: AttributeDomain::Vertex,
                values: authored_w.map(|w| [1.0, 0.0, 0.0, w]).to_vec(),
                basis,
            });
            primitive.bitangents = Some(TypedAttribute {
                domain: AttributeDomain::Vertex,
                values: vec![[0.0, 1.0, 0.0]; 2],
            });
            primitive
        };
        let mut scene = scene_with(primitive);
        scene.space = SceneSpace::OPENGL;
        FlipUVs
            .run(&mut scene, &mut PassContext::default())
            .unwrap();

        let result = &scene.meshes[0].primitives[0];
        assert_eq!(
            result.tangents,
            Some(TangentAttribute {
                domain: AttributeDomain::Vertex,
                values: authored_w.map(|w| [1.0, 0.0, 0.0, w]).to_vec(),
                basis,
            }),
            "{basis:?}"
        );
        assert_eq!(
            result.bitangents.as_ref().unwrap().values,
            [[0.0, 1.0, 0.0]; 2]
        );
        assert_eq!(scene.space.uv_origin, Some(UvOrigin::TopLeft));
    }
}

#[test]
fn image_up_tangent_generation_commutes_with_basis_and_uv_origin_conversion() {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        Positions::F32(vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ]),
    );
    primitive.indices = Some(vec![0, 1, 2, 0, 2, 3]);
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0, 0.0, 1.0]; 4],
    ));
    primitive.texcoords.push(TexcoordChannel {
        name: None,
        domain: AttributeDomain::Vertex,
        values: TexcoordValues::Vec2(vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]]),
    });
    let mut source = scene_with(primitive);
    source.space = SceneSpace::GLTF;
    let generate = GenerateTangents::default();
    let mut authored = source.clone();
    generate
        .run(&mut authored, &mut PassContext::default())
        .unwrap();
    assert_eq!(
        authored.meshes[0].primitives[0]
            .tangents
            .as_ref()
            .unwrap()
            .values,
        [[1.0, 0.0, 0.0, 1.0]; 6]
    );

    let mut generate_first = source.clone();
    generate_first.space.uv_origin = None;
    let mut flip_first = generate_first.clone();
    let mut ctx = PassContext::new();
    generate.run(&mut generate_first, &mut ctx).unwrap();
    assert_eq!(generate_first, authored);
    FlipUVs.run(&mut generate_first, &mut ctx).unwrap();
    FlipUVs.run(&mut flip_first, &mut ctx).unwrap();
    generate.run(&mut flip_first, &mut ctx).unwrap();
    assert_eq!(flip_first.space.uv_origin, Some(UvOrigin::BottomLeft));
    assert_eq!(flip_first, generate_first);

    for space in [
        SceneSpace::GLTF,
        SceneSpace::WGPU,
        SceneSpace::OPENGL,
        SceneSpace::BLENDER,
        SceneSpace::DIRECTX,
        SceneSpace::UNITY,
        SceneSpace::UNREAL,
    ] {
        let conversion = ConvertSpace::new(space);
        let mut context = PassContext::default();
        let mut generate_first = authored.clone();
        conversion.run(&mut generate_first, &mut context).unwrap();
        let mut convert_first = source.clone();
        conversion.run(&mut convert_first, &mut context).unwrap();
        generate.run(&mut convert_first, &mut context).unwrap();
        assert_eq!(
            generate_first.meshes[0].primitives[0].tangents,
            convert_first.meshes[0].primitives[0].tangents,
            "{space:?}"
        );
    }
}

#[test]
fn flip_uvs_reflects_every_channel_and_the_full_texture_transform() {
    let mut scene = scene_with({
        let mut primitive = Primitive::new(TopologyKind::Points, Positions::F32(vec![[0.0; 3]]));
        primitive.material = Some(MaterialId(0));
        primitive.texcoords = vec![
            TexcoordChannel {
                name: None,
                domain: AttributeDomain::Vertex,
                values: TexcoordValues::Vec2(vec![[0.125, 0.25]]),
            },
            TexcoordChannel {
                name: None,
                domain: AttributeDomain::Corner,
                values: TexcoordValues::Vec3(vec![[0.75, 1.25, 0.625]]),
            },
        ];
        primitive
    });
    scene.images.push({
        let mut image = Image::new(ImageData::External {
            uri: "base.png".into(),
            media_type: None,
        });
        image.name = None;
        image.metadata = Default::default();
        image
    });
    scene.textures.push({
        let mut texture = Texture::new(ImageId(0));
        texture.sampler = None;
        texture.name = None;
        texture.metadata = Default::default();
        texture
    });
    let anisotropy = baozi_core::AnisotropyFactors {
        strength: 0.5,
        rotation: 0.75,
    };
    scene.materials.push(Material {
        anisotropy: Some(anisotropy),
        bindings: vec![{
            let mut binding = TextureBinding::new(TextureRole::BaseColor, TextureId(0));
            binding.blend_op = TextureBlendOp::Multiply;
            binding.transform = TextureTransform {
                offset: Vec2::new(0.125, -0.375),
                rotation: 0.75,
                scale: Vec2::new(2.0, 0.5),
                pivot: Vec2::new(0.25, 0.125),
            };
            binding.uv_set = 0;
            binding.swizzle = TextureChannelSwizzle::RGBA;
            binding.color_interpretation = ColorInterpretation::SrgbColor;
            binding.strength = 1.0;
            binding
        }],
        ..Default::default()
    });

    FlipUVs
        .run(&mut scene, &mut PassContext::default())
        .unwrap();

    assert_eq!(scene.materials[0].anisotropy, Some(anisotropy));
    let channels = &scene.meshes[0].primitives[0].texcoords;
    assert_eq!(
        channels[0].values,
        TexcoordValues::Vec2(vec![[0.125, 0.75]])
    );
    assert_eq!(
        channels[1].values,
        TexcoordValues::Vec3(vec![[0.75, -0.25, 0.625]])
    );
    assert_eq!(
        scene.materials[0].bindings[0].transform,
        TextureTransform {
            offset: Vec2::new(0.125, 0.375),
            rotation: -0.75,
            scale: Vec2::new(2.0, 0.5),
            pivot: Vec2::new(0.25, 0.875),
        }
    );
    assert_eq!(
        scene.space,
        SceneSpace {
            uv_origin: Some(UvOrigin::BottomLeft),
            ..SceneSpace::GLTF
        }
    );
    scene.validate().unwrap();
    assert_eq!(FlipUVs.name(), "flip_uvs");
}
