#![forbid(unsafe_code)]
//! Pixel and metadata contracts for engine texture preparation.

use std::io::Cursor;

use baozi_core::{
    CancellationToken, ColorInterpretation, Image, ImageData, ImageId, Material,
    PbrMetallicRoughness, PixelFormat, Sampler, Scene, SharedBytes, Texture, TextureBinding,
    TextureBlendOp, TextureChannel as Channel, TextureChannelSwizzle as Swizzle, TextureRole, Vec2,
};
use baozi_image_codec::{
    DecodeLimits, DecodedImage, FlipNormalGreen, ImageContainerFormat as Format, PackPbrChannels,
    TextureTranscoder, decode_image_rgba8, encode_rgba8_png, inspect_image_data,
};
use baozi_postprocess::{PassContext, PostProcessErrorKind, PostProcessPass};

fn raw(width: u32, height: u32, bytes: Vec<u8>) -> ImageData {
    ImageData::Pixels {
        width,
        height,
        format: PixelFormat::Rgba8,
        bytes: bytes.into(),
    }
}

fn encoded(bytes: Vec<u8>, media_type: Option<&str>, uri: Option<&str>) -> ImageData {
    ImageData::Encoded {
        bytes: bytes.into(),
        media_type: media_type.map(str::to_owned),
        uri: uri.map(str::to_owned),
    }
}

fn solid(scene: &mut Scene, width: u32, height: u32, pixel: [u8; 4]) -> ImageId {
    scene.add_image(Image::new(raw(
        width,
        height,
        pixel.repeat((width * height) as usize),
    )))
}

fn bind<'a>(
    scene: &mut Scene,
    material: &'a mut Material,
    image: ImageId,
    role: TextureRole,
) -> &'a mut TextureBinding {
    material.bindings.push(TextureBinding::new(
        role,
        scene.add_texture(Texture::new(image)),
    ));
    material.bindings.last_mut().unwrap()
}

fn encoded_bytes<'a>(image: &'a Image, mime: &str) -> &'a SharedBytes {
    let ImageData::Encoded {
        bytes, media_type, ..
    } = &image.data
    else {
        panic!("expected an encoded image");
    };
    assert_eq!(media_type.as_deref(), Some(mime));
    bytes
}

fn decode(image: &Image) -> DecodedImage {
    decode_image_rgba8(image, DecodeLimits::default(), &CancellationToken::new()).unwrap()
}

fn run(pass: impl PostProcessPass, scene: &mut Scene) -> PassContext<'static> {
    let mut context = PassContext::default();
    pass.run(scene, &mut context).unwrap();
    context
}

fn png_pixels(image: &Image, size: (u32, u32), color: png::ColorType) -> SharedBytes {
    let bytes = encoded_bytes(image, "image/png");
    let mut decoder = png::Decoder::new(Cursor::new(bytes.as_ref()));
    let info = decoder.read_header_info().unwrap();
    assert_eq!(info.color_type, color);
    assert_eq!(info.bit_depth, png::BitDepth::Eight);
    let pixels = decode(image);
    assert_eq!((pixels.width, pixels.height), size);
    pixels.bytes
}

