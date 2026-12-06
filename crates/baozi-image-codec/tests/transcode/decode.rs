use baozi_core::SharedBytes;

use baozi_core::{Image, ImageData, ImageId, MetadataValue, PixelFormat, Texture};
use baozi_image_codec::{DecodeImagesToRaw, DecodeLimits, decode_image_rgba8};
use baozi_postprocess::{
    CancellationToken, PassContext, Pipeline, PostProcessErrorKind, PostProcessPass,
};
use image::{ExtendedColorType, ImageEncoder, codecs::bmp::BmpEncoder};

use super::{
    TGA, TGA_PIXELS, encoded, fixture_bmp, fixture_jpeg, fixture_png, fixture_webp, scene,
};

#[test]
fn direct_decode_and_pipeline_produce_rgba_pixels_for_standard_rasters() {
    let png = fixture_png(png::ColorType::Rgba, png::BitDepth::Eight, TGA_PIXELS);
    let inputs: [(_, _, &[u8]); 5] = [
        (png, "image/png", TGA_PIXELS),
        (
            fixture_jpeg(),
            "image/jpeg",
            &[91, 91, 91, 255, 91, 91, 91, 255],
        ),
        (fixture_webp(), "image/webp", TGA_PIXELS),
        (TGA.to_vec(), "image/x-tga", TGA_PIXELS),
        (
            fixture_bmp(),
            "image/bmp",
            &[6, 12, 24, 255, 35, 25, 15, 255],
        ),
    ];
    let mut scene = scene(
        inputs
            .iter()
            .map(|(bytes, mime, _)| encoded(bytes, Some(mime), None)),
    );
    scene.images[0].name = Some("tile".into());
    scene.images[0]
        .metadata
        .insert("origin".into(), MetadataValue::Bool(true));
    scene.textures.push(Texture::new(ImageId(0)));
    scene.images.push(Image::new(ImageData::External {
        uri: "missing.png".into(),
        media_type: None,
    }));
    let external = scene.images.last().unwrap().clone();

    let token = CancellationToken::new();
    for (image, (_, _, expected)) in scene.images.iter().zip(&inputs) {
        let decoded = decode_image_rgba8(image, DecodeLimits::default(), &token).unwrap();
        assert_eq!((decoded.width, decoded.height), (2, 1));
        assert_eq!(decoded.bytes.as_ref(), *expected);
    }
    Pipeline::new()
        .with(DecodeImagesToRaw::new())
        .run(&mut scene)
        .unwrap();
    for (image, (_, _, expected)) in scene.images.iter().zip(inputs) {
        assert!(matches!(&image.data,
            ImageData::Pixels { width: 2, height: 1, format: PixelFormat::Rgba8, bytes }
                if bytes.as_ref() == expected
        ));
    }
    assert_eq!(scene.images[0].name.as_deref(), Some("tile"));
    assert_eq!(
        scene.images[0].metadata["origin"],
        MetadataValue::Bool(true)
    );
    assert_eq!(scene.textures[0].image, ImageId(0));
    assert_eq!(scene.images.last().unwrap(), &external);
}

#[test]
fn rgb_raster_expansion_preserves_both_rows_and_the_decode_limit() {
    let mut bmp = Vec::new();
    BmpEncoder::new(&mut bmp)
        .write_image(
            &[
                1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18,
            ],
            3,
            2,
            ExtendedColorType::Rgb8,
        )
        .unwrap();
    let image = Image::new(encoded(&bmp, Some("image/bmp"), None));
    let token = CancellationToken::new();
    // Include RGB decoder storage and the RGBA allocation if the vector grows by moving.
    let mut limits = DecodeLimits::default().with_max_pixel_bytes(6 * (3 + 4));
    let decoded = decode_image_rgba8(&image, limits, &token).unwrap();
    assert_eq!((decoded.width, decoded.height), (3, 2));
    assert_eq!(
        decoded.bytes.as_ref(),
        &[
            1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 10, 11, 12, 255, 13, 14, 15, 255, 16, 17, 18,
            255
        ]
    );

    limits.max_pixel_bytes -= 1;
    let error = decode_image_rgba8(&image, limits, &token).unwrap_err();
    assert!(
        matches!(error.kind(), PostProcessErrorKind::LimitExceeded(message) if message.contains("pixel memory limit of 41 bytes")),
        "{error:?}"
    );
}

