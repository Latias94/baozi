//! Named procedural textures and recipe material texture slots.

use std::collections::BTreeMap;

use baozi_core::{Image, ImageData, Scene, Texture, TextureId};
use serde::{Deserialize, Serialize};

use crate::budget::{ModelLedger, overflow};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};

mod png;
mod sample;
mod slot;

pub use slot::TextureSlotDef;

/// A procedural image sampled at pixel centers and embedded as an 8-bit PNG.
///
/// Color variants take linear RGBA and encode RGB in sRGB with linear alpha.
/// Packed ORM and normal maps encode data without a color transfer function.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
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
            } => {
                !matches!(
                    height_source,
                    HeightSourceDef::BrushedMetal { streaks: 0, .. }
                ) && strength.is_finite()
                    && *strength >= 0.0
            }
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
            | Self::NormalMap { width, height, .. } => (width, height),
        }
    }

    fn format(&self) -> png::Format {
        match self {
            Self::NormalMap { .. } => png::Format::Rgb,
            _ => png::Format::Rgba,
        }
    }

    fn encode(
        &self,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Vec<u8>, ModelError> {
        self.validate()?;
        let (width, height) = self.dimensions();
        let layout = png::Layout::new(width, height, self.format())?;
        ledger.charge_texture(layout.working_bytes()?, width, height)?;
        let pixels = self.pixels(layout, control)?;
        layout.encode(&pixels, control)
    }
}

pub(crate) fn lower_textures(
    definitions: &BTreeMap<String, TextureDef>,
    scene: &mut Scene,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<BTreeMap<String, TextureId>, ModelError> {
    let mut textures = BTreeMap::new();
    for (name, definition) in definitions {
        control.check()?;
        let bytes = definition
            .encode(ledger, control)
            .map_err(|error| error.at_node(name))?;
        u32::try_from(scene.images.len()).map_err(|_| overflow())?;
        u32::try_from(scene.textures.len()).map_err(|_| overflow())?;
        let mut image = Image::new(ImageData::Encoded {
            bytes: bytes.into(),
            media_type: Some("image/png".into()),
            uri: None,
        });
        image.name = Some(name.clone());
        let mut texture = Texture::new(scene.add_image(image));
        texture.name = Some(name.clone());
        textures.insert(name.clone(), scene.add_texture(texture));
    }
    Ok(textures)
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

fn default_axis(axis: &TextureAxis) -> bool {
    *axis == TextureAxis::U
}

fn unit_strength() -> f32 {
    1.0
}

fn default_strength(value: &f32) -> bool {
    *value == unit_strength()
}
