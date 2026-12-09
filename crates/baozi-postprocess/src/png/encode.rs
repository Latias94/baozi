use crate::{PassContext, PostProcessError};

use super::{CRC_TABLE, SIGNATURE};

const MAX_BLOCK: usize = u16::MAX as usize;
const WINDOW: usize = 32 * 1024;
const NO_MATCH: u16 = u16::MAX;
const MAX_MATCH: usize = 258;
const LENGTH_BASE: [usize; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const DISTANCE_BASE: [usize; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];

struct Layout {
    row_bytes: usize,
    block_bytes: usize,
    output_bytes: usize,
}

impl Layout {
    fn new([width, height]: [usize; 2]) -> Option<Self> {
        let row_bytes = width.checked_mul(4)?;
        let stride = row_bytes.checked_add(1)?;
        let rows_per_block = MAX_BLOCK / stride;
        if width == 0 || height == 0 || rows_per_block == 0 || height > i32::MAX as usize {
            return None;
        }
        // PNG and zlib headers plus a stored block fallback for every batch.
        let output_bytes = height
            .checked_mul(stride)?
            .checked_add(height.div_ceil(rows_per_block).checked_mul(6)?)?
            .checked_add(67)?;
        (output_bytes <= u32::MAX as usize).then_some(Self {
            row_bytes,
            block_bytes: height.min(rows_per_block) * stride,
            output_bytes,
        })
    }
}

pub(crate) fn rgba8_encode_work_bytes(size: [usize; 2]) -> Option<usize> {
    let layout = Layout::new(size)?;
    // Allow for the replacement allocation when shrinking the encoded output.
    layout
        .output_bytes
        .checked_mul(2)?
        .checked_add(layout.block_bytes + WINDOW * size_of::<u16>())
}

pub(crate) fn encode_rgba8(
    [width, height]: [usize; 2],
    pixels: &[u8],
    context: &PassContext<'_>,
) -> Result<Vec<u8>, PostProcessError> {
    let Layout {
        row_bytes,
        block_bytes,
        output_bytes,
    } = Layout::new([width, height])
        .ok_or_else(|| PostProcessError::invalid("unsupported RGBA8 PNG dimensions"))?;
    let mut output = Vec::new();
    output.try_reserve_exact(output_bytes)?;
    output.extend_from_slice(SIGNATURE);
    let ihdr = start_chunk(&mut output, b"IHDR", 13);
    output.extend_from_slice(&(width as u32).to_be_bytes());
    output.extend_from_slice(&(height as u32).to_be_bytes());
    output.extend_from_slice(&[8, 6, 0, 0, 0]);
    finish_chunk(&mut output, ihdr, context)?;

    let idat = start_chunk(&mut output, b"IDAT", 0);
    output.extend_from_slice(&[0x78, 0x01]);
    let mut writer = Writer::new(&mut output);
    let mut matches = Vec::new();
    matches.try_reserve_exact(WINDOW)?;
    matches.resize(WINDOW, NO_MATCH);
    let mut block = Vec::new();
    block.try_reserve_exact(block_bytes)?;
    let mut adler = Adler32 {
        sum: 1,
        weighted: 0,
    };
    let mut prior = &[][..];
    for (index, row) in pixels.chunks_exact(row_bytes).enumerate() {
        context.check_cancelled()?;
        filter_row(row, prior, &mut block);
        prior = row;
        let last = index + 1 == height;
        if block.len() == block_bytes || last {
            writer.block(&block, last, &mut matches, context)?;
            adler.update(&block);
            block.clear();
        }
    }
    writer.align();
    output.extend_from_slice(&((adler.weighted << 16) | adler.sum).to_be_bytes());
    let compressed_size = (output.len() - idat - 4) as u32;
    output[idat - 4..idat].copy_from_slice(&compressed_size.to_be_bytes());
    finish_chunk(&mut output, idat, context)?;
    let iend = start_chunk(&mut output, b"IEND", 0);
    finish_chunk(&mut output, iend, context)?;
    output.shrink_to_fit();
    Ok(output)
}

fn filter_row(row: &[u8], prior: &[u8], block: &mut Vec<u8>) {
    let sub = |i: usize| row[i].wrapping_sub(if i >= 4 { row[i - 4] } else { 0 });
    let up = |i: usize| row[i].wrapping_sub(prior.get(i).copied().unwrap_or(0));
    let mut scores = [0u32; 3];
    for (i, &byte) in row.iter().enumerate() {
        for (score, residual) in scores.iter_mut().zip([byte, sub(i), up(i)]) {
            *score += u32::from((residual as i8).unsigned_abs());
        }
    }
    let [none, horizontal, vertical] = scores;
    if none <= horizontal.min(vertical) {
        block.push(0);
        block.extend_from_slice(row);
    } else if horizontal <= vertical {
        block.push(1);
        block.extend((0..row.len()).map(sub));
    } else {
        block.push(2);
        block.extend((0..row.len()).map(up));
    }
}

struct Writer<'a> {
    output: &'a mut Vec<u8>,
    pending: u32,
    bits: usize,
}

