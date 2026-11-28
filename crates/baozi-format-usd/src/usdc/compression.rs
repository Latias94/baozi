//! Pixar `TfFastCompression` framing and `Sdf_IntegerCompression` delta coding.
//! See OpenUSD v25.11 `pxr/base/tf/fastCompression.cpp` and `pxr/usd/sdf/integerCoding.cpp`.

use baozi_import::{ImportContext, ImportError};

use super::{BYTE_STEP, Reader, Scratch, checkpoint, invalid, size};

const MAX_BLOCK_OUTPUT: usize = 0x7e00_0000;

pub(super) fn exact(
    reader: &mut Reader<'_>,
    count: usize,
    ctx: &ImportContext<'_>,
) -> Result<Scratch<u8>, ImportError> {
    let input = reader.slice()?;
    if count > input.len().saturating_mul(255) {
        return Err(invalid("USDC expanded size exceeds LZ4 block bounds"));
    }
    let output = expand(input, count, ctx)?;
    if output.rows.len() != count {
        return Err(invalid("USDC expanded size does not match its declaration"));
    }
    Ok(output)
}

fn expand(input: &[u8], cap: usize, ctx: &ImportContext<'_>) -> Result<Scratch<u8>, ImportError> {
    let mut input = Reader::new(input);
    let chunks = input.u8()?;
    if chunks > 127 {
        return Err(invalid("invalid USDC LZ4 chunk count"));
    }
    let mut output = Scratch::new(cap, "USDC decompression scratch", ctx)?;
    if chunks == 0 {
        let data = input.take(input.remaining())?;
        block(data, &mut output.rows, cap.min(MAX_BLOCK_OUTPUT), || {
            ctx.check_cancelled()
        })?;
    } else {
        for _ in 0..chunks {
            let length = input.u32()? as i32;
            if length <= 0 {
                return Err(invalid("invalid USDC LZ4 chunk length"));
            }
            let data = input.take(length as usize)?;
            let limit = output.rows.len().saturating_add(MAX_BLOCK_OUTPUT).min(cap);
            block(data, &mut output.rows, limit, || ctx.check_cancelled())?;
        }
    }
    input.finish()?;
    Ok(output)
}

fn block(
    data: &[u8],
    out: &mut Vec<u8>,
    limit: usize,
    check: impl Fn() -> Result<(), ImportError>,
) -> Result<(), ImportError> {
    let start = out.len();
    let mut reader = Reader::new(data);
    let mut last_match = None;
    loop {
        check()?;
        let token = reader.u8()?;
        let literals = length(&mut reader, token >> 4, &check)?;
        check_end(out.len(), literals, limit)?;
        for slice in reader.take(literals)?.chunks(BYTE_STEP) {
            check()?;
            out.extend_from_slice(slice);
        }
        if reader.remaining() == 0 {
            if token & 15 != 0 || last_match.is_some_and(|at| literals < 5 || out.len() - at < 12) {
                return Err(invalid("invalid final USDC LZ4 sequence"));
            }
            return Ok(());
        }

        let offset = usize::from(reader.u16()?);
        if offset == 0 || offset > out.len() - start {
            return Err(invalid("USDC LZ4 match escapes its block"));
        }
        let match_len = length(&mut reader, token & 15, &check)?;
        let match_len = match_len
            .checked_add(4)
            .ok_or_else(|| invalid("USDC LZ4 match length overflow"))?;
        let match_start = out.len();
        let end = check_end(match_start, match_len, limit)?;
        last_match = Some(match_start);
        while out.len() < end {
            check()?;
            let chunk_end = out.len().saturating_add(BYTE_STEP).min(end);
            let from = match_start - offset + (out.len() - match_start) % offset;
            // Reuse the already expanded pattern, doubling within the current chunk.
            while out.len() < chunk_end {
                let copy = (out.len() - from).min(chunk_end - out.len());
                out.extend_from_within(from..from + copy);
            }
        }
    }
}

fn check_end(start: usize, length: usize, limit: usize) -> Result<usize, ImportError> {
    start
        .checked_add(length)
        .filter(|&end| end <= limit)
        .ok_or_else(|| invalid("USDC LZ4 output exceeds its bound"))
}

fn length(
    reader: &mut Reader<'_>,
    nibble: u8,
    check: &impl Fn() -> Result<(), ImportError>,
) -> Result<usize, ImportError> {
    let mut length = usize::from(nibble);
    if nibble == 15 {
        let start = reader.position;
        loop {
            if (reader.position - start).is_multiple_of(BYTE_STEP) {
                check()?;
            }
            let byte = reader.u8()?;
            length = length
                .checked_add(usize::from(byte))
                .ok_or_else(|| invalid("USDC LZ4 length overflow"))?;
            if byte != u8::MAX {
                break;
            }
        }
    }
    Ok(length)
}

