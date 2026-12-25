use crate::{MetadataMap, NodeId, Scene, ValidationError, validate::check_id};

use super::{remap_id, reserve};

const COLLIDERS: &str = "VRM colliders";
const COLLIDER_GROUPS: &str = "VRM collider groups";

/// Spring chains and ordered collider tables.
///
/// See the [`VRMC_springBone` schema](https://github.com/vrm-c/vrm-specification/blob/master/specification/VRMC_springBone-1.0/schema/VRMC_springBone.schema.json).
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VrmSpringBone {
    /// Authored extension version, such as `"1.0"`.
    pub spec_version: String,
    /// Colliders addressed by [`VrmColliderGroup::colliders`].
    pub colliders: Vec<VrmCollider>,
    /// Collider groups addressed by [`VrmSpring::collider_groups`].
    pub collider_groups: Vec<VrmColliderGroup>,
    /// Spring chains to simulate for the avatar.
    pub springs: Vec<VrmSpring>,
    /// Authored members outside the typed schema, including `extras` and `extensions`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub metadata: MetadataMap,
}

/// A collision volume attached to a scene node.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VrmCollider {
    /// Scene node that supplies the collider's local coordinate frame.
    pub node: NodeId,
    /// Active collider geometry in the node's local coordinates (including extended collider shapes).
    pub shape: VrmColliderShape,
    /// Optional core `VRMC_springBone` fallback shape authored alongside a
    /// `VRMC_springBone_extended_collider` extension.
    ///
    /// Preserved across space conversion and glTF round-trips so older runtimes that do not
    /// implement `VRMC_springBone_extended_collider` keep the authored fallback.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub extended_fallback: Option<VrmColliderShape>,
    /// Optional `VRMC_springBone_extended_collider` extension-level metadata (such as `extras`).
    ///
    /// Presence of `Some(_)` also records that this collider originated from
    /// `VRMC_springBone_extended_collider` even when `inside == false`.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub extended_metadata: Option<MetadataMap>,
    /// Authored members outside the typed schema, including `extras` and `extensions`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub metadata: MetadataMap,
}

/// One collider shape, defined in the local coordinates of its node.
///
/// A valid collider has exactly one of [`Self::sphere`], [`Self::capsule`], or [`Self::plane`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VrmColliderShape {
    /// Sphere defined by its center and radius.
    pub sphere: Option<VrmSphere>,
    /// Capsule defined by its two end centers and radius.
    pub capsule: Option<VrmCapsule>,
    /// Infinite half-space plane from `VRMC_springBone_extended_collider`.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub plane: Option<VrmPlane>,
    /// Authored members outside the typed schema, including `extras` and `extensions`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub metadata: MetadataMap,
}

/// A sphere in the collider node's local coordinates.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VrmSphere {
    /// Sphere center relative to the node origin, in meters. Defaults to the origin.
    pub offset: [f32; 3],
    /// Nonnegative radius in meters. Defaults to `0.0`.
    pub radius: f32,
    /// When `true` (`VRMC_springBone_extended_collider`), keeps joints inside the sphere.
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "is_false"))]
    pub inside: bool,
    /// Authored members outside the typed schema, including `extras` and `extensions`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub metadata: MetadataMap,
}

/// A capsule in the collider node's local coordinates.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VrmCapsule {
    /// Center of the head cap relative to the node origin, in meters. Defaults to the origin.
    pub offset: [f32; 3],
    /// Nonnegative radius of the caps and cylinder, in meters. Defaults to `0.0`.
    pub radius: f32,
    /// Center of the tail cap relative to the node origin, in meters. Defaults to the origin.
    pub tail: [f32; 3],
    /// When `true` (`VRMC_springBone_extended_collider`), keeps joints inside the capsule.
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "is_false"))]
    pub inside: bool,
    /// Authored members outside the typed schema, including `extras` and `extensions`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub metadata: MetadataMap,
}

/// An infinite half-space plane in the collider node's local coordinates
/// (`VRMC_springBone_extended_collider`).
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VrmPlane {
    /// Point on the plane relative to the node origin, in meters. Defaults to the origin.
    pub offset: [f32; 3],
    /// Nonzero vector pointing into the permitted half-space. Defaults to `[0.0, 0.0, 1.0]`.
    pub normal: [f32; 3],
    /// Authored members outside the typed schema, including `extras` and `extensions`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub metadata: MetadataMap,
}

