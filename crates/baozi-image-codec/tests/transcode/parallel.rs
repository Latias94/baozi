use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use baozi_core::{ImageData, ImageId, MetadataValue, PixelFormat, Scene, Texture};
use baozi_image_codec::{DecodeImagesToRaw, TextureTranscoder};
use baozi_postprocess::{
    CancellationToken, ImageTranscodeRequest, ImageTranscoder, PassContext, PostProcessError,
    PostProcessErrorKind, PostProcessPass, TranscodeImages, TranscodedImage,
};
use rayon::{ThreadPool, ThreadPoolBuilder};

use super::{TGA, encoded, fixture_bmp, fixture_jpeg, fixture_webp, scene};

fn pool() -> ThreadPool {
    ThreadPoolBuilder::new().num_threads(2).build().unwrap()
}

fn wide_tga() -> ImageData {
    let mut bytes = TGA[..18].to_vec();
    bytes[12..14].copy_from_slice(&17u16.to_le_bytes());
    bytes.extend((0..17).flat_map(|value| [value * 13, 255 - value * 9, value * 7, 128]));
    encoded(&bytes, Some("image/x-tga"), Some("images/wide.tga"))
}

fn mixed_images() -> Scene {
    let mut scene = scene([
        wide_tga(),
        ImageData::External {
            uri: "images/missing.png".into(),
            media_type: Some("image/png".into()),
        },
        encoded(&fixture_jpeg(), Some("image/jpeg"), None),
        encoded(&fixture_bmp(), Some("image/bmp"), None),
        encoded(&fixture_webp(), Some("image/webp"), None),
        ImageData::Pixels {
            width: 1,
            height: 1,
            format: PixelFormat::Rgb8,
            bytes: [17, 31, 5].into(),
        },
        encoded(TGA, Some("image/x-tga"), Some("images/tile.tga")),
    ]);
    scene.images[0].name = Some("Wide".into());
    scene.images[0]
        .metadata
        .insert("source".into(), MetadataValue::String("fixture".into()));
    scene.textures.push(Texture::new(ImageId(0)));
    scene
}

fn run_both(pass: &impl PostProcessPass, input: &Scene, pool: &ThreadPool) -> Scene {
    let mut serial = input.clone();
    let mut threaded = input.clone();
    let mut serial_context = PassContext::default();
    let mut threaded_context = PassContext::default().with_thread_pool(pool);
    for context in [&mut serial_context, &mut threaded_context] {
        context.warn_with_code("setup", "fixture.first", "first diagnostic");
        context.warn_with_code("setup", "fixture.second", "second diagnostic");
    }
    pass.run(&mut serial, &mut serial_context).unwrap();
    pass.run(&mut threaded, &mut threaded_context).unwrap();
    assert_eq!(threaded.images, serial.images);
    assert_eq!(threaded.textures, serial.textures);
    assert_eq!(threaded_context.diagnostics(), serial_context.diagnostics());
    assert_eq!(threaded_context.diagnostics().len(), 2);
    serial
}

fn assert_same_failure(
    pass: &(impl PostProcessPass + ?Sized),
    input: &Scene,
    pool: &ThreadPool,
    expected: &str,
) {
    let mut serial = input.clone();
    let mut threaded = input.clone();
    let serial_error = pass
        .run(&mut serial, &mut PassContext::default())
        .unwrap_err();
    let threaded_error = pass
        .run(
            &mut threaded,
            &mut PassContext::default().with_thread_pool(pool),
        )
        .unwrap_err();
    assert!(
        matches!(serial_error.kind(), PostProcessErrorKind::Invalid(message) if message.contains(expected)),
        "{serial_error}"
    );
    assert!(matches!(
        threaded_error.kind(),
        PostProcessErrorKind::Invalid(_)
    ));
    assert_eq!(threaded_error.to_string(), serial_error.to_string());
    assert_eq!(threaded.images, input.images);
    assert_eq!(serial.images, input.images);
}

