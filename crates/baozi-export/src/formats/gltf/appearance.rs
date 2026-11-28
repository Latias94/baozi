mod binding;
mod material;
mod mtoon;
#[cfg(test)]
mod tests;

use baozi_core::{
    Image, ImageData, MetadataMap, MetadataValue, MipmapFilter, Sampler, Scene, TexelFilter,
    TextureAddressMode, TextureRole,
};
use serde_json::{Map, Value, json};

use super::{
    Builder, GltfExtensionTarget as Target, GltfImageStorage, extension, extension_metadata_key,
    extensions::warn_metadata_loss, object_with_metadata,
};
use crate::{ExportContext, ExportError};

type JsonObject = Map<String, Value>;

const CORE_FALLBACK_METADATA: &str = "gltf.texture.core_fallback";

pub(super) fn texture_info_mut(row: &mut JsonObject, role: TextureRole) -> Option<&mut JsonObject> {
    let slot = binding::slot(role)?;
    let group = match slot.group {
        binding::Group::Material => row,
        binding::Group::Pbr => row.get_mut(material::PBR)?.as_object_mut()?,
        binding::Group::Extension(name) => {
            row.get_mut("extensions")?.get_mut(name)?.as_object_mut()?
        }
    };
    group.get_mut(slot.field)?.as_object_mut()
}

pub(super) fn texture_info_roles() -> impl Iterator<Item = TextureRole> {
    binding::roles()
}

pub(super) fn write<'scene>(
    builder: &mut Builder<'scene, '_>,
    scene: &'scene Scene,
) -> Result<(), ExportError> {
    let storage = builder
        .ctx
        .option::<GltfImageStorage>()
        .copied()
        .unwrap_or_default();
    let mut images = Vec::new();
    let mut image_ids = Vec::with_capacity(scene.images.len());
    for (index, image) in scene.images.iter().enumerate() {
        builder.ctx.check_cancelled()?;
        let row = write_image(builder, index, image, storage)?;
        image_ids.push(row.map(|(row, format)| {
            let index = images.len();
            images.push(Value::Object(row));
            (index, format)
        }));
    }
    builder.array("images", images);

    let mut samplers = Vec::with_capacity(scene.samplers.len());
    for (index, sampler) in scene.samplers.iter().enumerate() {
        builder.ctx.check_cancelled()?;
        samplers.push(Value::Object(write_sampler(builder.ctx, index, sampler)?));
    }
    builder.array("samplers", samplers);

    let mut textures = Vec::new();
    let mut texture_ids = Vec::with_capacity(scene.textures.len());
    for (index, texture) in scene.textures.iter().enumerate() {
        builder.ctx.check_cancelled()?;
        let core_fallback = texture.metadata.get(CORE_FALLBACK_METADATA);
        if let Some(MetadataValue::Uint(source)) = core_fallback {
            builder.ctx.warn_loss(
                "gltf.texture_fallback",
                format!("texture {index} cannot restore its authored core fallback image {source}"),
            )?;
        }
        let Some((source, format)) = image_ids[texture.image.index()] else {
            texture_ids.push(None);
            continue;
        };
        let mut row = appearance_host_object(
            builder,
            Target::Texture(textures.len()),
            texture.name.as_deref(),
            &texture.metadata,
            &format!("texture {index}"),
            |key| {
                key == CORE_FALLBACK_METADATA
                    && matches!(core_fallback, Some(MetadataValue::Uint(_)))
            },
        )?;
        if let Some(name) = format.texture_extension {
            extension(&mut row, name, json!({"source": source}));
            builder.require(name);
        } else {
            row.insert("source".into(), json!(source));
        }
        if let Some(sampler) = texture.sampler {
            row.insert("sampler".into(), json!(sampler.index()));
        }
        texture_ids.push(Some(textures.len()));
        textures.push(Value::Object(row));
    }
    builder.array("textures", textures);

    let mut materials = Vec::with_capacity(scene.materials.len());
    for (index, material) in scene.materials.iter().enumerate() {
        builder.ctx.check_cancelled()?;
        materials.push(Value::Object(material::write(
            builder,
            &texture_ids,
            index,
            material,
        )?));
    }
    builder.array("materials", materials);
    builder.image_ids = image_ids
        .into_iter()
        .map(|image| image.map(|(id, _)| id))
        .collect();
    Ok(())
}

