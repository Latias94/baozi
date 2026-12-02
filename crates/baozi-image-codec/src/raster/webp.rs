//! Checks static WebP RIFF framing and decoder memory before raster decode.
//!
//! Frame dimensions must agree with any VP8X canvas. The lossless work budget
//! includes predictor and color transform maps, palettes, and spatial entropy tiles.

use crate::decode::DecodeContext;
use baozi_postprocess::PostProcessError;

use crate::{DecodeLimits, Dimensions};

use super::Format;

pub(super) fn checked_payload<'a>(
    bytes: &'a [u8],
    limits: DecodeLimits,
    request: DecodeContext<'_>,
    passthrough_maximum: Option<u32>,
) -> Result<Option<&'a [u8]>, PostProcessError> {
    let malformed = || Format::WebP.invalid("invalid or truncated RIFF chunks");
    let [
        b'R',
        b'I',
        b'F',
        b'F',
        a,
        b,
        c,
        d,
        b'W',
        b'E',
        b'B',
        b'P',
        ..,
    ] = *bytes
    else {
        return Err(malformed());
    };
    let end = (u32::from_le_bytes([a, b, c, d]) as usize)
        .checked_add(8)
        .ok_or_else(malformed)?;
    let tail = bytes.get(end..).ok_or_else(malformed)?;
    // Tolerate a short zero-filled suffix outside the declared RIFF payload.
    if tail.len() > 3 || tail.iter().any(|&byte| byte != 0) {
        return Err(malformed());
    }
    let mut chunks = bytes.get(12..end).ok_or_else(malformed)?;
    let mut canvas: Option<Dimensions> = None;
    let mut has_alpha = false;
    let mut alpha = None;
    let mut frame = None;
    let mut first = true;
    while !chunks.is_empty() {
        request.check_cancelled()?;
        let [a, b, c, d, e, f, g, h, rest @ ..] = chunks else {
            return Err(malformed());
        };
        let len = u32::from_le_bytes([*e, *f, *g, *h]) as usize;
        let data = rest.get(..len).ok_or_else(malformed)?;
        // RIFF chunk sizes exclude the mandatory zero pad after an odd payload.
        let padded = len.checked_add(len % 2).ok_or_else(malformed)?;
        chunks = rest.get(padded..).ok_or_else(malformed)?;
        if len != padded && rest[len] != 0 {
            return Err(malformed());
        }
        match [*a, *b, *c, *d] {
            [b'V', b'P', b'8', b'X'] if first => {
                let [flags, _, _, _, w0, w1, w2, h0, h1, h2] = *data else {
                    return Err(malformed());
                };
                if flags & 2 != 0 {
                    return Err(Format::WebP.invalid("animated WebP is unsupported"));
                }
                has_alpha = flags & 0x10 != 0;
                let le24 = |a, b, c| u32::from_le_bytes([a, b, c, 0]);
                canvas =
                    Some(request.dimensions(limits, le24(w0, w1, w2) + 1, le24(h0, h1, h2) + 1)?);
            }
            [b'A', b'L', b'P', b'H'] if has_alpha => {
                alpha.get_or_insert(data);
            }
            tag @ ([b'V', b'P', b'8', b' '] | [b'V', b'P', b'8', b'L'])
                if frame.is_none() && (first || canvas.is_some()) =>
            {
                let lossless = tag[3] == b'L';
                let (width, height) = if lossless {
                    let [0x2f, a, b, c, d, ..] = *data else {
                        return Err(malformed());
                    };
                    // VP8L packs two 14-bit dimensions minus one, an alpha hint,
                    // and a three-bit version that must be zero.
                    let header = u32::from_le_bytes([a, b, c, d]);
                    if header >> 29 != 0 {
                        return Err(malformed());
                    }
                    if first {
                        has_alpha = header & (1 << 28) != 0;
                    }
                    ((header & 0x3fff) + 1, ((header >> 14) & 0x3fff) + 1)
                } else {
                    let [flags, _, _, 0x9d, 0x01, 0x2a, w0, w1, h0, h1, ..] = *data else {
                        return Err(malformed());
                    };
                    if flags & 1 != 0 {
                        return Err(malformed());
                    }
                    (
                        u32::from(u16::from_le_bytes([w0, w1]) & 0x3fff),
                        u32::from(u16::from_le_bytes([h0, h1]) & 0x3fff),
                    )
                };
                if canvas.is_some_and(|canvas| (canvas.width, canvas.height) != (width, height)) {
                    return Err(Format::WebP.invalid("frame dimensions differ from the canvas"));
                }
                frame = Some((request.dimensions(limits, width, height)?, lossless));
            }
            [b'A', b'N', b'I', b'M' | b'F'] => {
                return Err(Format::WebP.invalid("animated WebP is unsupported"));
            }
            [b'V', b'P', b'8', b' ' | b'L' | b'X'] => return Err(malformed()),
            _ if first => return Err(malformed()),
            _ => {}
        }
        first = false;
    }
    let (dimensions, lossless) = frame.ok_or_else(malformed)?;
    // VP8L carries alpha in-band. Only lossy VP8 uses a separate ALPH payload.
    let alpha = if !lossless && has_alpha {
        Some(alpha.ok_or_else(malformed)?)
    } else {
        None
    };
    if passthrough_maximum.is_some_and(|maximum| dimensions.longest() <= maximum) {
        return Ok(None);
    }
    if lossless {
        check_lossless_planes(limits, dimensions, has_alpha)?;
    } else {
        check_lossy_planes(limits, dimensions, alpha)?;
    }
    Ok(Some(&bytes[..end]))
}

