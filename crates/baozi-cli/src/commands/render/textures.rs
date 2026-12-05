use baozi::eval::preview::{PreviewError, PreviewTexture, PreviewTextures};
use baozi::image_codec::{
    DecodeLimits, ImageContainerFormat, decode_image_rgba8, inspect_image_data,
};
use baozi::scene::{Image, ImageData, TextureRole};
use baozi::{CancellationToken, Scene};

pub(super) fn decode_preview_textures(
    scene: &Scene,
    max_bytes: usize,
    cancellation: &CancellationToken,
) -> Result<PreviewTextures, PreviewError> {
    let mut textures = PreviewTextures::default();
    let mut remaining = max_bytes;
    let defaults = DecodeLimits::default();
    for material in &scene.materials {
        check_cancelled(cancellation)?;
        let Some(texture) = material
            .binding(TextureRole::BaseColor)
            .or_else(|| material.binding(TextureRole::Diffuse))
            .and_then(|binding| scene.texture(binding.texture))
        else {
            continue;
        };
        let id = texture.image;
        if textures.images.contains_key(&id) || textures.unsupported_images.contains(&id) {
            continue;
        }
        let limits = defaults.with_max_pixel_bytes(remaining.min(defaults.max_pixel_bytes));
        let decoded = scene
            .image(id)
            .and_then(|image| decode(image, limits, cancellation));
        check_cancelled(cancellation)?;
        if let Some((texture, bytes)) = decoded {
            remaining -= bytes;
            textures.images.insert(id, texture);
        } else {
            textures.unsupported_images.insert(id);
        }
    }
    check_cancelled(cancellation)?;
    Ok(textures)
}

fn decode(
    image: &Image,
    limits: DecodeLimits,
    cancellation: &CancellationToken,
) -> Option<(PreviewTexture, usize)> {
    match &image.data {
        ImageData::Encoded { bytes, .. } if bytes.len() <= limits.max_input_bytes => {
            let metadata = inspect_image_data(&image.data);
            if !matches!(
                metadata.format,
                ImageContainerFormat::Png
                    | ImageContainerFormat::Jpeg
                    | ImageContainerFormat::WebP
                    | ImageContainerFormat::Tga
                    | ImageContainerFormat::Bmp
            ) {
                return None;
            }
            check_size(metadata.width?, metadata.height?, limits)?;
        }
        ImageData::Pixels { width, height, .. } => check_size(*width, *height, limits)?,
        _ => return None,
    }
    let decoded = decode_image_rgba8(image, limits, cancellation).ok()?;
    check_size(decoded.width, decoded.height, limits)?;
    let bytes = decoded.bytes.len();
    let texture =
        PreviewTexture::new(decoded.width, decoded.height, decoded.bytes.into_vec()).ok()?;
    Some((texture, bytes))
}

fn check_size(width: u32, height: u32, limits: DecodeLimits) -> Option<()> {
    let bytes = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    (bytes > 0 && bytes <= limits.max_pixel_bytes && width.max(height) <= limits.max_dimension)
        .then_some(())
}

fn check_cancelled(cancellation: &CancellationToken) -> Result<(), PreviewError> {
    if cancellation.is_cancelled() {
        return Err(PreviewError::Cancelled);
    }
    Ok(())
}
