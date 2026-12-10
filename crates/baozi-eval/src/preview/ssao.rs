use std::f64::consts::{FRAC_PI_2, TAU};

use baozi_core::CancellationToken;

use crate::{check_cancelled, checkpoint};

use super::budget::reserve;
use super::camera::{Camera, Rect, Viewports, meters_per_pixel};
use super::raster::Frame;
use super::scene::Recenter;
use super::{PreviewConfig, PreviewError, PreviewMode, ShadingStyle};

const TAPS: usize = 16;
const TILE: usize = 4;
const FILTER_ROWS: usize = 3;
const MAX_RADIUS_M: f64 = 0.08;
const MODEL_RADIUS_FRACTION: f64 = 0.18;
const PANEL_RADIUS_FRACTION: f64 = 0.08;
const MAX_RADIUS_PX: f64 = 24.0;
const GOLDEN_ANGLE: f64 = 2.399_963_229_728_653;

#[derive(Clone, Copy, Default)]
struct Tap {
    offset: [i64; 2],
    lateral_radius: f64,
}

type TapGrid = [[[Tap; TAPS]; TILE]; TILE];

pub(super) fn eligible(config: &PreviewConfig, rect: Rect) -> bool {
    config.ssao && config.mode.supports_ssao() && rect.width() > 1 && rect.height() > 1
}

pub(super) fn needs_unlit_mask(config: &PreviewConfig, views: &Viewports) -> bool {
    config.mode == PreviewMode::Shaded
        && config.shading_style != ShadingStyle::Matcap
        && views
            .panels
            .iter()
            .flatten()
            .any(|&(_, rect)| eligible(config, rect))
}

pub(super) fn working_bytes(config: &PreviewConfig, views: &Viewports) -> Option<usize> {
    let Some(width) = views
        .panels
        .into_iter()
        .flatten()
        .filter_map(|(_, rect)| eligible(config, rect).then_some(rect.width()))
        .max()
    else {
        return Some(0);
    };
    let row_bytes = width.checked_mul(size_of::<[f32; FILTER_ROWS]>())?;
    size_of::<TapGrid>().checked_add(row_bytes)
}

pub(super) fn draw(
    frame: &mut Frame,
    camera: &Camera,
    bounds: &Recenter,
    units: f64,
    cancellation: Option<&CancellationToken>,
) -> Result<(), PreviewError> {
    check_cancelled(cancellation)?;
    let rect = camera.viewport();
    let meters_per_pixel = meters_per_pixel(camera, bounds, units);
    let meters_per_depth = bounds.radius() * units;
    if !meters_per_pixel.is_finite() || meters_per_pixel <= 0.0 {
        return Ok(());
    }
    // Keep the fixed tap count local even on a tightly framed model. Use the
    // longer panel axis to retain useful samples along narrow viewports.
    let panel_radius_px =
        (PANEL_RADIUS_FRACTION * rect.width().max(rect.height()) as f64).min(MAX_RADIUS_PX);
    let radius_m = MAX_RADIUS_M
        .min(MODEL_RADIUS_FRACTION * meters_per_depth)
        .min(panel_radius_px * meters_per_pixel);
    let radius_px = radius_m / meters_per_pixel;
    let max_offset = [(rect.width() - 1) as i64, (rect.height() - 1) as i64];
    if radius_px < 1.0 {
        return Ok(());
    }
    let mut grid = [[[Tap::default(); TAPS]; TILE]; TILE];
    fill_taps(
        &mut grid,
        radius_px,
        meters_per_pixel / radius_m,
        max_offset,
    );
    let mut rows = Vec::new();
    let ring_len = FILTER_ROWS * rect.width();
    reserve(&mut rows, ring_len)?;
    rows.resize(ring_len, 1.0_f32);

    let depth_radius = meters_per_depth / radius_m;
    let pixel_slope = camera.scale().recip();
    // Once the next row is sampled, the ring contains the full window for the previous row.
    for next in 0..=rect.height() {
        check_cancelled(cancellation)?;
        if next < rect.height() {
            let start = (next % FILTER_ROWS) * rect.width();
            for (x, ao) in rows[start..start + rect.width()].iter_mut().enumerate() {
                checkpoint(cancellation, x)?;
                *ao = raw_ao(
                    frame,
                    rect,
                    [rect.x() + x, rect.y() + next],
                    &grid[next & (TILE - 1)][x & (TILE - 1)],
                    pixel_slope,
                    depth_radius,
                );
            }
        }
        if next == 0 {
            continue;
        }
        let y = next - 1;
        for x in 0..rect.width() {
            checkpoint(cancellation, x)?;
            if frame.is_unlit(rect.x() + x, rect.y() + y) {
                continue;
            }
            let ao = smooth_ao(frame, rect, &rows, [x, y], camera.scale());
            if ao < 1.0 {
                frame.modulate(rect.x() + x, rect.y() + y, ao);
            }
        }
    }
    Ok(())
}

