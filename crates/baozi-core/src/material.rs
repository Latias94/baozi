use crate::{MetadataMap, TextureBinding, TextureRole};

/// A scene-level choice for switching primitive materials together.
#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct MaterialVariant {
    pub name: Option<String>,
    pub metadata: MetadataMap,
}

impl MaterialVariant {
    /// Creates a named material variant with no metadata.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: Some(name.into()),
            ..Self::default()
        }
    }
}

/// An owned surface definition with independent factor groups and ordered texture bindings.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Material {
    pub name: Option<String>,
    pub shading_model: ShadingModel,
    pub alpha_mode: AlphaMode,
    pub double_sided: bool,
    pub pbr_metallic_roughness: Option<PbrMetallicRoughness>,
    pub pbr_specular_glossiness: Option<PbrSpecularGlossiness>,
    pub legacy: Option<LegacyMaterial>,
    pub emissive: [f32; 3],
    pub emissive_strength: f32,
    /// Finite, nonnegative index of refraction, including the glTF zero sentinel and OBJ `Ni`.
    pub ior: Option<f32>,
    pub specular: Option<SpecularFactors>,
    pub clearcoat: Option<ClearcoatFactors>,
    pub transmission: Option<TransmissionFactors>,
    pub volume: Option<VolumeFactors>,
    pub sheen: Option<SheenFactors>,
    pub anisotropy: Option<AnisotropyFactors>,
    pub iridescence: Option<IridescenceFactors>,
    pub toon: Option<ToonFactors>,
    /// Application order for texture layers, including repeated roles.
    pub bindings: Vec<TextureBinding>,
    pub metadata: MetadataMap,
}

impl Material {
    /// Creates a material with the given metallic-roughness factors.
    pub fn pbr_metallic_roughness(factors: PbrMetallicRoughness) -> Self {
        Self {
            pbr_metallic_roughness: Some(factors),
            ..Self::default()
        }
    }

    /// Returns the first texture binding with the given role in application order.
    pub fn binding(&self, role: TextureRole) -> Option<&TextureBinding> {
        self.bindings_for(role).next()
    }

    /// Iterates over all texture bindings with the given role in application order.
    pub fn bindings_for(&self, role: TextureRole) -> impl Iterator<Item = &TextureBinding> {
        self.bindings
            .iter()
            .filter(move |binding| binding.role == role)
    }

    /// Checks local numeric factors and texture binding parameters.
    pub fn is_valid(&self) -> bool {
        self.alpha_mode.is_valid()
            && self.emissive.into_iter().all(nonnegative_finite)
            && nonnegative_finite(self.emissive_strength)
            && self.ior.is_none_or(nonnegative_finite)
            && self.pbr_metallic_roughness.is_none_or(|factors| {
                factors.base_color.into_iter().all(unit)
                    && unit(factors.metallic)
                    && unit(factors.roughness)
            })
            && self.pbr_specular_glossiness.is_none_or(|factors| {
                factors.diffuse.into_iter().all(unit)
                    && factors.specular.into_iter().all(unit)
                    && unit(factors.glossiness)
            })
            && self.legacy.is_none_or(|factors| {
                [
                    factors.ambient,
                    factors.diffuse,
                    factors.specular,
                    factors.emissive,
                ]
                .into_iter()
                .flatten()
                .all(nonnegative_finite)
                    && nonnegative_finite(factors.shininess)
                    && unit(factors.opacity)
                    && factors
                        .optical_density
                        .is_none_or(|value| value.is_finite() && value > 0.0)
            })
            && self.specular.is_none_or(|factors| {
                unit(factors.factor) && factors.color.into_iter().all(nonnegative_finite)
            })
            && self
                .clearcoat
                .is_none_or(|factors| unit(factors.factor) && unit(factors.roughness))
            && self.transmission.is_none_or(|factors| unit(factors.factor))
            && self.volume.is_none_or(|factors| {
                nonnegative_finite(factors.thickness)
                    && factors
                        .attenuation_distance
                        .is_none_or(|distance| distance.is_finite() && distance > 0.0)
                    && factors.attenuation_color.into_iter().all(unit)
            })
            && self.sheen.is_none_or(|factors| {
                factors.color.into_iter().all(unit) && unit(factors.roughness)
            })
            && self
                .anisotropy
                .is_none_or(|factors| unit(factors.strength) && factors.rotation.is_finite())
            && self.iridescence.is_none_or(|factors| {
                unit(factors.factor)
                    && factors.ior.is_finite()
                    && factors.ior >= 1.0
                    && nonnegative_finite(factors.thickness_min)
                    && factors.thickness_max.is_finite()
                    && factors.thickness_max >= factors.thickness_min
            })
            && self.toon.is_none_or(ToonFactors::is_valid)
            && self.bindings.iter().all(TextureBinding::is_valid)
    }
}

impl Default for Material {
    fn default() -> Self {
        Self {
            name: None,
            shading_model: ShadingModel::default(),
            alpha_mode: AlphaMode::default(),
            double_sided: false,
            pbr_metallic_roughness: None,
            pbr_specular_glossiness: None,
            legacy: None,
            emissive: [0.0; 3],
            emissive_strength: 1.0,
            ior: None,
            specular: None,
            clearcoat: None,
            transmission: None,
            volume: None,
            sheen: None,
            anisotropy: None,
            iridescence: None,
            toon: None,
            bindings: Vec::new(),
            metadata: MetadataMap::new(),
        }
    }
}

/// The primary model used to shade the material.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum ShadingModel {
    #[default]
    PbrMetallicRoughness,
    PbrSpecularGlossiness,
    Unlit,
    LegacyPhong,
    Toon,
    Custom(String),
}

