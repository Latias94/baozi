//! Maps Baozi PBR workflows to UsdPreviewSurface inputs and texture ports.
//!
//! Strict export rejects reported representation losses. Lenient export applies
//! the supported projection and records the omissions and approximations.

use baozi_core::{
    AlphaMode, BlendMode, Material, PbrMetallicRoughness, ShadingModel, SpecularFactors,
    TextureBinding, TextureChannel, TextureRole,
};

use baozi_export::{ExportContext, ExportError};

use super::super::layer::Value;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Input {
    Diffuse,
    Opacity,
    Metallic,
    Specular,
    Roughness,
    Emissive,
    Normal,
    Coat,
    CoatRoughness,
    Occlusion,
    Displacement,
}

impl Input {
    pub(super) const ALL: [Self; 11] = [
        Self::Diffuse,
        Self::Opacity,
        Self::Metallic,
        Self::Specular,
        Self::Roughness,
        Self::Emissive,
        Self::Normal,
        Self::Coat,
        Self::CoatRoughness,
        Self::Occlusion,
        Self::Displacement,
    ];

    pub(super) fn port(self) -> (&'static str, &'static str) {
        match self {
            Self::Diffuse => ("inputs:diffuseColor", "color3f"),
            Self::Opacity => ("inputs:opacity", "float"),
            Self::Metallic => ("inputs:metallic", "float"),
            Self::Specular => ("inputs:specularColor", "color3f"),
            Self::Roughness => ("inputs:roughness", "float"),
            Self::Emissive => ("inputs:emissiveColor", "color3f"),
            Self::Normal => ("inputs:normal", "normal3f"),
            Self::Coat => ("inputs:clearcoat", "float"),
            Self::CoatRoughness => ("inputs:clearcoatRoughness", "float"),
            Self::Occlusion => ("inputs:occlusion", "float"),
            Self::Displacement => ("inputs:displacement", "float"),
        }
    }

