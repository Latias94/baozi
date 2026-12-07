use crate::budget::{overflow, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};

use super::invalid;

const SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
const MAX_DEFLATE_BLOCK: usize = u16::MAX as usize;
const PNG_LIMIT: u32 = i32::MAX as u32;
const ADLER_MODULUS: u32 = 65_521;
// Signature, IHDR, IDAT header and zlib header. The first stored block follows.
const STORED_BLOCKS: usize = 8 + 12 + 13 + 8 + 2;
const STORED_HEADER: usize = 5;

#[derive(Clone, Copy)]
pub(super) enum Format {
    Rgb,
    Rgba,
}

impl Format {
    fn channels(self) -> usize {
        match self {
            Self::Rgb => 3,
            Self::Rgba => 4,
        }
    }

    fn color_type(self) -> u8 {
        match self {
            Self::Rgb => 2,
            Self::Rgba => 6,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Layout {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) pixel_bytes: usize,
    format: Format,
    row_bytes: usize,
    filtered_bytes: usize,
    idat_bytes: u32,
    pub(super) png_bytes: usize,
}

impl Layout {
    pub(super) fn new(width: u32, height: u32, format: Format) -> Result<Self, ModelError> {
        if width == 0 || height == 0 {
            return Err(invalid("PNG dimensions must be nonzero"));
        }
        if width.max(height) > PNG_LIMIT {
            return Err(overflow());
        }
        let columns = usize::try_from(width).map_err(|_| overflow())?;
        let rows = usize::try_from(height).map_err(|_| overflow())?;
        let row_bytes = product(columns, format.channels())?;
        let pixel_bytes = product(row_bytes, rows)?;
        let filtered_bytes = product(row_bytes.checked_add(1).ok_or_else(overflow)?, rows)?;
        let block_headers = product(filtered_bytes.div_ceil(MAX_DEFLATE_BLOCK), 5)?;
        let idat = filtered_bytes
            .checked_add(block_headers)
            .and_then(|bytes| bytes.checked_add(6))
            .ok_or_else(overflow)?;
        let idat_bytes = u32::try_from(idat)
            .ok()
            .filter(|&bytes| bytes <= PNG_LIMIT)
            .ok_or_else(overflow)?;
        let overhead = SIGNATURE.len() + 13 + 3 * 12;
        let png_bytes = idat.checked_add(overhead).ok_or_else(overflow)?;
        Ok(Self {
            width,
            height,
            pixel_bytes,
            format,
            row_bytes,
            filtered_bytes,
            idat_bytes,
            png_bytes,
        })
    }

    pub(super) fn working_bytes(self) -> Result<usize, ModelError> {
        self.pixel_bytes
            .checked_add(self.filtered_bytes)
            .and_then(|bytes| bytes.checked_add(self.png_bytes))
            .ok_or_else(overflow)
    }

    pub(super) fn encode(
        self,
        pixels: &[u8],
        control: CsgControl<'_>,
    ) -> Result<Vec<u8>, ModelError> {
        if pixels.len() != self.pixel_bytes {
            return Err(invalid(
                "PNG pixel data does not match the dimensions and format",
            ));
        }
        control.check()?;
        let mut filtered = buffer(self.filtered_bytes)?;
        for (index, row) in pixels.chunks_exact(self.row_bytes).enumerate() {
            if index.is_multiple_of(256) {
                control.check()?;
            }
            filtered.push(0);
            filtered.extend_from_slice(row);
        }

        let mut output = buffer(self.png_bytes)?;
        output.extend_from_slice(SIGNATURE);
        let ihdr = start_chunk(&mut output, b"IHDR", 13);
        output.extend_from_slice(&self.width.to_be_bytes());
        output.extend_from_slice(&self.height.to_be_bytes());
        output.extend_from_slice(&[8, self.format.color_type(), 0, 0, 0]);
        finish_chunk(&mut output, ihdr, control)?;

        let idat = start_chunk(&mut output, b"IDAT", self.idat_bytes);
        output.extend_from_slice(&[0x78, 0x01]);
        let mut adler = Adler32 {
            sum: 1,
            weighted: 0,
        };
        let mut blocks = filtered.chunks(MAX_DEFLATE_BLOCK).peekable();
        while let Some(block) = blocks.next() {
            control.check()?;
            let length = block.len() as u16;
            output.push(u8::from(blocks.peek().is_none()));
            output.extend_from_slice(&length.to_le_bytes());
            output.extend_from_slice(&(!length).to_le_bytes());
            output.extend_from_slice(block);
            adler.update(block);
        }
        output.extend_from_slice(&adler.finish().to_be_bytes());
        finish_chunk(&mut output, idat, control)?;

        let iend = start_chunk(&mut output, b"IEND", 0);
        finish_chunk(&mut output, iend, control)?;
        debug_assert_eq!(output.len(), self.png_bytes);
        Ok(output)
    }
}

/// Random access to PNGs produced by `Layout::encode`. The model knows which
/// images it generated, so it can sample them without a second raster allocation.
pub(super) struct StoredPixels<'a> {
    bytes: &'a [u8],
    layout: Layout,
}

impl<'a> StoredPixels<'a> {
    pub(super) fn new(bytes: &'a [u8]) -> Option<Self> {
        let header = bytes.get(..STORED_BLOCKS)?;
        let width = u32::from_be_bytes(header[16..20].try_into().ok()?);
        let height = u32::from_be_bytes(header[20..24].try_into().ok()?);
        let format = match header[25] {
            2 => Format::Rgb,
            6 => Format::Rgba,
            _ => return None,
        };
        let layout = Layout::new(width, height, format).ok()?;
        (bytes.len() == layout.png_bytes && header.starts_with(SIGNATURE))
            .then_some(Self { bytes, layout })
    }

