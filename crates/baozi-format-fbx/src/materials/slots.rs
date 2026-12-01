use baozi_core::TextureRole;
use baozi_import::{ImportContext, ImportError};

use crate::properties::PropertySet;

use super::inputs::{Field, Inputs};
use super::shader::Profile;
use super::short_name;

pub(super) fn local_name(key: &str) -> &str {
    [
        "Maya|",
        "Blender|",
        "3dsMax|main|",
        "3dsMax|Parameters|",
        "3dsMax|extension|",
        "main|",
        "extension|",
    ]
    .iter()
    .find_map(|prefix| key.strip_prefix(prefix))
    .unwrap_or(key)
}

pub(super) fn unsupported_slot(
    id: i64,
    property: &str,
    context: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    context.recover(
        "fbx.texture_slot",
        format!(
            "FBX material {id} uses unsupported texture slot {:?}",
            short_name(property)
        ),
        None,
    )
}

/// FBX property names used by direct material inputs and the supported DCC namespaces.
pub(super) struct PropertyName {
    bytes: [u8; 32],
    len: usize,
}

impl PropertyName {
    pub(super) fn new(key: &str, texture: bool) -> Option<Self> {
        let key = local_name(key);
        let key = if texture {
            key.strip_prefix("TEX_").unwrap_or(key)
        } else {
            key
        };
        if key.len() > 64 {
            return None;
        }
        let mut name = Self {
            bytes: [0; 32],
            len: 0,
        };
        for byte in key.bytes().filter(|byte| !matches!(byte, b'_' | b' ')) {
            *name.bytes.get_mut(name.len)? = byte.to_ascii_lowercase();
            name.len += 1;
        }
        if texture
            && name.as_bytes().ends_with(b"map")
            && !matches!(name.as_bytes(), b"normalmap" | b"bumpmap")
        {
            name.len -= 3;
        }
        Some(name)
    }

