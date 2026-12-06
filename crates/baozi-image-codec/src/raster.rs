use std::fmt;
use std::io::{Cursor, Read};

use baozi_postprocess::PostProcessError;
use image::codecs::{bmp::BmpDecoder, tga::TgaDecoder, webp::WebPDecoder};
use image::{ColorType, ExtendedColorType, ImageDecoder};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};

use crate::decode::DecodeContext;
use crate::{DecodeLimits, Dimensions, Rgba, pixels, zeroed};

mod jpeg;
mod webp;

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
const TGA_FOOTER: &[u8] = b"TRUEVISION-XFILE.\0";
const PNG_IEND: &[u8] = b"\0\0\0\0IEND\xae\x42\x60\x82";
const BMP_MEDIA_TYPES: &[&str] = &["image/bmp", "image/x-bmp", "image/x-ms-bmp"];

#[derive(Debug, Clone, Copy)]
pub(crate) enum Format {
    Png,
    Jpeg,
    WebP,
    Tga,
    Bmp,
    Dds,
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::WebP => "WebP",
            Self::Tga => "TGA",
            Self::Bmp => "BMP",
            Self::Dds => "DDS",
        })
    }
}

impl Format {
    pub(crate) fn detect(
        bytes: &[u8],
        media_type: Option<&str>,
        uri: Option<&str>,
    ) -> Option<Self> {
        if bytes.starts_with(PNG_SIGNATURE) {
            return Some(Self::Png);
        }
        if bytes.starts_with(b"\xff\xd8\xff") {
            return Some(Self::Jpeg);
        }
        if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
            return Some(Self::WebP);
        }
        let media = media_type.unwrap_or_default().split(';').next()?.trim();
        let bmp_media_allowed = media.is_empty()
            || media.eq_ignore_ascii_case("application/octet-stream")
            || BMP_MEDIA_TYPES
                .iter()
                .any(|kind| media.eq_ignore_ascii_case(kind));
        let bmp_magic = bytes.len() >= 14 && bytes.starts_with(b"BM");
        if bmp_magic && bmp_media_allowed {
            return Some(Self::Bmp);
        }
        if bytes.starts_with(b"DDS ") {
            return Some(Self::Dds);
        }
        if (0..=3).any(|padding| {
            bytes
                .strip_suffix(&[0; 3][..padding])
                .is_some_and(|payload| payload.ends_with(TGA_FOOTER))
        }) {
            return Some(Self::Tga);
        }
        // TGA 1.0 has no magic number. Only explicit hints may select it without a footer.
        let extension = uri
            .filter(|uri| {
                (bmp_media_allowed || !bytes.starts_with(b"BM"))
                    && uri
                        .get(..5)
                        .is_none_or(|prefix| !prefix.eq_ignore_ascii_case("data:"))
            })
            .and_then(|uri| uri.split(['?', '#']).next())
            .and_then(|path| path.rsplit_once('.').map(|(_, extension)| extension));
        let hint = |types: &[&str], extensions: &[&str]| {
            types.iter().any(|kind| media.eq_ignore_ascii_case(kind))
                || extension.is_some_and(|extension| {
                    extensions
                        .iter()
                        .any(|suffix| extension.eq_ignore_ascii_case(suffix))
                })
        };
        if hint(&["image/tga", "image/x-tga", "image/x-targa"], &["tga"]) {
            Some(Self::Tga)
        } else if hint(&["image/png"], &["png"]) {
            Some(Self::Png)
        } else if hint(&["image/jpeg", "image/jpg"], &["jpg", "jpeg"]) {
            Some(Self::Jpeg)
        } else if hint(&["image/webp"], &["webp"]) {
            Some(Self::WebP)
        } else if hint(BMP_MEDIA_TYPES, &["bmp"]) {
            Some(Self::Bmp)
        } else if hint(&["image/vnd-ms.dds", "image/x-dds", "image/dds"], &["dds"]) {
            Some(Self::Dds)
        } else {
            None
        }
    }

    fn matches_native_mime(self, media_type: Option<&str>) -> bool {
        media_type.is_none_or(|media_type| {
            media_type.eq_ignore_ascii_case("application/octet-stream")
                || match self {
                    Self::Png => media_type.eq_ignore_ascii_case("image/png"),
                    Self::Jpeg => {
                        media_type.eq_ignore_ascii_case("image/jpeg")
                            || media_type.eq_ignore_ascii_case("image/jpg")
                    }
                    _ => false,
                }
        })
    }

    fn invalid(self, detail: impl fmt::Display) -> PostProcessError {
        PostProcessError::invalid(format!("{self}: {detail}"))
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Passthrough {
    None,
    Native { maximum: u32 },
    Preserve { maximum: u32 },
}

impl Passthrough {
    pub(crate) fn maximum(self, format: Format, media_type: Option<&str>) -> Option<u32> {
        match self {
            Self::Native { maximum }
                if matches!(format, Format::Png | Format::Jpeg)
                    && format.matches_native_mime(media_type) =>
            {
                Some(maximum)
            }
            Self::Preserve { maximum } => Some(maximum),
            _ => None,
        }
    }

    pub(crate) fn allows_non_core_jpeg(self) -> bool {
        matches!(self, Self::Preserve { .. })
    }

    pub(crate) fn keeps_pixels(self, dimensions: Dimensions) -> bool {
        matches!(self, Self::Preserve { maximum } if dimensions.longest() <= maximum)
    }
}

pub(crate) fn decode(
    limits: DecodeLimits,
    request: DecodeContext<'_>,
    format: Format,
    bytes: &[u8],
    passthrough_maximum: Option<u32>,
    allow_non_core_jpeg: bool,
) -> Result<Option<Rgba<'static>>, PostProcessError> {
    let rgba = match format {
        Format::Png => return decode_png(limits, request, bytes, passthrough_maximum),
        Format::Jpeg => {
            return decode_jpeg(
                limits,
                request,
                bytes,
                passthrough_maximum,
                allow_non_core_jpeg,
            );
        }
        Format::WebP => {
            let Some(bytes) = webp::checked_payload(bytes, limits, request, passthrough_maximum)?
            else {
                return Ok(None);
            };
            let decoder =
                WebPDecoder::new(Cursor::new(bytes)).map_err(|error| format.invalid(error))?;
            decode_image(limits, request, format, decoder, Alpha::Preserve)?
        }
        Format::Bmp => {
            let decoder =
                BmpDecoder::new(Cursor::new(bytes)).map_err(|error| format.invalid(error))?;
            if can_preserve(limits, request, &decoder, passthrough_maximum)? {
                return Ok(None);
            }
            decode_image(limits, request, format, decoder, Alpha::Preserve)?
        }
        Format::Tga => return decode_tga(limits, request, bytes, passthrough_maximum),
        Format::Dds => return Err(format.invalid("expected raster image")),
    };
    Ok(Some(rgba))
}

