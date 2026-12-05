use baozi::eval::preview::{
    ComparisonCaptureCoverage, ComparisonPanelCapture, ComparisonSurface, VisualDiffMode,
    VisualOrthoFrustum,
};
use baozi::scene::ColorInterpretation;

use crate::{Error, RenderedFrame, Result};

const BACKGROUND: [u8; 4] = [24, 28, 35, 255];
const BACKFACE_BIT: u32 = 1 << 31;

#[derive(Debug)]
pub(super) struct ComparisonReadback {
    pub(super) frustum: VisualOrthoFrustum,
    pub(super) depth_and_facing: Vec<u32>,
}

impl RenderedFrame {
    /// Adapts a frame rendered with explicit orthographic diagnostic albedo for `compare_captures`.
    ///
    /// Supply input-level coverage for the scene, e.g. the CPU capture's coverage when comparing
    /// rasterizers on the same input. Coverage, facing and depth per pixel come from the GPU.
    pub fn into_comparison_capture(
        self,
        coverage: ComparisonCaptureCoverage,
    ) -> Result<ComparisonPanelCapture> {
        let Some(ComparisonReadback {
            frustum,
            depth_and_facing,
        }) = self.comparison
        else {
            return Err(Error::Scene(
                "comparison capture requires explicit orthographic diagnostic albedo".into(),
            ));
        };
        let pixels = depth_and_facing.len();
        if [self.width, self.height] != [frustum.viewport_width, frustum.viewport_height]
            || self.draw_ids.len() != pixels
            || self.linear_rgba.len() != pixels
        {
            return Err(Error::Scene(
                "inconsistent comparison readback dimensions".into(),
            ));
        }
        let mut rgba = Vec::with_capacity(pixels);
        let mut depth_m = Vec::with_capacity(pixels);
        let mut surface_mask = Vec::with_capacity(pixels);
        for ((draw, [red, green, blue, _]), sample) in self
            .draw_ids
            .into_iter()
            .zip(self.linear_rgba)
            .zip(depth_and_facing)
        {
            if draw == 0 {
                rgba.push(BACKGROUND);
                depth_m.push(f32::INFINITY);
                surface_mask.push(0);
            } else {
                let [red, green, blue] =
                    ColorInterpretation::linear_to_srgb_rgb([red, green, blue])
                        .map(|channel| (channel * 255.0).round() as u8);
                rgba.push([red, green, blue, 255]);
                let depth = f32::from_bits(sample & !BACKFACE_BIT);
                if !(0.0..=1.0).contains(&depth) {
                    return Err(Error::Gpu(
                        "invalid clip depth in comparison readback".into(),
                    ));
                }
                let depth = frustum.near_m + depth * (frustum.far_m - frustum.near_m);
                depth_m.push(depth.clamp(frustum.near_m, frustum.far_m));
                surface_mask.push(1 + u8::from(sample & BACKFACE_BIT != 0));
            }
        }
        Ok(ComparisonPanelCapture {
            mode: VisualDiffMode::Albedo,
            view: frustum.view,
            frustum,
            surface: ComparisonSurface {
                width: self.width,
                height: self.height,
                rgba,
                depth_m,
                surface_mask,
                coplanar_tie_pixels: 0,
            },
            coverage,
        })
    }
}
