use baozi_core::SharedBytes;
use baozi_core::TextureAddressMode;
use baozi_import::{
    AssetPath, DecodeBudget, ImageLoadPolicy, ImportContext, ImportError,
    util::uri::{data_uri_byte_len, decode_data_uri, split_data_uri},
};

use crate::{Files, copy_text};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Access {
    Load,
    Inline,
    Reference,
}

impl Access {
    pub(super) fn for_reference(reference: &str, ctx: &ImportContext<'_>) -> Self {
        if ctx.image_load_policy() != ImageLoadPolicy::ExternalRefOnly {
            Self::Load
        } else if reference
            .split_once(':')
            .is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case("data"))
        {
            Self::Inline
        } else {
            Self::Reference
        }
    }

    pub(super) fn path(
        self,
        reference: &str,
        files: &Files<'_>,
        ctx: &ImportContext<'_>,
    ) -> Result<AssetPath, ImportError> {
        match self {
            Self::Load => files.resolve(reference, ctx),
            Self::Inline => Ok(AssetPath::new(reference)?),
            Self::Reference if files.in_package() => files.resolve(reference, ctx),
            Self::Reference => {
                if reference.chars().any(char::is_control) {
                    return Err(crate::invalid("control character in texture reference"));
                }
                if files.origin.is_uri() {
                    if let Ok(path) = AssetPath::new(reference)
                        && path.is_uri()
                    {
                        return Ok(path);
                    }
                    return Ok(files.origin.resolve_uri_relative(reference)?);
                }
                Ok(files.origin.resolve_from_file(reference)?)
            }
        }
    }
}

pub(super) fn reference_uri(
    path: &AssetPath,
    files: &Files<'_>,
    ctx: &ImportContext<'_>,
) -> Result<String, ImportError> {
    if !files.in_package() {
        return copy_text(path.as_str(), ctx);
    }
    let package = ctx.source_path().as_str();
    let length = package.len() + path.as_str().len() + 2;
    let charge = ctx.reserve_bytes("OpenUSD package image identifier", length as u64)?;
    let mut uri = String::new();
    uri.try_reserve_exact(length)
        .map_err(|_| ImportError::allocation("OpenUSD package image identifier", length))?;
    uri.push_str(package);
    uri.push('[');
    uri.push_str(path.as_str());
    uri.push(']');
    charge.commit();
    Ok(uri)
}

pub(super) fn read_inline(
    reference: &str,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<SharedBytes, ImportError> {
    let data = split_data_uri(reference)?;
    let size = data_uri_byte_len(&data)?;
    budget.check_image_bytes(size)?;
    let charge = ctx.reserve_bytes("OpenUSD inline image", size)?;
    let decoded = decode_data_uri(&data, size, ctx.mode())?;
    ctx.check_cancelled()?;
    let bytes = decoded.into();
    charge.commit();
    Ok(bytes)
}

#[derive(Clone, Copy)]
pub(super) struct ImageInfo {
    pub(super) media_type: Option<&'static str>,
    pub(super) grayscale: Option<bool>,
    pub(super) grayscale_alpha: bool,
    pub(super) srgb: Option<bool>,
    // A known missing wrap opinion resolves to transparent black.
    pub(super) wrap: [Option<TextureAddressMode>; 2],
}

impl ImageInfo {
    pub(super) fn reference(path: &AssetPath) -> Self {
        let extension = if path.is_uri() {
            path.extension()
        } else {
            path.as_str()
                .split(['?', '#'])
                .next()
                .and_then(|value| value.rsplit('/').next())
                .and_then(|name| name.rsplit_once('.'))
                .map(|(_, extension)| extension)
        };
        let media_type = extension.and_then(|extension| {
            [
                (&["png"][..], "image/png"),
                (&["jpg", "jpeg", "jpe"], "image/jpeg"),
                (&["exr"], "image/x-exr"),
                (&["avif"], "image/avif"),
                (&["heic", "heif"], "image/heic"),
                (&["webp"], "image/webp"),
            ]
            .into_iter()
            .find(|(extensions, _)| {
                extensions
                    .iter()
                    .any(|candidate| candidate.eq_ignore_ascii_case(extension))
            })
            .map(|(_, media_type)| media_type)
        });
        Self {
            media_type,
            grayscale: None,
            grayscale_alpha: false,
            srgb: None,
            wrap: [None; 2],
        }
    }

    pub(super) fn read(bytes: &[u8], ctx: &ImportContext<'_>) -> Result<Self, ImportError> {
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            png(bytes, ctx)
        } else if bytes.starts_with(b"\xff\xd8") {
            jpeg(bytes, ctx)
        } else {
            let media_type = if bytes.starts_with(b"\x76\x2f\x31\x01") {
                Some("image/x-exr")
            } else if bytes.get(4..8) == Some(b"ftyp") {
                match bytes.get(8..12) {
                    Some(b"avif" | b"avis") => Some("image/avif"),
                    Some(b"heic" | b"heix" | b"hevc" | b"hevx") => Some("image/heic"),
                    _ => None,
                }
            } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
                Some("image/webp")
            } else {
                None
            };
            Ok(Self {
                media_type,
                grayscale: None,
                grayscale_alpha: false,
                srgb: None,
                wrap: [None; 2],
            })
        }
    }
}