#[test]
fn raw_decode_matches_serial_at_the_exact_aggregate_limit() {
    let pool = pool();
    let input = mixed_images();
    const RAW_BYTES: usize = 17 * 4 + 4 * 2 * 4;
    let output = run_both(
        &DecodeImagesToRaw::new().with_max_output_bytes(RAW_BYTES),
        &input,
        &pool,
    );
    assert!(matches!(
        &output.images[0].data,
        ImageData::Pixels {
            width: 17,
            height: 1,
            format: PixelFormat::Rgba8,
            ..
        }
    ));
    assert_eq!(output.images[1], input.images[1]);
    assert_eq!(output.images[5], input.images[5]);
    assert_same_failure(
        &DecodeImagesToRaw::new().with_max_output_bytes(RAW_BYTES - 1),
        &input,
        &pool,
        "decoded image 6 exceeds the remaining output budget of 7 bytes",
    );
}

#[test]
fn transcode_matches_serial_at_the_exact_aggregate_limit() {
    let pool = pool();
    let input = mixed_images();
    for (codec, expected_mime) in [
        (
            TextureTranscoder::png().with_native_passthrough(false),
            "image/png",
        ),
        (TextureTranscoder::webp(), "image/webp"),
        (
            TextureTranscoder::ktx2_uastc().with_mipmaps(true),
            "image/ktx2",
        ),
    ] {
        let output = run_both(&codec.clone().into_pass(), &input, &pool);
        let output_bytes: usize = output
            .images
            .iter()
            .filter_map(|image| match &image.data {
                ImageData::Encoded {
                    bytes, media_type, ..
                } => {
                    assert_eq!(media_type.as_deref(), Some(expected_mime));
                    Some(bytes.len())
                }
                _ => None,
            })
            .sum();
        assert_eq!(output.images[1], input.images[1]);
        let exact = run_both(
            &codec
                .clone()
                .into_pass()
                .with_max_output_bytes(output_bytes),
            &input,
            &pool,
        );
        assert_eq!(exact.images, output.images);
        assert_same_failure(
            &codec.into_pass().with_max_output_bytes(output_bytes - 1),
            &input,
            &pool,
            "output budget",
        );
    }
}

#[test]
fn failing_batches_report_the_first_source_error_without_editing_images() {
    let pool = pool();
    let input = scene([
        wide_tga(),
        encoded(TGA, Some("image/x-tga"), None),
        encoded(b"broken PNG", Some("image/png"), None),
        encoded(b"broken JPEG", Some("image/jpeg"), None),
    ]);
    for pass in [
        &DecodeImagesToRaw::new() as &dyn PostProcessPass,
        &TextureTranscoder::png().into_pass(),
    ] {
        assert_same_failure(pass, &input, &pool, "PNG");
    }
    assert_same_failure(
        &DecodeImagesToRaw::new().with_max_output_bytes(67),
        &input,
        &pool,
        "decoded image 0 exceeds the remaining output budget of 67 bytes",
    );
}

#[test]
fn raw_decode_replays_tight_batches_before_reporting_budget_or_corruption() {
    let pool = pool();
    let small = encoded(TGA, Some("image/x-tga"), None);
    let mut input = scene([
        small.clone(),
        small,
        wide_tga(),
        encoded(b"broken PNG", Some("image/png"), None),
    ]);
    let pass = DecodeImagesToRaw::new().with_max_output_bytes(2 * 8 + 67);
    assert_same_failure(
        &pass,
        &input,
        &pool,
        "decoded image 2 exceeds the remaining output budget of 67 bytes",
    );

    let ImageData::Encoded { bytes, .. } = wide_tga() else {
        panic!("expected a wide TGA");
    };
    input.images[2].data = encoded(&bytes[..19], Some("image/x-tga"), None);
    assert_same_failure(
        &pass,
        &input,
        &pool,
        "decoded image 2 exceeds the remaining output budget of 67 bytes",
    );

    input.images[2].data = encoded(&bytes[..17], Some("image/x-tga"), None);
    assert_same_failure(&pass, &input, &pool, "TGA:");
}

#[test]
fn pre_cancelled_passes_discard_all_replacements_with_either_source() {
    let pool = pool();
    let input = mixed_images();
    for pass in [
        &DecodeImagesToRaw::new() as &dyn PostProcessPass,
        &TextureTranscoder::png().into_pass(),
    ] {
        for use_flag in [false, true] {
            let token = CancellationToken::new();
            let context = if use_flag {
                PassContext::new().with_cancellation(token.clone())
            } else {
                PassContext::default().with_cancellation(token.clone())
            };
            let mut context = context.with_thread_pool(&pool);
            let mut scene = input.clone();
            token.cancel();
            let error = pass.run(&mut scene, &mut context).unwrap_err();
            assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
            assert_eq!(scene.images, input.images);
        }
    }
}

