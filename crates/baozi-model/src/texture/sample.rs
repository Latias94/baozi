use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::math::normalize;

use super::png::{Layout, buffer};
use super::{HeightSourceDef, TextureAxis, TextureDef};

impl TextureDef {
    pub(super) fn pixels(
        &self,
        layout: Layout,
        control: CsgControl<'_>,
    ) -> Result<Vec<u8>, ModelError> {
        let (width, height) = (layout.width, layout.height);
        match *self {
            Self::Checker {
                color_a,
                color_b,
                tiles,
                ..
            } => {
                let palette = [color_a, color_b].map(|color| srgb_rgba(color.map(f64::from)));
                raster(layout, control, |row| {
                    let tile_row = tile_at_center(row, height, tiles[1]);
                    move |column| {
                        let tile_column = tile_at_center(column, width, tiles[0]);
                        palette[((tile_column ^ tile_row) & 1) as usize]
                    }
                })
            }
            Self::Stripes {
                color_a,
                color_b,
                count,
                axis,
                ..
            } => {
                let palette = [color_a, color_b].map(|color| srgb_rgba(color.map(f64::from)));
                ramp(layout, control, axis, |index, extent| {
                    palette[(tile_at_center(index, extent, count) & 1) as usize]
                })
            }
            Self::Grid {
                color_a,
                color_b,
                tiles,
                line_width,
                ..
            } => {
                let palette = [color_a, color_b].map(|color| srgb_rgba(color.map(f64::from)));
                raster(layout, control, |row| {
                    let horizontal =
                        near_boundary(cell_fraction(row, height, tiles[1]), line_width);
                    move |column| {
                        let line = horizontal
                            || near_boundary(cell_fraction(column, width, tiles[0]), line_width);
                        palette[usize::from(line)]
                    }
                })
            }
            Self::Gradient {
                color_a,
                color_b,
                axis,
                ..
            } => {
                let start = color_a.map(f64::from);
                let end = color_b.map(f64::from);
                ramp(layout, control, axis, |index, extent| {
                    color_mix(start, end, sample_center(index, extent))
                })
            }
            Self::BrushedMetal {
                color_a,
                color_b,
                streaks,
                seed,
                ..
            } => {
                let start = color_a.map(f64::from);
                let end = color_b.map(f64::from);
                raster(layout, control, |row| {
                    let amount = brushed(sample_center(row, height), streaks, seed);
                    let pixel = color_mix(start, end, amount);
                    move |_| pixel
                })
            }
            Self::Brick {
                brick_color,
                mortar_color,
                tiles,
                mortar_width,
                ..
            } => {
                let palette =
                    [brick_color, mortar_color].map(|color| srgb_rgba(color.map(f64::from)));
                raster(layout, control, |row| {
                    let course = tile_at_center(row, height, tiles[1]);
                    let offset = if course & 1 == 0 { 0.0 } else { 0.5 };
                    let horizontal =
                        near_boundary(cell_fraction(row, height, tiles[1]), mortar_width);
                    move |column| {
                        let at = (cell_fraction(column, width, tiles[0]) + offset).fract();
                        let mortar = horizontal || near_boundary(at, mortar_width);
                        palette[usize::from(mortar)]
                    }
                })
            }
            Self::MetallicRoughness {
                occlusion,
                roughness,
                metallic,
                ..
            } => {
                let pixel = [occlusion, roughness, metallic, 1.0].map(|lane| byte(f64::from(lane)));
                raster(layout, control, |_| move |_| pixel)
            }
            Self::NormalMap {
                height_source,
                strength,
                ..
            } => raster(layout, control, |row| {
                move |column| {
                    normal_pixel(
                        height_source,
                        f64::from(strength),
                        column,
                        row,
                        width,
                        height,
                    )
                }
            }),
        }
    }
}

fn ramp<const LANES: usize>(
    layout: Layout,
    control: CsgControl<'_>,
    axis: TextureAxis,
    sample: impl Fn(u32, u32) -> [u8; LANES],
) -> Result<Vec<u8>, ModelError> {
    match axis {
        TextureAxis::U => raster(layout, control, |_| {
            let sample = &sample;
            move |column| sample(column, layout.width)
        }),
        TextureAxis::V => raster(layout, control, |row| {
            let pixel = sample(row, layout.height);
            move |_| pixel
        }),
    }
}

