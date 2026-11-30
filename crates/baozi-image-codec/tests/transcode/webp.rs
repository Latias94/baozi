use baozi_image_codec::{DecodeLimits, TextureTranscoder};
use baozi_postprocess::{PassContext, PostProcessPass};

use super::{assert_invalid, encoded, rgba, scene};

const VP8: &[u8] = &[
    0x50, 1, 0, 0x9d, 1, 0x2a, 17, 0, 3, 0, 0, 0, 0, 0x25, 0xa4, 0, 3, 0xc1, 0, 0, 0xfe, 0xfe,
    0xc8, 0xb6, 0, 0,
];
const LOSSLESS_ALPHA: &[u8] = &[1, 7, 0x50, 0xc0, 0x88, 8, 0x44, 0x44, 0xff, 3];
const LOSSLESS_PREDICTOR_COLOR_ENTROPY: &[u8] = &[
    0x81, 0x8c, 0x88, 0x18, 0x44, 0x44, 0x04, 0x21, 0x22, 0x22, 0x06, 0x30, 0x22, 0x22, 0, 0, 0, 0,
    0, 0,
];

fn extended_webp(alpha: &[u8]) -> Vec<u8> {
    let canvas: &[u8] = &[0x10, 0, 0, 0, 16, 0, 0, 2, 0, 0];
    webp_riff(&[(b"VP8X", canvas), (b"ALPH", alpha), (b"VP8 ", VP8)])
}

fn webp_riff(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut bytes = b"RIFF\0\0\0\0WEBP".to_vec();
    for &(tag, data) in chunks {
        bytes.extend_from_slice(tag);
        bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
        bytes.extend_from_slice(data);
        bytes.resize(bytes.len() + data.len() % 2, 0);
    }
    let size = (bytes.len() - 8) as u32;
    bytes[4..8].copy_from_slice(&size.to_le_bytes());
    bytes
}

fn assert_plane_budget(bytes: &[u8], bytes_needed: usize, pixel: [u8; 4]) {
    let transcoder = |max_pixel_bytes| {
        TextureTranscoder::png().with_limits(
            DecodeLimits::default()
                .with_max_dimension(17)
                .with_max_pixel_bytes(max_pixel_bytes)
                .with_max_input_bytes(bytes.len()),
        )
    };
    assert_invalid(
        encoded(bytes, Some("image/webp"), None),
        transcoder(bytes_needed - 1),
        "pixel memory",
    );
    let mut scene = scene([encoded(bytes, Some("image/webp"), None)]);
    transcoder(bytes_needed)
        .into_pass()
        .run(&mut scene, &mut PassContext::default())
        .unwrap();
    assert_eq!(rgba(&scene.images[0]), (17, 3, pixel.repeat(51)));
}

#[test]
fn lossy_webp_with_raw_alpha_budgets_padded_yuv_and_alpha() {
    let mut alpha = [128; 52];
    alpha[0] = 0;
    assert_plane_budget(&extended_webp(&alpha), 768 + 51 * 5, [91, 91, 91, 128]);
}

#[test]
fn lossy_webp_with_lossless_alpha_budgets_alpha_and_transform_planes() {
    let alpha_with_maps = [&[1][..], LOSSLESS_PREDICTOR_COLOR_ENTROPY].concat();
    for alpha in [LOSSLESS_ALPHA, &alpha_with_maps] {
        assert_plane_budget(
            &extended_webp(alpha),
            768 + 51 * 9 + 5 * 8 + 256 * 4,
            [91, 91, 91, 128],
        );
    }
}

#[test]
fn lossless_webp_budgets_transform_and_entropy_planes() {
    for (alpha_flag, rgba_and_output_bpp) in [(0, 7), (0x10, 4)] {
        let data = [
            &[0x2f, 16, 0x80, 0, alpha_flag][..],
            LOSSLESS_PREDICTOR_COLOR_ENTROPY,
        ]
        .concat();
        assert_plane_budget(
            &webp_riff(&[(b"VP8L", &data)]),
            51 * rgba_and_output_bpp + 5 * (8 + 6) + 256 * 4,
            [0, 128, 0, 255],
        );
    }
}