#[test]
fn pack_pbr_orm_merges_separate_maps_with_exact_pixels() {
    use TextureRole::{Metallic, MetallicRoughness, Occlusion, Roughness};

    let mut scene = Scene::new();
    let mut material = Material::default();
    for (role, value) in [(Occlusion, 100), (Roughness, 180), (Metallic, 40)] {
        let id = solid(&mut scene, 2, 2, [value, 10, 20, 30]);
        let binding = bind(&mut scene, &mut material, id, role);
        binding.uv_set = 1;
        binding.transform.offset = Vec2::new(0.25, 0.5);
    }
    material.bindings[0].strength = 0.75;
    let metallic_texture = material.binding(Metallic).unwrap().texture;
    let sampler = scene.add_sampler(Sampler::default());
    scene[metallic_texture].sampler = Some(sampler);
    let mut other_sampler = material.clone();
    let other_metallic = scene.add_texture(Texture::new(scene[metallic_texture].image));
    other_sampler.bindings[2].texture = other_metallic;
    scene
        .materials
        .extend([material.clone(), material, other_sampler]);

    run(PackPbrChannels::orm(), &mut scene);
    scene.validate().unwrap();
    assert_eq!(scene.images.len(), 4);
    let packed = ImageId(3);
    assert_eq!(
        png_pixels(&scene[packed], (2, 2), png::ColorType::Rgb).as_ref(),
        [100, 180, 40, 255].repeat(4)
    );
    for (index, material) in scene.materials.iter().enumerate() {
        assert_eq!(material.bindings.len(), 2);
        let ao = material.binding(Occlusion).unwrap();
        let mr = material.binding(MetallicRoughness).unwrap();
        assert_eq!(ao.texture, mr.texture);
        assert_eq!(scene[mr.texture].image, packed);
        assert_eq!(scene[mr.texture].sampler, (index < 2).then_some(sampler));
        assert_eq!(
            (ao.swizzle, mr.swizzle),
            (Swizzle::RED, Swizzle::BLUE_GREEN)
        );
        assert_eq!(ao.strength, 0.75);
        assert_eq!((ao.uv_set, mr.uv_set), (1, 1));
        assert_eq!(ao.transform.offset, Vec2::new(0.25, 0.5));
        assert_eq!(ao.transform, mr.transform);
    }
    assert_eq!(scene.textures.len(), 6);

    let packed = scene.clone();
    run(PackPbrChannels::orm().with_max_output_bytes(0), &mut scene);
    assert_eq!(scene, packed);
}

#[test]
fn pack_pbr_orm_merges_existing_mr_and_separate_ao_with_resize() {
    let mut scene = Scene::new();
    let mut material = Material::default();
    let ao = (0..16)
        .flat_map(|index| [33, 44, 55, 100 + index])
        .collect();
    let mr = (0..64)
        .flat_map(|index| [66, 150 + index / 8, 50 + index % 8, 20])
        .collect();
    let ao = scene.add_image(Image::new(raw(4, 4, ao)));
    let mr = scene.add_image(Image::new(raw(8, 8, mr)));
    bind(&mut scene, &mut material, ao, TextureRole::Occlusion).swizzle = Swizzle::ALPHA;
    bind(
        &mut scene,
        &mut material,
        mr,
        TextureRole::MetallicRoughness,
    );
    let material = scene.add_material(material);

    run(PackPbrChannels::orm(), &mut scene);
    scene.validate().unwrap();
    let mr = scene[material]
        .binding(TextureRole::MetallicRoughness)
        .unwrap();
    let output = png_pixels(&scene[scene[mr.texture].image], (8, 8), png::ColorType::Rgb);
    for (index, pixel) in output.as_chunks::<4>().0.iter().enumerate() {
        let (row, column) = (index as u8 / 8, index as u8 % 8);
        assert_eq!(
            *pixel,
            [
                100 + (row / 2) * 4 + column / 2,
                150 + row,
                50 + column,
                255
            ]
        );
    }
}

#[test]
fn pack_pbr_separate_maps_override_combined_lanes_and_read_swizzle_constants() {
    let mut scene = Scene::new();
    let mut material = Material::default();
    let id = solid(&mut scene, 1, 1, [50, 70, 90, 110]);
    for (role, swizzle) in [
        (TextureRole::Occlusion, Swizzle::One([Channel::Zero])),
        (
            TextureRole::MetallicRoughness,
            Swizzle::Two([Channel::Alpha, Channel::Red]),
        ),
        (TextureRole::Roughness, Swizzle::One([Channel::One])),
    ] {
        bind(&mut scene, &mut material, id, role).swizzle = swizzle;
    }
    scene.add_material(material);
    run(PackPbrChannels::orm(), &mut scene);
    scene.validate().unwrap();
    assert_eq!(
        png_pixels(&scene.images[1], (1, 1), png::ColorType::Rgb).as_ref(),
        [0, 255, 110, 255]
    );
}