impl<'a> Writer<'a> {
    fn new(output: &'a mut Vec<u8>) -> Self {
        Self {
            output,
            pending: 0,
            bits: 0,
        }
    }

    fn write(&mut self, value: u16, bits: usize) {
        self.pending |= u32::from(value) << self.bits;
        self.bits += bits;
        while self.bits >= 8 {
            self.output.push(self.pending as u8);
            self.pending >>= 8;
            self.bits -= 8;
        }
    }

    fn align(&mut self) {
        if self.bits != 0 {
            self.write(0, 8 - self.bits);
        }
    }

    fn huffman(&mut self, code: u16, bits: usize) {
        self.write(code.reverse_bits() >> (16 - bits), bits);
    }

    fn symbol(&mut self, symbol: u16) {
        let (code, bits) = match symbol {
            0..=143 => (0x30 + symbol, 8),
            144..=255 => (0x190 + symbol - 144, 9),
            256..=279 => (symbol - 256, 7),
            _ => (0xc0 + symbol - 280, 8),
        };
        self.huffman(code, bits);
    }

    fn match_code(&mut self, length: usize, distance: usize) {
        let code = LENGTH_BASE.partition_point(|&base| base <= length) - 1;
        let extra = match code {
            0..=7 | 28 => 0,
            _ => (code - 4) / 4,
        };
        self.symbol(257 + code as u16);
        self.write((length - LENGTH_BASE[code]) as u16, extra);

        let code = DISTANCE_BASE.partition_point(|&base| base <= distance) - 1;
        self.huffman(code as u16, 5);
        self.write(
            (distance - DISTANCE_BASE[code]) as u16,
            (code / 2).saturating_sub(1),
        );
    }

    fn block(
        &mut self,
        block: &[u8],
        last: bool,
        matches: &mut [u16],
        context: &PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        matches.fill(NO_MATCH);
        let (start, pending, bits) = (self.output.len(), self.pending, self.bits);
        let stored_end = start + (bits + 3).div_ceil(8) + 4 + block.len();
        self.write(u16::from(last) | 2, 3);
        let (mut at, mut check_at) = (0, 0);
        while at < block.len() && self.output.len() < stored_end {
            if at >= check_at {
                context.check_cancelled()?;
                check_at = at + 1024;
            }
            let best = remember(block, at, matches).and_then(|from| {
                let remaining = &block[at..];
                let length = remaining[..remaining.len().min(MAX_MATCH)]
                    .iter()
                    .zip(&block[from..])
                    .take_while(|(a, b)| a == b)
                    .count();
                (length >= 4).then_some((length, at - from))
            });
            if let Some((length, distance)) = best {
                self.match_code(length, distance);
                for index in at + 1..at + length {
                    remember(block, index, matches);
                }
                at += length;
            } else {
                self.symbol(u16::from(block[at]));
                at += 1;
            }
        }
        if at == block.len() {
            self.symbol(256);
            if self.output.len() < stored_end {
                return Ok(());
            }
        }
        self.output.truncate(start);
        self.pending = pending;
        self.bits = bits;
        self.write(u16::from(last), 3);
        self.align();
        let length = block.len() as u16;
        self.output.extend_from_slice(&length.to_le_bytes());
        self.output.extend_from_slice(&(!length).to_le_bytes());
        self.output.extend_from_slice(block);
        Ok(())
    }
}

fn remember(block: &[u8], at: usize, matches: &mut [u16]) -> Option<usize> {
    let word = u32::from_le_bytes(*block[at..].first_chunk::<4>()?);
    let hash = (word.wrapping_mul(0x1e35_a7bd) >> 17) as usize;
    let previous = std::mem::replace(&mut matches[hash], at as u16);
    let from = usize::from(previous);
    (previous != NO_MATCH && at - from <= WINDOW).then_some(from)
}

fn start_chunk(output: &mut Vec<u8>, tag: &[u8; 4], len: u32) -> usize {
    output.extend_from_slice(&len.to_be_bytes());
    let start = output.len();
    output.extend_from_slice(tag);
    start
}

fn finish_chunk(
    output: &mut Vec<u8>,
    start: usize,
    context: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    let mut crc = u32::MAX;
    for block in output[start..].chunks(MAX_BLOCK) {
        context.check_cancelled()?;
        for &byte in block {
            crc = (crc >> 8) ^ CRC_TABLE[usize::from(crc as u8 ^ byte)];
        }
    }
    output.extend_from_slice(&(!crc).to_be_bytes());
    Ok(())
}

struct Adler32 {
    sum: u32,
    weighted: u32,
}

impl Adler32 {
    fn update(&mut self, bytes: &[u8]) {
        for batch in bytes.chunks(4096) {
            for &byte in batch {
                self.sum += u32::from(byte);
                self.weighted += self.sum;
            }
            self.sum %= 65_521;
            self.weighted %= 65_521;
        }
    }
}
