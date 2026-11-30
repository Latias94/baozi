use baozi_core::SharedBytes;

use baozi_core::{Image, ImageData, ImageId, MetadataValue, PixelFormat, Scene, Texture};
use baozi_postprocess::{
    CancellationToken, ImageTranscodeRequest, ImageTranscoder, PassContext, Pipeline,
    PostProcessError, PostProcessErrorKind, PostProcessPass, TranscodeImages, TranscodedImage,
};

// Uncompressed TGA and PNG for the same single RGB pixel.
const TGA: &[u8] = &[
    0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 24, 0x20, 24, 12, 6,
];
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x60, 0xe3, 0x91, 0x00,
    0x00, 0x00, 0x46, 0x00, 0x2b, 0x41, 0x0f, 0x1b, 0x79, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e,
    0x44, 0xae, 0x42, 0x60, 0x82,
];

struct Plugin<F>(F);

impl<F> ImageTranscoder for Plugin<F>
where
    F: Fn(ImageTranscodeRequest<'_>) -> Result<Option<TranscodedImage>, PostProcessError>
        + Send
        + Sync,
{
    fn transcode(
        &self,
        request: ImageTranscodeRequest<'_>,
    ) -> Result<Option<TranscodedImage>, PostProcessError> {
        (self.0)(request)
    }
}

fn pass(
    plugin: impl Fn(ImageTranscodeRequest<'_>) -> Result<Option<TranscodedImage>, PostProcessError>
    + Send
    + Sync
    + 'static,
) -> TranscodeImages {
    TranscodeImages::new(Plugin(plugin))
}

fn external(uri: &str) -> Image {
    Image::new(ImageData::External {
        uri: uri.into(),
        media_type: Some("image/x-tga".into()),
    })
}

fn png() -> TranscodedImage {
    TranscodedImage::new(SharedBytes::from(PNG), "image/png")
}

#[test]
fn replaces_selected_images_in_place_and_preserves_provenance() {
    let existing_png = SharedBytes::from(PNG);
    let mut scene = Scene::new();
    scene.images = vec![
        Image::new(ImageData::Encoded {
            bytes: SharedBytes::from(TGA),
            media_type: Some("image/x-tga".into()),
            uri: Some("images/Tile%20One.tga".into()),
        }),
        external("other.tga"),
        Image::new(ImageData::Pixels {
            width: 1,
            height: 1,
            format: PixelFormat::Rgb8,
            bytes: SharedBytes::from([6, 12, 24]),
        }),
        Image::new(ImageData::Encoded {
            bytes: existing_png.clone(),
            media_type: Some("image/png".into()),
            uri: Some("existing.png".into()),
        }),
    ];
    scene.images[0].name = Some("Tile One".into());
    scene.images[0]
        .metadata
        .insert("source".into(), MetadataValue::String("archive".into()));
    scene.textures = vec![Texture::new(ImageId(0)), Texture::new(ImageId(0))];
    scene.validate().unwrap();
    let textures = scene.textures.clone();
    let skipped = scene.images[3].clone();

    let pass = pass(|request| {
        request.check_cancelled()?;
        match request.source {
            ImageData::Encoded { bytes, .. } if bytes.as_ref() == PNG => return Ok(None),
            ImageData::Encoded { bytes, .. } => assert_eq!(bytes.as_ref(), TGA),
            ImageData::External { uri, .. } => assert_eq!(uri, "other.tga"),
            ImageData::Pixels { bytes, .. } => assert_eq!(bytes.as_ref(), [6, 12, 24]),
            _ => panic!("unexpected source image"),
        }
        Ok(Some(png()))
    });
    Pipeline::new()
        .with(pass.with_max_output_bytes(PNG.len() * 3))
        .run(&mut scene)
        .unwrap();

    let uris = [Some("images/Tile%20One.tga"), Some("other.tga"), None];
    for (image, original_uri) in scene.images.iter().zip(uris) {
        let ImageData::Encoded {
            bytes,
            media_type,
            uri,
        } = &image.data
        else {
            panic!("expected encoded replacement");
        };
        assert_eq!(bytes.as_ref(), PNG);
        assert_eq!(media_type.as_deref(), Some("image/png"));
        assert_eq!(uri.as_deref(), original_uri);
    }
    assert_eq!(scene.images[0].name.as_deref(), Some("Tile One"));
    assert_eq!(
        scene.images[0].metadata.get("source"),
        Some(&MetadataValue::String("archive".into()))
    );
    assert_eq!(scene.textures, textures);
    assert_eq!(scene.images[3], skipped);
    let ImageData::Encoded { bytes, .. } = &scene.images[3].data else {
        panic!("expected original encoded image");
    };
    assert!(SharedBytes::ptr_eq(bytes, &existing_png));
}

#[test]
fn rejects_empty_bytes_and_invalid_image_mime_before_committing() {
    for (bytes, media_type) in [
        (&[][..], "image/png"),
        (PNG, "text/plain"),
        (PNG, "image/"),
        (PNG, "image/png; foo=bar"),
    ] {
        let mut scene = Scene::new();
        scene.images = vec![external("first.tga"), external("invalid.tga")];
        let originals = scene.images.clone();
        let error = pass(move |request| {
            let ImageData::External { uri, .. } = request.source else {
                panic!("expected external source image");
            };
            Ok(Some(if uri == "invalid.tga" {
                TranscodedImage::new(SharedBytes::from(bytes), media_type)
            } else {
                png()
            }))
        })
        .run(&mut scene, &mut PassContext::default())
        .unwrap_err();

        assert!(
            matches!(error.kind(), PostProcessErrorKind::Invalid(message) if message.contains("image 1"))
        );
        assert_eq!(scene.images, originals);
    }
}

#[test]
fn enforces_a_cumulative_limit_and_passes_the_remaining_allowance() {
    let mut scene = Scene::new();
    scene.images = vec![external("first.tga"), external("second.tga")];
    let originals = scene.images.clone();
    let limit = PNG.len() * 2 - 1;
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(2)
        .build()
        .unwrap();
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    let mut context = PassContext::default().with_thread_pool(&pool);
    #[cfg(not(all(feature = "parallel", not(target_family = "wasm"))))]
    let mut context = PassContext::default();

    let error = pass(move |request| {
        let ImageData::External { uri, .. } = request.source else {
            panic!("expected external source image");
        };
        let expected = if uri == "first.tga" {
            limit
        } else {
            limit - PNG.len()
        };
        assert_eq!(request.max_output_bytes, expected);
        Ok(Some(png()))
    })
    .with_max_output_bytes(limit)
    .run(&mut scene, &mut context)
    .unwrap_err();

    assert!(
        matches!(error.kind(), PostProcessErrorKind::Invalid(message) if message.contains("output budget"))
    );
    assert_eq!(scene.images, originals);
}

#[test]
fn plugin_observes_both_cancellation_sources_and_the_pass_discards_staged_images() {
    for use_flag in [false, true] {
        let token = CancellationToken::new();
        let mut context = if use_flag {
            PassContext::new().with_cancellation(token.clone())
        } else {
            PassContext::default().with_cancellation(token.clone())
        };
        let cancel = token.clone();
        let mut scene = Scene::new();
        scene.images = vec![external("first.tga"), external("cancel.tga")];
        let originals = scene.images.clone();

        let error = pass(move |request| {
            let ImageData::External { uri, .. } = request.source else {
                panic!("expected external source image");
            };
            request.check_cancelled()?;
            if uri == "cancel.tga" {
                cancel.cancel();
                let error = request.check_cancelled().unwrap_err();
                assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
                return Err(PostProcessError::invalid("codec stopped encoding"));
            }
            Ok(Some(png()))
        })
        .run(&mut scene, &mut context)
        .unwrap_err();

        assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
        assert_eq!(scene.images, originals);
    }
}
