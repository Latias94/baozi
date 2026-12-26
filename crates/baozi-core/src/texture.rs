use crate::SharedBytes;
use crate::{ImageId, MetadataMap, SamplerId, TextureId, Vec2};

/// The direction encoded by the Y component of a tangent-space normal map.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum NormalMapHandedness {
    /// No source convention was recorded.
    #[default]
    Unknown,
    /// Positive Y uses the OpenGL and glTF convention.
    OpenGl,
    /// Y is inverted relative to the OpenGL convention.
    DirectX,
}

/// An image resource shared by one or more textures.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct Image {
    /// Optional display name of the image.
    pub name: Option<String>,
    /// Image bytes or an external reference.
    pub data: ImageData,
    /// Application or source metadata attached to the image.
    pub metadata: MetadataMap,
    /// Zero-based object index in the source glTF document, when retained.
    pub source_index: Option<u32>,
    /// Recorded normal-map convention of these pixels, shared by every texture using the image.
    #[cfg_attr(feature = "serde", serde(default))]
    pub normal_handedness: NormalMapHandedness,
}

impl Image {
    /// Creates an unnamed image from its source data.
    pub fn new(data: ImageData) -> Self {
        Self {
            name: None,
            data,
            metadata: MetadataMap::new(),
            source_index: None,
            normal_handedness: NormalMapHandedness::Unknown,
        }
    }

    /// Moves out the encoded or pixel bytes, or returns `None` for a URI-only image.
    pub fn into_bytes(self) -> Option<SharedBytes> {
        self.data.into_bytes()
    }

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
#[non_exhaustive]
pub enum ImageData {
    /// Complete encoded image payload, such as a PNG or JPEG file.
    Encoded {
        /// Shared, nonempty encoded bytes.
        bytes: SharedBytes,
        /// MIME media type when supplied by the source.
        media_type: Option<String>,
        /// The original URI, when available.
        uri: Option<String>,
    },
    /// Decoded pixels with an explicit component layout.
    Pixels {
        /// Nonzero width in pixels.
        width: u32,
        /// Nonzero height in pixels.
        height: u32,
        /// Component order, width, and representation of each pixel.
        format: PixelFormat,
        /// Contiguous rows of interleaved components. Multi-byte components are little-endian.
        /// The byte count must equal `width * height * format.bytes_per_pixel()`.
        bytes: SharedBytes,
    },
    /// Image stored as a URI reference to an external resource.
    External {
        /// Nonempty URI, which may be relative to the source asset.
        uri: String,
        /// MIME media type when known.
        media_type: Option<String>,
    },
}

impl ImageData {
    /// Moves the shared encoded or pixel bytes without copying, or returns `None` for a URI.
    pub fn into_bytes(self) -> Option<SharedBytes> {
        match self {
            Self::Encoded { bytes, .. } | Self::Pixels { bytes, .. } => Some(bytes),
            Self::External { .. } => None,
        }
    }
}

/// Pixel channel layout with unsigned integer or IEEE 754 float components.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum PixelFormat {
    /// One unsigned 8-bit red component.
    R8,
    /// Unsigned 8-bit red and green components, in that order.
    Rg8,
    /// Unsigned 8-bit red, green, and blue components, in that order.
    Rgb8,
    /// Unsigned 8-bit red, green, blue, and alpha components, in that order.
    Rgba8,
    /// One unsigned 16-bit red component.
    R16,
    /// Unsigned 16-bit red and green components, in that order.
    Rg16,
    /// Unsigned 16-bit red, green, and blue components, in that order.
    Rgb16,
    /// Unsigned 16-bit red, green, blue, and alpha components, in that order.
    Rgba16,
    /// One 32-bit floating-point red component.
    R32Float,
    /// 32-bit floating-point red and green components, in that order.
    Rg32Float,
    /// 32-bit floating-point red, green, and blue components, in that order.
    Rgb32Float,
    /// 32-bit floating-point red, green, blue, and alpha components, in that order.
    Rgba32Float,
    /// Four unsigned 8-bit components in blue, green, red, alpha order.
    Bgra8,
}

