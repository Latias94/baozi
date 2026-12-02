//! Projects texture bindings to UsdUVTexture and Preview Surface connections.
//!
//! Primvar readers supply UVs and UsdTransform2d carries the folded transform.
//! The image cache stages PNG or JPEG sidecars or supplies relative USDZ member paths.

use baozi_core::{
    ColorInterpretation, Sampler, Scene, TextureAddressMode, TextureBinding, TextureBlendOp,
    TextureChannel, TextureId, TextureRole, TextureTransform,
};

use baozi_export::{ExportContext, ExportError};

use super::image::Images;
use super::preview::{Channels, Input, Preview, gain};

mod network;

pub(super) struct Sources<'scene, 'uses> {
    pub(super) scene: &'scene Scene,
    pub(super) uv_sets: Option<&'uses [bool]>,
    pub(super) material: usize,
}

#[derive(Default)]
pub(super) struct Textures {
    groups: Vec<Group>,
    claimed: [bool; Input::ALL.len()],
}

#[derive(Clone, Copy, PartialEq)]
struct Coordinates {
    set: u32,
    translation: [f32; 2],
    scale: [f32; 2],
    degrees: f32,
}

impl Coordinates {
    fn new(set: u32, transform: TextureTransform) -> Option<Self> {
        // Fold the authored pivot into translation for UsdTransform2d's origin-based TRS.
        let (_, translation) = transform.to_affine2d();
        let translation = translation.map(|lane| lane as f32);
        let radians = f64::from(transform.rotation);
        let radians = if radians.abs() > std::f64::consts::TAU {
            let (sin, cos) = radians.sin_cos();
            sin.atan2(cos)
        } else {
            radians
        };
        translation.into_iter().all(f32::is_finite).then_some(Self {
            set,
            translation,
            scale: transform.scale.to_array(),
            degrees: radians.to_degrees() as f32,
        })
    }

