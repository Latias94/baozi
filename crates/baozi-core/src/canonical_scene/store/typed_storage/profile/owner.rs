use super::ProfileAuthoringSemanticError;
use crate::canonical_scene::store::production::{MetadataAuthoringOwner, ProfileOwner};
use crate::canonical_scene::store::typed_storage::indices::PrimitiveAttributeSlot;
use crate::canonical_scene::store::typed_storage::{
    GeometryStorage, PrimitiveAttributes, authoring_node_index,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::canonical_scene::store) enum CanonicalProfileOwner<A = u32> {
    Scene,
    SyntheticRoot,
    Node(u32),
    Camera(u32),
    Light(u32),
    Image(u32),
    Sampler(u32),
    Texture(u32),
    TextureBinding(u32),
    Material(u32),
    LogicalMesh(u32),
    Primitive(u32),
    Attribute { primitive: u32, local: A },
    MeshInstance(u32),
    Skin(u32),
    MorphDefinition(u32),
    MorphDelta(u32),
    AnimationClip(u32),
    AnimationChannel(u32),
}

/// Metadata can belong to an entity or a retained source object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::canonical_scene::store) enum CanonicalMetadataOwner<A = u32> {
    Entity(CanonicalProfileOwner<A>),
    SourceObject(u32),
}

pub(in crate::canonical_scene::store) type StoredMetadataOwner =
    CanonicalMetadataOwner<PrimitiveAttributeSlot>;

impl CanonicalMetadataOwner<PrimitiveAttributeSlot> {
    pub(in crate::canonical_scene::store) fn canonical(
        self,
        geometry: &GeometryStorage,
    ) -> Option<CanonicalMetadataOwner> {
        use CanonicalProfileOwner as Owner;

        let entity = match self {
            Self::Entity(owner) => owner,
            Self::SourceObject(source) => {
                return Some(CanonicalMetadataOwner::SourceObject(source));
            }
        };
        Some(CanonicalMetadataOwner::Entity(match entity {
            Owner::Scene => Owner::Scene,
            Owner::SyntheticRoot => Owner::SyntheticRoot,
            Owner::Node(index) => Owner::Node(index),
            Owner::Camera(index) => Owner::Camera(index),
            Owner::Light(index) => Owner::Light(index),
            Owner::Image(index) => Owner::Image(index),
            Owner::Sampler(index) => Owner::Sampler(index),
            Owner::Texture(index) => Owner::Texture(index),
            Owner::TextureBinding(index) => Owner::TextureBinding(index),
            Owner::Material(index) => Owner::Material(index),
            Owner::LogicalMesh(index) => Owner::LogicalMesh(index),
            Owner::Primitive(index) => Owner::Primitive(index),
            Owner::Attribute { primitive, local } => Owner::Attribute {
                primitive,
                local: geometry
                    .primitive_attributes(primitive as usize)?
                    .local_for_slot(local)?,
            },
            Owner::MeshInstance(index) => Owner::MeshInstance(index),
            Owner::Skin(index) => Owner::Skin(index),
            Owner::MorphDefinition(index) => Owner::MorphDefinition(index),
            Owner::MorphDelta(index) => Owner::MorphDelta(index),
            Owner::AnimationClip(index) => Owner::AnimationClip(index),
            Owner::AnimationChannel(index) => Owner::AnimationChannel(index),
        }))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) struct ProfileOwnerCounts {
    pub(in crate::canonical_scene::store) nodes: usize,
    pub(in crate::canonical_scene::store) cameras: usize,
    pub(in crate::canonical_scene::store) lights: usize,
    pub(in crate::canonical_scene::store) images: usize,
    pub(in crate::canonical_scene::store) samplers: usize,
    pub(in crate::canonical_scene::store) textures: usize,
    pub(in crate::canonical_scene::store) texture_bindings: usize,
    pub(in crate::canonical_scene::store) materials: usize,
    pub(in crate::canonical_scene::store) logical_meshes: usize,
    pub(in crate::canonical_scene::store) primitives: usize,
    pub(in crate::canonical_scene::store) mesh_instances: usize,
    pub(in crate::canonical_scene::store) skins: usize,
    pub(in crate::canonical_scene::store) morph_definitions: usize,
    pub(in crate::canonical_scene::store) morph_deltas: usize,
    pub(in crate::canonical_scene::store) animation_clips: usize,
    pub(in crate::canonical_scene::store) animation_channels: usize,
}

/// The actual destination owner bounds, including the authored node domain.
#[derive(Clone, Copy)]
pub(in crate::canonical_scene::store) struct ProfileOwnerCatalog<'nodes> {
    geometry: &'nodes GeometryStorage,
    counts: ProfileOwnerCounts,
}

impl std::fmt::Debug for ProfileOwnerCatalog<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ProfileOwnerCatalog")
            .field("counts", &self.counts)
            .finish_non_exhaustive()
    }
}

impl<'nodes> ProfileOwnerCatalog<'nodes> {
    pub(in crate::canonical_scene::store) const fn new(
        geometry: &'nodes GeometryStorage,
        counts: ProfileOwnerCounts,
    ) -> Self {
        Self { geometry, counts }
    }