impl PixelFormat {
    /// Returns the number of stored components per pixel.
    pub const fn channels(self) -> usize {
        match self {
            Self::R8 | Self::R16 | Self::R32Float => 1,
            Self::Rg8 | Self::Rg16 | Self::Rg32Float => 2,
            Self::Rgb8 | Self::Rgb16 | Self::Rgb32Float => 3,
            Self::Rgba8 | Self::Rgba16 | Self::Rgba32Float | Self::Bgra8 => 4,
        }
    }

    /// Returns whether the stored components are floating-point values.
    pub const fn is_float(self) -> bool {
        matches!(
            self,
            Self::R32Float | Self::Rg32Float | Self::Rgb32Float | Self::Rgba32Float
        )
    }

    /// Returns the byte width of one tightly packed pixel.
    pub const fn bytes_per_pixel(self) -> usize {
        match self {
            Self::R8 => 1,
            Self::Rg8 | Self::R16 => 2,
            Self::Rgb8 => 3,
            Self::Rgba8 | Self::Bgra8 | Self::Rg16 | Self::R32Float => 4,
            Self::Rgb16 => 6,
            Self::Rgba16 | Self::Rg32Float => 8,
            Self::Rgb32Float => 12,
            Self::Rgba32Float => 16,
        }
    }

    /// Expands tightly packed 8-bit pixels to RGBA channel order.
    ///
    /// Missing color channels become zero and missing alpha becomes 255. Returns `None`
    /// for other component widths, partial pixels, or output allocation failure.
    pub fn expand_to_rgba8(self, bytes: &[u8]) -> Option<Vec<u8>> {
        match self {
            Self::R8 => expand_pixels(bytes, |[red]| [red, 0, 0, 255]),
            Self::Rg8 => expand_pixels(bytes, |[red, green]| [red, green, 0, 255]),
            Self::Rgb8 => expand_pixels(bytes, |[red, green, blue]| [red, green, blue, 255]),
            Self::Rgba8 => expand_pixels(bytes, |pixel| pixel),
            Self::Bgra8 => {
                expand_pixels(bytes, |[blue, green, red, alpha]| [red, green, blue, alpha])
            }
            _ => None,
        }
    }
}

fn expand_pixels<const N: usize>(
    bytes: &[u8],
    to_rgba: impl Fn([u8; N]) -> [u8; 4],
) -> Option<Vec<u8>> {
    let (pixels, remainder) = bytes.as_chunks::<N>();
    if !remainder.is_empty() {
        return None;
    }
    let mut rgba = Vec::new();
    rgba.try_reserve_exact(pixels.len().checked_mul(4)?).ok()?;
    for &pixel in pixels {
        rgba.extend_from_slice(&to_rgba(pixel));
    }
    Some(rgba)
}

/// Magnification or minification filtering within a mip level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum TexelFilter {
    /// Sample the nearest texel.
    Nearest,
    /// Interpolate linearly between neighboring texels.
    #[default]
    Linear,
}

/// Filtering between mip levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum MipmapFilter {
    /// Sample the base level only.
    None,
    /// Sample the nearest mip level.
    Nearest,
    /// Interpolate samples from neighboring mip levels.
    #[default]
    Linear,
}

/// Addressing behavior for one texture coordinate axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TextureAddressMode {
    /// Repeat the image on each unit interval.
    #[default]
    Repeat,
    /// Repeat the image, reversing the coordinate on every other interval.
    MirroredRepeat,
    /// Extend the edge texels past the unit interval.
    ClampToEdge,
    /// Sample a border value outside the unit interval.
    ClampToBorder,
    /// Inactive outside `[0, 1]`. Within that interval, sample as `ClampToEdge`.
    Decal,
}

