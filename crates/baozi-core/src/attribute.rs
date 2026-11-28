use crate::ColorInterpretation;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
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

impl<T> TypedAttribute<T> {
    /// Creates an attribute with one value per element of its domain.
    pub fn new(domain: AttributeDomain, values: Vec<T>) -> Self {
        Self { domain, values }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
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
    /// Legacy MikkTSpace and other bases without UV provenance return `None`.
    pub fn uv_set(&self) -> Option<u32> {
        match self.basis {
            TangentBasis::MikkTSpaceUv(set) => Some(set),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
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

impl TexcoordChannel {
    /// Creates an unnamed UV channel with its authored domain and component count.
    pub fn new(domain: AttributeDomain, values: TexcoordValues) -> Self {
        Self {
            name: None,
            domain,
            values,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ColorChannel {
    pub name: Option<String>,
    pub domain: AttributeDomain,
    pub color_space: ColorInterpretation,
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
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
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
