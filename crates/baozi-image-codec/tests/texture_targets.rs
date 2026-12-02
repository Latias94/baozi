use baozi_core::SharedBytes;
use std::io::Cursor;

use baozi_core::{
    AlphaMode, CancellationToken, ColorInterpretation, Image, ImageData, ImageId, Material,
    PixelFormat, Scene, Texture, TextureBinding, TextureChannel, TextureChannelSwizzle, TextureId,
    TextureRole,
};
use baozi_image_codec::{DecodeLimits, TextureTranscoder, decode_image_rgba8};
use baozi_postprocess::{PassContext, PostProcessPass};

fn image(width: u32, height: u32, bytes: Vec<u8>) -> Image {
    Image::new(ImageData::Pixels {
        width,
        height,
        format: PixelFormat::Rgba8,
        bytes: SharedBytes::from(bytes),
    })
}

fn encoded<'a>(image: &'a Image, mime: &str) -> &'a [u8] {
    let ImageData::Encoded {
        bytes, media_type, ..
    } = &image.data
    else {
        panic!("expected an encoded texture");
    };
    assert_eq!(media_type.as_deref(), Some(mime));
    bytes
}

fn run(codec: TextureTranscoder, scene: &mut Scene) {
    codec
        .into_pass()
        .run(scene, &mut PassContext::default())
        .unwrap();
}

fn bind(scene: &mut Scene, image: ImageId, role: TextureRole) -> &mut TextureBinding {
    let texture = scene.add_texture(Texture::new(image));
    if scene.materials.is_empty() {
        scene.materials.push(Material::default());
    }
    scene.materials[0]
        .bindings
        .push(TextureBinding::new(role, texture));
    scene.materials[0].bindings.last_mut().unwrap()
}

#[test]
fn web_routes_from_source_opacity_and_color_usage() {
    let mut scene = Scene::new();
    let opaque = [56, 104, 183, 255].repeat(16);
    let mut translucent = opaque.clone();
    translucent[3] = 254; // Rounds to opaque after a 4×4 to 1×1 resize.
    scene.images = vec![image(4, 4, opaque); 6];
    scene.images[2] = image(4, 4, translucent);
    bind(&mut scene, ImageId(0), TextureRole::BaseColor);
    bind(&mut scene, ImageId(1), TextureRole::Diffuse).color_interpretation =
        ColorInterpretation::LinearColor;
    bind(&mut scene, ImageId(2), TextureRole::BaseColor);
    bind(&mut scene, ImageId(3), TextureRole::Normal);
    bind(&mut scene, ImageId(4), TextureRole::Occlusion);

    run(
        TextureTranscoder::web().with_max_dimension(Some(1)),
        &mut scene,
    );
    for (index, image) in scene.images.iter().enumerate() {
        let expected = if index < 2 {
            "image/jpeg"
        } else {
            "image/webp"
        };
        encoded(image, expected);
        let pixels =
            decode_image_rgba8(image, DecodeLimits::default(), &CancellationToken::new()).unwrap();
        assert_eq!((pixels.width, pixels.height), (1, 1));
    }
}

#[test]
fn jpeg_rejects_alpha_and_non_color_data_and_honors_the_output_ceiling() {
    let mut scene = Scene::new();
    scene
        .images
        .push(image(8, 8, [56, 104, 183, 255].repeat(64)));
    let mut rejected = scene.clone();
    let codec = TextureTranscoder::jpeg();
    let pass = codec.clone().into_pass();
    assert!(
        pass.run(&mut rejected, &mut PassContext::default())
            .unwrap_err()
            .to_string()
            .contains("opaque color")
    );
    bind(&mut rejected, ImageId(0), TextureRole::BaseColor);
    rejected.images[0] = image(8, 8, [56, 104, 183, 1].repeat(64));
    assert!(
        pass.run(&mut rejected, &mut PassContext::default())
            .unwrap_err()
            .to_string()
            .contains("opaque color")
    );

    bind(&mut scene, ImageId(0), TextureRole::BaseColor);
    let mut full = scene.clone();
    run(codec.clone(), &mut full);
    let size = encoded(&full.images[0], "image/jpeg").len();
    let mut exact = scene.clone();
    codec
        .clone()
        .into_pass()
        .with_max_output_bytes(size)
        .run(&mut exact, &mut PassContext::default())
        .unwrap();
    assert_eq!(exact.images, full.images);
    let original = scene.images.clone();
    let error = codec
        .into_pass()
        .with_max_output_bytes(size - 1)
        .run(&mut scene, &mut PassContext::default())
        .unwrap_err();
    assert!(error.to_string().contains("output budget"), "{error}");
    assert_eq!(scene.images, original);
}

