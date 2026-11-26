use std::sync::Arc;

use baozi::scene::{
    AttributeDomain, Axis, ColorChannel, ColorInterpretation, Image, ImageData, ImageId, LocalAxes,
    MipmapFilter, PixelFormat, Sampler, SamplerId, Scene, ShadingModel, TexcoordChannel,
    TexcoordValues, TexelFilter, Texture, TextureAddressMode, TextureBinding, TextureBlendOp,
    TextureChannel, TextureChannelSwizzle, TextureId, TextureRole, TextureTransform,
};

use super::{camera, center, common, directional, factors, quad};

#[test]
fn uv1_transform_swizzle_vertex_color_and_transfer_reach_sampled_pixels() {
    let mut scene = quad();
    let settings = camera(&mut scene);
    texture(
        &mut scene,
        2,
        2,
        &[
            255, 0, 0, 255, 128, 64, 192, 255, 0, 255, 0, 255, 0, 0, 255, 255,
        ],
    );
    channels(&mut scene, [[0.25, 0.25]; 4]);
    scene.meshes[0].primitives[0].colors.push(ColorChannel {
        name: Some("COLOR_0".into()),
        domain: AttributeDomain::Vertex,
        color_space: ColorInterpretation::LinearColor,
        values: vec![[0.5, 1.0, 0.25, 1.0]; 4],
    });
    factors(&mut scene.materials[0], [0.5, 1.0, 1.0, 1.0]);
    let mut base = binding(
        TextureRole::BaseColor,
        TextureChannelSwizzle::Three([
            TextureChannel::Blue,
            TextureChannel::Red,
            TextureChannel::One,
        ]),
        ColorInterpretation::SrgbColor,
    );
    base.transform.offset = [0.5, 0.0].into();
    base.strength = 0.5;
    scene.materials[0].bindings = vec![base];
    let renderer = common::renderer();
    let srgb = renderer.render(&scene, None, 0.0, settings).unwrap();
    // sRGB 192 -> 0.527115; sRGB 128 -> 0.215861. Apply base, vertex and binding factors.
    center(&srgb, [0.065_889_4, 0.107_930_3, 0.125, 1.0], 0.001);
    scene.materials[0].bindings[0].color_interpretation = ColorInterpretation::LinearColor;
    let linear = renderer.render(&scene, None, 0.0, settings).unwrap();
    center(&linear, [24.0 / 255.0, 64.0 / 255.0, 0.125, 1.0], 0.001);
    assert_eq!(srgb.draw_ids, linear.draw_ids);
}

#[test]
fn uv_reflection_changes_normal_map_lighting_without_changing_coverage() {
    let mut scene = quad();
    let settings = camera(&mut scene);
    channels(&mut scene, [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]]);
    texture(&mut scene, 1, 1, &[255, 128, 255, 255]);
    scene.materials[0].shading_model = ShadingModel::PbrMetallicRoughness;
    factors(&mut scene.materials[0], [0.5, 0.5, 0.5, 1.0]);
    directional(
        &mut scene,
        LocalAxes {
            right: Axis::NegZ,
            up: Axis::PosY,
            forward: Axis::NegX,
        },
    );
    let normal = binding(
        TextureRole::Normal,
        TextureChannelSwizzle::RGB,
        ColorInterpretation::Data,
    );
    scene.materials[0].bindings = vec![normal];
    let renderer = common::renderer();
    let lit = renderer.render(&scene, None, 0.0, settings).unwrap();
    assert!(lit.pixel(16, 16).unwrap()[0] > 0.10);
    scene.materials[0].bindings[0].transform = TextureTransform {
        scale: [-1.0, 1.0].into(),
        offset: [1.0, 0.0].into(),
        ..TextureTransform::IDENTITY
    };
    let mirrored = renderer.render(&scene, None, 0.0, settings).unwrap();
    center(&mirrored, [0.0, 0.0, 0.0, 1.0], 0.0001);
    assert_eq!(lit.draw_ids, mirrored.draw_ids);
}

#[test]
fn sampler_magnification_changes_subtexel_interpolation() {
    let mut scene = quad();
    let settings = camera(&mut scene);
    channels(&mut scene, [[0.375, 0.5]; 4]);
    texture(&mut scene, 2, 1, &[255, 0, 0, 255, 0, 0, 255, 255]);
    factors(&mut scene.materials[0], [1.0; 4]);
    scene.materials[0].bindings = vec![binding(
        TextureRole::BaseColor,
        TextureChannelSwizzle::RGBA,
        ColorInterpretation::LinearColor,
    )];
    let renderer = common::renderer();
    let nearest = renderer.render(&scene, None, 0.0, settings).unwrap();
    center(&nearest, [1.0, 0.0, 0.0, 1.0], 0.0001);
    scene.samplers[0].magnification = TexelFilter::Linear;
    let linear = renderer.render(&scene, None, 0.0, settings).unwrap();
    center(&linear, [0.75, 0.0, 0.25, 1.0], 0.001);
    assert_eq!(nearest.draw_ids, linear.draw_ids);

    // Raw R and RG input follows texture channel semantics, including constant alpha.
    for (format, raw, expected) in [
        (PixelFormat::R8, &[255, 0][..], [0.75, 0.0, 0.0, 1.0]),
        (
            PixelFormat::Rg8,
            &[255, 0, 0, 255][..],
            [0.75, 0.25, 0.0, 1.0],
        ),
    ] {
        scene.images[0].data = ImageData::Pixels {
            width: 2,
            height: 1,
            format,
            bytes: Arc::from(raw),
        };
        let frame = renderer.render(&scene, None, 0.0, settings).unwrap();
        center(&frame, expected, 0.001);
    }
}

fn channels(scene: &mut Scene, uv: [[f32; 2]; 4]) {
    scene.meshes[0].primitives[0].texcoords = vec![
        TexcoordChannel {
            name: Some("TEXCOORD_0".into()),
            domain: AttributeDomain::Vertex,
            values: TexcoordValues::Vec2(vec![[0.0; 2]; 4]),
        },
        TexcoordChannel {
            name: Some("TEXCOORD_1".into()),
            domain: AttributeDomain::Vertex,
            values: TexcoordValues::Vec2(uv.to_vec()),
        },
    ];
}

fn texture(scene: &mut Scene, width: u32, height: u32, rgba: &[u8]) {
    scene.images.push(Image {
        name: None,
        data: ImageData::Pixels {
            width,
            height,
            format: PixelFormat::Rgba8,
            bytes: Arc::from(rgba),
        },
        metadata: Default::default(),
    });
    scene.samplers.push(Sampler {
        magnification: TexelFilter::Nearest,
        minification: TexelFilter::Nearest,
        mipmap: MipmapFilter::None,
        address_u: TextureAddressMode::ClampToEdge,
        address_v: TextureAddressMode::ClampToEdge,
        ..Default::default()
    });
    scene.textures.push(Texture {
        image: ImageId(0),
        sampler: Some(SamplerId(0)),
        name: None,
        metadata: Default::default(),
    });
}

fn binding(
    role: TextureRole,
    swizzle: TextureChannelSwizzle,
    color_interpretation: ColorInterpretation,
) -> TextureBinding {
    TextureBinding {
        texture: TextureId(0),
        role,
        uv_set: 1,
        swizzle,
        color_interpretation,
        strength: 1.0,
        transform: TextureTransform::IDENTITY,
        blend_op: TextureBlendOp::Replace,
    }
}
