#[path = "transcode/dds.rs"]
mod dds;
#[path = "transcode/decode.rs"]
mod decode;
#[path = "transcode/jpeg.rs"]
mod jpeg;
#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
#[path = "transcode/parallel.rs"]
mod parallel;
#[path = "transcode/webp.rs"]
mod webp;

use baozi_core::SharedBytes;
use std::io::Cursor;

use baozi_core::{Image, ImageData, ImageId, MetadataValue, PixelFormat, Scene, Texture};
use baozi_image_codec::{DecodeLimits, TextureTranscoder};
use baozi_postprocess::{
    CancellationToken, PassContext, Pipeline, PostProcessError, PostProcessErrorKind,
    PostProcessPass,
};
use image::{ExtendedColorType, ImageEncoder, codecs};

const TGA: &[u8] = &[
    0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 1, 0, 32, 0x28, 24, 12, 6, 128, 15, 25, 35, 70,
];
const TGA_PIXELS: &[u8] = &[6, 12, 24, 128, 35, 25, 15, 70];

fn encoded(bytes: &[u8], mime: Option<&str>, uri: Option<&str>) -> ImageData {
    ImageData::Encoded {
        bytes: SharedBytes::from(bytes),
        media_type: mime.map(str::to_owned),
        uri: uri.map(str::to_owned),
    }
}

fn scene(images: impl IntoIterator<Item = ImageData>) -> Scene {
    let mut scene = Scene::new();
    scene.images.extend(images.into_iter().map(Image::new));
    scene
}

fn output_png(image: &Image) -> &[u8] {
    let ImageData::Encoded {
        bytes, media_type, ..
    } = &image.data
    else {
        panic!("expected a PNG replacement");
    };
    assert_eq!(media_type.as_deref(), Some("image/png"));
    assert!(bytes.ends_with(b"\0\0\0\0IEND\xae\x42\x60\x82"));
    bytes
}

fn rgba(image: &Image) -> (u32, u32, Vec<u8>) {
    let mut reader = png::Decoder::new(Cursor::new(output_png(image)))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!(info.bit_depth, png::BitDepth::Eight);
    reader.finish().unwrap();
    if info.color_type == png::ColorType::Rgb {
        pixels = pixels
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|&[r, g, b]| [r, g, b, 255])
            .collect();
    } else {
        assert_eq!(info.color_type, png::ColorType::Rgba);
    }
    (info.width, info.height, pixels)
}

fn fixture_png(color: png::ColorType, depth: png::BitDepth, pixels: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 2, 1);
    encoder.set_color(color);
    encoder.set_depth(depth);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(pixels).unwrap();
    writer.finish().unwrap();
    bytes
}

fn fixture_jpeg() -> Vec<u8> {
    let mut bytes = Vec::new();
    codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 100)
        .write_image(&[91; 6], 2, 1, ExtendedColorType::Rgb8)
        .unwrap();
    bytes
}

fn fixture_webp() -> Vec<u8> {
    let mut bytes = Vec::new();
    codecs::webp::WebPEncoder::new_lossless(&mut bytes)
        .write_image(TGA_PIXELS, 2, 1, ExtendedColorType::Rgba8)
        .unwrap();
    bytes
}

fn fixture_bmp() -> Vec<u8> {
    let mut bytes = Vec::new();
    codecs::bmp::BmpEncoder::new(&mut bytes)
        .write_image(&[6, 12, 24, 35, 25, 15], 2, 1, ExtendedColorType::Rgb8)
        .unwrap();
    bytes
}

fn transcode_error(data: ImageData, codec: TextureTranscoder) -> PostProcessError {
    let mut scene = scene([data]);
    let original = scene.images.clone();
    let error = codec
        .into_pass()
        .run(&mut scene, &mut PassContext::default())
        .unwrap_err();
    assert_eq!(scene.images, original);
    error
}

fn assert_invalid(data: ImageData, codec: TextureTranscoder, expected: &str) {
    let error = transcode_error(data, codec);
    assert!(
        matches!(error.kind(), PostProcessErrorKind::Invalid(message) if message.contains(expected)),
        "expected {expected:?}, got {error:?}"
    );
}

