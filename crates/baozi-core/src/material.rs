use crate::{MetadataMap, PhysicsMaterial, TextureBinding, TextureRole};

/// A scene-level choice for switching primitive materials together.
#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct MaterialVariant {
    /// Optional display name of the variant.
    pub name: Option<String>,
    /// Application or source metadata attached to the variant.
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
///
/// [`Self::shading_model`] selects the primary shading model. Color factors use
/// linear values, and each texture binding declares its own sample interpretation.
///
/// # Examples
///
/// Bind an image to a metallic-roughness material as a base-color texture.
///
/// ```
/// use baozi_core::{
///     ColorInterpretation, Image, ImageData, Material, PbrMetallicRoughness, Scene, Texture,
///     TextureBinding, TextureRole,
/// };
///
/// let mut scene = Scene::new();
/// let image = scene.add_image(Image::new(ImageData::External {
///     uri: "albedo.png".into(),
///     media_type: Some("image/png".into()),
/// }));
/// let texture = scene.add_texture(Texture::new(image));
/// let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness::default());
/// material.bindings.push(TextureBinding::new(TextureRole::BaseColor, texture));
/// let id = scene.add_material(material);
///
/// let binding = scene[id].binding(TextureRole::BaseColor).unwrap();
/// assert_eq!(binding.color_interpretation, ColorInterpretation::SrgbColor);
/// ```
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct Material {
    /// Optional display name of the material.
    pub name: Option<String>,
    /// Primary shading model for the surface.
    pub shading_model: ShadingModel,
    /// Coverage and blending behavior for the surface's alpha.
    pub alpha_mode: AlphaMode,
    /// Whether the surface is authored for both front and back faces.
    pub double_sided: bool,
    /// Optional base color, metallic, and roughness factors.
    pub pbr_metallic_roughness: Option<PbrMetallicRoughness>,
    /// Optional diffuse, specular, and glossiness factors.
    pub pbr_specular_glossiness: Option<PbrSpecularGlossiness>,
    /// Optional legacy lighting factors.
    pub legacy: Option<LegacyMaterial>,
    /// Linear RGB emission with finite, nonnegative components.
    pub emissive: [f32; 3],
    /// Finite, nonnegative multiplier for the emissive contribution.
    pub emissive_strength: f32,
    /// Finite, nonnegative index of refraction, including the glTF zero sentinel and OBJ `Ni`.
    pub ior: Option<f32>,
    /// Finite, nonnegative chromatic dispersion strength (`20 / Abbe number`).
    pub dispersion: Option<f32>,
    /// Optional strength and tint of dielectric specular reflection.
    pub specular: Option<SpecularFactors>,
    /// Optional weight and roughness of the clear coating.
    pub clearcoat: Option<ClearcoatFactors>,
    /// Optional surface light transmission factor.
    pub transmission: Option<TransmissionFactors>,
    /// Optional Lambertian diffuse light transmission factors.
    pub diffuse_transmission: Option<DiffuseTransmissionFactors>,
    /// Optional thickness and absorption of the transmitting medium.
    pub volume: Option<VolumeFactors>,
    /// Optional color and roughness of the sheen layer.
    pub sheen: Option<SheenFactors>,
    /// Optional strength and direction of anisotropic reflection.
    pub anisotropy: Option<AnisotropyFactors>,
    /// Optional thin-film interference factors.
    pub iridescence: Option<IridescenceFactors>,
    /// Optional toon shade, rim, and outline factors.
    pub toon: Option<ToonFactors>,
    /// Application order for texture layers, including repeated roles.
    pub bindings: Vec<TextureBinding>,
    /// Application or source metadata attached to the material.
    pub metadata: MetadataMap,
    /// Zero-based object index in the source glTF document, when retained.
    pub source_index: Option<u32>,
    /// Authored physical surface properties.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub physics: Option<PhysicsMaterial>,
}

impl Material {
    /// Creates an opaque, single-sided metallic-roughness material with the given factors.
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

    /// Checks each present numeric factor group and the parameters of each texture binding.
    /// [`Scene::validate`](crate::Scene::validate) also resolves texture IDs in the scene.
    pub fn is_valid(&self) -> bool {
        self.alpha_mode.is_valid()
            && self.emissive.into_iter().all(nonnegative_finite)
            && nonnegative_finite(self.emissive_strength)
            && self.ior.is_none_or(nonnegative_finite)
            && self.dispersion.is_none_or(nonnegative_finite)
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
            && self
                .diffuse_transmission
                .is_none_or(DiffuseTransmissionFactors::is_valid)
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
            && self
                .toon
                .is_none_or(|factors| factors.is_valid_for(self.alpha_mode))
            && self.physics.as_ref().is_none_or(PhysicsMaterial::is_valid)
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
            dispersion: None,
            specular: None,
            clearcoat: None,
            transmission: None,
            diffuse_transmission: None,
            volume: None,
            sheen: None,
            anisotropy: None,
            iridescence: None,
            toon: None,
            bindings: Vec::new(),
            metadata: MetadataMap::new(),
            source_index: None,
            physics: None,
        }
    }
}

