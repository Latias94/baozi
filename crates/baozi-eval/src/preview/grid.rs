use baozi_core::{CancellationToken, Vec3};

use crate::{check_cancelled, checkpoint};

use super::camera::{Basis, Camera};
use super::raster::Frame;
use super::scene::Recenter;
use super::{AXIS_COLORS, PreviewError};

const GRID_COLOR: [u8; 3] = [68, 81, 103];

pub(super) fn draw(
    frame: &mut Frame,
    camera: &Camera,
    basis: &Basis,
    bounds: &Recenter,
    cancellation: Option<&CancellationToken>,
) -> Result<(), PreviewError> {
    let up = basis.up_axis().components().map(i8::abs);
    let axis = if up[0] != 0 {
        0
    } else if up[1] != 0 {
        1
    } else {
        2
    };
    // A signed up axis defines the same world origin plane as its unsigned axis.
    let ground = -bounds.center()[axis] / bounds.radius();
    if ground < f64::from(bounds.min().to_array()[axis]) - 1.6
        || ground > f64::from(bounds.max().to_array()[axis]) + 1.6
    {
        return Ok(());
    }
    let toward = camera.toward().to_array().map(f64::from);
    if toward[axis] == 0.0 {
        return draw_edge_on(frame, camera, axis, ground, cancellation);
    }

    let right = camera.right().to_array().map(f64::from);
    let up = camera.up().to_array().map(f64::from);
    let along_up = toward[axis];
    let depth_x = -right[axis] / along_up;
    let depth_y = -up[axis] / along_up;
    let depth_zero = ground / along_up;
    let [first, second] = [(axis + 1) % 3, (axis + 2) % 3];
    let desired = (28.0 / camera.scale()).clamp(0.12, 0.9);
    let world_step = grid_spacing(bounds.radius(), desired);
    let step = world_step / bounds.radius();
    let lines = [(first, second), (second, first)].map(|(cross_axis, line_axis)| {
        let along_x = right[cross_axis] + toward[cross_axis] * depth_x;
        let along_y = up[cross_axis] + toward[cross_axis] * depth_y;
        GridLines {
            along_x,
            along_y,
            offset: toward[cross_axis] * depth_zero,
            footprint: along_x.hypot(along_y) / camera.scale(),
            phase: bounds.center()[cross_axis].rem_euclid(world_step) / bounds.radius(),
            origin: bounds.center()[cross_axis] / bounds.radius(),
            color: AXIS_COLORS[line_axis],
        }
    });

    let rect = camera.viewport();
    for y in rect.y()..rect.bottom() {
        check_cancelled(cancellation)?;
        let screen_y = (camera.origin()[1] - (y as f64 + 0.5)) / camera.scale();
        for x in rect.x()..rect.right() {
            checkpoint(cancellation, x)?;
            let screen_x = (x as f64 + 0.5 - camera.origin()[0]) / camera.scale();
            let plane_depth = -(depth_zero + depth_x * screen_x + depth_y * screen_y);
            if plane_depth + 1e-5 >= f64::from(frame.visible_depth_at(x, y)) {
                continue;
            }
            let coords =
                lines.map(|line| line.offset + line.along_x * screen_x + line.along_y * screen_y);
            let extent = coords[0].abs().max(coords[1].abs());
            let fade = ((2.25 - extent) / 1.25).clamp(0.0, 1.0) as f32;
            if fade == 0.0 {
                continue;
            }
            let mut grid: f32 = 0.0;
            for (line, coord) in lines.iter().zip(coords) {
                let distance =
                    ((coord + line.phase + step * 0.5).rem_euclid(step) - step * 0.5).abs();
                grid = grid.max(stroke(distance / line.footprint));
            }
            if grid > 0.0 {
                frame.blend(x, y, GRID_COLOR, 0.62 * grid * fade);
            }
            for (line, coord) in lines.iter().zip(coords) {
                let alpha = stroke((coord + line.origin).abs() / line.footprint) * fade;
                if alpha > 0.0 {
                    frame.blend(x, y, line.color, 0.36 * alpha);
                }
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct GridLines {
    along_x: f64,
    along_y: f64,
    offset: f64,
    footprint: f64,
    phase: f64,
    origin: f64,
    color: [u8; 3],
}

fn grid_spacing(radius: f64, desired: f64) -> f64 {
    let desired = (radius * desired).max(f64::from_bits(1));
    let magnitude = 10.0_f64.powf(desired.log10().floor());
    let multiplier = (desired / magnitude).clamp(1.0, 10.0);
    let step = magnitude
        * if multiplier < 2.0 {
            1.0
        } else if multiplier < 5.0 {
            2.0
        } else {
            5.0
        };
    if step.is_finite() && step > 0.0 {
        step
    } else {
        desired
    }
}

fn stroke(distance: f64) -> f32 {
    (1.0 - distance).max(0.0) as f32
}

fn draw_edge_on(
    frame: &mut Frame,
    camera: &Camera,
    axis: usize,
    ground: f64,
    cancellation: Option<&CancellationToken>,
) -> Result<(), PreviewError> {
    let mut point = [0.0; 3];
    point[axis] = ground as f32;
    let line_y = camera.project(Vec3::from_array(point)).y();
    let rect = camera.viewport();
    let top = (line_y - 1.0).floor() as usize;
    let bottom = (line_y + 1.0).ceil() as usize;
    let color = camera
        .right()
        .to_array()
        .into_iter()
        .position(|value| value != 0.0)
        .map_or(GRID_COLOR, |axis| AXIS_COLORS[axis]);
    for y in top.max(rect.y())..bottom.min(rect.bottom()) {
        let alpha = stroke((y as f64 + 0.5 - line_y).abs());
        for x in rect.x()..rect.right() {
            checkpoint(cancellation, x)?;
            if !frame.visible_depth_at(x, y).is_finite() {
                let offset = (x as f64 + 0.5 - camera.origin()[0]).abs() / camera.scale();
                let fade = ((2.25 - offset) / 1.25).clamp(0.0, 1.0) as f32;
                frame.blend(x, y, color, 0.32 * alpha * fade);
            }
        }
    }
    Ok(())
}
