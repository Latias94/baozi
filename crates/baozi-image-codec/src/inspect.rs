//! Header-only inspection of image sources.

use baozi_core::ImageData;

use crate::raster;

const KTX2_MAGIC: &[u8] = b"\xabKTX 20\xbb\r\n\x1a\n";
const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";

/// An image container or the way unencoded image data is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ImageContainerFormat {
    /// Portable Network Graphics.
    Png,
    /// JPEG interchange data.
    Jpeg,
    /// WebP in a RIFF container.
    WebP,
    /// Truevision TGA.
    Tga,
    /// Windows or OS/2 bitmap.
    Bmp,
    /// DirectDraw Surface.
    Dds,
    /// Khronos Texture 2.
    Ktx2,
    /// Decoded pixels with an explicit layout.
    RawPixels,
    /// A URI with no in-memory payload.
    ExternalUri,
    /// Encoded data whose format could not be identified.
    Unknown,
}

impl ImageContainerFormat {
    /// Returns the stable lowercase identifier for this format.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpeg",
            Self::WebP => "webp",
            Self::Tga => "tga",
            Self::Bmp => "bmp",
            Self::Dds => "dds",
            Self::Ktx2 => "ktx2",
            Self::RawPixels => "raw_pixels",
            Self::ExternalUri => "external_uri",
            Self::Unknown => "unknown",
        }
    }
}

/// Image properties available from the source metadata and container header.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ImageMetadata {
    /// Identified container format or storage kind.
    pub format: ImageContainerFormat,
    /// Width in pixels when both image dimensions are available and nonzero.
    pub width: Option<u32>,
    /// Height in pixels when both image dimensions are available and nonzero.
    pub height: Option<u32>,
    /// Bytes held by the source, including raw pixels. Zero for URI-only images.
    pub encoded_bytes: usize,
    /// Size of a tightly packed RGBA8 image, when the dimensions and product are known.
    pub decoded_rgba_bytes_estimate: Option<u64>,
    /// Whether both dimensions are powers of two, when their values are known.
    pub is_power_of_two: Option<bool>,
    /// Whether the image is stored only as a URI reference.
    pub is_external_uri: bool,
    /// Whether the encoded payload or external reference was identified as KTX2.
    pub is_ktx2: bool,
    /// Original media type, when supplied by the source.
    pub media_type: Option<String>,
    /// Original source URI, when supplied by the source.
    pub uri: Option<String>,
}

/// Inspects the image header and source metadata without decoding pixel data or resolving URIs.
///
/// Dimensions can be available even if the pixel payload is incomplete. The only owned data
/// copied into the result are the source's media type and URI strings.
pub fn inspect_image_data(data: &ImageData) -> ImageMetadata {
    use ImageContainerFormat as Format;

    let (format, dimensions, encoded_bytes, media_type, uri) = match data {
        ImageData::Encoded {
            bytes,
            media_type,
            uri,
        } => {
            let format = encoded_format(bytes, media_type.as_deref(), uri.as_deref());
            (
                format,
                header_dimensions(format, bytes),
                bytes.len(),
                media_type.clone(),
                uri.clone(),
            )
        }
        ImageData::Pixels {
            width,
            height,
            bytes,
            ..
        } => (
            Format::RawPixels,
            Some((*width, *height)),
            bytes.len(),
            None,
            None,
        ),
        ImageData::External { uri, media_type } => (
            Format::ExternalUri,
            None,
            0,
            media_type.clone(),
            Some(uri.clone()),
        ),
        _ => (Format::Unknown, None, 0, None, None),
    };
    let dimensions = dimensions.filter(|&(width, height)| width > 0 && height > 0);
    let is_external_uri = format == Format::ExternalUri;
    let is_ktx2 = format == Format::Ktx2
        || (is_external_uri && ktx2_hint(media_type.as_deref(), uri.as_deref()));
    ImageMetadata {
        format,
        width: dimensions.map(|(width, _)| width),
        height: dimensions.map(|(_, height)| height),
        encoded_bytes,
        decoded_rgba_bytes_estimate: dimensions.and_then(|(width, height)| {
            u64::from(width)
                .checked_mul(u64::from(height))?
                .checked_mul(4)
        }),
        is_power_of_two: dimensions
            .map(|(width, height)| width.is_power_of_two() && height.is_power_of_two()),
        is_external_uri,
        is_ktx2,
        media_type,
        uri,
    }
}

/// Gives recognizable container signatures precedence over a possibly stale source URI.
pub(super) fn encoded_format(
    bytes: &[u8],
    media_type: Option<&str>,
    uri: Option<&str>,
) -> ImageContainerFormat {
    use ImageContainerFormat as Format;

    if bytes.starts_with(KTX2_MAGIC) {
        return Format::Ktx2;
    }
    let raster = raster::Format::detect(bytes, None, None);
    if raster.is_none() && ktx2_hint(media_type, uri) {
        return Format::Ktx2;
    }
    match raster.or_else(|| raster::Format::detect(bytes, media_type, uri)) {
        Some(raster::Format::Png) => Format::Png,
        Some(raster::Format::Jpeg) => Format::Jpeg,
        Some(raster::Format::WebP) => Format::WebP,
        Some(raster::Format::Tga) => Format::Tga,
        Some(raster::Format::Bmp) => Format::Bmp,
        Some(raster::Format::Dds) => Format::Dds,
        None => Format::Unknown,
    }
}

