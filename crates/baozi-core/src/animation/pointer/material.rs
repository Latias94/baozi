//! Supported glTF material pointer paths relative to a material host.
//!
//! Factor and texture-slot descriptors pair each path with its component count and value
//! limits. Base values resolve against the authored material rather than inferred defaults.

use crate::{AlphaMode, Material, TextureRole, Vec2};

use super::{AnimationPointerValue as Value, Field, Limits, fields};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Property(Kind);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Factor(Factor),
    Texture(Slot, TextureField),
}

impl Property {
    pub(super) fn parse(path: &str) -> Option<Self> {
        if let Some(factor) = Factor::parse(path) {
            return Some(Self(Kind::Factor(factor)));
        }
        let (parent, field) = path.rsplit_once('/')?;
        for &slot in SLOTS {
            // Texture-transform scale is a UV pair, while normal-texture scale is scalar.
            let field = if slot.transform == parent {
                match field {
                    "offset" => TextureField::Offset,
                    "rotation" => TextureField::Rotation,
                    "scale" => TextureField::Scale,
                    _ => return None,
                }
            } else if slot.path == parent {
                match (slot.role, field) {
                    (TextureRole::Normal | TextureRole::ClearcoatNormal, "scale") => {
                        TextureField::NormalScale
                    }
                    (TextureRole::Occlusion, "strength") => TextureField::OcclusionStrength,
                    _ => return None,
                }
            } else {
                continue;
            };
            return Some(Self(Kind::Texture(slot, field)));
        }
        None
    }

    pub(super) fn descriptor(self) -> Field {
        match self.0 {
            Kind::Factor(factor) => factor.descriptor(),
            Kind::Texture(slot, field) => field.descriptor(slot),
        }
    }

    pub(super) fn get(self, material: &Material) -> Option<Value> {
        let (slot, field) = match self.0 {
            Kind::Factor(factor) => return factor.get(material),
            Kind::Texture(slot, field) => (slot, field),
        };
        // Each glTF slot identifies one textureInfo, so the role must resolve uniquely.
        let mut bindings = material.bindings_for(slot.role);
        let binding = bindings.next()?;
        if bindings.next().is_some() {
            return None;
        }
        match field {
            TextureField::NormalScale | TextureField::OcclusionStrength => {
                Some(Value::Scalar(binding.strength))
            }
            // KHR_texture_transform operates about the UV origin. An authored pivot would
            // couple the offset to rotation and scale when lowering independent tracks.
            _ if binding.transform.pivot != Vec2::ZERO => None,
            TextureField::Offset => Some(Value::Vec2(binding.transform.offset.to_array())),
            TextureField::Rotation => Some(Value::Scalar(binding.transform.rotation)),
            TextureField::Scale => Some(Value::Vec2(binding.transform.scale.to_array())),
        }
    }
}

fields!(Factor {
    AlphaCutoff = ("", "alphaCutoff", 1, NonNegative),
    Emissive = ("", "emissiveFactor", 3, Unit),
    BaseColor = ("/pbrMetallicRoughness", "baseColorFactor", 4, Unit),
    Metallic = ("/pbrMetallicRoughness", "metallicFactor", 1, Unit),
    Roughness = ("/pbrMetallicRoughness", "roughnessFactor", 1, Unit),
    EmissiveStrength = ("/extensions/KHR_materials_emissive_strength", "emissiveStrength", 1, NonNegative),
    Ior = ("/extensions/KHR_materials_ior", "ior", 1, Ior),
    Dispersion = ("/extensions/KHR_materials_dispersion", "dispersion", 1, NonNegative),
    Clearcoat = ("/extensions/KHR_materials_clearcoat", "clearcoatFactor", 1, Unit),
    ClearcoatRoughness = ("/extensions/KHR_materials_clearcoat", "clearcoatRoughnessFactor", 1, Unit),
    SheenColor = ("/extensions/KHR_materials_sheen", "sheenColorFactor", 3, Unit),
    SheenRoughness = ("/extensions/KHR_materials_sheen", "sheenRoughnessFactor", 1, Unit),
    Specular = ("/extensions/KHR_materials_specular", "specularFactor", 1, Unit),
    SpecularColor = ("/extensions/KHR_materials_specular", "specularColorFactor", 3, NonNegative),
    Transmission = ("/extensions/KHR_materials_transmission", "transmissionFactor", 1, Unit),
    DiffuseTransmission = ("/extensions/KHR_materials_diffuse_transmission", "diffuseTransmissionFactor", 1, Unit),
    DiffuseTransmissionColor = ("/extensions/KHR_materials_diffuse_transmission", "diffuseTransmissionColorFactor", 3, Unit),
    Thickness = ("/extensions/KHR_materials_volume", "thicknessFactor", 1, NonNegative),
    AttenuationDistance = ("/extensions/KHR_materials_volume", "attenuationDistance", 1, Positive),
    AttenuationColor = ("/extensions/KHR_materials_volume", "attenuationColor", 3, Unit),
    Anisotropy = ("/extensions/KHR_materials_anisotropy", "anisotropyStrength", 1, Unit),
    AnisotropyRotation = ("/extensions/KHR_materials_anisotropy", "anisotropyRotation", 1, Any),
    Iridescence = ("/extensions/KHR_materials_iridescence", "iridescenceFactor", 1, Unit),
    IridescenceIor = ("/extensions/KHR_materials_iridescence", "iridescenceIor", 1, AtLeastOne),
    IridescenceMin = ("/extensions/KHR_materials_iridescence", "iridescenceThicknessMinimum", 1, NonNegative),
    IridescenceMax = ("/extensions/KHR_materials_iridescence", "iridescenceThicknessMaximum", 1, NonNegative),
});

