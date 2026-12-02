//! Lower FBX shader profiles such as Standard Surface, StingrayPBS and 3ds Max PBR.
//! Map switches and shader-specific defaults determine whether textures replace
//! or modulate authored factors. Blender's legacy Phong route is separate.

use std::f64::consts::TAU;

use baozi_core::{
    AlphaMode, AnisotropyFactors, BlendMode, ClearcoatFactors, IridescenceFactors, Material,
    PbrMetallicRoughness, PbrSpecularGlossiness, ShadingModel, SheenFactors, SpecularFactors,
    TextureBlendOp, TextureRole, TransmissionFactors, VolumeFactors,
};
use baozi_import::{ImportContext, ImportError};

use crate::properties::PropertySet;
use crate::tree::FbxNode;

use super::inputs::{Field, Inputs};
use super::legacy::{narrow, nonnegative, unit, weighted_color};
use super::shader::{Profile, Shader};
use super::slots::{ProfileSlot, unsupported_lobe};
use super::textures::MaterialTextures;

pub(super) fn read<'tree>(
    shader: &Shader<'_, 'tree>,
    template: Option<&'tree FbxNode<'_>>,
    material: &mut Material,
    textures: &mut MaterialTextures<'_, 'tree, '_>,
    context: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    use Field::*;
    use TextureRole as Role;

    let object = textures.object;
    let profile = shader.profile;
    let props = PropertySet::new(object.element, template);
    let inputs = Inputs::read(object.element, template, shader, textures.budget, context)?;
    if let Some(double_sided) = inputs.switch(DoubleSided)? {
        material.double_sided = double_sided;
    }
    // Resolve the exporter convention once so scalar factors and map slots
    // agree about whether the authored value describes roughness or gloss.
    let roughness_inverted = match inputs.number(UseGlossiness)? {
        Some(value) => (0.5..=1.5).contains(&value),
        None => inputs
            .switch(RoughnessInverted)?
            .unwrap_or(profile == Profile::MaxSpecGloss),
    };
    let coat_inverted = inputs.switch(CoatRoughnessInverted)?.unwrap_or(false);
    let slots = textures.collect(context, |property, context| {
        let semantic = shader.semantic(property);
        if !inputs.max_map_enabled(property)?
            || (semantic != property && !inputs.max_map_enabled(semantic)?)
        {
            return Ok(None);
        }
        ProfileSlot::read(
            profile,
            semantic,
            &inputs,
            roughness_inverted,
            object.id,
            context,
        )
    })?;

    let mut replacements = Replacements::default();
    for (source, slot) in slots {
        let role = slot.role;
        let loaded = textures.bind(material, source, role, context, |binding| {
            let strength = match role {
                Role::Normal => inputs
                    .number(NormalStrength)?
                    .or(if profile == Profile::MaxGltf {
                        inputs.number(Normal)?
                    } else {
                        props.number("BumpFactor")?
                    }),
                Role::ClearcoatNormal => {
                    inputs
                        .number(CoatNormalStrength)?
                        .or(if profile == Profile::MaxGltf {
                            inputs.number(CoatNormal)?
                        } else {
                            None
                        })
                }
                Role::Height => props.number("BumpFactor")?,
                Role::Displacement => inputs
                    .number(DisplacementStrength)?
                    .or(props.number("DisplacementFactor")?),
                Role::Occlusion if profile == Profile::MaxGltf => {
                    binding.strength = unit(inputs.number(Occlusion)?.unwrap_or(1.0));
                    return Ok(());
                }
                _ => None,
            };
            binding.strength = narrow(strength.unwrap_or(1.0))?;
            if coat_inverted && role == Role::ClearcoatRoughness {
                binding.blend_op = TextureBlendOp::Subtract;
            }
            Ok(())
        })?;
        // A replacement map needs a neutral multiplier, but only if it
        // survived image policy and loading. Otherwise keep the scalar fallback.
        if loaded && slot.replaces_factor {
            match role {
                Role::BaseColor => replacements.color = true,
                Role::Metallic => replacements.metallic = true,
                Role::Roughness => replacements.roughness = true,
                Role::Emissive => replacements.emissive = true,
                Role::Opacity => replacements.opacity = true,
                _ => {}
            }
        }
    }

    if profile.standard_surface() {
        for field in [
            Subsurface,
            DiffuseRoughness,
            CoatColor,
            CoatIor,
            TransmissionScatter,
        ] {
            if let Some((name, neutral)) = unsupported_lobe(field)
                && inputs
                    .rgb_or_scalar(field)?
                    .is_some_and(|rgb| rgb != neutral)
            {
                context.recover(
                    "fbx.material_lobe",
                    format!(
                        "FBX material {} uses unsupported shader input {name}",
                        object.id
                    ),
                    None,
                )?;
            }
        }
    }

    let color = inputs.color(BaseColor)?;
    let rgb = if replacements.color {
        [1.0; 3]
    } else if let Some((rgb, _)) = color {
        rgb
    } else {
        weighted_color(
            object.element,
            template,
            &["DiffuseColor", "Diffuse"],
            "DiffuseFactor",
            [1.0; 3],
        )?
        .map(f64::from)
    };
    let opacity = opacity(
        &inputs,
        color.and_then(|(_, alpha)| alpha),
        replacements.opacity,
        props,
        object.id,
        context,
    )?;
    let weight = if replacements.color {
        1.0
    } else {
        inputs.number(BaseWeight)?.unwrap_or(1.0)
    };
    let base = rgb.map(|channel| unit(channel * weight));
    let [r, g, b] = base;
    let rgba = [r, g, b, opacity];
    let roughness = roughness(&inputs, profile, roughness_inverted, replacements.roughness)?;
    if profile == Profile::MaxSpecGloss {
        material.shading_model = ShadingModel::PbrSpecularGlossiness;
        material.pbr_specular_glossiness = Some(PbrSpecularGlossiness {
            diffuse: rgba,
            specular: inputs
                .color(SpecularColor)?
                .map_or([1.0; 3], |(rgb, _)| rgb)
                .map(unit),
            glossiness: unit(1.0 - roughness),
        });
    } else {
        let metallic = if replacements.metallic {
            1.0
        } else {
            let default = profile == Profile::MaxGltf
                || has(material, Role::Metallic)
                || has(material, Role::MetallicRoughness);
            inputs
                .number(Metallic)?
                .unwrap_or(if default { 1.0 } else { 0.0 })
        };
        material.pbr_metallic_roughness = Some(PbrMetallicRoughness {
            base_color: rgba,
            metallic: unit(metallic),
            roughness: unit(roughness),
        });
    }

    material.alpha_mode = alpha_mode(profile, &inputs, opacity, material, object.id, context)?;
    apply_emission(
        profile,
        &inputs,
        material,
        replacements.emissive,
        object.element,
        template,
    )?;
    apply_lobes(profile, &inputs, material, coat_inverted)?;
    Ok(())
}