#[test]
fn pack_pbr_unity_metallic_smoothness_exact_pixels() {
    use TextureRole::{Glossiness, Metallic, Occlusion, Roughness};

    let mut scene = Scene::new();
    let mut material = Material::default();
    let ao = solid(&mut scene, 1, 1, [61, 0, 0, 255]);
    let occlusion = bind(&mut scene, &mut material, ao, Occlusion);
    occlusion.uv_set = 2;
    let occlusion = *occlusion;
    let metallic = solid(&mut scene, 2, 1, [200, 60, 60, 255]);
    let roughness = solid(&mut scene, 2, 1, [55, 0, 0, 255]);
    for (image, role) in [(metallic, Metallic), (roughness, Roughness)] {
        bind(&mut scene, &mut material, image, role).transform.scale = Vec2::new(2.0, 1.0);
    }
    let material = scene.add_material(material);

    run(PackPbrChannels::unity_metallic_smoothness(), &mut scene);
    scene.validate().unwrap();
    let material = &scene[material];
    assert_eq!(material.bindings.len(), 3);
    assert_eq!(material.binding(Occlusion), Some(&occlusion));
    assert_eq!(scene[occlusion.texture].image, ao);
    let metallic = material.binding(Metallic).unwrap();
    let glossiness = material.binding(Glossiness).unwrap();
    assert_eq!(metallic.texture, glossiness.texture);
    for (binding, swizzle) in [(metallic, Swizzle::RED), (glossiness, Swizzle::ALPHA)] {
        assert_eq!(binding.swizzle, swizzle);
        assert_eq!(binding.color_interpretation, ColorInterpretation::Data);
        assert_eq!(binding.transform.scale, Vec2::new(2.0, 1.0));
    }
    let output = &scene[scene[metallic.texture].image];
    assert_eq!(
        png_pixels(output, (2, 1), png::ColorType::Rgba).as_ref(),
        [200, 0, 0, 200].repeat(2)
    );
}

#[test]
fn pack_pbr_unity_deduplicates_only_when_the_fallback_roughness_matches() {
    let mut scene = Scene::new();
    let id = solid(&mut scene, 1, 1, [26, 33, 77, 200]);
    let texture = scene.add_texture(Texture::new(id));
    for roughness in [0.0, 0.25, 0.0] {
        let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness {
            roughness,
            ..PbrMetallicRoughness::default()
        });
        let mut binding = TextureBinding::new(TextureRole::Metallic, texture);
        binding.swizzle = Swizzle::ALPHA;
        material.bindings.push(binding);
        scene.add_material(material);
    }
    run(PackPbrChannels::unity_metallic_smoothness(), &mut scene);
    scene.validate().unwrap();
    assert_eq!(scene.images.len(), 3);
    for (material, alpha) in scene.materials.iter().zip([255, 191, 255]) {
        let binding = material.binding(TextureRole::Glossiness).unwrap();
        let image = &scene[scene[binding.texture].image];
        assert_eq!(
            png_pixels(image, (1, 1), png::ColorType::Rgba).as_ref(),
            [200, 0, 0, alpha]
        );
    }
}

#[test]
fn pack_pbr_warns_and_skips_layered_incompatible_uv_and_unsupported_inputs() {
    use TextureRole::{MetallicRoughness, Occlusion};

    let mut scene = Scene::new();
    let source = solid(&mut scene, 1, 1, [19, 20, 21, 255]);
    let texture = scene.add_texture(Texture::new(source));
    let mut mr = TextureBinding::new(MetallicRoughness, texture);
    let mut ao = TextureBinding::new(Occlusion, texture);
    let mut cases = vec![vec![mr], vec![mr, mr]];
    mr.blend_op = TextureBlendOp::Multiply;
    cases.push(vec![mr]);
    mr.blend_op = TextureBlendOp::Replace;
    ao.uv_set = 1;
    cases.push(vec![mr, ao]);
    let other = solid(&mut scene, 1, 1, [22, 23, 24, 255]);
    ao.texture = scene.add_texture(Texture::new(other));
    cases.push(vec![mr, ao]);
    ao.uv_set = 0;
    ao.transform.rotation = 0.25;
    cases.push(vec![mr, ao]);
    let ktx = scene.add_image(Image::new(encoded(
        b"\xabKTX 20\xbb\r\n\x1a\n".to_vec(),
        Some("image/ktx2"),
        Some("previous.png"),
    )));
    ao.transform = mr.transform;
    ao.texture = scene.add_texture(Texture::new(ktx));
    cases.push(vec![mr, ao]);
    for bindings in cases {
        let mut material = Material::default();
        material.bindings = bindings;
        scene.add_material(material);
    }

    let original = scene.clone();
    let context = run(PackPbrChannels::orm(), &mut scene);
    assert_eq!(scene, original);
    assert_eq!(
        context
            .diagnostics()
            .iter()
            .map(|item| item.code)
            .collect::<Vec<_>>(),
        [
            "image.pbr_pack_skipped_layered",
            "image.pbr_pack_skipped_layered",
            "image.pbr_pack_skipped_uv_mismatch",
            "image.pbr_pack_skipped_uv_mismatch",
            "image.pbr_pack_skipped_unsupported",
        ]
    );
}