    pub(super) fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

pub(super) struct ProfileSlot {
    pub(super) role: TextureRole,
    pub(super) replaces_factor: bool,
}

impl ProfileSlot {
    pub(super) fn read(
        profile: Profile,
        semantic: &str,
        inputs: &Inputs<'_, '_>,
        roughness_inverted: bool,
        id: i64,
        context: &mut ImportContext<'_>,
    ) -> Result<Option<Self>, ImportError> {
        use TextureRole as Role;

        let local = local_name(semantic);
        if profile == Profile::Stingray
            && matches!(
                local,
                "TEX_global_diffuse_cube" | "TEX_global_specular_cube" | "TEX_brdf_lut"
            )
        {
            // Lighting inputs belong to the ShaderFX environment, outside the surface material.
            return Ok(None);
        }
        if profile.uses_max_map_switches() && is_max_map_index(local) {
            // Max repeats its named material connections as parameter-block map indices.
            return Ok(None);
        }
        let field = Field::read(profile, semantic, true);
        if let Some(extension) = field.and_then(extension_switch)
            && profile == Profile::MaxGltf
            && inputs.switch(extension)? == Some(false)
        {
            return Ok(None);
        }
        let spec_gloss = profile == Profile::MaxSpecGloss;
        let role = match field {
            Some(Field::BaseColor) if spec_gloss => Some(Role::Diffuse),
            Some(Field::BaseColor) => Some(Role::BaseColor),
            Some(Field::Metallic) => Some(Role::Metallic),
            Some(Field::PackedMetalRough) => Some(Role::MetallicRoughness),
            Some(Field::Roughness) if roughness_inverted => Some(Role::Glossiness),
            Some(Field::Glossiness) if spec_gloss && !roughness_inverted => Some(Role::Roughness),
            Some(Field::Glossiness) => Some(Role::Glossiness),
            Some(Field::Roughness) => Some(Role::Roughness),
            Some(Field::Normal) => Some(Role::Normal),
            Some(Field::Height) => Some(Role::Height),
            Some(Field::Displacement | Field::DisplacementStrength) => Some(Role::Displacement),
            Some(Field::Occlusion) => Some(Role::Occlusion),
            Some(Field::Emissive) => Some(Role::Emissive),
            Some(Field::Coat) => Some(Role::Clearcoat),
            Some(Field::CoatRoughness) => Some(Role::ClearcoatRoughness),
            Some(Field::CoatNormal) => Some(Role::ClearcoatNormal),
            Some(Field::SheenColor) => Some(Role::SheenColor),
            Some(Field::SheenRoughness) => Some(Role::SheenRoughness),
            Some(Field::Specular) => Some(Role::SpecularFactor),
            Some(Field::SpecularColor) if spec_gloss => Some(Role::Specular),
            Some(Field::SpecularColor) => Some(Role::SpecularColor),
            Some(Field::Opacity) => Some(Role::Opacity),
            Some(Field::Transmission) => Some(Role::Transmission),
            Some(Field::Thickness) => Some(Role::Thickness),
            Some(Field::Film) => Some(Role::Iridescence),
            Some(Field::FilmThickness) => Some(Role::IridescenceThickness),
            None => TextureSlot::read(semantic, false).map(|slot| slot.role(!spec_gloss)),
            _ => None,
        };
        let Some(role) = role else {
            if profile.standard_surface() && field.and_then(unsupported_lobe).is_some() {
                context.recover(
                    "fbx.material_lobe",
                    format!(
                        "FBX material {id} has a texture for unsupported shader input {:?}",
                        short_name(semantic)
                    ),
                    None,
                )?;
            } else {
                unsupported_slot(id, semantic, context)?;
            }
            return Ok(None);
        };

        let switch = match (profile, role) {
            (Profile::Stingray, Role::BaseColor) => Some(Field::UseColorMap),
            (Profile::Stingray, Role::Metallic) => Some(Field::UseMetallicMap),
            (Profile::Stingray, Role::Roughness) => Some(Field::UseRoughnessMap),
            (Profile::Stingray, Role::Normal) => Some(Field::UseNormalMap),
            (Profile::Stingray, Role::Emissive) => Some(Field::UseEmissiveMap),
            (Profile::Stingray, Role::Occlusion) => Some(Field::UseOcclusionMap),
            (Profile::Stingray, Role::Opacity) => Some(Field::UseOpacityMap),
            _ => None,
        };
        let value = switch
            .map(|field| inputs.number(field))
            .transpose()?
            .flatten();
        Ok((value != Some(0.0)).then_some(Self {
            role,
            replaces_factor: profile == Profile::Stingray && switch.is_some(),
        }))
    }
}

fn is_max_map_index(name: &str) -> bool {
    name.strip_prefix("mapM")
        .is_some_and(|index| !index.is_empty() && index.bytes().all(|byte| byte.is_ascii_digit()))
}

fn extension_switch(field: Field) -> Option<Field> {
    use Field::*;
    Some(match field {
        Coat | CoatRoughness | CoatNormal => EnableCoat,
        Sheen | SheenColor | SheenRoughness => EnableSheen,
        Specular | SpecularColor => EnableSpecular,
        Transmission => EnableTransmission,
        TransmissionColor | TransmissionDepth | Thickness => EnableVolume,
        _ => return None,
    })
}

pub(super) fn unsupported_lobe(field: Field) -> Option<(&'static str, [f64; 3])> {
    Some(match field {
        Field::Subsurface => ("subsurface", [0.0; 3]),
        Field::DiffuseRoughness => ("diffuseRoughness", [0.0; 3]),
        Field::CoatColor => ("coatColor", [1.0; 3]),
        Field::CoatIor => ("coatIOR", [1.5; 3]),
        Field::TransmissionScatter => ("transmissionScatter", [0.0; 3]),
        _ => return None,
    })
}

#[derive(Clone, Copy)]
pub(super) struct TextureSlot {
    role: TextureRole,
    pub(super) pbr: bool,
}

impl TextureSlot {
    pub(super) fn read(property: &str, blender: bool) -> Option<Self> {
        use TextureRole::*;
        if blender {
            // Blender's FBX exporter connects Principled inputs to Phong compatibility properties.
            let role = match property {
                "ReflectionFactor" => Some(Metallic),
                "Shininess" | "ShininessExponent" => Some(Roughness),
                "TransparencyFactor" => Some(Opacity),
                _ => None,
            };
            if let Some(role) = role {
                return Some(Self { role, pbr: true });
            }
        }
        let legacy = match property {
            "Diffuse" | "DiffuseColor" => Some(Diffuse),
            "Ambient" | "AmbientColor" => Some(Ambient),
            "Specular" | "SpecularColor" => Some(Specular),
            "Emissive" | "EmissiveColor" => Some(Emissive),
            "Shininess" | "ShininessExponent" => Some(Shininess),
            "Bump" => Some(Height),
            "NormalMap" => Some(Normal),
            "Displacement" => Some(Displacement),
            "Opacity" => Some(Opacity),
            _ => None,
        };
        if let Some(role) = legacy {
            return Some(Self { role, pbr: false });
        }
        let role = match PropertyName::new(property, true)?.as_bytes() {
            b"basecolor" | b"color" => BaseColor,
            b"metallic" | b"metalness" => Metallic,
            b"roughness" | b"specularroughness" => Roughness,
            b"metallicroughness" => MetallicRoughness,
            b"normal" | b"norm" | b"normalmap" | b"normalcamera" => Normal,
            b"height" | b"bump" | b"bumpmap" => Height,
            b"emissive" | b"emissivecolor" | b"emissioncolor" | b"emitcolor" => Emissive,
            b"coat" | b"coating" | b"coatweight" | b"clearcoat" | b"clearcoatfactor"
            | b"coatfactor" => Clearcoat,
            b"coatroughness" | b"coatrough" | b"clearcoatroughness" => ClearcoatRoughness,
            b"coatnormal" | b"clearcoatnormal" => ClearcoatNormal,
            b"sheencolor" | b"sheentint" => SheenColor,
            b"sheenroughness" => SheenRoughness,
            b"specular" | b"specularfactor" | b"speculariorlevel" => SpecularFactor,
            b"specularcolor" | b"reflcolor" => SpecularColor,
            b"occlusion" | b"ambientocclusion" | b"ao" => Occlusion,
            b"opacity" | b"alpha" | b"cutout" => Opacity,
            b"displacement" | b"displacementamt" => Displacement,
            _ => return None,
        };
        Some(Self {
            role,
            pbr: !matches!(role, Opacity),
        })
    }