fn assert_pixel_limit(data: ImageData, codec: TextureTranscoder) {
    let error = transcode_error(data, codec);
    assert!(
        matches!(error.kind(), PostProcessErrorKind::LimitExceeded(message) if message.contains("pixel memory limit")),
        "{error:?}"
    );
}

#[test]
fn native_gltf_images_keep_bytes_and_skip_the_replacement_budget() {
    let png = fixture_png(png::ColorType::Grayscale, png::BitDepth::Eight, &[12, 250]);
    let jpeg = fixture_jpeg();
    let mut scene = scene([
        encoded(&png, Some("image/png"), Some("frame.png")),
        encoded(&jpeg, Some("IMAGE/JPG"), None),
    ]);
    let originals = scene.images.clone();
    Pipeline::new()
        .with(
            TextureTranscoder::png()
                .into_pass()
                .with_max_output_bytes(0),
        )
        .run(&mut scene)
        .unwrap();
    assert_eq!(scene.images, originals);
    for (image, original) in scene.images.iter().zip(originals) {
        match (&image.data, original.data) {
            (ImageData::Encoded { bytes, .. }, ImageData::Encoded { bytes: source, .. }) => {
                assert!(SharedBytes::ptr_eq(bytes, &source));
            }
            _ => panic!("expected original encoded images"),
        }
    }
}

#[test]
fn jpeg_with_large_app2_metadata_passes_through_with_tight_limits() {
    const APP2_BYTES: u16 = 60 * 1024;
    let mut jpeg = fixture_jpeg();
    assert_eq!(&jpeg[2..4], b"\xff\xe0");
    let app0_length = u16::from_be_bytes(jpeg[4..6].try_into().unwrap());
    let remaining = jpeg.split_off(4 + usize::from(app0_length));
    for _ in 0..4 {
        jpeg.extend_from_slice(b"\xff\xe2");
        jpeg.extend_from_slice(&(APP2_BYTES + 2).to_be_bytes());
        jpeg.extend_from_slice(b"BAOZI\0");
        jpeg.resize(jpeg.len() + usize::from(APP2_BYTES) - 6, b'.');
    }
    jpeg.extend_from_slice(&remaining);

    let source = encoded(&jpeg, Some("image/jpeg"), None);
    let mut scene = scene([source.clone()]);
    let codec = TextureTranscoder::png().with_limits(
        DecodeLimits::default()
            .with_max_dimension(2)
            .with_max_pixel_bytes(8)
            .with_max_input_bytes(jpeg.len()),
    );
    codec
        .clone()
        .into_pass()
        .with_max_output_bytes(0)
        .run(&mut scene, &mut PassContext::default())
        .unwrap();
    let (ImageData::Encoded { bytes, .. }, ImageData::Encoded { bytes: source, .. }) =
        (&scene.images[0].data, source)
    else {
        panic!("expected the original JPEG");
    };
    assert!(SharedBytes::ptr_eq(bytes, &source));
    assert_invalid(
        encoded(&jpeg[..jpeg.len() - 2], Some("image/jpeg"), None),
        codec,
        "JPEG",
    );
}

#[test]
fn jpeg_passthrough_rejects_corrupt_frame_and_scan_headers() {
    let jpeg = fixture_jpeg();
    let payload_start = |marker| {
        jpeg.windows(2)
            .position(|bytes| bytes == [0xff, marker])
            .unwrap()
            + 4
    };
    let frame_components = payload_start(0xc0) + 6;
    let scan = payload_start(0xda);
    let scan_components = scan + 1;
    let spectral_selection = scan_components + 2 * usize::from(jpeg[scan]);
    for (offset, value) in [
        (frame_components + 1, 0x01),
        (frame_components + 1, 0x10),
        (frame_components + 1, 0x31),
        (frame_components + 2, 4),
        (frame_components + 3, jpeg[frame_components]),
        (scan_components, 0xff),
        (scan_components + 1, 0x40),
        (scan_components + 1, 0x04),
        (scan_components + 2, jpeg[scan_components]),
        (spectral_selection + 1, 64),
        (spectral_selection + 2, 0x0e),
    ] {
        let mut corrupt = jpeg.clone();
        corrupt[offset] = value;
        assert_invalid(
            encoded(&corrupt, Some("image/jpeg"), None),
            TextureTranscoder::png(),
            "JPEG",
        );
    }
}