    pub(in crate::canonical_scene::store) fn normalize(
        &self,
        owner: ProfileOwner,
    ) -> Result<CanonicalProfileOwner, ProfileAuthoringSemanticError> {
        self.normalize_entity(owner, |attributes, local| {
            ((local as usize) < attributes.len()).then_some(local)
        })
    }

    fn normalize_entity<A>(
        &self,
        owner: ProfileOwner,
        attribute_local: impl FnOnce(PrimitiveAttributes<'_>, u32) -> Option<A>,
    ) -> Result<CanonicalProfileOwner<A>, ProfileAuthoringSemanticError> {
        Ok(match owner {
            ProfileOwner::Scene => CanonicalProfileOwner::Scene,
            ProfileOwner::SyntheticRoot => CanonicalProfileOwner::SyntheticRoot,
            ProfileOwner::Node(local) => CanonicalProfileOwner::Node(
                authoring_node_index(local.index(), self.counts.nodes)
                    .ok_or(ProfileAuthoringSemanticError::OwnerOutOfRange { owner })?,
            ),
            ProfileOwner::Camera(index) if (index as usize) < self.counts.cameras => {
                CanonicalProfileOwner::Camera(index)
            }
            ProfileOwner::Light(index) if (index as usize) < self.counts.lights => {
                CanonicalProfileOwner::Light(index)
            }
            ProfileOwner::Image(index) if (index as usize) < self.counts.images => {
                CanonicalProfileOwner::Image(index)
            }
            ProfileOwner::Sampler(index) if (index as usize) < self.counts.samplers => {
                CanonicalProfileOwner::Sampler(index)
            }
            ProfileOwner::Texture(index) if (index as usize) < self.counts.textures => {
                CanonicalProfileOwner::Texture(index)
            }
            ProfileOwner::TextureBinding(index)
                if (index as usize) < self.counts.texture_bindings =>
            {
                CanonicalProfileOwner::TextureBinding(index)
            }
            ProfileOwner::Material(index) if (index as usize) < self.counts.materials => {
                CanonicalProfileOwner::Material(index)
            }
            ProfileOwner::LogicalMesh(index) if (index as usize) < self.counts.logical_meshes => {
                CanonicalProfileOwner::LogicalMesh(index)
            }
            ProfileOwner::Primitive(index) if (index as usize) < self.counts.primitives => {
                CanonicalProfileOwner::Primitive(index)
            }
            ProfileOwner::MeshInstance(index) if (index as usize) < self.counts.mesh_instances => {
                CanonicalProfileOwner::MeshInstance(index)
            }
            ProfileOwner::Skin(index) if (index as usize) < self.counts.skins => {
                CanonicalProfileOwner::Skin(index)
            }
            ProfileOwner::MorphDefinition(index)
                if (index as usize) < self.counts.morph_definitions =>
            {
                CanonicalProfileOwner::MorphDefinition(index)
            }
            ProfileOwner::MorphDelta(index) if (index as usize) < self.counts.morph_deltas => {
                CanonicalProfileOwner::MorphDelta(index)
            }
            ProfileOwner::AnimationClip(index)
                if (index as usize) < self.counts.animation_clips =>
            {
                CanonicalProfileOwner::AnimationClip(index)
            }
            ProfileOwner::AnimationChannel(index)
                if (index as usize) < self.counts.animation_channels =>
            {
                CanonicalProfileOwner::AnimationChannel(index)
            }
            ProfileOwner::Attribute { primitive, local } => CanonicalProfileOwner::Attribute {
                primitive,
                local: self
                    .geometry
                    .primitive_attributes(primitive as usize)
                    .and_then(|attributes| attribute_local(attributes, local))
                    .ok_or(ProfileAuthoringSemanticError::OwnerOutOfRange { owner })?,
            },
            _ => return Err(ProfileAuthoringSemanticError::OwnerOutOfRange { owner }),
        })
    }

    pub(in crate::canonical_scene::store) fn normalize_metadata(
        &self,
        owner: MetadataAuthoringOwner,
        source_count: u32,
        entry: usize,
    ) -> Result<StoredMetadataOwner, ProfileAuthoringSemanticError> {
        match owner {
            MetadataAuthoringOwner::Entity(owner) => self
                .normalize_entity(owner, |attributes, local| attributes.slot_for_local(local))
                .map(StoredMetadataOwner::Entity),
            MetadataAuthoringOwner::SourceObject(source) => {
                let source_index = source.index();
                if source_index >= source_count {
                    return Err(ProfileAuthoringSemanticError::MetadataSourceOutOfRange {
                        entry,
                        source_index,
                        source_count,
                    });
                }
                Ok(StoredMetadataOwner::SourceObject(source_index))
            }
        }
    }

    pub(super) fn canonical_metadata_owner(
        &self,
        owner: StoredMetadataOwner,
    ) -> Option<CanonicalMetadataOwner> {
        owner.canonical(self.geometry)
    }
}

#[cfg(test)]
mod tests;
