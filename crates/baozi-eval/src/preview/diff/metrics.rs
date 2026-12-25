use std::mem::size_of;

use baozi_core::CancellationToken;

use crate::{EvalError, check_cancelled, checkpoint};

use super::color::{delta_e00, lab_and_luma};
use super::mask::{self, Classification, Grid};
use super::raster::filled;
use super::{ComparisonPanelCapture, ComparisonSurface, VisualPanelMetrics};

pub(super) const SCRATCH_BYTES_PER_PIXEL: usize =
    if mask::SCRATCH_BYTES_PER_PIXEL > 1 + size_of::<Pixel>() {
        mask::SCRATCH_BYTES_PER_PIXEL
    } else {
        1 + size_of::<Pixel>()
    };
pub(super) const PATCH_BYTES_PER_COLUMN: usize = size_of::<Patch>();

#[derive(Clone, Copy, Default)]
struct Pixel {
    luma: [f32; 2],
    delta_e: f32,
    spatial: f32,
}

pub(super) struct PanelSamples {
    pub(super) mask: Classification,
    colors: Vec<Pixel>,
}

impl PanelSamples {
    pub(super) fn delta_e(&self, index: usize) -> f32 {
        self.colors[index].delta_e
    }
}

pub(super) fn measure(
    left: &ComparisonPanelCapture,
    right: &ComparisonPanelCapture,
    boundary: u32,
    radius_m: f64,
    metric_depth: bool,
    cancel: Option<&CancellationToken>,
) -> Result<(VisualPanelMetrics, PanelSamples), EvalError> {
    let [ls, rs] = [&left.surface, &right.surface];
    let mask = Classification::analyze(ls, rs, boundary, 0.02 * radius_m, cancel)?;
    let mut colors = Vec::new();
    let mut backface_xor_pixels = 0;
    let compared = mask.compared_pixels();
    if compared != 0 {
        colors = filled(mask.flags.len(), Pixel::default(), cancel)?;
        for (index, pixel) in colors.iter_mut().enumerate() {
            checkpoint(cancel, index)?;
            if !mask.compared(index) {
                continue;
            }
            backface_xor_pixels += u64::from(ls.surface_mask[index] != rs.surface_mask[index]);
            let [left_rgb, right_rgb] =
                [ls.rgba[index], rs.rgba[index]].map(|[r, g, b, _]| [r, g, b]);
            let (left_lab, left_luma) = lab_and_luma(left_rgb);
            let (right_lab, right_luma) = if left_rgb == right_rgb {
                (left_lab, left_luma)
            } else {
                lab_and_luma(right_rgb)
            };
            pixel.luma = [left_luma as f32, right_luma as f32];
            if left_rgb != right_rgb {
                pixel.delta_e = delta_e00(left_lab, right_lab) as f32;
            }
        }
        spatial_errors(&mut colors, &mask, cancel)?;
    }
    let indices = || (0..colors.len()).filter(|&index| mask.compared(index));
    let depth = if metric_depth {
        distribution(
            indices().map(|index| depth_delta(ls, rs, index) as f32),
            cancel,
        )?
    } else {
        None
    };
    let delta_e = distribution(indices().map(|index| colors[index].delta_e), cancel)?;
    let spatial = distribution(indices().map(|index| colors[index].spatial), cancel)?;
    let patches = patches(&colors, &mask, cancel)?;
    let union = mask.left_covered + mask.right_covered - mask.intersection;
    Ok((
        VisualPanelMetrics {
            view: left.view,
            left_frustum: left.frustum,
            right_frustum: right.frustum,
            left_covered_pixels: mask.left_covered,
            right_covered_pixels: mask.right_covered,
            union_pixels: union,
            intersection_pixels: mask.intersection,
            silhouette_iou: if union == 0 {
                1.0
            } else {
                ratio(mask.intersection, union)
            },
            out_of_band_silhouette_pixels: mask.out_of_band,
            out_of_band_silhouette_ratio: ratio(mask.out_of_band, union),
            max_out_of_band_component_pixels: mask.max_component,
            interior_pixels: mask.interior,
            used_overlap_fallback: mask.fallback(),
            depth_delta_p95_m: depth.map(|value| value.p95),
            depth_delta_p99_m: depth.map(|value| value.p99),
            depth_delta_max_m: depth.map(|value| value.max),
            depth_delta_p99_fraction: depth
                .map(|value| depth_fraction(f64::from(value.p99), radius_m)),
            backface_xor_pixels,
            backface_xor_ratio: ratio(backface_xor_pixels, compared),
            left_backface_pixels: mask.left_backfaces,
            right_backface_pixels: mask.right_backfaces,
            delta_e_p95: delta_e.map(|value| value.p95),
            delta_e_p99: delta_e.map(|value| value.p99),
            delta_e_max: delta_e.map(|value| value.max),
            max_patch_delta_e: patches.map(|value| value.worst_delta_e),
            valid_patch_windows: patches.map_or(0, |value| value.count),
            ssim: patches.map(|value| value.mean_ssim),
            spatial_color_error_p99: spatial.map(|value| value.p99),
            left_coplanar_tie_pixels: ls.coplanar_tie_pixels,
            right_coplanar_tie_pixels: rs.coplanar_tie_pixels,
        },
        PanelSamples { mask, colors },
    ))
}

