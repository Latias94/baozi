use baozi_image_codec::{DecodeLimits, PngTranscoder};
use baozi_postprocess::{PassContext, PostProcessPass};

use super::{assert_invalid, encoded, rgba, scene};

const VP8: &[u8] = &[
    0x50, 1, 0, 0x9d, 1, 0x2a, 17, 0, 3, 0, 0, 0, 0, 0x25, 0xa4, 0, 3, 0xc1, 0, 0, 0xfe, 0xfe,
    0xc8, 0xb6, 0, 0,
];
const LOSSLESS_ALPHA: &[u8] = &[1, 7, 0x50, 0xc0, 0x88, 8, 0x44, 0x44, 0xff, 3];

fn extended_webp(alpha: &[u8]) -> Vec<u8> {
    let canvas: &[u8] = &[0x10, 0, 0, 0, 16, 0, 0, 2, 0, 0];
    let mut bytes = b"RIFF\0\0\0\0WEBP".to_vec();
    for (tag, data) in [(b"VP8X", canvas), (b"ALPH", alpha), (b"VP8 ", VP8)] {
        bytes.extend_from_slice(tag);
        bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
        bytes.extend_from_slice(data);
        bytes.resize(bytes.len() + data.len() % 2, 0);
    }
    let size = (bytes.len() - 8) as u32;
    bytes[4..8].copy_from_slice(&size.to_le_bytes());
    bytes
}

fn assert_alpha_budget(alpha: &[u8], bytes_needed: usize) {
    let bytes = extended_webp(alpha);
    let transcoder = |max_pixel_bytes| {
        PngTranscoder::default().with_limits(DecodeLimits {
            max_dimension: 17,
            max_pixel_bytes,
            max_input_bytes: bytes.len(),
        })
    };
    assert_invalid(
        encoded(&bytes, Some("image/webp"), None),
        transcoder(bytes_needed - 1),
        "pixel memory",
    );
    let mut scene = scene([encoded(&bytes, Some("image/webp"), None)]);
    transcoder(bytes_needed)
        .into_pass()
        .run(&mut scene, &mut PassContext::default())
        .unwrap();
    assert_eq!(
        rgba(&scene.images[0]),
        (17, 3, [91, 91, 91, 128].repeat(51))
    );
}

#[test]
fn lossy_webp_with_raw_alpha_budgets_padded_yuv_and_alpha() {
    let mut alpha = [128; 52];
    alpha[0] = 0;
    assert_alpha_budget(&alpha, 768 + 51 * 5);
}

#[test]
fn lossy_webp_with_lossless_alpha_budgets_both_alpha_planes() {
    assert_alpha_budget(LOSSLESS_ALPHA, 768 + 51 * 9);
}
