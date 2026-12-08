use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::math::normalize;

use super::noise::{diamond_knurl, splitmix64, worley};
use super::png::{Layout, buffer};
use super::{HeightSourceDef, TextureAxis, TextureDef, perlin_fbm};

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
            Self::PerlinFbm {
                color_a,
                color_b,
                scale,
                octaves,
                persistence_bp,
                seed,
                ..
            } => noise_color(layout, control, color_a, color_b, |u, v| {
                perlin_fbm(u, v, scale, octaves, persistence_bp, seed)
            }),
            Self::WorleyCells {
                color_a,
                color_b,
                cells,
                jitter_bp,
                seed,
                ..
            } => noise_color(layout, control, color_a, color_b, |u, v| {
                worley(u, v, cells, jitter_bp, seed)
            }),
        }
    }
}

fn noise_color(
    layout: Layout,
    control: CsgControl<'_>,
    color_a: [f32; 4],
    color_b: [f32; 4],
    amount: impl Fn(f64, f64) -> f64,
) -> Result<Vec<u8>, ModelError> {
    let start = color_a.map(f64::from);
    let end = color_b.map(f64::from);
    raster(layout, control, |row| {
        let v = sample_center(row, layout.height);
        let amount = &amount;
        move |column| color_mix(start, end, amount(sample_center(column, layout.width), v))
    })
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
        control.check()?;
        let sample = start_row(row);
        for column in 0..layout.width {
            if column != 0 && column.is_multiple_of(1024) {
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
    let value = splitmix64(seed, u64::from(index));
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
        HeightSourceDef::PerlinFbm {
            scale,
            octaves,
            persistence_bp,
            seed,
        } => perlin_fbm(u, v, scale, octaves, persistence_bp, seed),
        HeightSourceDef::Worley {
            cells,
            jitter_bp,
            seed,
        } => worley(u, v, cells, jitter_bp, seed),
        HeightSourceDef::DiamondKnurl {
            cells_u,
            cells_v,
            depth_bp,
        } => diamond_knurl(u, v, cells_u, cells_v, depth_bp),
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
    let u = [previous(column, width), column, next(column, width)]
        .map(|index| sample_center(index, width));
    let v =
        [previous(row, height), row, next(row, height)].map(|index| sample_center(index, height));
    normal_from_taps(source, strength, u, v, width, height).map(|lane| byte(lane * 0.5 + 0.5))
}

fn normal_from_taps(
    source: HeightSourceDef,
    strength: f64,
    [left, u, right]: [f64; 3],
    [up, v, down]: [f64; 3],
    width: u32,
    height: u32,
) -> [f64; 3] {
    let ds = height_at(source, right, v) - height_at(source, left, v);
    let dt = height_at(source, u, down) - height_at(source, u, up);
    let tangent = -0.5 * f64::from(width) * ds * strength;
    let bitangent = 0.5 * f64::from(height) * dt * strength;
    normalize([tangent, bitangent, 1.0]).expect("finite gradient with nonzero Z")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::budget::{ModelBudget, ModelLedger};
    use crate::error::ModelErrorKind;

    #[test]
    fn noise_maps_use_linear_palettes_and_expected_cell_centers() {
        let definition = TextureDef::PerlinFbm {
            width: 1,
            height: 1,
            color_a: [0.0; 4],
            color_b: [0.5, 1.0, 0.25, 1.0],
            scale: 2,
            octaves: 6,
            persistence_bp: 900,
            seed: u64::MAX,
        };
        let layout = Layout::new(1, 1, definition.format()).unwrap();
        // The pixel center is a lattice point in every octave and mixes the palette equally.
        assert_eq!(
            definition.pixels(layout, CsgControl::default()).unwrap(),
            [137, 188, 99, 128]
        );
        assert_eq!(worley(0.25, 0.25, 2, 0, u64::MAX), 0.0);
        assert_eq!(worley(0.0, 0.25, 2, 0, u64::MAX), 0.5);
        assert_eq!(diamond_knurl(0.25, 0.0, 2, 3, 750), 0.75);
        assert_eq!(diamond_knurl(0.25, 0.5, 2, 3, 750), 0.0);
    }

    #[test]
    fn periodic_heights_and_four_tap_normals_match_at_both_uv_seams() {
        let height_sources = [
            HeightSourceDef::PerlinFbm {
                scale: 7,
                octaves: 4,
                persistence_bp: 625,
                seed: u64::MAX,
            },
            HeightSourceDef::Worley {
                cells: 11,
                jitter_bp: 1000,
                seed: u64::MAX,
            },
            HeightSourceDef::DiamondKnurl {
                cells_u: 19,
                cells_v: 17,
                depth_bp: 750,
            },
        ];
        let (width, height) = (64, 128);
        let taps = |coord, extent| {
            let step = 1.0 / f64::from(extent);
            [coord - step, coord, coord + step]
        };
        let near_edge = 1.0 / 4_294_967_296.0;
        for source in height_sources {
            for along_u in [true, false] {
                for other in [0.0, 0.0625, 0.265625, 0.515625, 0.984375, 1.0] {
                    let sample = |edge| {
                        let (u, v) = if along_u {
                            (edge, other)
                        } else {
                            (other, edge)
                        };
                        (
                            height_at(source, u, v),
                            normal_from_taps(
                                source,
                                0.5,
                                taps(u, width),
                                taps(v, height),
                                width,
                                height,
                            ),
                        )
                    };
                    assert_eq!(sample(0.0), sample(1.0), "{source:?}, {along_u}, {other}");
                    let (left, left_normal) = sample(near_edge);
                    let (right, right_normal) = sample(1.0 - near_edge);
                    assert!((left - right).abs() < 1e-6, "{source:?}");
                    for (left, right) in left_normal.into_iter().zip(right_normal) {
                        assert!((left - right).abs() < 1e-6, "{source:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn noise_work_and_texture_bytes_fit_exactly_at_the_budget_boundary() {
        use baozi_core::{ImageData, Scene};

        use crate::external::NoopAssetResolver;
        use crate::recipe::TextureDefinitions;
        use crate::texture::{external::BuildAssets, lower_textures};

        let perlin =
            json!({"kind":"perlin_fbm", "scale":7, "octaves":3, "persistence_bp":500, "seed":42});
        let worley = json!({"kind":"worley", "cells":7, "jitter_bp":1000, "seed":42});
        let knurl = json!({"kind":"diamond_knurl", "cells_u":7, "cells_v":11, "depth_bp":750});
        let (width, height) = (7, 11);
        let normal = |height_source| json!({"kind":"normal_map", "width":width, "height":height, "height_source":height_source});
        let color = |mut source: serde_json::Value, kind| {
            source["kind"] = json!(kind);
            source["width"] = json!(width);
            source["height"] = json!(height);
            source["color_a"] = json!([0, 0, 0, 0]);
            source["color_b"] = json!([1, 1, 1, 1]);
            source
        };
        for (input, channels, steps_per_pixel) in [
            (color(perlin.clone(), "perlin_fbm"), 4, 3),
            (color(worley.clone(), "worley_cells"), 4, 1),
            (normal(perlin), 3, 12),
            (normal(worley), 3, 4),
            (normal(knurl), 3, 4),
        ] {
            let definition: TextureDef = serde_json::from_value(input).unwrap();
            let pixel_count = width * height;
            let pixel_bytes = pixel_count * channels;
            let work = pixel_count * steps_per_pixel;
            let budget = ModelBudget {
                max_triangles: 0,
                max_texture_dimension: height as u32,
                max_textures: 1,
                ..ModelBudget::default()
            };
            let mut definitions = TextureDefinitions::default();
            definitions.insert("noise".into(), definition);
            let build = |ledger: &mut ModelLedger| {
                let mut scene = Scene::new();
                let mut resolver = NoopAssetResolver;
                let mut assets = BuildAssets::new(&mut resolver);
                let (_, generated) = lower_textures(
                    &definitions,
                    &mut scene,
                    &mut assets,
                    ledger,
                    CsgControl::default(),
                )?;
                let ImageData::Encoded { bytes, .. } = &scene.images[0].data else {
                    panic!("expected a PNG");
                };
                assert_eq!(ledger.usage().texture_bytes, pixel_bytes + bytes.len());
                generated.release_pixels(ledger);
                assert_eq!(ledger.usage().texture_bytes, bytes.len());
                Ok::<_, ModelError>(bytes.len())
            };
            let mut ledger = ModelLedger::new(&budget);
            let preexisting_work = ledger.max_work_steps() - work;
            ledger.charge_work(preexisting_work).unwrap();
            let png_bytes = build(&mut ledger).unwrap();
            let peak = ledger.usage().peak_texture_bytes;
            assert!(peak > pixel_bytes + png_bytes);
            assert_eq!(
                ledger.charge_work(1).unwrap_err().kind,
                ModelErrorKind::BudgetExceeded
            );

            let mut ledger = ModelLedger::new(&ModelBudget {
                max_total_texture_bytes: peak,
                ..budget.clone()
            });
            ledger.charge_work(preexisting_work).unwrap();
            assert_eq!(build(&mut ledger).unwrap(), png_bytes);
            assert_eq!(ledger.usage().peak_texture_bytes, peak);

            let mut ledger = ModelLedger::new(&budget);
            ledger.charge_work(preexisting_work + 1).unwrap();
            let error = build(&mut ledger).unwrap_err();
            assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
            assert!(error.message.contains("work steps"), "{error}");

            let mut ledger = ModelLedger::new(&ModelBudget {
                max_total_texture_bytes: peak - 1,
                ..budget
            });
            let error = build(&mut ledger).unwrap_err();
            assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
            assert!(error.message.contains("texture bytes"), "{error}");
            assert_eq!(ledger.usage().texture_bytes, 0);
        }
    }

    #[test]
    fn noise_pixels_poll_control() {
        let definition = TextureDef::PerlinFbm {
            width: 1,
            height: 1,
            color_a: [0.0; 4],
            color_b: [1.0; 4],
            scale: 1,
            octaves: 1,
            persistence_bp: 500,
            seed: 0,
        };
        let layout = Layout::new(1, 1, definition.format()).unwrap();
        let cancel = baozi_core::CancellationToken::default();
        cancel.cancel();
        let control = CsgControl {
            cancel: Some(&cancel),
            ..CsgControl::default()
        };
        let error = definition.pixels(layout, control).unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::Cancelled);
    }
}
