//! Scalar decoder for EXT_meshopt_compression, including legacy v0 index streams.

use baozi_import::ImportError;
use serde::Deserialize;

mod filters;
#[cfg(test)]
mod tests;

const MAX_ATTRIBUTE_STRIDE: usize = 256;
const MAX_ATTRIBUTE_BLOCK_BYTES: usize = 8192;
const MAX_ATTRIBUTE_BLOCK_ELEMENTS: usize = 256;
const ATTRIBUTE_GROUP_SIZE: usize = 16;
const TRIANGLE_HISTORY_SIZE: usize = 16;
const CHECK_INTERVAL: usize = 4096;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(crate) enum Mode {
    Attributes,
    Triangles,
    Indices,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(crate) enum Filter {
    #[default]
    None,
    Octahedral,
    Quaternion,
    Exponential,
}

pub(crate) fn validate_layout(
    count: usize,
    stride: usize,
    mode: Mode,
    filter: Filter,
) -> Result<(), ImportError> {
    if count == 0 {
        return Err(invalid("count must be positive"));
    }
    match mode {
        Mode::Attributes => {
            if stride == 0 || stride > MAX_ATTRIBUTE_STRIDE || !stride.is_multiple_of(4) {
                return Err(invalid(
                    "attribute byteStride must be a multiple of 4 up to 256",
                ));
            }
            match filter {
                Filter::Octahedral if !matches!(stride, 4 | 8) => {
                    return Err(invalid("OCTAHEDRAL requires a byteStride of 4 or 8"));
                }
                Filter::Quaternion if stride != 8 => {
                    return Err(invalid("QUATERNION requires a byteStride of 8"));
                }
                _ => {}
            }
        }
        Mode::Triangles | Mode::Indices => {
            if !matches!(stride, 2 | 4) || filter != Filter::None {
                return Err(invalid(
                    "index streams require a byteStride of 2 or 4 and no filter",
                ));
            }
            if mode == Mode::Triangles && !count.is_multiple_of(3) {
                return Err(invalid("triangle count must be a multiple of 3 indices"));
            }
        }
    }
    if count.checked_mul(stride).is_none() {
        return Err(invalid("count * byteStride overflows"));
    }
    Ok(())
}

/// Decodes into an exact-sized output slice. On error, the output may be partially written.
#[cfg(test)]
pub(crate) fn decode(
    source: &[u8],
    output: &mut [u8],
    count: usize,
    stride: usize,
    mode: Mode,
    filter: Filter,
) -> Result<(), ImportError> {
    decode_with_cancel(source, output, count, stride, mode, filter, || Ok(()))
}

/// Checks before each attribute block and each batch of up to 4096 triangles, indices,
/// or filtered elements. A check error is returned unchanged.
pub(crate) fn decode_with_cancel(
    source: &[u8],
    output: &mut [u8],
    count: usize,
    stride: usize,
    mode: Mode,
    filter: Filter,
    mut check_cancelled: impl FnMut() -> Result<(), ImportError>,
) -> Result<(), ImportError> {
    validate_layout(count, stride, mode, filter)?;
    if output.len() != count * stride {
        return Err(invalid("output length does not equal count * byteStride"));
    }

    let (&header, source) = source.split_first().ok_or_else(truncated)?;
    match (mode, header) {
        (Mode::Attributes, 0xa0) => {
            decode_attributes(source, output, stride, &mut check_cancelled)?;
            if filter != Filter::None {
                for batch in output.chunks_mut(stride * CHECK_INTERVAL) {
                    check_cancelled()?;
                    filters::apply(batch, stride, filter)?;
                }
            }
            Ok(())
        }
        (Mode::Triangles, 0xe0 | 0xe1) => decode_triangles(
            source,
            output,
            count / 3,
            stride,
            header == 0xe1,
            &mut check_cancelled,
        ),
        (Mode::Indices, 0xd0 | 0xd1) => {
            decode_indices(source, output, stride, &mut check_cancelled)
        }
        _ => Err(invalid(format_args!(
            "unsupported {mode:?} header {header:#04x}"
        ))),
    }
}

pub(crate) fn check_stream(
    source: &[u8],
    count: usize,
    stride: usize,
    mode: Mode,
    filter: Filter,
) -> Result<(), ImportError> {
    validate_layout(count, stride, mode, filter)?;
    let (&header, payload) = source.split_first().ok_or_else(truncated)?;
    let minimum = match (mode, header) {
        (Mode::Attributes, 0xa0) => {
            let block = attribute_block_size(stride);
            let headers = |rows: usize| rows.div_ceil(ATTRIBUTE_GROUP_SIZE).div_ceil(4);
            let headers_per_lane = count / block * headers(block) + headers(count % block);
            (headers_per_lane * stride).saturating_add(stride.max(32))
        }
        (Mode::Triangles, 0xe0 | 0xe1) => (count / 3).saturating_add(16),
        (Mode::Indices, 0xd0 | 0xd1) => count.saturating_add(4),
        _ => {
            return Err(invalid(format_args!(
                "unsupported {mode:?} header {header:#04x}"
            )));
        }
    };
    if payload.len() < minimum {
        return Err(truncated());
    }
    Ok(())
}

fn invalid(reason: impl std::fmt::Display) -> ImportError {
    ImportError::invalid_data(format!("EXT_meshopt_compression: {reason}"))
}

fn truncated() -> ImportError {
    invalid("truncated bitstream")
}

struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], ImportError> {
        let (bytes, remaining) = self.0.split_at_checked(count).ok_or_else(truncated)?;
        self.0 = remaining;
        Ok(bytes)
    }

    fn byte(&mut self) -> Result<u8, ImportError> {
        let (&byte, remaining) = self.0.split_first().ok_or_else(truncated)?;
        self.0 = remaining;
        Ok(byte)
    }

    fn varint(&mut self) -> Result<u32, ImportError> {
        let mut value = 0;
        for shift in (0..=28).step_by(7) {
            let byte = self.byte()?;
            if shift == 28 && byte > 15 {
                return Err(invalid("index varint exceeds 32 bits"));
            }
            value |= u32::from(byte & 0x7f) << shift;
            if byte < 0x80 {
                return Ok(value);
            }
        }
        Err(invalid("unterminated index varint"))
    }

    fn finish(self) -> Result<(), ImportError> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(invalid("extra bytes in bitstream"))
        }
    }
}

