use baozi_postprocess::PostProcessError;
use zune_jpeg::zune_core::colorspace::ColorSpace;

use super::{DecodeContext, Format};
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
    pub(super) fn check_decoder_layout(
        &self,
        dimensions: Option<(usize, usize)>,
        frame_info: Option<(usize, bool)>,
        input_colorspace: Option<ColorSpace>,
    ) -> Result<(), PostProcessError> {
        let expected_dimensions = (
            self.dimensions.width as usize,
            self.dimensions.height as usize,
        );
        let components = self.components.len();
        let progressive = self.layout == ScanLayout::Progressive;
        let matches_color = matches!(
            (components, input_colorspace),
            (1, Some(ColorSpace::Luma))
                | (
                    3,
                    Some(ColorSpace::RGB | ColorSpace::YCbCr | ColorSpace::CMYK)
                )
                | (4, Some(ColorSpace::CMYK | ColorSpace::YCCK))
        );
        if dimensions != Some(expected_dimensions)
            || frame_info != Some((components, progressive))
            || !matches_color
        {
            return Err(Format::Jpeg.invalid("decoder header disagrees with JPEG preflight"));
        }
        Ok(())
    }

    pub(super) fn check_decode_budget(
        &self,
        limits: DecodeLimits,
        output_bpp: usize,
        metadata_bytes: usize,
    ) -> Result<usize, PostProcessError> {
        const BLOCK_SIDE: usize = 8;
        const BLOCK_BYTES: usize = BLOCK_SIDE * BLOCK_SIDE * size_of::<i16>();

        let samples = || {
            self.components
                .iter()
                .map(|&[_, sampling, _]| (usize::from(sampling >> 4), usize::from(sampling & 15)))
        };
        let (max_h, max_v) = samples().next().unwrap();
        let interleaved = max_h > 1 || max_v > 1;
        let width = self.dimensions.width as usize;
        let height = self.dimensions.height as usize;
        if (!interleaved || self.components.len() == 1 || self.layout == ScanLayout::Progressive)
            && width.max(height) > usize::from(u16::MAX - 7)
        {
            return Err(
                Format::Jpeg.invalid("dimensions exceed the decoder's block alignment range")
            );
        }
        let mcu_columns = width.div_ceil(BLOCK_SIDE * max_h);
        let mcu_rows = height.div_ceil(BLOCK_SIDE * max_v);

        let mut row_samples = 0;
        let mut blocks_per_mcu = 0;
        let doubled_chroma = max_h == 2 || max_v == 2;
        for (index, (h, v)) in samples().enumerate() {
            blocks_per_mcu += h * v;
            let component_stride = mcu_columns * BLOCK_SIDE * h;
            row_samples += component_stride * v * BLOCK_SIDE;
            if interleaved {
                let ratio = (max_h / h) * (max_v / v);
                let mut upsample_rows =
                    (1 + usize::from(index != 0 && doubled_chroma && (h > 1 || v > 1)))
                        * BLOCK_SIDE;
                if (max_h / h, max_v / v) == (2, 1) {
                    upsample_rows = upsample_rows.max(v * BLOCK_SIDE);
                }
                row_samples += component_stride * (2 * v + ratio * (v + upsample_rows));
                if index == 0 {
                    let scratch_rows = match self.layout {
                        ScanLayout::Progressive => 1,
                        ScanLayout::Sequential => BLOCK_SIDE,
                        ScanLayout::SeparateScans => BLOCK_SIDE + 1,
                    };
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
            .and_then(|bytes| bytes.checked_add(metadata_bytes))
            .ok_or_else(|| limits.pixel_limit())?;
        let conversion_peak = limits.pixel_bytes(self.dimensions, output_bpp + 4)?;
        limits.check_pixel_bytes(decode_peak.max(conversion_peak))?;
        Ok(output)
    }
}

pub(super) fn check_sampling(components: &[[u8; 3]]) -> Result<(), PostProcessError> {
    let factors = |sampling: u8| (sampling >> 4, sampling & 15);
    let (first_h, first_v) = factors(components[0][1]);
    let mut blocks = 0;
    for &[_, sampling, _] in components {
        let (horizontal, vertical) = factors(sampling);
        if horizontal > first_h || vertical > first_v {
            return Err(
                Format::Jpeg.invalid("first component must have the largest sampling factors")
            );
        }
        blocks += horizontal * vertical;
    }
    if components.len() > 1 && blocks > 10 {
        return Err(Format::Jpeg.invalid("more than 10 blocks per interleaved MCU"));
    }
    Ok(())
}

pub(super) fn check_adobe_transform(
    transform: Option<u8>,
    components: usize,
) -> Result<(), PostProcessError> {
    if !matches!(
        (transform, components),
        (None, _) | (Some(0), 3 | 4) | (Some(1), 3) | (Some(2), 4)
    ) {
        return Err(Format::Jpeg.invalid("Adobe color transform does not match component count"));
    }
    Ok(())
}

const EXTENDED_XMP: &[u8] = b"http://ns.adobe.com/xmp/extension/\0";
const XMP: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const GAIN_MAP: &[u8] = b"urn:iso:std:iso:ts:21496:-1\0";
const IPTC: &[u8] = b"Photoshop 3.0\0";
const MAX_XMP_SEGMENTS: usize = 32;
const MAX_MARKERS_WITH_XMP: usize = 4096;
const MAX_METADATA_WORK_BYTES: usize = 4 * 1024 * 1024;
pub(super) const MAX_PROGRESSIVE_SCANS: usize = 100;

#[derive(Default)]
pub(super) struct MetadataWork {
    markers: usize,
    xmp_segments: usize,
    retained_bytes: usize,
    max_peek: usize,
}

impl MetadataWork {
    pub(super) fn record(&mut self, marker: u8, data: &[u8]) {
        self.markers += 1;
        let (retained, prefix_peek) = match marker {
            0xe1 => {
                let extended = data.starts_with(EXTENDED_XMP);
                self.xmp_segments += usize::from(extended);
                (
                    extended || data.starts_with(b"Exif\0\0") || data.starts_with(XMP),
                    EXTENDED_XMP.len(),
                )
            }
            0xe2 => (
                data.starts_with(b"ICC_PROFILE\0")
                    || data.starts_with(GAIN_MAP)
                    || data.starts_with(b"MPF\0"),
                GAIN_MAP.len(),
            ),
            0xed => (data.starts_with(IPTC), IPTC.len()),
            0xee => (false, 5),
            _ => (false, 0),
        };
        let peek = if retained {
            data.len()
        } else if marker == 0xee {
            prefix_peek
        } else {
            prefix_peek.min(data.len())
        };
        self.max_peek = self.max_peek.max(peek);
        if retained {
            // Allow for the decoder's segment storage, XMP reassembly, and its owned info clone.
            const ENTRY_BYTES: usize = 64;
            self.retained_bytes = self
                .retained_bytes
                .saturating_add(2 * (data.len() + ENTRY_BYTES));
        }
    }

    pub(super) fn checked_bytes(&self) -> Result<usize, PostProcessError> {
        // The decoder revisits outstanding Extended XMP chunks at each header marker.
        // Bound the repeat work and the retained segment bytes before entering it.
        if self.xmp_segments > MAX_XMP_SEGMENTS
            || (self.xmp_segments > 0 && self.markers > MAX_MARKERS_WITH_XMP)
        {
            return Err(
                Format::Jpeg.invalid("extended XMP exceeds the pixel decoder's metadata limit")
            );
        }
        const PEEK_BUFFER_FACTOR: usize = 3;
        let work = self
            .max_peek
            .checked_mul(PEEK_BUFFER_FACTOR)
            .and_then(|peek_work| self.retained_bytes.checked_add(peek_work))
            .ok_or_else(|| {
                Format::Jpeg.invalid("retained metadata exceeds the pixel decoder's metadata limit")
            })?;
        if work > MAX_METADATA_WORK_BYTES {
            return Err(Format::Jpeg
                .invalid("retained metadata exceeds the pixel decoder's metadata limit"));
        }
        Ok(work)
    }
}

pub(super) fn check_scan_markers(
    mut data: &[u8],
    frame: &Frame<'_>,
    request: DecodeContext<'_>,
    metadata: &mut MetadataWork,
) -> Result<(), PostProcessError> {
    const CHECKPOINT_BYTES: usize = 16 * 1024;
    let malformed = || Format::Jpeg.invalid("malformed marker in scan data");
    let mut remaining_scans = match frame.layout {
        ScanLayout::Sequential => 0,
        ScanLayout::SeparateScans => frame.components.len() - 1,
        ScanLayout::Progressive => MAX_PROGRESSIVE_SCANS - 1,
    };
    while !data.is_empty() {
        request.check_cancelled()?;
        let window = data.get(..CHECKPOINT_BYTES).unwrap_or(data);
        let Some(start) = window.iter().position(|&byte| byte == 0xff) else {
            data = &data[window.len()..];
            continue;
        };
        data = &data[start + 1..];
        while let [0xff, rest @ ..] = data {
            data = rest;
        }
        if data.is_empty() {
            return Ok(());
        }
        let (&marker, rest) = data.split_first().ok_or_else(malformed)?;
        if matches!(marker, 0x00 | 0xd0..=0xd7) {
            data = rest;
            continue;
        }
        let length = usize::from(u16::from_be_bytes(
            rest.first_chunk().copied().ok_or_else(malformed)?,
        ));
        let segment = rest.get(2..length).ok_or_else(malformed)?;
        metadata.record(marker, segment);
        match marker {
            0xe0 if length == 6 => {
                return Err(Format::Jpeg.invalid("unsupported APP0 segment length"));
            }
            0xee if segment.starts_with(b"Adobe") => {
                return Err(Format::Jpeg.invalid("Adobe color transform must precede scan data"));
            }
            0xda => {
                remaining_scans = remaining_scans.checked_sub(1).ok_or_else(|| {
                    Format::Jpeg.invalid("scan count exceeds the limit for this frame layout")
                })?;
            }
            0xc4 | 0xdb | 0xdd | 0xe0..=0xef | 0xfe => {}
            _ => return Err(malformed()),
        }
        data = &rest[length..];
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_marker_budget_counts_only_actual_start_of_scan_markers() {
        const SCAN: &[u8] = b"\xff\xda\x00\x08\x01\x01\x00\x00\x3f\x00";
        for (layout, additional) in [
            (ScanLayout::Sequential, 0),
            (ScanLayout::SeparateScans, 2),
            (ScanLayout::Progressive, 99),
        ] {
            let frame = Frame {
                dimensions: DecodeLimits::default().dimensions(8, 8).unwrap(),
                components: &[[1, 0x11, 0], [2, 0x11, 0], [3, 0x11, 0]],
                layout,
            };
            let request = DecodeContext::new(&|| Ok(()));
            let mut scans = b"\xff\x00\xda\xff\xd0\xff\xfe\x00\x04\xff\xda".to_vec();
            scans.extend(SCAN.repeat(additional));
            check_scan_markers(&scans, &frame, request, &mut MetadataWork::default()).unwrap();
            scans.extend(SCAN);
            let error = check_scan_markers(&scans, &frame, request, &mut MetadataWork::default())
                .unwrap_err();
            assert!(error.to_string().contains("scan count exceeds"));
        }
    }

    #[test]
    fn retained_metadata_has_a_fixed_work_limit() {
        let mut data = [0; 4032];
        data[..12].copy_from_slice(b"ICC_PROFILE\0");
        let mut metadata = MetadataWork::default();
        for _ in 0..510 {
            metadata.record(0xe2, &data);
            metadata.record(0xfe, &data);
        }
        assert_eq!(
            metadata.checked_bytes().unwrap(),
            510 * 8192 + 3 * data.len()
        );
        metadata.record(0xe2, &data);
        let error = metadata.checked_bytes().unwrap_err();
        assert!(error.to_string().contains("retained metadata exceeds"));
    }

    #[test]
    fn extended_xmp_limits_bound_fragment_bytes_and_marker_work() {
        let mut metadata = MetadataWork::default();
        for _ in 0..MAX_XMP_SEGMENTS {
            metadata.record(0xe1, EXTENDED_XMP);
        }
        metadata.checked_bytes().unwrap();
        metadata.record(0xe1, EXTENDED_XMP);
        assert!(metadata.checked_bytes().is_err());

        let mut metadata = MetadataWork::default();
        for _ in 0..MAX_MARKERS_WITH_XMP {
            metadata.record(0xfe, b"Comment");
        }
        metadata.checked_bytes().unwrap();
        metadata.record(0xe1, EXTENDED_XMP);
        assert!(metadata.checked_bytes().is_err());
    }

    #[test]
    fn decoder_must_agree_with_preflight_before_progressive_pixel_decode() {
        let frame = Frame {
            dimensions: DecodeLimits::default().dimensions(4, 8).unwrap(),
            components: &[[1, 0x11, 0]],
            layout: ScanLayout::Progressive,
        };
        let dimensions = Some((4, 8));
        let grayscale_progressive = Some((1, true));
        let luma = Some(ColorSpace::Luma);
        frame
            .check_decoder_layout(dimensions, grayscale_progressive, luma)
            .unwrap();
        for (dimensions, info, color) in [
            (Some((8, 4)), grayscale_progressive, luma),
            (dimensions, Some((4, true)), luma),
            (dimensions, Some((1, false)), luma),
            (dimensions, grayscale_progressive, Some(ColorSpace::YCCK)),
            (dimensions, grayscale_progressive, Some(ColorSpace::YCbCr)),
        ] {
            let error = frame
                .check_decoder_layout(dimensions, info, color)
                .unwrap_err();
            assert!(error.to_string().contains("decoder header disagrees"));
        }
    }

    #[test]
    fn progressive_subsampling_checks_backend_alignment_width() {
        let width = u32::from(u16::MAX);
        let limits = DecodeLimits::default().with_max_dimension(width);
        let frame = Frame {
            dimensions: limits.dimensions(width, 8).unwrap(),
            components: &[[1, 0x22, 0], [2, 0x11, 0], [3, 0x11, 0]],
            layout: ScanLayout::Progressive,
        };
        let error = frame.check_decode_budget(limits, 3, 0).unwrap_err();
        assert!(error.to_string().contains("block alignment range"));
    }

    #[test]
    fn rgb_and_grayscale_preflight_require_the_right_color_layout() {
        let dimensions = DecodeLimits::default().dimensions(8, 8).unwrap();
        let rgb = Frame {
            dimensions,
            components: &[[1, 0x11, 0], [2, 0x11, 0], [3, 0x11, 0]],
            layout: ScanLayout::Sequential,
        };
        check_adobe_transform(Some(0), 3).unwrap();
        rgb.check_decoder_layout(Some((8, 8)), Some((3, false)), Some(ColorSpace::CMYK))
            .unwrap();
        assert!(check_adobe_transform(Some(2), 1).is_err());
        assert!(check_adobe_transform(Some(2), 3).is_err());
        check_adobe_transform(Some(2), 4).unwrap();
    }

    #[test]
    fn unsupported_sampling_is_rejected_before_any_decoder_allocation() {
        check_sampling(&[[1, 0x22, 0], [2, 0x11, 1], [3, 0x11, 1]]).unwrap();
        check_sampling(&[[1, 0x41, 0], [2, 0x11, 1], [3, 0x11, 1]]).unwrap();
        assert!(check_sampling(&[[1, 0x11, 0], [2, 0x22, 1], [3, 0x11, 1]]).is_err());
        assert!(check_sampling(&[[1, 0x44, 0], [2, 0x24, 1], [3, 0x11, 1]]).is_err());
    }
}
