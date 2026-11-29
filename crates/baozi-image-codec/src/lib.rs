#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![doc = include_str!("../README.md")]

use std::borrow::Cow;
use std::sync::Arc;

use baozi_core::ImageData;
use baozi_postprocess::{
    ImageTranscodeRequest, ImageTranscoder, PostProcessError, TranscodeImages, TranscodedImage,
};

mod dds;
mod output;
mod pixels;
mod raster;

/// Per-image limits for recognized input formats and tightly packed pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodeLimits {
    /// Maximum width or height. The default is 8192.
    pub max_dimension: u32,
    /// Maximum combined bytes of the decoded and converted pixel planes and the WebP work planes.
    /// The default is 128 MiB.
    pub max_pixel_bytes: usize,
    /// Maximum encoded source length accepted by the codec. The default is 128 MiB.
    pub max_input_bytes: usize,
}

impl Default for DecodeLimits {
    fn default() -> Self {
        Self {
            max_dimension: 8192,
            max_pixel_bytes: 128 * 1024 * 1024,
            max_input_bytes: 128 * 1024 * 1024,
        }
    }
}

impl DecodeLimits {
    fn dimensions(self, width: u32, height: u32) -> Result<Dimensions, PostProcessError> {
        if width == 0 || height == 0 || width.max(height) > self.max_dimension {
            return Err(PostProcessError::invalid(format!(
                "image dimensions {width}x{height} must be nonzero and at most {} per axis",
                self.max_dimension
            )));
        }
        let pixels = usize::try_from(width)
            .ok()
            .zip(usize::try_from(height).ok())
            .and_then(|(width, height)| width.checked_mul(height))
            .ok_or_else(|| self.pixel_limit())?;
        let dimensions = Dimensions {
            width,
            height,
            pixels,
        };
        self.pixel_bytes(dimensions, 4)?;
        Ok(dimensions)
    }

    fn pixel_bytes(
        self,
        dimensions: Dimensions,
        bytes_per_pixel: usize,
    ) -> Result<usize, PostProcessError> {
        let bytes = dimensions
            .pixels
            .checked_mul(bytes_per_pixel)
            .ok_or_else(|| self.pixel_limit())?;
        self.check_pixel_bytes(bytes)?;
        Ok(bytes)
    }

    fn check_pixel_bytes(self, bytes: usize) -> Result<(), PostProcessError> {
        if bytes > self.max_pixel_bytes || bytes > isize::MAX as usize {
            return Err(self.pixel_limit());
        }
        Ok(())
    }

    fn pixel_limit(self) -> PostProcessError {
        PostProcessError::invalid(format!(
            "image exceeds the pixel memory limit of {} bytes",
            self.max_pixel_bytes
        ))
    }
}

#[derive(Clone, Copy)]
struct Dimensions {
    width: u32,
    height: u32,
    pixels: usize,
}

impl Dimensions {
    fn rgba_bytes(self) -> usize {
        self.pixels * 4 // Checked on construction.
    }
}

struct Rgba<'a> {
    dimensions: Dimensions,
    bytes: Cow<'a, [u8]>,
}

/// Converts supported in-memory textures to straight-alpha RGBA8 PNG for glTF export.
/// Core glTF PNG and JPEG inputs are eligible for byte-for-byte passthrough by default.
#[derive(Debug, Clone)]
pub struct PngTranscoder {
    limits: DecodeLimits,
    native_passthrough: bool,
}

impl Default for PngTranscoder {
    fn default() -> Self {
        Self {
            limits: DecodeLimits::default(),
            native_passthrough: true,
        }
    }
}

impl PngTranscoder {
    /// Sets the per-image ceilings for recognized source data.
    #[must_use]
    pub fn with_limits(mut self, limits: DecodeLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Enables or disables byte-for-byte passthrough for core glTF PNG and JPEG inputs.
    #[must_use]
    pub fn with_native_passthrough(mut self, enabled: bool) -> Self {
        self.native_passthrough = enabled;
        self
    }

    /// Wraps this codec in the existing post-process pass with its default output budget.
    pub fn into_pass(self) -> TranscodeImages {
        TranscodeImages::new(Arc::new(self))
    }
}

impl ImageTranscoder for PngTranscoder {
    fn transcode(
        &self,
        request: ImageTranscodeRequest<'_>,
    ) -> Result<Option<TranscodedImage>, PostProcessError> {
        request.check_cancelled()?;
        let rgba = match request.source {
            ImageData::Encoded {
                bytes,
                media_type,
                uri,
            } => {
                let Some(format) =
                    raster::Format::detect(bytes, media_type.as_deref(), uri.as_deref())
                else {
                    return Ok(None);
                };
                if bytes.len() > self.limits.max_input_bytes {
                    return Err(PostProcessError::invalid(format!(
                        "{format} exceeds the input byte limit of {} bytes",
                        self.limits.max_input_bytes
                    )));
                }
                let allow_passthrough =
                    self.native_passthrough && format.matches_native_mime(media_type.as_deref());
                match format {
                    raster::Format::Dds => dds::decode(self.limits, request, bytes)?,
                    _ => {
                        let Some(rgba) =
                            raster::decode(self.limits, request, format, bytes, allow_passthrough)?
                        else {
                            return Ok(None);
                        };
                        rgba
                    }
                }
            }
            ImageData::Pixels {
                width,
                height,
                format,
                bytes,
            } => {
                let dimensions = self.limits.dimensions(*width, *height)?;
                pixels::raw(self.limits, request, dimensions, *format, bytes)?
            }
            _ => return Ok(None),
        };
        request.check_cancelled()?;
        output::encode(request, rgba).map(Some)
    }
}

fn zeroed<T: Copy + Default>(len: usize) -> Result<Vec<T>, PostProcessError> {
    let mut values = Vec::new();
    values.try_reserve_exact(len)?;
    values.resize(len, T::default());
    Ok(values)
}
