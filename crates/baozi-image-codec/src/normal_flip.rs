//! Normal map conversion between opposing Y-axis conventions.

use baozi_core::{ImageData, Scene, SharedBytes, TextureChannel, TextureRole};
use baozi_postprocess::{PassContext, PostProcessError, PostProcessPass};

use crate::{DEFAULT_MAX_OUTPUT_BYTES, DecodeLimits, Rgba, channel_index, png_encode, zeroed};

/// Inverts the sampled Y component of normal and clearcoat normal maps.
///
/// Shared images are flipped once when all their uses agree on a stored Y channel.
/// Unsupported or ambiguous sources are reported as warnings. Replacements are committed
/// together after decoding and encoding complete successfully.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlipNormalGreen {
    limits: DecodeLimits,
    max_output_bytes: usize,
}

impl Default for FlipNormalGreen {
    fn default() -> Self {
        Self {
            limits: DecodeLimits::default(),
            max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES,
        }
    }
}

impl FlipNormalGreen {
    /// Creates a pass with default per-image decode limits and a 512 MiB output budget.
    pub fn new() -> Self {
        Self::default()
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
        self.max_output_bytes = max_output_bytes;
        self
    }
}

impl PostProcessPass for FlipNormalGreen {
    fn name(&self) -> &'static str {
        "flip_normal_green"
    }

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        let usages = image_usages(scene, context)?;
        let mut replacements = Vec::new();
        let mut remaining = self.max_output_bytes;
        for (index, (image, usage)) in scene.images.iter().zip(usages).enumerate() {
            context.check_cancelled()?;
            let y_lane = match usage.normal_y {
                NormalY::Unused => continue,
                NormalY::Shared(lane) if !usage.non_normal => lane,
                _ => {
                    context.warn_with_code(
                        self.name(),
                        "image.normal_flip_skipped_mixed",
                        format!(
                            "image {index} has non-normal uses or conflicting normal Y channels"
                        ),
                    );
                    continue;
                }
            };
            let Some(channel) = y_lane.and_then(channel_index) else {
                context.warn_with_code(
                    self.name(),
                    "image.normal_flip_skipped_constant",
                    format!("image {index} has no stored channel for the normal Y component"),
                );
                continue;
            };
            let Some(rgba) = png_encode::decode_source(&image.data, self.limits, context)? else {
                context.warn_with_code(
                    self.name(),
                    "image.normal_flip_skipped_unsupported",
                    format!("image {index} has an unsupported or external normal map source"),
                );
                continue;
            };
            let bytes = flip_png(rgba, channel, &mut remaining, context)?;
            replacements.try_reserve(1)?;
            replacements.push((index, bytes));
        }
        context.check_cancelled()?;
        for (index, bytes) in replacements {
            let data = &mut scene.images[index].data;
            let uri = match data {
                ImageData::Encoded { uri, .. } => uri.take(),
                _ => None,
            };
            *data = ImageData::Encoded {
                bytes,
                media_type: Some("image/png".into()),
                uri,
            };
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Default)]
struct ImageUsage {
    normal_y: NormalY,
    non_normal: bool,
}

#[derive(Clone, Copy, Default)]
enum NormalY {
    #[default]
    Unused,
    Shared(Option<TextureChannel>),
    Conflicting,
}

fn image_usages(
    scene: &Scene,
    context: &PassContext<'_>,
) -> Result<Vec<ImageUsage>, PostProcessError> {
    context.check_cancelled()?;
    let mut usages = zeroed::<ImageUsage>(scene.images.len())?;
    for material in &scene.materials {
        context.check_cancelled()?;
        for binding in &material.bindings {
            context.check_cancelled()?;
            let usage = scene
                .texture(binding.texture)
                .and_then(|texture| usages.get_mut(texture.image.index()))
                .ok_or_else(|| {
                    PostProcessError::invalid(
                        "material binding refers to a missing texture or image",
                    )
                })?;
            if matches!(
                binding.role,
                TextureRole::Normal | TextureRole::ClearcoatNormal
            ) {
                let y_lane = binding.swizzle.as_slice().get(1).copied();
                usage.normal_y = match usage.normal_y {
                    NormalY::Unused => NormalY::Shared(y_lane),
                    NormalY::Shared(previous) if previous == y_lane => NormalY::Shared(y_lane),
                    _ => NormalY::Conflicting,
                };
            } else {
                usage.non_normal = true;
            }
        }
    }
    Ok(usages)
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
