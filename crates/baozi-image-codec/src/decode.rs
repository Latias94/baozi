use std::borrow::Cow;
use std::sync::Arc;

use baozi_core::{CancellationToken, Image, ImageData, PixelFormat, Scene};
use baozi_postprocess::{PassContext, PostProcessError, PostProcessErrorKind, PostProcessPass};

use crate::{DecodeLimits, Rgba, dds, pixels, raster};

/// A tightly packed, straight-alpha image in row-major RGBA8 order.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct DecodedImage {
    /// The nonzero width in pixels.
    pub width: u32,
    /// The nonzero height in pixels.
    pub height: u32,
    /// Exactly `width * height * 4` bytes, with the top row first.
    pub bytes: Arc<[u8]>,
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
        DecodeContext(&|| {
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
#[derive(Debug, Clone)]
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
        let mut remaining = self.max_output_bytes;
        let mut replacements = Vec::new();
        for (index, image) in scene.images.iter().enumerate() {
            context.check_cancelled()?;
            if !matches!(image.data, ImageData::Encoded { .. }) {
                continue;
            }
            let image = decoded(
                &image.data,
                self.limits,
                DecodeContext(&|| context.check_cancelled()),
            )?;
            remaining = remaining.checked_sub(image.bytes.len()).ok_or_else(|| {
                PostProcessError::invalid(format!(
                    "decoded image {index} exceeds the remaining output budget of {remaining} bytes"
                ))
            })?;
            replacements.try_reserve(1)?;
            replacements.push((index, image));
        }
        context.check_cancelled()?;
        for (index, image) in replacements {
            scene.images[index].data = image.into();
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(crate) struct DecodeContext<'a>(pub(crate) &'a dyn Fn() -> Result<(), PostProcessError>);

impl DecodeContext<'_> {
    pub(crate) fn check_cancelled(self) -> Result<(), PostProcessError> {
        (self.0)()
    }
}

fn decoded(
    source: &ImageData,
    limits: DecodeLimits,
    context: DecodeContext<'_>,
) -> Result<DecodedImage, PostProcessError> {
    let Rgba { dimensions, bytes } = rgba(source, limits, context, false)?.ok_or_else(|| {
        PostProcessError::invalid(match source {
            ImageData::External { uri, .. } => format!("unresolved image reference {uri}"),
            _ => "unsupported encoded image format".to_owned(),
        })
    })?;
    context.check_cancelled()?;
    let bytes = match (bytes, source) {
        (
            Cow::Borrowed(_),
            ImageData::Pixels {
                bytes,
                format: PixelFormat::Rgba8,
                ..
            },
        ) => bytes.clone(),
        (Cow::Borrowed(bytes), _) => Arc::from(bytes),
        (Cow::Owned(bytes), _) => {
            limits.pixel_bytes(dimensions, 8)?;
            Arc::from(bytes)
        }
    };
    Ok(DecodedImage {
        width: dimensions.width,
        height: dimensions.height,
        bytes,
    })
}

pub(crate) fn rgba<'a>(
    source: &'a ImageData,
    limits: DecodeLimits,
    context: DecodeContext<'_>,
    native_passthrough: bool,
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
            if matches!(format, raster::Format::Dds) {
                return dds::decode(limits, context, bytes).map(Some);
            }
            let passthrough =
                native_passthrough && format.matches_native_mime(media_type.as_deref());
            raster::decode(limits, context, format, bytes, passthrough)
        }
        ImageData::Pixels {
            width,
            height,
            format,
            bytes,
        } => {
            let dimensions = limits.dimensions(*width, *height)?;
            pixels::raw(limits, context, dimensions, *format, bytes).map(Some)
        }
        _ => Ok(None),
    }
}
