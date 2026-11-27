use baozi_core::{
    AttributeDomain, ColorInterpretation, Image, ImageData, ImageId, Material, MaterialId,
    Positions, Primitive, SceneSpace, TangentAttribute, TangentBasis, TexcoordChannel,
    TexcoordValues, Texture, TextureBinding, TextureBlendOp, TextureChannelSwizzle, TextureId,
    TextureRole, TextureTransform, TopologyKind, TypedAttribute, UvOrigin, Vec2,
};
use baozi_postprocess::{FlipUVs, GenerateTangents, PassContext, PostProcessPass};

use super::scene_with;

#[test]
fn mikk_tangents_inherit_signed_frames_across_degenerate_uv_edges() {
    let primitive = Primitive {
        indices: Some(vec![0, 1, 2, 2, 1, 3]),
        normals: Some(TypedAttribute {
            domain: AttributeDomain::Vertex,
            values: vec![[0.0, 0.0, 1.0]; 4],
        }),
        texcoords: vec![TexcoordChannel {
            name: None,
            domain: AttributeDomain::Vertex,
            values: TexcoordValues::Vec2(vec![[0.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [-0.5, 0.5]]),
        }],
        ..Primitive::new(
            TopologyKind::Triangles,
            Positions::F32(vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [1.0, 1.0, 0.0],
            ]),
        )
    };
    let mut scene = scene_with(primitive);
    GenerateTangents::default()
        .run(&mut scene, &mut PassContext::default())
        .unwrap();

    let tangents = scene.meshes[0].primitives[0].tangents.as_ref().unwrap();
    assert_eq!(tangents.domain, AttributeDomain::Corner);
    assert_eq!(tangents.basis, TangentBasis::MikkTSpaceUv(0));
    assert_eq!(tangents.values[..5], [[-1.0, 0.0, 0.0, -1.0]; 5]);
    let [x, y, z, sign] = tangents.values[5];
    assert!((x * x + y * y + z * z - 1.0).abs() < 1e-5);
    assert!(z.abs() < 1e-5);
    assert_eq!(sign, 1.0);
    scene.validate().unwrap();
}

#[test]
fn generating_tangents_discards_bitangents_only_when_a_new_frame_is_written() {
    let primitive = Primitive {
        normals: Some(TypedAttribute {
            domain: AttributeDomain::Vertex,
            values: vec![[0.0, 0.0, 1.0]; 3],
        }),
        tangents: Some(TangentAttribute {
            domain: AttributeDomain::Vertex,
            values: vec![[0.0, 1.0, 0.0, -1.0]; 3],
            basis: TangentBasis::SignInW,
        }),
        bitangents: Some(TypedAttribute {
            domain: AttributeDomain::Vertex,
            values: vec![[1.0, 0.0, 0.0]; 3],
        }),
        texcoords: vec![TexcoordChannel {
            name: None,
            domain: AttributeDomain::Vertex,
            values: TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
        }],
        ..Primitive::new(
            TopologyKind::Triangles,
            Positions::F32(vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]),
        )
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

    GenerateTangents {
        overwrite: true,
        ..Default::default()
    }
    .run(&mut scene, &mut ctx)
    .unwrap();
    let result = &scene.meshes[0].primitives[0];
    assert_eq!(
        result.tangents,
        Some(TangentAttribute {
            domain: AttributeDomain::Corner,
            values: vec![[1.0, 0.0, 0.0, 1.0]; 3],
            basis: TangentBasis::MikkTSpaceUv(0),
        })
    );
    assert!(result.bitangents.is_none());
    assert_eq!(scene.meshes[0].primitives[1], without_uvs);
}

#[test]
fn flip_uvs_negates_signed_tangent_w_and_preserves_unknown_w() {
    for (basis, authored_w, reflected_w) in [
        (TangentBasis::SignInW, [1.0, -1.0], [-1.0, 1.0]),
        (TangentBasis::MikkTSpace, [1.0, -1.0], [-1.0, 1.0]),
        (TangentBasis::Unknown, [0.25, -0.75], [0.25, -0.75]),
    ] {
        let primitive = Primitive {
            tangents: Some(TangentAttribute {
                domain: AttributeDomain::Vertex,
                values: authored_w.map(|w| [1.0, 0.0, 0.0, w]).to_vec(),
                basis,
            }),
            bitangents: Some(TypedAttribute {
                domain: AttributeDomain::Vertex,
                values: vec![[0.0, 1.0, 0.0]; 2],
            }),
            ..Primitive::new(
                TopologyKind::Points,
                Positions::F32(vec![[0.0; 3], [1.0, 0.0, 0.0]]),
            )
        };
        let mut scene = scene_with(primitive);
        FlipUVs
            .run(&mut scene, &mut PassContext::default())
            .unwrap();

        let result = &scene.meshes[0].primitives[0];
        assert_eq!(
            result.tangents,
            Some(TangentAttribute {
                domain: AttributeDomain::Vertex,
                values: reflected_w.map(|w| [1.0, 0.0, 0.0, w]).to_vec(),
                basis,
            }),
            "{basis:?}"
        );
        assert_eq!(
            result.bitangents.as_ref().unwrap().values,
            [[0.0, -1.0, 0.0]; 2]
        );
    }
}

#[test]
fn flip_uvs_reflects_every_channel_and_the_full_texture_transform() {
    let mut scene = scene_with(Primitive {
        material: Some(MaterialId(0)),
        texcoords: vec![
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
        ],
        ..Primitive::new(TopologyKind::Points, Positions::F32(vec![[0.0; 3]]))
    });
    scene.images.push(Image {
        name: None,
        data: ImageData::External {
            uri: "base.png".into(),
            media_type: None,
        },
        metadata: Default::default(),
    });
    scene.textures.push(Texture {
        image: ImageId(0),
        sampler: None,
        name: None,
        metadata: Default::default(),
    });
    scene.materials.push(Material {
        bindings: vec![TextureBinding {
            texture: TextureId(0),
            role: TextureRole::BaseColor,
            blend_op: TextureBlendOp::Multiply,
            transform: TextureTransform {
                offset: Vec2::new(0.125, -0.375),
                rotation: 0.75,
                scale: Vec2::new(2.0, 0.5),
                pivot: Vec2::new(0.25, 0.125),
            },
            uv_set: 0,
            swizzle: TextureChannelSwizzle::RGBA,
            color_interpretation: ColorInterpretation::SrgbColor,
            strength: 1.0,
        }],
        ..Default::default()
    });

    FlipUVs
        .run(&mut scene, &mut PassContext::default())
        .unwrap();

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