#[test]
fn flip_normal_green_inverts_g_only_and_skips_mixed_or_external() {
    use TextureRole::{BaseColor, ClearcoatNormal, Normal};

    let mut scene = Scene::new();
    let mut material = Material::default();
    let normal = solid(&mut scene, 2, 1, [128, 60, 255, 255]);
    let color = solid(&mut scene, 2, 1, [128, 60, 255, 255]);
    let mixed = solid(&mut scene, 2, 1, [128, 60, 255, 255]);
    let external = scene.add_image(Image::new(ImageData::External {
        uri: "normal.png".into(),
        media_type: Some("image/png".into()),
    }));
    bind(&mut scene, &mut material, normal, Normal);
    bind(&mut scene, &mut material, normal, ClearcoatNormal).swizzle =
        Swizzle::Two([Channel::Red, Channel::Green]);
    bind(&mut scene, &mut material, color, BaseColor);
    bind(&mut scene, &mut material, mixed, Normal);
    bind(&mut scene, &mut material, external, ClearcoatNormal);
    scene.add_material(material);
    let mut color_material = Material::default();
    bind(&mut scene, &mut color_material, mixed, BaseColor);
    scene.add_material(color_material);

    let original = scene.clone();
    let context = run(FlipNormalGreen::new(), &mut scene);
    scene.validate().unwrap();
    assert_eq!(scene.materials, original.materials);
    assert_eq!(scene.textures, original.textures);
    assert_eq!(scene.images[1..], original.images[1..]);
    assert_eq!(
        png_pixels(&scene[normal], (2, 1), png::ColorType::Rgb).as_ref(),
        [128, 195, 255, 255].repeat(2)
    );
    assert_eq!(
        context
            .diagnostics()
            .iter()
            .map(|item| item.code)
            .collect::<Vec<_>>(),
        [
            "image.normal_flip_skipped_mixed",
            "image.normal_flip_skipped_unsupported"
        ]
    );
}

#[test]
fn flip_normal_green_keeps_a_smooth_normal_map_compact() {
    const SIDE: u32 = 512;
    const PERIOD: u32 = 64;
    let step = std::f64::consts::TAU / f64::from(PERIOD);
    let mut rgb = Vec::with_capacity((SIDE * SIDE * 3) as usize);
    // Sample the normals of a repeating sinusoidal height field.
    for y in 0..SIDE {
        let (sin_y, cos_y) = (f64::from(y % PERIOD) * step).sin_cos();
        for x in 0..SIDE {
            let (sin_x, cos_x) = (f64::from(x % PERIOD) * step).sin_cos();
            let nx = 0.35 * cos_x * sin_y;
            let ny = 0.35 * sin_x * cos_y;
            let length = (nx * nx + ny * ny + 1.0).sqrt();
            let quantize = |component: f64| ((component / length + 1.0) * 127.5).round() as u8;
            rgb.extend_from_slice(&[quantize(nx), quantize(ny), quantize(1.0)]);
        }
    }

    // Keep the reference size independent of the encoder under test.
    let mut source = Vec::new();
    let mut encoder = png::Encoder::new(&mut source, SIDE, SIDE);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::High);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&rgb).unwrap();
    writer.finish().unwrap();
    let input_size = source.len();

    let mut scene = Scene::new();
    let normal = scene.add_image(Image::new(encoded(source, Some("image/png"), None)));
    let mut material = Material::default();
    bind(&mut scene, &mut material, normal, TextureRole::Normal);
    scene.add_material(material);
    run(FlipNormalGreen::new(), &mut scene);

    let pixels = png_pixels(&scene[normal], (SIDE, SIDE), png::ColorType::Rgb);
    assert_eq!(pixels.len(), (SIDE * SIDE * 4) as usize);
    for (index, (&[r, g, b], pixel)) in rgb
        .as_chunks::<3>()
        .0
        .iter()
        .zip(pixels.as_chunks::<4>().0)
        .enumerate()
    {
        assert_eq!(*pixel, [r, 255 - g, b, 255], "texel {index}");
    }
    let output_size = encoded_bytes(&scene[normal], "image/png").len();
    assert!(
        output_size <= input_size * 2 && output_size < 50 * 1024,
        "smooth normal PNG grew from {input_size} to {output_size} bytes"
    );
}

