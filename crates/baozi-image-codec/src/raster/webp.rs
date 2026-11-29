use baozi_postprocess::{ImageTranscodeRequest, PostProcessError};

use crate::{DecodeLimits, Dimensions};

use super::Format;

pub(super) fn checked_payload<'a>(
    bytes: &'a [u8],
    limits: DecodeLimits,
    request: ImageTranscodeRequest<'_>,
) -> Result<&'a [u8], PostProcessError> {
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
                canvas = Some(limits.dimensions(le24(w0, w1, w2) + 1, le24(h0, h1, h2) + 1)?);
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
                    let header = u32::from_le_bytes([a, b, c, d]);
                    if header >> 29 != 0 {
                        return Err(malformed());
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
                frame = Some((limits.dimensions(width, height)?, lossless));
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
    if !lossless {
        let alpha = if has_alpha {
            Some(alpha.ok_or_else(malformed)?)
        } else {
            None
        };
        check_lossy_planes(limits, dimensions, alpha)?;
    }
    Ok(&bytes[..end])
}

fn check_lossy_planes(
    limits: DecodeLimits,
    dimensions: Dimensions,
    alpha: Option<&[u8]>,
) -> Result<(), PostProcessError> {
    let output_and_alpha_bpp = match alpha {
        None => 3,
        Some([header, ..]) if header & 3 == 0 => 4 + 1,
        Some([header, ..]) if header & 3 == 1 => 4 + 4 + 1,
        _ => return Err(Format::WebP.invalid("invalid ALPH compression header")),
    };
    let bytes = limits.pixel_bytes(dimensions, output_and_alpha_bpp)?;
    let yuv_bytes_per_macroblock = 16 * 16 + 2 * 8 * 8;
    let peak = (dimensions.width as usize)
        .div_ceil(16)
        .checked_mul((dimensions.height as usize).div_ceil(16))
        .and_then(|macroblocks| macroblocks.checked_mul(yuv_bytes_per_macroblock))
        .and_then(|yuv_bytes| yuv_bytes.checked_add(bytes))
        .ok_or_else(|| limits.pixel_limit())?;
    limits.check_pixel_bytes(peak)
}
