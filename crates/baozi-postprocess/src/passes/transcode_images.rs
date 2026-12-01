use std::fmt;
use std::sync::Arc;

use baozi_core::{
    ColorInterpretation, Image, ImageData, Scene, SharedBytes, TextureBinding, TextureRole,
};
#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
use rayon::prelude::*;

use crate::{PassContext, PostProcessError, PostProcessPass};

const DEFAULT_MAX_OUTPUT_BYTES: usize = 512 * 1024 * 1024;

#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
const MAX_PARALLEL_TRANSCODES: usize = 4;

/// A trusted, caller-supplied codec for preparing scene images.
pub trait ImageTranscoder: Send + Sync {
    /// Opts into concurrent, speculative calls when the pass is given a host thread pool.
    ///
    /// A call may use less than the remaining output budget and may be repeated or discarded.
    /// Return an error if the replacement exceeds the supplied allowance. Do not use the
    /// allowance to choose different output or skip an image, and do not rely on side effects.
    /// The default keeps calls serial with the exact remaining allowance.
    fn supports_parallel_transcode(&self) -> bool {
        false
    }

    /// Encodes a complete image or returns `Ok(None)` to keep the source payload.
    ///
    /// Poll [`ImageTranscodeRequest::check_cancelled`] during expensive work. Check the output
    /// allowance before allocating encoded bytes and bound any codec working memory separately.
    /// The codec is responsible for the validity of its encoded image data.
    fn transcode(
        &self,
        request: ImageTranscodeRequest<'_>,
    ) -> Result<Option<TranscodedImage>, PostProcessError>;
}

impl<T: ImageTranscoder + ?Sized> ImageTranscoder for Arc<T> {
    fn supports_parallel_transcode(&self) -> bool {
        (**self).supports_parallel_transcode()
    }

    fn transcode(
        &self,
        request: ImageTranscodeRequest<'_>,
    ) -> Result<Option<TranscodedImage>, PostProcessError> {
        (**self).transcode(request)
    }
}

/// Borrowed source and operation limits for encoding one image.
#[derive(Debug, Clone, Copy)]
pub struct ImageTranscodeRequest<'a> {
    /// The image's encoded bytes, decoded pixels, or external reference.
    pub source: &'a ImageData,
    /// Interpretation of this image in material bindings.
    pub usage: ImageTextureUsage,
    /// Maximum encoded bytes available for this call, at most the pass's remaining budget.
    pub max_output_bytes: usize,
    context: &'a PassContext<'a>,
}

impl ImageTranscodeRequest<'_> {
    /// Returns a cancellation error when the calling operation has been cancelled.
    pub fn check_cancelled(&self) -> Result<(), PostProcessError> {
        self.context.check_cancelled()
    }
}

/// Combined material usage of an image, even when sampled through multiple textures.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum ImageTextureUsage {
    /// No material binding samples this image.
    #[default]
    Unbound,
    /// RGB uses the sRGB transfer function and alpha is linear.
    SrgbColor,
    /// Linear color samples.
    LinearColor,
    /// Linear, non-color samples.
    Data,
    /// Linear, tangent-space directions for a normal or clearcoat normal map.
    Normal,
    /// More than one of the above sampling interpretations is used.
    Mixed,
}

impl ImageTextureUsage {
    fn from_binding(binding: &TextureBinding) -> Self {
        match binding.color_interpretation {
            ColorInterpretation::SrgbColor => Self::SrgbColor,
            ColorInterpretation::LinearColor => Self::LinearColor,
            _ if matches!(
                binding.role,
                TextureRole::Normal | TextureRole::ClearcoatNormal
            ) =>
            {
                Self::Normal
            }
            _ => Self::Data,
        }
    }

    fn collect(scene: &Scene, context: &PassContext<'_>) -> Result<Vec<Self>, PostProcessError> {
        let mut usages = Vec::new();
        usages.try_reserve_exact(scene.images.len())?;
        usages.resize(scene.images.len(), Self::Unbound);
        for binding in scene
            .materials
            .iter()
            .flat_map(|material| &material.bindings)
        {
            context.check_cancelled()?;
            let Some(usage) = scene
                .textures
                .get(binding.texture.index())
                .and_then(|texture| usages.get_mut(texture.image.index()))
            else {
                return Err(PostProcessError::invalid(
                    "material binding refers to a missing texture or image",
                ));
            };
            let current = Self::from_binding(binding);
            if *usage == Self::Unbound {
                *usage = current;
            } else if *usage != current {
                *usage = Self::Mixed;
            }
        }
        Ok(usages)
    }
}

/// An encoded image payload and its declared media type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscodedImage {
    bytes: SharedBytes,
    media_type: String,
}

impl TranscodedImage {
    /// Creates a replacement candidate. The pass requires nonempty bytes and a bare `image/*`
    /// MIME type such as `image/png`.
    pub fn new(bytes: SharedBytes, media_type: impl Into<String>) -> Self {
        Self {
            bytes,
            media_type: media_type.into(),
        }
    }
}

/// Replaces selected image payloads in place, preserving image IDs, metadata, and original URIs.
///
/// Replacements are staged until all codec calls and output checks succeed. A codec can skip
/// images already suitable for the destination. On native targets with the `parallel` feature,
/// codecs that opt in can use the supplied host pool. Use [`crate::Pipeline::with`] to run
/// the pass before exporting the prepared scene.
#[derive(Clone)]
pub struct TranscodeImages {
    transcoder: Arc<dyn ImageTranscoder>,
    max_output_bytes: usize,
}

impl fmt::Debug for TranscodeImages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TranscodeImages")
            .field("max_output_bytes", &self.max_output_bytes)
            .finish_non_exhaustive()
    }
}

