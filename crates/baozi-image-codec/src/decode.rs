use baozi_core::SharedBytes;
use std::borrow::Cow;

use baozi_core::{CancellationToken, Image, ImageData, PixelFormat, Scene};
use baozi_postprocess::{PassContext, PostProcessError, PostProcessErrorKind, PostProcessPass};
#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
use rayon::prelude::*;

use crate::{DecodeLimits, Dimensions, Rgba, dds, pixels, raster};

#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
const MAX_PARALLEL_DECODES: usize = 4;

/// A tightly packed, straight-alpha image in row-major RGBA8 order.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct DecodedImage {
    /// The nonzero width in pixels.
    pub width: u32,
    /// The nonzero height in pixels.
    pub height: u32,
    /// Exactly `width * height * 4` bytes, with the top row first.
    pub bytes: SharedBytes,
}

impl From<DecodedImage> for ImageData {
    fn from(decoded: DecodedImage) -> Self {
        Self::Pixels {
            width: decoded.width,
            height: decoded.height,
            format: PixelFormat::Rgba8,
            bytes: decoded.bytes,
        }
    }
}

/// Decodes a supported in-memory raster directly into tightly packed RGBA8.
///
/// Supports PNG, JPEG, WebP, TGA, BMP, DDS (including BC1–BC7), and decoded pixel layouts.
/// BC6H samples are clipped to the LDR range without tone mapping. Existing RGBA8
/// pixels retain their shared allocation. No file is opened and no PNG is written.
///
/// # Errors
///
/// Returns an error for a URI-only, unsupported, malformed, oversized, or cancelled image.
pub fn decode_image_rgba8(
    image: &Image,
    limits: DecodeLimits,
    cancellation: &CancellationToken,
) -> Result<DecodedImage, PostProcessError> {
    decoded(
        &image.data,
        limits,
        DecodeContext::new(&|| {
            if cancellation.is_cancelled() {
                Err(PostProcessErrorKind::Cancelled.into())
            } else {
                Ok(())
            }
        }),
    )
}

/// Replaces encoded scene images with decoded RGBA8 pixels without re-encoding.
///
/// Image IDs and metadata are preserved. Pixel data and external references are left
/// alone. Unsupported data, a budget failure, or cancellation leaves all images unchanged.
/// On native targets, the `parallel` feature can use a host pool supplied in [`PassContext`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeImagesToRaw {
    limits: DecodeLimits,
    max_output_bytes: usize,
}

impl Default for DecodeImagesToRaw {
    fn default() -> Self {
        Self {
            limits: DecodeLimits::default(),
            max_output_bytes: 512 * 1024 * 1024,
        }
    }
}

impl DecodeImagesToRaw {
    /// Creates a pass with default per-image limits and a 512 MiB aggregate output ceiling.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the limits for decoding each input image.
    #[must_use]
    pub fn with_limits(mut self, limits: DecodeLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Sets the total decoded bytes allowed for replacements in one run.
    #[must_use]
    pub fn with_max_output_bytes(mut self, max_output_bytes: usize) -> Self {
        self.max_output_bytes = max_output_bytes;
        self
    }

    fn prepare_in_order<'image, T: Send>(
        &self,
        images: &'image [Image],
        context: &PassContext<'_>,
        prepare: impl Fn(&'image Image, DecodeLimits, DecodeContext<'_>) -> Result<T, PostProcessError>
        + Sync,
        mut stage: impl FnMut(usize, T, &mut usize) -> Result<(), PostProcessError>,
    ) -> Result<(), PostProcessError> {
        let mut remaining = self.max_output_bytes;
        let checkpoint = || context.check_cancelled();
        let prepare = |index, image, limits, remaining| {
            checkpoint()?;
            prepare(
                image,
                limits,
                DecodeContext {
                    checkpoint: &checkpoint,
                    output_budget: Some(OutputBudget { index, remaining }),
                },
            )
        };
        context.check_cancelled()?;
        #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
        if let Some(pool) = context.thread_pool() {
            let width = pool
                .current_num_threads()
                .min(images.len())
                .min(MAX_PARALLEL_DECODES);
            if width > 1 {
                let mut ready = Vec::new();
                ready.try_reserve_exact(width)?;
                for (batch, chunk) in images.chunks(width).enumerate() {
                    context.check_cancelled()?;
                    let first = batch * width;
                    let worker_budget = remaining / chunk.len();
                    let worker_limits = self
                        .limits
                        .with_max_pixel_bytes(self.limits.max_pixel_bytes.min(worker_budget));
                    let mut staged = 0;
                    if chunk.len() > 1
                        && worker_limits.max_pixel_bytes >= 2 * PixelFormat::Rgba8.bytes_per_pixel()
                    {
                        pool.install(|| {
                            chunk
                                .par_iter()
                                .enumerate()
                                .map(|(offset, image)| {
                                    prepare(first + offset, image, worker_limits, worker_budget)
                                })
                                .collect_into_vec(&mut ready);
                        });
                        for (offset, result) in ready.drain(..).enumerate() {
                            context.check_cancelled()?;
                            let result = match result {
                                Err(_) if worker_limits != self.limits => break,
                                result => result?,
                            };
                            stage(first + offset, result, &mut remaining)?;
                            staged = offset + 1;
                        }
                    }
                    for (offset, image) in chunk.iter().enumerate().skip(staged) {
                        let index = first + offset;
                        stage(
                            index,
                            prepare(index, image, self.limits, remaining)?,
                            &mut remaining,
                        )?;
                    }
                }
                return Ok(());
            }
        }
        for (index, image) in images.iter().enumerate() {
            stage(
                index,
                prepare(index, image, self.limits, remaining)?,
                &mut remaining,
            )?;
        }
        Ok(())
    }
}

