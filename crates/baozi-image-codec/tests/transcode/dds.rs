use baozi_image_codec::{DecodeLimits, TextureTranscoder, decode_image_rgba8};
use baozi_postprocess::{CancellationToken, PassContext, PostProcessPass};
use rusty_dds::DxgiFormat;

use super::{assert_invalid, encoded, rgba, scene};

fn word(header: &mut [u8], position: usize, value: u32) {
    header[position..position + 4].copy_from_slice(&value.to_le_bytes());
}

fn header(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = vec![0; 128];
    bytes[..4].copy_from_slice(b"DDS ");
    word(&mut bytes, 4, 124); // DDS_HEADER size.
    word(&mut bytes, 8, 0x1007); // Caps, dimensions, pixel format.
    word(&mut bytes, 12, height);
    word(&mut bytes, 16, width);
    word(&mut bytes, 76, 32); // DDS_PIXELFORMAT size.
    word(&mut bytes, 108, 0x1000); // DDSCAPS_TEXTURE.
    bytes
}

fn legacy(width: u32, height: u32, fourcc: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut bytes = header(width, height);
    word(&mut bytes, 80, 4); // DDPF_FOURCC.
    bytes[84..88].copy_from_slice(fourcc);
    bytes.extend_from_slice(data);
    bytes
}

fn dx10(width: u32, height: u32, format: u32, data: &[u8]) -> Vec<u8> {
    let mut bytes = legacy(width, height, b"DX10", &[0; 20]);
    word(&mut bytes, 128, format); // DXGI_FORMAT.
    word(&mut bytes, 132, 3); // D3D10_RESOURCE_DIMENSION_TEXTURE2D.
    word(&mut bytes, 140, 1); // Array size.
    bytes.extend_from_slice(data);
    bytes
}

const RED_BC1: [u8; 8] = [0, 0xf8, 0, 0, 0, 0, 0, 0];
const HDR_RED_BC6: [u8; 16] = (0x03_u128 | (1023 << 5) | (1023 << 35)).to_le_bytes();
// BC7 mode 6 uses seven bits per endpoint component and one p-bit per endpoint.
// Both endpoints are R=254, G=0, B=0, A=128, and all texel indices are zero.
const RED_BC7: [u8; 16] =
    ((1u128 << 6) | (127 << 7) | (127 << 14) | (64 << 49) | (64 << 56)).to_le_bytes();

#[test]
fn decodes_all_advertised_dds_block_families() {
    let mut bc2 = [0x77; 16];
    bc2[8..].copy_from_slice(&RED_BC1);
    let mut bc3 = [0; 16];
    bc3[0] = 51;
    bc3[8..].copy_from_slice(&RED_BC1);
    let bc4 = [101, 0, 0, 0, 0, 0, 0, 0];
    let bc5 = [91, 0, 0, 0, 0, 0, 0, 0, 72, 0, 0, 0, 0, 0, 0, 0];
    let inputs = [
        (legacy(3, 2, b"DXT1", &RED_BC1), [255, 0, 0, 255]),
        (legacy(3, 2, b"DXT3", &bc2), [255, 0, 0, 119]),
        (legacy(3, 2, b"DXT5", &bc3), [255, 0, 0, 51]),
        (legacy(3, 2, b"ATI1", &bc4), [101, 0, 0, 255]),
        (legacy(3, 2, b"BC4U", &bc4), [101, 0, 0, 255]),
        (dx10(3, 2, 83, &bc5), [91, 72, 0, 255]),
        (dx10(3, 2, 95, &HDR_RED_BC6), [255, 0, 0, 255]),
        (dx10(3, 2, 96, &[0; 16]), [0, 0, 0, 255]),
        (dx10(3, 2, 99, &RED_BC7), [254, 0, 0, 128]),
    ];
    let mut scene = scene(inputs.iter().map(|(bytes, _)| encoded(bytes, None, None)));
    for (image, (_, pixel)) in scene.images.iter().zip(&inputs) {
        let decoded =
            decode_image_rgba8(image, DecodeLimits::default(), &CancellationToken::new()).unwrap();
        assert_eq!((decoded.width, decoded.height), (3, 2));
        assert_eq!(decoded.bytes.as_ref(), pixel.repeat(6));
    }
    TextureTranscoder::png()
        .into_pass()
        .run(&mut scene, &mut PassContext::default())
        .unwrap();
    for (image, (_, pixel)) in scene.images.iter().zip(inputs) {
        assert_eq!(rgba(image), (3, 2, pixel.repeat(6)));
    }
}

#[test]
fn signed_bc4_maps_red_for_dx10_and_legacy_headers() {
    let block = [0x80, 0, 0xc8, 1, 0, 0, 0, 0];
    let inputs = [
        dx10(3, 1, DxgiFormat::BC4_SNorm as u32, &block),
        legacy(3, 1, b"BC4S", &block),
    ];
    assert_signed_pixels(&inputs, &[0, 0, 0, 255, 128, 0, 0, 255, 255, 0, 0, 255]);
}

