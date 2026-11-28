use std::collections::BTreeMap;

/// Owned asset metadata with arbitrary string keys.
pub type MetadataMap = BTreeMap<String, MetadataValue>;

/// A scalar, typed value, or recursively nested metadata container.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum MetadataValue {
    Null,
    Bool(bool),
    Int(i64),
    Uint(u64),
    Float(f64),
    String(String),
    Bytes(Vec<u8>),
    Vec2([f32; 2]),
    Vec3([f32; 3]),
    Vec4([f32; 4]),
    /// A column-major matrix.
    Mat4([[f32; 4]; 4]),
    Array(Vec<MetadataValue>),
    Map(MetadataMap),
}