fn ratio(numerator: u64, denominator: u64) -> f32 {
    if denominator == 0 {
        0.0
    } else {
        (numerator as f64 / denominator as f64) as f32
    }
}

pub(super) fn depth_delta(
    left: &ComparisonSurface,
    right: &ComparisonSurface,
    index: usize,
) -> f64 {
    (f64::from(left.depth_m[index]) - f64::from(right.depth_m[index])).abs()
}

pub(super) fn depth_fraction(delta: f64, radius: f64) -> f32 {
    (delta / radius).min(f64::from(f32::MAX)) as f32
}

fn spatial_errors(
    colors: &mut [Pixel],
    mask: &Classification,
    cancel: Option<&CancellationToken>,
) -> Result<(), EvalError> {
    let Grid { width, height } = mask.grid;
    for index in 0..colors.len() {
        checkpoint(cancel, index)?;
        if !mask.compared(index) {
            continue;
        }
        let (row, column) = (index / width, index % width);
        let pixel = colors[index];
        let mut edge = 0.0_f32;
        let mut mismatched_gradient = 0.0_f32;
        let neighbors = [
            (row > 0).then(|| index - width),
            (row + 1 < height).then(|| index + width),
            (column > 0).then(|| index - 1),
            (column + 1 < width).then(|| index + 1),
        ];
        for other in neighbors
            .into_iter()
            .flatten()
            .filter(|&other| mask.compared(other))
        {
            let [left, right] =
                std::array::from_fn(|side| pixel.luma[side] - colors[other].luma[side]);
            edge = edge.max(left.abs()).max(right.abs());
            mismatched_gradient = mismatched_gradient.max((left - right).abs());
        }
        colors[index].spatial = pixel.delta_e * (1.0 + edge) + 100.0 * mismatched_gradient;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug)]
struct Distribution {
    p95: f32,
    p99: f32,
    max: f32,
}

fn distribution<I: Iterator<Item = f32> + Clone>(
    samples: I,
    cancel: Option<&CancellationToken>,
) -> Result<Option<Distribution>, EvalError> {
    check_cancelled(cancel)?;
    let mut count = 0;
    let mut min = f32::INFINITY;
    let mut max = 0.0_f32;
    for value in samples.clone() {
        checkpoint(cancel, count)?;
        min = min.min(value);
        max = max.max(value);
        count += 1;
    }
    check_cancelled(cancel)?;
    if count == 0 {
        return Ok(None);
    }
    let rank = |tail| {
        if min == max {
            Ok(max)
        } else {
            radix_rank(samples.clone(), count - count / tail, cancel)
        }
    };
    Ok(Some(Distribution {
        p95: rank(20)?,
        p99: rank(100)?,
        max,
    }))
}

fn radix_rank<I: Iterator<Item = f32> + Clone>(
    samples: I,
    mut rank: usize,
    cancel: Option<&CancellationToken>,
) -> Result<f32, EvalError> {
    let mut prefix = 0;
    let mut mask = 0;
    for shift in [24, 16, 8, 0] {
        check_cancelled(cancel)?;
        let mut counts = [0_usize; 256];
        for (index, sample) in samples.clone().enumerate() {
            checkpoint(cancel, index)?;
            let bits = sample.to_bits();
            if bits & mask == prefix {
                counts[((bits >> shift) & 255) as usize] += 1;
            }
        }
        for (byte, count) in counts.into_iter().enumerate() {
            if rank <= count {
                prefix |= (byte as u32) << shift;
                break;
            }
            rank -= count;
        }
        mask |= 255 << shift;
    }
    check_cancelled(cancel)?;
    Ok(f32::from_bits(prefix))
}

