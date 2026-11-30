use crate::ColorInterpretation;

/// Which elements of a primitive an attribute is indexed by.
/// See [`Primitive::domain_len`](crate::Primitive::domain_len) for the expected element count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum AttributeDomain {
    /// One element per entry in the position stream, in vertex order.
    Vertex,
    /// One element per entry in the explicit or implicit corner stream.
    Corner,
    /// One element per face assembled from the corner stream, in topology order.
    Face,
}

/// A stream of typed values indexed by a primitive's attribute domain.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TypedAttribute<T> {
    /// The primitive elements addressed by the stream.
    pub domain: AttributeDomain,
    /// One value per domain element, in domain order.
    pub values: Vec<T>,
}

impl<T> TypedAttribute<T> {
    /// Creates an attribute with one value per element of its domain.
    pub fn new(domain: AttributeDomain, values: Vec<T>) -> Self {
        Self { domain, values }
    }

    /// Moves out the values without copying the stream.
    pub fn into_values(self) -> Vec<T> {
        self.values
    }
}

/// How tangent directions encode the bitangent and, when known, their UV provenance.
///
/// For signed frames, `B = w * cross(N, T)` points toward the top of the sampled image:
/// opposite increasing V in a top-left UV origin, and along increasing V in a bottom-left
/// origin. Spatial reflections and actual UV mirrors reverse `w`. Re-parameterizing the
/// UV origin and conjugating texture transforms leaves the frame unchanged.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum TangentBasis {
    /// The construction and bitangent encoding are unspecified.
    #[default]
    Unknown,
    /// An image-up bitangent with its sign in `w` and no recorded UV set.
    SignInW,
    /// An image-up MikkTSpace frame for the given UV set, with the bitangent sign in `w`.
    MikkTSpace(u32),
}

/// Mesh-local tangent directions with a declared bitangent convention.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TangentAttribute {
    /// The primitive elements addressed by the tangent stream.
    pub domain: AttributeDomain,
    /// One `[x, y, z, w]` tuple per domain element. In signed bases, `w` must be `-1` or `1`.
    pub values: Vec<[f32; 4]>,
    /// Convention for deriving the bitangent and identifying the source UV set.
    pub basis: TangentBasis,
}

impl TangentAttribute {
    /// Creates a tangent attribute with its authored basis and attribute domain.
    pub fn new(domain: AttributeDomain, values: Vec<[f32; 4]>, basis: TangentBasis) -> Self {
        Self {
            domain,
            values,
            basis,
        }
    }

    /// Returns the UV set explicitly recorded by the tangent basis.
    pub fn uv_set(&self) -> Option<u32> {
        match self.basis {
            TangentBasis::MikkTSpace(set) => Some(set),
            _ => None,
        }
    }

    /// Moves out the tangent rows without copying the stream.
    pub fn into_values(self) -> Vec<[f32; 4]> {
        self.values
    }
}

/// Texture coordinate values with the authored component count preserved.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum TexcoordValues {
    /// Two-component `[u, v]` coordinates.
    Vec2(Vec<[f32; 2]>),
    /// Three-component `[u, v, w]` coordinates.
    Vec3(Vec<[f32; 3]>),
}

impl TexcoordValues {
    /// Returns the number of coordinate tuples.
    pub fn len(&self) -> usize {
        match self {
            Self::Vec2(values) => values.len(),
            Self::Vec3(values) => values.len(),
        }
    }

    /// Returns whether the stream contains zero coordinate tuples.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Moves the two-component vector without copying.
    ///
    /// Returns the original stream as `Err` if it does not have two components.
    pub fn into_vec2(self) -> Result<Vec<[f32; 2]>, Self> {
        match self {
            Self::Vec2(values) => Ok(values),
            other => Err(other),
        }
    }

    /// Moves the three-component vector without copying.
    ///
    /// Returns the original stream as `Err` if it does not have three components.
    pub fn into_vec3(self) -> Result<Vec<[f32; 3]>, Self> {
        match self {
            Self::Vec3(values) => Ok(values),
            other => Err(other),
        }
    }
}

/// One texture coordinate set in the primitive's ordered list of UV channels.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TexcoordChannel {
    /// Optional display name. Texture bindings select channels by index.
    pub name: Option<String>,
    /// The primitive elements addressed by the coordinate stream.
    pub domain: AttributeDomain,
    /// One coordinate per domain element, using the scene's declared UV origin.
    pub values: TexcoordValues,
}

