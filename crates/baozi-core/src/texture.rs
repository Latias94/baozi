use std::sync::Arc;

use crate::{ImageId, MetadataMap, SamplerId, TextureId, Vec2};

/// An image resource shared by one or more textures.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Image {
    pub name: Option<String>,
    pub data: ImageData,
    pub metadata: MetadataMap,
}

impl Image {
    /// Checks payload presence and the exact byte length of tightly packed pixels.
    pub fn is_valid(&self) -> bool {
        match &self.data {
            ImageData::Encoded { bytes, .. } => !bytes.is_empty(),
            ImageData::Pixels {
                width,
                height,
                format,
                bytes,
            } => {
                let (Ok(width), Ok(height)) = (usize::try_from(*width), usize::try_from(*height))
                else {
                    return false;
                };
                width != 0
                    && height != 0
                    && width
                        .checked_mul(height)
                        .and_then(|pixels| pixels.checked_mul(format.bytes_per_pixel()))
                        == Some(bytes.len())
            }
            ImageData::External { uri, .. } => !uri.is_empty(),
        }
    }
}

/// Encoded, decoded, or externally referenced image data.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ImageData {
    Encoded {
        bytes: Arc<[u8]>,
        media_type: Option<String>,
        /// The original URI, when available.
        uri: Option<String>,
    },
    Pixels {
        width: u32,
        height: u32,
        format: PixelFormat,
        /// Contiguous rows of interleaved components. Multi-byte components are little-endian.
        bytes: Arc<[u8]>,
    },
    External {
        uri: String,
        media_type: Option<String>,
    },
}

/// Pixel channel layout with unsigned integer or IEEE 754 float components.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PixelFormat {
    R8,
    Rg8,
    Rgb8,
    Rgba8,
    R16,
    Rg16,
    Rgb16,
    Rgba16,
    R32Float,
    Rg32Float,
    Rgb32Float,
    Rgba32Float,
}

impl PixelFormat {
    pub const fn bytes_per_pixel(self) -> usize {
        match self {
            Self::R8 => 1,
            Self::Rg8 | Self::R16 => 2,
            Self::Rgb8 => 3,
            Self::Rgba8 | Self::Rg16 | Self::R32Float => 4,
            Self::Rgb16 => 6,
            Self::Rgba16 | Self::Rg32Float => 8,
            Self::Rgb32Float => 12,
            Self::Rgba32Float => 16,
        }
    }
}

/// Magnification or minification filtering within a mip level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TexelFilter {
    Nearest,
    #[default]
    Linear,
}

/// Filtering between mip levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum MipmapFilter {
    None,
    Nearest,
    #[default]
    Linear,
}

/// Addressing behavior for one texture coordinate axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TextureAddressMode {
    #[default]
    Repeat,
    MirroredRepeat,
    ClampToEdge,
    ClampToBorder,
    /// Inactive outside `[0, 1]`. Within that interval, sample as `ClampToEdge`.
    Decal,
}

/// Sampling state shared by textures. The default uses linear filters and repeating addresses.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Sampler {
    pub name: Option<String>,
    pub minification: TexelFilter,
    pub magnification: TexelFilter,
    pub mipmap: MipmapFilter,
    pub address_u: TextureAddressMode,
    pub address_v: TextureAddressMode,
    pub address_w: TextureAddressMode,
    pub metadata: MetadataMap,
}

/// An image paired with optional sampling state.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Texture {
    pub image: ImageId,
    pub sampler: Option<SamplerId>,
    pub name: Option<String>,
    pub metadata: MetadataMap,
}

/// One texture use in a material's ordered binding list.
///
/// The role determines how many output lanes the swizzle must supply:
///
/// - `BaseColor` and `Diffuse` use RGB or RGBA.
/// - `Ambient`, `Specular`, `SpecularColor`, `Emissive`, `SheenColor`, `ShadeColor`, `Matcap`,
///   and `Rim` use RGB.
/// - `SpecularGlossiness` uses RGB for color and a fourth lane for linear glossiness.
/// - `Normal` and `ClearcoatNormal` use two or three data lanes. `MetallicRoughness` uses two
///   data lanes in metallic, roughness order, and `Anisotropy` uses three data lanes.
/// - All other roles use one data lane.
///
/// Color roles require [`ColorInterpretation::SrgbColor`] or [`ColorInterpretation::LinearColor`].
/// Alpha remains linear. Data roles require [`ColorInterpretation::Data`], with no color transfer.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TextureBinding {
    pub texture: TextureId,
    pub role: TextureRole,
    pub blend_op: TextureBlendOp,
    pub transform: TextureTransform,
    /// Zero-based UV channel index.
    pub uv_set: u32,
    pub swizzle: TextureChannelSwizzle,
    pub color_interpretation: ColorInterpretation,
    /// Finite role-specific multiplier. Only `Normal`, `ClearcoatNormal`, `Height`, `Displacement`,
    /// and `ShadingShift` may have negative strengths. Occlusion strength is in `[0, 1]`.
    pub strength: f32,
}

