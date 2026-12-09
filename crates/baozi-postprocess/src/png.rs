//! Bounded PNG decoding and internal RGBA8 encoding without the optional image codec.

use crate::{PostProcessError, PostProcessErrorKind};
use std::borrow::Cow;

mod deflate;
mod encode;
pub(crate) use encode::{encode_rgba8, rgba8_encode_work_bytes};
#[cfg(test)]
mod tests;

pub(crate) const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// Reads the dimensions from a supported PNG header, without decoding the image.
pub fn dimensions(bytes: &[u8]) -> Option<[u32; 2]> {
    Header::parse(bytes).ok().map(|header| header.size)
}

/// Decodes a PNG into tightly packed, top-first RGBA8 rows. The working byte limit covers
/// the returned pixels and decoder staging buffers, excluding the caller's encoded input.
/// The callback checks cancellation between chunks, scanlines, and decompression batches.
/// Channel values are expanded to 8-bit without applying an embedded color profile.
pub fn decode_rgba8(
    bytes: &[u8],
    max_pixel_bytes: usize,
    check: impl Fn() -> Result<(), PostProcessError>,
) -> Result<Vec<u8>, PostProcessError> {
    check()?;
    let header = Header::parse(bytes)?;
    let passes = header.passes();
    let [width, height] = header.size.map(|value| value as usize);
    let limit = || {
        PostProcessError::from(PostProcessErrorKind::LimitExceeded(format!(
            "PNG working memory exceeds {max_pixel_bytes} bytes"
        )))
    };
    let rgba_len = width
        .checked_mul(height)
        .and_then(|area| area.checked_mul(4))
        .ok_or_else(limit)?;
    let filtered_len = passes.iter().try_fold(0usize, |total, pass| {
        let [columns, rows] = pass.size(header.size);
        if columns == 0 || rows == 0 {
            return Ok(total);
        }
        let row = header.row_bytes(columns).ok_or_else(limit)?;
        total
            .checked_add(
                row.checked_add(1)
                    .and_then(|stride| stride.checked_mul(rows))
                    .ok_or_else(limit)?,
            )
            .ok_or_else(limit)
    })?;
    let remaining = max_pixel_bytes
        .checked_sub(rgba_len.checked_add(filtered_len).ok_or_else(limit)?)
        .ok_or_else(limit)?;
    let source = Source::parse(&bytes[33..], header, remaining, &check)?;
    let mut filtered = deflate::inflate(&source.idat, filtered_len, &check)?;
    let mut rgba = Vec::new();
    rgba.try_reserve_exact(rgba_len)?;
    rgba.resize(rgba_len, 0);
    let row_bpp = (header.channels() * usize::from(header.depth))
        .div_ceil(8)
        .max(1);
    let mut rest = filtered.as_mut_slice();
    for pass in passes {
        let [columns, rows] = pass.size(header.size);
        if columns == 0 || rows == 0 {
            continue;
        }
        let row_bytes = header.row_bytes(columns).expect("validated row layout");
        let len = (row_bytes + 1) * rows;
        let (filtered, next) = rest.split_at_mut(len);
        rest = next;
        let mut prior = &[][..];
        for (row_index, row) in filtered.chunks_exact_mut(row_bytes + 1).enumerate() {
            check()?;
            let (&mut filter, row) = row.split_first_mut().expect("nonempty row");
            unfilter(row, prior, row_bpp, filter, &check)?;
            let y = pass.origin[1] + row_index * pass.step[1];
            for x in 0..columns {
                if x.is_multiple_of(4096) {
                    check()?;
                }
                let pixel = source.pixel(header, row, x)?;
                let dest = (y * width + pass.origin[0] + x * pass.step[0]) * 4;
                rgba[dest..dest + 4].copy_from_slice(&pixel);
            }
            prior = row;
        }
    }
    Ok(rgba)
}

#[derive(Clone, Copy)]
struct Header {
    size: [u32; 2],
    depth: u8,
    color: u8,
    interlaced: bool,
}

impl Header {
    fn parse(bytes: &[u8]) -> Result<Self, PostProcessError> {
        let png = bytes
            .strip_prefix(SIGNATURE)
            .ok_or_else(|| invalid("invalid signature"))?;
        let png = png
            .get(..25)
            .ok_or_else(|| invalid("truncated image header"))?;
        let (tag, data, _) = chunk(png, &|| Ok(()))?;
        let &[
            w0,
            w1,
            w2,
            w3,
            h0,
            h1,
            h2,
            h3,
            depth,
            color,
            0,
            0,
            mode @ (0 | 1),
        ] = data
        else {
            return Err(invalid("unsupported image header"));
        };
        let size = [
            u32::from_be_bytes([w0, w1, w2, w3]),
            u32::from_be_bytes([h0, h1, h2, h3]),
        ];
        let depth_supported = match color {
            0 => matches!(depth, 1 | 2 | 4 | 8 | 16),
            3 => matches!(depth, 1 | 2 | 4 | 8),
            2 | 4 | 6 => matches!(depth, 8 | 16),
            _ => false,
        };
        if tag != b"IHDR"
            || !depth_supported
            || size.into_iter().any(|n| n == 0 || n > i32::MAX as u32)
        {
            return Err(invalid("unsupported image header"));
        }
        Ok(Self {
            size,
            depth,
            color,
            interlaced: mode == 1,
        })
    }