#[test]
fn flip_normal_green_follows_the_y_lane_and_preserves_alpha_when_needed() {
    let mut scene = Scene::new();
    let mut material = Material::default();
    let alpha = solid(&mut scene, 1, 1, [10, 40, 70, 31]);
    let conflict = solid(&mut scene, 1, 1, [10, 40, 70, 31]);
    let constant = solid(&mut scene, 1, 1, [10, 40, 70, 31]);
    for (image, lane) in [
        (alpha, Channel::Alpha),
        (conflict, Channel::Blue),
        (constant, Channel::One),
    ] {
        bind(&mut scene, &mut material, image, TextureRole::Normal).swizzle =
            Swizzle::Two([Channel::Red, lane]);
    }
    bind(
        &mut scene,
        &mut material,
        conflict,
        TextureRole::ClearcoatNormal,
    );
    scene.add_material(material);
    let original = scene.images.clone();

    let context = run(FlipNormalGreen::new(), &mut scene);
    assert_eq!(scene.images[1..], original[1..]);
    assert_eq!(
        png_pixels(&scene[alpha], (1, 1), png::ColorType::Rgba).as_ref(),
        [10, 40, 70, 224]
    );
    assert_eq!(context.diagnostics().len(), 2);
    assert_eq!(
        context.diagnostics()[0].code,
        "image.normal_flip_skipped_mixed"
    );
    assert_eq!(
        context.diagnostics()[1].code,
        "image.normal_flip_skipped_constant"
    );
}

#[test]
fn texture_preparation_leaves_the_scene_unchanged_on_budget_failure_or_cancellation() {
    let mut scene = Scene::new();
    for value in [50, 100] {
        let pbr = solid(&mut scene, 2, 2, [value, 0, 0, 255]);
        let normal = solid(&mut scene, 2, 2, [128, value, 255, 255]);
        let mut material = Material::default();
        bind(&mut scene, &mut material, pbr, TextureRole::Metallic);
        bind(&mut scene, &mut material, normal, TextureRole::Normal);
        scene.add_material(material);
    }
    let original = scene.clone();
    let mut prepared = scene.clone();
    run(PackPbrChannels::orm(), &mut prepared);
    run(FlipNormalGreen::new(), &mut prepared);
    let orm_budget = encoded_bytes(&prepared.images[4], "image/png").len();
    let normal_budget = encoded_bytes(&prepared.images[1], "image/png").len();
    for pass in [
        &PackPbrChannels::orm().with_max_output_bytes(orm_budget) as &dyn PostProcessPass,
        &FlipNormalGreen::new().with_max_output_bytes(normal_budget),
    ] {
        let error = pass
            .run(&mut scene, &mut PassContext::default())
            .unwrap_err();
        assert!(error.to_string().contains("output budget"), "{error}");
        assert_eq!(scene, original);
        let token = CancellationToken::new();
        token.cancel();
        let error = pass
            .run(
                &mut scene,
                &mut PassContext::default().with_cancellation(token),
            )
            .unwrap_err();
        assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
        assert_eq!(scene, original);
    }
}

