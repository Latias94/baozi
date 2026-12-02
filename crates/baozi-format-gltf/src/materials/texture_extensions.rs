use baozi_core::{ColorInterpretation, ImageData, MetadataMap, MetadataValue, Scene};
use baozi_import::util::alloc::try_reserve_exact;
use baozi_import::{AssetPath, ImportContext, ImportError, SourceLocation};
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::{
    extensions::ImportExtensions,
    schema::{BASISU, Document, RawImage, WEBP, item, texture_alternate_metadata},
};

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
        let modern = has_modern_source(raw);
        if let Some(source) = core {
            item(self.images, source, "image").map_err(|error| {
                let role = if modern { " core fallback" } else { "" };
                ImportError::invalid_data(format!("texture {texture}{role}: {error}"))
            })?;
        }
        let mut selected = None;
        // Resolve required sources first, preserving their priority within EXTENSIONS.
        let sources = EXTENSIONS.into_iter().zip(self.required);
        let required = sources.clone().filter(|&(_, required)| required);
        let optional = sources.filter(|&(_, required)| !required);
        for ((extension, format), required) in required.chain(optional) {
            let Some(payload) = raw
                .extensions
                .as_ref()
                .and_then(|extensions| extensions.get(extension))
            else {
                continue;
            };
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
                Err(error) if !required && (selected.is_some() || core.is_some()) => ctx.recover(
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

pub(super) fn preserve_alternates(
    raw: &RawTexture,
    used: ImageFormat,
    metadata: &mut MetadataMap,
    registry: &ImportExtensions,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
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
                let json = texture_alternate_metadata(payload, registry, ctx)?;
                metadata.insert(name.into(), MetadataValue::String(json));
            }
        }
    }
    Ok(())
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
    paths: &[Option<AssetPath>],
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    if scene.textures.is_empty() {
        return Ok(());
    }
    let mut uses = Vec::new();
    try_reserve_exact(&mut uses, scene.images.len(), "glTF image uses")?;
    uses.resize(scene.images.len(), ImageUses::default());
    let mut checks = checks.into_iter().peekable();
    for (texture, row) in scene.textures.iter().enumerate() {
        ctx.check_cancelled()?;
        let uses = &mut uses[row.image.index()];
        match checks.next_if(|(index, _)| *index == texture) {
            None => uses.core = true,
            Some((_, ImageFormat::CoreFallback)) => uses.fallback = true,
            Some((_, ImageFormat::Basisu)) => uses.basisu = true,
            Some((_, ImageFormat::Webp)) => uses.webp = true,
        }
    }
    for (image, ((row, uses), path)) in scene
        .images
        .iter_mut()
        .zip(&mut uses)
        .zip(paths)
        .enumerate()
    {
        ctx.check_cancelled()?;
        uses.validate(image, &mut row.data, path.as_ref(), ctx)?;
    }
    if uses.iter().any(|uses| uses.basis_dfd.is_some()) {
        validate_binding_encodings(scene, &uses, paths, ctx)?;
    }
    Ok(())
}

fn validate_binding_encodings(
    scene: &mut Scene,
    uses: &[ImageUses],
    paths: &[Option<AssetPath>],
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    for (index, material) in scene.materials.iter_mut().enumerate() {
        ctx.check_cancelled()?;
        let mut kept = 0;
        for read in 0..material.bindings.len() {
            let binding = material.bindings[read];
            let image = scene.textures[binding.texture.index()].image.index();
            let color = binding.color_interpretation;
            if let Some((primaries, transfer)) = uses[image].basis_dfd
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
                ctx.recover(
                    "gltf-texture-transfer",
                    format!(
                        "material {index} {:?} binding uses Basis KTX2 DFD transfer function {transfer} and color primaries {primaries}, which disagree with {color:?}",
                        binding.role
                    ),
                    paths[image].clone().map(SourceLocation::new),
                )?;
                continue;
            }
            material.bindings[kept] = binding;
            kept += 1;
        }
        material.bindings.truncate(kept);
    }
    Ok(())
}