#[derive(Clone, Copy, Default)]
struct Patch {
    len: f64,
    delta_e: f64,
    sum: [f64; 2],
    squares: [f64; 2],
    product: f64,
}

impl Patch {
    fn sample(sample: Pixel) -> Self {
        let [left, right] = sample.luma.map(f64::from);
        Self {
            len: 1.0,
            delta_e: f64::from(sample.delta_e),
            sum: [left, right],
            squares: [left * left, right * right],
            product: left * right,
        }
    }

    fn accumulate(&mut self, patch: Self, sign: f64) {
        self.len += sign * patch.len;
        self.delta_e += sign * patch.delta_e;
        for side in 0..2 {
            self.sum[side] += sign * patch.sum[side];
            self.squares[side] += sign * patch.squares[side];
        }
        self.product += sign * patch.product;
    }

    fn similarity(&self) -> f64 {
        let count = self.len;
        let [left, right] = self.sum.map(|sum| sum / count);
        let [left_var, right_var] = std::array::from_fn(|side| {
            (self.squares[side] / count - (self.sum[side] / count).powi(2)).max(0.0)
        });
        let covariance = self.product / count - left * right;
        let c1 = 0.01_f64.powi(2);
        let c2 = 0.03_f64.powi(2);
        ((2.0 * left * right + c1) * (2.0 * covariance + c2)
            / ((left * left + right * right + c1) * (left_var + right_var + c2)))
            .clamp(-1.0, 1.0)
    }
}

#[derive(Clone, Copy)]
struct PatchSummary {
    count: u64,
    worst_delta_e: f32,
    mean_ssim: f32,
}

fn patches(
    colors: &[Pixel],
    mask: &Classification,
    cancel: Option<&CancellationToken>,
) -> Result<Option<PatchSummary>, EvalError> {
    const SIDE: usize = 8;
    let Grid { width, height } = mask.grid;
    if mask.compared_pixels() < 32 || width < SIDE || height < SIDE {
        return Ok(None);
    }
    let mut columns = filled(width, Patch::default(), cancel)?;
    let (mut count, mut worst_delta_e, mut ssim_sum) = (0, 0.0_f64, 0.0);
    let sample = |row, column| {
        let index = row * width + column;
        if mask.compared(index) {
            Patch::sample(colors[index])
        } else {
            Patch::default()
        }
    };
    // Slide a full window over every possible origin, including the right and bottom edges.
    for row in 0..height {
        check_cancelled(cancel)?;
        let mut patch = Patch::default();
        for column in 0..width {
            checkpoint(cancel, column)?;
            columns[column].accumulate(sample(row, column), 1.0);
            if row >= SIDE {
                columns[column].accumulate(sample(row - SIDE, column), -1.0);
            }
            if row + 1 < SIDE {
                continue;
            }
            patch.accumulate(columns[column], 1.0);
            if column >= SIDE {
                patch.accumulate(columns[column - SIDE], -1.0);
            }
            if column + 1 >= SIDE && patch.len >= 32.0 {
                count += 1;
                worst_delta_e = worst_delta_e.max(patch.delta_e / patch.len);
                ssim_sum += patch.similarity();
            }
        }
    }
    Ok((count != 0).then_some(PatchSummary {
        count,
        worst_delta_e: worst_delta_e as f32,
        mean_ssim: (ssim_sum / count as f64) as f32,
    }))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn nearest_rank_preserves_small_samples_and_repeated_values() {
        let values = [7.0, 0.0, 1.0]
            .into_iter()
            .chain(std::iter::repeat_n(2.0, 97));
        let result = distribution(values, None).unwrap().unwrap();
        assert_eq!((result.p95, result.p99, result.max), (2.0, 2.0, 7.0));
        let result = distribution([8.0, 3.0].into_iter(), None).unwrap().unwrap();
        assert_eq!((result.p95, result.p99, result.max), (8.0, 8.0, 8.0));
    }

    #[test]
    fn cancellation_during_percentile_rank_propagates() {
        let cancellation = CancellationToken::new();
        let visits = Cell::new(0);
        let values = (0..16_000).map(|value| {
            visits.set(visits.get() + 1);
            if visits.get() == 20_500 {
                cancellation.cancel();
            }
            value as f32
        });
        assert!(matches!(
            distribution(values, Some(&cancellation)),
            Err(EvalError::Cancelled)
        ));
        assert!(visits.get() >= 20_500 && visits.get() < 32_000);
    }
}