fn fill_taps(grid: &mut TapGrid, radius_px: f64, pixel_radius: f64, max_offset: [i64; 2]) {
    for (index, taps) in grid.iter_mut().flatten().enumerate() {
        let [x, y] = [index % TILE, index / TILE];
        // Every 2×2 block covers all four quadrants. A smaller phase step between
        // blocks shifts the offsets while keeping the 3×3 binomial weights balanced.
        let quadrant = (x & 1) + 2 * (y & 1);
        let phase = x / 2 + 2 * (y / 2);
        let jitter = (phase as f64 - 1.5) * (TAU / 256.0);
        let angle = quadrant as f64 * FRAC_PI_2 + TAU / 32.0 + jitter;
        let mut count = 0;
        for index in 0..TAPS {
            let radius = radius_px * ((index as f64 + 0.5) / TAPS as f64).sqrt();
            let (sin, cos) = (index as f64 * GOLDEN_ANGLE + angle).sin_cos();
            let offset = [(radius * cos).round() as i64, (radius * sin).round() as i64];
            if offset == [0, 0]
                || offset[0].abs() > max_offset[0]
                || offset[1].abs() > max_offset[1]
                || taps[..count].iter().any(|tap| tap.offset == offset)
            {
                continue;
            }
            taps[count] = Tap {
                offset,
                lateral_radius: (offset[0] as f64).hypot(offset[1] as f64) * pixel_radius,
            };
            count += 1;
        }
    }
}

fn raw_ao(
    frame: &Frame,
    rect: Rect,
    [x, y]: [usize; 2],
    taps: &[Tap; TAPS],
    pixel_slope: f64,
    depth_radius: f64,
) -> f32 {
    let depth = f64::from(frame.depth_at(x, y));
    if !depth.is_finite() {
        return 1.0;
    }
    let point = [x as i64, y as i64];
    let Some(dx) = gradient(frame, rect, point, [1, 0], depth) else {
        return 1.0;
    };
    let Some(dy) = gradient(frame, rect, point, [0, 1], depth) else {
        return 1.0;
    };
    let slope_bias = 0.07 * (pixel_slope + dx.abs() + dy.abs());
    let mut occlusion = 0.0;
    for tap in taps {
        let [sx, sy] = tap.offset;
        if [sx, sy] == [0, 0] {
            break;
        }
        let Some(sample) = sample_depth(frame, rect, [point[0] + sx, point[1] + sy]) else {
            continue;
        };
        // Depth is -dot(p, toward): an occluder is in front of the local tangent plane.
        let predicted = depth + dx * sx as f64 + dy * sy as f64;
        let roundoff =
            4.0 * f64::from(f32::EPSILON) * (1.0 + depth.abs()) * (1 + sx.abs() + sy.abs()) as f64;
        let height = (predicted - sample - slope_bias - roundoff) * depth_radius;
        if height <= 0.0 {
            continue;
        }
        let separation = (sample - depth) * depth_radius;
        let distance_squared = tap.lateral_radius.powi(2) + separation.powi(2);
        let falloff = (1.0 - distance_squared).max(0.0).powi(2);
        let horizon = (height / (0.35 * tap.lateral_radius)).clamp(0.0, 1.0);
        occlusion += falloff * horizon;
    }
    // Invalid and out-of-panel taps have zero weight. The denominator stays fixed.
    (1.0 - 1.8 * occlusion / TAPS as f64).clamp(0.35, 1.0) as f32
}

