use super::ProfileAuthoringSemanticError;
use crate::canonical_scene::store::production::{MetadataAuthoringOwner, ProfileOwner};
use crate::canonical_scene::store::typed_storage::{GeometryStorage, authoring_node_index};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::canonical_scene::store) enum CanonicalProfileOwner {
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
    Attribute { primitive: u32, local: u32 },
    MeshInstance(u32),
    Skin(u32),
    MorphDefinition(u32),
    MorphDelta(u32),
    AnimationClip(u32),
    AnimationChannel(u32),
}

/// Metadata can belong to an entity or a retained source object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::canonical_scene::store) enum CanonicalMetadataOwner {
    Entity(CanonicalProfileOwner),
    SourceObject(u32),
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

/// Actual destination owners and their node domain, with row zero reserved for the synthetic root.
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
            ProfileOwner::Attribute { primitive, local }
                if self
                    .geometry
                    .primitive_attributes(primitive as usize)
                    .is_some_and(|attributes| (local as usize) < attributes.len()) =>
            {
                CanonicalProfileOwner::Attribute { primitive, local }
            }
            _ => return Err(ProfileAuthoringSemanticError::OwnerOutOfRange { owner }),
        })
    }

    pub(in crate::canonical_scene::store) fn normalize_metadata(
        &self,
        owner: MetadataAuthoringOwner,
        source_count: u32,
        entry: usize,
    ) -> Result<CanonicalMetadataOwner, ProfileAuthoringSemanticError> {
        match owner {
            MetadataAuthoringOwner::Entity(owner) => {
                self.normalize(owner).map(CanonicalMetadataOwner::Entity)
            }
            MetadataAuthoringOwner::SourceObject(source) => {
                let source_index = source.index();
                if source_index >= source_count {
                    return Err(ProfileAuthoringSemanticError::MetadataSourceOutOfRange {
                        entry,
                        source_index,
                        source_count,
                    });
                }
                Ok(CanonicalMetadataOwner::SourceObject(source_index))
            }
        }
    }
}

#[cfg(test)]
mod tests;
