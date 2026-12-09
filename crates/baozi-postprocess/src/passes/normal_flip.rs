use baozi_core::{
    Image, ImageData, NormalMapHandedness, PixelFormat, Scene, TextureChannel, TextureRole,
};

use crate::{PassContext, PostProcessError, PostProcessErrorKind, PostProcessPass, png};

/// Changes the sampled Y component of normal and clearcoat normal maps.
///
/// The pass supports decoded pixels and PNG payloads. Each shared image is converted once, when
/// all of its material bindings agree on a stored normal Y channel. Unsupported or ambiguous
/// images that require a flip are reported as warnings. Replacements are staged before writeback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlipNormalGreen {
    target: Option<NormalMapHandedness>,
    max_output_bytes: usize,
}

impl Default for FlipNormalGreen {
    fn default() -> Self {
        Self {
            target: None,
            max_output_bytes: 512 * 1024 * 1024,
        }
    }
}

impl FlipNormalGreen {
    /// Creates an unconditional flip with an aggregate replacement budget of 512 MiB.
    pub fn new() -> Self {
        Self::default()
    }

    /// Converts maps to the requested convention, assuming untagged maps are OpenGL.
    ///
    /// Maps already in the target convention keep their pixels. A successful conversion records
    /// the target on the image so running the same pass again is idempotent.
    /// [`NormalMapHandedness::Unknown`] is invalid as a target.
    pub fn to_handedness(target: NormalMapHandedness) -> Self {
        Self {
            target: Some(target),
            ..Self::default()
        }
    }

    /// Sets the aggregate payload bytes allowed for replacements in one run.
    #[must_use]
    pub const fn with_max_output_bytes(mut self, max_output_bytes: usize) -> Self {
        self.max_output_bytes = max_output_bytes;
        self
    }

    fn validate_target(self) -> Result<(), PostProcessError> {
        if self.target.is_some_and(|target| {
            !matches!(
                target,
                NormalMapHandedness::OpenGl | NormalMapHandedness::DirectX
            )
        }) {
            return Err(PostProcessError::invalid(
                "normal map target must be OpenGL or DirectX",
            ));
        }
        Ok(())
    }
}

impl PostProcessPass for FlipNormalGreen {
    fn name(&self) -> &'static str {
        "flip_normal_green"
    }

    fn validate(&self, _scene: &Scene) -> Result<(), PostProcessError> {
        self.validate_target()
    }

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        self.run_with_converter(scene, context, |image, channel, memory, _, context| {
            invert_image(image, channel, memory, context)
        })
    }
}

impl FlipNormalGreen {
    /// Runs the pass with a caller-supplied image codec.
    ///
    /// The converter receives the selected stored channel, remaining working bytes, and
    /// remaining replacement bytes. Return encoded or decoded replacement data, or `None`
    /// for an unsupported image. The pass handles image usage, tags, and atomic writeback.
    pub fn run_with_converter(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
        mut convert: impl FnMut(
            &Image,
            TextureChannel,
            usize,
            usize,
            &PassContext<'_>,
        ) -> Result<Option<ImageData>, PostProcessError>,
    ) -> Result<(), PostProcessError> {
        use NormalMapHandedness::{DirectX, OpenGl, Unknown};

        context.check_cancelled()?;
        self.validate_target()?;
        let count = scene.images.len();
        let mut memory = remaining_bytes(
            context.budget().max_memory_bytes,
            count.checked_mul(size_of::<ImageUse>() + size_of::<Edit>()),
        )?;
        let usages = image_usages(scene, context)?;
        let mut edits = Vec::new();
        edits.try_reserve_exact(count)?;
        let mut output = self.max_output_bytes;
        for (index, (image, usage)) in scene.images.iter().zip(usages).enumerate() {
            context.check_cancelled()?;
            let current = image.normal_handedness;
            if matches!(usage, ImageUse::Unused | ImageUse::Other) || self.target == Some(current) {
                continue;
            }
            if self.target == Some(OpenGl) && current == Unknown {
                edits.push((index, OpenGl, None));
                continue;
            }
            let channel = match usage {
                ImageUse::Mixed => {
                    context.warn_with_code(
                        self.name(),
                        "image.normal_flip_skipped_mixed",
                        format!(
                            "image {index} has non-normal uses or conflicting normal Y channels"
                        ),
                    );
                    continue;
                }
                ImageUse::Normal(Some(channel))
                    if !matches!(channel, TextureChannel::Zero | TextureChannel::One) =>
                {
                    channel
                }
                _ => {
                    context.warn_with_code(
                        self.name(),
                        "image.normal_flip_skipped_constant",
                        format!("image {index} has no stored channel for the normal Y component"),
                    );
                    continue;
                }
            };
            let Some(data) = convert(image, channel, memory, output, context)? else {
                context.warn_with_code(
                    self.name(),
                    "image.normal_flip_skipped_unsupported",
                    format!("image {index} has an unsupported or external normal map source"),
                );
                continue;
            };
            let size = match &data {
                ImageData::Pixels { bytes, .. } | ImageData::Encoded { bytes, .. } => bytes.len(),
                _ => {
                    return Err(PostProcessError::invalid(
                        "normal map replacement needs pixels",
                    ));
                }
            };
            output = remaining_bytes(output, Some(size))?;
            memory = remaining_bytes(memory, Some(size))?;
            let handedness = self.target.unwrap_or(match current {
                OpenGl => DirectX,
                DirectX => OpenGl,
                _ => Unknown,
            });
            edits.push((index, handedness, Some(data)));
        }
        context.check_cancelled()?;
        for (index, handedness, data) in edits {
            let image = &mut scene.images[index];
            if let Some(mut data) = data {
                if let (ImageData::Encoded { uri, .. }, ImageData::Encoded { uri: original, .. }) =
                    (&mut data, &mut image.data)
                {
                    *uri = original.take();
                }
                image.data = data;
            }
            image.normal_handedness = handedness;
        }
        Ok(())
    }
}