impl Default for VrmPlane {
    fn default() -> Self {
        Self {
            offset: [0.0; 3],
            normal: [0.0, 0.0, 1.0],
            metadata: MetadataMap::new(),
        }
    }
}

#[cfg(feature = "serde")]
fn is_false(value: &bool) -> bool {
    !*value
}

/// A reusable set of colliders that spring chains can reference.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VrmColliderGroup {
    /// Optional authored label for the group.
    pub name: Option<String>,
    /// Indices into [`VrmSpringBone::colliders`].
    pub colliders: Vec<u32>,
    /// Authored members outside the typed schema, including `extras` and `extensions`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub metadata: MetadataMap,
}

/// A spring chain and the collider groups it interacts with.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VrmSpring {
    /// Optional authored label for the chain.
    pub name: Option<String>,
    /// Joints in root-to-tip order. VRM requires each joint to descend from its predecessor.
    /// The final joint supplies the tail position.
    pub joints: Vec<VrmSpringJoint>,
    /// Indices into [`VrmSpringBone::collider_groups`].
    pub collider_groups: Vec<u32>,
    /// Scene node defining the coordinate frame for inertia. World space is the default.
    pub center: Option<NodeId>,
    /// Authored members outside the typed schema, including `extras` and `extensions`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub metadata: MetadataMap,
}

/// Simulation settings for a joint in a spring chain.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VrmSpringJoint {
    /// Scene node represented by this joint.
    pub node: NodeId,
    /// Nonnegative collision sphere radius in meters. Defaults to `0.0`.
    pub hit_radius: f32,
    /// Nonnegative strength pulling the segment toward its rest pose. Defaults to `1.0`.
    pub stiffness: f32,
    /// Nonnegative gravity strength along [`Self::gravity_dir`]. Defaults to `0.0`.
    pub gravity_power: f32,
    /// Gravity direction evaluated in world space. Defaults to `[0.0, -1.0, 0.0]`.
    pub gravity_dir: [f32; 3],
    /// Fraction of inertia removed per update in `0.0..=1.0`. Defaults to `0.5`.
    pub drag_force: f32,
    /// Authored members outside the typed schema, including `extras` and `extensions`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub metadata: MetadataMap,
}