/// Sampling state shared by textures. The default uses linear filters and repeating addresses.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct Sampler {
    /// Optional display name of the sampler.
    pub name: Option<String>,
    /// Within-level filter for minified textures.
    pub minification: TexelFilter,
    /// Within-level filter for magnified textures.
    pub magnification: TexelFilter,
    /// Filter used to select or combine mip levels.
    pub mipmap: MipmapFilter,
    /// Addressing behavior on the U axis.
    pub address_u: TextureAddressMode,
    /// Addressing behavior on the V axis.
    pub address_v: TextureAddressMode,
    /// Addressing behavior on the W axis for three-component coordinates.
    pub address_w: TextureAddressMode,
    /// Application or source metadata attached to the sampler.
    pub metadata: MetadataMap,
}

/// An image paired with optional sampling state.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct Texture {
    /// Image resource sampled by the texture.
    pub image: ImageId,
    /// Authored sampling state, when specified.
    pub sampler: Option<SamplerId>,
    /// Optional display name of the texture.
    pub name: Option<String>,
    /// Application or source metadata attached to the texture.
    pub metadata: MetadataMap,
}

impl Texture {
    /// Creates an unnamed texture with no explicit sampler.
    pub fn new(image: ImageId) -> Self {
        Self {
            image,
            sampler: None,
            name: None,
            metadata: MetadataMap::new(),
        }
    }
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
#[non_exhaustive]
pub struct TextureBinding {
    /// Texture sampled by this binding.
    pub texture: TextureId,
    /// Material property supplied by the sampled values.
    pub role: TextureRole,
    /// Operation that combines this layer with the preceding value for its role.
    pub blend_op: TextureBlendOp,
    /// Transform applied to the selected UV coordinates before sampling.
    pub transform: TextureTransform,
    /// Zero-based UV channel index.
    pub uv_set: u32,
    /// Output lane layout selecting sampled channels and constants for the role.
    pub swizzle: TextureChannelSwizzle,
    /// Transfer and color interpretation of the sampled values.
    pub color_interpretation: ColorInterpretation,
    /// Finite role-specific multiplier. Only `Normal`, `ClearcoatNormal`, `Height`, `Displacement`,
    /// and `ShadingShift` may have negative strengths. Occlusion strength is in `[0, 1]`.
    pub strength: f32,
}

impl TextureBinding {
    /// Creates a binding on UV set zero with an identity transform and unit strength.
    ///
    /// Color roles default to sRGB. Packed metallic-roughness maps read blue for metallic
    /// and green for roughness. Scalar maps read red, except MToon `OutlineWidth` (green)
    /// and `UvAnimationMask` (blue), matching `VRMC_materials_mtoon`.
    pub fn new(role: TextureRole, texture: TextureId) -> Self {
        let (color_interpretation, swizzle) = role.default_binding_layout();
        Self {
            texture,
            role,
            blend_op: TextureBlendOp::default(),
            transform: TextureTransform::IDENTITY,
            uv_set: 0,
            swizzle,
            color_interpretation,
            strength: 1.0,
        }
    }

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

        let (default_interpretation, default_swizzle) = self.role.default_binding_layout();
        let expects_data = default_interpretation == ColorInterpretation::Data;
        let is_data = self.color_interpretation == ColorInterpretation::Data;
        let lanes = self.swizzle.lane_count();
        let valid_lanes = match self.role {
            TextureRole::BaseColor | TextureRole::Diffuse => (3..=4).contains(&lanes),
            TextureRole::Normal | TextureRole::ClearcoatNormal => (2..=3).contains(&lanes),
            _ => lanes == default_swizzle.lane_count(),
        };
        expects_data == is_data
            && valid_lanes
            && (self.role != TextureRole::Occlusion || (0.0..=1.0).contains(&self.strength))
    }
}

