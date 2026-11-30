use baozi_postprocess::PostProcessError;

use crate::{DecodeLimits, Dimensions};

pub(super) struct Frame<'a> {
    pub(super) dimensions: Dimensions,
    pub(super) components: &'a [[u8; 3]],
    pub(super) layout: ScanLayout,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ScanLayout {
    Sequential,
    SeparateScans,
    Progressive,
}

impl Frame<'_> {
    pub(super) fn check_decode_budget(
        &self,
        limits: DecodeLimits,
        output_bpp: usize,
    ) -> Result<usize, PostProcessError> {
        const BLOCK_SIDE: usize = 8;
        const BLOCK_BYTES: usize = BLOCK_SIDE * BLOCK_SIDE * size_of::<i16>();

        let samples = || {
            self.components
                .iter()
                .map(|&[_, sampling, _]| (usize::from(sampling >> 4), usize::from(sampling & 15)))
        };
        let (max_h, max_v) = samples().fold((1, 1), |(max_h, max_v), (h, v)| {
            (max_h.max(h), max_v.max(v))
        });
        let interleaved = max_h > 1 || max_v > 1;
        let width = self.dimensions.width as usize;
        let height = self.dimensions.height as usize;
        if (!interleaved || self.components.len() == 1 || self.layout == ScanLayout::Progressive)
            && width.max(height) > usize::from(u16::MAX - 7)
        {
            return Err(super::Format::Jpeg
                .invalid("dimensions exceed the decoder's block alignment range"));
        }
        let mcu_columns = width.div_ceil(BLOCK_SIDE * max_h);
        let mcu_rows = height.div_ceil(BLOCK_SIDE * max_v);

        let mut row_samples = 0;
        let mut seen_h = 1;
        let mut blocks_per_mcu = 0;
        let luma_sampling = self.components[0][1];
        let doubled_chroma = luma_sampling >> 4 == 2 || luma_sampling & 15 == 2;
        for (index, (h, v)) in samples().enumerate() {
            blocks_per_mcu += h * v;
            seen_h = seen_h.max(h);
            let component_stride = width.div_ceil(BLOCK_SIDE * seen_h) * BLOCK_SIDE * h;
            row_samples += component_stride * v * BLOCK_SIDE;
            if interleaved {
                let ratio = (max_h / h) * (max_v / v);
                let upsample_rows = if index != 0 && doubled_chroma && (h > 1 || v > 1) {
                    2 * BLOCK_SIDE
                } else {
                    BLOCK_SIDE
                };
                row_samples += component_stride * (2 * v + ratio * (v + upsample_rows));
                if index == 0 {
                    let scratch_rows = 1 + usize::from(self.layout == ScanLayout::SeparateScans);
                    row_samples += component_stride * scratch_rows;
                }
            }
        }
        let planes = if self.layout != ScanLayout::Sequential {
            mcu_columns
                .checked_mul(mcu_rows)
                .and_then(|count| count.checked_mul(blocks_per_mcu * BLOCK_BYTES))
                .ok_or_else(|| limits.pixel_limit())?
        } else {
            0
        };
        let output = limits.pixel_bytes(self.dimensions, output_bpp)?;
        let decode_peak = planes
            .checked_add(row_samples * size_of::<i16>())
            .and_then(|bytes| bytes.checked_add(output))
            .ok_or_else(|| limits.pixel_limit())?;
        let conversion_peak = limits.pixel_bytes(self.dimensions, output_bpp + 4)?;
        limits.check_pixel_bytes(decode_peak.max(conversion_peak))?;
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progressive_subsampling_checks_backend_alignment_width() {
        let width = u32::from(u16::MAX);
        let limits = DecodeLimits {
            max_dimension: width,
            ..DecodeLimits::default()
        };
        let frame = Frame {
            dimensions: limits.dimensions(width, 8).unwrap(),
            components: &[[1, 0x22, 0], [2, 0x11, 0], [3, 0x11, 0]],
            layout: ScanLayout::Progressive,
        };
        let error = frame.check_decode_budget(limits, 3).unwrap_err();
        assert!(error.to_string().contains("block alignment range"));
    }
}