fn write_image(
    builder: &mut Builder<'_, '_>,
    index: usize,
    image: &Image,
    storage: GltfImageStorage,
) -> Result<Option<(JsonObject, ImageFormat)>, ExportError> {
    let location = format!("image {index}");
    let ImageData::Encoded {
        bytes, media_type, ..
    } = &image.data
    else {
        let detail = match image.data {
            ImageData::External { .. } => "has no owned encoded payload",
            ImageData::Pixels { .. } => "contains decoded pixels without a glTF image encoding",
            ImageData::Encoded { .. } => unreachable!(),
            _ => "uses an unsupported image representation",
        };
        builder
            .ctx
            .warn_loss("gltf.image", format!("{location} {detail}"))?;
        return Ok(None);
    };
    let Some(format) = image_format(bytes) else {
        builder.ctx.warn_loss(
            "gltf.image",
            format!("{location} does not have a supported PNG, JPEG, WebP, or Basis KTX2 payload"),
        )?;
        return Ok(None);
    };
    let mime = format.media_type;
    if let Some(declared) = media_type.as_deref()
        && !declared.eq_ignore_ascii_case(mime)
        && !declared.eq_ignore_ascii_case("application/octet-stream")
        && !(mime == "image/jpeg" && declared.eq_ignore_ascii_case("image/jpg"))
    {
        builder.ctx.warn_loss(
            "gltf.image_mime",
            format!("{location} declares {declared:?}, but its encoded bytes are {mime}"),
        )?;
    }
    let mut row = appearance_object(
        builder.ctx,
        image.name.as_deref(),
        &image.metadata,
        &location,
        |_| false,
    )?;
    if storage == GltfImageStorage::SeparateFiles {
        let stem = format!("{}_image_{index}", builder.ctx.sidecar_stem());
        let name = builder.ctx.reserve_sidecar_name(&stem, format.extension);
        builder.ctx.write_sidecar(&name, bytes)?;
        row.insert("uri".into(), Value::String(name));
    } else {
        row.insert("bufferView".into(), json!(builder.view(bytes, None)?));
        row.insert("mimeType".into(), json!(mime));
    }
    if let Some(name) = format.texture_extension {
        builder.extend(name);
    }
    Ok(Some((row, format)))
}

#[derive(Clone, Copy)]
struct ImageFormat {
    media_type: &'static str,
    extension: &'static str,
    texture_extension: Option<&'static str>,
}

fn image_format(bytes: &[u8]) -> Option<ImageFormat> {
    let (media_type, extension, texture_extension) =
        if let Some((media_type, extension)) = png_or_jpeg(bytes) {
            (media_type, extension, None)
        } else if webp_header(bytes).is_some() {
            ("image/webp", "webp", Some("EXT_texture_webp"))
        } else if basis_ktx2_header(bytes).is_some() {
            ("image/ktx2", "ktx2", Some("KHR_texture_basisu"))
        } else {
            return None;
        };
    Some(ImageFormat {
        media_type,
        extension,
        texture_extension,
    })
}

fn png_or_jpeg(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    // Some exporters include up to three zero alignment bytes after the image payload.
    let padding = bytes
        .iter()
        .rev()
        .take(3)
        .take_while(|&&byte| byte == 0)
        .count();
    let bytes = &bytes[..bytes.len() - padding];
    if png_header(bytes).is_some() {
        Some(("image/png", "png"))
    } else if jpeg_header(bytes).is_some() {
        Some(("image/jpeg", "jpg"))
    } else {
        None
    }
}

// Keep these container checks aligned with baozi-format-gltf's texture extension reader.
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

// Inspect image containers without decoding their pixel data.
fn png_header(bytes: &[u8]) -> Option<()> {
    let png = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR")?;
    if png.get(..4)? == [0; 4] || png.get(4..8)? == [0; 4] {
        return None;
    }
    let mut chunks = png
        .get(17..)? // Remainder after IHDR fields and CRC.
        .strip_suffix(b"\x00\x00\x00\x00IEND\xae\x42\x60\x82")?;
    while let Some(header) = chunks.get(..8) {
        let length = u32::from_be_bytes(header[..4].try_into().ok()?) as usize;
        chunks = chunks.get(length.checked_add(12)?..)?;
        if length > 0 && &header[4..] == b"IDAT" {
            return Some(());
        }
    }
    None
}

