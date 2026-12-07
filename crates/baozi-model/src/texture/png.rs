use baozi_core::PixelFormat;

use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};

use super::invalid;

mod deflate;
use deflate::{BLOCK_LEN, BLOCK_OVERHEAD, Encoder, TRIAL_OVERHEAD, Writer};

const SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
const PNG_LIMIT: u32 = i32::MAX as u32;
const ADLER_MODULUS: u32 = 65_521;
const CHECK_INTERVAL: usize = 4096;

#[derive(Clone, Copy)]
pub(super) enum Format {
    Rgb,
    Rgba,
}

impl Format {
    fn channels(self) -> usize {
        self.pixel_format().channels()
    }

    fn color_type(self) -> u8 {
        match self {
            Self::Rgb => 2,
            Self::Rgba => 6,
        }
    }

    fn pixel_format(self) -> PixelFormat {
        match self {
            Self::Rgb => PixelFormat::Rgb8,
            Self::Rgba => PixelFormat::Rgba8,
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
    output_capacity: usize,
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
        let block_headers = product(filtered_bytes.div_ceil(BLOCK_LEN), BLOCK_OVERHEAD)?;
        let idat = filtered_bytes
            .checked_add(block_headers)
            .and_then(|bytes| bytes.checked_add(6))
            .ok_or_else(overflow)?;
        if idat > PNG_LIMIT as usize {
            return Err(overflow());
        }
        let overhead = SIGNATURE.len() + 13 + 3 * 12;
        Ok(Self {
            width,
            height,
            pixel_bytes,
            format,
            row_bytes,
            filtered_bytes,
            output_capacity: idat + overhead + TRIAL_OVERHEAD,
        })
    }

    pub(super) fn pixel_format(self) -> PixelFormat {
        self.format.pixel_format()
    }

    pub(super) fn encode(
        self,
        pixels: &[u8],
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Vec<u8>, ModelError> {
        if pixels.len() != self.pixel_bytes {
            return Err(invalid(
                "PNG pixel data does not match the dimensions and format",
            ));
        }
        control.check()?;
        ledger.charge_bake_work(self.filtered_bytes)?;
        let block_len = self.filtered_bytes.min(BLOCK_LEN);
        let scratch = block_len + Encoder::scratch_bytes(block_len);
        ledger.charge_texture_scratch(self.output_capacity + scratch)?;
        let png = self.write_png(pixels, block_len, ledger, control);
        ledger.release_texture_bytes(scratch);

        // SharedBytes retains the Vec allocation. Bill the overlap while copying
        // from the worst-case output buffer into the exact delivery allocation.
        let compact = png.and_then(|png| {
            ledger.charge_texture_scratch(png.len())?;
            let result = copy_bytes(&png, control);
            ledger.release_texture_bytes(png.len());
            result
        });
        ledger.release_texture_bytes(self.output_capacity);
        compact
    }

    fn write_png(
        self,
        pixels: &[u8],
        block_len: usize,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Vec<u8>, ModelError> {
        let mut output = buffer(self.output_capacity)?;
        output.extend_from_slice(SIGNATURE);
        let ihdr = start_chunk(&mut output, b"IHDR", 13);
        output.extend_from_slice(&self.width.to_be_bytes());
        output.extend_from_slice(&self.height.to_be_bytes());
        output.extend_from_slice(&[8, self.format.color_type(), 0, 0, 0]);
        finish_chunk(&mut output, ihdr, control)?;

        let idat = start_chunk(&mut output, b"IDAT", 0);
        output.extend_from_slice(&[0x78, 0x01]);
        let mut adler = Adler32 {
            sum: 1,
            weighted: 0,
        };
        let mut writer = Writer::new(&mut output);
        let mut encoder = Encoder::new(block_len)?;
        let mut block = buffer(block_len)?;
        let mut remaining = self.filtered_bytes;
        let channels = self.format.channels();
        let mut previous = &[][..];
        for row in pixels.chunks_exact(self.row_bytes) {
            let filter = Filter::select(row, previous, channels, control)?;
            let mut bytes =
                std::iter::once(filter as u8).chain(row.iter().enumerate().map(|(x, &value)| {
                    value.wrapping_sub(filter.predict(row, previous, channels, x))
                }));
            let mut row_left = self.row_bytes + 1;
            while row_left != 0 {
                control.check()?;
                let count = row_left.min(block_len - block.len()).min(CHECK_INTERVAL);
                block.extend(bytes.by_ref().take(count));
                remaining -= count;
                row_left -= count;
                if block.len() == block_len || remaining == 0 {
                    encoder.block(&block, remaining == 0, &mut writer, ledger, control)?;
                    adler.update(&block);
                    block.clear();
                }
            }
            previous = row;
        }
        writer.align();
        output.extend_from_slice(&adler.finish().to_be_bytes());
        let idat_length = (output.len() - idat - 4) as u32;
        output[idat - 4..idat].copy_from_slice(&idat_length.to_be_bytes());
        finish_chunk(&mut output, idat, control)?;

        let iend = start_chunk(&mut output, b"IEND", 0);
        finish_chunk(&mut output, iend, control)?;
        debug_assert_eq!(output.capacity(), self.output_capacity);
        Ok(output)
    }
}

#[derive(Clone, Copy)]
enum Filter {
    None = 0,
    Sub = 1,
    Up = 2,
}

impl Filter {
    fn select(
        row: &[u8],
        previous: &[u8],
        channels: usize,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        let mut scores = [0u64; 3];
        for (x, &value) in row.iter().enumerate() {
            if x.is_multiple_of(CHECK_INTERVAL) {
                control.check()?;
            }
            let sub = value.wrapping_sub(Self::Sub.predict(row, previous, channels, x));
            let up = value.wrapping_sub(Self::Up.predict(row, previous, channels, x));
            for (score, residual) in scores.iter_mut().zip([value, sub, up]) {
                *score += u64::from((residual as i8).unsigned_abs());
            }
        }
        let [none, sub, up] = scores;
        Ok(if none <= sub.min(up) {
            Self::None
        } else if sub <= up {
            Self::Sub
        } else {
            Self::Up
        })
    }

    fn predict(self, row: &[u8], previous: &[u8], channels: usize, x: usize) -> u8 {
        match self {
            Self::Sub if x >= channels => row[x - channels],
            Self::Up if !previous.is_empty() => previous[x],
            _ => 0,
        }
    }
}

fn copy_bytes(bytes: &[u8], control: CsgControl<'_>) -> Result<Vec<u8>, ModelError> {
    let mut output = buffer(bytes.len())?;
    for batch in bytes.chunks(BLOCK_LEN) {
        control.check()?;
        output.extend_from_slice(batch);
    }
    Ok(output)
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
    for batch in output[start..].chunks(BLOCK_LEN) {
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
mod test_decode;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ModelBudget;
    use test_decode::{BlockKind, decode_png};

    #[test]
    fn fixed_blocks_surround_a_stored_block_of_incompressible_pixels() {
        let layout = Layout::new(256, 192, Format::Rgba).unwrap();
        let mut pixels = vec![88; layout.pixel_bytes];
        let mut seed = 0x6531_c197_u32;
        for byte in &mut pixels[64 * layout.row_bytes..128 * layout.row_bytes] {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            *byte = seed as u8;
        }
        let mut ledger = ModelLedger::new(&ModelBudget::default());
        let control = CsgControl::default();
        let png = layout.encode(&pixels, &mut ledger, control).unwrap();
        let decoded = decode_png(&png).unwrap();
        assert_eq!(decoded.pixels, pixels);
        assert_eq!(
            decoded.blocks[..3],
            [BlockKind::Fixed, BlockKind::Stored, BlockKind::Fixed]
        );
        assert!(png.len() < 2 * BLOCK_LEN);
        assert_eq!(png.capacity(), png.len());
        assert_eq!(ledger.usage().texture_bytes, 0);
        assert_eq!(layout.encode(&pixels, &mut ledger, control).unwrap(), png);
    }

    #[test]
    fn encoder_releases_scratch_when_match_work_exceeds_the_budget() {
        let layout = Layout::new(16, 16, Format::Rgba).unwrap();
        let mut ledger = ModelLedger::new(&ModelBudget::default());
        ledger.charge_texture_scratch(layout.pixel_bytes).unwrap();
        ledger
            .charge_bake_work(ledger.max_bake_compute_units() - layout.filtered_bytes)
            .unwrap();
        let error = layout
            .encode(
                &vec![0; layout.pixel_bytes],
                &mut ledger,
                CsgControl::default(),
            )
            .unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
        assert!(error.message.contains("bake compute units"));
        let usage = ledger.usage();
        assert_eq!(usage.texture_bytes, layout.pixel_bytes);
        assert_eq!(usage.memory_bytes, layout.pixel_bytes);
        assert!(usage.peak_texture_bytes > usage.texture_bytes);
    }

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
        let mut ledger = ModelLedger::new(&ModelBudget::default());
        for wrong_length in [0, layout.pixel_bytes - 1, layout.pixel_bytes + 1] {
            let err = layout
                .encode(&vec![0; wrong_length], &mut ledger, CsgControl::default())
                .unwrap_err();
            assert_eq!(err.kind, ModelErrorKind::InvalidRecipe);
        }
    }
}