/// The material property supplied by a texture binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum TextureRole {
    /// Base surface color, with optional alpha.
    BaseColor,
    /// Diffuse reflection color, with optional alpha.
    Diffuse,
    /// Specular reflection color.
    Specular,
    /// Scalar metalness.
    Metallic,
    /// Scalar surface roughness.
    Roughness,
    /// Two output lanes in metallic, roughness order.
    MetallicRoughness,
    /// Tangent-space surface normal map.
    Normal,
    /// Scalar ambient occlusion.
    Occlusion,
    /// Emissive color.
    Emissive,
    /// Scalar surface opacity.
    Opacity,
    /// Scalar surface displacement.
    Displacement,
    /// Scalar clearcoat weight.
    Clearcoat,
    /// Scalar roughness of the clearcoat layer.
    ClearcoatRoughness,
    /// Tangent-space normal map for the clearcoat layer.
    ClearcoatNormal,
    /// Scalar transmission factor.
    Transmission,
    /// Scalar diffuse transmission factor.
    DiffuseTransmission,
    /// Color of diffusely transmitted light.
    DiffuseTransmissionColor,
    /// Scalar control of the transmitting medium's thickness.
    Thickness,
    /// Color of the sheen layer.
    SheenColor,
    /// Scalar roughness of the sheen layer.
    SheenRoughness,
    /// A scalar bump map.
    Height,
    /// Legacy ambient reflection color.
    Ambient,
    /// Scalar control of the legacy shininess exponent.
    Shininess,
    /// Scalar strength of the dielectric specular reflection.
    SpecularFactor,
    /// Color of the dielectric specular reflection.
    SpecularColor,
    /// Specular color in RGB and linear glossiness in alpha.
    SpecularGlossiness,
    /// Scalar glossiness.
    Glossiness,
    /// Direction in the first two output lanes and strength in the third.
    Anisotropy,
    /// Scalar strength of the thin-film interference effect.
    Iridescence,
    /// Scalar control of thin-film thickness.
    IridescenceThickness,
    /// Color of the shaded band.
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

impl TextureRole {
    fn default_binding_layout(self) -> (ColorInterpretation, TextureChannelSwizzle) {
        use ColorInterpretation::{Data, SrgbColor};
        use TextureChannelSwizzle as Swizzle;

        match self {
            Self::BaseColor | Self::Diffuse | Self::SpecularGlossiness => {
                (SrgbColor, Swizzle::RGBA)
            }
            Self::Ambient
            | Self::Specular
            | Self::SpecularColor
            | Self::Emissive
            | Self::DiffuseTransmissionColor
            | Self::SheenColor
            | Self::ShadeColor
            | Self::Matcap
            | Self::Rim => (SrgbColor, Swizzle::RGB),
            Self::MetallicRoughness => (Data, Swizzle::BLUE_GREEN),
            Self::Normal | Self::ClearcoatNormal | Self::Anisotropy => (Data, Swizzle::RGB),
            Self::Metallic
            | Self::Roughness
            | Self::Occlusion
            | Self::SpecularFactor
            | Self::Glossiness
            | Self::Shininess
            | Self::Opacity
            | Self::Displacement
            | Self::Clearcoat
            | Self::ClearcoatRoughness
            | Self::Transmission
            | Self::DiffuseTransmission
            | Self::Thickness
            | Self::SheenRoughness
            | Self::Height
            | Self::Iridescence
            | Self::IridescenceThickness
            | Self::ShadingShift => (Data, Swizzle::RED),
            Self::OutlineWidth => (Data, Swizzle::GREEN),
            Self::UvAnimationMask => (Data, Swizzle::BLUE),
        }
    }
}

/// How a binding combines its sample with the preceding value for the same role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum TextureBlendOp {
    /// Use the sample in place of the previous value.
    #[default]
    Replace,
    /// Multiply the previous value by the sample.
    Multiply,
    /// Add the sample to the previous value.
    Add,
    /// Subtract the sample from the previous value.
    Subtract,
    /// Use screen blending, `1 - (1 - previous) * (1 - sample)`.
    Screen,
}

