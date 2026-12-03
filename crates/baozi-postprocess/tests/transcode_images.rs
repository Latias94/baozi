use std::sync::Mutex;

use baozi_core::{
    AlphaMode, BlendMode, Image, ImageData, ImageId, Material, MetadataValue, PixelFormat, Scene,
    SharedBytes, Texture, TextureBinding, TextureChannel, TextureChannelSwizzle, TextureRole,
};
use baozi_postprocess::{
    CancellationToken, ImageTextureUsage, ImageTranscodeRequest, ImageTranscoder, PassContext,
    Pipeline, PostProcessError, PostProcessErrorKind, PostProcessPass, PostProcessProgress,
    TranscodeImages, TranscodedImage,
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

struct Plugin<F> {
    transcode: F,
    parallel: bool,
}

impl<F> ImageTranscoder for Plugin<F>
where
    F: Fn(ImageTranscodeRequest<'_>) -> Result<Option<TranscodedImage>, PostProcessError>
        + Send
        + Sync,
{
    fn supports_parallel_transcode(&self) -> bool {
        self.parallel
    }

    fn transcode(
        &self,
        request: ImageTranscodeRequest<'_>,
    ) -> Result<Option<TranscodedImage>, PostProcessError> {
        (self.transcode)(request)
    }
}

fn pass(
    plugin: impl Fn(ImageTranscodeRequest<'_>) -> Result<Option<TranscodedImage>, PostProcessError>
    + Send
    + Sync
    + 'static,
) -> TranscodeImages {
    TranscodeImages::new(Plugin {
        transcode: plugin,
        parallel: false,
    })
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
fn transcode_progress_tracks_each_image_and_cancellation_keeps_source_images() {
    let pipeline = Pipeline::new().with(pass(|_| Ok(Some(png()))));
    let mut original = Scene::new();
    for name in ["first.tga", "second.tga", "third.tga"] {
        original.add_image(external(name));
    }
    for cancel in [false, true] {
        let token = CancellationToken::new();
        let events = Mutex::new(Vec::new());
        let progress = |event: PostProcessProgress<'_>| {
            events
                .lock()
                .unwrap()
                .push((event.pass.to_owned(), event.fraction));
            if cancel && event.pass == "transcode_images" && event.fraction > 0.0 {
                token.cancel();
            }
        };
        let mut context = PassContext::new()
            .with_progress(&progress)
            .with_cancellation(token.clone());
        let mut scene = original.clone();
        let result = pipeline.run_with(&mut scene, &mut context);
        let events = events.lock().unwrap();
        assert_eq!(events[0], ("transcode_images".into(), 0.0));
        assert_eq!(events[1], ("transcode_images".into(), 1.0 / 3.0));
        if cancel {
            assert!(matches!(
                result.unwrap_err().kind(),
                PostProcessErrorKind::Cancelled
            ));
            assert_eq!(scene, original);
            assert_eq!(events.len(), 2);
        } else {
            result.unwrap();
            assert_eq!(events.len(), 5);
            assert_eq!(events[2], ("transcode_images".into(), 2.0 / 3.0));
            assert!(events[3].1 < 1.0);
            assert_eq!(events[4], ("complete".into(), 1.0));
            assert!(
                scene
                    .images
                    .iter()
                    .all(|image| matches!(image.data, ImageData::Encoded { .. }))
            );
        }
    }
}

#[test]
fn alpha_is_opacity_only_for_masked_or_blended_base_color_and_diffuse() {
    use ImageTextureUsage::{Data, Normal, SrgbColor, Unbound};
    use TextureRole::{BaseColor, ClearcoatNormal, Diffuse, Emissive, Opacity, SpecularGlossiness};

    let mask = AlphaMode::Mask { cutoff: 0.5 };
    let blend = AlphaMode::Blend(BlendMode::Alpha);
    let opaque = AlphaMode::Opaque;
    for (role, alpha_mode, usage, alpha_is_opacity) in [
        (Some(BaseColor), mask, SrgbColor, true),
        (Some(BaseColor), blend, SrgbColor, true),
        (Some(Diffuse), mask, SrgbColor, true),
        (Some(Diffuse), blend, SrgbColor, true),
        (Some(BaseColor), opaque, SrgbColor, false),
        (Some(Diffuse), opaque, SrgbColor, false),
        (Some(SpecularGlossiness), blend, SrgbColor, false),
        (Some(Emissive), mask, SrgbColor, false),
        (Some(TextureRole::Normal), mask, Normal, false),
        (Some(ClearcoatNormal), blend, Normal, false),
        (Some(Opacity), blend, Data, false),
        (None, blend, Unbound, false),
    ] {
        let mut scene = Scene::new();
        let image = scene.add_image(external("single.tga"));
        let texture = scene.add_texture(Texture::new(image));
        let mut material = Material::default();
        material.alpha_mode = alpha_mode;
        material.bindings = role
            .into_iter()
            .map(|role| TextureBinding::new(role, texture))
            .collect();
        scene.add_material(material);

        pass(move |request| {
            assert_eq!(
                (request.usage, request.alpha_is_opacity()),
                (usage, alpha_is_opacity),
                "{role:?} on {alpha_mode:?}",
            );
            Ok(Some(png()))
        })
        .run(&mut scene, &mut PassContext::default())
        .unwrap();
        assert!(matches!(&scene.images[0].data, ImageData::Encoded { .. }));
    }
}

#[test]
fn forwards_the_common_normal_swizzle_across_materials_sharing_an_image() {
    use ImageTextureUsage::{Mixed, Normal, Unbound};
    use TextureChannel::{Alpha, Green, Red};
    use TextureChannelSwizzle::Two;
    use TextureRole::{ClearcoatNormal, MetallicRoughness, Normal as SurfaceNormal};

    let rg = Two([Red, Green]);
    let rgb = TextureChannelSwizzle::RGB;
    let exotic = Two([Alpha, Green]);
    for (bindings, usage, swizzle) in [
        (&[][..], Unbound, None),
        (&[(SurfaceNormal, rgb)], Normal, Some(rgb)),
        (
            &[(SurfaceNormal, rg), (ClearcoatNormal, rg)],
            Normal,
            Some(rg),
        ),
        (&[(ClearcoatNormal, exotic)], Normal, Some(exotic)),
        (
            &[
                (SurfaceNormal, rg),
                (ClearcoatNormal, rgb),
                (SurfaceNormal, rg),
            ],
            Normal,
            None,
        ),
        (&[(SurfaceNormal, rg), (MetallicRoughness, rg)], Mixed, None),
    ] {
        let mut scene = Scene::new();
        let image = scene.add_image(external("normal.tga"));
        for &(role, swizzle) in bindings {
            let texture = scene.add_texture(Texture::new(image));
            let mut binding = TextureBinding::new(role, texture);
            binding.swizzle = swizzle;
            let mut material = Material::default();
            material.bindings.push(binding);
            scene.add_material(material);
        }

        pass(move |request| {
            assert_eq!(request.usage, usage);
            assert_eq!(request.normal_swizzle(), swizzle);
            Ok(Some(png()))
        })
        .run(&mut scene, &mut PassContext::default())
        .unwrap();
        assert!(matches!(&scene.images[0].data, ImageData::Encoded { .. }));
    }
}

#[test]
fn combines_opacity_across_materials_and_textures_sharing_images() {
    use ImageTextureUsage::{Mixed, SrgbColor};
    use TextureRole::{BaseColor, Diffuse, MetallicRoughness, Normal, SpecularGlossiness};

    let mut scene = Scene::new();
    let mut masked = Material::default();
    masked.alpha_mode = AlphaMode::Mask { cutoff: 0.5 };
    let mut blended = Material::default();
    blended.alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
    let mut premultiplied = Material::default();
    premultiplied.alpha_mode = AlphaMode::Blend(BlendMode::PremultipliedAlpha);
    let mut opaque = Material::default();
    for (uri, masked_role, blended_role, opaque_role) in [
        ("shared-opacity.tga", BaseColor, Diffuse, BaseColor),
        (
            "shared-glossiness.tga",
            BaseColor,
            SpecularGlossiness,
            Diffuse,
        ),
        ("mixed-opacity.tga", Normal, Diffuse, BaseColor),
        (
            "mixed-glossiness.tga",
            MetallicRoughness,
            SpecularGlossiness,
            Diffuse,
        ),
    ] {
        let image = scene.add_image(external(uri));
        let texture = scene.add_texture(Texture::new(image));
        let alias = scene.add_texture(Texture::new(image));
        masked
            .bindings
            .push(TextureBinding::new(masked_role, alias));
        blended
            .bindings
            .push(TextureBinding::new(blended_role, texture));
        if uri != "shared-opacity.tga" {
            opaque
                .bindings
                .push(TextureBinding::new(opaque_role, texture));
        }
    }
    let premul_image = scene.add_image(external("premul.tga"));
    let premul_tex = scene.add_texture(Texture::new(premul_image));
    premultiplied
        .bindings
        .push(TextureBinding::new(BaseColor, premul_tex));

    let rgb_only_image = scene.add_image(external("rgb-only.tga"));
    let rgb_only_tex = scene.add_texture(Texture::new(rgb_only_image));
    let mut rgb_only_binding = TextureBinding::new(BaseColor, rgb_only_tex);
    rgb_only_binding.swizzle = baozi_core::TextureChannelSwizzle::RGB;
    masked.bindings.push(rgb_only_binding);

    let shared_opaque_image = scene.add_image(external("shared-opaque.tga"));
    let shared_opaque_tex = scene.add_texture(Texture::new(shared_opaque_image));
    masked
        .bindings
        .push(TextureBinding::new(BaseColor, shared_opaque_tex));
    opaque
        .bindings
        .push(TextureBinding::new(BaseColor, shared_opaque_tex));

    scene.materials = vec![masked, blended, premultiplied, opaque];

    let transcode = TranscodeImages::new(Plugin {
        parallel: true,
        transcode: |request: ImageTranscodeRequest<'_>| {
            let ImageData::External { uri, .. } = request.source else {
                panic!("expected external source image");
            };
            let (usage, alpha_is_opacity, bytes, media_type) = match uri.as_str() {
                "shared-opacity.tga" => (SrgbColor, true, PNG, "image/png"),
                "shared-glossiness.tga" => (Mixed, false, TGA, "image/x-tga"),
                "mixed-opacity.tga" => (Mixed, false, TGA, "image/x-tga"),
                "mixed-glossiness.tga" => (Mixed, false, TGA, "image/x-tga"),
                "premul.tga" => (SrgbColor, false, PNG, "image/png"),
                "rgb-only.tga" => (SrgbColor, false, PNG, "image/png"),
                "shared-opaque.tga" => (SrgbColor, false, PNG, "image/png"),
                _ => panic!("unexpected source image {uri}"),
            };
            assert_eq!(
                (request.usage, request.alpha_is_opacity()),
                (usage, alpha_is_opacity),
                "{uri}",
            );
            if bytes.len() > request.max_output_bytes {
                return Err(PostProcessError::invalid("replacement exceeds allowance"));
            }
            Ok(Some(TranscodedImage::new(
                SharedBytes::from(bytes),
                media_type,
            )))
        },
    })
    .with_max_output_bytes(4 * PNG.len() + 3 * TGA.len());

    let mut serial = scene.clone();
    transcode
        .run(&mut serial, &mut PassContext::default())
        .unwrap();
    assert!(
        serial
            .images
            .iter()
            .all(|image| matches!(&image.data, ImageData::Encoded { .. }))
    );

    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    {
        // The first image needs more than half the total limit, so the speculative batch retries.
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(2)
            .build()
            .unwrap();
        transcode
            .run(
                &mut scene,
                &mut PassContext::default().with_thread_pool(&pool),
            )
            .unwrap();
        assert_eq!(scene.images, serial.images);
    }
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
