use baozi_core::TextureRole;
use baozi_import::ImportError;

use crate::properties::PropertySet;

/// FBX property names used by direct material inputs and the supported DCC namespaces.
pub(super) struct PropertyName {
    bytes: [u8; 32],
    len: usize,
}

impl PropertyName {
    pub(super) fn new(key: &str, texture: bool) -> Option<Self> {
        let key = [
            "Maya|",
            "Blender|",
            "3dsMax|main|",
            "3dsMax|Parameters|",
            "main|",
            "extension|",
        ]
        .iter()
        .find_map(|prefix| key.strip_prefix(prefix))
        .unwrap_or(key);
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
