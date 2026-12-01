use baozi_core::SharedBytes;
use std::collections::{HashMap, hash_map::Entry};

use baozi_core::{Image, ImageData, ImageId};

use baozi_export::{ExportContext, ExportError};

pub(super) struct Images<'scene> {
    assets: HashMap<ImageId, Option<Asset<'scene>>>,
    package: bool,
    pub(super) entries: Vec<(String, SharedBytes)>,
}

struct Asset<'scene> {
    bytes: &'scene SharedBytes,
    encoding: Encoding,
    path: Option<String>,
}

#[derive(Clone, Copy)]
pub(super) struct Encoding {
    extension: &'static str,
    media_type: &'static str,
    pub(super) gray: bool,
    pub(super) alpha: bool,
}

impl<'scene> Images<'scene> {
    pub(super) fn new(package: bool) -> Self {
        Self {
            assets: HashMap::new(),
            entries: Vec::new(),
            package,
        }
    }

    pub(super) fn inspect(
        &mut self,
        id: ImageId,
        image: &'scene Image,
        ctx: &mut ExportContext<'_>,
    ) -> Result<Option<Encoding>, ExportError> {
        let entry = match self.assets.entry(id) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(load(id, image, self.package, ctx)?),
        };
        Ok(entry.as_ref().map(|asset| asset.encoding))
    }

    pub(super) fn path(
        &mut self,
        id: ImageId,
        ctx: &mut ExportContext<'_>,
    ) -> Result<&str, ExportError> {
        let asset = self
            .assets
            .get_mut(&id)
            .and_then(Option::as_mut)
            .expect("image inspected before authoring a texture");
        if let Some(ref path) = asset.path {
            return Ok(path);
        }
        ctx.check_cancelled()?;
        let extension = asset.encoding.extension;
        let index = id.index();
        let path = if self.package {
            let name = format!("textures/image_{index}.{extension}");
            self.entries.push((name.clone(), asset.bytes.clone()));
            name
        } else {
            let stem = format!("{}_image_{index}", ctx.sidecar_stem());
            let name = ctx.reserve_sidecar_name(&stem, extension);
            ctx.stage_shared_sidecar(&name, asset.bytes.clone())?;
            name
        };
        Ok(asset.path.insert(path))
    }
}

fn load<'scene>(
    id: ImageId,
    image: &'scene Image,
    package: bool,
    ctx: &mut ExportContext<'_>,
) -> Result<Option<Asset<'scene>>, ExportError> {
    let index = id.index();
    let ImageData::Encoded {
        bytes, media_type, ..
    } = &image.data
    else {
        let detail = match &image.data {
            ImageData::External { .. } => "has no owned encoded payload",
            ImageData::Pixels { .. } => "contains decoded pixels without a PNG or JPEG encoding",
            _ => "uses an unsupported image representation",
        };
        ctx.warn_loss(
            "usd.texture_asset",
            format!("OpenUSD image {index} {detail}"),
        )?;
        return Ok(None);
    };
    let Some(encoding) = inspect_encoding(bytes, ctx)? else {
        ctx.warn_loss(
            "usd.texture_asset",
            format!("OpenUSD image {index} is not a supported encoded PNG or JPEG"),
        )?;
        return Ok(None);
    };
    if let Some(declared) = media_type.as_deref()
        && !declared.eq_ignore_ascii_case("application/octet-stream")
        && !declared.eq_ignore_ascii_case(encoding.media_type)
        && !(encoding.extension == "jpg" && declared.eq_ignore_ascii_case("image/jpg"))
    {
        ctx.warn_loss(
            "usd.texture_mime",
            format!(
                "OpenUSD image {index} declares {declared:?}, but its payload is {}",
                encoding.media_type
            ),
        )?;
    }
    if !image.metadata.is_empty() {
        ctx.warn_loss(
            "usd.texture_metadata",
            format!("OpenUSD image {index} has unsupported metadata"),
        )?;
    }
    if !package && !ctx.supports_sidecars() {
        ctx.warn_loss(
            "usd.texture_sidecar",
            format!("OpenUSD image {index} requires a companion-capable output or a USDZ package"),
        )?;
        return Ok(None);
    }
    Ok(Some(Asset {
        bytes,
        encoding,
        path: None,
    }))
}

