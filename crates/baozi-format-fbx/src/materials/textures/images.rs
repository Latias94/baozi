use baozi_core::SharedBytes;
use std::collections::HashMap;

use baozi_core::{Image, ImageData, ImageId, Scene};
use baozi_import::util::alloc::try_reserve_exact;
use baozi_import::{
    AssetHandle, AssetPath, DecodeBudget, ImageLoadPolicy, ImportContext, ImportError,
    ImportErrorKind, ImportLimits, ImportMode, IoError,
};
use base64::{Engine, engine::general_purpose::STANDARD};

use crate::discovery::{embedded, reference, relative_source};
use crate::document::Object;
use crate::scene::reserve_map;
use crate::tree::{FbxNode, FbxProperty, reserve_one};
use crate::{copy_string, invalid};

#[derive(Default)]
pub(super) struct Images {
    embedded: HashMap<i64, Option<ImageId>>,
    external: HashMap<(*const u8, usize), ImageId>,
    references: HashMap<AssetPath, ImageId>,
}

impl Images {
    pub(super) fn read(
        &mut self,
        texture: Object<'_, '_>,
        video: Option<Object<'_, '_>>,
        scene: &mut Scene,
        budget: &DecodeBudget,
        context: &mut ImportContext<'_>,
    ) -> Result<Option<ImageId>, ImportError> {
        let sources = [video, Some(texture)];
        for source in sources.into_iter().flatten() {
            let Some(content) = embedded(source.element) else {
                continue;
            };
            if let Some(&image) = self.embedded.get(&source.id) {
                return Ok(image);
            }
            let image = match decode_embedded(content, budget, context) {
                Ok(bytes) => {
                    let data = encoded_data(bytes, reference(source.element), None, context)?;
                    Some(add_image(scene, source, data, context)?)
                }
                Err(error) if matches!(error.kind(), ImportErrorKind::InvalidData { .. }) => {
                    context.recover(
                        "fbx.texture_content",
                        format!(
                            "FBX image {} has invalid embedded content: {error}",
                            source.id
                        ),
                        None,
                    )?;
                    None
                }
                Err(error) => return Err(error),
            };
            reserve_map(&mut self.embedded, budget, "FBX embedded image IDs")?;
            self.embedded.insert(source.id, image);
            return Ok(image);
        }

        let Some((source, path)) = relative_source(sources) else {
            let issue = if sources
                .into_iter()
                .flatten()
                .any(|source| reference(source.element).is_some())
            {
                "uses an absolute or URI authoring path"
            } else {
                "has no image source"
            };
            context.recover(
                "fbx.texture_source",
                format!("FBX texture {} {issue}", texture.id),
                None,
            )?;
            return Ok(None);
        };

        if context.image_load_policy() == ImageLoadPolicy::ExternalRefOnly {
            let path = context.resolve_reference(context.source_path(), path)?;
            if let Some(&image) = self.references.get(&path) {
                return Ok(Some(image));
            }
            reserve_map(&mut self.references, budget, "FBX referenced image IDs")?;
            let reservation =
                context.reserve_bytes("FBX referenced image paths", path.as_str().len() as u64)?;
            let data = ImageData::External {
                uri: copy_string(path.as_str(), context)?,
                media_type: media_type(None, path.extension())
                    .map(|kind| copy_string(kind, context))
                    .transpose()?,
            };
            let image = add_image(scene, source, data, context)?;
            self.references.insert(path, image);
            reservation.commit();
            return Ok(Some(image));
        }

        let origin = context.source_path().clone();
        let loaded = context.read_relative_checked(&origin, path, |handle, length| {
            if length == 0 {
                return Err(invalid("empty sidecar image"));
            }
            let counted = matches!(handle, AssetHandle::Bytes(bytes) if self.external.contains_key(&identity(bytes)));
            if !counted {
                budget.check_image_bytes(length)?;
            }
            Ok(())
        });
        let (_, bytes) = match loaded {
            Ok(loaded) => loaded,
            Err(error)
                if context.mode() == ImportMode::Lenient
                    && (matches!(error.kind(), ImportErrorKind::InvalidData { .. })
                        || error.is_not_found()
                        || matches!(error.io_error(), Some(IoError::NoBackend))) =>
            {
                context.recover(
                    "fbx.texture_reference",
                    format!(
                        "FBX texture {} could not load its relative image: {error}",
                        texture.id
                    ),
                    None,
                )?;
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        let key = identity(&bytes);
        if let Some(&image) = self.external.get(&key) {
            return Ok(Some(image));
        }
        budget.count_image_bytes(bytes.len() as u64)?;
        let data = encoded_data(bytes, Some(path), Some(path), context)?;
        let image = add_image(scene, source, data, context)?;
        reserve_map(&mut self.external, budget, "FBX external image IDs")?;
        self.external.insert(key, image);
        Ok(Some(image))
    }
}

fn identity(bytes: &[u8]) -> (*const u8, usize) {
    (bytes.as_ptr(), bytes.len())
}

fn add_image(
    scene: &mut Scene,
    source: Object<'_, '_>,
    data: ImageData,
    context: &ImportContext<'_>,
) -> Result<ImageId, ImportError> {
    let mut image = Image::new(data);
    image.name = source
        .name()
        .map(|name| copy_string(name, context))
        .transpose()?;
    let id = ImageId::try_from(scene.images.len()).map_err(|_| invalid("image ID exceeds u32"))?;
    reserve_one(&mut scene.images, context)?;
    scene.images.push(image);
    Ok(id)
}

fn encoded_data(
    bytes: SharedBytes,
    filename: Option<&str>,
    uri: Option<&str>,
    context: &ImportContext<'_>,
) -> Result<ImageData, ImportError> {
    let extension = filename
        .and_then(|name| name.rsplit_once('.'))
        .map(|(_, extension)| extension);
    let media_type = media_type(Some(&bytes), extension)
        .map(|kind| copy_string(kind, context))
        .transpose()?;
    let uri = uri.map(|value| copy_string(value, context)).transpose()?;
    Ok(ImageData::Encoded {
        bytes,
        media_type,
        uri,
    })
}

fn media_type(bytes: Option<&[u8]>, extension: Option<&str>) -> Option<&'static str> {
    if let Some(bytes) = bytes {
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Some("image/png");
        }
        if bytes.starts_with(b"\xff\xd8\xff") {
            return Some("image/jpeg");
        }
        if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
            return Some("image/webp");
        }
    }
    let extension = extension?;
    [
        ("png", "image/png"),
        ("jpg", "image/jpeg"),
        ("jpeg", "image/jpeg"),
        ("webp", "image/webp"),
        ("gif", "image/gif"),
        ("bmp", "image/bmp"),
        ("tif", "image/tiff"),
        ("tiff", "image/tiff"),
        ("ktx2", "image/ktx2"),
        ("dds", "image/vnd-ms.dds"),
        ("tga", "image/x-tga"),
    ]
    .into_iter()
    .find_map(|(suffix, media)| extension.eq_ignore_ascii_case(suffix).then_some(media))
}