    pub(super) fn dimensions(&self) -> [usize; 2] {
        [self.layout.width as usize, self.layout.height as usize]
    }

    pub(super) fn pixel(&self, x: usize, y: usize) -> [f32; 4] {
        let channels = self.layout.format.channels();
        let filtered = y * (1 + self.layout.row_bytes) + 1 + x * channels;
        let mut rgba = [1.0; 4];
        for (channel, value) in rgba[..channels].iter_mut().enumerate() {
            let offset = filtered + channel;
            let block = offset / MAX_DEFLATE_BLOCK;
            *value =
                f32::from(self.bytes[STORED_BLOCKS + (block + 1) * STORED_HEADER + offset]) / 255.0;
        }
        rgba
    }
}

pub(super) fn buffer(bytes: usize) -> Result<Vec<u8>, ModelError> {
    let mut buffer = Vec::new();
    buffer
        .try_reserve_exact(bytes)
        .map_err(|error| ModelError::new(ModelErrorKind::BudgetExceeded, error.to_string()))?;
    Ok(buffer)
}

fn start_chunk(output: &mut Vec<u8>, tag: &[u8; 4], len: u32) -> usize {
    output.extend_from_slice(&len.to_be_bytes());
    let covered = output.len();
    output.extend_from_slice(tag);
    covered
}

fn finish_chunk(
    output: &mut Vec<u8>,
    start: usize,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    let mut crc = u32::MAX;
    for batch in output[start..].chunks(MAX_DEFLATE_BLOCK) {
        control.check()?;
        for &byte in batch {
            crc = (crc >> 8) ^ CRC_TABLE[((crc as u8) ^ byte) as usize];
        }
    }
    output.extend_from_slice(&(!crc).to_be_bytes());
    Ok(())
}

const CRC_TABLE: [u32; 256] = {
    let mut table = [0; 256];
    let mut index = 0;
    while index < table.len() {
        let mut remainder = index as u32;
        let mut bit = 0;
        while bit < 8 {
            let polynomial = if remainder & 1 == 0 { 0 } else { 0xedb8_8320 };
            remainder = (remainder >> 1) ^ polynomial;
            bit += 1;
        }
        table[index] = remainder;
        index += 1;
    }
    table
};

struct Adler32 {
    sum: u32,
    weighted: u32,
}

impl Adler32 {
    fn update(&mut self, bytes: &[u8]) {
        for batch in bytes.chunks(5_552) {
            for &byte in batch {
                self.sum += u32::from(byte);
                self.weighted += self.sum;
            }
            self.sum %= ADLER_MODULUS;
            self.weighted %= ADLER_MODULUS;
        }
    }

    fn finish(self) -> u32 {
        (self.weighted << 16) | self.sum
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_zero_dimensions_png_limits_and_truncated_pixel_rows() {
        for (width, height, kind) in [
            (0, 1, ModelErrorKind::InvalidRecipe),
            (1, 0, ModelErrorKind::InvalidRecipe),
            (u32::MAX, 1, ModelErrorKind::BudgetExceeded),
            (1, PNG_LIMIT, ModelErrorKind::BudgetExceeded),
            (PNG_LIMIT, PNG_LIMIT, ModelErrorKind::BudgetExceeded),
        ] {
            assert_eq!(
                Layout::new(width, height, Format::Rgba).err().unwrap().kind,
                kind
            );
        }
        let layout = Layout::new(4, 3, Format::Rgb).unwrap();
        for wrong_length in [0, layout.pixel_bytes - 1, layout.pixel_bytes + 1] {
            let err = layout
                .encode(&vec![0; wrong_length], CsgControl::default())
                .unwrap_err();
            assert_eq!(err.kind, ModelErrorKind::InvalidRecipe);
        }
    }
}