#[test]
fn web_transcoder_keep_smaller_source_prevents_lossless_webp_bloat() {
    let (width, height) = (96, 64);
    let mut noise = 0x7a39_5c21_u32;
    let rgb = (0..width * height * 3)
        .map(|_| {
            noise ^= noise << 13;
            noise ^= noise >> 17;
            noise ^= noise << 5;
            noise as u8
        })
        .collect::<Vec<_>>();
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 15)
        .encode(&rgb, width, height, image::ExtendedColorType::Rgb8)
        .unwrap();
    let source_size = jpeg.len();
    let mut scene = Scene::new();
    let mut material = Material::default();
    let id = scene.add_image(Image::new(encoded(
        jpeg,
        Some("image/jpeg"),
        Some("normal.jpg"),
    )));
    bind(&mut scene, &mut material, id, TextureRole::Normal);
    scene.add_material(material);

    let original = scene.clone();
    for codec in [
        TextureTranscoder::web(),
        TextureTranscoder::webp().with_keep_smaller_source(true),
    ] {
        let mut reencoded = original.clone();
        run(codec.into_pass(), &mut reencoded);
        assert!(encoded_bytes(&reencoded[id], "image/webp").len() > source_size);
    }
    for codec in [
        TextureTranscoder::web(),
        TextureTranscoder::png().with_native_passthrough(false),
    ] {
        run(codec.with_keep_smaller_source(true).into_pass(), &mut scene);
        assert_eq!(scene, original);
    }
    let resized = TextureTranscoder::web()
        .with_keep_smaller_source(true)
        .with_max_dimension(Some(72));
    run(resized.into_pass(), &mut scene);
    assert!(encoded_bytes(&scene[id], "image/webp").len() > source_size);
    let resized = decode(&scene[id]);
    assert_eq!((resized.width, resized.height), (72, 48));
}

#[test]
fn keep_smaller_source_retains_equal_webp_and_allows_smaller_output() {
    let mut scene = Scene::new();
    let id = solid(&mut scene, 4, 4, [128, 37, 65, 255]);
    run(TextureTranscoder::webp().into_pass(), &mut scene);
    let compact = encoded_bytes(&scene[id], "image/webp").clone();
    let codec = TextureTranscoder::webp().with_keep_smaller_source(true);
    run(codec.clone().into_pass(), &mut scene);
    assert!(compact.ptr_eq(encoded_bytes(&scene[id], "image/webp")));

    let mut padded = compact.to_vec();
    padded.extend([0; 3]);
    scene[id].data = encoded(padded, Some("image/webp"), None);
    let original = scene.clone();
    let error = codec
        .clone()
        .into_pass()
        .with_max_output_bytes(compact.len() - 1)
        .run(&mut scene, &mut PassContext::default())
        .unwrap_err();
    assert!(error.to_string().contains("output budget"), "{error}");
    assert_eq!(scene, original);
    run(codec.into_pass(), &mut scene);
    assert_eq!(encoded_bytes(&scene[id], "image/webp"), &compact);
}