fn can_preserve(
    limits: DecodeLimits,
    request: DecodeContext<'_>,
    decoder: &impl ImageDecoder,
    maximum: Option<u32>,
) -> Result<bool, PostProcessError> {
    let Some(maximum) = maximum else {
        return Ok(false);
    };
    let (width, height) = decoder.dimensions();
    let dimensions = request.dimensions(limits, width, height)?;
    Ok(dimensions.longest() <= maximum)
}

enum Alpha {
    Preserve,
    Only,
    Opaque,
}

fn decode_image(
    limits: DecodeLimits,
    request: DecodeContext<'_>,
    format: Format,
    decoder: impl ImageDecoder,
    alpha: Alpha,
) -> Result<Rgba<'static>, PostProcessError> {
    let (width, height) = decoder.dimensions();
    let dimensions = request.dimensions(limits, width, height)?;
    let color = decoder.color_type();
    let bpp = usize::from(color.bytes_per_pixel());
    limits.pixel_bytes(
        dimensions,
        if color == ColorType::Rgba8 {
            4
        } else {
            bpp + 4
        },
    )?;
    request.check_cancelled()?;
    let mut bytes = zeroed(dimensions.pixels * bpp)?;
    decoder
        .read_image(&mut bytes)
        .map_err(|error| format.invalid(error))?;
    request.check_cancelled()?;
    if matches!(alpha, Alpha::Opaque) && color == ColorType::Rgba8 {
        for row in bytes.chunks_exact_mut(width as usize * bpp) {
            request.check_cancelled()?;
            for pixel in row.as_chunks_mut::<4>().0 {
                pixel[3] = 255;
            }
        }
    }
    pixels::raster(
        request,
        dimensions,
        bytes,
        color,
        matches!(alpha, Alpha::Only),
        false,
    )
}