#[test]
fn png_and_jpeg_can_be_normalized_to_rgba8() {
    let png = fixture_png(
        png::ColorType::GrayscaleAlpha,
        png::BitDepth::Sixteen,
        &[0x12, 0x34, 0xab, 0xcd, 0x67, 0x89, 0x01, 0x23],
    );
    let jpeg = fixture_jpeg();
    let mut scene = scene([encoded(&png, None, None), encoded(&jpeg, None, None)]);
    Pipeline::new()
        .with(
            TextureTranscoder::png()
                .with_native_passthrough(false)
                .into_pass(),
        )
        .run(&mut scene)
        .unwrap();
    assert_eq!(
        rgba(&scene.images[0]),
        (2, 1, vec![0x12, 0x12, 0x12, 0xab, 0x67, 0x67, 0x67, 0x01])
    );
    assert_eq!(
        rgba(&scene.images[1]),
        (2, 1, vec![91, 91, 91, 255, 91, 91, 91, 255])
    );
}

#[test]
fn webp_tga_and_bmp_are_converted_without_losing_alpha_or_image_identity() {
    let webp = fixture_webp();
    let bmp = fixture_bmp();
    let mut tga_with_footer = TGA.to_vec();
    tga_with_footer.extend_from_slice(b"\0\0\0\0\0\0\0\0TRUEVISION-XFILE.\0");
    let mut scene = scene([
        encoded(&webp, Some("image/jpeg"), Some("wrong.jpg")),
        encoded(TGA, None, Some("tex/TILE.TGA?version=1")),
        encoded(&tga_with_footer, None, None),
        encoded(&bmp, None, None),
    ]);
    scene.images[1].name = Some("tile".into());
    scene.images[1]
        .metadata
        .insert("origin".into(), MetadataValue::String("archive".into()));
    scene.textures.push(Texture::new(ImageId(1)));
    Pipeline::new()
        .with(TextureTranscoder::png().into_pass())
        .run(&mut scene)
        .unwrap();
    for image in &scene.images[..3] {
        assert_eq!(rgba(image), (2, 1, TGA_PIXELS.to_vec()));
    }
    assert_eq!(
        rgba(&scene.images[3]),
        (2, 1, vec![6, 12, 24, 255, 35, 25, 15, 255])
    );
    assert!(
        matches!(&scene.images[1].data, ImageData::Encoded { uri, .. } if uri.as_deref() == Some("tex/TILE.TGA?version=1"))
    );
    assert_eq!(scene.images[1].name.as_deref(), Some("tile"));
    assert_eq!(
        scene.images[1].metadata.get("origin"),
        Some(&MetadataValue::String("archive".into()))
    );
    assert_eq!(scene.textures[0].image, ImageId(1));
}

#[test]
fn tga_rle_and_row_origin_are_respected() {
    let mut tga = TGA[..18].to_vec();
    tga[2] = 10; // RLE true-color.
    tga[12] = 1;
    tga[14] = 2;
    tga[17] = 8; // Bottom-left origin with eight alpha bits.
    tga.extend_from_slice(&[1, 24, 12, 6, 128, 15, 25, 35, 70]);
    let mut scene = scene([encoded(&tga, Some("image/x-tga"), None)]);
    TextureTranscoder::png()
        .into_pass()
        .run(&mut scene, &mut PassContext::default())
        .unwrap();
    assert_eq!(
        rgba(&scene.images[0]),
        (1, 2, vec![35, 25, 15, 70, 6, 12, 24, 128])
    );
}