    pub(super) fn role(self, pbr: bool) -> TextureRole {
        match self.role {
            TextureRole::Diffuse if pbr => TextureRole::BaseColor,
            TextureRole::Specular if pbr => TextureRole::SpecularColor,
            role => role,
        }
    }

    pub(super) fn enabled(
        self,
        property: &str,
        props: PropertySet<'_, '_>,
    ) -> Result<bool, ImportError> {
        let stingray = property.strip_prefix("Maya|").unwrap_or(property);
        if !stingray.starts_with("TEX_") {
            return Ok(true);
        }
        let switches: &[&str] = match self.role {
            TextureRole::BaseColor => &["use_color_map", "Maya|use_color_map"],
            TextureRole::Normal => &["use_normal_map", "Maya|use_normal_map"],
            TextureRole::Metallic => &["use_metallic_map", "Maya|use_metallic_map"],
            TextureRole::Roughness => &["use_roughness_map", "Maya|use_roughness_map"],
            TextureRole::Emissive => &["use_emissive_map", "Maya|use_emissive_map"],
            TextureRole::Occlusion => &["use_ao_map", "Maya|use_ao_map"],
            TextureRole::Opacity => &["use_opacity_map", "Maya|use_opacity_map"],
            _ => return Ok(true),
        };
        Ok(props.integer_any(switches)? != Some(0))
    }
}