type Edit = (usize, NormalMapHandedness, Option<ImageData>);

fn remaining_bytes(remaining: usize, size: Option<usize>) -> Result<usize, PostProcessError> {
    size.and_then(|bytes| remaining.checked_sub(bytes))
        .ok_or_else(|| {
            PostProcessErrorKind::LimitExceeded(
                "normal map conversion exceeds its byte budget".into(),
            )
            .into()
        })
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum ImageUse {
    #[default]
    Unused,
    Other,
    Normal(Option<TextureChannel>),
    Mixed,
}

fn image_usages(
    scene: &Scene,
    context: &PassContext<'_>,
) -> Result<Vec<ImageUse>, PostProcessError> {
    let mut usages = Vec::new();
    usages.try_reserve_exact(scene.images.len())?;
    usages.resize(scene.images.len(), ImageUse::Unused);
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
            let current = if matches!(
                binding.role,
                TextureRole::Normal | TextureRole::ClearcoatNormal
            ) {
                ImageUse::Normal(binding.swizzle.as_slice().get(1).copied())
            } else {
                ImageUse::Other
            };
            *usage = if *usage == ImageUse::Unused || *usage == current {
                current
            } else {
                ImageUse::Mixed
            };
        }
    }
    Ok(usages)
}

fn invert_image(
    image: &Image,
    channel: TextureChannel,
    memory: usize,
    context: &PassContext<'_>,
) -> Result<Option<ImageData>, PostProcessError> {
    let lane = match channel {
        TextureChannel::Red => 0,
        TextureChannel::Green => 1,
        TextureChannel::Blue => 2,
        TextureChannel::Alpha => 3,
        TextureChannel::Zero | TextureChannel::One => return Ok(None),
    };
    let data = match &image.data {
        ImageData::Pixels {
            width,
            height,
            format,
            bytes,
        } => {
            if !image.is_valid() {
                return Err(PostProcessError::invalid(
                    "invalid decoded normal map layout",
                ));
            }
            if lane >= format.channels() {
                return Ok(None);
            }
            remaining_bytes(memory, Some(bytes.len()))?;
            let mut pixels = Vec::new();
            pixels.try_reserve_exact(bytes.len())?;
            for block in bytes.chunks(64 * 1024) {
                context.check_cancelled()?;
                pixels.extend_from_slice(block);
            }
            let lane = if *format == PixelFormat::Bgra8 && lane.is_multiple_of(2) {
                2 - lane
            } else {
                lane
            };
            invert_pixels(&mut pixels, *format, lane, context)?;
            ImageData::Pixels {
                width: *width,
                height: *height,
                format: *format,
                bytes: pixels.into(),
            }
        }
        ImageData::Encoded { bytes, .. } if bytes.starts_with(png::SIGNATURE) => {
            let size = png::dimensions(bytes)
                .ok_or_else(|| PostProcessError::invalid("invalid normal map PNG header"))?
                .map(|size| size as usize);
            let mut pixels = png::decode_rgba8(bytes, memory, || context.check_cancelled())?;
            let working = remaining_bytes(memory, Some(pixels.capacity()))?;
            let encode_bytes = png::rgba8_encode_work_bytes(size).ok_or_else(|| {
                PostProcessError::invalid("normal map PNG exceeds the encoder dimensions")
            })?;
            remaining_bytes(working, Some(encode_bytes))?;
            invert_pixels(&mut pixels, PixelFormat::Rgba8, lane, context)?;
            ImageData::Encoded {
                bytes: png::encode_rgba8(size, &pixels, context)?.into(),
                media_type: Some("image/png".into()),
                uri: None,
            }
        }
        _ => return Ok(None),
    };
    Ok(Some(data))
}

fn invert_pixels(
    pixels: &mut [u8],
    format: PixelFormat,
    lane: usize,
    context: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    let stride = format.bytes_per_pixel();
    let width = stride / format.channels();
    for (index, pixel) in pixels.chunks_exact_mut(stride).enumerate() {
        if index.is_multiple_of(4096) {
            context.check_cancelled()?;
        }
        let y = &mut pixel[lane * width..][..width];
        if format.is_float() {
            let value = f32::from_le_bytes(y.try_into().expect("four-byte float pixel component"));
            y.copy_from_slice(&(1.0 - value).to_le_bytes());
        } else {
            for byte in y {
                *byte = !*byte;
            }
        }
    }
    Ok(())
}
