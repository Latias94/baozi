//! Avatar, spring bone, and node constraint data with references into a scene.
//!
//! Typed fields represent scene references and are remapped during scene composition.
//! The metadata on individual objects preserves authored members outside the typed schema.
//! Values inside that metadata are opaque to the scene, including any source-format indices
//! in unknown fields.

use crate::{ImageId, MaterialId, NodeId, ValidationError};

mod avatar;
mod constraints;
mod spring_bone;
mod validation;

pub use avatar::*;
pub use constraints::*;
pub use spring_bone::*;
pub use validation::VrmV1ProfileIssue;

/// VRM specification generation of the authored asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum VrmSpecVersion {
    /// VRM 0.x.
    V0,
    /// VRM 1.0.
    V1,
}

/// Typed VRM data belonging to a [`Scene`](crate::Scene).
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VrmData {
    /// Specification generation of the source asset.
    pub spec_version: VrmSpecVersion,
    /// Avatar profile, including humanoid bindings and expressions.
    pub avatar: Option<VrmAvatar>,
    /// Spring chains and colliders.
    pub spring_bone: Option<VrmSpringBone>,
    /// Rotation constraints bound to scene nodes.
    pub node_constraints: Vec<VrmNodeConstraintBinding>,
}

impl VrmData {
    /// Creates empty VRM data for the given specification generation.
    pub const fn new(spec_version: VrmSpecVersion) -> Self {
        Self {
            spec_version,
            avatar: None,
            spring_bone: None,
            node_constraints: Vec::new(),
        }
    }

    /// Returns whether the scene has no avatar profile, spring bone data, or node constraints.
    pub fn is_empty(&self) -> bool {
        self.avatar.is_none() && self.spring_bone.is_none() && self.node_constraints.is_empty()
    }

    /// Looks up a humanoid bone by its VRM name, such as `hips` or `leftHand`.
    pub fn human_bone(&self, name: &str) -> Option<NodeId> {
        let humanoid = self.avatar.as_ref()?.humanoid.as_ref()?;
        humanoid.human_bones.get(name).map(|bone| bone.node)
    }

    /// Enumerates all typed node references, which may contain repeated IDs.
    pub fn referenced_nodes(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.avatar
            .iter()
            .flat_map(VrmAvatar::referenced_nodes)
            .chain(
                self.spring_bone
                    .iter()
                    .flat_map(VrmSpringBone::referenced_nodes),
            )
            .chain(
                self.node_constraints
                    .iter()
                    .flat_map(VrmNodeConstraintBinding::referenced_nodes),
            )
    }

    /// Enumerates all typed material references, which may contain repeated IDs.
    pub fn referenced_materials(&self) -> impl Iterator<Item = MaterialId> + '_ {
        self.avatar.iter().flat_map(VrmAvatar::referenced_materials)
    }

    /// Enumerates all typed image references.
    pub fn referenced_images(&self) -> impl Iterator<Item = ImageId> + '_ {
        self.avatar.iter().flat_map(VrmAvatar::referenced_images)
    }

    pub(crate) fn retained_thumbnail(
        &self,
        mut keeps_node: impl FnMut(NodeId) -> bool,
    ) -> Option<ImageId> {
        let thumbnail = self.avatar.as_ref()?.meta.as_ref()?.thumbnail_image?;
        self.required_humanoid_bones()
            .iter()
            .all(|name| self.human_bone(name).is_none_or(&mut keeps_node))
            .then_some(thumbnail)
    }

    fn required_humanoid_bones(&self) -> &'static [&'static str] {
        if self.spec_version == VrmSpecVersion::V1 {
            VrmHumanoid::REQUIRED_V1_BONES
        } else {
            &[]
        }
    }

    /// Maps typed references from an old scene or source index space into a new scene.
    ///
    /// Each reference is mapped from its original ID. Pass `Some` for an arena with
    /// unchanged IDs. Return `None` for an omitted entity. Thumbnails, optional bone bindings,
    /// mesh annotations, expression binds, and colliders are removed when their references
    /// are omitted. An omitted first-person bone also clears its local offset.
    /// A constraint requires both endpoints. A spring requires every joint and
    /// its center when authored. Collider group indices and links into the collider table
    /// are compacted, and emptied groups are removed.
    /// The avatar is omitted if remapping removes an authored bone required by VRM 1.0.
    /// Avatar settings and metadata on retained objects are preserved, including expressions
    /// with no remaining bindings. Unmodeled members in metadata are copied as authored.
    ///
    /// Importers can use the reference iterators before mapping to distinguish malformed
    /// or required references from intentionally omitted entities. After mapping, validate
    /// the destination scene to check mapped IDs and their dependencies.
    ///
    /// # Errors
    ///
    /// Returns an error if the spring's collider tables have invalid links or their remap
    /// cannot be represented or allocated. These errors are reported before editing the data.
    pub fn remap_references(
        &mut self,
        mut nodes: impl FnMut(NodeId) -> Option<NodeId>,
        materials: impl FnMut(MaterialId) -> Option<MaterialId>,
        images: impl FnMut(ImageId) -> Option<ImageId>,
    ) -> Result<(), ValidationError> {
        if let Some(spring_bone) = &mut self.spring_bone {
            spring_bone.remap_nodes(&mut nodes)?;
        }
        let required_bones = self.required_humanoid_bones();
        if let Some(avatar) = &mut self.avatar
            && !avatar.remap_references(&mut nodes, materials, images, required_bones)
        {
            self.avatar = None;
        }
        self.node_constraints.retain_mut(|binding| {
            remap_id(&mut binding.node, &mut nodes)
                && remap_id(&mut binding.constraint.source, &mut nodes)
        });
        Ok(())
    }

    pub(crate) fn check_append(&self, incoming: &Self) -> Result<(), ValidationError> {
        if self.spec_version != incoming.spec_version {
            return Err(ValidationError::InvalidVrm(
                "cannot append scenes from different VRM specification generations",
            ));
        }
        if let (Some(target), Some(source)) = (&self.spring_bone, &incoming.spring_bone) {
            target.check_append(source)?;
        }
        Ok(())
    }

    pub(crate) fn append(&mut self, incoming: Self) -> Result<(), ValidationError> {
        reserve(
            &mut self.node_constraints,
            incoming.node_constraints.len(),
            "VRM node constraints",
        )?;
        match (&mut self.spring_bone, incoming.spring_bone) {
            (Some(target), Some(source)) => target.append(source)?,
            (target @ None, source) => *target = source,
            (Some(_), None) => {}
        }
        if self.avatar.is_none() {
            self.avatar = incoming.avatar;
        }
        self.node_constraints.extend(incoming.node_constraints);
        Ok(())
    }
}

fn remap_id<Id: Copy>(id: &mut Id, map: &mut impl FnMut(Id) -> Option<Id>) -> bool {
    if let Some(mapped) = map(*id) {
        *id = mapped;
        true
    } else {
        false
    }
}

fn reserve<T>(
    values: &mut Vec<T>,
    additional: usize,
    resource: &'static str,
) -> Result<(), ValidationError> {
    values
        .try_reserve_exact(additional)
        .map_err(|_| ValidationError::AllocationFailed(resource))
}
