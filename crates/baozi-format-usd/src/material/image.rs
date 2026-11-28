use baozi_core::TextureAddressMode;
use baozi_import::{ImportContext, ImportError};

#[derive(Clone, Copy)]
pub(super) struct ImageInfo {
    pub(super) media_type: Option<&'static str>,
    pub(super) grayscale: Option<bool>,
    pub(super) srgb: Option<bool>,
    // A known missing wrap opinion resolves to transparent black.
    pub(super) wrap: [Option<TextureAddressMode>; 2],
}

impl ImageInfo {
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
        srgb: if has_profile {
            None
        } else {
            grayscale.map(|gray| !gray && depth == 8)
        },
        wrap: [Some(TextureAddressMode::ClampToBorder); 2],
    })
}
