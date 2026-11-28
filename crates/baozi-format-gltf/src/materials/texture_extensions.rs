use baozi_core::{ImageData, MetadataMap, MetadataValue, Scene};
use baozi_import::{ImportContext, ImportError};
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::schema::{BASISU, Document, RawImage, WEBP, item};

use super::RawTexture;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ImageFormat {
    CoreFallback,
    Basisu,
    Webp,
}

const EXTENSIONS: [(&str, ImageFormat); 2] =
    [(BASISU, ImageFormat::Basisu), (WEBP, ImageFormat::Webp)];
const CORE_FALLBACK_METADATA: &str = "gltf.texture.core_fallback";

pub(super) struct TextureSources<'a> {
    images: &'a [RawImage],
    required: [bool; EXTENSIONS.len()],
}

impl<'a> TextureSources<'a> {
    pub(super) fn new(doc: &'a Document) -> Self {
        Self {
            images: &doc.images,
            required: EXTENSIONS.map(|(extension, _)| {
                doc.extensions_required
                    .iter()
                    .flatten()
                    .any(|name| name == extension)
            }),
        }
    }

    pub(super) fn select(
        &self,
        raw: &RawTexture,
        texture: usize,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(usize, Option<ImageFormat>), ImportError> {
        let core = raw.source;
        if let Some(source) = core {
            item(self.images, source, "image").map_err(|error| {
                let role = if has_modern_source(raw) {
                    " core fallback"
                } else {
                    ""
                };
                ImportError::invalid_data(format!("texture {texture}{role}: {error}"))
            })?;
        }
        let mut modern = false;
        let mut selected = None;
        for ((extension, format), required) in EXTENSIONS.into_iter().zip(self.required) {
            let Some(payload) = raw
                .extensions
                .as_ref()
                .and_then(|extensions| extensions.get(extension))
            else {
                continue;
            };
            modern = true;
            let source = extension_source(payload).and_then(|source| {
                item(self.images, source, "image")?;
                if Some(source) == core {
                    return Err(ImportError::invalid_data(
                        "uses the same image as the core fallback",
                    ));
                }
                Ok(source)
            });
            match source {
                Ok(source) if required && selected.is_none() => selected = Some((source, format)),
                Ok(_) => {}
                Err(error) if !required && core.is_some() => ctx.recover(
                    "gltf-texture-source",
                    format!("texture {texture} optional {extension} source is invalid ({error})"),
                    None,
                )?,
                Err(error) => {
                    return Err(ImportError::invalid_data(format!(
                        "texture {texture} {extension}: {error}"
                    )));
                }
            }
        }
        if let Some((source, format)) = selected {
            return Ok((source, Some(format)));
        }
        if let Some(source) = core {
            return Ok((source, modern.then_some(ImageFormat::CoreFallback)));
        }
        let detail = if modern {
            " (without a core fallback the extension must be in extensionsRequired)"
        } else {
            ""
        };
        Err(ImportError::invalid_data(format!(
            "texture {texture} has no supported image source{detail}"
        )))
    }
}

pub(super) fn has_modern_source(raw: &RawTexture) -> bool {
    raw.extensions.as_ref().is_some_and(|extensions| {
        EXTENSIONS
            .iter()
            .any(|(name, _)| extensions.contains_key(*name))
    })
}

pub(super) fn preserve_alternates(raw: &RawTexture, used: ImageFormat, metadata: &mut MetadataMap) {
    // The scene stores one image per texture. Record discarded sources for the exporter.
    if used != ImageFormat::CoreFallback
        && let Some(source) = raw.source
    {
        // This is the authored glTF index, independent of the projected image arena.
        metadata.insert(
            CORE_FALLBACK_METADATA.into(),
            MetadataValue::Uint(source as u64),
        );
    }
    if let Some(extensions) = &raw.extensions {
        for (name, format) in EXTENSIONS {
            if used != format
                && let Some(payload) = extensions.get(name)
            {
                metadata.insert(name.into(), MetadataValue::String(payload.get().into()));
            }
        }
    }
}

fn extension_source(payload: &RawValue) -> Result<usize, ImportError> {
    #[derive(Deserialize)]
    struct Source {
        #[serde(deserialize_with = "crate::integer::deserialize")]
        source: usize,
    }

    if !payload.get().trim_ascii_start().starts_with('{') {
        return Err(ImportError::invalid_data(
            "expected an object with a source image index",
        ));
    }
    serde_json::from_str::<Source>(payload.get())
        .map(|payload| payload.source)
        .map_err(|error| ImportError::invalid_data(error.to_string()))
}

pub(super) fn validate_images(
    scene: &mut Scene,
    checks: Vec<(usize, ImageFormat)>,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    let mut checks = checks.into_iter().peekable();
    for (texture, row) in scene.textures.iter().enumerate() {
        ctx.check_cancelled()?;
        let image = row.image.index();
        let data = &mut scene.images[image].data;
        let Some((_, format)) = checks.next_if(|(index, _)| *index == texture) else {
            let mime = match data {
                ImageData::Encoded { media_type, .. } | ImageData::External { media_type, .. } => {
                    media_type.as_deref()
                }
                _ => None,
            };
            if mime.is_some_and(|name| {
                ["image/ktx2", "image/webp"]
                    .iter()
                    .any(|expected| name.eq_ignore_ascii_case(expected))
            }) {
                ctx.recover(
                    "gltf-image-mime",
                    format!("texture image {image} requires its glTF texture extension"),
                    None,
                )?;
            }
            continue;
        };
        let (expected, header) = match format {
            ImageFormat::Basisu => (Some("image/ktx2"), "Basis KTX2"),
            ImageFormat::Webp => (Some("image/webp"), "WebP"),
            ImageFormat::CoreFallback => (None, "PNG or JPEG"),
        };
        let ImageData::Encoded {
            bytes, media_type, ..
        } = data
        else {
            // The resource loader already reported a missing external image in Lenient mode.
            if let ImageData::External { media_type, .. } = data
                && media_type.is_none()
            {
                *media_type = expected.map(str::to_owned);
            }
            continue;
        };
        let actual = match format {
            ImageFormat::Basisu => basis_ktx2_header(bytes).and(expected),
            ImageFormat::Webp => webp_header(bytes).and(expected),
            ImageFormat::CoreFallback if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => {
                Some("image/png")
            }
            ImageFormat::CoreFallback if bytes.starts_with(b"\xff\xd8\xff") => Some("image/jpeg"),
            ImageFormat::CoreFallback => None,
        };
        let Some(actual) = actual else {
            ctx.recover(
                "gltf-image-header",
                format!("texture image {image} has an invalid {header} header"),
                None,
            )?;
            continue;
        };
        if let Some(declared) = media_type.as_deref()
            && !declared.eq_ignore_ascii_case(actual)
        {
            ctx.recover(
                "gltf-image-mime",
                format!("texture image {image} declares {declared:?} but its header is {actual}"),
                None,
            )?;
        }
        if expected.is_some() && media_type.as_deref() != Some(actual) {
            *media_type = Some(actual.into());
        }
    }
    Ok(())
}

// Keep these container checks aligned with baozi-export's glTF writer.
fn basis_ktx2_header(bytes: &[u8]) -> Option<()> {
    let header = bytes.get(..80)?;
    let width = little_u32(header, 20)?;
    let height = little_u32(header, 24)?;
    if !header.starts_with(b"\xabKTX 20\xbb\r\n\x1a\n")
        || little_u32(header, 12)? != 0 // vkFormat is undefined for Basis Universal.
        || little_u32(header, 16)? != 1
        || width == 0
        || height == 0
        || !width.is_multiple_of(4)
        || !height.is_multiple_of(4)
        || little_u32(header, 28)? != 0
        || little_u32(header, 32)? != 0
        || little_u32(header, 36)? != 1
    {
        return None;
    }
    let levels = usize::try_from(little_u32(header, 40)?).ok()?;
    let index_end = 80usize.checked_add(levels.checked_mul(24)?)?;
    let offset = usize::try_from(little_u32(header, 48)?).ok()?;
    let length = usize::try_from(little_u32(header, 52)?).ok()?;
    if levels == 0 || levels > width.max(height).ilog2() as usize + 1 || offset < index_end {
        return None;
    }
    let descriptor_end = offset.checked_add(length)?;
    let descriptor = bytes.get(offset..descriptor_end)?;
    // Khronos DFD color models ETC1S and UASTC with their allowed supercompression schemes.
    let model = *descriptor.get(12)?;
    if !matches!((model, little_u32(header, 44)?), (163, 1) | (166, 0 | 2)) {
        return None;
    }

    // The mip data is stored smallest first, in reverse level index order.
    let mut end = descriptor_end;
    for level in bytes.get(80..index_end)?.rchunks_exact(24) {
        let offset = usize::try_from(u64::from_le_bytes(level[..8].try_into().ok()?)).ok()?;
        let length = usize::try_from(u64::from_le_bytes(level[8..16].try_into().ok()?)).ok()?;
        if offset < end || length == 0 {
            return None;
        }
        end = offset.checked_add(length)?;
    }
    alignment_tail(bytes, end)
}

fn webp_header(bytes: &[u8]) -> Option<()> {
    if bytes.get(..4)? != b"RIFF" || bytes.get(8..12)? != b"WEBP" {
        return None;
    }
    let end = usize::try_from(little_u32(bytes, 4)?)
        .ok()?
        .checked_add(8)?;
    alignment_tail(bytes, end)?;
    let mut chunks = bytes.get(12..end)?;
    if !matches!(chunks.get(..4)?, b"VP8 " | b"VP8L" | b"VP8X") || little_u32(chunks, 4)? == 0 {
        return None;
    }
    while !chunks.is_empty() {
        let length = usize::try_from(little_u32(chunks, 4)?).ok()?;
        let data_end = 8usize.checked_add(length)?;
        let padding = length % 2;
        if padding != 0 && *chunks.get(data_end)? != 0 {
            return None;
        }
        chunks = chunks.get(data_end.checked_add(padding)?..)?;
    }
    Some(())
}

fn alignment_tail(bytes: &[u8], end: usize) -> Option<()> {
    // Allow the same three-byte alignment convention as the glTF writer's core images.
    let tail = bytes.get(end..)?;
    (tail.len() <= 3 && tail.iter().all(|&byte| byte == 0)).then_some(())
}

fn little_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}