#[test]
fn raw_pixels_use_channel_order_and_little_endian_components() {
    let samples: &[(PixelFormat, &[u8], [u8; 4])] = &[
        (PixelFormat::R8, &[40], [40, 0, 0, 255]),
        (PixelFormat::Rg8, &[7, 35], [7, 35, 0, 255]),
        (PixelFormat::Rgb8, &[3, 2, 1], [3, 2, 1, 255]),
        (PixelFormat::Rgba8, &[6, 12, 24, 70], [6, 12, 24, 70]),
        (PixelFormat::Bgra8, &[24, 12, 6, 70], [6, 12, 24, 70]),
        (
            PixelFormat::Rg16,
            &[0, 0x80, 0xff, 0xff],
            [128, 255, 0, 255],
        ),
        (
            PixelFormat::Rgba32Float,
            &[
                0, 0, 0x80, 0x3f, 0, 0, 0, 0x3f, 0, 0, 0, 0, 0, 0, 0x80, 0x3e,
            ],
            [255, 128, 0, 64],
        ),
    ];
    let mut scene = scene(samples.iter().map(|(format, bytes, _)| ImageData::Pixels {
        width: 1,
        height: 1,
        format: *format,
        bytes: SharedBytes::from(*bytes),
    }));
    Pipeline::new()
        .with(TextureTranscoder::png().into_pass())
        .run(&mut scene)
        .unwrap();
    for (image, (_, _, expected)) in scene.images.iter().zip(samples) {
        assert_eq!(rgba(image), (1, 1, expected.to_vec()));
    }
}

#[test]
fn unknown_bytes_and_external_references_are_preserved() {
    let mut scene = scene([
        encoded(b"opaque codec", Some("image/vnd.other"), None),
        ImageData::External {
            uri: "file:///does-not-exist.tga".into(),
            media_type: Some("image/x-tga".into()),
        },
    ]);
    let originals = scene.images.clone();
    Pipeline::new()
        .with(
            TextureTranscoder::png()
                .with_native_passthrough(false)
                .into_pass()
                .with_max_output_bytes(0),
        )
        .run(&mut scene)
        .unwrap();
    assert_eq!(scene.images, originals);
}

#[test]
fn jpeg_magic_requires_the_next_marker_prefix() {
    let short = b"\xff\xd8";
    let mut scene = scene([encoded(short, None, None)]);
    let original = scene.images.clone();
    TextureTranscoder::png()
        .into_pass()
        .run(&mut scene, &mut PassContext::default())
        .unwrap();
    assert_eq!(scene.images, original);
    for data in [
        encoded(short, Some("image/jpeg"), None),
        encoded(short, None, Some("image.JPG?revision=1")),
    ] {
        assert_invalid(data, TextureTranscoder::png(), "JPEG");
    }
}

#[test]
fn bmp_magic_respects_media_type_and_minimum_header_length() {
    let bmp = fixture_bmp();
    let mut scene = scene([
        encoded(&bmp, Some("image/vnd.other"), None),
        encoded(&bmp, Some("image/vnd.other"), Some("texture.bmp")),
        encoded(b"BMshort", Some("image/vnd.other"), Some("texture.bmp")),
        encoded(b"BMshort", Some("application/octet-stream"), None),
        encoded(b"short", None, Some("DATA:image/bmp;base64,QUJD.bmp")),
    ]);
    let originals = scene.images.clone();
    TextureTranscoder::png()
        .into_pass()
        .run(&mut scene, &mut PassContext::default())
        .unwrap();
    assert_eq!(scene.images, originals);
    for uri in ["texture.bmp", "texture.tga"] {
        assert_invalid(
            encoded(&bmp, Some("image/png"), Some(uri)),
            TextureTranscoder::png(),
            "PNG",
        );
    }
}

