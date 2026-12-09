//! Named procedural textures and recipe material texture slots.

use std::collections::BTreeMap;

use baozi_core::{Scene, TextureId};
use serde::{Deserialize, Serialize};

use crate::budget::{ModelLedger, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};

use self::baked::{GeneratedTextures, RawPixels};
use self::external::BuildAssets;

pub(crate) mod baked;
pub(crate) mod external;
mod noise;
mod png;
mod sample;
mod slot;
pub(crate) mod svg;

pub(crate) use noise::perlin_fbm;
pub use slot::TextureSlotDef;

/// A procedural image sampled at pixel centers and embedded as an 8-bit PNG.
///
/// Color variants take linear RGBA and encode RGB in sRGB with linear alpha.
/// Packed ORM and normal maps encode data without a color transfer function.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum TextureDef {
    /// Alternating tiles with `color_a` in the cell at the UV origin.
    Checker {
        /// Number of pixel columns.
        width: u32,
        /// Number of pixel rows.
        height: u32,
        /// Linear RGBA for even tiles.
        color_a: [f32; 4],
        /// Linear RGBA for odd tiles.
        color_b: [f32; 4],
        /// Nonzero number of tiles along U and V.
        tiles: [u32; 2],
    },
    /// Alternating bands whose color varies along the selected axis.
    Stripes {
        /// Number of pixel columns.
        width: u32,
        /// Number of pixel rows.
        height: u32,
        /// Linear RGBA of even bands.
        color_a: [f32; 4],
        /// Linear RGBA of odd bands.
        color_b: [f32; 4],
        /// Nonzero number of bands along the selected axis.
        count: u32,
        /// Axis across the bands. The default is U.
        #[serde(default, skip_serializing_if = "default_axis")]
        axis: TextureAxis,
    },
    /// Lines centered on the boundaries of rectangular cells.
    Grid {
        /// Number of pixel columns.
        width: u32,
        /// Number of pixel rows.
        height: u32,
        /// Linear RGBA of the cell interiors.
        color_a: [f32; 4],
        /// Linear RGBA of the lines.
        color_b: [f32; 4],
        /// Nonzero number of cells along U and V.
        tiles: [u32; 2],
        /// Line width as a fraction of a cell along each axis, in `[0, 1]`.
        line_width: f32,
    },
    /// A linear color ramp along the selected axis.
    Gradient {
        /// Number of pixel columns.
        width: u32,
        /// Number of pixel rows.
        height: u32,
        /// Linear RGBA at coordinate zero.
        color_a: [f32; 4],
        /// Linear RGBA at coordinate one.
        color_b: [f32; 4],
        /// Axis along the ramp. The default is U.
        #[serde(default, skip_serializing_if = "default_axis")]
        axis: TextureAxis,
    },
    /// Horizontal streaks of seeded, smoothly interpolated noise.
    BrushedMetal {
        /// Number of pixel columns.
        width: u32,
        /// Number of pixel rows.
        height: u32,
        /// Linear RGBA at noise value zero.
        color_a: [f32; 4],
        /// Linear RGBA at noise value one.
        color_b: [f32; 4],
        /// Nonzero number of noise cells along V.
        streaks: u32,
        /// SplitMix64 seed.
        seed: u64,
    },
    /// Rectangular bricks with alternate courses offset by half a brick.
    Brick {
        /// Number of pixel columns.
        width: u32,
        /// Number of pixel rows.
        height: u32,
        /// Linear RGBA of the brick interiors.
        brick_color: [f32; 4],
        /// Linear RGBA of the mortar.
        mortar_color: [f32; 4],
        /// Nonzero number of columns and courses.
        tiles: [u32; 2],
        /// Mortar width as a fraction of each cell, in `[0, 1]`.
        mortar_width: f32,
    },
    /// An opaque texture packing occlusion, roughness, and metallic into R, G, and B.
    MetallicRoughness {
        /// Number of pixel columns.
        width: u32,
        /// Number of pixel rows.
        height: u32,
        /// Linear red channel in `[0, 1]`.
        occlusion: f32,
        /// Linear green channel in `[0, 1]`.
        roughness: f32,
        /// Linear blue channel in `[0, 1]`.
        metallic: f32,
    },
    /// A tangent-space RGB normal map from wrapped height derivatives in UV space.
    /// Positive green points toward the top of the image.
    NormalMap {
        /// Number of pixel columns.
        width: u32,
        /// Number of pixel rows.
        height: u32,
        /// Periodic scalar field sampled to construct the normals.
        height_source: HeightSourceDef,
        /// Nonnegative multiplier on the height gradient. The default is `1`.
        #[serde(default = "unit_strength", skip_serializing_if = "default_strength")]
        strength: f32,
    },
    /// Tileable fractal Brownian motion built from periodic Perlin noise.
    PerlinFbm {
        /// Number of pixel columns.
        width: u32,
        /// Number of pixel rows.
        height: u32,
        /// Linear RGBA at noise value zero.
        color_a: [f32; 4],
        /// Linear RGBA at noise value one.
        color_b: [f32; 4],
        /// Base lattice period along each UV axis, in `1..=256`.
        scale: u32,
        /// Number of octaves in `1..=6`. The period doubles each octave.
        octaves: u32,
        /// Amplitude multiplier per octave, in thousandths (`100..=900`).
        persistence_bp: u32,
        /// Seed for the lattice gradients.
        seed: u64,
    },
    /// Tileable distance to the nearest seeded feature point in a cell grid.
    WorleyCells {
        /// Number of pixel columns.
        width: u32,
        /// Number of pixel rows.
        height: u32,
        /// Linear RGBA at distance zero.
        color_a: [f32; 4],
        /// Linear RGBA at a distance of one cell or more.
        color_b: [f32; 4],
        /// Cells along each UV axis, in `1..=256`.
        cells: u32,
        /// Feature-point displacement from cell centers, in thousandths (`0..=1000`).
        jitter_bp: u32,
        /// Seed for feature-point positions.
        seed: u64,
    },
}