fn attribute_block_size(stride: usize) -> usize {
    (MAX_ATTRIBUTE_BLOCK_BYTES / stride / ATTRIBUTE_GROUP_SIZE * ATTRIBUTE_GROUP_SIZE)
        .min(MAX_ATTRIBUTE_BLOCK_ELEMENTS)
}

fn decode_attributes(
    source: &[u8],
    output: &mut [u8],
    stride: usize,
    check_cancelled: &mut impl FnMut() -> Result<(), ImportError>,
) -> Result<(), ImportError> {
    let payload_len = source
        .len()
        .checked_sub(stride.max(32))
        .ok_or_else(truncated)?;
    let (payload, tail) = source.split_at(payload_len);
    let mut input = Input(payload);
    let mut previous = [0; MAX_ATTRIBUTE_STRIDE];
    previous[..stride].copy_from_slice(&tail[tail.len() - stride..]);

    let block_elements = attribute_block_size(stride);
    for block in output.chunks_mut(block_elements * stride) {
        check_cancelled()?;
        let group_count = (block.len() / stride).div_ceil(ATTRIBUTE_GROUP_SIZE);
        for (lane, last) in previous[..stride].iter_mut().enumerate() {
            let headers = input.take(group_count.div_ceil(4))?;
            let mut destination = block[lane..].iter_mut().step_by(stride);
            for group in 0..group_count {
                let code = (headers[group / 4] >> ((group % 4) * 2)) & 3;
                let deltas = decode_attribute_group(&mut input, code)?;
                for (byte, delta) in destination.by_ref().take(ATTRIBUTE_GROUP_SIZE).zip(deltas) {
                    *last = last.wrapping_add((delta >> 1) ^ 0u8.wrapping_sub(delta & 1));
                    *byte = *last;
                }
            }
        }
    }
    input.finish()
}

fn decode_attribute_group(
    input: &mut Input<'_>,
    code: u8,
) -> Result<[u8; ATTRIBUTE_GROUP_SIZE], ImportError> {
    let mut deltas = [0; ATTRIBUTE_GROUP_SIZE];
    match code {
        0 => {}
        3 => deltas.copy_from_slice(input.take(ATTRIBUTE_GROUP_SIZE)?),
        _ => {
            let bits = usize::from(code) * 2;
            let per_byte = 8 / bits;
            let mask = (1 << bits) - 1;
            let packed = input.take(ATTRIBUTE_GROUP_SIZE / per_byte)?;
            for (index, delta) in deltas.iter_mut().enumerate() {
                let shift = 8 - (index % per_byte + 1) * bits;
                let value = (packed[index / per_byte] >> shift) & mask;
                *delta = if value == mask { input.byte()? } else { value };
            }
        }
    }
    Ok(deltas)
}

#[derive(Default)]
struct History<T> {
    entries: [Option<T>; TRIANGLE_HISTORY_SIZE],
    cursor: usize,
}

impl<T: Copy> History<T> {
    fn push(&mut self, value: T) {
        self.entries[self.cursor] = Some(value);
        self.cursor = (self.cursor + 1) % TRIANGLE_HISTORY_SIZE;
    }

    fn get(&self, age: u8) -> Result<T, ImportError> {
        let slot = self.cursor.wrapping_sub(usize::from(age) + 1) % TRIANGLE_HISTORY_SIZE;
        self.entries[slot].ok_or_else(|| invalid("triangle refers to uninitialized index history"))
    }
}

#[derive(Default)]
struct TriangleDecoder {
    next: u32,
    last: u32,
    edges: History<[u32; 2]>,
    vertices: History<u32>,
}