fn inspect_encoding(
    bytes: &[u8],
    ctx: &ExportContext<'_>,
) -> Result<Option<Encoding>, ExportError> {
    let padding = bytes
        .iter()
        .rev()
        .take(3)
        .take_while(|&&byte| byte == 0)
        .count();
    let bytes = &bytes[..bytes.len() - padding];
    let encoding = if let Some(png) = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR") {
        png_header(png, ctx)?.map(|(gray, alpha)| Encoding {
            extension: "png",
            media_type: "image/png",
            gray,
            alpha,
        })
    } else if let Some(jpeg) = bytes.strip_prefix(b"\xff\xd8") {
        jpeg_header(jpeg, ctx)?.map(|gray| Encoding {
            extension: "jpg",
            media_type: "image/jpeg",
            gray,
            alpha: false,
        })
    } else {
        None
    };
    Ok(encoding)
}

fn png_header(bytes: &[u8], ctx: &ExportContext<'_>) -> Result<Option<(bool, bool)>, ExportError> {
    let Some(header) = bytes.first_chunk::<13>() else {
        return Ok(None);
    };
    let [dimensions @ .., depth, color, 0, 0, 0 | 1] = *header else {
        return Ok(None);
    };
    if dimensions[..4] == [0; 4] || dimensions[4..] == [0; 4] {
        return Ok(None);
    }
    let depth_ok = match color {
        0 => matches!(depth, 1 | 2 | 4 | 8 | 16),
        3 => matches!(depth, 1 | 2 | 4 | 8),
        2 | 4 | 6 => matches!(depth, 8 | 16),
        _ => false,
    };
    let Some(mut chunks) = bytes
        .get(17..)
        .and_then(|chunks| chunks.strip_suffix(b"\0\0\0\0IEND\xae\x42\x60\x82"))
        .filter(|_| depth_ok)
    else {
        return Ok(None);
    };
    let mut alpha = matches!(color, 4 | 6);
    while let Some(header) = chunks.first_chunk::<8>() {
        ctx.check_cancelled()?;
        let length = u32::from_be_bytes(*header.first_chunk().expect("four length bytes"));
        let Some(tail) = (length as usize)
            .checked_add(12)
            .and_then(|end| chunks.get(end..))
        else {
            return Ok(None);
        };
        match &header[4..] {
            b"tRNS" => alpha = true,
            b"IDAT" if length > 0 => return Ok(Some((matches!(color, 0 | 4), alpha))),
            _ => {}
        }
        chunks = tail;
    }
    Ok(None)
}

fn jpeg_header(bytes: &[u8], ctx: &ExportContext<'_>) -> Result<Option<bool>, ExportError> {
    let Some(mut segments) = bytes.strip_suffix(b"\xff\xd9") else {
        return Ok(None);
    };
    let mut frame_components = None;
    while let Some(mut marker) = segments.strip_prefix(b"\xff") {
        ctx.check_cancelled()?;
        while let Some(rest) = marker.strip_prefix(b"\xff") {
            ctx.check_cancelled()?;
            marker = rest;
        }
        let Some((&kind, data)) = marker.split_first() else {
            return Ok(None);
        };
        if kind == 0x01 {
            segments = data;
            continue;
        }
        let Some(length) = data
            .first_chunk()
            .map(|length| u16::from_be_bytes(*length) as usize)
        else {
            return Ok(None);
        };
        let Some(segment) = data.get(2..length) else {
            return Ok(None);
        };
        segments = &data[length..];
        match kind {
            0xc0..=0xc2 => {
                let [8, high_y, low_y, high_x, low_x, components @ (1 | 3), ..] = *segment else {
                    return Ok(None);
                };
                if [high_x, low_x] == [0; 2]
                    || [high_y, low_y] == [0; 2]
                    || length != 8 + usize::from(components) * 3
                {
                    return Ok(None);
                }
                frame_components = Some(components);
            }
            0xda => {
                let (Some(frame), Some(&components)) = (frame_components, segment.first()) else {
                    return Ok(None);
                };
                let scan = components > 0
                    && components <= frame
                    && length == 6 + usize::from(components) * 2
                    && matches!(segments, [0x00..=0xfe, ..] | [0xff, 0, ..]);
                return Ok(scan.then_some(frame == 1));
            }
            0xc4 | 0xcc | 0xdb | 0xdd | 0xe0..=0xef | 0xfe => {}
            _ => return Ok(None),
        }
    }
    Ok(None)
}
