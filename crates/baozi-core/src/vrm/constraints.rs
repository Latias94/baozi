use crate::{MetadataMap, NodeId};

/// A rotation constraint in the scene's authored coordinate space.
///
/// See the [`VRMC_node_constraint` schema](https://github.com/vrm-c/vrm-specification/blob/master/specification/VRMC_node_constraint-1.0/schema/VRMC_node_constraint.schema.json).
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VrmNodeConstraint {
    /// Scene node whose transform drives the constraint.
    pub source: NodeId,
    /// Spherical interpolation factor from the constrained node's rest rotation to the
    /// constraint result. Ranges from `0.0` to `1.0` inclusive and defaults to `1.0`.
    pub weight: f32,
    /// How the source transform affects the constrained node's rotation.
    pub kind: VrmConstraintKind,
    /// Authored members outside the typed schema, including `extras` and `extensions`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub metadata: MetadataMap,
}

/// A rotation constraint bound to a scene node.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VrmNodeConstraintBinding {
    /// Node whose rotation is constrained.
    pub node: NodeId,
    /// Rotation constraint applied to the node.
    pub constraint: VrmNodeConstraint,
    /// Authored members outside the typed schema on the node constraint extension object.
    #[cfg_attr(feature = "serde", serde(default))]
    pub metadata: MetadataMap,
    /// Authored members outside the typed schema on the extension's `constraint` object.
    #[cfg_attr(feature = "serde", serde(default))]
    pub choice_metadata: MetadataMap,
}

impl VrmNodeConstraint {
    /// Creates a rotation constraint with a driver node, interpolation weight, and operation.
    pub const fn new(source: NodeId, weight: f32, kind: VrmConstraintKind) -> Self {
        Self {
            source,
            weight,
            kind,
            metadata: MetadataMap::new(),
        }
    }
}

impl VrmNodeConstraintBinding {
    /// Binds a constraint to the node that receives its result.
    pub const fn new(node: NodeId, constraint: VrmNodeConstraint) -> Self {
        Self {
            node,
            constraint,
            metadata: MetadataMap::new(),
            choice_metadata: MetadataMap::new(),
        }
    }

    /// Enumerates the constrained node and its driver, in that order.
    pub fn referenced_nodes(&self) -> std::array::IntoIter<NodeId, 2> {
        [self.node, self.constraint.source].into_iter()
    }
}

/// Ways a VRM node's rotation can be constrained by another node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum VrmConstraintKind {
    /// Transfers the source's twist from rest around the given axis of the constrained node.
    Roll(VrmRollAxis),
    /// Points the given axis of the constrained node toward the source node's position.
    Aim(VrmAimAxis),
    /// Transfers the source's local rotation delta from rest into the constrained node's local frame.
    Rotation,
}

/// Axis in the constrained node's rest frame about which a roll constraint transfers twist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum VrmRollAxis {
    /// Local X axis.
    X,
    /// Local Y axis.
    Y,
    /// Local Z axis.
    Z,
}

/// Signed local axis of the constrained node that points toward the source in an aim constraint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum VrmAimAxis {
    /// Positive local X direction.
    PositiveX,
    /// Negative local X direction.
    NegativeX,
    /// Positive local Y direction.
    PositiveY,
    /// Negative local Y direction.
    NegativeY,
    /// Positive local Z direction.
    PositiveZ,
    /// Negative local Z direction.
    NegativeZ,
}
