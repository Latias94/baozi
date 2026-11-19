use crate::namespaced::{MAX_NAMESPACED_NAME_LEN, NamespacedNameError, validate_namespace};

mod tangent;

pub use tangent::{
    TangentBasisConvention, TangentConventionField, TangentConventions,
    TangentConventionsValidationError, TangentHandednessEncoding, TangentSchemaBindingError,
};

/// The primitive-owned cardinality domain of an attribute.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AttributeDomain {
    Vertex,
    Corner,
    Face,
}

/// A bounded custom attribute identity with a controlled namespace and an exact source-local name.
///
/// The namespace follows the lowercase ASCII namespace rules used by other Baozi identifiers.
/// The nonempty local name is UTF-8 without control characters and is never case-folded or
/// sanitized; punctuation, including additional colons, belongs to the local name. The complete
/// `namespace:local_name` is limited to 64 encoded bytes, like other namespaced identifiers.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CustomAttributeSemantic {
    bytes: [u8; MAX_NAMESPACED_NAME_LEN],
}

impl CustomAttributeSemantic {
    pub fn new(value: impl AsRef<str>) -> Result<Self, NamespacedNameError> {
        let value = value.as_ref();
        validate_custom_attribute_name(value)?;
        let mut bytes = [0; MAX_NAMESPACED_NAME_LEN];
        bytes[..value.len()].copy_from_slice(value.as_bytes());
        Ok(Self { bytes })
    }

    pub fn namespace(&self) -> &str {
        self.as_str()
            .split_once(':')
            .expect("validated namespace")
            .0
    }

    pub fn local_name(&self) -> &str {
        self.as_str()
            .split_once(':')
            .expect("validated local name")
            .1
    }

    pub fn as_str(&self) -> &str {
        let len = self
            .bytes
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(self.bytes.len());
        std::str::from_utf8(&self.bytes[..len]).expect("validated UTF-8 custom attribute name")
    }
}

impl std::fmt::Debug for CustomAttributeSemantic {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_tuple("CustomAttributeSemantic")
            .field(&self.as_str())
            .finish()
    }
}

pub(crate) fn validate_custom_attribute_name(value: &str) -> Result<(), NamespacedNameError> {
    if value.is_empty() {
        return Err(NamespacedNameError::Empty);
    }
    if value.len() > MAX_NAMESPACED_NAME_LEN {
        return Err(NamespacedNameError::TooLong {
            maximum: MAX_NAMESPACED_NAME_LEN,
        });
    }
    let (namespace, local_name) = value
        .split_once(':')
        .filter(|(namespace, local_name)| !namespace.is_empty() && !local_name.is_empty())
        .ok_or(NamespacedNameError::Separator)?;
    validate_namespace(namespace)?;
    if let Some((offset, _)) = local_name
        .char_indices()
        .find(|(_, character)| character.is_control())
    {
        return Err(NamespacedNameError::InvalidByte {
            offset: namespace.len() + 1 + offset,
        });
    }
    Ok(())
}

/// Canonical built-in and extension attribute semantics.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AttributeSemantic {
    Position,
    Normal,
    Tangent,
    Texcoord(u32),
    Color(u32),
    SmoothingGroup,
    Custom(CustomAttributeSemantic),
    /// Dense Vertex-domain U32 triples for shared source positions across primitive partitions.
    /// The first two lanes hold the zero-based source vertex ordinal, low word first. The last
    /// lane holds the exclusive end of the run in the owning logical mesh's primitive order.
    SmoothingVertex,
}

impl AttributeSemantic {
    pub fn kind(&self) -> AttributeSemanticKind {
        match self {
            Self::Position => AttributeSemanticKind::Position,
            Self::Normal => AttributeSemanticKind::Normal,
            Self::Tangent => AttributeSemanticKind::Tangent,
            Self::Texcoord(_) => AttributeSemanticKind::Texcoord,
            Self::Color(_) => AttributeSemanticKind::Color,
            Self::SmoothingGroup => AttributeSemanticKind::SmoothingGroup,
            Self::Custom(_) => AttributeSemanticKind::Custom,
            Self::SmoothingVertex => AttributeSemanticKind::SmoothingVertex,
        }
    }
}

/// A text-free semantic category suitable for diagnostics and errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AttributeSemanticKind {
    Position,
    Normal,
    Tangent,
    Texcoord,
    Color,
    SmoothingGroup,
    Custom,
    SmoothingVertex,
}

#[cfg(test)]
mod tests {
    use super::{AttributeSemantic, AttributeSemanticKind, CustomAttributeSemantic};

    #[test]
    fn custom_semantics_preserve_validated_names() {
        let semantic = CustomAttributeSemantic::new("ply:temperature").unwrap();

        assert_eq!(semantic.as_str(), "ply:temperature");
        assert_eq!(
            AttributeSemantic::Custom(semantic).kind(),
            AttributeSemanticKind::Custom
        );
    }

    #[test]
    fn custom_semantics_reject_unqualified_names() {
        assert!(CustomAttributeSemantic::new("temperature").is_err());
    }
}