/// The primary model used to shade the material.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum ShadingModel {
    /// PBR using base color, metalness, and roughness.
    #[default]
    PbrMetallicRoughness,
    /// PBR using diffuse color, specular color, and glossiness.
    PbrSpecularGlossiness,
    /// A surface shaded without scene lighting.
    Unlit,
    /// Legacy Phong-style lighting with an authored shininess exponent.
    LegacyPhong,
    /// Stylized shading with distinct lit and shaded bands.
    Toon,
    /// A source- or application-defined shading model identified by name.
    Custom(String),
}

/// The coverage and blending behavior of a surface.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum AlphaMode {
    /// Full coverage independent of sampled alpha.
    #[default]
    Opaque,
    /// Binary coverage determined by an alpha threshold.
    Mask {
        /// Finite, nonnegative alpha threshold. Alpha at or above this value passes.
        cutoff: f32,
    },
    /// Translucent coverage with an explicit compositing mode.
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
    /// Source-over with color already multiplied by alpha.
    PremultipliedAlpha,
    /// Adds the source contribution to the background.
    Additive,
    /// Multiplies the background by the source color.
    Multiply,
}

/// Metallic-roughness PBR factors. Base color is linear RGBA.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PbrMetallicRoughness {
    /// Linear RGBA multiplier for the base color, with each component in `[0, 1]`.
    pub base_color: [f32; 4],
    /// Metalness in `[0, 1]`, from dielectric to fully metallic.
    pub metallic: f32,
    /// Roughness in `[0, 1]`, from smooth to rough.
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
    /// Linear diffuse RGBA factor with each component in `[0, 1]`.
    pub diffuse: [f32; 4],
    /// Linear specular RGB factor with each component in `[0, 1]`.
    pub specular: [f32; 3],
    /// Glossiness in `[0, 1]`, from rough to smooth.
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
    /// Ambient reflection color.
    pub ambient: [f32; 3],
    /// Diffuse reflection color.
    pub diffuse: [f32; 3],
    /// Specular reflection color.
    pub specular: [f32; 3],
    /// Emission color from the legacy shading model.
    pub emissive: [f32; 3],
    /// Finite, nonnegative shininess exponent.
    pub shininess: f32,
    /// Opacity in `[0, 1]`, from fully transparent to opaque.
    pub opacity: f32,
    /// Optional positive, finite optical density, as in Wavefront MTL's `Ni`.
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
    /// Strength of the dielectric specular reflection in `[0, 1]`.
    pub factor: f32,
    /// Linear RGB tint with finite, nonnegative components.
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
    /// Clearcoat weight in `[0, 1]`.
    pub factor: f32,
    /// Roughness of the coating in `[0, 1]`.
    pub roughness: f32,
}

/// Fraction of light transmitted through the surface.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TransmissionFactors {
    /// Transmission factor in `[0, 1]`.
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
    /// Linear RGB transmittance at the attenuation distance, with each component in `[0, 1]`.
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
    /// Linear RGB tint of the sheen layer.
    pub color: [f32; 3],
    /// Roughness of the sheen layer.
    pub roughness: f32,
}

/// Strength and direction of the anisotropic reflection.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct AnisotropyFactors {
    /// Strength in `[0, 1]`. Zero denotes isotropic reflection.
    pub strength: f32,
    /// Counterclockwise tangent-space rotation in radians.
    pub rotation: f32,
}

/// Strength and optical parameters of a thin iridescent layer.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct IridescenceFactors {
    /// Weight of the thin-film effect in `[0, 1]`.
    pub factor: f32,
    /// Finite index of refraction of the film, at least `1.0`.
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

/// Lambertian diffuse light transmission parameters (`KHR_materials_diffuse_transmission`).
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct DiffuseTransmissionFactors {
    /// Percentage of non-specularly reflected light transmitted through the surface, in `[0, 1]`.
    pub factor: f32,
    /// Linear RGB color multiplier for diffusely transmitted light, with each channel in `[0, 1]`.
    pub color: [f32; 3],
}

impl DiffuseTransmissionFactors {
    /// Creates diffuse transmission factors with the given weight and linear RGB color.
    pub const fn new(factor: f32, color: [f32; 3]) -> Self {
        Self { factor, color }
    }

    fn is_valid(self) -> bool {
        unit(self.factor) && self.color.into_iter().all(unit)
    }
}

impl Default for DiffuseTransmissionFactors {
    fn default() -> Self {
        Self {
            factor: 0.0,
            color: [1.0; 3],
        }
    }
}

/// Coordinate space in which a toon material's outline width is evaluated.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum ToonOutlineWidthMode {
    /// No outline is rendered.
    #[default]
    None,
    /// Outline width is measured in scene length units (meters in VRM).
    WorldCoordinates,
    /// Outline width is measured relative to screen height.
    ScreenCoordinates,
}