struct ObservedCodec<F>(TextureTranscoder, F);

impl<F: Fn(ImageTranscodeRequest<'_>) + Send + Sync> ImageTranscoder for ObservedCodec<F> {
    fn supports_parallel_transcode(&self) -> bool {
        self.0.supports_parallel_transcode()
    }

    fn transcode(
        &self,
        request: ImageTranscodeRequest<'_>,
    ) -> Result<Option<TranscodedImage>, PostProcessError> {
        (self.1)(request);
        self.0.transcode(request)
    }
}

#[test]
fn transcode_uses_the_supplied_pool_and_bounds_the_speculative_output() {
    let pool = Arc::new(pool());
    let codec = TextureTranscoder::ktx2_uastc().with_mipmaps(true);
    let input = scene([
        wide_tga(),
        encoded(TGA, Some("image/x-tga"), Some("images/tile.tga")),
    ]);
    let mut output = input.clone();
    codec
        .clone()
        .into_pass()
        .run(&mut output, &mut PassContext::default())
        .unwrap();
    let [wide, tile] = std::array::from_fn(|index| {
        let ImageData::Encoded { bytes, .. } = &output.images[index].data else {
            panic!("expected encoded image");
        };
        bytes.len()
    });
    let limit = wide + tile;
    assert!(wide > limit / 2);

    let worker_pool = pool.clone();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let recorded = calls.clone();
    let pass = TranscodeImages::new(ObservedCodec(
        codec,
        move |request: ImageTranscodeRequest<'_>| {
            let ImageData::Encoded { uri, .. } = request.source else {
                panic!("expected a labelled encoded source");
            };
            recorded.lock().unwrap().push((
                uri.as_deref() == Some("images/wide.tga"),
                worker_pool.current_thread_index().is_some(),
                request.max_output_bytes,
            ));
        },
    ))
    .with_max_output_bytes(limit);
    let mut threaded = input.clone();
    pass.run(
        &mut threaded,
        &mut PassContext::default().with_thread_pool(&pool),
    )
    .unwrap();
    assert_eq!(threaded.images, output.images);

    let calls = calls.lock().unwrap();
    let mut worker_calls = calls[..2].to_vec();
    worker_calls.sort_unstable();
    assert_eq!(
        worker_calls,
        [(false, true, limit / 2), (true, true, limit / 2)]
    );
    assert_eq!(&calls[2..], &[(true, false, limit), (false, false, tile)]);
}

#[test]
fn worker_cancellation_discards_an_already_prepared_transcode_batch() {
    let pool = Arc::new(pool());
    let worker_pool = pool.clone();
    let token = CancellationToken::new();
    let cancel = token.clone();
    let first_batch_calls = AtomicUsize::new(0);
    let mut input = scene(
        ["first.tga", "second.tga", "cancel.tga", "last.tga"]
            .map(|uri| encoded(TGA, Some("image/x-tga"), Some(uri))),
    );
    let original = input.images.clone();
    let pass = TranscodeImages::new(ObservedCodec(
        TextureTranscoder::png(),
        move |request: ImageTranscodeRequest<'_>| {
            assert!(worker_pool.current_thread_index().is_some());
            let ImageData::Encoded { uri, .. } = request.source else {
                panic!("expected a labelled encoded source");
            };
            match uri.as_deref() {
                Some("first.tga" | "second.tga") => {
                    first_batch_calls.fetch_add(1, Ordering::Relaxed);
                }
                Some("cancel.tga") => {
                    assert_eq!(first_batch_calls.load(Ordering::Relaxed), 2);
                    cancel.cancel();
                    assert!(matches!(
                        request.check_cancelled().unwrap_err().kind(),
                        PostProcessErrorKind::Cancelled,
                    ));
                }
                _ => {}
            }
        },
    ));
    let mut context = PassContext::default()
        .with_cancellation(token)
        .with_thread_pool(&pool);
    let error = pass.run(&mut input, &mut context).unwrap_err();
    assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
    assert_eq!(input.images, original);
}