#[test]
fn inspect_image_data_reads_headers_for_png_jpeg_webp_ktx2_dds_raw_external() {
    let mut ktx = b"\xabKTX 20\xbb\r\n\x1a\n".to_vec();
    ktx.extend([0; 8]);
    ktx.extend(32_u32.to_le_bytes());
    ktx.extend(16_u32.to_le_bytes());
    let mut dds = b"DDS ".to_vec();
    dds.extend([0; 8]);
    dds.extend(7_u32.to_le_bytes());
    dds.extend(17_u32.to_le_bytes());
    let jpeg = b"\xff\xd8\xff\xe1\0\x06\xff\xc0\xff\xd9\xff\xff\xc2\0\x07\x08\0\x04\0\x09";
    let mut webp = Vec::new();
    image_webp::WebPEncoder::new(&mut webp)
        .encode(&[128; 8 * 4 * 4], 8, 4, image_webp::ColorType::Rgba8)
        .unwrap();
    let external = ImageData::External {
        uri: "https://example.invalid/t.png".into(),
        media_type: Some("image/png".into()),
    };
    for (data, format, dimensions, pot) in [
        (
            encoded(
                encode_rgba8_png(4, 2, &[40; 32]).unwrap(),
                Some("image/png"),
                Some("a.png"),
            ),
            Format::Png,
            Some((4, 2)),
            Some(true),
        ),
        (
            encoded(jpeg.to_vec(), None, None),
            Format::Jpeg,
            Some((9, 4)),
            Some(false),
        ),
        (
            encoded(webp, None, None),
            Format::WebP,
            Some((8, 4)),
            Some(true),
        ),
        (
            encoded(ktx, None, None),
            Format::Ktx2,
            Some((32, 16)),
            Some(true),
        ),
        (
            encoded(dds, None, None),
            Format::Dds,
            Some((17, 7)),
            Some(false),
        ),
        (
            raw(2, 4, vec![0; 32]),
            Format::RawPixels,
            Some((2, 4)),
            Some(true),
        ),
        (external, Format::ExternalUri, None, None),
    ] {
        let meta = inspect_image_data(&data);
        assert_eq!(meta.format, format);
        assert_eq!(meta.width.zip(meta.height), dimensions);
        assert_eq!(meta.is_power_of_two, pot);
        assert_eq!(meta.is_ktx2, format == Format::Ktx2);
        assert_eq!(meta.is_external_uri, format == Format::ExternalUri);
        assert_eq!(
            meta.encoded_bytes,
            data.clone().into_bytes().map_or(0, |bytes| bytes.len())
        );
        assert_eq!(
            meta.decoded_rgba_bytes_estimate,
            dimensions.map(|(width, height)| u64::from(width) * u64::from(height) * 4)
        );
        match &data {
            ImageData::Encoded {
                media_type, uri, ..
            } => {
                assert_eq!((&meta.media_type, &meta.uri), (media_type, uri));
            }
            ImageData::External { media_type, uri } => {
                assert_eq!(&meta.media_type, media_type);
                assert_eq!(meta.uri.as_ref(), Some(uri));
            }
            _ => assert_eq!((meta.media_type, meta.uri), (None, None)),
        }
    }
}

#[test]
fn inspect_image_data_handles_extended_and_partial_headers() {
    let mut bmp = vec![0; 54];
    bmp[..2].copy_from_slice(b"BM");
    bmp[14..18].copy_from_slice(&40_u32.to_le_bytes());
    bmp[18..22].copy_from_slice(&16_i32.to_le_bytes());
    bmp[22..26].copy_from_slice(&(-8_i32).to_le_bytes());
    let mut os2 = b"BM".to_vec();
    os2.extend([0; 12]);
    os2.extend([12, 0, 0, 0, 4, 0, 8, 0, 1, 0, 24, 0]);
    let mut tga = vec![0; 18];
    tga[12..16].copy_from_slice(&[16, 0, 24, 0]);
    let mut huge = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    huge.extend([255; 8]);
    let mut hinted_ktx = vec![0; 20];
    hinted_ktx.extend([8, 0, 0, 0, 16, 0, 0, 0]);
    for (data, format, width, height) in [
        (encoded(bmp, None, None), Format::Bmp, 16, 8),
        (encoded(os2, None, None), Format::Bmp, 4, 8),
        (
            encoded(tga, None, Some("map.TGA?revision=2")),
            Format::Tga,
            16,
            24,
        ),
        (
            encoded(
                b"RIFF\x16\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0\x01\x04\x02\x1f\0\0".to_vec(),
                None,
                None,
            ),
            Format::WebP,
            132_098,
            32,
        ),
        (
            encoded(
                b"RIFF\x16\0\0\0WEBPVP8 \x0a\0\0\0\0\0\0\x9d\x01\x2a\x10\x80\x03\x40".to_vec(),
                None,
                None,
            ),
            Format::WebP,
            16,
            3,
        ),
        (
            encoded(hinted_ktx, None, Some("map.KTX2?revision=2")),
            Format::Ktx2,
            8,
            16,
        ),
        (encoded(huge, None, None), Format::Png, u32::MAX, u32::MAX),
    ] {
        let meta = inspect_image_data(&data);
        assert_eq!(
            (meta.format, meta.width, meta.height),
            (format, Some(width), Some(height))
        );
        if width == u32::MAX {
            assert_eq!(meta.decoded_rgba_bytes_estimate, None);
        }
    }

    let truncated = encoded(b"\xff\xd8\xff\xe1\xff\xff".to_vec(), None, None);
    let meta = inspect_image_data(&truncated);
    assert_eq!(
        (meta.format, meta.width, meta.height),
        (Format::Jpeg, None, None)
    );
    let external = ImageData::External {
        uri: "texture".into(),
        media_type: Some("image/ktx2".into()),
    };
    let meta = inspect_image_data(&external);
    assert_eq!(meta.format, Format::ExternalUri);
    assert!(meta.is_external_uri && meta.is_ktx2);
    let unknown = encoded(vec![0; 24], None, None);
    assert_eq!(inspect_image_data(&unknown).format, Format::Unknown);
}

