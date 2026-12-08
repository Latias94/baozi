use crate::{CameraId, LightId, MaterialVariantId, NodeId, TopologyKind};

/// A structural or numeric error in scene data or an operation on it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ValidationError {
    /// A typed reference points outside its arena.
    #[error("invalid {arena} ID {id}")]
    InvalidId {
        /// Name of the referenced arena or entity kind.
        arena: &'static str,
        /// Invalid zero-based index.
        id: u32,
    },
    /// The hierarchy contains a cycle. The ID identifies a node unreachable from any root.
    #[error("node hierarchy contains a cycle at {0:?}")]
    CycleDetected(NodeId),
    /// The node has a missing, repeated, or inconsistent root or parent link.
    #[error("inconsistent parent, child, or root link for {0:?}")]
    InvalidHierarchy(NodeId),
    /// The node's authored local transform fails [`AuthoredTransform::is_valid`](crate::AuthoredTransform::is_valid).
    #[error("invalid local transform for {0:?}")]
    InvalidTransform(NodeId),
    /// A site must have a name and cannot own geometry, a rigid body, or a joint.
    #[error("site at {0:?} must be a named massless reference frame")]
    InvalidSite(NodeId),
    /// The node's rigid-body mass properties are invalid.
    #[error("invalid rigid-body mass properties for {0:?}")]
    InvalidRigidBody(NodeId),
    /// The rigid body's local or world transform is not a proper, uniformly scaled frame.
    #[error("rigid body at {0:?} requires proper, uniformly scaled local and world transforms")]
    InvalidRigidBodyTransform(NodeId),
    /// The joint has invalid parameters or its owning node has no parent.
    #[error("invalid kinematic joint or missing parent link for {0:?}")]
    InvalidJoint(NodeId),
    /// Multiple nodes carry a kinematic joint with this name.
    #[error("duplicate kinematic joint name {0:?}")]
    DuplicateJointName(Box<str>),
    /// A mimic joint refers to a missing leader or participates in a dependency cycle.
    #[error("invalid mimic dependency for joint {0:?}: {1}")]
    InvalidJointMimic(NodeId, &'static str),
    /// A collision filter names the same node on both ends.
    #[error("collision filter pair repeats node {0:?}")]
    SelfCollisionFilter(NodeId),
    /// The mesh instance is unlinked, linked more than once, or linked by the wrong node.
    /// The payload is the instance's arena index.
    #[error("mesh instance {0} must belong to exactly one node")]
    InvalidInstance(usize),
    /// A repeated placement has an invalid local transform.
    #[error("invalid local transform at placement {transform} of mesh instance {instance}")]
    InvalidInstanceTransform {
        /// Arena index of the mesh instance.
        instance: usize,
        /// Index within the instance's placement transforms.
        transform: usize,
    },
    /// A node lists the same camera attachment more than once.
    #[error("node {node:?} attaches camera {camera:?} more than once")]
    DuplicateCameraAttachment {
        /// Node with the repeated attachment.
        node: NodeId,
        /// Repeated camera ID.
        camera: CameraId,
    },
    /// A node lists the same light attachment more than once.
    #[error("node {node:?} attaches light {light:?} more than once")]
    DuplicateLightAttachment {
        /// Node with the repeated attachment.
        node: NodeId,
        /// Repeated light ID.
        light: LightId,
    },
    /// A primitive's corner count or polygon face sizes are incompatible with its topology.
    #[error("invalid corner or polygon counts for {topology:?} with {corners} corners")]
    TopologyMismatch {
        /// Topology used to interpret the corner stream.
        topology: TopologyKind,
        /// Actual number of entries in the explicit or implicit corner stream.
        corners: usize,
    },
    /// An attribute payload has the wrong element or scalar count.
    #[error(transparent)]
    AttributeLengthMismatch(Box<AttributeLengthError>),
    /// A custom attribute has an empty name.
    #[error("custom attribute name must not be empty")]
    EmptyCustomAttributeName,
    /// A custom attribute specifies zero scalars per element.
    #[error("custom attribute lane count must be greater than zero")]
    ZeroCustomAttributeLanes,
    /// A signed tangent basis requires a handedness sign of `-1` or `1` in the fourth component.
    #[error("tangent handedness must be -1 or 1")]
    InvalidTangentSign,
    /// A checked numeric value is NaN or infinite. The payload names the context.
    #[error("non-finite value in {0}")]
    NonFiniteValue(&'static str),
    /// VRM data violates a structural, numeric, or composition requirement.
    #[error("invalid VRM data: {0}")]
    InvalidVrm(&'static str),
    /// The given node has more than one VRM constraint binding.
    #[error("multiple VRM constraints target node {0}")]
    DuplicateVrmConstraint(NodeId),
    /// Resolving the VRM constraints encounters a dependency cycle at the given node.
    #[error("VRM constraint dependency cycle at node {0}")]
    VrmConstraintDependencyCycle(NodeId),
    /// A corner references a vertex outside the primitive's position stream.
    #[error("vertex index {index} exceeds vertex count {vertices}")]
    InvalidIndex {
        /// Invalid zero-based vertex index.
        index: u32,
        /// Number of positions in the primitive.
        vertices: usize,
    },
    /// A morph weight or delta layout is inconsistent with the mesh's targets or attributes.
    #[error("inconsistent morph targets or deltas")]
    InvalidMorph,
    /// Vertex influence rows have an invalid layout, weight, or joint palette index.
    #[error("invalid vertex influence rows or joint palette indices")]
    InvalidInfluences,
    /// A skin has invalid joints or inverse bind matrices. The payload is its arena index.
    #[error("invalid skin {0}")]
    InvalidSkin(usize),
    /// Palette computation requires one inverse bind matrix per joint.
    #[error("the skin must supply one inverse bind matrix per joint")]
    InvalidSkinPalette,
    /// A clip has an invalid duration or channel. The payload is its arena index.
    #[error("invalid animation {0}")]
    InvalidAnimation(usize),
    /// Material factors or binding parameters are invalid. The payload is the material's arena index.
    #[error("invalid material {0}")]
    InvalidMaterial(usize),
    /// A primitive assigns multiple overrides for the same material variant ID.
    #[error("primitive maps material variant {0:?} more than once")]
    DuplicateMaterialVariantMapping(MaterialVariantId),
    /// An image has invalid payload dimensions or missing data. The payload is its arena index.
    #[error("invalid image {0}")]
    InvalidImage(usize),
    /// Camera projection, axes, or optical dimensions are invalid. The payload is its arena index.
    #[error("invalid camera {0}")]
    InvalidCamera(usize),
    /// Light emission, shape, axes, or attenuation is invalid. The payload is its arena index.
    #[error("invalid light {0}")]
    InvalidLight(usize),
    /// The declared length scale is invalid, or the up and front axes are on the same axis.
    #[error("invalid scene space")]
    InvalidSpace,
    /// A primitive supplies invalid extrema or bounds for an empty position stream.
    #[error("invalid primitive bounds")]
    InvalidBounds,
    /// Appending the scenes would mix different coordinate, unit, or rendering conventions.
    #[error("cannot append scenes with different space conventions")]
    IncompatibleSceneSpace,
    /// The resulting arena cannot be indexed by its scene ID type. The payload names the arena.
    #[error("{0} arena exceeds the range of scene IDs")]
    ArenaIdOverflow(&'static str),
    /// Allocation for the named resource failed during validation or composition.
    #[error("could not allocate storage for {0}")]
    AllocationFailed(&'static str),
    /// The named reference kind cannot be safely remapped during scene composition.
    #[error("cannot remap {0}")]
    UnsupportedSceneReference(&'static str),
    /// Both scenes supply unequal values for the named scene metadata key.
    #[error("conflicting scene metadata for key {0:?}")]
    ConflictingSceneMetadata(Box<str>),
    /// Scene validation observed a cancellation request.
    #[error("scene validation cancelled")]
    Cancelled,
}

/// An attribute stream with an unexpected element or scalar count.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{attribute} has {actual} values, expected {expected}")]
#[non_exhaustive]
pub struct AttributeLengthError {
    /// Name of the attribute or stream being checked.
    pub attribute: &'static str,
    /// Required count for the declared domain and layout.
    pub expected: usize,
    /// Count supplied by the payload.
    pub actual: usize,
}

impl AttributeLengthError {
    /// Describes the expected and actual element counts of the named attribute.
    pub const fn new(attribute: &'static str, expected: usize, actual: usize) -> Self {
        Self {
            attribute,
            expected,
            actual,
        }
    }
}

const _: () = assert!(std::mem::size_of::<ValidationError>() <= 24);