#[derive(Default)]
struct Replacements {
    color: bool,
    metallic: bool,
    roughness: bool,
    emissive: bool,
    opacity: bool,
}

fn has(material: &Material, role: TextureRole) -> bool {
    material.binding(role).is_some()
}

fn opacity(
    inputs: &Inputs<'_, '_>,
    base_alpha: Option<f64>,
    replace: bool,
    props: PropertySet<'_, '_>,
    id: i64,
    context: &mut ImportContext<'_>,
) -> Result<f32, ImportError> {
    if replace {
        return Ok(1.0);
    }
    if let Some([r, g, b]) = inputs.rgb_or_scalar(Field::Opacity)? {
        if r != g || r != b {
            // Baozi opacity is scalar. Preserve luminance when a colored
            // opacity input must be approximated in lenient mode.
            context.recover(
                "fbx.material_opacity",
                format!(
                    "FBX material {id} uses non-grayscale opacity; projecting to scalar luminance"
                ),
                None,
            )?;
            return Ok(unit(r * 0.2126 + g * 0.7152 + b * 0.0722));
        }
        return Ok(unit(r));
    }
    if let Some(alpha) = base_alpha {
        return Ok(unit(alpha));
    }
    Ok(unit(
        1.0 - props
            .number_any(&["TransparencyFactor", "TransparentFactor"])?
            .unwrap_or(0.0),
    ))
}

fn roughness(
    inputs: &Inputs<'_, '_>,
    profile: Profile,
    inverted: bool,
    replace: bool,
) -> Result<f64, ImportError> {
    if replace {
        return Ok(1.0);
    }
    if let Some(value) = inputs.number(Field::Glossiness)? {
        return Ok(if profile == Profile::MaxSpecGloss && !inverted {
            value
        } else {
            1.0 - value
        });
    }
    if let Some(value) = inputs.number(Field::Roughness)? {
        return Ok(if inverted { 1.0 - value } else { value });
    }
    Ok(if profile == Profile::MaxSpecGloss && inverted {
        0.0
    } else if profile.standard_surface() {
        0.2
    } else {
        1.0
    })
}