fn check_lossless_planes(
    limits: DecodeLimits,
    dimensions: Dimensions,
    has_alpha: bool,
) -> Result<(), PostProcessError> {
    let rgba_and_output = limits.pixel_bytes(dimensions, if has_alpha { 4 } else { 4 + 3 })?;
    let peak = lossless_work_bytes(dimensions, 0)
        .and_then(|work| work.checked_add(rgba_and_output))
        .ok_or_else(|| limits.pixel_limit())?;
    limits.check_pixel_bytes(peak)
}

fn check_lossy_planes(
    limits: DecodeLimits,
    dimensions: Dimensions,
    alpha: Option<&[u8]>,
) -> Result<(), PostProcessError> {
    let (output_and_alpha_bpp, lossless_work) = match alpha {
        None => (3, 0),
        Some([header, ..]) if header & 3 == 0 => (4 + 1, 0),
        Some([header, ..]) if header & 3 == 1 => (
            4 + 4,
            lossless_work_bytes(dimensions, dimensions.pixels)
                .ok_or_else(|| limits.pixel_limit())?,
        ),
        _ => return Err(Format::WebP.invalid("invalid ALPH compression header")),
    };
    let bytes = limits.pixel_bytes(dimensions, output_and_alpha_bpp)?;
    let yuv_bytes_per_macroblock = 16 * 16 + 2 * 8 * 8;
    let peak = tile_count(dimensions, 16)
        .and_then(|macroblocks| macroblocks.checked_mul(yuv_bytes_per_macroblock))
        .and_then(|yuv_bytes| yuv_bytes.checked_add(bytes))
        .and_then(|bytes| bytes.checked_add(lossless_work))
        .ok_or_else(|| limits.pixel_limit())?;
    limits.check_pixel_bytes(peak)
}

fn lossless_work_bytes(dimensions: Dimensions, extracted_alpha_bytes: usize) -> Option<usize> {
    // VP8L's smallest spatial block is 4×4. Bound the decoder's transform maps
    // and entropy image even when it uses the finest block size.
    let tiles = tile_count(dimensions, 4)?;
    let predictor_and_color_maps = tiles.checked_mul(4 + 4)?;
    let color_index_palette = 256 * 4;
    let entropy_image_peak = tiles.checked_mul(4 + 2)?;
    predictor_and_color_maps
        .checked_add(color_index_palette)?
        .checked_add(entropy_image_peak.max(extracted_alpha_bytes))
}

fn tile_count(dimensions: Dimensions, side: usize) -> Option<usize> {
    (dimensions.width as usize)
        .div_ceil(side)
        .checked_mul((dimensions.height as usize).div_ceil(side))
}