impl VrmSpringBone {
    /// Creates empty spring bone data with the authored extension version.
    pub fn new(spec_version: impl Into<String>) -> Self {
        Self {
            spec_version: spec_version.into(),
            colliders: Vec::new(),
            collider_groups: Vec::new(),
            springs: Vec::new(),
            metadata: MetadataMap::new(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.colliders.is_empty()
            && self.collider_groups.is_empty()
            && self.springs.is_empty()
            && self.metadata.is_empty()
    }

    /// Enumerates collider, center, and joint nodes, which may contain repeated IDs.
    pub fn referenced_nodes(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.colliders
            .iter()
            .map(|collider| collider.node)
            .chain(self.springs.iter().flat_map(|spring| {
                spring
                    .center
                    .into_iter()
                    .chain(spring.joints.iter().map(|joint| joint.node))
            }))
    }

    pub(super) fn validate_links(&self) -> Result<(), ValidationError> {
        check_table_size(COLLIDERS, self.colliders.len(), 0)?;
        check_table_size(COLLIDER_GROUPS, self.collider_groups.len(), 0)?;
        for group in &self.collider_groups {
            if group.colliders.is_empty() {
                return Err(ValidationError::InvalidVrm("empty collider group"));
            }
            for &index in &group.colliders {
                check_id("VRM collider", index, self.colliders.len())?;
            }
        }
        for spring in &self.springs {
            if spring.joints.is_empty() {
                return Err(ValidationError::InvalidVrm("spring chain has no joints"));
            }
            for &index in &spring.collider_groups {
                check_id("VRM collider group", index, self.collider_groups.len())?;
            }
        }
        Ok(())
    }

    pub(super) fn remap_nodes(
        &mut self,
        mut nodes: impl FnMut(NodeId) -> Option<NodeId>,
    ) -> Result<(), ValidationError> {
        self.validate_links()?;
        let mut collider_map = Vec::new();
        let mut group_map = Vec::new();
        reserve(&mut collider_map, self.colliders.len(), COLLIDERS)?;
        reserve(&mut group_map, self.collider_groups.len(), COLLIDER_GROUPS)?;
        compact(&mut self.colliders, &mut collider_map, |collider| {
            remap_id(&mut collider.node, &mut nodes)
        });
        compact(&mut self.collider_groups, &mut group_map, |group| {
            remap_indices(&mut group.colliders, &collider_map);
            !group.colliders.is_empty()
        });
        self.springs.retain_mut(|spring| {
            if !spring
                .joints
                .iter_mut()
                .all(|joint| remap_id(&mut joint.node, &mut nodes))
            {
                return false;
            }
            if let Some(center) = &mut spring.center
                && !remap_id(center, &mut nodes)
            {
                return false;
            }
            remap_indices(&mut spring.collider_groups, &group_map);
            true
        });
        Ok(())
    }

    pub(super) fn check_append(&self, incoming: &Self) -> Result<(), ValidationError> {
        if self.spec_version != incoming.spec_version {
            return Err(ValidationError::InvalidVrm(
                "cannot append different spring bone extension versions",
            ));
        }
        check_table_size(COLLIDERS, self.colliders.len(), incoming.colliders.len())?;
        check_table_size(
            COLLIDER_GROUPS,
            self.collider_groups.len(),
            incoming.collider_groups.len(),
        )
    }

    pub(super) fn append(&mut self, mut incoming: Self) -> Result<(), ValidationError> {
        let collider_offset = self.colliders.len();
        let group_offset = self.collider_groups.len();
        for group in &mut incoming.collider_groups {
            offset_indices(&mut group.colliders, collider_offset, COLLIDERS)?;
        }
        for spring in &mut incoming.springs {
            offset_indices(&mut spring.collider_groups, group_offset, COLLIDER_GROUPS)?;
        }
        reserve(&mut self.colliders, incoming.colliders.len(), COLLIDERS)?;
        reserve(
            &mut self.collider_groups,
            incoming.collider_groups.len(),
            COLLIDER_GROUPS,
        )?;
        reserve(&mut self.springs, incoming.springs.len(), "VRM springs")?;
        self.colliders.extend(incoming.colliders);
        self.collider_groups.extend(incoming.collider_groups);
        self.springs.extend(incoming.springs);
        for (key, value) in incoming.metadata {
            self.metadata.entry(key).or_insert(value);
        }
        Ok(())
    }
}

impl VrmCollider {
    /// Attaches a collider shape to a scene node.
    pub const fn new(node: NodeId, shape: VrmColliderShape) -> Self {
        Self {
            node,
            shape,
            extended_fallback: None,
            extended_metadata: None,
            metadata: MetadataMap::new(),
        }
    }

    /// Returns whether this collider uses or originated from `VRMC_springBone_extended_collider`.
    pub const fn uses_extended_collider(&self) -> bool {
        self.shape.is_extended()
            || self.extended_fallback.is_some()
            || self.extended_metadata.is_some()
    }
}

impl VrmColliderShape {
    /// Creates a shape from its authored sphere or capsule. Supply exactly one.
    pub const fn new(sphere: Option<VrmSphere>, capsule: Option<VrmCapsule>) -> Self {
        Self {
            sphere,
            capsule,
            plane: None,
            metadata: MetadataMap::new(),
        }
    }

    /// Creates a half-space plane collider shape (`VRMC_springBone_extended_collider`).
    pub const fn from_plane(plane: VrmPlane) -> Self {
        Self {
            sphere: None,
            capsule: None,
            plane: Some(plane),
            metadata: MetadataMap::new(),
        }
    }

    /// Returns whether this collider uses `VRMC_springBone_extended_collider` features
    /// (an inside sphere/capsule or a plane).
    pub const fn is_extended(&self) -> bool {
        if self.plane.is_some() {
            return true;
        }
        if let Some(sphere) = &self.sphere
            && sphere.inside
        {
            return true;
        }
        if let Some(capsule) = &self.capsule
            && capsule.inside
        {
            return true;
        }
        false
    }
}

impl VrmSphere {
    /// Creates an exterior sphere with its local center and radius.
    pub const fn new(offset: [f32; 3], radius: f32) -> Self {
        Self {
            offset,
            radius,
            inside: false,
            metadata: MetadataMap::new(),
        }
    }

    /// Configures whether the sphere constrains joints inside (`true`) or outside (`false`).
    #[must_use]
    pub const fn with_inside(mut self, inside: bool) -> Self {
        self.inside = inside;
        self
    }
}

impl VrmCapsule {
    /// Creates an exterior capsule with its local head center, radius, and local tail center.
    pub const fn new(offset: [f32; 3], radius: f32, tail: [f32; 3]) -> Self {
        Self {
            offset,
            radius,
            tail,
            inside: false,
            metadata: MetadataMap::new(),
        }
    }

    /// Configures whether the capsule constrains joints inside (`true`) or outside (`false`).
    #[must_use]
    pub const fn with_inside(mut self, inside: bool) -> Self {
        self.inside = inside;
        self
    }
}

impl VrmPlane {
    /// Creates a half-space plane from a local point and a nonzero normal into the allowed side.
    pub const fn new(offset: [f32; 3], normal: [f32; 3]) -> Self {
        Self {
            offset,
            normal,
            metadata: MetadataMap::new(),
        }
    }
}

impl VrmColliderGroup {
    /// Creates a collider group referencing the spring bone collider table.
    pub fn new(colliders: Vec<u32>) -> Self {
        Self {
            name: None,
            colliders,
            metadata: MetadataMap::new(),
        }
    }
}

impl VrmSpring {
    /// Creates a chain with the given joints in root-to-tip order.
    pub fn new(joints: Vec<VrmSpringJoint>) -> Self {
        Self {
            name: None,
            joints,
            collider_groups: Vec::new(),
            center: None,
            metadata: MetadataMap::new(),
        }
    }

    pub(super) fn has_ordered_joints(&self, scene: &Scene) -> bool {
        // Scene hierarchy and joint IDs have already been validated.
        self.joints.windows(2).all(|pair| {
            std::iter::successors(scene[pair[1].node].parent, |&node| scene[node].parent)
                .any(|ancestor| ancestor == pair[0].node)
        })
    }
}

impl VrmSpringJoint {
    /// Creates a joint with the VRM 1.0 simulation defaults.
    pub const fn new(node: NodeId) -> Self {
        Self {
            node,
            hit_radius: 0.0,
            stiffness: 1.0,
            gravity_power: 0.0,
            gravity_dir: [0.0, -1.0, 0.0],
            drag_force: 0.5,
            metadata: MetadataMap::new(),
        }
    }
}

fn check_table_size(
    arena: &'static str,
    first: usize,
    additional: usize,
) -> Result<(), ValidationError> {
    let end = first
        .checked_add(additional)
        .ok_or(ValidationError::ArenaIdOverflow(arena))?;
    u32::try_from(end.saturating_sub(1)).map_err(|_| ValidationError::ArenaIdOverflow(arena))?;
    Ok(())
}

fn offset_indices(
    indices: &mut [u32],
    offset: usize,
    arena: &'static str,
) -> Result<(), ValidationError> {
    for index in indices {
        *index = offset
            .checked_add(*index as usize)
            .and_then(|index| u32::try_from(index).ok())
            .ok_or(ValidationError::ArenaIdOverflow(arena))?;
    }
    Ok(())
}

fn compact<T>(
    values: &mut Vec<T>,
    map: &mut Vec<Option<u32>>,
    mut retain: impl FnMut(&mut T) -> bool,
) {
    let mut new_index = 0;
    values.retain_mut(|value| {
        let keep = retain(value);
        map.push(keep.then_some(new_index as u32));
        new_index += usize::from(keep);
        keep
    });
}

fn remap_indices(indices: &mut Vec<u32>, map: &[Option<u32>]) {
    indices.retain_mut(|index| remap_id(index, &mut |old| map[old as usize]));
}