fn smooth_ao(frame: &Frame, rect: Rect, rows: &[f32], [x, y]: [usize; 2], scale: f64) -> f64 {
    let depth = f64::from(frame.depth_at(rect.x() + x, rect.y() + y));
    if !depth.is_finite() {
        return 1.0;
    }
    let point = [(rect.x() + x) as i64, (rect.y() + y) as i64];
    let dx = gradient(frame, rect, point, [1, 0], depth).unwrap_or(0.0);
    let dy = gradient(frame, rect, point, [0, 1], depth).unwrap_or(0.0);
    let mut weighted = 0.0;
    let mut weights = 0.0;
    for sy in y.saturating_sub(1)..(y + 2).min(rect.height()) {
        let start = (sy % FILTER_ROWS) * rect.width();
        for sx in x.saturating_sub(1)..(x + 2).min(rect.width()) {
            let sample = f64::from(frame.depth_at(rect.x() + sx, rect.y() + sy));
            if !sample.is_finite() {
                continue;
            }
            let predicted = depth + dx * (sx as f64 - x as f64) + dy * (sy as f64 - y as f64);
            // Restrict the range weight to two depth pixels from the tangent plane.
            let deviation = (sample - predicted) * (0.5 * scale);
            let range = (1.0 - deviation.powi(2)).max(0.0).powi(2);
            let spatial = f64::from((1 + u8::from(sx == x)) * (1 + u8::from(sy == y)));
            let weight = spatial * range;
            weights += weight;
            weighted += weight * f64::from(rows[start + sx]);
        }
    }
    (weighted / weights).clamp(0.35, 1.0)
}

fn sample_depth(frame: &Frame, rect: Rect, [x, y]: [i64; 2]) -> Option<f64> {
    if x < rect.x() as i64
        || x >= rect.right() as i64
        || y < rect.y() as i64
        || y >= rect.bottom() as i64
    {
        return None;
    }
    let depth = frame.depth_at(x as usize, y as usize);
    depth.is_finite().then_some(f64::from(depth))
}

fn gradient(
    frame: &Frame,
    rect: Rect,
    [x, y]: [i64; 2],
    [dx, dy]: [i64; 2],
    depth: f64,
) -> Option<f64> {
    // Prefer the side whose depth extrapolates back to the center pixel with less error.
    // This keeps the derivative on the current surface at a discontinuity.
    let side = |sign: i64| {
        let [dx, dy] = [dx * sign, dy * sign];
        let near = sample_depth(frame, rect, [x + dx, y + dy])?;
        let slope = near - depth;
        let error = sample_depth(frame, rect, [x + 2 * dx, y + 2 * dy])
            .map(|far| (2.0 * near - far - depth).abs());
        Some((slope * sign as f64, error))
    };
    match (side(-1), side(1)) {
        (Some((a, err_a)), Some((b, err_b))) => {
            let (a_score, b_score) = err_a.zip(err_b).unwrap_or((a.abs(), b.abs()));
            Some(if a_score <= b_score { a } else { b })
        }
        (Some((slope, _)), None) | (None, Some((slope, _))) => Some(slope),
        (None, None) => None,
    }
}

#[cfg(test)]
#[path = "../../tests/m9_preview/ssao_unit.rs"]
mod tests;