    fn is_identity(self) -> bool {
        self.translation == [0.0; 2] && self.scale == [1.0; 2] && self.degrees == 0.0
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Output {
    Rgb,
    Scalar(usize),
}

impl Output {
    fn port(self) -> (&'static str, &'static str) {
        match self {
            Self::Rgb => ("outputs:rgb", "float3"),
            Self::Scalar(lane) => (
                ["outputs:r", "outputs:g", "outputs:b", "outputs:a"][lane],
                "float",
            ),
        }
    }

    fn lanes(self) -> &'static [usize] {
        match self {
            Self::Rgb => &[0, 1, 2],
            Self::Scalar(lane) => [&[0][..], &[1], &[2], &[3]][lane],
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Adjustment {
    scale: f32,
    bias: f32,
    fallback: f32,
}

impl Adjustment {
    const UNIT: Self = Self {
        scale: 1.0,
        bias: 0.0,
        fallback: 1.0,
    };
}

struct Group {
    texture: TextureId,
    coordinates: Coordinates,
    wraps: [&'static str; 2],
    color: Option<&'static str>,
    adjustments: [Option<Adjustment>; 4],
    targets: Vec<(Input, Output)>,
}

impl Group {
    fn add(&mut self, sample: &Sample) -> bool {
        // A single shader shares its UV and color-space settings and one adjustment
        // per channel. Incompatible bindings require separate shader nodes.
        if self.texture != sample.texture
            || self.coordinates != sample.coordinates
            || self
                .color
                .zip(sample.color)
                .is_some_and(|(left, right)| left != right)
            || sample
                .output
                .lanes()
                .iter()
                .zip(sample.adjustments)
                .any(|(&lane, adjustment)| {
                    self.adjustments[lane].is_some_and(|previous| previous != adjustment)
                })
        {
            return false;
        }
        self.color = self.color.or(sample.color);
        for (&lane, adjustment) in sample.output.lanes().iter().zip(sample.adjustments) {
            self.adjustments[lane] = Some(adjustment);
        }
        self.targets.push((sample.input, sample.output));
        true
    }
}

struct Sample {
    texture: TextureId,
    input: Input,
    output: Output,
    color: Option<&'static str>,
    coordinates: Coordinates,
    adjustments: [Adjustment; 3],
}

impl Textures {
    pub(super) fn add<'scene>(
        &mut self,
        preview: &mut Preview,
        binding: &TextureBinding,
        sources: &Sources<'scene, '_>,
        images: &mut Images<'scene>,
        ctx: &mut ExportContext<'_>,
    ) -> Result<(), ExportError> {
        let location = format!(
            "OpenUSD material {} {:?} binding",
            sources.material, binding.role
        );
        let targets = preview.targets(binding, &location, ctx)?;
        if targets.iter().all(Option::is_none) {
            return Ok(());
        }
        let resource = sources
            .scene
            .resolve_texture_binding(binding)
            .ok_or_else(|| {
                ExportError::invalid_data(format!("{location} has an invalid texture resource"))
            })?;
        for (input, channels) in targets.into_iter().flatten() {
            let index = input as usize;
            // Base-color strength scales RGB. Opacity keeps its own material factor.
            let strength = if input == Input::Opacity
                && matches!(binding.role, TextureRole::BaseColor | TextureRole::Diffuse)
            {
                1.0
            } else {
                binding.strength
            };
            let factors = preview.values[index];
            if !matches!(
                binding.blend_op,
                TextureBlendOp::Replace | TextureBlendOp::Multiply
            ) {
                ctx.warn_loss(
                    "usd.texture_blend",
                    format!(
                        "{location} uses {:?} blending; approximating it as multiplication",
                        binding.blend_op
                    ),
                )?;
            }
            let has_factor = !matches!(
                input,
                Input::Normal | Input::Occlusion | Input::Displacement
            );
            if has_factor && factors == [0.0; 3] {
                continue;
            }
            if strength == 0.0 && input != Input::Normal {
                if has_factor && self.claim(input, &location, ctx)? {
                    preview.values[index] = [0.0; 3];
                }
                continue;
            }
            let constant = match channels {
                Channels::Scalar(TextureChannel::Zero) => Some(0.0),
                Channels::Scalar(TextureChannel::One) => Some(1.0),
                _ => None,
            };
            if let Some(constant) = constant {
                match input {
                    Input::Displacement | Input::Occlusion => {
                        if input == Input::Displacement && constant != 0.0
                            || input == Input::Occlusion && constant != 1.0
                        {
                            ctx.warn_loss(
                                "usd.texture_swizzle",
                                format!("{location} has a non-neutral constant the OpenUSD profile cannot project"),
                            )?;
                        }
                    }
                    _ => {
                        if (constant == 0.0 || strength != 1.0)
                            && self.claim(input, &location, ctx)?
                        {
                            preview.values[index] =
                                factor(input, factors, strength * constant, &location, ctx)?;
                        }
                    }
                }
                continue;
            }
            let Some(encoding) = images.inspect(resource.texture.image, resource.image, ctx)?
            else {
                continue;
            };
            use TextureChannel::{Alpha, Blue, Green, Red};
            let output = match channels {
                Channels::Rgb([Red, Green, Blue]) => Output::Rgb,
                Channels::Rgb([Red, Red, Red]) if encoding.gray => Output::Rgb,
                Channels::Scalar(Red) => Output::Scalar(0),
                Channels::Scalar(Green) => Output::Scalar(1),
                Channels::Scalar(Blue) => Output::Scalar(2),
                Channels::Scalar(Alpha)
                    if input == Input::Opacity && !encoding.alpha && strength == 1.0 =>
                {
                    continue;
                }
                Channels::Scalar(Alpha) => Output::Scalar(3),
                _ => {
                    ctx.warn_loss(
                        "usd.texture_swizzle",
                        format!(
                            "{location} cannot use {:?} as a single OpenUSD texture output",
                            binding.swizzle
                        ),
                    )?;
                    continue;
                }
            };
            // The material network shares one primvar name across all bound primitives.
            if sources
                .uv_sets
                .is_some_and(|sets| sets.get(binding.uv_set as usize) != Some(&true))
            {
                ctx.warn_loss(
                    "usd.texture_coordinates",
                    format!(
                        "{location} needs a two-component projected UV set {} on every bound primitive",
                        binding.uv_set
                    ),
                )?;
                continue;
            }
            let Some(coordinates) = Coordinates::new(binding.uv_set, binding.transform) else {
                ctx.warn_loss(
                    "usd.texture_transform",
                    format!("{location} translation after folding the pivot exceeds the OpenUSD float range"),
                )?;
                continue;
            };
            // Alpha stays linear for both raw and sRGB texture sampling.
            let color = match (output, binding.color_interpretation) {
                (Output::Scalar(3), _) => None,
                (_, ColorInterpretation::SrgbColor) => Some("sRGB"),
                (_, ColorInterpretation::Data | ColorInterpretation::LinearColor) => Some("raw"),
                _ => {
                    ctx.warn_loss(
                        "usd.texture_color_space",
                        format!("{location} uses an unsupported color interpretation"),
                    )?;
                    continue;
                }
            };
            if !self.claim(input, &location, ctx)? {
                continue;
            }
            if !resource.texture.metadata.is_empty() {
                ctx.warn_loss(
                    "usd.texture_metadata",
                    format!(
                        "OpenUSD texture {} has unsupported metadata",
                        binding.texture.index()
                    ),
                )?;
            }
            let sample = Sample {
                texture: binding.texture,
                input,
                output,
                color,
                coordinates,
                adjustments: adjustments(input, factors, strength, &location, ctx)?,
            };
            if !self.groups.iter_mut().any(|group| group.add(&sample)) {
                let wraps = sampler(
                    resource.sampler,
                    resource.texture.sampler.map(|id| id.index()),
                    ctx,
                )?;
                let mut group = Group {
                    texture: sample.texture,
                    coordinates,
                    wraps,
                    color: None,
                    adjustments: [None; 4],
                    targets: Vec::new(),
                };
                group.add(&sample);
                self.groups.push(group);
            }
        }
        Ok(())
    }

    fn claim(
        &mut self,
        input: Input,
        location: &str,
        ctx: &mut ExportContext<'_>,
    ) -> Result<bool, ExportError> {
        let claimed = &mut self.claimed[input as usize];
        if *claimed {
            ctx.warn_loss(
                "usd.texture_layers",
                format!(
                    "{location} competes for the {input:?} input; keeping the first usable layer"
                ),
            )?;
            return Ok(false);
        }
        *claimed = true;
        Ok(true)
    }
}

fn factor(
    input: Input,
    factors: [f32; 3],
    strength: f32,
    location: &str,
    ctx: &mut ExportContext<'_>,
) -> Result<[f32; 3], ExportError> {
    let max = if input == Input::Emissive {
        f32::MAX
    } else {
        1.0
    };
    gain(
        factors,
        strength,
        max,
        "usd.texture_strength",
        location,
        ctx,
    )
}

fn adjustments(
    input: Input,
    factors: [f32; 3],
    strength: f32,
    location: &str,
    ctx: &mut ExportContext<'_>,
) -> Result<[Adjustment; 3], ExportError> {
    Ok(match input {
        Input::Normal => {
            if strength != 1.0 {
                ctx.warn_loss(
                    "usd.texture_strength",
                    format!("{location} has non-unit normal strength; using unit strength"),
                )?;
            }
            // Remap UNORM normal samples to signed tangent-space directions.
            [0.5, 0.5, 1.0].map(|fallback| Adjustment {
                scale: 2.0,
                bias: -1.0,
                fallback,
            })
        }
        Input::Occlusion => {
            [Adjustment {
                scale: strength,
                bias: 1.0 - strength,
                fallback: 1.0,
            }; 3]
        }
        Input::Displacement => {
            [Adjustment {
                scale: strength,
                bias: 0.0,
                fallback: 0.0,
            }; 3]
        }
        _ => factor(input, factors, strength, location, ctx)?.map(|scale| Adjustment {
            scale,
            ..Adjustment::UNIT
        }),
    })
}

fn sampler(
    value: Option<&Sampler>,
    index: Option<usize>,
    ctx: &mut ExportContext<'_>,
) -> Result<[&'static str; 2], ExportError> {
    let default = Sampler::default();
    let (Some(value), Some(index)) = (value, index) else {
        return Ok(["repeat"; 2]);
    };
    if value.minification != default.minification
        || value.magnification != default.magnification
        || value.mipmap != default.mipmap
    {
        ctx.warn_loss(
            "usd.texture_filter",
            format!("OpenUSD sampler {index} uses filtering outside the Preview Surface profile"),
        )?;
    }
    if !value.metadata.is_empty() {
        ctx.warn_loss(
            "usd.texture_metadata",
            format!("OpenUSD sampler {index} has unsupported metadata"),
        )?;
    }
    let mut wraps = ["repeat"; 2];
    for (wrap, mode) in wraps.iter_mut().zip([value.address_u, value.address_v]) {
        *wrap = match mode {
            TextureAddressMode::Repeat => "repeat",
            TextureAddressMode::MirroredRepeat => "mirror",
            TextureAddressMode::ClampToEdge => "clamp",
            TextureAddressMode::ClampToBorder => "black",
            _ => {
                ctx.warn_loss("usd.texture_wrap", format!("OpenUSD sampler {index} cannot retain {mode:?} addressing; using a black border"))?;
                "black"
            }
        };
    }
    Ok(wraps)
}