#[test]
fn preserve_keeps_in_range_images_and_resizes_png_jpeg_and_webp_in_their_original_encoding() {
    let source = image(8, 4, [50, 100, 200, 255].repeat(32));
    let mut images = Vec::new();
    for (codec, mime) in [
        (TextureTranscoder::png(), "image/png"),
        (TextureTranscoder::jpeg(), "image/jpeg"),
        (TextureTranscoder::webp(), "image/webp"),
    ] {
        let mut scene = Scene::new();
        scene.images.push(source.clone());
        bind(&mut scene, ImageId(0), TextureRole::BaseColor);
        run(codec, &mut scene);
        encoded(&scene.images[0], mime);
        images.push((scene.images.remove(0), mime));
    }
    let mut scene = Scene::new();
    scene
        .images
        .extend(images.iter().map(|(image, _)| image.clone()));
    let parked = scene.images.clone();
    TextureTranscoder::preserve()
        .with_max_dimension(Some(8))
        .into_pass()
        .with_max_output_bytes(0)
        .run(&mut scene, &mut PassContext::default())
        .unwrap();
    assert_eq!(scene.images, parked);
    run(
        TextureTranscoder::preserve().with_max_dimension(Some(4)),
        &mut scene,
    );
    for (image, (_, mime)) in scene.images.iter().zip(images) {
        encoded(image, mime);
        let pixels =
            decode_image_rgba8(image, DecodeLimits::default(), &CancellationToken::new()).unwrap();
        assert_eq!((pixels.width, pixels.height), (4, 2));
    }
    let mut png_target = Scene::new();
    png_target.images.extend(parked.into_iter().take(2));
    run(
        TextureTranscoder::png().with_max_dimension(Some(4)),
        &mut png_target,
    );
    for image in &png_target.images {
        let decoder = png::Decoder::new(Cursor::new(encoded(image, "image/png")))
            .read_info()
            .unwrap();
        assert_eq!((decoder.info().width, decoder.info().height), (4, 2));
        assert_eq!(decoder.info().color_type, png::ColorType::Rgb);
    }
}

#[test]
fn downscaling_uses_opacity_only_for_masked_or_blended_base_color() {
    let mut scene = Scene::new();
    let samples = [0, 0, 0, 0, 255, 255, 255, 255].to_vec();
    scene
        .images
        .extend((0..2).map(|_| image(2, 1, samples.clone())));
    bind(&mut scene, ImageId(0), TextureRole::BaseColor);
    bind(&mut scene, ImageId(1), TextureRole::SpecularGlossiness);
    scene.materials[0].alpha_mode = AlphaMode::Mask { cutoff: 0.5 };
    run(
        TextureTranscoder::png().with_max_dimension(Some(1)),
        &mut scene,
    );
    for (image, expected) in scene
        .images
        .iter()
        .zip([[255, 255, 255, 128], [188, 188, 188, 128]])
    {
        let pixels =
            decode_image_rgba8(image, DecodeLimits::default(), &CancellationToken::new()).unwrap();
        assert_eq!(pixels.bytes.as_ref(), expected);
    }
}