#[test]
fn signed_bc5_maps_red_and_green_for_dx10_and_legacy_headers() {
    let block = [0x80, 0, 0xc8, 1, 0, 0, 0, 0, 0x80, 0, 0x0f, 0, 0, 0, 0, 0];
    let inputs = [
        dx10(3, 1, DxgiFormat::BC5_SNorm as u32, &block),
        legacy(3, 1, b"BC5S", &block),
    ];
    assert_signed_pixels(&inputs, &[0, 255, 0, 255, 128, 128, 0, 255, 255, 0, 0, 255]);
}

fn assert_signed_pixels(inputs: &[Vec<u8>], pixels: &[u8]) {
    let mut scene = scene(inputs.iter().map(|bytes| encoded(bytes, None, None)));
    TextureTranscoder::png()
        .with_limits(DecodeLimits {
            max_pixel_bytes: pixels.len(),
            ..DecodeLimits::default()
        })
        .into_pass()
        .run(&mut scene, &mut PassContext::default())
        .unwrap();
    for image in &scene.images {
        let (width, height, decoded) = rgba(image);
        assert_eq!((width, height), (3, 1));
        assert_eq!(decoded, pixels);
    }
}

#[test]
fn rejects_unnormalized_rgba8_uint() {
    let bytes = dx10(1, 1, DxgiFormat::R8G8B8A8_UInt as u32, &[6, 12, 24, 255]);
    assert_invalid(encoded(&bytes, None, None), TextureTranscoder::png(), "DDS");
}

#[test]
fn decodes_uncompressed_dds_masks_and_alpha_modes() {
    let mut rgb24 = header(2, 1);
    word(&mut rgb24, 80, 0x40);
    word(&mut rgb24, 88, 24);
    word(&mut rgb24, 92, 0x00ff_0000);
    word(&mut rgb24, 96, 0x0000_ff00);
    word(&mut rgb24, 100, 0x0000_00ff);
    rgb24.extend_from_slice(&[24, 12, 6, 15, 25, 35]);
    let mut rgba8 = dx10(2, 1, 28, &[32, 0, 64, 128, 8, 8, 8, 0]);
    word(&mut rgba8, 144, 2); // DDS_ALPHA_MODE_PREMULTIPLIED.
    let mut bgra8 = dx10(2, 1, 87, &[24, 12, 6, 0, 15, 25, 35, 0]);
    word(&mut bgra8, 144, 3); // DDS_ALPHA_MODE_OPAQUE.
    let mut scene = scene([&rgb24, &rgba8, &bgra8].map(|bytes| encoded(bytes, None, None)));
    TextureTranscoder::png()
        .into_pass()
        .run(&mut scene, &mut PassContext::default())
        .unwrap();
    let opaque = (2, 1, vec![6, 12, 24, 255, 35, 25, 15, 255]);
    assert_eq!(rgba(&scene.images[0]), opaque);
    assert_eq!(
        rgba(&scene.images[1]),
        (2, 1, vec![64, 0, 128, 128, 0, 0, 0, 0])
    );
    assert_eq!(rgba(&scene.images[2]), opaque);
}

#[test]
fn validates_mip_layout_and_keeps_the_npot_base_level() {
    let payload = [RED_BC1.as_slice(), RED_BC1.as_slice(), &[0; 8]].concat();
    let mut mip_chain = legacy(5, 3, b"DXT1", &payload);
    word(&mut mip_chain, 8, 0x21007); // DDSD_MIPMAPCOUNT.
    word(&mut mip_chain, 28, 2);
    let mut scene = scene([encoded(&mip_chain, None, None)]);
    TextureTranscoder::png()
        .into_pass()
        .run(&mut scene, &mut PassContext::default())
        .unwrap();
    assert_eq!(rgba(&scene.images[0]), (5, 3, [255, 0, 0, 255].repeat(15)));

    mip_chain.pop();
    assert_invalid(
        encoded(&mip_chain, None, None),
        TextureTranscoder::png(),
        "DDS",
    );
    word(&mut mip_chain, 28, u32::MAX);
    assert_invalid(
        encoded(&mip_chain, None, None),
        TextureTranscoder::png(),
        "mip",
    );
}

#[test]
fn rejects_other_dds_dimensions_and_unsupported_layouts() {
    let mut array = dx10(4, 4, 71, &RED_BC1);
    word(&mut array, 140, 2);
    let mut cube = dx10(4, 4, 71, &RED_BC1);
    word(&mut cube, 136, 4);
    let mut volume = legacy(4, 4, b"DXT1", &RED_BC1);
    word(&mut volume, 112, 0x20_0000);
    let mut texture1d = dx10(4, 1, 71, &RED_BC1);
    word(&mut texture1d, 132, 2);
    let huge = dx10(u32::MAX, u32::MAX, 71, &RED_BC1);
    let yuv = dx10(4, 4, 100, &[0; 64]);
    for bytes in [array, cube, volume, texture1d] {
        assert_invalid(
            encoded(&bytes, None, None),
            TextureTranscoder::png(),
            "single 2D",
        );
    }
    assert_invalid(
        encoded(&huge, None, None),
        TextureTranscoder::png(),
        "dimension",
    );
    assert_invalid(encoded(&yuv, None, None), TextureTranscoder::png(), "DDS");
}