#[test]
fn encode_rgba8_png_roundtrips_pixels_and_rejects_bad_lengths() {
    let pixels = [24, 130, 200, 0, 25, 131, 201, 255];
    let png = encode_rgba8_png(2, 1, &pixels).unwrap();
    let image = Image::new(encoded(png, Some("image/png"), None));
    assert_eq!(
        png_pixels(&image, (2, 1), png::ColorType::Rgba).as_ref(),
        pixels
    );
    for (width, height, bytes) in [
        (0, 1, &[][..]),
        (1, 0, &[][..]),
        (2, 1, &pixels[..7]),
        (1, 1, &pixels[..]),
        (u32::MAX, u32::MAX, &[][..]),
    ] {
        assert!(encode_rgba8_png(width, height, bytes).is_err());
    }
}

#[test]
fn pack_pbr_orm_keep_smaller_source_avoids_inflating_compact_gltf_jpegs() {
    let mut rgb = Vec::with_capacity(64 * 64 * 3);
    for row in 0..64u32 {
        for column in 0..64u32 {
            let hash = row.wrapping_mul(73_856_093) ^ column.wrapping_mul(19_349_663);
            rgb.extend_from_slice(&[
                (hash & 0xff) as u8,
                ((hash >> 8) & 0xff) as u8,
                ((hash >> 16) & 0xff) as u8,
            ]);
        }
    }
    let mut mr_jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut mr_jpeg, 20)
        .encode(&rgb, 64, 64, image::ExtendedColorType::Rgb8)
        .unwrap();
    let ao_jpeg = mr_jpeg.clone();

    let mut scene = Scene::new();
    let mr_image = scene.add_image(Image::new(encoded(
        mr_jpeg.clone(),
        Some("image/jpeg"),
        None,
    )));
    let ao_image = scene.add_image(Image::new(encoded(
        ao_jpeg.clone(),
        Some("image/jpeg"),
        None,
    )));
    let mr_tex = scene.add_texture(Texture::new(mr_image));
    let ao_tex = scene.add_texture(Texture::new(ao_image));
    let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness::default());
    material
        .bindings
        .push(TextureBinding::new(TextureRole::MetallicRoughness, mr_tex));
    material
        .bindings
        .push(TextureBinding::new(TextureRole::Occlusion, ao_tex));
    scene.add_material(material);

    let mut guarded = scene.clone();
    PackPbrChannels::orm()
        .with_keep_smaller_source(true)
        .run(&mut guarded, &mut PassContext::default())
        .unwrap();
    assert_eq!(guarded.images.len(), 2);
    assert_eq!(
        guarded.materials[0]
            .binding(TextureRole::MetallicRoughness)
            .unwrap()
            .texture,
        mr_tex
    );
    assert_eq!(
        guarded.materials[0]
            .binding(TextureRole::Occlusion)
            .unwrap()
            .texture,
        ao_tex
    );

    let mut forced = scene;
    PackPbrChannels::orm()
        .run(&mut forced, &mut PassContext::default())
        .unwrap();
    assert_eq!(forced.images.len(), 3);
    assert_eq!(
        forced.materials[0]
            .binding(TextureRole::MetallicRoughness)
            .unwrap()
            .texture,
        forced.materials[0]
            .binding(TextureRole::Occlusion)
            .unwrap()
            .texture
    );
}
