use super::{FieldShape, MarkerPermission, RecordKind, ScalarWidth};

/// Scalar types understood by the M6 template resolver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::recipe) enum Scalar {
    /// Double-precision number.
    Float,
    /// Single-precision number.
    Float32,
    /// Unsigned 32-bit integer.
    U32,
    /// Unsigned 64-bit integer.
    U64,
    /// Target-width unsigned integer.
    Usize,
    /// Boolean.
    Bool,
    /// String, including tokens for string-valued enums.
    String,
}

/// M6 traversal view computed from a slot's canonical shape and marker permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::recipe) enum Shape {
    /// Replaceable scalar.
    Scalar(Scalar),
    /// Array with the same marker rules at every index.
    Array(&'static Shape),
    /// Object with the same marker rules at every value.
    Map(&'static Shape),
    /// Record traversed by field name.
    Record(RecordKind),
    /// Definition traversed using its `op` tag.
    Node,
    /// Face predicate with a string-only whole replacement.
    Selector,
    /// Edge predicate with a string-only whole replacement.
    EdgeSelector,
    /// Selector assertion with a string-only whole replacement.
    Assertion,
    /// Socket reference traversed only at its named or anchor field.
    SocketRef,
    /// Position where markers are forbidden.
    Literal,
}

impl Shape {
    pub(super) const fn for_slot(shape: FieldShape, marker: MarkerPermission) -> Self {
        use FieldShape::{Array, Enum, FixedArray, Map, Record, Scalar as Leaf};
        use MarkerPermission::{LeafOnly, ScalarValue, WholeValueStringOnly};
        use RecordKind as R;
        use ScalarWidth as W;

        match (marker, shape) {
            (ScalarValue, Leaf(W::F64)) => Self::Scalar(Scalar::Float),
            (ScalarValue, Leaf(W::F32)) => Self::Scalar(Scalar::Float32),
            (ScalarValue, Leaf(W::U32)) => Self::Scalar(Scalar::U32),
            (ScalarValue, Leaf(W::U64)) => Self::Scalar(Scalar::U64),
            (ScalarValue, Leaf(W::Usize)) => Self::Scalar(Scalar::Usize),
            (ScalarValue, Leaf(W::Bool)) => Self::Scalar(Scalar::Bool),
            (ScalarValue, Leaf(W::String) | Enum(_)) => Self::Scalar(Scalar::String),
            (WholeValueStringOnly, Record(R::FaceSelector)) => Self::Selector,
            (WholeValueStringOnly, Record(R::EdgeSelector)) => Self::EdgeSelector,
            (WholeValueStringOnly, Record(R::Assertion)) => Self::Assertion,
            (WholeValueStringOnly, Record(R::CollisionProxyKind)) => {
                Self::Record(R::CollisionProxyKind)
            }
            (LeafOnly, Array(element) | FixedArray { element, .. }) => {
                Self::Array(&element.template_shape)
            }
            (LeafOnly, Map(value)) => Self::Map(&value.template_shape),
            (LeafOnly, Record(R::Node)) => Self::Node,
            (LeafOnly, Record(R::SocketRef)) => Self::SocketRef,
            (LeafOnly, Record(kind)) => Self::Record(kind),
            _ => Self::Literal,
        }
    }
}