fn alpha_mode(
    profile: Profile,
    inputs: &Inputs<'_, '_>,
    opacity: f32,
    material: &Material,
    id: i64,
    context: &mut ImportContext<'_>,
) -> Result<AlphaMode, ImportError> {
    let cutoff = inputs.number(Field::AlphaCutoff)?.map(unit);
    if profile == Profile::MaxGltf
        && let Some(mode) = inputs.number(Field::AlphaMode)?
    {
        match mode {
            0.0 => return Ok(AlphaMode::Opaque),
            1.0 => return Ok(AlphaMode::Blend(BlendMode::Alpha)),
            2.0 => {
                return Ok(AlphaMode::Mask {
                    cutoff: cutoff.unwrap_or(0.5),
                });
            }
            _ => context.recover(
                "fbx.material_alpha_mode",
                format!("FBX material {id} has unknown alpha mode {mode}"),
                None,
            )?,
        }
    }
    Ok(if let Some(cutoff) = cutoff {
        AlphaMode::Mask { cutoff }
    } else if opacity < 1.0 || has(material, TextureRole::Opacity) {
        AlphaMode::Blend(BlendMode::Alpha)
    } else {
        AlphaMode::Opaque
    })
}

fn apply_emission(
    profile: Profile,
    inputs: &Inputs<'_, '_>,
    material: &mut Material,
    replace: bool,
    object: &FbxNode<'_>,
    template: Option<&FbxNode<'_>>,
) -> Result<(), ImportError> {
    let weight = inputs.number(Field::EmissionWeight)?;
    let gated =
        profile.standard_surface() || matches!(profile, Profile::MaxPhysical | Profile::OpenPbr);
    let textured = has(material, TextureRole::Emissive);
    let weight = weight.unwrap_or(if gated { 0.0 } else { 1.0 });
    if gated && weight <= 0.0 {
        return Ok(());
    }
    let rgb = if replace {
        [1.0; 3]
    } else if let Some((rgb, _)) = inputs.color(Field::Emissive)? {
        rgb
    } else if gated || textured {
        [1.0; 3]
    } else {
        weighted_color(
            object,
            template,
            &["EmissiveColor", "Emissive"],
            "EmissiveFactor",
            [0.0; 3],
        )?
        .map(f64::from)
    };
    let [r, g, b] = rgb;
    material.emissive = [nonnegative(r)?, nonnegative(g)?, nonnegative(b)?];
    let luminance = if profile == Profile::OpenPbr {
        inputs.number(Field::EmissionLuminance)?.unwrap_or(1.0)
    } else {
        1.0
    };
    material.emissive_strength = nonnegative(weight.max(0.0) * luminance.max(0.0))?;
    Ok(())
}