/// Toon shading controls for the shade band, rim lighting, outline, and UV animation.
/// Colors are finite, nonnegative linear RGB.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct ToonFactors {
    /// Color of the shaded band.
    pub shade_color: [f32; 3],
    /// Finite, signed shift of the band boundary.
    pub shading_shift: f32,
    /// Band sharpness in `[0, 1]`.
    pub shading_toony: f32,
    /// Global illumination equalization factor in `[0, 1]`.
    #[cfg_attr(feature = "serde", serde(default = "default_gi_equalization"))]
    pub gi_equalization: f32,
    /// Linear RGB multiplier for the material capture texture.
    pub matcap_color: [f32; 3],
    /// Color of the rim lighting contribution.
    pub rim_color: [f32; 3],
    /// Finite, nonnegative exponent of the rim effect.
    pub rim_fresnel_power: f32,
    /// Finite, signed offset to the rim effect.
    pub rim_lift: f32,
    /// Fraction of scene lighting mixed into the rim contribution in `[0, 1]`.
    #[cfg_attr(feature = "serde", serde(default = "default_unit_one"))]
    pub rim_lighting_mix: f32,
    /// Coordinate space used to interpret [`Self::outline_width`].
    #[cfg_attr(feature = "serde", serde(default))]
    pub outline_width_mode: ToonOutlineWidthMode,
    /// Finite, nonnegative outline width.
    pub outline_width: f32,
    /// Color of the outline.
    pub outline_color: [f32; 3],
    /// Fraction of scene lighting mixed into the outline color in `[0, 1]`.
    #[cfg_attr(feature = "serde", serde(default = "default_unit_one"))]
    pub outline_lighting_mix: f32,
    /// Whether blended alpha writes depth (VRM `transparentWithZWrite`).
    #[cfg_attr(feature = "serde", serde(default))]
    pub transparent_with_z_write: bool,
    /// Signed render-queue offset in `-9..=9` for blended toon surfaces.
    #[cfg_attr(feature = "serde", serde(default))]
    pub render_queue_offset: i32,
    /// Horizontal UV scroll speed in cycles per second.
    #[cfg_attr(feature = "serde", serde(default))]
    pub uv_animation_scroll_x: f32,
    /// Vertical UV scroll speed in cycles per second.
    #[cfg_attr(feature = "serde", serde(default))]
    pub uv_animation_scroll_y: f32,
    /// Counterclockwise UV rotation speed in radians per second (matching `VRMC_materials_mtoon`).
    #[cfg_attr(feature = "serde", serde(default))]
    pub uv_animation_rotation: f32,
}

impl ToonFactors {
    /// Returns whether any MToon UV-scroll or UV-rotation speed is nonzero.
    pub fn animates_uvs(self) -> bool {
        self.uv_animation_scroll_x != 0.0
            || self.uv_animation_scroll_y != 0.0
            || self.uv_animation_rotation != 0.0
    }

    /// Returns the valid signed render-queue offset range for `alpha_mode` per
    /// `VRMC_materials_mtoon` (`0..=0` for opaque/mask, `0..=9` for depth-writing blend,
    /// `-9..=0` for standard blend).
    pub const fn render_queue_offset_range(
        self,
        alpha_mode: AlphaMode,
    ) -> std::ops::RangeInclusive<i32> {
        match alpha_mode {
            AlphaMode::Blend(_) if self.transparent_with_z_write => 0..=9,
            AlphaMode::Blend(_) => -9..=0,
            _ => 0..=0,
        }
    }

    fn is_valid_for(self, alpha_mode: AlphaMode) -> bool {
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
            && unit(self.gi_equalization)
            && nonnegative_finite(self.rim_fresnel_power)
            && self.rim_lift.is_finite()
            && unit(self.rim_lighting_mix)
            && nonnegative_finite(self.outline_width)
            && unit(self.outline_lighting_mix)
            && self
                .render_queue_offset_range(alpha_mode)
                .contains(&self.render_queue_offset)
            && self.uv_animation_scroll_x.is_finite()
            && self.uv_animation_scroll_y.is_finite()
            && self.uv_animation_rotation.is_finite()
    }
}

impl Default for ToonFactors {
    fn default() -> Self {
        Self {
            shade_color: [1.0; 3],
            shading_shift: 0.0,
            shading_toony: 0.9,
            gi_equalization: 0.9,
            matcap_color: [1.0; 3],
            rim_color: [0.0; 3],
            rim_fresnel_power: 1.0,
            rim_lift: 0.0,
            rim_lighting_mix: 1.0,
            outline_width_mode: ToonOutlineWidthMode::None,
            outline_width: 0.0,
            outline_color: [0.0; 3],
            outline_lighting_mix: 1.0,
            transparent_with_z_write: false,
            render_queue_offset: 0,
            uv_animation_scroll_x: 0.0,
            uv_animation_scroll_y: 0.0,
            uv_animation_rotation: 0.0,
        }
    }
}

#[cfg(feature = "serde")]
const fn default_gi_equalization() -> f32 {
    0.9
}

#[cfg(feature = "serde")]
const fn default_unit_one() -> f32 {
    1.0
}

fn unit(value: f32) -> bool {
    (0.0..=1.0).contains(&value)
}

fn nonnegative_finite(value: f32) -> bool {
    value.is_finite() && value >= 0.0
}