// Rows are little-endian signed deltas even when their final bits encode unsigned values.
pub(super) fn integers<T: Integer>(
    reader: &mut Reader<'_>,
    count: usize,
    ctx: &ImportContext<'_>,
) -> Result<Scratch<T>, ImportError> {
    let input = reader.slice()?;
    let mut codes_len = 0;
    if count != 0 {
        codes_len = count.div_ceil(4);
    }
    let maximum = if count == 0 {
        0
    } else {
        T::WIDTH
            .checked_add(codes_len)
            .and_then(|header| header.checked_add(size(count, T::WIDTH).ok()?))
            .ok_or_else(|| invalid("USDC integer coding length overflow"))?
    };
    let cap = maximum.min(input.len().saturating_mul(255));
    let decoded = expand(input, cap, ctx)?;
    let mut delta = Reader::new(&decoded.rows);
    if count == 0 {
        delta.finish()?;
        return Scratch::new(0, "USDC integer rows", ctx);
    }
    let common = T::delta(&mut delta, 3)?;
    let codes = delta.take(codes_len)?;
    let mut rows = Scratch::new(count, "USDC integer rows", ctx)?;
    let mut previous = T::default();
    for (i, code) in codes.iter().enumerate() {
        checkpoint(ctx, i)?;
        let lanes = (count - i * 4).min(4);
        for lane in 0..lanes {
            let selector = (code >> (lane * 2)) & 3;
            let difference = if selector == 0 {
                common
            } else {
                T::delta(&mut delta, selector)?
            };
            previous = previous.add(difference);
            rows.rows.push(previous);
        }
    }
    delta.finish()?;
    Ok(rows)
}

pub(super) trait Integer: Copy + Default {
    const WIDTH: usize;
    fn delta(reader: &mut Reader<'_>, selector: u8) -> Result<Self, ImportError>;
    fn add(self, rhs: Self) -> Self;
}

impl Integer for u32 {
    const WIDTH: usize = 4;

    fn delta(reader: &mut Reader<'_>, selector: u8) -> Result<Self, ImportError> {
        match selector {
            1 => Ok(i32::from(reader.u8()? as i8) as u32),
            2 => Ok(i32::from(reader.u16()? as i16) as u32),
            _ => reader.u32(),
        }
    }

    fn add(self, rhs: Self) -> Self {
        self.wrapping_add(rhs)
    }
}

impl Integer for u64 {
    const WIDTH: usize = 8;

    fn delta(reader: &mut Reader<'_>, selector: u8) -> Result<Self, ImportError> {
        match selector {
            1 => Ok(i64::from(reader.u16()? as i16) as u64),
            2 => Ok(i64::from(reader.u32()? as i32) as u64),
            _ => reader.u64(),
        }
    }

    fn add(self, rhs: Self) -> Self {
        self.wrapping_add(rhs)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use baozi_import::ImportErrorKind;

    use super::*;

    #[test]
    fn long_overlapping_match_checks_cancellation_inside_the_block() {
        let matched = 4 * BYTE_STEP + 3;
        let extra = matched - 19;
        let mut block_bytes = vec![0x3f, b'a', b'b', b'c', 3, 0];
        block_bytes.extend(std::iter::repeat_n(255, extra / 255));
        block_bytes.push((extra % 255) as u8);
        block_bytes.extend_from_slice(b"\x50tail!");

        let limit = 3 + matched + 5;
        let mut out = Vec::with_capacity(limit);
        block(&block_bytes, &mut out, limit, || Ok(())).unwrap();
        assert_eq!(out.len(), limit);
        assert!(
            out[..3 + matched]
                .iter()
                .zip(b"abc".iter().cycle())
                .all(|(a, b)| a == b)
        );
        assert_eq!(&out[3 + matched..], b"tail!");

        out.clear();
        let checks = Cell::new(0);
        let error = block(&block_bytes, &mut out, limit, || {
            checks.set(checks.get() + 1);
            if checks.get() == 5 {
                Err(ImportErrorKind::Cancelled.into())
            } else {
                Ok(())
            }
        })
        .unwrap_err();
        assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
        assert_eq!(out.len(), 3 + BYTE_STEP);
    }

    #[test]
    fn malformed_blocks_stay_inside_input_and_output_bounds() {
        let mut out = Vec::with_capacity(8);
        for bytes in [
            &b"\x40ab"[..],
            b"\x00\x00\x00",
            b"\xff\xff",
            b"\x01",
            b"\x10x\x01\0\x10y",
        ] {
            assert!(block(bytes, &mut out, 8, || Ok(())).is_err());
            out.clear();
        }
        assert!(block(b"\x90ninechars", &mut out, 8, || Ok(())).is_err());
        assert!(out.is_empty());
    }
}
