use std::sync::Arc;

use baozi_core::{ImageData, Scene};

use crate::{PassContext, PostProcessError, PostProcessPass};

const DEFAULT_MAX_OUTPUT_BYTES: usize = 512 * 1024 * 1024;

/// A trusted, caller-supplied codec for preparing scene images.
pub trait ImageTranscoder: Send + Sync {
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

/// Borrowed source and operation limits for encoding one image.
#[derive(Clone, Copy)]
pub struct ImageTranscodeRequest<'a> {
    /// The image's encoded bytes, decoded pixels, or external reference.
    pub source: &'a ImageData,
    /// Maximum encoded bytes available for this replacement under the pass's remaining budget.
    pub max_output_bytes: usize,
    context: &'a PassContext<'a>,
}

impl ImageTranscodeRequest<'_> {
    /// Returns a cancellation error when the calling operation has been cancelled.
    pub fn check_cancelled(&self) -> Result<(), PostProcessError> {
        self.context.check_cancelled()
    }
}

/// An encoded image payload and its declared media type.
pub struct TranscodedImage {
    bytes: Arc<[u8]>,
    media_type: String,
}

impl TranscodedImage {
    /// Creates a replacement candidate. The pass requires nonempty bytes and a bare `image/*`
    /// MIME type such as `image/png`.
    pub fn new(bytes: Arc<[u8]>, media_type: impl Into<String>) -> Self {
        Self {
            bytes,
            media_type: media_type.into(),
        }
    }
}

/// Replaces selected image payloads in place, preserving image IDs, metadata, and original URIs.
///
/// Replacements are staged until all codec calls and output checks succeed. A codec can skip
/// images already suitable for the destination. Use [`crate::Pipeline::with`] to run the pass
/// before exporting the prepared scene.
pub struct TranscodeImages {
    transcoder: Arc<dyn ImageTranscoder>,
    max_output_bytes: usize,
}

impl TranscodeImages {
    /// Creates a pass with a total replacement budget of 512 MiB per run.
    pub fn new(transcoder: Arc<dyn ImageTranscoder>) -> Self {
        Self {
            transcoder,
            max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES,
        }
    }

    /// Sets the total encoded replacement bytes allowed per run. Skipped images consume zero bytes.
    pub fn with_max_output_bytes(mut self, max_output_bytes: usize) -> Self {
        self.max_output_bytes = max_output_bytes;
        self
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
        let mut remaining = self.max_output_bytes;
        let mut replacements = Vec::new();
        for (index, image) in scene.images.iter().enumerate() {
            context.check_cancelled()?;
            let result = self.transcoder.transcode(ImageTranscodeRequest {
                source: &image.data,
                max_output_bytes: remaining,
                context,
            });
            context.check_cancelled()?;
            let Some(replacement) = result? else {
                continue;
            };
            if replacement.bytes.is_empty() || !is_image_media_type(&replacement.media_type) {
                return Err(PostProcessError::invalid(format!(
                    "transcoded image {index} needs nonempty bytes and a valid image MIME type"
                )));
            }
            remaining = remaining.checked_sub(replacement.bytes.len()).ok_or_else(|| {
                PostProcessError::invalid(format!(
                    "transcoded image {index} exceeds the remaining output budget of {remaining} bytes"
                ))
            })?;
            replacements.try_reserve(1)?;
            replacements.push((index, replacement));
        }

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
