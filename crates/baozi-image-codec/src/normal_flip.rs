//! Normal map conversion between opposing Y-axis conventions.

use baozi_core::{ImageData, NormalMapHandedness, Scene, SharedBytes};
use baozi_postprocess::{
    FlipNormalGreen as FlipPass, PassContext, PostProcessError, PostProcessPass,
};

use crate::{DecodeLimits, Rgba, channel_index, png_encode};

/// Inverts the sampled Y component of normal and clearcoat normal maps.
///
/// Shared images are flipped once when all their uses agree on a stored Y channel.
/// Unsupported or ambiguous sources are reported as warnings. Replacements are committed
/// together after decoding and encoding complete successfully.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FlipNormalGreen {
    limits: DecodeLimits,
    flip: FlipPass,
}

impl FlipNormalGreen {
    /// Creates a pass with default per-image decode limits and a 512 MiB output budget.
    pub fn new() -> Self {
        Self::default()
    }

    /// Converts maps to the requested convention, assuming untagged maps are OpenGL.
    /// Successfully converted images are tagged so the operation is idempotent.
    pub fn to_handedness(target: NormalMapHandedness) -> Self {
        Self {
            flip: FlipPass::to_handedness(target),
            ..Self::default()
        }
    }

    /// Sets the limits for each decoded normal map.
    #[must_use]
    pub fn with_limits(mut self, limits: DecodeLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Sets the aggregate encoded size allowed for replacements in one run.
    #[must_use]
    pub fn with_max_output_bytes(mut self, max_output_bytes: usize) -> Self {
        self.flip = self.flip.with_max_output_bytes(max_output_bytes);
        self
    }
}

impl PostProcessPass for FlipNormalGreen {
    fn name(&self) -> &'static str {
        self.flip.name()
    }

    fn validate(&self, scene: &Scene) -> Result<(), PostProcessError> {
        self.flip.validate(scene)
    }

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        self.flip
            .run_with_converter(scene, context, |image, channel, memory, output, context| {
                let Some(channel) = channel_index(channel) else {
                    return Ok(None);
                };
                let limits = self
                    .limits
                    .with_max_pixel_bytes(self.limits.max_pixel_bytes.min(memory));
                let Some(rgba) = png_encode::decode_source(&image.data, limits, context)? else {
                    return Ok(None);
                };
                let mut remaining = output.min(memory.saturating_sub(rgba.bytes.len()));
                let bytes = flip_png(rgba, channel, &mut remaining, context)?;
                Ok(Some(ImageData::Encoded {
                    bytes,
                    media_type: Some("image/png".into()),
                    uri: None,
                }))
            })
    }
}

fn flip_png(
    rgba: Rgba<'_>,
    channel: usize,
    remaining: &mut usize,
    context: &PassContext<'_>,
) -> Result<SharedBytes, PostProcessError> {
    let width = rgba.dimensions.width as usize;
    let pixels = rgba.bytes.as_chunks::<4>().0;
    let opaque_alpha = if channel == 3 { 0 } else { 255 };
    let mut color = png::ColorType::Rgb;
    for row in pixels.chunks_exact(width) {
        context.check_cancelled()?;
        if row.iter().any(|pixel| pixel[3] != opaque_alpha) {
            color = png::ColorType::Rgba;
            break;
        }
    }
    let channels = color.samples();
    png_encode::encode_rows(
        rgba.dimensions,
        color,
        remaining,
        context,
        |row_index, row| {
            let source = &pixels[row_index * width..][..width];
            for (&pixel, output) in source.iter().zip(row.chunks_exact_mut(channels)) {
                let mut pixel = pixel;
                pixel[channel] = 255 - pixel[channel];
                output.copy_from_slice(&pixel[..channels]);
            }
        },
    )
}