/// UV component used by one-dimensional color patterns.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextureAxis {
    /// Left to right.
    #[default]
    U,
    /// Top to bottom.
    V,
}

/// A periodic height field for [`TextureDef::NormalMap`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum HeightSourceDef {
    /// Sum of two sine waves, scaled to `[0, 1]`.
    Sine {
        /// Whole cycles along U and V. Zero disables the wave on that axis.
        cycles: [u32; 2],
    },
    /// The same seeded horizontal height streaks used by [`TextureDef::BrushedMetal`].
    BrushedMetal {
        /// Nonzero number of noise cells along V.
        streaks: u32,
        /// SplitMix64 seed.
        seed: u64,
    },
    /// The same periodic fractal noise used by [`TextureDef::PerlinFbm`].
    PerlinFbm {
        /// Base lattice period along each UV axis, in `1..=256`.
        scale: u32,
        /// Number of octaves in `1..=6`. The period doubles each octave.
        octaves: u32,
        /// Amplitude multiplier per octave, in thousandths (`100..=900`).
        persistence_bp: u32,
        /// Seed for the lattice gradients.
        seed: u64,
    },
    /// The same periodic nearest-feature distance used by [`TextureDef::WorleyCells`].
    Worley {
        /// Cells along each UV axis, in `1..=256`.
        cells: u32,
        /// Feature-point displacement from cell centers, in thousandths (`0..=1000`).
        jitter_bp: u32,
        /// Seed for feature-point positions.
        seed: u64,
    },
    /// Raised diamond peaks formed by intersecting diagonal grooves.
    DiamondKnurl {
        /// Periods of the diamond pattern along U, in `1..=256`.
        cells_u: u32,
        /// Periods of the diamond pattern along V, in `1..=256`.
        cells_v: u32,
        /// Height from groove to peak, in thousandths (`0..=1000`).
        depth_bp: u32,
    },
}

impl TextureDef {
    /// Validates dimensions and sample parameters without allocating pixels.
    pub fn validate(&self) -> Result<(), ModelError> {
        let (width, height) = self.dimensions();
        if width == 0 || height == 0 {
            return Err(invalid("texture dimensions must be nonzero"));
        }
        let valid = match self {
            Self::Checker {
                color_a,
                color_b,
                tiles,
                ..
            } => palette_in_range(color_a, color_b) && !tiles.contains(&0),
            Self::Stripes {
                color_a,
                color_b,
                count,
                ..
            } => palette_in_range(color_a, color_b) && *count != 0,
            Self::Grid {
                color_a,
                color_b,
                tiles,
                line_width,
                ..
            } => palette_in_range(color_a, color_b) && !tiles.contains(&0) && unit(*line_width),
            Self::Gradient {
                color_a, color_b, ..
            } => palette_in_range(color_a, color_b),
            Self::BrushedMetal {
                color_a,
                color_b,
                streaks,
                ..
            } => palette_in_range(color_a, color_b) && *streaks != 0,
            Self::Brick {
                brick_color,
                mortar_color,
                tiles,
                mortar_width,
                ..
            } => {
                palette_in_range(brick_color, mortar_color)
                    && !tiles.contains(&0)
                    && unit(*mortar_width)
            }
            Self::MetallicRoughness {
                occlusion,
                roughness,
                metallic,
                ..
            } => [*occlusion, *roughness, *metallic].into_iter().all(unit),
            Self::NormalMap {
                height_source,
                strength,
                ..
            } => height_source.valid() && strength.is_finite() && *strength >= 0.0,
            Self::PerlinFbm {
                color_a,
                color_b,
                scale,
                octaves,
                persistence_bp,
                ..
            } => palette_in_range(color_a, color_b) && valid_fbm(*scale, *octaves, *persistence_bp),
            Self::WorleyCells {
                color_a,
                color_b,
                cells,
                jitter_bp,
                ..
            } => palette_in_range(color_a, color_b) && valid_worley(*cells, *jitter_bp),
        };
        if !valid {
            return Err(invalid(
                "procedural texture factors must be in range and pattern counts must be nonzero",
            ));
        }
        Ok(())
    }