fn jpeg_header(bytes: &[u8]) -> Option<()> {
    let mut segments = bytes.strip_prefix(b"\xff\xd8")?.strip_suffix(b"\xff\xd9")?;
    let mut frame_components = None;
    while let Some(marker) = segments.strip_prefix(b"\xff") {
        let marker = &marker[marker.iter().position(|&byte| byte != 0xff)?..];
        let (&kind, data) = marker.split_first()?;
        let length = usize::from(u16::from_be_bytes(data.get(..2)?.try_into().ok()?));
        let segment = data.get(2..length)?;
        segments = &data[length..];
        match kind {
            0xc0..=0xc2 => {
                let [8, h0, h1, w0, w1, components, ..] = *segment else {
                    return None;
                };
                if !matches!(components, 1 | 3)
                    || [h0, h1] == [0; 2]
                    || [w0, w1] == [0; 2]
                    || length != 8 + usize::from(components) * 3
                {
                    return None;
                }
                frame_components = Some(components);
            }
            0xda => {
                let frame_components = frame_components?;
                let &components = segment.first()?;
                // The first scan begins with an entropy byte, with 0xff byte-stuffed.
                return (components > 0
                    && components <= frame_components
                    && length == 6 + usize::from(components) * 2
                    && matches!(segments, [0x00..=0xfe, ..] | [0xff, 0x00, ..]))
                .then_some(());
            }
            // Tables, restart interval, application data, and comments may precede the scan.
            0xc4 | 0xcc | 0xdb | 0xdd | 0xe0..=0xef | 0xfe => {}
            _ => return None,
        }
    }
    None
}

fn write_sampler(
    ctx: &mut ExportContext<'_>,
    index: usize,
    sampler: &Sampler,
) -> Result<JsonObject, ExportError> {
    use MipmapFilter::{Linear, Nearest, None};
    use TexelFilter::{Linear as LinearTexel, Nearest as NearestTexel};

    let location = format!("sampler {index}");
    let mut row = appearance_object(
        ctx,
        sampler.name.as_deref(),
        &sampler.metadata,
        &location,
        |_| false,
    )?;
    let min = match (sampler.minification, sampler.mipmap) {
        (NearestTexel, None) => 9728,
        (LinearTexel, None) => 9729,
        (NearestTexel, Nearest) => 9984,
        (LinearTexel, Nearest) => 9985,
        (NearestTexel, Linear) => 9986,
        (LinearTexel, Linear) => 9987,
        (minification, mipmap) => {
            ctx.warn_loss(
                "gltf.sampler_filter",
                format!("{location} cannot express {minification:?} minification with {mipmap:?} mip filtering; using linear filtering with linear mipmaps"),
            )?;
            9987
        }
    };
    let mag = match sampler.magnification {
        NearestTexel => 9728,
        LinearTexel => 9729,
        magnification => {
            ctx.warn_loss(
                "gltf.sampler_filter",
                format!("{location} cannot express {magnification:?} magnification; using linear filtering"),
            )?;
            9729
        }
    };
    row.insert("minFilter".into(), json!(min));
    row.insert("magFilter".into(), json!(mag));
    for (field, address) in [("wrapS", sampler.address_u), ("wrapT", sampler.address_v)] {
        use TextureAddressMode::*;
        let wrap = match address {
            Repeat => 10497,
            MirroredRepeat => 33648,
            ClampToEdge => 33071,
            address => {
                ctx.warn_loss(
                    "gltf.sampler_address",
                    format!("{location} {field} cannot express {address:?}; using ClampToEdge"),
                )?;
                33071
            }
        };
        row.insert(field.into(), json!(wrap));
    }
    if sampler.address_w != TextureAddressMode::Repeat {
        ctx.warn_loss(
            "gltf.sampler_address",
            format!(
                "{location} has a non-default W address mode, which glTF samplers cannot store"
            ),
        )?;
    }
    Ok(row)
}

fn metadata_map<'a>(metadata: &'a MetadataMap, key: &str) -> &'a MetadataMap {
    static EMPTY: MetadataMap = MetadataMap::new();
    match metadata.get(key) {
        Some(MetadataValue::Map(value)) => value,
        _ => &EMPTY,
    }
}

fn appearance_object(
    ctx: &mut ExportContext<'_>,
    name: Option<&str>,
    metadata: &MetadataMap,
    location: &str,
    child: impl Fn(&str) -> bool,
) -> Result<JsonObject, ExportError> {
    for key in metadata.keys() {
        if !child(key) && extension_metadata_key(key) {
            warn_metadata_loss(ctx, "gltf.appearance_extension", location, key)?;
        }
    }
    object_with_metadata(ctx, name, metadata, |key| {
        !child(key) && !extension_metadata_key(key)
    })
}

fn appearance_host_object<'scene>(
    builder: &mut Builder<'scene, '_>,
    target: Target,
    name: Option<&str>,
    metadata: &'scene MetadataMap,
    location: &str,
    child: impl Fn(&str) -> bool,
) -> Result<JsonObject, ExportError> {
    for (key, value) in metadata {
        if !child(key) && extension_metadata_key(key) {
            builder.extension_metadata(
                Some(target),
                key,
                value,
                "gltf.appearance_extension",
                location,
            )?;
        }
    }
    object_with_metadata(builder.ctx, name, metadata, |key| {
        !child(key) && !extension_metadata_key(key)
    })
}
