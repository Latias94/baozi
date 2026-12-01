//! Scalar bitstream encoders for EXT_meshopt_compression, Appendix A.

#![forbid(unsafe_code)]

pub(super) mod filter;
mod triangles;

#[cfg(test)]
mod tests;

use baozi_export::ExportError;

use triangles::{CODE_AUX_TABLE, MAX_TRIANGLE_PAYLOAD, TriangleEncoder};

const MAX_ATTRIBUTE_STRIDE: usize = 256;
const ATTRIBUTE_GROUP_SIZE: usize = 16;
const INDEX_CHUNK_SIZE: usize = 4096;
const MAX_VARINT_BYTES: usize = 5;

/// Encodes interleaved bytes as a version 0 attribute stream.
pub(super) fn encode_attributes(
    bytes: &[u8],
    stride: usize,
    mut checkpoint: impl FnMut() -> Result<(), ExportError>,
) -> Result<Vec<u8>, ExportError> {
    if !(4..=MAX_ATTRIBUTE_STRIDE).contains(&stride) || !stride.is_multiple_of(4) {
        return Err(ExportError::invalid_data(
            "glTF meshopt attribute stride must be a multiple of 4 from 4 through 256",
        ));
    }
    if !bytes.len().is_multiple_of(stride) {
        return Err(ExportError::invalid_data(
            "glTF meshopt attributes must contain whole vertices",
        ));
    }

    let count = bytes.len() / stride;
    let block_elements = ((8192 / stride / ATTRIBUTE_GROUP_SIZE) * ATTRIBUTE_GROUP_SIZE).min(256);
    let tail_len = stride.max(32);
    check_stream_bound(
        count / block_elements,
        attribute_block_bound(block_elements, stride),
        1 + attribute_block_bound(count % block_elements, stride) + tail_len,
    )?;

    const EMPTY_BASELINE: [u8; MAX_ATTRIBUTE_STRIDE] = [0; MAX_ATTRIBUTE_STRIDE];
    let baseline = bytes.get(..stride).unwrap_or(&EMPTY_BASELINE[..stride]);
    let mut previous = baseline;
    let mut output = Vec::new();
    checkpoint()?;
    reserve(&mut output, 1 + tail_len)?;
    output.push(0xa0);
    for block in bytes.chunks(block_elements * stride) {
        reserve(
            &mut output,
            attribute_block_bound(block.len() / stride, stride) + tail_len,
        )?;
        write_attribute_block(&mut output, block, stride, previous);
        previous = &block[block.len() - stride..];
        checkpoint()?;
    }
    output.resize(output.len() + (tail_len - stride), 0);
    output.extend_from_slice(baseline);
    Ok(output)
}

fn attribute_block_bound(count: usize, stride: usize) -> usize {
    let groups = count.div_ceil(ATTRIBUTE_GROUP_SIZE);
    // Literal groups cap each group's cost at 16 bytes.
    stride * (groups.div_ceil(4) + groups * ATTRIBUTE_GROUP_SIZE)
}

fn write_attribute_block(output: &mut Vec<u8>, block: &[u8], stride: usize, previous: &[u8]) {
    let group_count = (block.len() / stride).div_ceil(ATTRIBUTE_GROUP_SIZE);
    for (lane, &start) in previous.iter().enumerate() {
        let headers = output.len();
        output.resize(headers + group_count.div_ceil(4), 0);
        let mut values = block[lane..].iter().step_by(stride);
        let mut last = start;
        for group in 0..group_count {
            let mut deltas = [0; ATTRIBUTE_GROUP_SIZE];
            for (delta, &value) in deltas.iter_mut().zip(values.by_ref()) {
                let difference = value.wrapping_sub(last);
                *delta = (difference << 1) ^ 0u8.wrapping_sub(difference >> 7);
                last = value;
            }
            let selector = write_attribute_group(output, &deltas);
            output[headers + group / 4] |= selector << ((group % 4) * 2);
        }
    }
}

fn write_attribute_group(output: &mut Vec<u8>, deltas: &[u8; ATTRIBUTE_GROUP_SIZE]) -> u8 {
    if *deltas == [0; ATTRIBUTE_GROUP_SIZE] {
        return 0;
    }
    let two_bit_size = 4 + deltas.iter().filter(|&&delta| delta >= 3).count();
    let four_bit_size = 8 + deltas.iter().filter(|&&delta| delta >= 15).count();
    if two_bit_size < ATTRIBUTE_GROUP_SIZE && two_bit_size <= four_bit_size {
        write_packed_group(output, deltas, 2);
        1
    } else if four_bit_size < ATTRIBUTE_GROUP_SIZE {
        write_packed_group(output, deltas, 4);
        2
    } else {
        output.extend_from_slice(deltas);
        3
    }
}