#[test]
fn downscaling_uses_the_normal_binding_swizzle() {
    use TextureChannel::{Green, Red};
    use TextureChannelSwizzle::Two;

    let mut scene = Scene::new();
    let rg = Two([Red, Green]);
    for (source, role, swizzle) in [
        (
            Image::new(ImageData::Pixels {
                width: 2,
                height: 1,
                format: PixelFormat::Rg8,
                bytes: SharedBytes::from([255, 128, 255, 128]),
            }),
            TextureRole::Normal,
            rg,
        ),
        (
            image(2, 1, vec![255, 128, 255, 33, 255, 128, 17, 63]),
            TextureRole::Normal,
            rg,
        ),
        (
            image(2, 1, [255, 128, 0, 255].repeat(2)),
            TextureRole::Normal,
            TextureChannelSwizzle::RGB,
        ),
        (
            image(2, 1, vec![255, 128, 19, 255, 128, 128, 239, 255]),
            TextureRole::ClearcoatNormal,
            rg,
        ),
        (
            image(2, 1, vec![255, 255, 19, 255, 128, 128, 239, 255]),
            TextureRole::Normal,
            rg,
        ),
    ] {
        let id = scene.add_image(source);
        bind(&mut scene, id, role).swizzle = swizzle;
    }

    run(
        TextureTranscoder::png().with_max_dimension(Some(1)),
        &mut scene,
    );
    // Constant +X, unrelated RG blue, signed RGB, and two grazing/flat RG averages.
    for (image, expected) in scene.images.iter().zip([
        [255, 128, 128, 255],
        [255, 128, 128, 48],
        [218, 128, 37, 255],
        [218, 128, 217, 255],
        [191, 191, 217, 255],
    ]) {
        let pixels =
            decode_image_rgba8(image, DecodeLimits::default(), &CancellationToken::new()).unwrap();
        assert_eq!((pixels.width, pixels.height), (1, 1));
        assert_eq!(pixels.bytes.as_ref(), expected);
    }
}

#[test]
fn filtering_rejects_unsupported_and_conflicting_normal_swizzles() {
    use TextureChannel::{Alpha, Green, Red};
    use TextureChannelSwizzle::Two;

    for (swizzles, message) in [
        (&[Two([Alpha, Green])][..], "unsupported channel swizzle"),
        (
            &[Two([Red, Green]), TextureChannelSwizzle::RGB],
            "conflicting channel swizzles",
        ),
    ] {
        let mut scene = Scene::new();
        let id = scene.add_image(image(4, 4, [32, 64, 128, 255].repeat(16)));
        for &swizzle in swizzles {
            bind(&mut scene, id, TextureRole::Normal).swizzle = swizzle;
        }
        let original = scene.images.clone();
        for codec in [
            TextureTranscoder::png().with_max_dimension(Some(2)),
            TextureTranscoder::ktx2_uastc().with_mipmaps(true),
        ] {
            let error = codec
                .into_pass()
                .run(&mut scene, &mut PassContext::default())
                .unwrap_err();
            assert!(error.to_string().contains(message), "{error}");
            assert_eq!(scene.images, original);
        }

        run(
            TextureTranscoder::preserve().with_max_dimension(Some(4)),
            &mut scene,
        );
        assert_eq!(scene.images, original);
        run(TextureTranscoder::ktx2_uastc(), &mut scene);
        encoded(&scene.images[0], "image/ktx2");
    }
}

#[test]
fn ktx2_resize_stays_within_an_unaligned_maximum_and_mixed_resizes_fail() {
    let mut scene = Scene::new();
    scene
        .images
        .push(image(17, 11, [32, 64, 128, 255].repeat(17 * 11)));
    bind(&mut scene, ImageId(0), TextureRole::BaseColor);
    let mut ktx = scene.clone();
    run(
        TextureTranscoder::ktx2_uastc_zstd().with_max_dimension(Some(15)),
        &mut ktx,
    );
    let bytes = encoded(&ktx.images[0], "image/ktx2");
    assert_eq!([field(bytes, 20), field(bytes, 24)], [12, 4]);

    bind(&mut scene, ImageId(0), TextureRole::Occlusion);
    let original = scene.images.clone();
    let error = TextureTranscoder::web()
        .with_max_dimension(Some(15))
        .into_pass()
        .run(&mut scene, &mut PassContext::default())
        .unwrap_err();
    assert!(
        error.to_string().contains("mixed texture usages"),
        "{error}"
    );
    assert_eq!(scene.images, original);
    run(
        TextureTranscoder::web().with_max_dimension(Some(17)),
        &mut scene,
    );
    encoded(&scene.images[0], "image/webp");
}