fn decode_png(
    limits: DecodeLimits,
    request: DecodeContext<'_>,
    bytes: &[u8],
    passthrough_maximum: Option<u32>,
) -> Result<Option<Rgba<'static>>, PostProcessError> {
    let decode_error = |error| match error {
        png::DecodingError::LimitsExceeded => limits.pixel_limit(),
        error => Format::Png.invalid(error),
    };
    let bytes = without_alignment_padding(bytes);
    let mut options = png::DecodeOptions::default();
    options.set_ignore_adler32(false);
    let mut decoder = png::Decoder::new_with_options(Cursor::new(bytes), options);
    decoder.set_limits(png::Limits {
        bytes: limits.max_pixel_bytes,
    });
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    decoder.set_transformations(png::Transformations::EXPAND);
    let info = decoder.read_header_info().map_err(decode_error)?;
    let dimensions = request.dimensions(limits, info.width, info.height)?;
    check_static_png(request, bytes)?;
    let mut reader = decoder.read_info().map_err(decode_error)?;
    if passthrough_maximum.is_some_and(|maximum| dimensions.longest() <= maximum) {
        reader.finish().map_err(decode_error)?;
        request.check_cancelled()?;
        return Ok(None);
    }
    let (color, depth) = reader.output_color_type();
    let color = match (color, depth) {
        (png::ColorType::Grayscale, png::BitDepth::Eight) => ColorType::L8,
        (png::ColorType::GrayscaleAlpha, png::BitDepth::Eight) => ColorType::La8,
        (png::ColorType::Rgb, png::BitDepth::Eight) => ColorType::Rgb8,
        (png::ColorType::Rgba, png::BitDepth::Eight) => ColorType::Rgba8,
        (png::ColorType::Grayscale, png::BitDepth::Sixteen) => ColorType::L16,
        (png::ColorType::GrayscaleAlpha, png::BitDepth::Sixteen) => ColorType::La16,
        (png::ColorType::Rgb, png::BitDepth::Sixteen) => ColorType::Rgb16,
        (png::ColorType::Rgba, png::BitDepth::Sixteen) => ColorType::Rgba16,
        _ => return Err(Format::Png.invalid("unsupported expanded channel layout")),
    };
    let bpp = usize::from(color.bytes_per_pixel());
    limits.pixel_bytes(
        dimensions,
        if color == ColorType::Rgba8 {
            4
        } else {
            bpp + 4
        },
    )?;
    request.check_cancelled()?;
    let mut pixels = zeroed(dimensions.pixels * bpp)?;
    let stride = dimensions.width as usize * bpp;
    if reader.info().interlaced {
        loop {
            request.check_cancelled()?;
            let Some(row) = reader.next_interlaced_row().map_err(decode_error)? else {
                break;
            };
            let png::InterlaceInfo::Adam7(pass) = row.interlace() else {
                return Err(Format::Png.invalid("invalid interlaced row"));
            };
            png::expand_interlaced_row(&mut pixels, stride, row.data(), pass, (bpp * 8) as u8);
        }
    } else {
        for row in pixels.chunks_exact_mut(stride) {
            request.check_cancelled()?;
            if reader.read_row(row).map_err(decode_error)?.is_none() {
                return Err(Format::Png.invalid("missing pixel row"));
            }
        }
        // Poll once after the last scanline so the reader finalizes the deflate stream.
        reader.read_row(&mut []).map_err(decode_error)?;
    }
    request.check_cancelled()?;
    reader.finish().map_err(decode_error)?;
    pixels::raster(request, dimensions, pixels, color, false, true).map(Some)
}