pub(super) fn address(value: &str) -> Option<TextureAddressMode> {
    Some(match value {
        "black" => TextureAddressMode::ClampToBorder,
        "clamp" => TextureAddressMode::ClampToEdge,
        "repeat" => TextureAddressMode::Repeat,
        "mirror" => TextureAddressMode::MirroredRepeat,
        _ => return None,
    })
}

fn png(bytes: &[u8], ctx: &ImportContext<'_>) -> Result<ImageInfo, ImportError> {
    let mut chunks = &bytes[8..];
    let invalid = || ImportError::invalid_data("OpenUSD image has an invalid PNG header");
    let [depth, encoding, 0, 0, 0 | 1] = *chunks.get(16..21).ok_or_else(invalid)? else {
        return Err(invalid());
    };
    let valid_depth = match encoding {
        0 => matches!(depth, 1 | 2 | 4 | 8 | 16),
        3 => matches!(depth, 1 | 2 | 4 | 8),
        2 | 4 | 6 => matches!(depth, 8 | 16),
        _ => false,
    };
    if &chunks[..8] != b"\0\0\0\x0dIHDR"
        || chunks[8..12] == [0; 4]
        || chunks[12..16] == [0; 4]
        || !valid_depth
    {
        return Err(invalid());
    }
    let grayscale = matches!(encoding, 0 | 4);
    let decoded_as_byte = depth <= 8;
    let mut wrap = [Some(TextureAddressMode::ClampToBorder); 2];
    let mut explicit_srgb = false;
    let mut gamma = None;
    let mut unhandled_profile = false;
    loop {
        ctx.check_cancelled()?;
        let header: &[u8; 8] = chunks.first_chunk().ok_or_else(invalid)?;
        let len = u32::from_be_bytes(header[..4].try_into().expect("four bytes")) as usize;
        let end = len.checked_add(12).ok_or_else(invalid)?;
        let chunk = chunks.get(..end).ok_or_else(invalid)?;
        let kind = &header[4..];
        match kind {
            b"IDAT" => break,
            b"IEND" => return Err(invalid()),
            b"sRGB" if len == 1 => explicit_srgb = true,
            b"gAMA" if len == 4 => {
                let value = u32::from_be_bytes(chunk[8..12].try_into().expect("four bytes"));
                gamma = Some(value);
            }
            b"iCCP" | b"cICP" => unhandled_profile = true,
            b"tEXt" | b"zTXt" | b"iTXt" => {
                let data = &chunk[8..end - 4];
                if let Some(axis) = [b"wrapS\0", b"wrapT\0"]
                    .iter()
                    .position(|name| data.starts_with(*name))
                {
                    wrap[axis] = if kind == b"tEXt" && data.len() <= 12 {
                        std::str::from_utf8(&data[6..]).ok().and_then(address)
                    } else {
                        None
                    };
                }
            }
            _ => {}
        }
        chunks = &chunks[end..];
    }
    // The Preview Surface auto rule uses metadata first, then the decoded channel layout.
    let srgb = if explicit_srgb {
        Some(true)
    } else if unhandled_profile {
        None
    } else {
        match gamma {
            Some(value) if value.abs_diff(45455) < 10000 => Some(true),
            Some(value) if value.abs_diff(100000) < 10000 => Some(false),
            Some(_) => None,
            None => Some(!grayscale && decoded_as_byte),
        }
    };
    Ok(ImageInfo {
        media_type: Some("image/png"),
        grayscale: Some(grayscale),
        grayscale_alpha: encoding == 4,
        srgb,
        wrap,
    })
}

fn jpeg(mut bytes: &[u8], ctx: &ImportContext<'_>) -> Result<ImageInfo, ImportError> {
    let invalid = || ImportError::invalid_data("OpenUSD image has an invalid JPEG header");
    bytes = &bytes[2..];
    let mut has_profile = false;
    let mut layout = None;
    loop {
        ctx.check_cancelled()?;
        bytes = bytes.strip_prefix(b"\xff").ok_or_else(invalid)?;
        while let Some(remaining) = bytes.strip_prefix(b"\xff") {
            bytes = remaining;
            ctx.check_cancelled()?;
        }
        let (&marker, remaining) = bytes.split_first().ok_or_else(invalid)?;
        if marker == 0xda {
            break;
        }
        if marker == 0x01 {
            bytes = remaining;
            continue;
        }
        let size = u16::from_be_bytes(*remaining.first_chunk().ok_or_else(invalid)?) as usize;
        let data = remaining.get(2..size).ok_or_else(invalid)?;
        if matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
            layout = Some((
                *data.first().ok_or_else(invalid)?,
                *data.get(5).ok_or_else(invalid)?,
            ));
        } else if marker == 0xe2 && data.starts_with(b"ICC_PROFILE\0") {
            has_profile = true;
        }
        bytes = &remaining[size..];
    }
    let (depth, components) = layout.ok_or_else(invalid)?;
    let grayscale = match components {
        1 => Some(true),
        3 => Some(false),
        _ => None,
    };
    Ok(ImageInfo {
        media_type: Some("image/jpeg"),
        grayscale,
        grayscale_alpha: false,
        srgb: if has_profile {
            None
        } else {
            grayscale.map(|gray| !gray && depth == 8)
        },
        wrap: [Some(TextureAddressMode::ClampToBorder); 2],
    })
}