impl PostProcessPass for DecodeImagesToRaw {
    fn name(&self) -> &'static str {
        "decode_images_to_raw"
    }

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        let mut replacements = Vec::new();
        self.prepare_in_order(
            &scene.images,
            context,
            |image, limits, decode_context| {
                if !matches!(image.data, ImageData::Encoded { .. }) {
                    return Ok(None);
                }
                decoded_rgba(&image.data, limits, decode_context).map(Some)
            },
            |index, rgba, remaining| {
                let Some(Rgba { dimensions, bytes }) = rgba else {
                    return Ok(());
                };
                *remaining = OutputBudget {
                    index,
                    remaining: *remaining,
                }
                .remaining_after(bytes.len())?;
                replacements.try_reserve(1)?;
                replacements.push((
                    index,
                    DecodedImage {
                        width: dimensions.width,
                        height: dimensions.height,
                        bytes: match bytes {
                            Cow::Borrowed(bytes) => bytes.into(),
                            Cow::Owned(bytes) => bytes.into(),
                        },
                    },
                ));
                Ok(())
            },
        )?;
        context.check_cancelled()?;
        for (index, image) in replacements {
            scene.images[index].data = image.into();
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct OutputBudget {
    index: usize,
    remaining: usize,
}

impl OutputBudget {
    fn remaining_after(self, bytes: usize) -> Result<usize, PostProcessError> {
        self.remaining.checked_sub(bytes).ok_or_else(|| {
            PostProcessError::invalid(format!(
                "decoded image {} exceeds the remaining output budget of {} bytes",
                self.index, self.remaining
            ))
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct DecodeContext<'a> {
    checkpoint: &'a dyn Fn() -> Result<(), PostProcessError>,
    output_budget: Option<OutputBudget>,
}

impl<'a> DecodeContext<'a> {
    pub(crate) fn new(checkpoint: &'a dyn Fn() -> Result<(), PostProcessError>) -> Self {
        Self {
            checkpoint,
            output_budget: None,
        }
    }

    pub(crate) fn check_cancelled(self) -> Result<(), PostProcessError> {
        (self.checkpoint)()
    }

    pub(crate) fn dimensions(
        self,
        limits: DecodeLimits,
        width: u32,
        height: u32,
    ) -> Result<Dimensions, PostProcessError> {
        let dimensions = limits.dimensions(width, height)?;
        if let Some(budget) = self.output_budget {
            budget.remaining_after(dimensions.rgba_bytes())?;
        }
        Ok(dimensions)
    }
}

fn decoded(
    source: &ImageData,
    limits: DecodeLimits,
    context: DecodeContext<'_>,
) -> Result<DecodedImage, PostProcessError> {
    let Rgba { dimensions, bytes } = decoded_rgba(source, limits, context)?;
    let bytes = match (bytes, source) {
        (
            Cow::Borrowed(_),
            ImageData::Pixels {
                bytes,
                format: PixelFormat::Rgba8,
                ..
            },
        ) => bytes.clone(),
        (Cow::Borrowed(bytes), _) => SharedBytes::from(bytes),
        (Cow::Owned(bytes), _) => SharedBytes::from(bytes),
    };
    Ok(DecodedImage {
        width: dimensions.width,
        height: dimensions.height,
        bytes,
    })
}

fn decoded_rgba<'a>(
    source: &'a ImageData,
    limits: DecodeLimits,
    context: DecodeContext<'_>,
) -> Result<Rgba<'a>, PostProcessError> {
    let rgba = rgba(source, limits, context, raster::Passthrough::None)?.ok_or_else(|| {
        PostProcessError::invalid(match source {
            ImageData::External { uri, .. } => format!("unresolved image reference {uri}"),
            _ => "unsupported encoded image format".to_owned(),
        })
    })?;
    context.check_cancelled()?;
    Ok(rgba)
}

pub(crate) fn rgba<'a>(
    source: &'a ImageData,
    limits: DecodeLimits,
    context: DecodeContext<'_>,
    passthrough: raster::Passthrough,
) -> Result<Option<Rgba<'a>>, PostProcessError> {
    context.check_cancelled()?;
    match source {
        ImageData::Encoded {
            bytes,
            media_type,
            uri,
        } => {
            let Some(format) = raster::Format::detect(bytes, media_type.as_deref(), uri.as_deref())
            else {
                return Ok(None);
            };
            if bytes.len() > limits.max_input_bytes {
                return Err(PostProcessError::invalid(format!(
                    "{format} exceeds the input byte limit of {} bytes",
                    limits.max_input_bytes
                )));
            }
            let maximum = passthrough.maximum(format, media_type.as_deref());
            if matches!(format, raster::Format::Dds) {
                return dds::decode(limits, context, bytes, maximum);
            }
            raster::decode(
                limits,
                context,
                format,
                bytes,
                maximum,
                passthrough.allows_non_core_jpeg(),
            )
        }
        ImageData::Pixels {
            width,
            height,
            format,
            bytes,
        } => {
            let dimensions = context.dimensions(limits, *width, *height)?;
            if passthrough.keeps_pixels(dimensions) {
                pixels::validate_raw(dimensions, *format, bytes)?;
                return Ok(None);
            }
            pixels::raw(limits, context, dimensions, *format, bytes).map(Some)
        }
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_decode_checks_png_output_budget_before_pixel_decode() {
        const RGBA_BYTES: usize = 16 * 16 * 4;
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, 16, 16);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[0; RGBA_BYTES]).unwrap();
        writer.finish().unwrap();

        let mut corrupt = png.clone();
        let idat = corrupt.windows(4).position(|tag| tag == b"IDAT").unwrap();
        corrupt[idat + 4] = 0; // Invalid zlib header with a valid PNG header and dimensions.

        let pass = DecodeImagesToRaw::new().with_max_output_bytes(128);
        for (bytes, valid) in [(&png, true), (&corrupt, false)] {
            let mut scene = Scene::new();
            scene.images.push(Image::new(ImageData::Encoded {
                bytes: bytes.as_slice().into(),
                media_type: Some("image/png".into()),
                uri: None,
            }));
            let original = scene.images[0].clone();
            let error = pass
                .run(&mut scene, &mut PassContext::default())
                .unwrap_err();
            assert!(
                matches!(error.kind(), PostProcessErrorKind::Invalid(message)
                if message == "decoded image 0 exceeds the remaining output budget of 128 bytes"),
                "{error}"
            );
            assert_eq!(scene.images, [original]);

            let result = DecodeImagesToRaw::new()
                .with_max_output_bytes(RGBA_BYTES)
                .run(&mut scene, &mut PassContext::default());
            if valid {
                result.unwrap();
                assert!(matches!(&scene.images[0].data,
                    ImageData::Pixels { width: 16, height: 16, format: PixelFormat::Rgba8, bytes }
                        if bytes.len() == RGBA_BYTES
                ));
            } else {
                let error = result.unwrap_err();
                assert!(error.to_string().contains("PNG:"), "{error}");
            }
        }
    }

    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    #[test]
    fn active_preparations_use_bounded_host_workers_and_observe_cancellation() {
        use std::sync::{Mutex, mpsc};
        use std::time::Duration;

        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(8)
            .build()
            .unwrap();
        let token = CancellationToken::new();
        let context = PassContext::default()
            .with_cancellation(token.clone())
            .with_thread_pool(&pool);
        let images = ["first", "second", "idle", "idle", "later"].map(|label| {
            let mut image = Image::new(ImageData::External {
                uri: label.into(),
                media_type: None,
            });
            image.name = Some(label.into());
            image
        });
        let (started, wait_started) = mpsc::channel();
        let (cancelled, wait_cancelled) = mpsc::channel();
        let wait_started = Mutex::new(wait_started);
        let wait_cancelled = Mutex::new(wait_cancelled);
        let timeout = Duration::from_secs(10);

        let pass = DecodeImagesToRaw::new().with_max_output_bytes(64);
        let error = pass
            .prepare_in_order(
                &images,
                &context,
                |image, limits, decode_context| {
                    assert!(pool.current_thread_index().is_some());
                    assert_eq!(limits.max_pixel_bytes, 16);
                    match image.name.as_deref() {
                        Some("first") => {
                            started.send(()).unwrap();
                            wait_cancelled
                                .lock()
                                .unwrap()
                                .recv_timeout(timeout)
                                .unwrap();
                        }
                        Some("second") => {
                            wait_started.lock().unwrap().recv_timeout(timeout).unwrap();
                            token.cancel();
                            cancelled.send(()).unwrap();
                        }
                        Some("idle") => {}
                        _ => panic!("started a later batch after cancellation"),
                    }
                    decode_context.check_cancelled()
                },
                |_, (), _| panic!("staged a cancelled preparation"),
            )
            .unwrap_err();
        assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
    }
}