#[derive(Clone, Copy, Default)]
struct ImageUses {
    core: bool,
    fallback: bool,
    basisu: bool,
    webp: bool,
    basis_dfd: Option<(u8, u8)>,
}

impl ImageUses {
    fn validate(
        &mut self,
        image: usize,
        data: &mut ImageData,
        path: Option<&AssetPath>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let (media_type, bytes) = match data {
            ImageData::Encoded {
                bytes, media_type, ..
            } => (media_type, Some(&**bytes)),
            ImageData::External { media_type, .. } => (media_type, None),
            _ => return Ok(()),
        };
        let location = || path.cloned().map(SourceLocation::new);
        // Every use observes the MIME from the resource loader before any repair.
        if self.core
            && (media_type.as_deref().is_some_and(|mime| {
                mime.eq_ignore_ascii_case("image/ktx2") || mime.eq_ignore_ascii_case("image/webp")
            }) || bytes
                .is_some_and(|bytes| bytes.starts_with(KTX2_MAGIC) || has_webp_magic(bytes)))
        {
            ctx.recover(
                "gltf-image-mime",
                format!("texture image {image} requires its glTF texture extension"),
                location(),
            )?;
        }
        let Some(bytes) = bytes else {
            if media_type.is_none() {
                *media_type = match (self.basisu, self.webp) {
                    (true, false) => Some("image/ktx2".into()),
                    (false, true) => Some("image/webp".into()),
                    _ => None,
                };
            }
            return Ok(());
        };

        let mut normalized = None;
        for (enabled, format) in [
            (self.fallback, ImageFormat::CoreFallback),
            (self.basisu, ImageFormat::Basisu),
            (self.webp, ImageFormat::Webp),
        ] {
            if !enabled {
                continue;
            }
            let (actual, header) = match format {
                ImageFormat::Basisu => {
                    self.basis_dfd = basis_ktx2_header(bytes);
                    (self.basis_dfd.and(Some("image/ktx2")), "Basis KTX2")
                }
                ImageFormat::Webp => (webp_header(bytes).and(Some("image/webp")), "WebP"),
                ImageFormat::CoreFallback => (core_image_mime(bytes), "PNG or JPEG"),
            };
            let Some(actual) = actual else {
                if let Some(path) = path {
                    ctx.mark_asset_failed(path);
                }
                ctx.recover(
                    "gltf-image-header",
                    format!("texture image {image} has an invalid {header} header"),
                    location(),
                )?;
                continue;
            };
            let mismatch = media_type
                .as_deref()
                .filter(|declared| !declared.eq_ignore_ascii_case(actual));
            if let Some(declared) = mismatch {
                ctx.recover(
                    "gltf-image-mime",
                    format!(
                        "texture image {image} declares {declared:?} but its header is {actual}"
                    ),
                    location(),
                )?;
            }
            if mismatch.is_some() || format != ImageFormat::CoreFallback {
                normalized = Some(actual);
            }
        }
        if let Some(actual) = normalized
            && media_type.as_deref() != Some(actual)
        {
            *media_type = Some(actual.into());
        }
        Ok(())
    }
}

fn core_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else {
        None
    }
}

const KTX2_MAGIC: &[u8; 12] = b"\xabKTX 20\xbb\r\n\x1a\n";
const DFD_UNSPECIFIED: u8 = 0;
const DFD_BT709: u8 = 1;
const DFD_LINEAR: u8 = 1;
const DFD_SRGB: u8 = 2;

// Keep these container checks aligned with baozi-export's glTF writer.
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

fn has_webp_magic(bytes: &[u8]) -> bool {
    bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP")
}

fn webp_header(bytes: &[u8]) -> Option<()> {
    if !has_webp_magic(bytes) {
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
