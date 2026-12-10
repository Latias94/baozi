use std::mem::size_of;

use baozi_core::{CancellationToken, ColorInterpretation, Vec3};

use crate::preview::camera::Projected;
use crate::preview::raster::{Edge, pixel_range};
use crate::{EvalError, check_cancelled, checkpoint};

use super::geometry::Geometry;
use super::space::dot;
use super::{ComparisonPanelCapture, ComparisonSurface, VisualDiffMode, VisualOrthoFrustum};

pub(super) const BACKGROUND: [u8; 4] = [24, 28, 35, 255];
pub(super) const SCRATCH_BYTES_PER_PIXEL: usize = size_of::<Pixel>();

pub(super) fn filled<T: Clone>(
    count: usize,
    value: T,
    cancel: Option<&CancellationToken>,
) -> Result<Vec<T>, EvalError> {
    let mut values = Vec::new();
    values.try_reserve_exact(count)?;
    while values.len() < count {
        check_cancelled(cancel)?;
        values.resize(count.min(values.len() + 4096), value.clone());
    }
    Ok(values)
}

pub(super) fn capture(
    geometry: &Geometry<'_>,
    frustum: VisualOrthoFrustum,
    mode: VisualDiffMode,
    cancel: Option<&CancellationToken>,
) -> Result<ComparisonPanelCapture, EvalError> {
    let width = frustum.viewport_width;
    let height = frustum.viewport_height;
    let pixels = width as usize * height as usize;
    let mut painter = Painter {
        surface: ComparisonSurface {
            width,
            height,
            rgba: filled(pixels, BACKGROUND, cancel)?,
            depth_m: filled(pixels, f32::INFINITY, cancel)?,
            surface_mask: filled(pixels, 0, cancel)?,
            coplanar_tie_pixels: 0,
        },
        winners: filled(
            pixels,
            Pixel {
                depth: f64::INFINITY,
                tied: false,
            },
            cancel,
        )?,
        cancel,
    };
    let toward = Vec3::from_array(frustum.toward);
    for (index, triangle) in geometry.triangles.iter().enumerate() {
        checkpoint(cancel, index)?;
        let points = triangle
            .indices
            .map(|vertex| project(&frustum, geometry.vertices[vertex]));
        let facing = 1 + u8::from(triangle.normal.dot(toward) < 0.0);
        let shade = |weights| match mode {
            VisualDiffMode::Albedo => {
                let rgb = geometry.albedo[index].color(weights, &mut false)?;
                Some(srgb(rgb))
            }
            VisualDiffMode::Clay => {
                let light = 0.40 + 0.36 * triangle.normal.dot(toward).abs();
                Some(srgb([light; 3]))
            }
            VisualDiffMode::Normals => {
                let [first, second, third] = geometry.normals[index];
                let [_, wb, wc] = weights.map(|weight| weight as f32);
                let normal = if first == second && second == third {
                    first
                } else {
                    (first + (second - first) * wb + (third - first) * wc).normalize_or_zero()
                };
                Some(opaque(
                    normal
                        .to_array()
                        .map(|n| ((0.5 * n + 0.5) * 255.0).round() as u8),
                ))
            }
        };
        painter.draw(points, facing, shade)?;
    }
    check_cancelled(cancel)?;
    Ok(ComparisonPanelCapture {
        mode,
        view: frustum.view,
        frustum,
        surface: painter.surface,
        coverage: geometry.coverage.clone(),
    })
}

#[derive(Clone, Copy)]
struct Pixel {
    depth: f64,
    tied: bool,
}

struct Painter<'a> {
    surface: ComparisonSurface,
    winners: Vec<Pixel>,
    cancel: Option<&'a CancellationToken>,
}

impl Painter<'_> {
    fn draw(
        &mut self,
        mut points: [Projected; 3],
        facing: u8,
        shade: impl Fn([f64; 3]) -> Option<[u8; 4]>,
    ) -> Result<(), EvalError> {
        let [first, second, third] = points;
        let area = (second.x() - first.x()) * (third.y() - first.y())
            - (second.y() - first.y()) * (third.x() - first.x());
        if area == 0.0 {
            return Ok(());
        }
        let reversed = area < 0.0;
        if reversed {
            points.swap(1, 2);
        }
        let [first, second, third] = points;
        let edges = [
            Edge::new(second, third),
            Edge::new(third, first),
            Edge::new(first, second),
        ];
        let width = self.surface.width as usize;
        let [left, right] = pixel_range(points.map(|p| p.x()), 0, width);
        let [top, bottom] = pixel_range(points.map(|p| p.y()), 0, self.surface.height as usize);
        let low = first.depth().min(second.depth()).min(third.depth());
        let high = first.depth().max(second.depth()).max(third.depth());
        check_cancelled(self.cancel)?;
        for row in top..bottom {
            check_cancelled(self.cancel)?;
            for column in left..right {
                checkpoint(self.cancel, column)?;
                let distances = edges.map(|edge| edge.at(column as f64 + 0.5, row as f64 + 0.5));
                if !edges
                    .iter()
                    .zip(distances)
                    .all(|(edge, distance)| edge.includes(distance))
                {
                    continue;
                }
                let reciprocal = distances.iter().sum::<f64>().recip();
                let mut weights = distances.map(|edge| edge * reciprocal);
                let depth = (first.depth()
                    + weights[1] * (second.depth() - first.depth())
                    + weights[2] * (third.depth() - first.depth()))
                .clamp(low, high);
                let index = row * width + column;
                let winner = &mut self.winners[index];
                if depth > winner.depth {
                    continue;
                }
                if reversed {
                    weights.swap(1, 2);
                }
                let Some(rgba) = shade(weights) else {
                    continue;
                };
                if depth == winner.depth {
                    self.surface.coplanar_tie_pixels += u64::from(!winner.tied);
                    winner.tied = true;
                    if (facing, rgba)
                        >= (self.surface.surface_mask[index], self.surface.rgba[index])
                    {
                        continue;
                    }
                } else {
                    self.surface.coplanar_tie_pixels -= u64::from(winner.tied);
                    *winner = Pixel { depth, tied: false };
                }
                self.surface.rgba[index] = rgba;
                self.surface.depth_m[index] = depth as f32;
                self.surface.surface_mask[index] = facing;
            }
        }
        Ok(())
    }
}

fn project(frustum: &VisualOrthoFrustum, position: [f64; 3]) -> Projected {
    let point = std::array::from_fn(|axis| position[axis] - frustum.origin_m[axis]);
    let x = dot(point, frustum.right) / f64::from(frustum.half_width_m);
    let y = dot(point, frustum.up) / f64::from(frustum.half_height_m);
    Projected::new(
        (0.5 + 0.5 * x) * f64::from(frustum.viewport_width),
        (0.5 - 0.5 * y) * f64::from(frustum.viewport_height),
        -dot(point, frustum.toward),
    )
}

fn srgb(rgb: [f32; 3]) -> [u8; 4] {
    opaque(
        ColorInterpretation::linear_to_srgb_rgb(rgb).map(|channel| (channel * 255.0).round() as u8),
    )
}

fn opaque([red, green, blue]: [u8; 3]) -> [u8; 4] {
    [red, green, blue, 255]
}
