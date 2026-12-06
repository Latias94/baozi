#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Bounded in-memory image decoding and texture transcoding for Baozi scenes.
//!
//! [`decode_image_rgba8`] produces tightly packed RGBA8 under [`DecodeLimits`].
//! Resizing filters sRGB color in linear light and treats normal maps as directions.
//! [`TextureTranscoder`] writes PNG, JPEG, lossless WebP, or KTX2 UASTC with optional
//! per-level Zstd supercompression. Its web target routes opaque color to JPEG and
//! other usages to lossless WebP.
//!
//! Use [`DecodeImagesToRaw`] to prepare scene pixels for upload or
//! [`TextureTranscoder::into_pass`] to encode images as a post-process pass.
//!
#![doc = include_str!("../README.md")]

use baozi_core::TextureChannel;
use baozi_import::ImportLimits;
use baozi_postprocess::{
    ImageTextureUsage, ImageTranscodeRequest, ImageTranscoder, PostProcessError,
    PostProcessErrorKind, TranscodeImages, TranscodedImage,
};
use std::borrow::Cow;

mod dds;
mod decode;
pub mod inspect;
mod ktx2;
pub mod normal_flip;
mod output;
pub mod pbr_pack;
mod pixels;
pub mod png_encode;
mod raster;
mod resize;

pub use decode::{DecodeImagesToRaw, DecodedImage, decode_image_rgba8};
pub use inspect::{ImageContainerFormat, ImageMetadata, inspect_image_data};
pub use normal_flip::FlipNormalGreen;
pub use pbr_pack::{PackPbrChannels, PbrChannelLayout};
pub use png_encode::encode_rgba8_png;

const DEFAULT_MAX_OUTPUT_BYTES: usize = 512 * 1024 * 1024;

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
        // Every decode route must be able to hold at least the final RGBA8 plane.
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
        PostProcessErrorKind::LimitExceeded(format!(
            "image exceeds the pixel memory limit of {} bytes",
            self.max_pixel_bytes
        ))
        .into()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Dimensions {
    width: u32,
    height: u32,
    pixels: usize,
}

impl Dimensions {
    fn longest(self) -> u32 {
        self.width.max(self.height)
    }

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
    /// RGB8 PNG for opaque pixels or straight-alpha RGBA8 PNG.
    Png,
    /// Lossless RGB8 or straight-alpha RGBA8 WebP.
    Webp,
    /// KTX2 containing UASTC LDR 4×4 blocks.
    Ktx2Uastc,
    /// Lossy RGB8 JPEG for opaque color images.
    Jpeg,
    /// JPEG for opaque color images and lossless WebP for other images.
    Web,
    /// Keep images within the size limit and encode resized images in a compatible format.
    Preserve,
}

/// Supercompression applied separately to each KTX2 mip level.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Ktx2Supercompression {
    /// Store UASTC blocks directly.
    #[default]
    None,
    /// Store UASTC blocks in Zstandard frames.
    #[non_exhaustive]
    Zstd {
        /// Requested level, clamped to `-7..=4`. The current encoder uses one fast preset.
        level: i8,
    },
}

impl Ktx2Supercompression {
    /// Selects Zstandard supercompression with the default level request of 3.
    pub const fn zstd() -> Self {
        Self::Zstd { level: 3 }
    }

    /// Selects Zstandard supercompression with a level request clamped to `-7..=4`.
    pub const fn zstd_level(level: i8) -> Self {
        let clamped = if level < -7 {
            -7
        } else if level > 4 {
            4
        } else {
            level
        };
        Self::Zstd { level: clamped }
    }
}

/// Converts supported in-memory textures for portable scene export.
///
/// Normal maps that need resampling require a common RGB or RG swizzle across their bindings.
/// RG filtering reconstructs nonnegative Z from R and G before averaging, then writes the
/// normalized direction to RGB.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextureTranscoder {
    target: TextureTarget,
    limits: DecodeLimits,
    native_passthrough: bool,
    keep_smaller_source: bool,
    mipmaps: bool,
    max_dimension: Option<u32>,
    jpeg_quality: u8,
    supercompression: Ktx2Supercompression,
}