#[test]
fn webp_roundtrips_rgba_and_only_signals_alpha_when_needed() {
    let mut scene = Scene::new();
    let opaque = [17, 24, 31, 255, 128, 37, 65, 255];
    let transparent = [17, 24, 31, 0, 128, 37, 65, 113];
    scene.images = [opaque, transparent]
        .map(|pixels| image(2, 1, pixels.to_vec()))
        .into();
    TextureTranscoder::webp()
        .into_pass()
        .run(&mut scene, &mut PassContext::default())
        .unwrap();

    for (image, (alpha, expected)) in scene.images.iter().zip([
        (false, &[17, 24, 31, 128, 37, 65][..]),
        (true, &transparent),
    ]) {
        let bytes = encoded(image, "image/webp");
        assert_eq!(&bytes[8..16], b"WEBPVP8L");
        let mut decoder = image_webp::WebPDecoder::new(Cursor::new(bytes)).unwrap();
        assert_eq!(decoder.dimensions(), (2, 1));
        assert_eq!(decoder.has_alpha(), alpha);
        let mut decoded = vec![0; decoder.output_buffer_size().unwrap()];
        decoder.read_image(&mut decoded).unwrap();
        assert_eq!(decoded, expected);
    }
}

#[test]
fn webp_checks_the_output_budget_before_committing_any_replacements() {
    let mut scene = Scene::new();
    scene.images = vec![image(4, 4, [32, 64, 128, 255].repeat(16)); 2];
    let mut reference = scene.clone();
    let codec = TextureTranscoder::webp();
    codec
        .clone()
        .into_pass()
        .run(&mut reference, &mut PassContext::default())
        .unwrap();
    let first_bytes = encoded(&reference.images[0], "image/webp").len();

    let original = scene.images.clone();
    let error = codec
        .into_pass()
        .with_max_output_bytes(first_bytes * 2 - 1)
        .run(&mut scene, &mut PassContext::default())
        .unwrap_err();
    assert!(error.to_string().contains("output budget"), "{error}");
    assert_eq!(scene.images, original);
}

#[test]
fn ktx2_uses_binding_transfer_and_builds_a_full_block_aligned_mip_chain() {
    let mut scene = Scene::new();
    scene.images = vec![image(5, 3, [32, 64, 128, 255].repeat(15)); 2];
    scene.textures = vec![Texture::new(ImageId(0)), Texture::new(ImageId(1))];
    let mut material = Material::default();
    material.bindings.extend([
        TextureBinding::new(TextureRole::BaseColor, TextureId(0)),
        TextureBinding::new(TextureRole::Occlusion, TextureId(1)),
    ]);
    scene.materials = vec![material];
    TextureTranscoder::ktx2_uastc()
        .with_mipmaps(true)
        .into_pass()
        .run(&mut scene, &mut PassContext::default())
        .unwrap();

    for (index, image) in scene.images.iter().enumerate() {
        let bytes = encoded(image, "image/ktx2");
        assert_eq!(&bytes[..12], b"\xabKTX 20\xbb\r\n\x1a\n");
        assert_eq!(field(bytes, 20), 8);
        assert_eq!(field(bytes, 24), 4);
        assert_eq!(field(bytes, 40), 4);
        let dfd = field(bytes, 48) as usize;
        assert_eq!(bytes[dfd + 12], 166);
        assert_eq!(
            &bytes[dfd + 13..dfd + 15],
            if index == 0 { &[1, 2] } else { &[0, 1] }
        );
    }
}

#[test]
fn ktx2_cannot_tag_one_image_as_both_srgb_color_and_linear_data() {
    let mut scene = Scene::new();
    scene.images = vec![image(4, 4, [32, 64, 128, 255].repeat(16))];
    scene.textures = vec![Texture::new(ImageId(0)), Texture::new(ImageId(0))];
    let mut material = Material::default();
    material.bindings.extend([
        TextureBinding::new(TextureRole::BaseColor, TextureId(0)),
        TextureBinding::new(TextureRole::Occlusion, TextureId(1)),
    ]);
    scene.materials = vec![material];
    let original = scene.images.clone();
    let error = TextureTranscoder::ktx2_uastc()
        .into_pass()
        .run(&mut scene, &mut PassContext::default())
        .unwrap_err();
    assert!(error.to_string().contains("texture usages"), "{error}");
    assert_eq!(scene.images, original);
}

fn field(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}