#[test]
fn rgba16_png_working_budget_and_malformed_data_have_distinct_error_kinds() {
    let mut png = fixture_png(png::ColorType::Rgba, png::BitDepth::Sixteen, &[255; 16]);
    let token = CancellationToken::new();
    let limits = DecodeLimits::default().with_max_pixel_bytes(24);
    let image = Image::new(encoded(&png, Some("image/png"), None));
    assert_eq!(
        decode_image_rgba8(&image, limits, &token)
            .unwrap()
            .bytes
            .as_ref(),
        &[255; 8]
    );
    let error = decode_image_rgba8(&image, limits.with_max_pixel_bytes(23), &token).unwrap_err();
    assert!(matches!(
        error.kind(),
        PostProcessErrorKind::LimitExceeded(_)
    ));

    png.truncate(png.len() - 12);
    let malformed = Image::new(encoded(&png, Some("image/png"), None));
    let error = decode_image_rgba8(&malformed, limits, &token).unwrap_err();
    assert!(matches!(error.kind(), PostProcessErrorKind::Invalid(_)));
}

#[test]
fn owned_rgba_budget_rejects_large_png_from_its_header() {
    // An 8192×4097 RGBA8 plane exceeds 128 MiB by one row.
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x20\0\0\0\x10\x01\x08\x06\0\0\0\x11\x95\xbc\xae";
    let image = Image::new(encoded(png, Some("image/png"), None));
    let error =
        decode_image_rgba8(&image, DecodeLimits::default(), &CancellationToken::new()).unwrap_err();
    assert!(
        matches!(error.kind(), PostProcessErrorKind::LimitExceeded(message) if message.contains("pixel memory limit of 134217728 bytes")),
        "{error:?}"
    );
}

#[test]
fn already_packed_rgba_pixels_share_storage_and_honor_limits() {
    let bytes: SharedBytes = SharedBytes::from(TGA_PIXELS);
    let image = Image::new(ImageData::Pixels {
        width: 2,
        height: 1,
        format: PixelFormat::Rgba8,
        bytes: bytes.clone(),
    });
    let token = CancellationToken::new();
    let result = decode_image_rgba8(&image, DecodeLimits::default(), &token).unwrap();
    assert!(SharedBytes::ptr_eq(&result.bytes, &bytes));
    let result = decode_image_rgba8(
        &image,
        DecodeLimits::default().with_max_dimension(1),
        &token,
    );
    assert!(result.unwrap_err().to_string().contains("dimensions"));

    token.cancel();
    let error = decode_image_rgba8(&image, DecodeLimits::default(), &token).unwrap_err();
    assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
}

#[test]
fn raw_decode_pass_does_not_commit_when_a_later_image_fails() {
    let png = fixture_png(png::ColorType::Rgba, png::BitDepth::Eight, TGA_PIXELS);
    for (second, limit, expected) in [
        (encoded(b"unsupported data", None, None), 16, "unsupported"),
        (encoded(&png, Some("image/png"), None), 15, "output budget"),
    ] {
        let mut scene = scene([encoded(&png, Some("image/png"), None), second]);
        let original = scene.images.clone();
        let pass = DecodeImagesToRaw::new().with_max_output_bytes(limit);
        let error = pass
            .run(&mut scene, &mut PassContext::default())
            .unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
        assert_eq!(scene.images, original);

        let cancel = baozi_core::CancellationToken::new();
        cancel.cancel();
        let error = pass
            .run(
                &mut scene,
                &mut PassContext::new().with_cancellation(cancel.clone()),
            )
            .unwrap_err();
        assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
        assert_eq!(scene.images, original);
    }
}
