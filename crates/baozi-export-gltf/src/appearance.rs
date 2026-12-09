mod binding;
mod material;
mod mtoon;
#[cfg(test)]
mod tests;

use baozi_core::{
    ColorInterpretation, Image, ImageData, MetadataMap, MetadataValue, MipmapFilter,
    NormalMapHandedness, Sampler, Scene, TexelFilter, TextureAddressMode, TextureRole,
};
use serde_json::{Map, Value, json};

use super::{
    Builder, GltfExtensionTarget as Target, GltfImageLayout, extension, extension_metadata_key,
    extensions::warn_metadata_loss, object_with_metadata,
};
use baozi_export::{ExportContext, ExportError};

type JsonObject = Map<String, Value>;

const CORE_FALLBACK_METADATA: &str = "gltf.texture.core_fallback";

pub(super) fn require_spec_gloss_without_fallback(
    builder: &mut Builder<'_, '_>,
) -> Result<(), ExportError> {
    use material::{PBR, SPEC_GLOSS};

    if !builder.used.contains(SPEC_GLOSS) {
        return Ok(());
    }
    let mut required = false;
    if let Some(materials) = builder
        .root
        .get_mut("materials")
        .and_then(Value::as_array_mut)
    {
        for material in materials {
            builder.ctx.check_cancelled()?;
            if material["extensions"].get(SPEC_GLOSS).is_none() {
                continue;
            }
            let row = material.as_object_mut().expect("material object");
            // A primitive that lacks a UV set can lose its only core texture fallback.
            let core = row.get(PBR).and_then(Value::as_object);
            required |= !core.is_some_and(|core| {
                core.keys().any(|field| {
                    matches!(
                        field.as_str(),
                        "baseColorFactor" | "metallicFactor" | "roughnessFactor"
                    ) || binding::is_slot_field(binding::Group::Pbr, field)
                })
            });
            if core.is_some_and(JsonObject::is_empty) {
                row.remove(PBR);
            }
        }
    }
    if required {
        builder.require(SPEC_GLOSS);
    }
    Ok(())
}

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
    storage: GltfImageLayout,
) -> Result<(), ExportError> {
    let resources = builder.resources;
    let mut images = Vec::new();
    let mut image_ids = Vec::with_capacity(scene.images.len());
    for (image, &index) in scene.images.iter().zip(&resources.images) {
        builder.ctx.check_cancelled()?;
        let row = match index {
            Some(index) => write_image(builder, index, image, storage)?,
            None => None,
        };
        image_ids.push(row.map(|(row, format)| {
            let index = images.len();
            images.push(Value::Object(row));
            (index, format)
        }));
    }
    builder.array("images", images);

    let mut samplers = Vec::with_capacity(scene.samplers.len());
    for (sampler, &index) in scene.samplers.iter().zip(&resources.samplers) {
        builder.ctx.check_cancelled()?;
        if let Some(index) = index {
            samplers.push(Value::Object(write_sampler(builder.ctx, index, sampler)?));
        }
    }
    builder.array("samplers", samplers);

    let mut textures = Vec::new();
    let mut texture_ids = vec![None; scene.textures.len()];
    for (index, texture) in scene.textures.iter().enumerate() {
        builder.ctx.check_cancelled()?;
        if !resources.textures[index] {
            continue;
        }
        let core_fallback = texture.metadata.get(CORE_FALLBACK_METADATA);
        if let Some(MetadataValue::Uint(source)) = core_fallback {
            builder.ctx.warn_loss(
                "gltf.texture_fallback",
                format!("texture {index} cannot restore its authored core fallback image {source}"),
            )?;
        }
        let Some((source, format)) = image_ids[texture.image.index()] else {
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
            let sampler = resources.samplers[sampler.index()].expect("retained texture sampler");
            row.insert("sampler".into(), json!(sampler));
        }
        texture_ids[index] = Some(TextureSource {
            index: textures.len(),
            basis_dfd: format.basis_dfd,
        });
        textures.push(Value::Object(row));
    }
    builder.array("textures", textures);

    let mut materials = Vec::with_capacity(scene.materials.len());
    for (material, &index) in scene.materials.iter().zip(&resources.materials) {
        builder.ctx.check_cancelled()?;
        if let Some(index) = index {
            materials.push(Value::Object(material::write(
                builder,
                &texture_ids,
                index,
                material,
            )?));
        }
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
    storage: GltfImageLayout,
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
        |key| key == super::xmp::EXTENSION,
    )?;
    builder.attach_xmp(&mut row, &image.metadata, &location)?;
    let convention = match image.normal_handedness {
        NormalMapHandedness::OpenGl => Some("opengl"),
        NormalMapHandedness::DirectX => Some("directx"),
        _ => None,
    };
    if let Some(convention) = convention {
        super::object_extras(&mut row).insert("baoziNormalMapHandedness".into(), json!(convention));
    }
    if storage == GltfImageLayout::SeparateFiles {
        let stem = format!("{}_image_{index}", builder.ctx.sidecar_stem());
        let name = builder.ctx.reserve_sidecar_name(&stem, format.extension);
        builder.ctx.stage_shared_sidecar(&name, bytes.clone())?;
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
    basis_dfd: Option<(u8, u8)>,
}

#[derive(Clone, Copy)]
struct TextureSource {
    index: usize,
    basis_dfd: Option<(u8, u8)>,
}

impl TextureSource {
    fn binding_index(
        self,
        ctx: &mut ExportContext<'_>,
        color: ColorInterpretation,
        location: &str,
    ) -> Result<Option<usize>, ExportError> {
        if let Some((primaries, transfer)) = self.basis_dfd
            && !matches!(
                (primaries, transfer, color),
                (DFD_BT709, DFD_SRGB, ColorInterpretation::SrgbColor)
                    | (
                        DFD_UNSPECIFIED,
                        DFD_LINEAR,
                        ColorInterpretation::LinearColor | ColorInterpretation::Data
                    )
            )
        {
            ctx.warn_loss(
                "gltf.texture_transfer",
                format!(
                    "{location} uses Basis KTX2 DFD transfer function {transfer} and color primaries {primaries}, which disagree with {color:?}"
                ),
            )?;
            return Ok(None);
        }
        Ok(Some(self.index))
    }
}

fn image_format(bytes: &[u8]) -> Option<ImageFormat> {
    let (media_type, extension, texture_extension, basis_dfd) =
        if let Some((media_type, extension)) = png_or_jpeg(bytes) {
            (media_type, extension, None, None)
        } else if webp_header(bytes).is_some() {
            ("image/webp", "webp", Some("EXT_texture_webp"), None)
        } else {
            (
                "image/ktx2",
                "ktx2",
                Some("KHR_texture_basisu"),
                Some(basis_ktx2_header(bytes)?),
            )
        };
    Some(ImageFormat {
        media_type,
        extension,
        texture_extension,
        basis_dfd,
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

const KTX2_MAGIC: &[u8; 12] = b"\xabKTX 20\xbb\r\n\x1a\n";
const DFD_UNSPECIFIED: u8 = 0;
const DFD_BT709: u8 = 1;
const DFD_LINEAR: u8 = 1;
const DFD_SRGB: u8 = 2;

// Keep these container checks aligned with baozi-format-gltf's texture extension reader.
fn basis_ktx2_header(bytes: &[u8]) -> Option<(u8, u8)> {
    const UNCOMPRESSED: u32 = 0;
    const BASIS_LZ: u32 = 1;
    const ZSTANDARD: u32 = 2;
    let header = bytes.get(..80)?;
    let width = little_u32(header, 20)?;
    let height = little_u32(header, 24)?;
    if !header.starts_with(KTX2_MAGIC)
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
    if levels == 0 || levels > width.max(height).ilog2() as usize + 1 {
        return None;
    }
    let scheme = little_u32(header, 44)?;
    let index_end = 80 + levels * 24;
    let level_index = bytes.get(80..index_end)?;

    let dfd_offset = usize::try_from(little_u32(header, 48)?).ok()?;
    let dfd_length = little_u32(header, 52)?;
    if dfd_offset != index_end || dfd_length < 44 || !dfd_length.is_multiple_of(4) {
        return None;
    }
    let mut end = dfd_offset.checked_add(usize::try_from(dfd_length).ok()?)?;
    let dfd = bytes.get(dfd_offset..end)?;
    let block_header = little_u32(dfd, 8)?;
    let block_length = (block_header >> 16) as usize;
    let sample_bytes = block_length.checked_sub(24)?;
    // Texel block dimensions are stored as dimensions minus one.
    if little_u32(dfd, 0)? != dfd_length
        || little_u32(dfd, 4)? != 0 // Khronos basic descriptor.
        || block_header & 0xffff != 2
        || block_length > dfd.len() - 4
        || !sample_bytes.is_multiple_of(16)
        || dfd[16..20] != [3, 3, 0, 0]
    {
        return None;
    }
    // Khronos DFD color models ETC1S and UASTC, with their schemes and sample counts.
    let samples = sample_bytes / 16;
    if !matches!(
        (dfd[12], scheme, samples),
        (163, BASIS_LZ, 1 | 2) | (166, UNCOMPRESSED | ZSTANDARD, 1)
    ) {
        return None;
    }

    let kvd_offset = usize::try_from(little_u32(header, 56)?).ok()?;
    let kvd_length = usize::try_from(little_u32(header, 60)?).ok()?;
    if kvd_length != 0 {
        if kvd_offset != end || kvd_length < 8 || !kvd_length.is_multiple_of(4) {
            return None;
        }
        end = kvd_offset.checked_add(kvd_length)?;
        bytes.get(..end)?;
    } else if kvd_offset != 0 {
        return None;
    }

    let sgd_offset = usize::try_from(little_u64(header, 64)?).ok()?;
    let sgd_length = usize::try_from(little_u64(header, 72)?).ok()?;
    let basis_images = if scheme == BASIS_LZ {
        if sgd_length == 0 {
            return None;
        }
        check_section_start(bytes, end, sgd_offset, 8)?;
        end = sgd_offset.checked_add(sgd_length)?;
        Some(basis_lz_images(bytes.get(sgd_offset..end)?, levels)?)
    } else {
        if sgd_offset != 0 || sgd_length != 0 {
            return None;
        }
        None
    };

    // Mip data is stored smallest first, in reverse level index order.
    let alignment = if scheme == UNCOMPRESSED { 16 } else { 1 };
    for (mip, level) in level_index.as_chunks::<24>().0.iter().enumerate().rev() {
        let offset = usize::try_from(little_u64(level, 0)?).ok()?;
        let length = little_u64(level, 8)?;
        let uncompressed = little_u64(level, 16)?;
        if length == 0 {
            return None;
        }
        check_section_start(bytes, end, offset, alignment)?;
        if let Some(images) = basis_images {
            if uncompressed != 0 {
                return None;
            }
            check_basis_lz_slices(&images[mip * 20..][..20], length, samples)?;
        } else {
            // UASTC uses a 16-byte block even for mip dimensions smaller than 4×4.
            let blocks = |dimension: u32| u64::from((dimension >> mip).max(1).div_ceil(4));
            let expected = blocks(width).checked_mul(blocks(height))?.checked_mul(16)?;
            if uncompressed != expected || (scheme == UNCOMPRESSED && length != uncompressed) {
                return None;
            }
        }
        end = offset.checked_add(usize::try_from(length).ok()?)?;
    }
    alignment_tail(bytes, end)?;
    Some((dfd[13], dfd[14]))
}

fn check_section_start(bytes: &[u8], end: usize, offset: usize, alignment: usize) -> Option<()> {
    if offset != end.checked_next_multiple_of(alignment)? {
        return None;
    }
    bytes
        .get(end..offset)?
        .iter()
        .all(|&byte| byte == 0)
        .then_some(())
}

fn basis_lz_images(sgd: &[u8], levels: usize) -> Option<&[u8]> {
    // For a 2D texture, each level contributes one 20-byte image descriptor.
    let images_end = 20 + levels * 20;
    let endpoints = u64::from(little_u32(sgd, 4)?);
    let selectors = u64::from(little_u32(sgd, 8)?);
    let tables = u64::from(little_u32(sgd, 12)?);
    let expected = images_end as u64 + endpoints + selectors + tables;
    if little_u32(sgd, 16)? != 0 || sgd.len() as u64 != expected {
        return None;
    }
    sgd.get(20..images_end)
}

fn check_basis_lz_slices(image: &[u8], level_length: u64, samples: usize) -> Option<()> {
    let rgb_offset = u64::from(little_u32(image, 4)?);
    let rgb_length = u64::from(little_u32(image, 8)?);
    let alpha_offset = u64::from(little_u32(image, 12)?);
    let alpha_length = u64::from(little_u32(image, 16)?);
    let alpha_valid = if samples == 2 {
        alpha_length != 0 && alpha_offset + alpha_length <= level_length
    } else {
        alpha_offset == 0 && alpha_length == 0
    };
    (rgb_length != 0 && rgb_offset + rgb_length <= level_length && alpha_valid).then_some(())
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
    let mut has_image = false;
    while !chunks.is_empty() {
        let (tag, payload) = webp_chunk(&mut chunks)?;
        if tag == b"ANMF" {
            let mut frame_chunks = payload.get(16..)?;
            let mut frame_has_image = false;
            while !frame_chunks.is_empty() {
                let (tag, payload) = webp_chunk(&mut frame_chunks)?;
                frame_has_image |= matches!(tag, b"VP8 " | b"VP8L") && !payload.is_empty();
            }
            if !frame_has_image {
                return None;
            }
            has_image = true;
        } else {
            has_image |= matches!(tag, b"VP8 " | b"VP8L") && !payload.is_empty();
        }
    }
    has_image.then_some(())
}

fn webp_chunk<'a>(chunks: &mut &'a [u8]) -> Option<(&'a [u8; 4], &'a [u8])> {
    let tag = chunks.first_chunk::<4>()?;
    let length = usize::try_from(little_u32(chunks, 4)?).ok()?;
    let data_end = 8usize.checked_add(length)?;
    let payload = chunks.get(8..data_end)?;
    let padding = length % 2;
    if padding != 0 && *chunks.get(data_end)? != 0 {
        return None;
    }
    *chunks = chunks.get(data_end.checked_add(padding)?..)?;
    Some((tag, payload))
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

fn little_u64(bytes: &[u8], offset: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        bytes.get(offset..offset + 8)?.try_into().ok()?,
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
