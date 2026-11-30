use std::collections::BTreeMap;

/// Owned asset metadata with arbitrary string keys.
pub type MetadataMap = BTreeMap<String, MetadataValue>;

/// Reserved top-level key used by the glTF importer for direct object provenance.
#[doc(hidden)]
pub const GLTF_SOURCE_INDEX_KEY: &str = "gltf:source-index";

/// Iterates object metadata other than the glTF importer's source index.
#[doc(hidden)]
pub fn authored_metadata(
    metadata: &MetadataMap,
) -> impl Iterator<Item = (&String, &MetadataValue)> {
    metadata.iter().filter(|(key, value)| {
        key.as_str() != GLTF_SOURCE_INDEX_KEY
            || !matches!(value, MetadataValue::Uint(index) if u32::try_from(*index).is_ok())
    })
}

/// Checks whether an object carries metadata apart from its glTF source index.
#[doc(hidden)]
pub fn has_authored_metadata(metadata: &MetadataMap) -> bool {
    authored_metadata(metadata).next().is_some()
}

/// A scalar, typed value, or recursively nested metadata container.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum MetadataValue {
    /// An explicitly null value.
    Null,
    /// Boolean value.
    Bool(bool),
    /// Signed 64-bit integer.
    Int(i64),
    /// Unsigned 64-bit integer.
    Uint(u64),
    /// Double-precision floating-point number.
    Float(f64),
    /// Owned UTF-8 text.
    String(String),
    /// Owned byte payload.
    Bytes(Vec<u8>),
    /// Two-component `f32` vector in axis order.
    Vec2([f32; 2]),
    /// Three-component `f32` vector in axis order.
    Vec3([f32; 3]),
    /// Four-component `f32` vector in axis order.
    Vec4([f32; 4]),
    /// A column-major matrix.
    Mat4([[f32; 4]; 4]),
    /// Ordered sequence of metadata values.
    Array(Vec<MetadataValue>),
    /// Nested metadata keyed by strings.
    Map(MetadataMap),
}
