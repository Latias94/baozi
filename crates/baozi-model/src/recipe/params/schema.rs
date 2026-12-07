use serde_json::{Map as JsonMap, Value};

use crate::recipe::metadata::{
    Discriminator, RecordKind as R, SlotDescriptor, VariantDescriptor, node_op, record,
};

pub(in crate::recipe) use crate::recipe::metadata::{Scalar, Shape};

pub(in crate::recipe) const ROOT: Shape = SlotDescriptor::for_record(R::Recipe).template_shape();

pub(in crate::recipe) struct NodeFields(Option<&'static VariantDescriptor>);

impl NodeFields {
    pub(in crate::recipe) fn new(op: &str) -> Self {
        Self(node_op(op))
    }

    pub(in crate::recipe) fn accepts_source(&self) -> bool {
        self.0.is_some_and(|node| node.field("source").is_some())
    }

    pub(in crate::recipe) fn field(&self, key: &str) -> Shape {
        self.0
            .and_then(|node| node.field(key))
            .map_or(Shape::Literal, |field| field.slot.template_shape())
    }
}

impl Shape {
    pub(in crate::recipe) fn joint_variant(
        self,
        object: &JsonMap<String, Value>,
    ) -> Option<&'static str> {
        if self == Self::Record(R::KinematicJoint) {
            record(R::KinematicJoint)
                .variant(object.get("kind")?.as_str()?)
                .map(|variant| variant.name)
        } else {
            None
        }
    }

    pub(in crate::recipe) fn field(self, key: &str, variant: Option<&str>) -> Self {
        let kind = match self {
            Self::Map(shape) => return *shape,
            Self::Record(kind) => kind,
            Self::Selector => R::FaceSelector,
            Self::EdgeSelector => R::EdgeSelector,
            Self::Assertion => R::Assertion,
            Self::SocketRef => R::SocketRef,
            _ => return Self::Literal,
        };
        let descriptor = record(kind);
        let field = descriptor.field(variant, key).or_else(|| {
            // M6 resolves markers in nested tagged records by field name before
            // serde validates the variant. The facing and box payloads also used
            // a shared field lookup, including for fields serde later rejects.
            match kind {
                // Joint kinds have incompatible descriptors for the same limits key.
                R::KinematicJoint => None,
                R::SelectorBox => record(R::SelectorFacing).field(None, key),
                R::SelectorFacing => record(R::SelectorBox).field(None, key),
                _ if matches!(descriptor.discriminator, Discriminator::Internal(_)) => descriptor
                    .variants
                    .iter()
                    .find_map(|variant| variant.field(key)),
                _ => None,
            }
        });
        field.map_or(Self::Literal, |field| field.slot.template_shape())
    }

    pub(super) fn marker_scalar(self, object: &JsonMap<String, Value>) -> Option<Scalar> {
        match self {
            Self::Scalar(scalar) => Some(scalar),
            // Externally tagged enums may have scalar unit variants. Their tag objects
            // remain structural unless they contain a template directive.
            Self::Selector
            | Self::EdgeSelector
            | Self::Assertion
            | Self::Record(R::CollisionProxyKind)
                if object.keys().any(|key| key.starts_with('$')) =>
            {
                Some(Scalar::String)
            }
            _ => None,
        }
    }
}