#[test]
fn jpeg_passthrough_rejects_dac_and_malformed_table_segments() {
    let sof_sos_eoi: &[u8] = &[
        0xff, 0xc0, 0x00, 0x0b, 0x08, 0x00, 0x01, 0x00, 0x01, 0x01, 0x01, 0x11, 0x00, // SOF0
        0xff, 0xda, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3f, 0x00, // SOS
        0x00, 0xff, 0xd9, // entropy + EOI
    ];
    let mut valid_dqt = vec![0xff, 0xdb, 0x00, 0x43, 0x00];
    valid_dqt.extend_from_slice(&[1; 64]);

    let mut missing_dqt = vec![0xff, 0xd8];
    missing_dqt.extend_from_slice(sof_sos_eoi);

    let mut with_dac = vec![0xff, 0xd8];
    with_dac.extend_from_slice(&valid_dqt);
    with_dac.extend_from_slice(&[0xff, 0xcc, 0x00, 0x02]);
    with_dac.extend_from_slice(sof_sos_eoi);

    let mut bad_dqt = vec![0xff, 0xd8, 0xff, 0xdb, 0x00, 0x02];
    bad_dqt.extend_from_slice(sof_sos_eoi);

    let mut bad_dht = vec![0xff, 0xd8];
    bad_dht.extend_from_slice(&valid_dqt);
    bad_dht.extend_from_slice(&[0xff, 0xc4, 0x00, 0x03, 0xff]);
    bad_dht.extend_from_slice(sof_sos_eoi);

    let mut bad_dri = vec![0xff, 0xd8];
    bad_dri.extend_from_slice(&valid_dqt);
    bad_dri.extend_from_slice(&[0xff, 0xdd, 0x00, 0x03, 0x00]);
    bad_dri.extend_from_slice(sof_sos_eoi);

    for bytes in [missing_dqt, with_dac, bad_dqt, bad_dht, bad_dri] {
        assert_invalid(
            encoded(&bytes, Some("image/jpeg"), None),
            TextureTranscoder::png(),
            "JPEG",
        );
    }
}

#[test]
fn bmp_magic_accepts_unspecified_media_types() {
    let bmp = fixture_bmp();
    let mut scene = scene(
        [
            None,
            Some(""),
            Some(" ; extension=value"),
            Some(" ApPlIcAtIoN/OCtEt-StReAm ; extension=value"),
        ]
        .map(|mime| encoded(&bmp, mime, None)),
    );
    TextureTranscoder::png()
        .into_pass()
        .run(&mut scene, &mut PassContext::default())
        .unwrap();
    for image in &scene.images {
        assert_eq!(rgba(image), (2, 1, vec![6, 12, 24, 255, 35, 25, 15, 255]));
    }
}

#[test]
fn tga_footer_survives_up_to_three_zero_alignment_bytes() {
    let mut tga = TGA.to_vec();
    tga.extend_from_slice(b"\0\0\0\0\0\0\0\0TRUEVISION-XFILE.\0\0\0\0\0");
    let mut scene = scene((0..=4).map(|trim| encoded(&tga[..tga.len() - trim], None, None)));
    let unrecognized = scene.images[0].clone();
    TextureTranscoder::png()
        .into_pass()
        .run(&mut scene, &mut PassContext::default())
        .unwrap();
    assert_eq!(scene.images[0], unrecognized);
    for image in &scene.images[1..] {
        assert_eq!(rgba(image), (2, 1, TGA_PIXELS.to_vec()));
    }
}

#[test]
fn recognized_malformed_headers_fail_and_leave_the_source_untouched() {
    for (data, expected) in [
        (encoded(b"\x89PNG\r\n\x1a\nshort", None, None), "PNG"),
        (encoded(b"\xff\xd8\xff\xd9", None, None), "JPEG"),
        (encoded(b"RIFF\xff\xff\xff\xffWEBP", None, None), "WebP"),
        (encoded(b"BMshort", Some("image/bmp"), None), "BMP"),
        (encoded(&[0; 5], Some("image/x-tga"), None), "TGA"),
        (encoded(b"DDS short", None, None), "DDS"),
    ] {
        assert_invalid(data, TextureTranscoder::png(), expected);
    }
    let mut invalid_tga = TGA.to_vec();
    invalid_tga[2] = 0;
    assert_invalid(
        encoded(&invalid_tga, None, Some("invalid.tga")),
        TextureTranscoder::png(),
        "TGA",
    );
}