fn raster<const LANES: usize, Row: Fn(u32) -> [u8; LANES]>(
    layout: Layout,
    control: CsgControl<'_>,
    start_row: impl Fn(u32) -> Row,
) -> Result<Vec<u8>, ModelError> {
    control.check()?;
    let mut pixels = buffer(layout.pixel_bytes)?;
    for row in 0..layout.height {
        let sample = start_row(row);
        for column in 0..layout.width {
            if column.is_multiple_of(4096) {
                control.check()?;
            }
            pixels.extend_from_slice(&sample(column));
        }
    }
    debug_assert_eq!(pixels.len(), layout.pixel_bytes);
    Ok(pixels)
}

fn tile_at_center(index: u32, extent: u32, count: u32) -> u64 {
    let (numerator, denominator) = cell_center(index, extent, count);
    numerator / denominator
}

fn cell_fraction(index: u32, extent: u32, count: u32) -> f64 {
    let (numerator, denominator) = cell_center(index, extent, count);
    (numerator % denominator) as f64 / denominator as f64
}

fn cell_center(index: u32, extent: u32, count: u32) -> (u64, u64) {
    // PNG bounds the extent to 31 bits, so the centered numerator fits in u64.
    (
        (2 * u64::from(index) + 1) * u64::from(count),
        2 * u64::from(extent),
    )
}

fn near_boundary(fraction: f64, width: f32) -> bool {
    width > 0.0 && fraction.min(1.0 - fraction) <= 0.5 * f64::from(width)
}

fn sample_center(index: u32, extent: u32) -> f64 {
    (f64::from(index) + 0.5) / f64::from(extent)
}

fn srgb_rgba([red, green, blue, alpha]: [f64; 4]) -> [u8; 4] {
    [
        srgb_byte(red),
        srgb_byte(green),
        srgb_byte(blue),
        byte(alpha),
    ]
}

fn color_mix(start: [f64; 4], end: [f64; 4], amount: f64) -> [u8; 4] {
    srgb_rgba(std::array::from_fn(|lane| {
        start[lane] + (end[lane] - start[lane]) * amount
    }))
}

fn srgb_byte(linear: f64) -> u8 {
    byte(if linear <= 0.003_130_8 {
        12.92 * linear
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    })
}

fn byte(linear: f64) -> u8 {
    (linear.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn brushed(position: f64, streaks: u32, seed: u64) -> f64 {
    let cell = position * f64::from(streaks);
    let index = cell.floor() as u32;
    let fraction = cell.fract();
    let t = fraction * fraction * (3.0 - 2.0 * fraction);
    let start = splitmix_unit(seed, index);
    let end = splitmix_unit(seed, next(index, streaks));
    start + (end - start) * t
}

fn splitmix_unit(seed: u64, index: u32) -> f64 {
    let mut value = seed.wrapping_add((u64::from(index) + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^= value >> 31;
    (value >> 11) as f64 * (1.0 / ((1u64 << 53) as f64))
}

fn height_at(source: HeightSourceDef, u: f64, v: f64) -> f64 {
    match source {
        HeightSourceDef::Sine { cycles } => {
            let waves = [u, v]
                .into_iter()
                .zip(cycles)
                .map(|(coord, cycles)| (std::f64::consts::TAU * f64::from(cycles) * coord).sin());
            0.5 + 0.25 * waves.sum::<f64>()
        }
        HeightSourceDef::BrushedMetal { streaks, seed } => brushed(v, streaks, seed),
    }
}

fn next(index: u32, extent: u32) -> u32 {
    if index == extent - 1 { 0 } else { index + 1 }
}

fn previous(index: u32, extent: u32) -> u32 {
    index.checked_sub(1).unwrap_or(extent - 1)
}

fn normal_pixel(
    source: HeightSourceDef,
    strength: f64,
    column: u32,
    row: u32,
    width: u32,
    height: u32,
) -> [u8; 3] {
    let u = sample_center(column, width);
    let v = sample_center(row, height);
    let ds = height_at(source, sample_center(next(column, width), width), v)
        - height_at(source, sample_center(previous(column, width), width), v);
    let dt = height_at(source, u, sample_center(next(row, height), height))
        - height_at(source, u, sample_center(previous(row, height), height));
    let tangent = -0.5 * f64::from(width) * ds * strength;
    let bitangent = 0.5 * f64::from(height) * dt * strength;
    let normal = normalize([tangent, bitangent, 1.0]).expect("finite gradient with nonzero Z");
    normal.map(|lane| byte(lane * 0.5 + 0.5))
}
