use crate::ColorInterpretation;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum AttributeDomain {
    Vertex,
    Corner,
    Face,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TypedAttribute<T> {
    pub domain: AttributeDomain,
    pub values: Vec<T>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TangentBasis {
    /// The construction and bitangent encoding are unspecified.
    #[default]
    Unknown,
    /// The bitangent is `w * cross(normal, xyz)`.
    SignInW,
    /// MikkTSpace tangents with the handedness sign in `w` and unspecified UV provenance.
    MikkTSpace,
    /// MikkTSpace tangents for an explicitly selected UV set with the handedness sign in `w`.
    MikkTSpaceUv(u32),
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TangentAttribute {
    pub domain: AttributeDomain,
    pub values: Vec<[f32; 4]>,
    pub basis: TangentBasis,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TexcoordValues {
    Vec2(Vec<[f32; 2]>),
    Vec3(Vec<[f32; 3]>),
}

impl TexcoordValues {
    pub fn len(&self) -> usize {
        match self {
            Self::Vec2(values) => values.len(),
            Self::Vec3(values) => values.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TexcoordChannel {
    pub name: Option<String>,
    pub domain: AttributeDomain,
    pub values: TexcoordValues,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ColorChannel {
    pub name: Option<String>,
    pub domain: AttributeDomain,
    pub color_space: ColorInterpretation,
    pub values: Vec<[f32; 4]>,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum CustomAttributeData {
    F32(Vec<f32>),
    F64(Vec<f64>),
    I32(Vec<i32>),
    U32(Vec<u32>),
}

impl CustomAttributeData {
    /// Returns the scalar count in the flat payload.
    pub fn len(&self) -> usize {
        match self {
            Self::F32(values) => values.len(),
            Self::F64(values) => values.len(),
            Self::I32(values) => values.len(),
            Self::U32(values) => values.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CustomAttribute {
    pub name: String,
    pub domain: AttributeDomain,
    pub data: CustomAttributeData,
    /// Number of consecutive scalars per domain element.
    pub lanes: usize,
}
