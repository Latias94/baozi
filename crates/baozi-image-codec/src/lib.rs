#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![doc = include_str!("../README.md")]

use baozi_import::ImportLimits;
use baozi_postprocess::{
    ImageTextureUsage, ImageTranscodeRequest, ImageTranscoder, PostProcessError, TranscodeImages,
    TranscodedImage,
};
use std::borrow::Cow;

mod dds;
mod decode;
mod ktx2;
mod output;
mod pixels;
mod raster;

pub use decode::{DecodeImagesToRaw, DecodedImage, decode_image_rgba8};

/// Per-image limits for recognized input formats and tightly packed pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct DecodeLimits {
    /// Maximum width or height. The default is 8192.
    pub max_dimension: u32,
    /// Maximum live bytes of pixel planes and budgeted JPEG or WebP decoder work.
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
    /// Starts with the codec defaults, capped by an import's source and total byte limits.
    /// Encoded input is also capped by the import's image quota.
    pub fn from_import_limits(limits: ImportLimits) -> Self {
        let defaults = Self::default();
        let input = limits
            .max_file_bytes
            .min(limits.max_image_bytes)
            .min(limits.max_total_bytes);
        defaults
            .with_max_input_bytes(
                defaults
                    .max_input_bytes
                    .min(input.try_into().unwrap_or(usize::MAX)),
            )
            .with_max_pixel_bytes(
                defaults
                    .max_pixel_bytes
                    .min(limits.max_total_bytes.try_into().unwrap_or(usize::MAX)),
            )
    }

    /// Sets the maximum width or height accepted by the codec.
    #[must_use]
    pub const fn with_max_dimension(mut self, maximum: u32) -> Self {
        self.max_dimension = maximum;
        self
    }

    /// Sets the maximum live bytes of pixels and budgeted decoder work.
    #[must_use]
    pub const fn with_max_pixel_bytes(mut self, maximum: usize) -> Self {
        self.max_pixel_bytes = maximum;
        self
    }

    /// Sets the maximum encoded input length.
    #[must_use]
    pub const fn with_max_input_bytes(mut self, maximum: usize) -> Self {
        self.max_input_bytes = maximum;
        self
    }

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

/// Output encoding for supported scene images.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum TextureTarget {
    /// Straight-alpha RGBA8 PNG.
    Png,
    /// Lossless RGB8 or straight-alpha RGBA8 WebP.
    Webp,
    /// KTX2 containing UASTC LDR 4×4 blocks.
    Ktx2Uastc,
}

/// Converts supported in-memory textures for portable scene export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextureTranscoder {
    target: TextureTarget,
    limits: DecodeLimits,
    native_passthrough: bool,
    mipmaps: bool,
}

impl TextureTranscoder {
    /// Creates a transcoder for the given output encoding.
    pub fn new(target: TextureTarget) -> Self {
        Self {
            target,
            limits: DecodeLimits::default(),
            native_passthrough: true,
            mipmaps: false,
        }
    }

    /// Creates a PNG transcoder that keeps suitable core glTF PNG and JPEG inputs by default.
    pub fn png() -> Self {
        Self::new(TextureTarget::Png)
    }

    /// Creates a lossless WebP transcoder.
    pub fn webp() -> Self {
        Self::new(TextureTarget::Webp)
    }

    /// Creates a KTX2 UASTC transcoder.
    pub fn ktx2_uastc() -> Self {
        Self::new(TextureTarget::Ktx2Uastc)
    }

    /// Sets the per-image ceilings for recognized source data.
    #[must_use]
    pub fn with_limits(mut self, limits: DecodeLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Enables or disables byte-for-byte passthrough of core glTF PNG and JPEG in PNG mode.
    #[must_use]
    pub fn with_native_passthrough(mut self, enabled: bool) -> Self {
        self.native_passthrough = enabled;
        self
    }

    /// Enables generation of a full KTX2 mip chain. Has no effect on other targets.
    #[must_use]
    pub fn with_mipmaps(mut self, enabled: bool) -> Self {
        self.mipmaps = enabled;
        self
    }

    /// Wraps this codec in the existing post-process pass with its default output budget.
    pub fn into_pass(self) -> TranscodeImages {
        TranscodeImages::new(self)
    }
}

impl ImageTranscoder for TextureTranscoder {
    fn supports_parallel_transcode(&self) -> bool {
        cfg!(all(feature = "parallel", not(target_family = "wasm")))
    }

    fn transcode(
        &self,
        request: ImageTranscodeRequest<'_>,
    ) -> Result<Option<TranscodedImage>, PostProcessError> {
        let Some(rgba) = decode::rgba(
            request.source,
            self.limits,
            decode::DecodeContext::new(&|| request.check_cancelled()),
            self.target == TextureTarget::Png && self.native_passthrough,
        )?
        else {
            return Ok(None);
        };
        request.check_cancelled()?;
        let encoded = match self.target {
            TextureTarget::Png => output::png(request, rgba),
            TextureTarget::Webp => output::webp(request, self.limits, rgba),
            TextureTarget::Ktx2Uastc => {
                if request.usage == ImageTextureUsage::Mixed {
                    return Err(PostProcessError::invalid(
                        "KTX2 cannot encode mixed texture usages in one image; use separate images",
                    ));
                }
                ktx2::encode(
                    request,
                    self.limits,
                    rgba,
                    request.usage == ImageTextureUsage::SrgbColor,
                    request.usage == ImageTextureUsage::Normal,
                    self.mipmaps,
                )
            }
        };
        encoded.map(Some)
    }
}

fn zeroed<T: Copy + Default>(len: usize) -> Result<Vec<T>, PostProcessError> {
    let mut values = Vec::new();
    values.try_reserve_exact(len)?;
    values.resize(len, T::default());
    Ok(values)
}
