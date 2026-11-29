use baozi_postprocess::PostProcessError;

use crate::{DecodeLimits, Dimensions};

use super::{BLOCK_BYTES, BLOCK_SIDE};

const IDENTIFIER: &[u8; 12] = b"\xabKTX 20\xbb\r\n\x1a\n";
const HEADER_BYTES: usize = 80;
const LEVEL_INDEX_BYTES: usize = 24;
const DFD_BYTES: usize = 44;

#[derive(Clone, Copy)]
pub(super) struct Level {
    pub(super) size: Dimensions,
    offset: usize,
    length: usize,
}

impl Level {
    pub(super) fn data_mut(self, output: &mut [u8]) -> &mut [u8] {
        &mut output[self.offset..][..self.length]
    }
}

pub(super) struct Layout {
    levels: [Level; u32::BITS as usize],
    level_count: usize,
    byte_len: usize,
}

impl Layout {
    pub(super) fn new(
        base: Dimensions,
        limits: DecodeLimits,
        mipmaps: bool,
        output_limit: usize,
    ) -> Result<Self, PostProcessError> {
        let budget_error = || {
            PostProcessError::invalid(format!(
                "KTX2 exceeds the remaining output budget of {output_limit} bytes"
            ))
        };
        let level_count = if mipmaps {
            base.width.max(base.height).ilog2() as usize + 1
        } else {
            1
        };
        let empty = Level {
            size: base,
            offset: 0,
            length: 0,
        };
        let mut levels = [empty; u32::BITS as usize];
        let mut offset = (HEADER_BYTES + level_count * LEVEL_INDEX_BYTES + DFD_BYTES)
            .next_multiple_of(BLOCK_BYTES);

        for (index, level) in levels[..level_count].iter_mut().enumerate().rev() {
            let width = (base.width >> index).max(1);
            let height = (base.height >> index).max(1);
            let blocks_wide = width.div_ceil(BLOCK_SIDE) as usize;
            let blocks_high = height.div_ceil(BLOCK_SIDE) as usize;
            let length = blocks_wide
                .checked_mul(blocks_high)
                .and_then(|count| count.checked_mul(BLOCK_BYTES))
                .ok_or_else(budget_error)?;
            *level = Level {
                size: limits.dimensions(width, height)?,
                offset,
                length,
            };
            offset = offset
                .checked_add(length)
                .filter(|&end| end <= output_limit && end <= isize::MAX as usize)
                .ok_or_else(budget_error)?;
        }
        Ok(Self {
            levels,
            level_count,
            byte_len: offset,
        })
    }

    pub(super) fn levels(&self) -> &[Level] {
        &self.levels[..self.level_count]
    }

    pub(super) fn byte_len(&self) -> usize {
        self.byte_len
    }

    pub(super) fn write_header(&self, output: &mut [u8], srgb: bool, has_alpha: bool) {
        let base = self.levels[0].size;
        let dfd_offset = HEADER_BYTES + self.level_count * LEVEL_INDEX_BYTES;
        output[..IDENTIFIER.len()].copy_from_slice(IDENTIFIER);
        let header = [
            0,
            1,
            base.width,
            base.height,
            0,
            0,
            1,
            self.level_count as u32,
            0,
            dfd_offset as u32,
            DFD_BYTES as u32,
        ];
        for (field, value) in output[12..56].as_chunks_mut::<4>().0.iter_mut().zip(header) {
            field.copy_from_slice(&value.to_le_bytes());
        }

        let index = &mut output[HEADER_BYTES..dfd_offset];
        for (entry, level) in index
            .as_chunks_mut::<LEVEL_INDEX_BYTES>()
            .0
            .iter_mut()
            .zip(self.levels())
        {
            let length = (level.length as u64).to_le_bytes();
            entry[..8].copy_from_slice(&(level.offset as u64).to_le_bytes());
            entry[8..16].copy_from_slice(&length);
            entry[16..24].copy_from_slice(&length);
        }
        write_dfd(&mut output[dfd_offset..][..DFD_BYTES], srgb, has_alpha);
    }
}

fn write_dfd(dfd: &mut [u8], srgb: bool, has_alpha: bool) {
    const UASTC_MODEL: u8 = 166;
    let (primaries, transfer) = if srgb { (1, 2) } else { (0, 1) };
    let channel = if has_alpha { 3 } else { 0 };
    dfd[..4].copy_from_slice(&(DFD_BYTES as u32).to_le_bytes());
    dfd[8..10].copy_from_slice(&2u16.to_le_bytes());
    dfd[10..12].copy_from_slice(&((DFD_BYTES - 4) as u16).to_le_bytes());
    dfd[12..16].copy_from_slice(&[UASTC_MODEL, primaries, transfer, 0]);
    dfd[16..20].copy_from_slice(&[BLOCK_SIDE as u8 - 1, BLOCK_SIDE as u8 - 1, 0, 0]);
    dfd[20] = BLOCK_BYTES as u8;
    dfd[30] = (BLOCK_BYTES * 8 - 1) as u8;
    dfd[31] = channel;
    dfd[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
}