impl TextureTranscoder {
    /// Creates a transcoder for the given output encoding.
    pub fn new(target: TextureTarget) -> Self {
        Self {
            target,
            limits: DecodeLimits::default(),
            native_passthrough: true,
            keep_smaller_source: false,
            mipmaps: false,
            max_dimension: None,
            jpeg_quality: 85,
            supercompression: Ktx2Supercompression::None,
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

    /// Creates a KTX2 UASTC transcoder with Zstandard supercompression.
    pub fn ktx2_uastc_zstd() -> Self {
        Self::ktx2_uastc().with_ktx2_supercompression(Ktx2Supercompression::zstd())
    }

    /// Creates a lossy JPEG transcoder for opaque color images.
    pub fn jpeg() -> Self {
        Self::new(TextureTarget::Jpeg)
    }

    /// Creates a transcoder that chooses JPEG or lossless WebP from pixel opacity and usage.
    pub fn web() -> Self {
        Self::new(TextureTarget::Web)
    }

    /// Creates a transcoder that encodes only images resized by a dimension limit.
    /// Resized JPEG and WebP inputs keep their encoding. Other inputs become PNG.
    pub fn preserve() -> Self {
        Self::new(TextureTarget::Preserve)
    }

    /// Sets KTX2 supercompression. Other targets ignore this setting.
    #[must_use]
    pub fn with_ktx2_supercompression(mut self, supercompression: Ktx2Supercompression) -> Self {
        self.supercompression = match supercompression {
            Ktx2Supercompression::Zstd { level } => Ktx2Supercompression::Zstd {
                level: level.clamp(-7, 4),
            },
            none => none,
        };
        self
    }

    /// Sets the JPEG quality, clamped to `1..=100`. The default is 85.
    #[must_use]
    pub fn with_jpeg_quality(mut self, quality: u8) -> Self {
        self.jpeg_quality = quality.clamp(1, 100);
        self
    }

    /// Downscales supported raster images to fit within the supplied number of pixels per axis.
    /// KTX2 requires a limit of at least four and aligns base dimensions to 4×4 blocks.
    #[must_use]
    pub fn with_max_dimension(mut self, maximum: Option<u32>) -> Self {
        self.max_dimension = maximum;
        self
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

    /// Keeps compatible encoded sources when transcoding without resizing would take at least
    /// as many bytes. The default is disabled. Web accepts PNG, JPEG, and WebP sources, PNG
    /// accepts PNG and JPEG, and WebP accepts WebP.
    #[must_use]
    pub fn with_keep_smaller_source(mut self, enabled: bool) -> Self {
        self.keep_smaller_source = enabled;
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

    fn raster_passthrough(&self) -> raster::Passthrough {
        match self.target {
            TextureTarget::Png if self.native_passthrough => raster::Passthrough::Native {
                maximum: self.max_dimension.unwrap_or(u32::MAX),
            },
            TextureTarget::Preserve => raster::Passthrough::Preserve {
                maximum: self.max_dimension.unwrap_or(u32::MAX),
            },
            _ => raster::Passthrough::None,
        }
    }

    /// Returns the largest strictly smaller payload the caller's budget can distinguish.
    fn smaller_source_cutoff(&self, request: ImageTranscodeRequest<'_>) -> Option<usize> {
        use raster::Format::{Jpeg, Png, WebP};

        let (format, len) = inspect::raster_source(request.source)?;
        match (self.target, format) {
            (TextureTarget::Web, Png | Jpeg | WebP)
            | (TextureTarget::Png, Png | Jpeg)
            | (TextureTarget::Webp, WebP) => len
                .checked_sub(1)
                .filter(|&cutoff| cutoff <= request.max_output_bytes),
            _ => None,
        }
    }

    fn validate_max_dimension(&self) -> Result<(), PostProcessError> {
        let Some(maximum) = self.max_dimension else {
            return Ok(());
        };
        let align = self.target == TextureTarget::Ktx2Uastc;
        if maximum == 0 || (align && maximum < ktx2::BLOCK_SIDE) {
            return Err(PostProcessError::invalid(
                "texture size limit must be positive and at least four for KTX2",
            ));
        }
        Ok(())
    }

    fn resize_target(
        &self,
        source: Dimensions,
        usage: ImageTextureUsage,
    ) -> Result<Option<Dimensions>, PostProcessError> {
        self.validate_max_dimension()?;
        let Some(maximum) = self.max_dimension else {
            return Ok(None);
        };
        let align = self.target == TextureTarget::Ktx2Uastc;
        // Use the largest whole block allowed when rounding up would cross the cap.
        let cap = if align {
            maximum - maximum % ktx2::BLOCK_SIDE
        } else {
            maximum
        };
        let longest = source.longest();
        if longest <= cap {
            return Ok(None);
        }
        if usage == ImageTextureUsage::Mixed {
            return Err(PostProcessError::invalid(
                "cannot downscale an image with mixed texture usages; use separate images",
            ));
        }
        let scale = |dimension| {
            let scaled = (u64::from(dimension) * u64::from(cap) / u64::from(longest)) as u32;
            if align {
                (scaled - scaled % ktx2::BLOCK_SIDE).max(ktx2::BLOCK_SIDE)
            } else {
                scaled.max(1)
            }
        };
        self.limits
            .dimensions(scale(source.width), scale(source.height))
            .map(Some)
    }
}

impl ImageTranscoder for TextureTranscoder {
    fn supports_parallel_transcode(&self) -> bool {
        cfg!(all(feature = "parallel", not(target_family = "wasm")))
    }

    fn transcode(
        &self,
        mut request: ImageTranscodeRequest<'_>,
    ) -> Result<Option<TranscodedImage>, PostProcessError> {
        request.check_cancelled()?;
        self.validate_max_dimension()?;
        if self.target == TextureTarget::Preserve && self.max_dimension.is_none() {
            return Ok(None);
        }
        let Some(rgba) = decode::rgba(
            request.source,
            self.limits,
            decode::DecodeContext::new(&|| request.check_cancelled()),
            self.raster_passthrough(),
        )?
        else {
            return Ok(None);
        };
        let resized = self.resize_target(rgba.dimensions, request.usage)?;
        if self.target == TextureTarget::Ktx2Uastc {
            // KTX2 uses one sampling interpretation for the DFD and mip filter.
            if request.usage == ImageTextureUsage::Mixed {
                return Err(PostProcessError::invalid(
                    "KTX2 cannot encode mixed texture usages in one image; use separate images",
                ));
            }
            return ktx2::encode(
                request,
                self.limits,
                rgba,
                ktx2::Encoding {
                    resized_base: resized,
                    mipmaps: self.mipmaps,
                    supercompression: self.supercompression,
                },
            )
            .map(Some);
        }
        if self.target == TextureTarget::Preserve && resized.is_none() {
            return Ok(None);
        }
        // JPEG color transforms and quantization can corrupt data or normal channels
        // even when alpha is uniformly opaque.
        let opaque_color = match self.target {
            TextureTarget::Jpeg | TextureTarget::Web => {
                matches!(
                    request.usage,
                    ImageTextureUsage::SrgbColor | ImageTextureUsage::LinearColor
                ) && rgba.is_opaque(request)?
            }
            _ => false,
        };
        if self.target == TextureTarget::Jpeg && !opaque_color {
            return Err(PostProcessError::invalid(
                "JPEG requires an opaque color image",
            ));
        }
        let rgba = if let Some(size) = resized {
            resize::rescale(request, self.limits, rgba, size)?
        } else {
            rgba
        };
        request.check_cancelled()?;
        let source_cutoff = if self.keep_smaller_source && resized.is_none() {
            self.smaller_source_cutoff(request)
        } else {
            None
        };
        if let Some(cutoff) = source_cutoff {
            request.max_output_bytes = cutoff;
        }
        let target = match self.target {
            TextureTarget::Web if opaque_color => TextureTarget::Jpeg,
            TextureTarget::Web => TextureTarget::Webp,
            TextureTarget::Preserve => match inspect::raster_source(request.source) {
                Some((raster::Format::Jpeg, _)) => TextureTarget::Jpeg,
                Some((raster::Format::WebP, _)) => TextureTarget::Webp,
                _ => TextureTarget::Png,
            },
            target => target,
        };
        let (format, encoded) = match target {
            TextureTarget::Png => ("PNG", output::png(request, rgba)),
            TextureTarget::Webp => ("WebP", output::webp(request, self.limits, rgba)),
            TextureTarget::Jpeg => (
                "JPEG",
                output::jpeg(request, self.limits, rgba, self.jpeg_quality),
            ),
            _ => unreachable!("expected a raster encoder"),
        };
        if let Some(cutoff) = source_cutoff
            && let Err(error) = &encoded
            && reached_source_cutoff(error, format, cutoff)
        {
            request.check_cancelled()?;
            return Ok(None);
        }
        encoded.map(Some)
    }
}

/// The raster encoders report the bounded writer's limit as an invalid-data error.
fn reached_source_cutoff(error: &PostProcessError, format: &str, cutoff: usize) -> bool {
    matches!(error.kind(), PostProcessErrorKind::Invalid(message)
        if *message == format!("{format} exceeds the remaining output budget of {cutoff} bytes"))
}

impl Rgba<'_> {
    fn is_opaque(&self, request: ImageTranscodeRequest<'_>) -> Result<bool, PostProcessError> {
        for row in self.bytes.chunks_exact(self.dimensions.width as usize * 4) {
            request.check_cancelled()?;
            if row.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 255) {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

fn channel_index(channel: TextureChannel) -> Option<usize> {
    match channel {
        TextureChannel::Red => Some(0),
        TextureChannel::Green => Some(1),
        TextureChannel::Blue => Some(2),
        TextureChannel::Alpha => Some(3),
        TextureChannel::Zero | TextureChannel::One => None,
    }
}

fn zeroed<T: Copy + Default>(len: usize) -> Result<Vec<T>, PostProcessError> {
    let mut values = Vec::new();
    values.try_reserve_exact(len)?;
    values.resize(len, T::default());
    Ok(values)
}