fn check_static_png(request: DecodeContext<'_>, bytes: &[u8]) -> Result<(), PostProcessError> {
    let malformed = || Format::Png.invalid("invalid or truncated chunks");
    let mut chunks = bytes.strip_prefix(PNG_SIGNATURE).ok_or_else(malformed)?;
    let mut has_data = false;
    while let Some(&[a, b, c, d, t0, t1, t2, t3]) = chunks.first_chunk() {
        request.check_cancelled()?;
        let len = u32::from_be_bytes([a, b, c, d]) as usize;
        match &[t0, t1, t2, t3] {
            b"IEND" if has_data && chunks == PNG_IEND => return Ok(()),
            b"IEND" => break,
            b"IDAT" => has_data |= len != 0,
            b"acTL" | b"fcTL" | b"fdAT" => {
                return Err(Format::Png.invalid("animated PNG is unsupported"));
            }
            _ => {}
        }
        let end = len.checked_add(12).ok_or_else(malformed)?;
        chunks = chunks.get(end..).ok_or_else(malformed)?;
    }
    Err(malformed())
}

fn without_alignment_padding(bytes: &[u8]) -> &[u8] {
    let padding = bytes
        .iter()
        .rev()
        .take(3)
        .take_while(|&&byte| byte == 0)
        .count();
    &bytes[..bytes.len() - padding]
}

fn decode_jpeg(
    limits: DecodeLimits,
    request: DecodeContext<'_>,
    bytes: &[u8],
    passthrough_maximum: Option<u32>,
    allow_non_core_jpeg: bool,
) -> Result<Option<Rgba<'static>>, PostProcessError> {
    let bytes = without_alignment_padding(bytes);
    let mut metadata = jpeg::MetadataWork::default();
    let (frame, scan_data) = jpeg_header(bytes, limits, request, &mut metadata)?;
    request.check_cancelled()?;
    if passthrough_maximum.is_some_and(|maximum| frame.dimensions.longest() <= maximum)
        && (allow_non_core_jpeg || matches!(frame.components.len(), 1 | 3))
    {
        return Ok(None);
    }

    let (color, colorspace) = if frame.components.len() == 1 {
        (ColorType::L8, ColorSpace::Luma)
    } else {
        (ColorType::Rgb8, ColorSpace::RGB)
    };
    let bpp = usize::from(color.bytes_per_pixel());
    let header_metadata = metadata.checked_bytes()?;
    let len = frame.check_decode_budget(limits, bpp, header_metadata)?;
    jpeg::check_scan_markers(scan_data, &frame, request, &mut metadata)?;
    let total_metadata = metadata.checked_bytes()?;
    if total_metadata != header_metadata {
        frame.check_decode_budget(limits, bpp, total_metadata)?;
    }
    if frame.layout == jpeg::ScanLayout::SeparateScans
        && frame
            .components
            .iter()
            .any(|component| component[1] != 0x11)
    {
        return Err(Format::Jpeg.invalid("cannot decode subsampled sequential multi-scan JPEG"));
    }
    let dimensions = frame.dimensions;
    let options = DecoderOptions::default()
        .set_strict_mode(true)
        .set_max_width(limits.max_dimension as usize)
        .set_max_height(limits.max_dimension as usize)
        .jpeg_set_max_scans(jpeg::MAX_PROGRESSIVE_SCANS)
        .jpeg_set_out_colorspace(colorspace);
    let invalid = |error| Format::Jpeg.invalid(error);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder.decode_headers().map_err(invalid)?;
    frame.check_decoder_layout(
        decoder.dimensions(),
        decoder
            .info()
            .map(|info| (usize::from(info.components), info.sof.is_progressive())),
        decoder.input_colorspace(),
    )?;
    if decoder.output_colorspace() != Some(colorspace) || decoder.output_buffer_size() != Some(len)
    {
        return Err(Format::Jpeg.invalid("unexpected decoded pixel layout"));
    }
    request.check_cancelled()?;
    let mut pixels = zeroed(len)?;
    decoder.decode_into(&mut pixels).map_err(invalid)?;
    drop(decoder);
    request.check_cancelled()?;
    pixels::raster(request, dimensions, pixels, color, false, false).map(Some)
}