/// An affine UV transform applied as `offset + pivot + R(rotation) * (scale * (uv - pivot))`.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TextureTransform {
    /// Offset added after scaling and rotation, expressed in UV units.
    pub offset: Vec2,
    /// Counterclockwise rotation in radians in the UV coordinate plane.
    pub rotation: f32,
    /// Dimensionless scale along U and V, applied before rotation.
    pub scale: Vec2,
    /// Center of scaling and rotation, expressed in UV coordinates.
    pub pivot: Vec2,
}

impl TextureTransform {
    /// A transform that leaves UV coordinates unchanged.
    pub const IDENTITY: Self = Self {
        offset: Vec2::ZERO,
        rotation: 0.0,
        scale: Vec2::ONE,
        pivot: Vec2::ZERO,
    };

    /// Returns the row-major Jacobian and translation for `jacobian * uv + translation`.
    pub fn to_affine2d(self) -> ([[f64; 2]; 2], [f64; 2]) {
        let [sx, sy] = self.scale.to_array().map(f64::from);
        let [px, py] = self.pivot.to_array().map(f64::from);
        let [ox, oy] = self.offset.to_array().map(f64::from);
        let (sin, cos) = f64::from(self.rotation).sin_cos();
        let (a, b, c, d) = (cos * sx, -sin * sy, sin * sx, cos * sy);
        (
            [[a, b], [c, d]],
            [ox + (1.0 - a) * px - b * py, oy - c * px + (1.0 - d) * py],
        )
    }

    /// Transforms one UV coordinate in double precision and rounds the result to `f32`.
    pub fn apply(self, uv: Vec2) -> Vec2 {
        let ([[a, b], [c, d]], [tx, ty]) = self.to_affine2d();
        let [u, v] = uv.to_array().map(f64::from);
        Vec2::new((a * u + b * v + tx) as f32, (c * u + d * v + ty) as f32)
    }

    /// Returns whether the Jacobian mixes, reverses, or collapses either tangent axis.
    pub fn changes_tangent_axes(self) -> bool {
        let ([[a, b], [c, d]], _) = self.to_affine2d();
        b != 0.0 || c != 0.0 || a <= 0.0 || d <= 0.0
    }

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
#[non_exhaustive]
pub enum ColorInterpretation {
    /// Decode RGB using the sRGB transfer function. Alpha remains linear.
    SrgbColor,
    /// Read the sampled channels as linear color.
    LinearColor,
    /// Read the sampled channels as data without a color transfer function.
    Data,
}

impl ColorInterpretation {
    /// Decodes one sRGB color channel using the IEC 61966-2-1 transfer function.
    pub fn srgb_to_linear_channel(srgb: f32) -> f32 {
        let srgb = f64::from(srgb);
        let linear = if srgb <= 0.04045 {
            srgb / 12.92
        } else {
            ((srgb + 0.055) / 1.055).powf(2.4)
        };
        linear as f32
    }

    /// Encodes one linear color channel using the IEC 61966-2-1 sRGB transfer function.
    pub fn linear_to_srgb_channel(linear: f32) -> f32 {
        let linear = f64::from(linear);
        let srgb = if linear <= 0.0031308 {
            12.92 * linear
        } else {
            1.055 * linear.powf(1.0 / 2.4) - 0.055
        };
        srgb as f32
    }

    /// Decodes the red, green, and blue channels of an sRGB color.
    pub fn srgb_to_linear_rgb(rgb: [f32; 3]) -> [f32; 3] {
        rgb.map(Self::srgb_to_linear_channel)
    }

    /// Encodes the red, green, and blue channels of a linear color as sRGB.
    pub fn linear_to_srgb_rgb(rgb: [f32; 3]) -> [f32; 3] {
        rgb.map(Self::linear_to_srgb_channel)
    }
}

/// A sampled component or a constant written to an output lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TextureChannel {
    /// The source sample's red component.
    Red,
    /// The source sample's green component.
    Green,
    /// The source sample's blue component.
    Blue,
    /// The source sample's alpha component.
    Alpha,
    /// Literal zero.
    Zero,
    /// Literal one.
    One,
}