impl TextureBinding {
    /// Checks local binding parameters without resolving the texture or UV set.
    pub fn is_valid(&self) -> bool {
        if !self.transform.is_valid() || !self.strength.is_finite() {
            return false;
        }
        if self.strength < 0.0
            && !matches!(
                self.role,
                TextureRole::Normal
                    | TextureRole::ClearcoatNormal
                    | TextureRole::Height
                    | TextureRole::Displacement
                    | TextureRole::ShadingShift
            )
        {
            return false;
        }

        let lanes = self.swizzle.lane_count();
        let color = self.color_interpretation != ColorInterpretation::Data;
        match self.role {
            TextureRole::BaseColor | TextureRole::Diffuse => color && (3..=4).contains(&lanes),
            TextureRole::Ambient
            | TextureRole::Specular
            | TextureRole::SpecularColor
            | TextureRole::Emissive
            | TextureRole::SheenColor
            | TextureRole::ShadeColor
            | TextureRole::Matcap
            | TextureRole::Rim => color && lanes == 3,
            TextureRole::SpecularGlossiness => color && lanes == 4,
            TextureRole::MetallicRoughness => !color && lanes == 2,
            TextureRole::Normal | TextureRole::ClearcoatNormal => {
                !color && (2..=3).contains(&lanes)
            }
            TextureRole::Anisotropy => !color && lanes == 3,
            TextureRole::Occlusion => !color && lanes == 1 && (0.0..=1.0).contains(&self.strength),
            TextureRole::Metallic
            | TextureRole::Roughness
            | TextureRole::SpecularFactor
            | TextureRole::Glossiness
            | TextureRole::Shininess
            | TextureRole::Opacity
            | TextureRole::Displacement
            | TextureRole::Clearcoat
            | TextureRole::ClearcoatRoughness
            | TextureRole::Transmission
            | TextureRole::Thickness
            | TextureRole::SheenRoughness
            | TextureRole::Height
            | TextureRole::Iridescence
            | TextureRole::IridescenceThickness
            | TextureRole::ShadingShift
            | TextureRole::UvAnimationMask
            | TextureRole::OutlineWidth => !color && lanes == 1,
        }
    }
}

/// The material property supplied by a texture binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TextureRole {
    BaseColor,
    Diffuse,
    Specular,
    Metallic,
    Roughness,
    /// Two output lanes in metallic, roughness order.
    MetallicRoughness,
    Normal,
    Occlusion,
    Emissive,
    Opacity,
    Displacement,
    Clearcoat,
    ClearcoatRoughness,
    ClearcoatNormal,
    Transmission,
    Thickness,
    SheenColor,
    SheenRoughness,
    /// A scalar bump map.
    Height,
    Ambient,
    Shininess,
    SpecularFactor,
    SpecularColor,
    /// Specular color in RGB and linear glossiness in alpha.
    SpecularGlossiness,
    Glossiness,
    /// Direction in the first two output lanes and strength in the third.
    Anisotropy,
    Iridescence,
    IridescenceThickness,
    /// Color of the shaded band.
    #[cfg_attr(feature = "serde", serde(alias = "ToonShade"))]
    ShadeColor,
    /// Scalar shift of the boundary between lit and shaded bands.
    ShadingShift,
    /// View-space material capture color.
    Matcap,
    /// Rim lighting color.
    Rim,
    /// Scalar outline width multiplier.
    OutlineWidth,
    /// Scalar mask for animated texture coordinates.
    UvAnimationMask,
}

/// How a binding combines its sample with the preceding value for the same role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TextureBlendOp {
    #[default]
    Replace,
    Multiply,
    Add,
    Subtract,
    Screen,
}

/// An affine UV transform applied as `offset + pivot + R(rotation) * (scale * (uv - pivot))`.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TextureTransform {
    pub offset: Vec2,
    /// Counterclockwise rotation in radians in the UV coordinate plane.
    pub rotation: f32,
    pub scale: Vec2,
    pub pivot: Vec2,
}

impl TextureTransform {
    pub const IDENTITY: Self = Self {
        offset: Vec2::ZERO,
        rotation: 0.0,
        scale: Vec2::ONE,
        pivot: Vec2::ZERO,
    };

    /// Checks that all UV transform components are finite.
    pub fn is_valid(self) -> bool {
        self.offset.is_finite()
            && self.rotation.is_finite()
            && self.scale.is_finite()
            && self.pivot.is_finite()
    }
}

impl Default for TextureTransform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// How a texture sample is interpreted at a particular binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ColorInterpretation {
    /// Decode RGB using the sRGB transfer function. Alpha remains linear.
    SrgbColor,
    LinearColor,
    Data,
}

/// A sampled component or a constant written to an output lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TextureChannel {
    Red,
    Green,
    Blue,
    Alpha,
    Zero,
    One,
}

/// A fixed-size mapping from sampled components to one through four output lanes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TextureChannelSwizzle {
    One([TextureChannel; 1]),
    Two([TextureChannel; 2]),
    Three([TextureChannel; 3]),
    Four([TextureChannel; 4]),
}

impl TextureChannelSwizzle {
    pub const RED: Self = Self::One([TextureChannel::Red]);
    pub const GREEN: Self = Self::One([TextureChannel::Green]);
    pub const BLUE: Self = Self::One([TextureChannel::Blue]);
    pub const ALPHA: Self = Self::One([TextureChannel::Alpha]);
    pub const BLUE_GREEN: Self = Self::Two([TextureChannel::Blue, TextureChannel::Green]);
    pub const RGB: Self = Self::Three([
        TextureChannel::Red,
        TextureChannel::Green,
        TextureChannel::Blue,
    ]);
    pub const RGBA: Self = Self::Four([
        TextureChannel::Red,
        TextureChannel::Green,
        TextureChannel::Blue,
        TextureChannel::Alpha,
    ]);

    pub fn as_slice(&self) -> &[TextureChannel] {
        match self {
            Self::One(channels) => channels,
            Self::Two(channels) => channels,
            Self::Three(channels) => channels,
            Self::Four(channels) => channels,
        }
    }

    pub const fn lane_count(self) -> u8 {
        match self {
            Self::One(_) => 1,
            Self::Two(_) => 2,
            Self::Three(_) => 3,
            Self::Four(_) => 4,
        }
    }
}