fn jpeg_header<'a>(
    bytes: &'a [u8],
    limits: DecodeLimits,
    request: DecodeContext<'_>,
    metadata: &mut jpeg::MetadataWork,
) -> Result<(jpeg::Frame<'a>, &'a [u8]), PostProcessError> {
    let malformed = || Format::Jpeg.invalid("malformed header or missing complete first scan");
    let mut segments = bytes
        .strip_prefix(b"\xff\xd8")
        .and_then(|bytes| bytes.strip_suffix(b"\xff\xd9"))
        .ok_or_else(malformed)?;
    let mut frame = None;
    let mut has_dqt = false;
    let mut adobe_transform = None;
    while segments.first() == Some(&0xff) {
        request.check_cancelled()?;
        let marker_start = segments
            .iter()
            .position(|&byte| byte != 0xff)
            .ok_or_else(malformed)?;
        let (&marker, rest) = segments[marker_start..]
            .split_first()
            .ok_or_else(malformed)?;
        let length = usize::from(u16::from_be_bytes(
            rest.first_chunk().copied().ok_or_else(malformed)?,
        ));
        let data = rest.get(2..length).ok_or_else(malformed)?;
        metadata.record(marker, data);
        segments = &rest[length..];
        match marker {
            0xc0..=0xc2 => {
                let [8, h0, h1, w0, w1, components @ (1 | 3 | 4), ..] = *data else {
                    return Err(malformed());
                };
                if frame.is_some() || length != 8 + 3 * usize::from(components) {
                    return Err(malformed());
                }
                let dimensions = request.dimensions(
                    limits,
                    u16::from_be_bytes([w0, w1]).into(),
                    u16::from_be_bytes([h0, h1]).into(),
                )?;
                let components = data[6..].as_chunks::<3>().0;
                if !components
                    .iter()
                    .enumerate()
                    .all(|(index, &[id, sampling, quantization])| {
                        matches!(sampling >> 4, 1 | 2 | 4)
                            && matches!(sampling & 0x0f, 1 | 2 | 4)
                            && quantization < 4
                            && components[..index].iter().all(|other| other[0] != id)
                    })
                {
                    return Err(malformed());
                }
                jpeg::check_sampling(components)?;
                frame = Some((dimensions, components, marker == 0xc2));
            }
            0xda => {
                let (dimensions, components, progressive) =
                    frame.filter(|_| has_dqt).ok_or_else(malformed)?;
                let (&count, scan) = data.split_first().ok_or_else(malformed)?;
                let count = usize::from(count);
                if count == 0
                    || count > components.len()
                    || length != 6 + 2 * count
                    || !matches!(segments, [0x00..=0xfe, ..] | [0xff, 0x00, ..])
                {
                    return Err(malformed());
                }
                let (selectors, &[start, end, approximation]) =
                    scan.split_last_chunk().ok_or_else(malformed)?;
                let selectors = selectors.as_chunks::<2>().0;
                if start > end
                    || end > 63
                    || approximation >> 4 > 13
                    || approximation & 0x0f > 13
                    || !selectors.iter().enumerate().all(|(index, &[id, tables])| {
                        tables >> 4 < 4
                            && tables & 0x0f < 4
                            && components.iter().any(|component| component[0] == id)
                            && selectors[..index].iter().all(|other| other[0] != id)
                    })
                {
                    return Err(malformed());
                }
                jpeg::check_adobe_transform(adobe_transform, components.len())?;
                return Ok((
                    jpeg::Frame {
                        dimensions,
                        components,
                        layout: if progressive {
                            jpeg::ScanLayout::Progressive
                        } else if count < components.len() {
                            jpeg::ScanLayout::SeparateScans
                        } else {
                            jpeg::ScanLayout::Sequential
                        },
                    },
                    segments,
                ));
            }
            // Define Quantization Table(s).
            0xdb => {
                if data.is_empty() {
                    return Err(malformed());
                }
                let mut tables = data;
                while let Some((&pq_tq, tail)) = tables.split_first() {
                    let precision = pq_tq >> 4;
                    let id = pq_tq & 0x0f;
                    if precision > 1 || id >= 4 {
                        return Err(malformed());
                    }
                    let size = if precision == 0 { 64 } else { 128 };
                    tables = tail.get(size..).ok_or_else(malformed)?;
                }
                has_dqt = true;
            }
            // Define Huffman Table(s).
            0xc4 => {
                if data.is_empty() {
                    return Err(malformed());
                }
                let mut tables = data;
                while let Some((&tc_th, tail)) = tables.split_first() {
                    if tc_th >> 4 > 1 || tc_th & 0x0f >= 4 {
                        return Err(malformed());
                    }
                    let counts = tail.first_chunk::<16>().ok_or_else(malformed)?;
                    let symbols: usize = counts.iter().map(|&count| usize::from(count)).sum();
                    if symbols > 256 {
                        return Err(malformed());
                    }
                    tables = tail.get(16 + symbols..).ok_or_else(malformed)?;
                }
            }
            // Define Restart Interval.
            0xdd => {
                if length != 4 {
                    return Err(malformed());
                }
            }
            0xe0 if length == 6 => {
                return Err(Format::Jpeg.invalid("unsupported APP0 segment length"));
            }
            0xee if data.starts_with(b"Adobe") => {
                let transform = *data.get(11).ok_or_else(malformed)?;
                if adobe_transform
                    .replace(transform)
                    .is_some_and(|prior| prior != transform)
                {
                    return Err(Format::Jpeg.invalid("conflicting Adobe color transforms"));
                }
            }
            // Application data and comments.
            0xe0..=0xef | 0xfe => {}
            _ => return Err(malformed()),
        }
    }
    Err(malformed())
}