/// A fixed-size mapping from sampled components to one through four output lanes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TextureChannelSwizzle {
    /// One output lane.
    One([TextureChannel; 1]),
    /// Two output lanes, in array order.
    Two([TextureChannel; 2]),
    /// Three output lanes, in array order.
    Three([TextureChannel; 3]),
    /// Four output lanes, in array order.
    Four([TextureChannel; 4]),
}

impl TextureChannelSwizzle {
    /// One lane selecting red.
    pub const RED: Self = Self::One([TextureChannel::Red]);
    /// One lane selecting green.
    pub const GREEN: Self = Self::One([TextureChannel::Green]);
    /// One lane selecting blue.
    pub const BLUE: Self = Self::One([TextureChannel::Blue]);
    /// One lane selecting alpha.
    pub const ALPHA: Self = Self::One([TextureChannel::Alpha]);
    /// Blue then green, the default order for packed metallic-roughness bindings.
    pub const BLUE_GREEN: Self = Self::Two([TextureChannel::Blue, TextureChannel::Green]);
    /// Red, green, and blue in order.
    pub const RGB: Self = Self::Three([
        TextureChannel::Red,
        TextureChannel::Green,
        TextureChannel::Blue,
    ]);
    /// Red, green, blue, and alpha in order.
    pub const RGBA: Self = Self::Four([
        TextureChannel::Red,
        TextureChannel::Green,
        TextureChannel::Blue,
        TextureChannel::Alpha,
    ]);

    /// Borrows the channel selectors in output lane order.
    pub fn as_slice(&self) -> &[TextureChannel] {
        match self {
            Self::One(channels) => channels,
            Self::Two(channels) => channels,
            Self::Three(channels) => channels,
            Self::Four(channels) => channels,
        }
    }

    /// Returns the number of output lanes, including constant lanes.
    pub const fn lane_count(self) -> u8 {
        match self {
            Self::One(_) => 1,
            Self::Two(_) => 2,
            Self::Three(_) => 3,
            Self::Four(_) => 4,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "serde")]
    #[test]
    fn serialized_images_accept_missing_normal_handedness() {
        let mut image = Image::new(ImageData::External {
            uri: "normal.png".into(),
            media_type: None,
        });
        image.normal_handedness = NormalMapHandedness::DirectX;
        let mut wire = serde_json::to_value(&image).unwrap();
        assert_eq!(
            serde_json::from_value::<Image>(wire.clone()).unwrap(),
            image
        );
        wire.as_object_mut().unwrap().remove("normal_handedness");
        assert_eq!(
            serde_json::from_value::<Image>(wire)
                .unwrap()
                .normal_handedness,
            NormalMapHandedness::Unknown,
        );
    }

    #[test]
    fn srgb_transfer_uses_the_linear_and_power_branches() {
        use ColorInterpretation as Color;

        assert_eq!(
            Color::srgb_to_linear_rgb([0.02, 0.04045, 0.5]),
            [0.001_547_987_6, 0.003_130_805, 0.214_041_14]
        );
        assert_eq!(
            Color::linear_to_srgb_rgb([0.002, 0.18, 1.0]),
            [0.025_840_001, 0.461_356_13, 1.0]
        );
        for byte in 0..=u8::MAX {
            let srgb = f32::from(byte) / 255.0;
            let linear = Color::srgb_to_linear_channel(srgb);
            assert!((Color::linear_to_srgb_channel(linear) - srgb).abs() <= f32::EPSILON);
        }
    }