fn apply_lobes(
    profile: Profile,
    inputs: &Inputs<'_, '_>,
    material: &mut Material,
    coat_inverted: bool,
) -> Result<(), ImportError> {
    use Field::*;
    use TextureRole as Role;

    let standard = profile.standard_surface();
    let extension = |field| -> Result<bool, ImportError> {
        Ok(profile != Profile::MaxGltf || inputs.switch(field)? != Some(false))
    };
    if profile == Profile::MaxGltf && inputs.switch(Unlit)? == Some(true) {
        material.shading_model = ShadingModel::Unlit;
    }
    if extension(EnableIor)? {
        let default = standard.then_some(1.5);
        material.ior = inputs
            .number(Ior)?
            .or(default)
            .map(nonnegative)
            .transpose()?;
    }

    if extension(EnableSpecular)? && profile != Profile::MaxSpecGloss {
        let (weight, color) = (inputs.number(Specular)?, inputs.color(SpecularColor)?);
        if weight.is_some()
            || color.is_some()
            || has(material, Role::SpecularFactor)
            || has(material, Role::SpecularColor)
        {
            let ([r, g, b], _) = color.unwrap_or(([1.0; 3], None));
            material.specular = Some(SpecularFactors {
                factor: unit(weight.unwrap_or(1.0)),
                color: [nonnegative(r)?, nonnegative(g)?, nonnegative(b)?],
            });
        }
    }

    if extension(EnableCoat)? {
        let coat = inputs.number(Coat)?;
        let factor = coat.unwrap_or(if has(material, Role::Clearcoat) {
            1.0
        } else {
            0.0
        });
        let mapped_roughness = has(material, Role::ClearcoatRoughness);
        if factor > 0.0
            || mapped_roughness
            || has(material, Role::ClearcoatNormal)
            || has(material, Role::Clearcoat)
        {
            let roughness = match (
                coat_inverted,
                mapped_roughness,
                inputs.number(CoatRoughness)?,
            ) {
                (true, true, _) => 1.0,
                (true, false, Some(value)) => 1.0 - value,
                (_, _, Some(value)) => value,
                (_, true, None) => 1.0,
                _ if standard => 0.1,
                _ => 0.0,
            };
            material.clearcoat = Some(ClearcoatFactors {
                factor: unit(factor),
                roughness: unit(roughness),
            });
        }
    }

    if extension(EnableSheen)? {
        let (authored_weight, color) = (inputs.number(Sheen)?, inputs.color(SheenColor)?);
        let sheen_map = has(material, Role::SheenColor);
        let roughness_map = has(material, Role::SheenRoughness);
        let weight = authored_weight.unwrap_or(if standard || profile == Profile::OpenPbr {
            0.0
        } else {
            1.0
        });
        let roughness = inputs.number(SheenRoughness)?;
        if weight > 0.0
            && (color.is_some()
                || sheen_map
                || roughness_map
                || roughness.is_some()
                || authored_weight.is_some())
        {
            let (rgb, _) = color.unwrap_or(([1.0; 3], None));
            material.sheen = Some(SheenFactors {
                color: rgb.map(|channel| unit(channel * weight)),
                roughness: unit(roughness.unwrap_or(if roughness_map {
                    1.0
                } else if standard {
                    0.3
                } else {
                    0.0
                })),
            });
        }
    }

    if extension(EnableTransmission)? {
        let textured = has(material, Role::Transmission);
        if let Some(factor) = inputs.number(Transmission)?.or(textured.then_some(1.0)) {
            material.transmission = Some(TransmissionFactors {
                factor: unit(factor),
            });
        }
    }
    if let Some(abbe) = inputs
        .number(TransmissionDispersion)?
        .filter(|&abbe| abbe > 0.0)
    {
        material.dispersion = Some(narrow(20.0 / abbe)?);
    }
    if extension(EnableVolume)? {
        let color = inputs
            .color(TransmissionColor)?
            .map(|(rgb, _)| rgb.map(unit));
        let distance = inputs
            .number(TransmissionDepth)?
            .filter(|distance| *distance > 0.0)
            .map(narrow)
            .transpose()?
            .filter(|distance| *distance > 0.0);
        let thickness = inputs
            .number(Thickness)?
            .or(has(material, Role::Thickness).then_some(1.0));
        if thickness.is_some() || distance.is_some() || color.is_some_and(|color| color != [1.0; 3])
        {
            material.volume = Some(VolumeFactors {
                thickness: nonnegative(thickness.unwrap_or(0.0))?,
                attenuation_color: color.unwrap_or([1.0; 3]),
                attenuation_distance: distance,
            });
        }
    }

    let (strength, rotation) = (
        inputs.number(Anisotropy)?,
        inputs.number(AnisotropyRotation)?,
    );
    if strength.is_some() || rotation.is_some() {
        // FBX profiles express anisotropy rotation in turns, Baozi in radians.
        material.anisotropy = Some(AnisotropyFactors {
            strength: unit(strength.unwrap_or(0.0)),
            rotation: narrow(rotation.unwrap_or(0.0).rem_euclid(1.0) * TAU)?,
        });
    }
    let thickness = inputs.number(FilmThickness)?.unwrap_or(0.0);
    let film_map = has(material, Role::Iridescence) || has(material, Role::IridescenceThickness);
    if thickness > 0.0 || film_map {
        let factor = unit(inputs.number(Film)?.unwrap_or(1.0));
        let default_ior = if standard {
            1.5
        } else {
            IridescenceFactors::default().ior.into()
        };
        let ior = narrow(inputs.number(FilmIor)?.unwrap_or(default_ior).max(1.0))?;
        let thickness = nonnegative(thickness)?;
        let mut film = IridescenceFactors {
            factor,
            ior,
            ..IridescenceFactors::default()
        };
        if thickness > 0.0 || !has(material, Role::IridescenceThickness) {
            film.thickness_min = thickness;
            film.thickness_max = thickness;
        }
        material.iridescence = Some(film);
    }
    Ok(())
}