    fn channels(self) -> usize {
        match self.color {
            0 | 3 => 1,
            2 => 3,
            4 => 2,
            _ => 4,
        }
    }

    fn row_bytes(self, width: usize) -> Option<usize> {
        width
            .checked_mul(self.channels() * usize::from(self.depth))
            .map(|bits| bits.div_ceil(8))
    }

    fn passes(self) -> &'static [Pass] {
        const ADAM7: [Pass; 7] = [
            Pass::new([0, 0], [8, 8]),
            Pass::new([4, 0], [8, 8]),
            Pass::new([0, 4], [4, 8]),
            Pass::new([2, 0], [4, 4]),
            Pass::new([0, 2], [2, 4]),
            Pass::new([1, 0], [2, 2]),
            Pass::new([0, 1], [1, 2]),
        ];
        const LINEAR: [Pass; 1] = [Pass::new([0, 0], [1, 1])];
        if self.interlaced { &ADAM7 } else { &LINEAR }
    }
}

struct Pass {
    origin: [usize; 2],
    step: [usize; 2],
}

impl Pass {
    const fn new(origin: [usize; 2], step: [usize; 2]) -> Self {
        Self { origin, step }
    }

    fn size(&self, size: [u32; 2]) -> [usize; 2] {
        std::array::from_fn(|axis| {
            (size[axis] as usize)
                .saturating_sub(self.origin[axis])
                .div_ceil(self.step[axis])
        })
    }
}

#[derive(Default)]
struct Source<'a> {
    idat: Cow<'a, [u8]>,
    palette: Option<&'a [[u8; 3]]>,
    transparency: Option<&'a [u8]>,
}

impl<'a> Source<'a> {
    fn parse(
        mut bytes: &'a [u8],
        header: Header,
        max_copy_bytes: usize,
        check: &impl Fn() -> Result<(), PostProcessError>,
    ) -> Result<Self, PostProcessError> {
        let mut out = Self::default();
        let mut first_idat = None;
        let mut idat_chunks = 0;
        let mut idat_len = 0usize;
        let mut idat_closed = false;
        loop {
            check()?;
            let (tag, data, tail) = chunk(bytes, check)?;
            match tag {
                b"PLTE"
                    if first_idat.is_none()
                        && out.palette.is_none()
                        && matches!(header.color, 2 | 3 | 6) =>
                {
                    let (palette, remainder) = data.as_chunks::<3>();
                    if palette.is_empty()
                        || palette.len() > 256
                        || !remainder.is_empty()
                        || header.color == 3 && palette.len() > (1 << header.depth)
                    {
                        return Err(invalid("invalid palette"));
                    }
                    out.palette = Some(palette);
                }
                b"tRNS" if first_idat.is_none() && out.transparency.is_none() => {
                    let valid = match header.color {
                        0 => data.len() == 2,
                        2 => data.len() == 6,
                        3 => out
                            .palette
                            .is_some_and(|palette| data.len() <= palette.len()),
                        _ => false,
                    };
                    if !valid {
                        return Err(invalid("invalid transparency chunk"));
                    }
                    out.transparency = Some(data);
                }
                b"IDAT" if !idat_closed => {
                    first_idat.get_or_insert((bytes, data));
                    idat_chunks += 1;
                    idat_len += data.len();
                }
                b"IEND" if data.is_empty() && tail.is_empty() => break,
                b"PLTE" | b"tRNS" | b"IDAT" | b"IEND" => {
                    return Err(invalid("invalid chunk order"));
                }
                _ if tag[0].is_ascii_uppercase() => {
                    return Err(invalid("unsupported critical chunk"));
                }
                _ => idat_closed |= first_idat.is_some(),
            }
            bytes = tail;
        }
        if header.color == 3 && out.palette.is_none() {
            return Err(invalid("indexed image is missing its palette"));
        }
        let (mut at, first) = first_idat.ok_or_else(|| invalid("image data is missing"))?;
        out.idat = if idat_chunks == 1 {
            Cow::Borrowed(first)
        } else {
            if idat_len > max_copy_bytes {
                return Err(PostProcessErrorKind::LimitExceeded(
                    "PNG chunk staging exceeds its working byte limit".into(),
                )
                .into());
            }
            let mut encoded = Vec::new();
            encoded.try_reserve_exact(idat_len)?;
            for _ in 0..idat_chunks {
                check()?;
                // Length, checksum, and block ordering were checked on the first pass.
                let len = u32::from_be_bytes(at[..4].try_into().expect("IDAT length")) as usize;
                let (data, rest) = at[8..].split_at(len);
                for block in data.chunks(64 * 1024) {
                    check()?;
                    encoded.extend_from_slice(block);
                }
                at = &rest[4..];
            }
            Cow::Owned(encoded)
        };
        Ok(out)
    }