impl TexcoordChannel {
    /// Creates an unnamed UV channel with its authored domain and component count.
    pub fn new(domain: AttributeDomain, values: TexcoordValues) -> Self {
        Self {
            name: None,
            domain,
            values,
        }
    }

    /// Moves out two-component coordinates or returns the original channel on mismatch.
    pub fn into_vec2(self) -> Result<Vec<[f32; 2]>, Self> {
        match self.values {
            TexcoordValues::Vec2(values) => Ok(values),
            _ => Err(self),
        }
    }

    /// Moves out three-component coordinates or returns the original channel on mismatch.
    pub fn into_vec3(self) -> Result<Vec<[f32; 3]>, Self> {
        match self.values {
            TexcoordValues::Vec3(values) => Ok(values),
            _ => Err(self),
        }
    }
}

/// One channel of RGBA color values on a primitive.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ColorChannel {
    /// Optional display name for the channel.
    pub name: Option<String>,
    /// The primitive elements addressed by the color stream.
    pub domain: AttributeDomain,
    /// How to interpret RGB components. Alpha is linear.
    pub color_space: ColorInterpretation,
    /// One `[r, g, b, a]` value per domain element.
    pub values: Vec<[f32; 4]>,
}

impl ColorChannel {
    /// Creates an unnamed color channel with its domain and color interpretation.
    pub fn new(
        domain: AttributeDomain,
        color_space: ColorInterpretation,
        values: Vec<[f32; 4]>,
    ) -> Self {
        Self {
            name: None,
            domain,
            color_space,
            values,
        }
    }

    /// Moves the authored RGBA vector without copying or changing its color space.
    pub fn into_rgba_f32(self) -> Vec<[f32; 4]> {
        self.values
    }
}

/// Flat scalar storage for a [`CustomAttribute`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum CustomAttributeData {
    /// Single-precision floating-point scalars.
    F32(Vec<f32>),
    /// Double-precision floating-point scalars.
    F64(Vec<f64>),
    /// Signed 32-bit integer scalars.
    I32(Vec<i32>),
    /// Unsigned 32-bit integer scalars.
    U32(Vec<u32>),
}

impl CustomAttributeData {
    /// Moves out `f32` scalars or returns the original stream on mismatch.
    pub fn into_f32(self) -> Result<Vec<f32>, Self> {
        match self {
            Self::F32(values) => Ok(values),
            _ => Err(self),
        }
    }

    /// Moves out `f64` scalars or returns the original stream on mismatch.
    pub fn into_f64(self) -> Result<Vec<f64>, Self> {
        match self {
            Self::F64(values) => Ok(values),
            _ => Err(self),
        }
    }

    /// Moves out signed integer scalars or returns the original stream on mismatch.
    pub fn into_i32(self) -> Result<Vec<i32>, Self> {
        match self {
            Self::I32(values) => Ok(values),
            _ => Err(self),
        }
    }

    /// Moves out unsigned integer scalars or returns the original stream on mismatch.
    pub fn into_u32(self) -> Result<Vec<u32>, Self> {
        match self {
            Self::U32(values) => Ok(values),
            _ => Err(self),
        }
    }

    /// Returns the scalar count in the flat payload.
    pub fn len(&self) -> usize {
        match self {
            Self::F32(values) => values.len(),
            Self::F64(values) => values.len(),
            Self::I32(values) => values.len(),
            Self::U32(values) => values.len(),
        }
    }

    /// Returns whether the payload contains zero scalars.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// A named primitive attribute with a fixed number of scalar lanes per element.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CustomAttribute {
    /// Nonempty source or application semantic name.
    pub name: String,
    /// The primitive elements addressed by the attribute.
    pub domain: AttributeDomain,
    /// Scalar payload with the lanes of each element stored together in domain order.
    pub data: CustomAttributeData,
    /// Positive number of consecutive scalars per domain element.
    pub lanes: usize,
}

impl CustomAttribute {
    /// Creates a named attribute with `lanes` consecutive scalars per element.
    pub fn new(
        name: impl Into<String>,
        domain: AttributeDomain,
        lanes: usize,
        data: CustomAttributeData,
    ) -> Self {
        Self {
            name: name.into(),
            domain,
            data,
            lanes,
        }
    }
}
