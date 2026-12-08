use crate::{PassContext, PostProcessError};

use super::super::vertex_map::reserved;

const SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
const RGBA8: &[u8; 5] = &[8, 6, 0, 0, 0];
const STORED_LIMIT: usize = u16::MAX as usize;

pub(super) fn encode(
    [width, height]: [usize; 2],
    pixels: &[u8],
    context: &PassContext<'_>,
) -> Result<Vec<u8>, PostProcessError> {
    let row_bytes = width * 4;
    let rows_per_block = STORED_LIMIT / (row_bytes + 1);
    let zlib_len = 6 + height * (row_bytes + 1) + height.div_ceil(rows_per_block) * 5;
    let mut output = reserved(57 + zlib_len)?;
    output.extend_from_slice(SIGNATURE);
    let ihdr = start_chunk(&mut output, b"IHDR", 13);
    output.extend_from_slice(&(width as u32).to_be_bytes());
    output.extend_from_slice(&(height as u32).to_be_bytes());
    output.extend_from_slice(RGBA8);
    finish_chunk(&mut output, ihdr, context)?;

    let idat = start_chunk(&mut output, b"IDAT", zlib_len as u32);
    output.extend_from_slice(&[0x78, 0x01]);
    let mut adler = Adler32::new();
    let mut blocks = pixels.chunks(rows_per_block * row_bytes).peekable();
    while let Some(block) = blocks.next() {
        context.check_cancelled()?;
        let len = (block.len() / row_bytes * (row_bytes + 1)) as u16;
        output.push(u8::from(blocks.peek().is_none()));
        output.extend_from_slice(&len.to_le_bytes());
        output.extend_from_slice(&(!len).to_le_bytes());
        let start = output.len();
        for row in block.chunks_exact(row_bytes) {
            output.push(0);
            output.extend_from_slice(row);
        }
        adler.update(&output[start..]);
    }
    output.extend_from_slice(&adler.finish().to_be_bytes());
    finish_chunk(&mut output, idat, context)?;
    let iend = start_chunk(&mut output, b"IEND", 0);
    finish_chunk(&mut output, iend, context)?;
    Ok(output)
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
    for block in output[start..].chunks(STORED_LIMIT) {
        context.check_cancelled()?;
        for &byte in block {
            crc = (crc >> 8) ^ CRC_TABLE[usize::from(crc as u8 ^ byte)];
        }
    }
    output.extend_from_slice(&(!crc).to_be_bytes());
    Ok(())
}

const CRC_TABLE: [u32; 256] = {
    let mut table = [0; 256];
    let mut index = 0;
    while index < table.len() {
        let mut crc = index as u32;
        let mut bit = 0;
        while bit < 8 {
            let polynomial = if crc & 1 == 0 { 0 } else { 0xedb8_8320 };
            crc = (crc >> 1) ^ polynomial;
            bit += 1;
        }
        table[index] = crc;
        index += 1;
    }
    table
};

struct Adler32 {
    sum: u32,
    weighted: u32,
}

impl Adler32 {
    fn new() -> Self {
        Self {
            sum: 1,
            weighted: 0,
        }
    }

    fn update(&mut self, bytes: &[u8]) {
        const MODULUS: u32 = 65_521;
        for batch in bytes.chunks(5_552) {
            for &byte in batch {
                self.sum += u32::from(byte);
                self.weighted += self.sum;
            }
            self.sum %= MODULUS;
            self.weighted %= MODULUS;
        }
    }

    fn finish(self) -> u32 {
        (self.weighted << 16) | self.sum
    }
}
