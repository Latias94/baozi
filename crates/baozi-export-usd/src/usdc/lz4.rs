//! Encodes USDC table columns and the Crate-specific framing for raw LZ4 blocks.
//!
//! Integer columns use wrapping deltas with packed width selectors. Block compression
//! caps chunk sizes and uses a fixed hash table with 16-bit backward offsets.

use baozi_export::{ExportContext, ExportError};

use super::{BYTE_STEP, checkpoint, invalid, reserve};

const MAX_BLOCK: usize = 0x7e00_0000;
const MAX_CHUNKS: usize = 127;
const MATCH_MIN: usize = 4;
const LAST_LITERALS: usize = 5;
const LAST_MATCH_DISTANCE: usize = 12;
const HASH_BITS: u32 = 14;
const HASH_SIZE: usize = 1 << HASH_BITS;
const NO_MATCH: u32 = u32::MAX;

pub(super) fn integers(
    out: &mut Vec<u8>,
    rows: impl ExactSizeIterator<Item = u32>,
    ctx: &ExportContext<'_>,
) -> Result<(), ExportError> {
    if rows.len() == 0 {
        return frame(out, &[], ctx);
    }
    let mut data = Vec::new();
    // Declare zero as the common delta. Each two-bit selector chooses that value
    // or a signed 8-, 16-, or 32-bit delta from the variable-width tail.
    let header = 4 + rows.len().div_ceil(4);
    reserve(&mut data, header)?;
    data.resize(header, 0);
    let mut previous = 0;
    for (row, value) in rows.enumerate() {
        checkpoint(ctx, row)?;
        // Modular subtraction preserves signed sentinels stored as raw u32 bit patterns.
        let delta = value.wrapping_sub(previous) as i32;
        previous = value;
        let (selector, width) = match delta {
            0 => continue,
            -128..=127 => (1, 1),
            -32_768..=32_767 => (2, 2),
            _ => (3, 4),
        };
        data[4 + row / 4] |= selector << (2 * (row % 4));
        reserve(&mut data, width)?;
        data.extend_from_slice(&delta.to_le_bytes()[..width]);
    }
    frame(out, &data, ctx)
}

pub(super) fn frame(
    out: &mut Vec<u8>,
    input: &[u8],
    ctx: &ExportContext<'_>,
) -> Result<(), ExportError> {
    ctx.check_cancelled()?;
    let count = input.len().max(1).div_ceil(MAX_BLOCK);
    if count > MAX_CHUNKS {
        return Err(invalid("USDC LZ4 data needs too many chunks"));
    }
    let size_offset = out.len();
    word(out, 0)?;
    let start = out.len();
    reserve(out, 1)?;
    // The zero tag denotes one raw block. A multi-block frame prefixes each
    // chunk with its compressed length as an i32.
    out.push(if count == 1 { 0 } else { count as u8 });
    let mut history = Vec::new();
    if count == 1 {
        block(out, input, &mut history, ctx)?;
    } else {
        for input in input.chunks(MAX_BLOCK) {
            let header = out.len();
            reserve(out, 4)?;
            out.extend_from_slice(&[0; 4]);
            let start = out.len();
            block(out, input, &mut history, ctx)?;
            let bytes = i32::try_from(out.len() - start)
                .map_err(|_| invalid("USDC LZ4 chunk length overflows i32"))?;
            out[header..start].copy_from_slice(&bytes.to_le_bytes());
        }
    }
    let bytes = (out.len() - start) as u64;
    out[size_offset..start].copy_from_slice(&bytes.to_le_bytes());
    Ok(())
}

pub(super) fn word(out: &mut Vec<u8>, value: u64) -> Result<(), ExportError> {
    reserve(out, 8)?;
    out.extend_from_slice(&value.to_le_bytes());
    Ok(())
}

fn block(
    out: &mut Vec<u8>,
    input: &[u8],
    history: &mut Vec<u32>,
    ctx: &ExportContext<'_>,
) -> Result<(), ExportError> {
    // A block with matches must leave five final literals and start its last
    // match at least twelve bytes before the end.
    let Some(last_start) = input.len().checked_sub(LAST_MATCH_DISTANCE) else {
        return sequence(out, input, None);
    };
    reserve(history, HASH_SIZE.saturating_sub(history.len()))?;
    history.resize(HASH_SIZE, NO_MATCH);
    // Reset the dictionary between chunks so each block decodes independently.
    history.fill(NO_MATCH);
    let match_limit = input.len() - LAST_LITERALS;
    let mut anchor = 0;
    let mut cursor = 0;
    let mut next_check = 0;
    while cursor <= last_start {
        if cursor >= next_check {
            ctx.check_cancelled()?;
            next_check = cursor + BYTE_STEP;
        }
        let bytes = &input[cursor..cursor + MATCH_MIN];
        let key = u32::from_le_bytes(bytes.try_into().expect("four match bytes"));
        let hash = (key.wrapping_mul(2_654_435_761) >> (32 - HASH_BITS)) as usize;
        let candidate = std::mem::replace(&mut history[hash], cursor as u32);
        let offset = cursor.wrapping_sub(candidate as usize);
        if candidate != NO_MATCH && offset <= usize::from(u16::MAX) {
            let candidate = candidate as usize;
            if bytes == &input[candidate..candidate + MATCH_MIN] {
                let end = match_end(input, candidate, cursor, match_limit, ctx)?;
                sequence(
                    out,
                    &input[anchor..cursor],
                    Some((offset as u16, end - cursor)),
                )?;
                cursor = end;
                anchor = end;
                continue;
            }
        }
        cursor += 1;
    }
    sequence(out, &input[anchor..], None)
}

fn match_end(
    input: &[u8],
    candidate: usize,
    cursor: usize,
    limit: usize,
    ctx: &ExportContext<'_>,
) -> Result<usize, ExportError> {
    let mut end = cursor + MATCH_MIN;
    let mut reference = candidate + MATCH_MIN;
    while end < limit {
        ctx.check_cancelled()?;
        let step = (limit - end).min(BYTE_STEP);
        let current = &input[end..end + step];
        let prior = &input[reference..reference + step];
        if current != prior {
            let equal = current
                .iter()
                .zip(prior)
                .take_while(|(left, right)| left == right)
                .count();
            return Ok(end + equal);
        }
        end += step;
        reference += step;
    }
    Ok(end)
}

fn sequence(
    out: &mut Vec<u8>,
    literals: &[u8],
    matched: Option<(u16, usize)>,
) -> Result<(), ExportError> {
    let match_length = matched.map_or(0, |(_, length)| length - MATCH_MIN);
    let length = 1
        + extension_size(literals.len())
        + literals.len()
        + matched.map_or(0, |_| 2 + extension_size(match_length));
    reserve(out, length)?;
    out.push(((literals.len().min(15) as u8) << 4) | match_length.min(15) as u8);
    extension(out, literals.len());
    out.extend_from_slice(literals);
    if let Some((offset, _)) = matched {
        out.extend_from_slice(&offset.to_le_bytes());
        extension(out, match_length);
    }
    Ok(())
}

fn extension_size(length: usize) -> usize {
    length.checked_sub(15).map_or(0, |extra| extra / 255 + 1)
}

fn extension(out: &mut Vec<u8>, length: usize) {
    // A saturated length nibble always takes an extension byte, even at exactly 15.
    if let Some(extra) = length.checked_sub(15) {
        out.resize(out.len() + extra / 255, 255);
        out.push((extra % 255) as u8);
    }
}