#[test]
fn checks_dimensions_and_pixel_memory_before_decoding() {
    let codec = |limits| TextureTranscoder::png().with_limits(limits);
    let tga = || encoded(TGA, Some("image/x-tga"), None);
    assert_invalid(
        tga(),
        codec(DecodeLimits::default().with_max_dimension(1)),
        "dimension",
    );
    assert_pixel_limit(
        tga(),
        codec(DecodeLimits::default().with_max_pixel_bytes(7)),
    );
    assert_invalid(
        tga(),
        codec(DecodeLimits::default().with_max_input_bytes(TGA.len() - 1)),
        "input byte",
    );
    let short_huge = [
        0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 24, 0x20,
    ];
    assert_invalid(
        encoded(&short_huge, Some("image/x-tga"), None),
        TextureTranscoder::png(),
        "dimension",
    );

    let bmp = fixture_bmp();
    assert_pixel_limit(
        encoded(&bmp, None, None),
        // The RGBA8 plane fits, but the decoded RGB plane also needs space.
        codec(DecodeLimits::default().with_max_pixel_bytes(8)),
    );
}

#[test]
fn checks_png_and_jpeg_dimensions_even_when_passing_through() {
    let png = fixture_png(png::ColorType::Grayscale, png::BitDepth::Eight, &[12, 250]);
    let jpeg = fixture_jpeg();
    for bytes in [png, jpeg] {
        assert_invalid(
            encoded(&bytes, None, None),
            TextureTranscoder::png().with_limits(DecodeLimits::default().with_max_dimension(1)),
            "dimension",
        );
    }
}

#[test]
fn rejects_invalid_raw_length_and_non_normalized_floats() {
    assert_invalid(
        ImageData::Pixels {
            width: 1,
            height: 1,
            format: PixelFormat::Bgra8,
            bytes: SharedBytes::from([0; 3]),
        },
        TextureTranscoder::png(),
        "pixel byte count",
    );
    for value in [f32::NAN, f32::INFINITY, -0.25, 1.5] {
        assert_invalid(
            ImageData::Pixels {
                width: 1,
                height: 1,
                format: PixelFormat::R32Float,
                bytes: SharedBytes::from(value.to_le_bytes()),
            },
            TextureTranscoder::png(),
            "finite in [0, 1]",
        );
    }
}

#[test]
fn webp_extended_canvas_cannot_hide_a_larger_frame() {
    let webp = fixture_webp();
    assert_eq!(&webp[12..16], b"VP8L");
    let mut extended = webp[..12].to_vec();
    extended.extend_from_slice(b"VP8X\x0a\0\0\0\x10\0\0\0\0\0\0\0\0\0"); // 1x1 canvas, 2x1 frame.
    extended.extend_from_slice(&webp[12..]);
    let riff_size = u32::try_from(extended.len() - 8).unwrap();
    extended[4..8].copy_from_slice(&riff_size.to_le_bytes());
    assert_invalid(
        encoded(&extended, None, None),
        TextureTranscoder::png(),
        "canvas",
    );
}

#[test]
fn output_ceiling_covers_iend_and_the_aggregate_pass_budget() {
    let image = || encoded(TGA, Some("image/x-tga"), None);
    let mut converted = scene([image()]);
    TextureTranscoder::png()
        .into_pass()
        .run(&mut converted, &mut PassContext::default())
        .unwrap();
    let png_len = output_png(&converted.images[0]).len();
    let mut exact_fit = scene([image()]);
    TextureTranscoder::png()
        .into_pass()
        .with_max_output_bytes(png_len)
        .run(&mut exact_fit, &mut PassContext::default())
        .unwrap();
    assert_eq!(exact_fit.images, converted.images);

    for (count, budget) in [(1, 0), (1, png_len - 1), (2, 2 * png_len - 1)] {
        let mut scene = scene((0..count).map(|_| image()));
        let original = scene.images.clone();
        let error = TextureTranscoder::png()
            .into_pass()
            .with_max_output_bytes(budget)
            .run(&mut scene, &mut PassContext::default())
            .unwrap_err();
        assert!(
            matches!(error.kind(), PostProcessErrorKind::Invalid(message) if message.contains("output budget")),
            "{error:?}"
        );
        assert_eq!(scene.images, original);
    }
}

#[test]
fn preserves_source_when_cancelled() {
    let mut scene = scene([encoded(TGA, Some("image/x-tga"), None)]);
    let originals = scene.images.clone();
    let cancel = CancellationToken::new();
    cancel.cancel();
    let mut context = PassContext::default().with_cancellation(cancel);
    let error = TextureTranscoder::png()
        .into_pass()
        .run(&mut scene, &mut context)
        .unwrap_err();
    assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
    assert_eq!(scene.images, originals);
}