    fn pixel(&self, header: Header, row: &[u8], x: usize) -> Result<[u8; 4], PostProcessError> {
        let sample = |channel| {
            let index = x * header.channels() + channel;
            match header.depth {
                16 => u16::from_be_bytes([row[index * 2], row[index * 2 + 1]]),
                8 => u16::from(row[index]),
                depth => {
                    let bit = index * usize::from(depth);
                    u16::from(
                        (row[bit / 8] >> (8 - usize::from(depth) - bit % 8)) & ((1 << depth) - 1),
                    )
                }
            }
        };
        let scale = |value: u16| match header.depth {
            16 => (value >> 8) as u8,
            8 => value as u8,
            depth => (value * (255 / ((1 << depth) - 1))) as u8,
        };
        let red = sample(0);
        let mut rgba = [scale(red), scale(red), scale(red), 255];
        match header.color {
            0 if self
                .transparency
                .is_some_and(|data| data == red.to_be_bytes()) =>
            {
                rgba[3] = 0
            }
            2 | 6 => {
                let [green, blue] = [sample(1), sample(2)];
                rgba = [scale(red), scale(green), scale(blue), 255];
                if header.color == 6 {
                    rgba[3] = scale(sample(3));
                } else if self.transparency.is_some_and(|data| {
                    data.as_chunks::<2>()
                        .0
                        .iter()
                        .copied()
                        .eq([red, green, blue].map(u16::to_be_bytes))
                }) {
                    rgba[3] = 0;
                }
            }
            3 => {
                let index = red as usize;
                let [r, g, b] = self
                    .palette
                    .and_then(|palette| palette.get(index))
                    .copied()
                    .ok_or_else(|| invalid("pixel palette index out of bounds"))?;
                let alpha = self
                    .transparency
                    .and_then(|data| data.get(index))
                    .copied()
                    .unwrap_or(255);
                rgba = [r, g, b, alpha];
            }
            4 => rgba[3] = scale(sample(1)),
            _ => {}
        }
        Ok(rgba)
    }
}

fn unfilter(
    row: &mut [u8],
    prior: &[u8],
    bpp: usize,
    filter: u8,
    check: &impl Fn() -> Result<(), PostProcessError>,
) -> Result<(), PostProcessError> {
    if filter > 4 {
        return Err(invalid("unrecognized row filter"));
    }
    for i in 0..row.len() {
        if i.is_multiple_of(4096) {
            check()?;
        }
        let left = i.checked_sub(bpp);
        let a = left.map_or(0, |x| row[x]);
        let b = prior.get(i).copied().unwrap_or(0);
        let c = left.and_then(|x| prior.get(x)).copied().unwrap_or(0);
        let predictor = match filter {
            0 => 0,
            1 => a,
            2 => b,
            3 => (u16::from(a) + u16::from(b)).div_euclid(2) as u8,
            _ => paeth(a, b, c),
        };
        row[i] = row[i].wrapping_add(predictor);
    }
    Ok(())
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let [a_delta, b_delta] = [b.abs_diff(c), a.abs_diff(c)];
    let c_delta = (i16::from(a) + i16::from(b)).abs_diff(2 * i16::from(c));
    if a_delta <= b_delta && u16::from(a_delta) <= c_delta {
        a
    } else if u16::from(b_delta) <= c_delta {
        b
    } else {
        c
    }
}

type Chunk<'a> = (&'a [u8; 4], &'a [u8], &'a [u8]);

fn chunk<'a>(
    bytes: &'a [u8],
    check: &impl Fn() -> Result<(), PostProcessError>,
) -> Result<Chunk<'a>, PostProcessError> {
    let (length, rest) = bytes
        .split_first_chunk::<4>()
        .ok_or_else(|| invalid("truncated chunk length"))?;
    let len = u32::from_be_bytes(*length) as usize;
    let covered_len = len
        .checked_add(4)
        .ok_or_else(|| invalid("chunk length overflow"))?;
    let (covered, rest) = rest
        .split_at_checked(covered_len)
        .ok_or_else(|| invalid("truncated chunk"))?;
    let (crc, tail) = rest
        .split_first_chunk::<4>()
        .ok_or_else(|| invalid("truncated chunk checksum"))?;
    let (name, data) = covered.split_first_chunk::<4>().expect("chunk header");
    let mut observed = u32::MAX;
    for block in covered.chunks(64 * 1024) {
        check()?;
        for &byte in block {
            observed = (observed >> 8) ^ CRC_TABLE[((observed as u8) ^ byte) as usize];
        }
    }
    if *crc != (!observed).to_be_bytes() {
        return Err(invalid("invalid chunk checksum"));
    }
    Ok((name, data, tail))
}

const CRC_TABLE: [u32; 256] = {
    let mut table = [0; 256];
    let mut i = 0;
    while i < table.len() {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = (crc >> 1) ^ if crc & 1 != 0 { 0xedb8_8320 } else { 0 };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

fn invalid(detail: &str) -> PostProcessError {
    PostProcessError::invalid(format!("PNG {detail}"))
}