    #[test]
    fn pixel_expansion_preserves_channels_and_rejects_partial_pixels() {
        use PixelFormat::*;

        for (format, source, expected) in [
            (R8, &[1, 5][..], [1, 0, 0, 255, 5, 0, 0, 255]),
            (Rg8, &[1, 2, 5, 6], [1, 2, 0, 255, 5, 6, 0, 255]),
            (Rgb8, &[1, 2, 3, 5, 6, 7], [1, 2, 3, 255, 5, 6, 7, 255]),
            (Rgba8, &[1, 2, 3, 4, 5, 6, 7, 8], [1, 2, 3, 4, 5, 6, 7, 8]),
            (Bgra8, &[3, 2, 1, 4, 7, 6, 5, 8], [1, 2, 3, 4, 5, 6, 7, 8]),
        ] {
            assert_eq!(format.channels(), source.len() / 2);
            assert_eq!(format.bytes_per_pixel(), format.channels());
            assert!(!format.is_float());
            assert_eq!(format.expand_to_rgba8(source), Some(expected.to_vec()));
            if format.channels() > 1 {
                assert_eq!(format.expand_to_rgba8(&source[..source.len() - 1]), None);
            }
        }
        assert_eq!(Bgra8.expand_to_rgba8(&[]), Some(Vec::new()));
        assert_eq!(Rgb16.channels(), 3);
        assert!(!Rgb16.is_float());
        assert_eq!(Rgb16.expand_to_rgba8(&[0; 6]), None);
        assert_eq!(Rg32Float.channels(), 2);
        assert!(Rg32Float.is_float());
        assert_eq!(Rg32Float.expand_to_rgba8(&[0; 8]), None);
    }

    #[test]
    fn uv_transform_scales_and_rotates_about_the_pivot() {
        let transform = TextureTransform {
            offset: Vec2::new(1.0, -2.0),
            rotation: core::f32::consts::FRAC_PI_2,
            scale: Vec2::new(2.0, 3.0),
            pivot: Vec2::new(4.0, 5.0),
        };
        let (jacobian, translation) = transform.to_affine2d();
        for (actual, expected) in jacobian.into_iter().flatten().zip([0.0, -3.0, 2.0, 0.0]) {
            assert!((actual - expected).abs() < 1e-6);
        }
        assert!((translation[0] - 20.0).abs() < 1e-6);
        assert!((translation[1] + 5.0).abs() < 1e-6);
        assert_eq!(transform.apply(transform.pivot), Vec2::new(5.0, 3.0));
        let mapped = transform.apply(Vec2::new(5.0, 7.0));
        assert!((mapped.x + 1.0).abs() < 1e-6);
        assert!((mapped.y - 5.0).abs() < 1e-6);
        assert!(transform.changes_tangent_axes());
    }

    #[test]
    fn uv_transform_distinguishes_positive_scaling_from_axis_collapse_or_reversal() {
        for (scale, changes) in [
            (Vec2::new(2.0, 3.0), false),
            (Vec2::new(-1.0, 1.0), true),
            (Vec2::new(1.0, -1.0), true),
            (Vec2::new(0.0, 1.0), true),
            (Vec2::new(1.0, -0.0), true),
        ] {
            let transform = TextureTransform {
                offset: Vec2::new(2.0, 3.0),
                scale,
                ..TextureTransform::IDENTITY
            };
            assert_eq!(transform.changes_tangent_axes(), changes);
        }
    }

    #[test]
    fn texture_binding_defaults_follow_the_role() {
        use ColorInterpretation::{Data, SrgbColor};
        use TextureChannelSwizzle as Swizzle;
        use TextureRole::*;

        for (role, color, swizzle) in [
            (BaseColor, SrgbColor, Swizzle::RGBA),
            (Emissive, SrgbColor, Swizzle::RGB),
            (SpecularGlossiness, SrgbColor, Swizzle::RGBA),
            (MetallicRoughness, Data, Swizzle::BLUE_GREEN),
            (Normal, Data, Swizzle::RGB),
            (Anisotropy, Data, Swizzle::RGB),
            (Occlusion, Data, Swizzle::RED),
        ] {
            let binding = TextureBinding::new(role, TextureId(0));
            assert_eq!(
                (binding.color_interpretation, binding.swizzle),
                (color, swizzle)
            );
            assert!(binding.is_valid(), "{role:?}");
        }
    }
}