impl Factor {
    fn get(self, material: &Material) -> Option<Value> {
        use Value::{Scalar, Vec3, Vec4};
        Some(match self {
            Self::AlphaCutoff => Scalar(match material.alpha_mode {
                AlphaMode::Mask { cutoff } => cutoff,
                _ => return None,
            }),
            Self::Emissive => Vec3(material.emissive),
            Self::BaseColor => Vec4(material.pbr_metallic_roughness?.base_color),
            Self::Metallic => Scalar(material.pbr_metallic_roughness?.metallic),
            Self::Roughness => Scalar(material.pbr_metallic_roughness?.roughness),
            Self::EmissiveStrength => Scalar(material.emissive_strength),
            Self::Ior => Scalar(material.ior?),
            Self::Dispersion => Scalar(material.dispersion?),
            Self::Clearcoat => Scalar(material.clearcoat?.factor),
            Self::ClearcoatRoughness => Scalar(material.clearcoat?.roughness),
            Self::SheenColor => Vec3(material.sheen?.color),
            Self::SheenRoughness => Scalar(material.sheen?.roughness),
            Self::Specular => Scalar(material.specular?.factor),
            Self::SpecularColor => Vec3(material.specular?.color),
            Self::Transmission => Scalar(material.transmission?.factor),
            Self::DiffuseTransmission => Scalar(material.diffuse_transmission?.factor),
            Self::DiffuseTransmissionColor => Vec3(material.diffuse_transmission?.color),
            Self::Thickness => Scalar(material.volume?.thickness),
            Self::AttenuationDistance => Scalar(material.volume?.attenuation_distance?),
            Self::AttenuationColor => Vec3(material.volume?.attenuation_color),
            Self::Anisotropy => Scalar(material.anisotropy?.strength),
            Self::AnisotropyRotation => Scalar(material.anisotropy?.rotation),
            Self::Iridescence => Scalar(material.iridescence?.factor),
            Self::IridescenceIor => Scalar(material.iridescence?.ior),
            Self::IridescenceMin => Scalar(material.iridescence?.thickness_min),
            Self::IridescenceMax => Scalar(material.iridescence?.thickness_max),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Slot {
    role: TextureRole,
    path: &'static str,
    transform: &'static str,
}

macro_rules! slots {
    ($($role:ident => $path:literal),+ $(,)?) => {
        &[$(Slot {
            role: TextureRole::$role,
            path: $path,
            transform: concat!($path, "/extensions/KHR_texture_transform"),
        }),+]
    };
}

const SLOTS: &[Slot] = slots![
    BaseColor => "/pbrMetallicRoughness/baseColorTexture",
    MetallicRoughness => "/pbrMetallicRoughness/metallicRoughnessTexture",
    Normal => "/normalTexture",
    Occlusion => "/occlusionTexture",
    Emissive => "/emissiveTexture",
    Clearcoat => "/extensions/KHR_materials_clearcoat/clearcoatTexture",
    ClearcoatRoughness => "/extensions/KHR_materials_clearcoat/clearcoatRoughnessTexture",
    ClearcoatNormal => "/extensions/KHR_materials_clearcoat/clearcoatNormalTexture",
    SheenColor => "/extensions/KHR_materials_sheen/sheenColorTexture",
    SheenRoughness => "/extensions/KHR_materials_sheen/sheenRoughnessTexture",
    SpecularFactor => "/extensions/KHR_materials_specular/specularTexture",
    SpecularColor => "/extensions/KHR_materials_specular/specularColorTexture",
    Transmission => "/extensions/KHR_materials_transmission/transmissionTexture",
    DiffuseTransmission => "/extensions/KHR_materials_diffuse_transmission/diffuseTransmissionTexture",
    DiffuseTransmissionColor => "/extensions/KHR_materials_diffuse_transmission/diffuseTransmissionColorTexture",
    Thickness => "/extensions/KHR_materials_volume/thicknessTexture",
    Anisotropy => "/extensions/KHR_materials_anisotropy/anisotropyTexture",
    Iridescence => "/extensions/KHR_materials_iridescence/iridescenceTexture",
    IridescenceThickness => "/extensions/KHR_materials_iridescence/iridescenceThicknessTexture",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum TextureField {
    Offset,
    Rotation,
    Scale,
    NormalScale,
    OcclusionStrength,
}

impl TextureField {
    fn descriptor(self, slot: Slot) -> Field {
        let (parent, name, components, limits) = match self {
            Self::Offset => (slot.transform, "offset", 2, Limits::Any),
            Self::Rotation => (slot.transform, "rotation", 1, Limits::Any),
            Self::Scale => (slot.transform, "scale", 2, Limits::Any),
            Self::NormalScale => (slot.path, "scale", 1, Limits::Any),
            Self::OcclusionStrength => (slot.path, "strength", 1, Limits::Unit),
        };
        Field {
            parent,
            name,
            components,
            limits,
        }
    }
}