impl TranscodeImages {
    /// Creates a pass with a total replacement budget of 512 MiB per run.
    pub fn new(transcoder: impl ImageTranscoder + 'static) -> Self {
        Self {
            transcoder: Arc::new(transcoder),
            max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES,
        }
    }

    /// Sets the total encoded replacement bytes allowed per run. Skipped images consume zero bytes.
    pub fn with_max_output_bytes(mut self, max_output_bytes: usize) -> Self {
        self.max_output_bytes = max_output_bytes;
        self
    }

    fn transcode(
        &self,
        image: &Image,
        usage: ImageTextureUsage,
        max_output_bytes: usize,
        context: &PassContext<'_>,
    ) -> Result<Option<TranscodedImage>, PostProcessError> {
        context.check_cancelled()?;
        let result = self.transcoder.transcode(ImageTranscodeRequest {
            source: &image.data,
            usage,
            max_output_bytes,
            context,
        });
        context.check_cancelled()?;
        result
    }

    fn replacements(
        &self,
        images: &[Image],
        usages: &[ImageTextureUsage],
        context: &PassContext<'_>,
    ) -> Result<Vec<(usize, TranscodedImage)>, PostProcessError> {
        let mut remaining = self.max_output_bytes;
        let mut replacements = Vec::new();
        #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
        if let Some(pool) = context
            .thread_pool()
            .filter(|_| self.transcoder.supports_parallel_transcode())
        {
            let width = images
                .len()
                .min(pool.current_num_threads())
                .min(MAX_PARALLEL_TRANSCODES);
            if width > 1 {
                let mut ready = Vec::new();
                ready.try_reserve_exact(width)?;
                for (batch, (images, usages)) in
                    images.chunks(width).zip(usages.chunks(width)).enumerate()
                {
                    context.check_cancelled()?;
                    let first = batch * width;
                    let allowance = remaining / images.len();
                    let mut staged = 0;
                    if images.len() > 1 && allowance != 0 {
                        pool.install(|| {
                            images
                                .par_iter()
                                .zip(usages)
                                .map(|(image, &usage)| {
                                    self.transcode(image, usage, allowance, context)
                                })
                                .collect_into_vec(&mut ready);
                        });
                        for (offset, result) in ready.drain(..).enumerate() {
                            context.check_cancelled()?;
                            let Ok(result) = result else { break };
                            if result
                                .as_ref()
                                .is_some_and(|item| item.bytes.len() > allowance)
                            {
                                break;
                            }
                            stage_replacement(
                                first + offset,
                                result,
                                &mut remaining,
                                &mut replacements,
                            )?;
                            staged = offset + 1;
                        }
                    }
                    for (offset, (image, &usage)) in
                        images.iter().zip(usages).enumerate().skip(staged)
                    {
                        let result = self.transcode(image, usage, remaining, context)?;
                        stage_replacement(
                            first + offset,
                            result,
                            &mut remaining,
                            &mut replacements,
                        )?;
                    }
                }
                return Ok(replacements);
            }
        }
        for (index, (image, &usage)) in images.iter().zip(usages).enumerate() {
            let result = self.transcode(image, usage, remaining, context)?;
            stage_replacement(index, result, &mut remaining, &mut replacements)?;
        }
        Ok(replacements)
    }
}

impl PostProcessPass for TranscodeImages {
    fn name(&self) -> &'static str {
        "transcode_images"
    }

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        context.check_cancelled()?;
        let usages = ImageTextureUsage::collect(scene, context)?;
        let replacements = self.replacements(&scene.images, &usages, context)?;
        context.check_cancelled()?;
        for (index, TranscodedImage { bytes, media_type }) in replacements {
            let data = &mut scene.images[index].data;
            let uri = match data {
                ImageData::Encoded { uri, .. } => uri.take(),
                ImageData::External { uri, .. } => Some(std::mem::take(uri)),
                _ => None,
            };
            *data = ImageData::Encoded {
                bytes,
                media_type: Some(media_type),
                uri,
            };
        }
        Ok(())
    }
}

fn stage_replacement(
    index: usize,
    replacement: Option<TranscodedImage>,
    remaining: &mut usize,
    replacements: &mut Vec<(usize, TranscodedImage)>,
) -> Result<(), PostProcessError> {
    let Some(replacement) = replacement else {
        return Ok(());
    };
    if replacement.bytes.is_empty() || !is_image_media_type(&replacement.media_type) {
        return Err(PostProcessError::invalid(format!(
            "transcoded image {index} needs nonempty bytes and a valid image MIME type"
        )));
    }
    *remaining = remaining
        .checked_sub(replacement.bytes.len())
        .ok_or_else(|| {
            PostProcessError::invalid(format!(
                "transcoded image {index} exceeds the remaining output budget of {remaining} bytes"
            ))
        })?;
    replacements.try_reserve(1)?;
    replacements.push((index, replacement));
    Ok(())
}

fn is_image_media_type(media_type: &str) -> bool {
    let Some((kind, subtype)) = media_type.split_once('/') else {
        return false;
    };
    let Some((first, rest)) = subtype.as_bytes().split_first() else {
        return false;
    };
    // RFC 6838 restricted media subtype names.
    kind.eq_ignore_ascii_case("image")
        && subtype.len() <= 127
        && first.is_ascii_alphanumeric()
        && rest.iter().all(|&byte| {
            byte.is_ascii_alphanumeric()
                || matches!(
                    byte,
                    b'!' | b'#' | b'$' | b'&' | b'-' | b'^' | b'_' | b'.' | b'+'
                )
        })
}
