use baozi_eval::ScenePose;
use baozi_eval::audit::ImageAuditInput;
use baozi_eval::preview::{PreviewError, PreviewMode, PreviewTexture, PreviewTextures};

use crate::image_codec::{
    DecodeLimits, ImageContainerFormat, decode_image_rgba8, inspect_image_data,
};
use crate::{PostProcessErrorKind, Scene};

use super::{HostPreviewTextures, SessionControl, SessionError, SessionErrorKind, eval_error};

pub(super) fn preview_textures(
    scene: &Scene,
    pose: Option<&ScenePose>,
    mode: PreviewMode,
    max_bytes: usize,
    control: &SessionControl,
) -> Result<HostPreviewTextures, SessionError> {
    let mut result = HostPreviewTextures::default();
    let limits = DecodeLimits::default();
    let ids = PreviewTextures::required_image_ids_for_mode(
        scene,
        pose,
        mode,
        Some(&control.cancellation),
    )
    .map_err(preview_error)?;
    for id in ids {
        control.check()?;
        let Some(image) = scene.image(id) else {
            result.textures.unsupported_images.insert(id);
            continue;
        };
        let metadata = inspect_image_data(&image.data);
        if !matches!(
            metadata.format,
            ImageContainerFormat::Png
                | ImageContainerFormat::Jpeg
                | ImageContainerFormat::WebP
                | ImageContainerFormat::Tga
                | ImageContainerFormat::Bmp
                | ImageContainerFormat::RawPixels
        ) {
            result.textures.unsupported_images.insert(id);
            continue;
        }
        let Some((width, height)) = metadata.width.zip(metadata.height) else {
            result.textures.unsupported_images.insert(id);
            continue;
        };
        let remaining = max_bytes - result.decoded_bytes;
        let pixel_bytes = metadata
            .decoded_rgba_bytes_estimate
            .and_then(|bytes| usize::try_from(bytes).ok());
        let over_limit = pixel_bytes
            .is_none_or(|bytes| bytes > remaining.min(limits.max_pixel_bytes))
            || width.max(height) > limits.max_dimension
            || metadata.format != ImageContainerFormat::RawPixels
                && metadata.encoded_bytes > limits.max_input_bytes;
        if over_limit {
            result.budget_exceeded = true;
            result.textures.unsupported_images.insert(id);
            continue;
        }

        // The session budget covers retained RGBA8. Decoder working memory has its own ceiling.
        let decoded = decode_image_rgba8(image, limits, &control.cancellation);
        control.check()?;
        let decoded = match decoded {
            Ok(decoded) => decoded,
            Err(error) => {
                result.budget_exceeded |= matches!(
                    error.kind(),
                    PostProcessErrorKind::Allocation(_) | PostProcessErrorKind::LimitExceeded(_)
                );
                result.textures.unsupported_images.insert(id);
                continue;
            }
        };
        let bytes = decoded.bytes.len();
        if bytes > remaining {
            result.budget_exceeded = true;
            result.textures.unsupported_images.insert(id);
            continue;
        }
        let texture = PreviewTexture::new(decoded.width, decoded.height, decoded.bytes.into_vec())
            .map_err(preview_error)?;
        result.decoded_bytes += bytes;
        result.textures.images.insert(id, texture);
    }
    control.check()?;
    Ok(result)
}

pub(super) fn image_metadata(scene: &Scene) -> Vec<ImageAuditInput> {
    scene
        .images
        .iter()
        .map(|image| {
            let metadata = inspect_image_data(&image.data);
            let mut input = ImageAuditInput::new(metadata.encoded_bytes)
                .with_format(metadata.format.as_str())
                .with_external_uri(metadata.is_external_uri)
                .with_ktx2(metadata.is_ktx2);
            if let Some((width, height)) = metadata.width.zip(metadata.height) {
                input = input.with_dimensions(width, height);
            }
            input
        })
        .collect()
}

fn preview_error(error: PreviewError) -> SessionError {
    let kind = match error {
        PreviewError::Eval(error) => return eval_error(error),
        PreviewError::Cancelled => SessionErrorKind::Cancelled,
        PreviewError::BudgetExceeded { .. } => SessionErrorKind::BudgetExceeded,
        _ => SessionErrorKind::ValidationFailed,
    };
    SessionError::new(kind, error)
}