impl TriangleDecoder {
    fn next_vertex(&mut self) -> u32 {
        let index = self.next;
        self.next = self.next.wrapping_add(1);
        index
    }

    fn free_vertex(&mut self, input: &mut Input<'_>) -> Result<u32, ImportError> {
        self.last = self.last.wrapping_add(unzigzag(input.varint()?));
        Ok(self.last)
    }

    fn auxiliary_vertex(
        &mut self,
        selector: u8,
        input: &mut Input<'_>,
    ) -> Result<u32, ImportError> {
        match selector {
            0 => Ok(self.next_vertex()),
            15 => self.free_vertex(input),
            _ => self.vertices.get(selector - 1),
        }
    }

    fn triangle(
        &mut self,
        code: u8,
        table: &[u8; 16],
        input: &mut Input<'_>,
        v1: bool,
    ) -> Result<[u32; 3], ImportError> {
        let selector = code & 15;
        if code < 0xf0 {
            let [first, second] = self.edges.get(code >> 4)?;
            let (third, insert) = match selector {
                0 => (self.next_vertex(), true),
                13 | 14 if v1 => {
                    self.last = self
                        .last
                        .wrapping_add_signed(if selector == 13 { -1 } else { 1 });
                    (self.last, true)
                }
                15 => (self.free_vertex(input)?, true),
                _ => (self.vertices.get(selector)?, false),
            };
            if insert {
                self.vertices.push(third);
            }
            self.edges.push([third, second]);
            self.edges.push([first, third]);
            return Ok([first, second, third]);
        }

        let auxiliary = if code < 0xfe {
            table[usize::from(selector)]
        } else {
            let auxiliary = input.byte()?;
            if auxiliary == 0 {
                self.next = 0;
            }
            auxiliary
        };
        let first = if code == 0xff {
            self.free_vertex(input)?
        } else {
            self.next_vertex()
        };
        let second_selector = auxiliary >> 4;
        let third_selector = auxiliary & 15;
        let second = self.auxiliary_vertex(second_selector, input)?;
        let third = self.auxiliary_vertex(third_selector, input)?;

        self.vertices.push(first);
        if matches!(second_selector, 0 | 15) {
            self.vertices.push(second);
        }
        if matches!(third_selector, 0 | 15) {
            self.vertices.push(third);
        }
        self.edges.push([second, first]);
        self.edges.push([third, second]);
        self.edges.push([first, third]);
        Ok([first, second, third])
    }
}

fn decode_triangles(
    source: &[u8],
    output: &mut [u8],
    triangle_count: usize,
    stride: usize,
    v1: bool,
    check_cancelled: &mut impl FnMut() -> Result<(), ImportError>,
) -> Result<(), ImportError> {
    let (body, table) = source.split_last_chunk::<16>().ok_or_else(truncated)?;
    if table[14..] != [0, 0]
        || table[..14]
            .iter()
            .any(|byte| byte >> 4 == 15 || byte & 15 == 15)
    {
        return Err(invalid("invalid triangle codeaux table"));
    }
    let (codes, payload) = body
        .split_at_checked(triangle_count)
        .ok_or_else(truncated)?;
    let mut input = Input(payload);
    let mut decoder = TriangleDecoder::default();
    let row_stride = stride * 3;
    for (code_batch, row_batch) in codes
        .chunks(CHECK_INTERVAL)
        .zip(output.chunks_mut(row_stride * CHECK_INTERVAL))
    {
        check_cancelled()?;
        for (&code, row) in code_batch
            .iter()
            .zip(row_batch.chunks_exact_mut(row_stride))
        {
            let triangle = decoder.triangle(code, table, &mut input, v1)?;
            for (index, destination) in triangle.into_iter().zip(row.chunks_exact_mut(stride)) {
                write_index(destination, index)?;
            }
        }
    }
    input.finish()
}

fn decode_indices(
    source: &[u8],
    output: &mut [u8],
    stride: usize,
    check_cancelled: &mut impl FnMut() -> Result<(), ImportError>,
) -> Result<(), ImportError> {
    let (payload, _) = source.split_last_chunk::<4>().ok_or_else(truncated)?;
    let mut input = Input(payload);
    let mut baselines = [0u32; 2];
    for batch in output.chunks_mut(stride * CHECK_INTERVAL) {
        check_cancelled()?;
        for row in batch.chunks_exact_mut(stride) {
            let code = input.varint()?;
            let last = &mut baselines[(code & 1) as usize];
            *last = last.wrapping_add(unzigzag(code >> 1));
            write_index(row, *last)?;
        }
    }
    input.finish()
}

fn unzigzag(value: u32) -> u32 {
    (value >> 1) ^ 0u32.wrapping_sub(value & 1)
}

fn write_index(output: &mut [u8], index: u32) -> Result<(), ImportError> {
    if output.len() == 2 {
        let index = u16::try_from(index).map_err(|_| invalid("index does not fit in 16 bits"))?;
        output.copy_from_slice(&index.to_le_bytes());
    } else {
        output.copy_from_slice(&index.to_le_bytes());
    }
    Ok(())
}
