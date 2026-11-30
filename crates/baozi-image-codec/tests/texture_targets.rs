use baozi_core::SharedBytes;
use std::io::Cursor;

use baozi_core::{
    Image, ImageData, ImageId, Material, PixelFormat, Scene, Texture, TextureBinding, TextureId,
    TextureRole,
};
use baozi_image_codec::TextureTranscoder;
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