#[test]
fn png_passthrough_validates_idat_framing_and_checksum() {
    let png = fixture_png(png::ColorType::Grayscale, png::BitDepth::Eight, &[12, 250]);
    let idat = png.windows(4).position(|bytes| bytes == b"IDAT").unwrap();
    let mut bad_length = png.clone();
    bad_length[idat - 4..idat].copy_from_slice(&0x10000u32.to_be_bytes());
    let mut bad_crc = png;
    bad_crc[idat + 4] ^= 1;
    for bytes in [bad_length, bad_crc] {
        assert_invalid(
            encoded(&bytes, Some("image/png"), None),
            TextureTranscoder::png(),
            "PNG",
        );
    }
}

#[test]
fn decodes_interlaced_png_and_lossy_webp() {
    // A 2x2 RGBA PNG with pixels encoded in Adam7 passes 1, 6 and 7.
    const ADAM7: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 2, 0, 0, 0, 2, 8, 6,
        0, 0, 1, 5, 177, 61, 178, 0, 0, 0, 27, 73, 68, 65, 84, 120, 156, 99, 96, 227, 145, 112, 99,
        80, 150, 228, 111, 96, 96, 100, 98, 102, 97, 101, 99, 231, 0, 0, 15, 245, 1, 96, 253, 86,
        141, 108, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    // cwebp -q 100 from a 2x1 PPM with constant RGB (91, 91, 91).
    const VP8: &[u8] = &[
        82, 73, 70, 70, 38, 0, 0, 0, 87, 69, 66, 80, 86, 80, 56, 32, 26, 0, 0, 0, 48, 1, 0, 157, 1,
        42, 2, 0, 1, 0, 0, 0, 0, 37, 164, 0, 3, 112, 0, 254, 254, 200, 182, 0, 0, 0,
    ];
    assert_pixel_limit(
        encoded(VP8, None, None),
        TextureTranscoder::png().with_limits(DecodeLimits::default().with_max_pixel_bytes(389)),
    );
    let mut scene = scene([ADAM7, VP8].map(|bytes| encoded(bytes, None, None)));
    Pipeline::new()
        .with(
            TextureTranscoder::png()
                .with_native_passthrough(false)
                .into_pass(),
        )
        .run(&mut scene)
        .unwrap();
    assert_eq!(
        rgba(&scene.images[0]),
        (
            2,
            2,
            vec![6, 12, 24, 70, 35, 25, 15, 128, 1, 2, 3, 4, 5, 6, 7, 8]
        )
    );
    assert_eq!(
        rgba(&scene.images[1]),
        (2, 1, vec![91, 91, 91, 255, 91, 91, 91, 255])
    );
}

#[test]
fn tga_without_declared_alpha_does_not_treat_the_padding_byte_as_opacity() {
    let mut tga = TGA.to_vec();
    tga[17] = 0x20;
    let mut scene = scene([encoded(&tga, Some("image/x-tga"), None)]);
    TextureTranscoder::png()
        .into_pass()
        .run(&mut scene, &mut PassContext::default())
        .unwrap();
    assert_eq!(
        rgba(&scene.images[0]),
        (2, 1, vec![6, 12, 24, 255, 35, 25, 15, 255])
    );
}

#[test]
fn tga_bottom_origin_does_not_flip_past_the_index_plane() {
    // Two BGR palette entries followed by indices in bottom-to-top order.
    let tga = [
        0, 1, 1, 0, 0, 2, 0, 24, 0, 0, 0, 0, 2, 0, 2, 0, 8, 0, 0, 0, 255, 0, 255, 0, 0, 0, 1, 1,
    ];
    let mut scene = scene([encoded(&tga, Some("image/x-tga"), None)]);
    TextureTranscoder::png()
        .into_pass()
        .run(&mut scene, &mut PassContext::default())
        .unwrap();
    assert_eq!(
        rgba(&scene.images[0]),
        (
            2,
            2,
            vec![
                0, 255, 0, 255, 0, 255, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255
            ]
        )
    );
}