fn decode_embedded(
    content: &FbxNode<'_>,
    budget: &DecodeBudget,
    context: &ImportContext<'_>,
) -> Result<SharedBytes, ImportError> {
    const CHUNK: usize = 64 * 1024;
    let decoded_len = |encoded: &[u8]| {
        if !encoded.len().is_multiple_of(4) {
            return Err(invalid("invalid Base64 fragment length"));
        }
        let padding = if encoded.ends_with(b"==") {
            2
        } else {
            usize::from(encoded.ends_with(b"="))
        };
        Ok(encoded.len() / 4 * 3 - padding)
    };
    let mut length = 0usize;
    for value in &content.properties {
        context.check_cancelled()?;
        let part = match value {
            FbxProperty::Raw(bytes) => bytes.len(),
            FbxProperty::Text(encoded) => decoded_len(encoded.as_bytes())?,
            _ => {
                return Err(invalid(
                    "embedded image content must be bytes or Base64 text",
                ));
            }
        };
        length = length
            .checked_add(part)
            .ok_or_else(|| invalid("embedded image size overflow"))?;
    }
    if length == 0 {
        return Err(invalid("empty embedded image"));
    }
    ImportLimits::check_bytes(
        "embedded bytes",
        length as u64,
        context.limits().max_file_bytes,
    )?;
    budget.check_image_bytes(length as u64)?;
    let permanent = context.reserve_bytes("FBX image bytes", length as u64)?;
    let temporary = context.reserve_bytes("FBX image decode buffer", length as u64)?;
    let mut bytes = Vec::new();
    try_reserve_exact(&mut bytes, length, "FBX embedded image")?;
    for value in &content.properties {
        match value {
            FbxProperty::Raw(fragment) => {
                for chunk in fragment.chunks(CHUNK) {
                    context.check_cancelled()?;
                    bytes.extend_from_slice(chunk);
                }
            }
            FbxProperty::Text(fragment) => {
                // Each recorded string has its own padding, even in a fragmented image.
                let mut chunks = fragment.as_bytes().chunks(CHUNK).peekable();
                while let Some(chunk) = chunks.next() {
                    context.check_cancelled()?;
                    if chunks.peek().is_some() && chunk.contains(&b'=') {
                        return Err(invalid("Base64 padding precedes the end of a fragment"));
                    }
                    let start = bytes.len();
                    bytes.resize(start + decoded_len(chunk)?, 0);
                    STANDARD
                        .decode_slice(chunk, &mut bytes[start..])
                        .map_err(|error| {
                            invalid(format_args!("invalid Base64 fragment: {error}"))
                        })?;
                }
            }
            _ => {
                return Err(invalid(
                    "embedded image content must be bytes or Base64 text",
                ));
            }
        }
    }
    let bytes: SharedBytes = bytes.into();
    drop(temporary);
    context.check_cancelled()?;
    budget.count_image_bytes(length as u64)?;
    permanent.commit();
    Ok(bytes)
}