fn write_packed_group(output: &mut Vec<u8>, deltas: &[u8; ATTRIBUTE_GROUP_SIZE], bits: usize) {
    let sentinel = (1 << bits) - 1;
    for values in deltas.chunks_exact(8 / bits) {
        let packed = values
            .iter()
            .fold(0, |byte, &delta| (byte << bits) | delta.min(sentinel));
        output.push(packed);
    }
    output.extend(deltas.iter().copied().filter(|&delta| delta >= sentinel));
}

/// Encodes a triangle list as version 1, preserving the exact order of its corners.
pub(super) fn encode_triangles(
    indices: &[u32],
    mut checkpoint: impl FnMut() -> Result<(), ExportError>,
) -> Result<Vec<u8>, ExportError> {
    let (triangles, remainder) = indices.as_chunks::<3>();
    if !remainder.is_empty() {
        return Err(ExportError::invalid_data(
            "glTF meshopt triangles must contain three indices each",
        ));
    }
    let tail_len = CODE_AUX_TABLE.len();
    check_stream_bound(triangles.len(), 1 + MAX_TRIANGLE_PAYLOAD, 1 + tail_len)?;

    let code_end = 1 + triangles.len();
    let mut output = Vec::new();
    checkpoint()?;
    reserve(&mut output, code_end + tail_len)?;
    output.push(0xe1);
    // The format places all code bytes before the variable-length payload.
    const CODE_INIT_CHUNK_BYTES: usize = 64 * 1024;
    while code_end - output.len() > CODE_INIT_CHUNK_BYTES {
        output.resize(output.len() + CODE_INIT_CHUNK_BYTES, 0);
        checkpoint()?;
    }
    output.resize(code_end, 0);

    let mut encoder = TriangleEncoder::default();
    let mut code_offset = 1;
    for batch in triangles.chunks(INDEX_CHUNK_SIZE) {
        reserve(&mut output, batch.len() * MAX_TRIANGLE_PAYLOAD + tail_len)?;
        for &triangle in batch {
            let code = encoder.encode(triangle, &mut output);
            output[code_offset] = code;
            code_offset += 1;
        }
        checkpoint()?;
    }
    output.extend_from_slice(&CODE_AUX_TABLE);
    Ok(output)
}

/// Encodes a version 1 index sequence, or requests raw storage if neither baseline fits.
pub(super) fn encode_indices(
    indices: &[u32],
    mut checkpoint: impl FnMut() -> Result<(), ExportError>,
) -> Result<Option<Vec<u8>>, ExportError> {
    const TAIL: [u8; 4] = [0; 4];
    check_stream_bound(indices.len(), MAX_VARINT_BYTES, 1 + TAIL.len())?;

    let mut output = Vec::new();
    let mut baselines = [0; 2];
    checkpoint()?;
    reserve(&mut output, 1 + TAIL.len())?;
    output.push(0xd1);
    for batch in indices.chunks(INDEX_CHUNK_SIZE) {
        reserve(&mut output, batch.len() * MAX_VARINT_BYTES + TAIL.len())?;
        for &index in batch {
            let deltas = baselines.map(|previous| zigzag_delta(index, previous));
            // The smaller code fits in 31 bits whenever either baseline fits.
            let baseline = usize::from(deltas[1] < deltas[0]);
            let delta = deltas[baseline];
            if delta > u32::MAX >> 1 {
                return Ok(None);
            }
            write_varint(&mut output, (delta << 1) | baseline as u32);
            baselines[baseline] = index;
        }
        checkpoint()?;
    }
    output.extend_from_slice(&TAIL);
    Ok(Some(output))
}

fn zigzag_delta(index: u32, previous: u32) -> u32 {
    let delta = index.wrapping_sub(previous);
    (delta << 1) ^ 0u32.wrapping_sub(delta >> 31)
}

fn write_varint(output: &mut Vec<u8>, mut value: u32) {
    while value >= 128 {
        output.push(((value & 0x7f) | 0x80) as u8);
        value >>= 7;
    }
    output.push(value as u8);
}

fn check_stream_bound(
    units: usize,
    bytes_per_unit: usize,
    overhead: usize,
) -> Result<(), ExportError> {
    units
        .checked_mul(bytes_per_unit)
        .and_then(|bytes| bytes.checked_add(overhead))
        .filter(|&bytes| bytes <= isize::MAX as usize)
        .map(|_| ())
        .ok_or_else(|| {
            ExportError::invalid_data("glTF meshopt stream exceeds the addressable size")
        })
}

fn reserve(output: &mut Vec<u8>, additional: usize) -> Result<(), ExportError> {
    output.try_reserve(additional).map_err(|error| {
        ExportError::invalid_data(format!("could not reserve a glTF meshopt stream ({error})"))
    })
}