    pub(super) fn value(self, channels: [f32; 3]) -> Value {
        match self {
            Self::Diffuse | Self::Specular | Self::Emissive | Self::Normal => Value::Vec3(channels),
            _ => Value::Float(channels[0]),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Channels<'a> {
    Rgb(&'a [TextureChannel]),
    Scalar(TextureChannel),
}

pub(super) struct Preview {
    pub(super) values: [[f32; 3]; Input::ALL.len()],
    pub(super) specular_workflow: bool,
    pub(super) opacity_threshold: f32,
    pub(super) opacity_presence: bool,
    pub(super) ior: Option<f32>,
    unlit: bool,
    base_color_input: Option<Input>,
    coated: bool,
}

impl Preview {
    pub(super) fn read(
        material: &Material,
        location: &str,
        ctx: &mut ExportContext<'_>,
    ) -> Result<Self, ExportError> {
        let metallic = material.pbr_metallic_roughness.unwrap_or_default();
        let unlit = material.shading_model == ShadingModel::Unlit;
        let (color, metalness, roughness, specular) = match material.shading_model {
            ShadingModel::PbrMetallicRoughness => (
                metallic.base_color,
                metallic.metallic,
                metallic.roughness,
                None,
            ),
            ShadingModel::PbrSpecularGlossiness => {
                // Preview Surface takes roughness in both workflows, so invert glossiness.
                let factors = material.pbr_specular_glossiness.unwrap_or_default();
                (
                    factors.diffuse,
                    0.0,
                    1.0 - factors.glossiness,
                    Some(factors.specular),
                )
            }
            _ => {
                ctx.warn_loss(
                    "usd.shading_model",
                    format!(
                        "{location} uses {:?}, which Preview Surface cannot represent",
                        material.shading_model
                    ),
                )?;
                let color = material
                    .legacy
                    .filter(|_| {
                        material.shading_model == ShadingModel::LegacyPhong
                            && material.pbr_metallic_roughness.is_none()
                    })
                    .map_or(metallic.base_color, |legacy| {
                        let [red, green, blue] = legacy.diffuse.map(|lane| lane.min(1.0));
                        [red, green, blue, legacy.opacity]
                    });
                (
                    color,
                    0.0,
                    if unlit { 1.0 } else { metallic.roughness },
                    None,
                )
            }
        };
        let (opacity, opacity_threshold, opacity_presence) = match material.alpha_mode {
            // A zero cutoff accepts every valid alpha sample and behaves as opaque.
            AlphaMode::Opaque | AlphaMode::Mask { cutoff: 0.0 } => (1.0, 0.0, false),
            AlphaMode::Mask { cutoff } => (color[3], cutoff, false),
            AlphaMode::Blend(mode) => {
                if mode != BlendMode::Alpha {
                    ctx.warn_loss(
                        "usd.material_alpha",
                        format!("{location} uses {mode:?} blending, which Preview Surface cannot represent"),
                    )?;
                }
                (color[3], 0.0, true)
            }
            _ => {
                ctx.warn_loss(
                    "usd.material_alpha",
                    format!("{location} uses an unsupported alpha mode"),
                )?;
                (1.0, 0.0, false)
            }
        };
        let mut emissive = gain(
            material.emissive,
            material.emissive_strength,
            f32::MAX,
            "usd.material_factors",
            location,
            ctx,
        )?;
        let [red, green, blue, _] = color;
        let mut diffuse = [red, green, blue];
        let base_color_input = if unlit {
            for (emissive, base) in emissive.iter_mut().zip(diffuse) {
                *emissive = (*emissive + base).min(f32::MAX);
            }
            diffuse = [0.0; 3];
            material
                .binding(TextureRole::Emissive)
                .is_none()
                .then_some(Input::Emissive)
        } else {
            Some(Input::Diffuse)
        };
        let (coat, coat_roughness) = material.clearcoat.map_or_else(
            || {
                let weight = if material.binding(TextureRole::Clearcoat).is_some() {
                    1.0
                } else {
                    0.0
                };
                let roughness = if material.binding(TextureRole::ClearcoatRoughness).is_some() {
                    1.0
                } else {
                    0.01
                };
                (weight, roughness)
            },
            |factors| (factors.factor, factors.roughness),
        );
        let coat = if unlit { 0.0 } else { coat };
        let coated = coat != 0.0;
        if coated {
            // Preview Surface's single normal input describes both layers. Compare full
            // bindings so a shared image with different sampling still reports loss.
            let normal = material
                .binding(TextureRole::Normal)
                .copied()
                .map(|mut binding| {
                    binding.role = TextureRole::ClearcoatNormal;
                    binding
                });
            let mut coat_normals = material.bindings_for(TextureRole::ClearcoatNormal);
            if normal.as_ref() != coat_normals.next() || coat_normals.next().is_some() {
                ctx.warn_loss(
                    "usd.clearcoat_normal",
                    format!("{location} uses different normals for the base and clearcoat, which Preview Surface shares"),
                )?;
            }
        }
        warn_omitted(material, location, ctx)?;
        let mut values = [[0.0; 3]; Input::ALL.len()];
        for (slot, value) in [
            (Input::Diffuse, diffuse),
            (Input::Opacity, [opacity; 3]),
            (Input::Metallic, [metalness; 3]),
            (Input::Specular, specular.unwrap_or_default()),
            (Input::Roughness, [roughness; 3]),
            (Input::Emissive, emissive),
            (Input::Normal, [0.0, 0.0, 1.0]),
            (Input::Coat, [coat; 3]),
            (Input::CoatRoughness, [coat_roughness; 3]),
            (Input::Occlusion, [1.0; 3]),
        ] {
            values[slot as usize] = value;
        }
        Ok(Self {
            values,
            specular_workflow: specular.is_some(),
            opacity_threshold,
            opacity_presence,
            ior: material.ior,
            unlit,
            base_color_input,
            coated,
        })
    }

    pub(super) fn writes_constant(&self, input: Input) -> bool {
        match input {
            Input::Metallic => !self.specular_workflow,
            Input::Specular => self.specular_workflow,
            Input::CoatRoughness => self.coated,
            Input::Normal | Input::Occlusion | Input::Displacement => false,
            _ => true,
        }
    }

    pub(super) fn targets<'a>(
        &self,
        binding: &'a TextureBinding,
        location: &str,
        ctx: &mut ExportContext<'_>,
    ) -> Result<[Option<(Input, Channels<'a>)>; 2], ExportError> {
        use Channels::{Rgb, Scalar};
        use TextureRole::*;

        // Opacity consumes a texture channel only for presence blending or a positive cutoff.
        let alpha = self.opacity_presence || self.opacity_threshold > 0.0;
        let channels = binding.swizzle.as_slice();
        let scalar = |input| Some((input, Scalar(channels[0])));
        let rgb = |input| Some((input, Rgb(channels.get(..3).unwrap_or(channels))));
        let single = |target| Ok([target, None]);
        match binding.role {
            BaseColor | Diffuse => Ok([
                self.base_color_input.and_then(rgb),
                channels
                    .get(3)
                    .filter(|_| alpha)
                    .map(|&channel| (Input::Opacity, Scalar(channel))),
            ]),
            Opacity if alpha => single(scalar(Input::Opacity)),
            Emissive => single(rgb(Input::Emissive)),
            Normal | Metallic | Roughness | MetallicRoughness | Occlusion if self.unlit => {
                Ok([None; 2])
            }
            Normal => single(rgb(Input::Normal)),
            Metallic if !self.specular_workflow => single(scalar(Input::Metallic)),
            Roughness => single(scalar(Input::Roughness)),
            MetallicRoughness if !self.specular_workflow => Ok([
                scalar(Input::Metallic),
                Some((Input::Roughness, Scalar(channels[1]))),
            ]),
            Specular | SpecularColor if self.specular_workflow => single(rgb(Input::Specular)),
            SpecularGlossiness if self.specular_workflow => {
                if channels[3] != TextureChannel::One
                    && self.values[Input::Roughness as usize] != [1.0; 3]
                {
                    ctx.warn_loss(
                        "usd.texture_role",
                        format!("{location} samples glossiness, which the OpenUSD texture profile cannot invert to roughness"),
                    )?;
                }
                single(rgb(Input::Specular))
            }
            Occlusion => single(scalar(Input::Occlusion)),
            Displacement => single(scalar(Input::Displacement)),
            Clearcoat if self.coated => single(scalar(Input::Coat)),
            ClearcoatRoughness if self.coated => single(scalar(Input::CoatRoughness)),
            Opacity | Clearcoat | ClearcoatNormal | ClearcoatRoughness => Ok([None; 2]),
            _ => {
                ctx.warn_loss(
                    "usd.texture_role",
                    format!("{location} has no matching Preview Surface input"),
                )?;
                Ok([None; 2])
            }
        }
    }
}

pub(super) fn gain(
    value: [f32; 3],
    multiplier: f32,
    max: f32,
    code: &'static str,
    location: &str,
    ctx: &mut ExportContext<'_>,
) -> Result<[f32; 3], ExportError> {
    let value = value.map(|lane| lane * multiplier);
    if value.into_iter().any(|lane| lane > max) {
        ctx.warn_loss(
            code,
            format!("{location} has a product outside the OpenUSD input range; clamping it"),
        )?;
    }
    Ok(value.map(|lane| lane.min(max)))
}

fn warn_omitted(
    material: &Material,
    location: &str,
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    if !material.metadata.is_empty() {
        ctx.warn_loss(
            "usd.material_metadata",
            format!("{location} has unsupported metadata"),
        )?;
    }
    if material.double_sided {
        ctx.warn_loss(
            "usd.material_double_sided",
            format!(
                "{location} requests double-sided rendering, which is a geometry opinion in OpenUSD"
            ),
        )?;
    }
    // Neutrality is feature-specific. Some authored extensions still express a
    // shading opinion when their numeric factors equal the defaults.
    for (active, name) in [
        (
            !matches!(
                material.shading_model,
                ShadingModel::PbrMetallicRoughness | ShadingModel::Unlit
            ) && material
                .pbr_metallic_roughness
                .is_some_and(|factors| factors != PbrMetallicRoughness::default()),
            "non-primary metallic-roughness",
        ),
        (
            material.shading_model != ShadingModel::PbrSpecularGlossiness
                && material.pbr_specular_glossiness.is_some(),
            "non-primary specular-glossiness",
        ),
        (
            material.shading_model != ShadingModel::LegacyPhong && material.legacy.is_some(),
            "non-primary Phong",
        ),
        (material.toon.is_some(), "toon"),
        (
            material
                .specular
                .is_some_and(|factors| factors != SpecularFactors::default()),
            "dielectric specular",
        ),
        (
            material.dispersion.is_some_and(|value| value != 0.0),
            "dispersion",
        ),
        (
            material
                .transmission
                .is_some_and(|factors| factors.factor != 0.0),
            "transmission",
        ),
        (
            material
                .diffuse_transmission
                .is_some_and(|factors| factors.factor != 0.0),
            "diffuse transmission",
        ),
        (
            material
                .volume
                .is_some_and(|factors| factors.thickness != 0.0),
            "volume",
        ),
        (
            material
                .sheen
                .is_some_and(|factors| factors.color != [0.0; 3]),
            "sheen",
        ),
        (
            material
                .anisotropy
                .is_some_and(|factors| factors.strength != 0.0),
            "anisotropy",
        ),
        (
            material
                .iridescence
                .is_some_and(|factors| factors.factor != 0.0),
            "iridescence",
        ),
    ] {
        if active {
            ctx.warn_loss(
                "usd.material_factors",
                format!("{location} uses {name} factors, which Preview Surface cannot represent"),
            )?;
        }
    }
    Ok(())
}