pub(super) fn raster_source(data: &ImageData) -> Option<(raster::Format, usize)> {
    let ImageData::Encoded {
        bytes,
        media_type,
        uri,
    } = data
    else {
        return None;
    };
    let format = raster::Format::detect(bytes, media_type.as_deref(), uri.as_deref())?;
    Some((format, bytes.len()))
}

fn ktx2_hint(media_type: Option<&str>, uri: Option<&str>) -> bool {
    media_type
        .and_then(|media| media.split(';').next())
        .is_some_and(|media| media.trim().eq_ignore_ascii_case("image/ktx2"))
        || uri
            .filter(|uri| {
                !uri.get(..5)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("data:"))
            })
            .and_then(|uri| uri.split(['?', '#']).next())
            .and_then(|path| path.rsplit_once('.'))
            .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("ktx2"))
}

fn header_dimensions(format: ImageContainerFormat, bytes: &[u8]) -> Option<(u32, u32)> {
    use ImageContainerFormat as Format;

    match format {
        Format::Ktx2 => Some((
            u32::from_le_bytes(field(bytes, 20)?),
            u32::from_le_bytes(field(bytes, 24)?),
        )),
        Format::Png if bytes.starts_with(PNG_MAGIC) && bytes.get(12..16) == Some(b"IHDR") => {
            Some((
                u32::from_be_bytes(field(bytes, 16)?),
                u32::from_be_bytes(field(bytes, 20)?),
            ))
        }
        Format::Jpeg => jpeg_dimensions(bytes),
        Format::WebP => webp_dimensions(bytes),
        Format::Bmp => bmp_dimensions(bytes),
        Format::Dds if bytes.starts_with(b"DDS ") => Some((
            u32::from_le_bytes(field(bytes, 16)?),
            u32::from_le_bytes(field(bytes, 12)?),
        )),
        Format::Tga if bytes.len() >= 18 => Some((le_u16(bytes, 12)?, le_u16(bytes, 14)?)),
        _ => None,
    }
}

fn jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut segments = bytes.strip_prefix(b"\xff\xd8")?;
    while let Some(marker) = segments.strip_prefix(&[0xff]) {
        let start = marker.iter().position(|&byte| byte != 0xff)?;
        let (&marker, body) = marker[start..].split_first()?;
        match marker {
            0x00 | 0xd8 | 0xd9 | 0xda => break,
            0x01 | 0xd0..=0xd7 => segments = body,
            _ => {
                let length = usize::from(u16::from_be_bytes(field(body, 0)?));
                let payload = body.get(2..length)?;
                if matches!(marker, 0xc0..=0xc2) {
                    let height = u16::from_be_bytes(field(payload, 1)?);
                    let width = u16::from_be_bytes(field(payload, 3)?);
                    return Some((width.into(), height.into()));
                }
                segments = &body[length..];
            }
        }
    }
    None
}

fn webp_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if !bytes.starts_with(b"RIFF") || bytes.get(8..12) != Some(b"WEBP") {
        return None;
    }
    match bytes.get(12..16)? {
        b"VP8X" => {
            let [w0, w1, w2, h0, h1, h2] = field(bytes, 24)?;
            Some((
                u32::from_le_bytes([w0, w1, w2, 0]) + 1,
                u32::from_le_bytes([h0, h1, h2, 0]) + 1,
            ))
        }
        b"VP8L" if bytes.get(20) == Some(&0x2f) => {
            let header = u32::from_le_bytes(field(bytes, 21)?);
            (header >> 29 == 0).then_some(((header & 0x3fff) + 1, ((header >> 14) & 0x3fff) + 1))
        }
        b"VP8 " if bytes.get(23..26) == Some(b"\x9d\x01\x2a") && bytes[20] & 1 == 0 => {
            Some((le_u16(bytes, 26)? & 0x3fff, le_u16(bytes, 28)? & 0x3fff))
        }
        _ => None,
    }
}

fn bmp_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if !bytes.starts_with(b"BM") {
        return None;
    }
    match u32::from_le_bytes(field(bytes, 14)?) {
        12 => Some((le_u16(bytes, 18)?, le_u16(bytes, 20)?)),
        40.. => {
            let width = i32::from_le_bytes(field(bytes, 18)?);
            let height = i32::from_le_bytes(field(bytes, 22)?);
            Some((width.try_into().ok()?, height.unsigned_abs()))
        }
        _ => None,
    }
}

fn field<const N: usize>(bytes: &[u8], offset: usize) -> Option<[u8; N]> {
    bytes.get(offset..)?.first_chunk().copied()
}

fn le_u16(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u16::from_le_bytes(field(bytes, offset)?).into())
}