    fn dimensions(&self) -> (u32, u32) {
        match *self {
            Self::Checker { width, height, .. }
            | Self::Stripes { width, height, .. }
            | Self::Grid { width, height, .. }
            | Self::Gradient { width, height, .. }
            | Self::BrushedMetal { width, height, .. }
            | Self::Brick { width, height, .. }
            | Self::MetallicRoughness { width, height, .. }
            | Self::NormalMap { width, height, .. }
            | Self::PerlinFbm { width, height, .. }
            | Self::WorleyCells { width, height, .. } => (width, height),
        }
    }

    fn format(&self) -> png::Format {
        match self {
            Self::NormalMap { .. } => png::Format::Rgb,
            _ => png::Format::Rgba,
        }
    }

    fn noise_work_per_pixel(&self) -> usize {
        match *self {
            Self::PerlinFbm { octaves, .. } => octaves as usize,
            Self::WorleyCells { .. } => 1,
            Self::NormalMap { height_source, .. } => {
                // A normal evaluates the height twice along each axis.
                4 * match height_source {
                    HeightSourceDef::PerlinFbm { octaves, .. } => octaves as usize,
                    HeightSourceDef::Worley { .. } | HeightSourceDef::DiamondKnurl { .. } => 1,
                    HeightSourceDef::Sine { .. } | HeightSourceDef::BrushedMetal { .. } => 0,
                }
            }
            _ => 0,
        }
    }

    fn rasterize(
        &self,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<RawPixels, ModelError> {
        self.validate()?;
        let (width, height) = self.dimensions();
        ledger.check_texture_dimensions(width, height)?;
        let layout = png::Layout::new(width, height, self.format())?;
        let steps_per_pixel = self.noise_work_per_pixel();
        if steps_per_pixel != 0 {
            let pixels = product(width as usize, height as usize)?;
            ledger.charge_work(product(pixels, steps_per_pixel)?)?;
        }
        ledger.charge_texture_scratch(layout.pixel_bytes)?;
        let result = self.pixels(layout, control);
        if result.is_err() {
            ledger.release_texture_bytes(layout.pixel_bytes);
        }
        result.map(|pixels| RawPixels::authored(layout, pixels))
    }
}

impl HeightSourceDef {
    fn valid(self) -> bool {
        match self {
            Self::Sine { .. } => true,
            Self::BrushedMetal { streaks, .. } => streaks != 0,
            Self::PerlinFbm {
                scale,
                octaves,
                persistence_bp,
                ..
            } => valid_fbm(scale, octaves, persistence_bp),
            Self::Worley {
                cells, jitter_bp, ..
            } => valid_worley(cells, jitter_bp),
            Self::DiamondKnurl {
                cells_u,
                cells_v,
                depth_bp,
            } => valid_noise_period(cells_u) && valid_noise_period(cells_v) && depth_bp <= 1000,
        }
    }
}

pub(crate) fn lower_textures(
    definitions: &crate::recipe::TextureDefinitions,
    scene: &mut Scene,
    assets: &mut BuildAssets<'_>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(BTreeMap<String, TextureId>, GeneratedTextures), ModelError> {
    let mut generated = GeneratedTextures::new();
    let lowered = (|| {
        let mut textures = BTreeMap::new();
        for (name, definition) in definitions.iter() {
            control.check()?;
            let (pixels, clamp) = match definition {
                crate::recipe::TextureDef::Procedural(texture) => {
                    (texture.rasterize(ledger, control), false)
                }
                _ => (
                    external::texture_pixels(definition, assets, ledger, control),
                    true,
                ),
            };
            let id = generated
                .register_pixels(
                    scene,
                    pixels.map_err(|error| error.at_node(name))?,
                    name.clone(),
                    clamp,
                    ledger,
                    control,
                )
                .map_err(|error| error.at_node(name))?;
            if matches!(
                definition,
                crate::recipe::TextureDef::Procedural(TextureDef::NormalMap { .. })
            ) {
                let image = scene[id].image;
                scene[image].normal_handedness = baozi_core::NormalMapHandedness::OpenGl;
            }
            textures.insert(name.clone(), id);
        }
        Ok(textures)
    })();
    match lowered {
        Ok(textures) => Ok((textures, generated)),
        Err(error) => {
            generated.release_pixels(ledger);
            Err(error)
        }
    }
}

fn invalid(message: &str) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}

fn unit(value: f32) -> bool {
    (0.0..=1.0).contains(&value)
}

fn palette_in_range(first: &[f32; 4], second: &[f32; 4]) -> bool {
    first.iter().chain(second).copied().all(unit)
}

fn valid_noise_period(period: u32) -> bool {
    (1..=256).contains(&period)
}

fn valid_fbm(scale: u32, octaves: u32, persistence_bp: u32) -> bool {
    valid_noise_period(scale) && (1..=6).contains(&octaves) && (100..=900).contains(&persistence_bp)
}

fn valid_worley(cells: u32, jitter_bp: u32) -> bool {
    valid_noise_period(cells) && jitter_bp <= 1000
}

fn default_axis(axis: &TextureAxis) -> bool {
    *axis == TextureAxis::U
}

fn unit_strength() -> f32 {
    1.0
}

fn default_strength(value: &f32) -> bool {
    *value == unit_strength()
}
