mod binding;
mod material;
mod mtoon;
#[cfg(test)]
mod tests;

use baozi_core::{
    Image, ImageData, MetadataMap, MetadataValue, MipmapFilter, Sampler, Scene, TexelFilter,
    TextureAddressMode,
};
use serde_json::{Map, Value, json};

use super::{Builder, extension_metadata_key, object_with_metadata};
use crate::{ExportContext, ExportError};

type JsonObject = Map<String, Value>;

pub(super) fn write(builder: &mut Builder<'_, '_>, scene: &Scene) -> Result<(), ExportError> {
    let mut images = Vec::new();
    let mut image_ids = Vec::with_capacity(scene.images.len());
    for (index, image) in scene.images.iter().enumerate() {
        let row = write_image(builder, index, image)?;
        image_ids.push(row.map(|row| {
            let index = images.len();
            images.push(Value::Object(row));
            index
        }));
    }
    builder.array("images", images);

    let mut samplers = Vec::with_capacity(scene.samplers.len());
    for (index, sampler) in scene.samplers.iter().enumerate() {
        samplers.push(Value::Object(write_sampler(builder.ctx, index, sampler)?));
    }
    builder.array("samplers", samplers);

    let mut textures = Vec::new();
    let mut texture_ids = Vec::with_capacity(scene.textures.len());
    for (index, texture) in scene.textures.iter().enumerate() {
        let Some(source) = image_ids[texture.image.index()] else {
            texture_ids.push(None);
            continue;
        };
        let mut row = appearance_object(
            builder.ctx,
            texture.name.as_deref(),
            &texture.metadata,
            &format!("texture {index}"),
            |_| false,
        )?;
        row.insert("source".into(), json!(source));
        if let Some(sampler) = texture.sampler {
            row.insert("sampler".into(), json!(sampler.index()));
        }
        texture_ids.push(Some(textures.len()));
        textures.push(Value::Object(row));
    }
    builder.array("textures", textures);

    let mut materials = Vec::with_capacity(scene.materials.len());
    for (index, material) in scene.materials.iter().enumerate() {
        materials.push(Value::Object(material::write(
            builder,
            &texture_ids,
            index,
            material,
        )?));
    }
    builder.array("materials", materials);
    builder.image_ids = image_ids;
    Ok(())
}

fn write_image(
    builder: &mut Builder<'_, '_>,
    index: usize,
    image: &Image,
) -> Result<Option<JsonObject>, ExportError> {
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
    let Some(mime) = image_mime(bytes) else {
        builder.ctx.warn_loss(
            "gltf.image",
            format!("{location} does not have a supported PNG or JPEG payload"),
        )?;
        return Ok(None);
    };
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
    row.insert("bufferView".into(), json!(builder.view(bytes, None)?));
    row.insert("mimeType".into(), json!(mime));
    Ok(Some(row))
}

fn image_mime(bytes: &[u8]) -> Option<&'static str> {
    // Some exporters include up to three zero alignment bytes after the image payload.
    let padding = bytes
        .iter()
        .rev()
        .take(3)
        .take_while(|&&byte| byte == 0)
        .count();
    let bytes = &bytes[..bytes.len() - padding];
    if png_header(bytes).is_some() {
        Some("image/png")
    } else if jpeg_header(bytes).is_some() {
        Some("image/jpeg")
    } else {
        None
    }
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
            ctx.warn_loss(
                "gltf.appearance_extension",
                format!("{location} has unsupported extension metadata {key:?}"),
            )?;
        }
    }
    object_with_metadata(ctx, name, metadata, |key| {
        !child(key) && !extension_metadata_key(key)
    })
}