fn decode_tga(
    limits: DecodeLimits,
    request: DecodeContext<'_>,
    bytes: &[u8],
    passthrough_maximum: Option<u32>,
) -> Result<Option<Rgba<'static>>, PostProcessError> {
    let malformed = || Format::Tga.invalid("invalid or truncated header");
    let mut header = *bytes.first_chunk::<18>().ok_or_else(malformed)?;
    let color_map = matches!(header[2], 1 | 9);
    if !matches!(header[2], 1 | 2 | 3 | 9 | 10 | 11)
        || header[1] != u8::from(color_map)
        || (color_map && header[3..5] != [0, 0])
        || header[17] & 0xc0 != 0
    {
        return Err(malformed());
    }
    let width = u16::from_le_bytes([header[12], header[13]]);
    let height = u16::from_le_bytes([header[14], header[15]]);
    request.dimensions(limits, width.into(), height.into())?;
    let flip_vertical = color_map && header[17] & 0x20 == 0;
    if flip_vertical {
        // image 0.25.8 reverses indexed rows over the expanded buffer. Flip after expansion.
        header[17] |= 0x20;
    }
    let decoder = TgaDecoder::new(header.as_slice().chain(&bytes[header.len()..]))
        .map_err(|error| Format::Tga.invalid(error))?;
    if passthrough_maximum.is_some_and(|maximum| u32::from(width.max(height)) <= maximum) {
        return Ok(None);
    }
    let alpha = if decoder.original_color_type() == ExtendedColorType::A8 {
        Alpha::Only
    } else if header[17] & 0xf == 0 {
        Alpha::Opaque
    } else {
        Alpha::Preserve
    };
    let mut rgba = decode_image(limits, request, Format::Tga, decoder, alpha)?;
    if flip_vertical {
        let stride = usize::from(width) * 4;
        let (top, bottom) = rgba
            .bytes
            .to_mut()
            .split_at_mut(usize::from(height / 2) * stride);
        for (top, bottom) in top
            .chunks_exact_mut(stride)
            .zip(bottom.chunks_exact_mut(stride).rev())
        {
            request.check_cancelled()?;
            top.swap_with_slice(bottom);
        }
    }
    Ok(Some(rgba))
}
