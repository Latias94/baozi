use baozi_core::CancellationToken;

use crate::preview::PreviewImage;
use crate::preview::camera::Rect;
use crate::{EvalError, check_cancelled, checkpoint};

use super::mask::{BOTH, LEFT, OUT_OF_BAND, RIGHT};
use super::metrics::{PanelSamples, depth_delta, depth_fraction};
use super::raster::{BACKGROUND, filled};
use super::{ComparisonSurface, VisualDiffConfig, VisualDiffThresholds, VisualFraming};

pub(super) struct Heatmap {
    width: u32,
    height: u32,
    pixels: Vec<[u8; 4]>,
    column_width: usize,
    radius_m: f64,
    metric_depth: bool,
    thresholds: VisualDiffThresholds,
}

impl Heatmap {
    pub(super) fn new(
        config: &VisualDiffConfig,
        radius_m: f64,
        cancel: Option<&CancellationToken>,
    ) -> Result<Self, EvalError> {
        let width = config.width * 3;
        let height = config.height;
        Ok(Self {
            width,
            height,
            pixels: filled(width as usize * height as usize, BACKGROUND, cancel)?,
            column_width: config.width as usize,
            radius_m,
            metric_depth: config.framing == VisualFraming::SharedCanonicalUnion,
            thresholds: config.profile.thresholds(),
        })
    }

    pub(super) fn paint(
        &mut self,
        rect: Rect,
        [left, right]: [&ComparisonSurface; 2],
        samples: &PanelSamples,
        cancel: Option<&CancellationToken>,
    ) -> Result<(), EvalError> {
        for row in 0..rect.height() {
            check_cancelled(cancel)?;
            for column in 0..rect.width() {
                checkpoint(cancel, column)?;
                let index = row * rect.width() + column;
                let dest = (rect.y() + row) * self.width as usize + rect.x() + column;
                let flags = samples.mask.flags[index];
                let heat = match flags & BOTH {
                    LEFT if flags & OUT_OF_BAND != 0 => [237, 99, 55, 255],
                    RIGHT if flags & OUT_OF_BAND != 0 => [78, 189, 255, 255],
                    LEFT | RIGHT => [77, 82, 105, 255],
                    BOTH if samples.mask.compared(index) => {
                        self.error_color(left, right, samples, index)
                    }
                    BOTH => [47, 51, 58, 255],
                    _ => BACKGROUND,
                };
                self.pixels[dest] = left.rgba[index];
                self.pixels[dest + self.column_width] = right.rgba[index];
                self.pixels[dest + 2 * self.column_width] = heat;
            }
        }
        Ok(())
    }

    fn error_color(
        &self,
        left: &ComparisonSurface,
        right: &ComparisonSurface,
        samples: &PanelSamples,
        index: usize,
    ) -> [u8; 4] {
        let color = samples.delta_e(index) / self.thresholds.max_delta_e_p99;
        let depth = if self.metric_depth {
            depth_fraction(depth_delta(left, right, index), self.radius_m)
                / self.thresholds.max_depth_delta_p99_fraction
        } else {
            0.0
        };
        let facing = f32::from(u8::from(
            left.surface_mask[index] != right.surface_mask[index],
        ));
        [
            (52.0 + 203.0 * color.min(1.0)).round() as u8,
            (57.0 + 153.0 * depth.min(1.0)).round() as u8,
            (61.0 + 194.0 * facing).round() as u8,
            255,
        ]
    }

    pub(super) fn into_image(self) -> PreviewImage {
        PreviewImage {
            width: self.width,
            height: self.height,
            rgba: self.pixels.into_flattened(),
        }
    }
}