/// The coverage and blending behavior of a surface.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum AlphaMode {
    #[default]
    Opaque,
    Mask {
        cutoff: f32,
    },
    Blend(BlendMode),
}

impl AlphaMode {
    fn is_valid(self) -> bool {
        match self {
            Self::Opaque | Self::Blend(_) => true,
            Self::Mask { cutoff } => nonnegative_finite(cutoff),
        }
    }
}

/// How a translucent surface is composited with the background.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum BlendMode {
    /// Source-over with straight alpha.
    #[default]
    Alpha,
    PremultipliedAlpha,
    Additive,
    Multiply,
}

/// Metallic-roughness PBR factors. Base color is linear RGBA.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PbrMetallicRoughness {
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
}

impl Default for PbrMetallicRoughness {
    fn default() -> Self {
        Self {
            base_color: [1.0; 4],
            metallic: 1.0,
            roughness: 1.0,
        }
    }
}

/// Specular-glossiness PBR factors with linear diffuse RGBA and specular RGB.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PbrSpecularGlossiness {
    pub diffuse: [f32; 4],
    pub specular: [f32; 3],
    pub glossiness: f32,
}

impl Default for PbrSpecularGlossiness {
    fn default() -> Self {
        Self {
            diffuse: [1.0; 4],
            specular: [1.0; 3],
            glossiness: 1.0,
        }
    }
}

/// Legacy lighting factors with linear RGB colors and a separate opacity.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LegacyMaterial {
    pub ambient: [f32; 3],
    pub diffuse: [f32; 3],
    pub specular: [f32; 3],
    pub emissive: [f32; 3],
    pub shininess: f32,
    pub opacity: f32,
    pub optical_density: Option<f32>,
}

impl Default for LegacyMaterial {
    fn default() -> Self {
        Self {
            ambient: [0.0; 3],
            diffuse: [1.0; 3],
            specular: [0.0; 3],
            emissive: [0.0; 3],
            shininess: 0.0,
            opacity: 1.0,
            optical_density: None,
        }
    }
}

/// Strength and linear RGB tint of the dielectric specular reflection.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SpecularFactors {
    pub factor: f32,
    pub color: [f32; 3],
}

impl Default for SpecularFactors {
    fn default() -> Self {
        Self {
            factor: 1.0,
            color: [1.0; 3],
        }
    }
}

/// Strength and roughness of a clear coating.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ClearcoatFactors {
    pub factor: f32,
    pub roughness: f32,
}

/// Fraction of light transmitted through the surface.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TransmissionFactors {
    pub factor: f32,
}

/// Thickness and absorption of a transmissive medium.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct VolumeFactors {
    /// Thickness in mesh-local length units.
    pub thickness: f32,
    /// Distance in world-space length units. `None` represents infinite distance.
    pub attenuation_distance: Option<f32>,
    pub attenuation_color: [f32; 3],
}

impl Default for VolumeFactors {
    fn default() -> Self {
        Self {
            thickness: 0.0,
            attenuation_distance: None,
            attenuation_color: [1.0; 3],
        }
    }
}

/// Linear RGB color and roughness of the sheen layer, each component in `[0, 1]`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SheenFactors {
    pub color: [f32; 3],
    pub roughness: f32,
}

/// Strength and direction of the anisotropic reflection.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct AnisotropyFactors {
    pub strength: f32,
    /// Counterclockwise tangent-space rotation in radians.
    pub rotation: f32,
}

/// Strength and optical parameters of a thin iridescent layer.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct IridescenceFactors {
    pub factor: f32,
    pub ior: f32,
    /// Minimum thin-film thickness in nanometers.
    pub thickness_min: f32,
    /// Maximum thin-film thickness in nanometers.
    pub thickness_max: f32,
}

impl Default for IridescenceFactors {
    fn default() -> Self {
        Self {
            factor: 0.0,
            ior: 1.3,
            thickness_min: 100.0,
            thickness_max: 400.0,
        }
    }
}

/// Toon shading controls for the shade band, rim lighting, and outline.
/// Colors are finite, nonnegative linear RGB.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct ToonFactors {
    pub shade_color: [f32; 3],
    /// Finite, signed shift of the band boundary.
    pub shading_shift: f32,
    /// Band sharpness in `[0, 1]`.
    pub shading_toony: f32,
    /// Linear RGB multiplier for the material capture texture.
    pub matcap_color: [f32; 3],
    pub rim_color: [f32; 3],
    /// Finite, nonnegative exponent of the rim effect.
    pub rim_fresnel_power: f32,
    /// Finite, signed offset to the rim effect.
    pub rim_lift: f32,
    /// Finite, nonnegative outline width.
    pub outline_width: f32,
    pub outline_color: [f32; 3],
}

impl ToonFactors {
    fn is_valid(self) -> bool {
        [
            self.shade_color,
            self.matcap_color,
            self.rim_color,
            self.outline_color,
        ]
        .into_iter()
        .flatten()
        .all(nonnegative_finite)
            && self.shading_shift.is_finite()
            && unit(self.shading_toony)
            && nonnegative_finite(self.rim_fresnel_power)
            && self.rim_lift.is_finite()
            && nonnegative_finite(self.outline_width)
    }
}

impl Default for ToonFactors {
    fn default() -> Self {
        Self {
            shade_color: [1.0; 3],
            shading_shift: 0.0,
            shading_toony: 0.9,
            matcap_color: [1.0; 3],
            rim_color: [0.0; 3],
            rim_fresnel_power: 1.0,
            rim_lift: 0.0,
            outline_width: 0.0,
            outline_color: [0.0; 3],
        }
    }
}

fn unit(value: f32) -> bool {
    (0.0..=1.0).contains(&value)
}

fn nonnegative_finite(value: f32) -> bool {
    value.is_finite() && value >= 0.0
}
