use super::ProfileAuthoringSemanticError;
pub(in crate::canonical_scene::store) use super::error::ProfileOwnerCatalogError;
use crate::canonical_scene::store::production::{MetadataAuthoringOwner, ProfileOwner};
use crate::canonical_scene::store::typed_storage::GeometryStorage;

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
    pub(in crate::canonical_scene::store) nodes: u32,
    pub(in crate::canonical_scene::store) cameras: u32,
    pub(in crate::canonical_scene::store) lights: u32,
    pub(in crate::canonical_scene::store) images: u32,
    pub(in crate::canonical_scene::store) samplers: u32,
    pub(in crate::canonical_scene::store) textures: u32,
    pub(in crate::canonical_scene::store) texture_bindings: u32,
    pub(in crate::canonical_scene::store) materials: u32,
    pub(in crate::canonical_scene::store) logical_meshes: u32,
    pub(in crate::canonical_scene::store) primitives: u32,
    pub(in crate::canonical_scene::store) mesh_instances: u32,
    pub(in crate::canonical_scene::store) skins: u32,
    pub(in crate::canonical_scene::store) morph_definitions: u32,
    pub(in crate::canonical_scene::store) morph_deltas: u32,
    pub(in crate::canonical_scene::store) animation_clips: u32,
    pub(in crate::canonical_scene::store) animation_channels: u32,
}

/// Actual destination domains, used only to validate supplied owner addresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) struct ProfileOwnerLayout {
    counts: ProfileOwnerCounts,
}

impl ProfileOwnerLayout {
    pub(in crate::canonical_scene::store) fn try_new(
        counts: ProfileOwnerCounts,
    ) -> Result<Self, ProfileOwnerCatalogError> {
        Ok(Self { counts })
    }

    pub(in crate::canonical_scene::store) fn contains(
        self,
        owner: CanonicalProfileOwner,
        contains_attribute: impl FnOnce(u32, u32) -> bool,
    ) -> bool {
        match owner {
            CanonicalProfileOwner::Scene | CanonicalProfileOwner::SyntheticRoot => true,
            CanonicalProfileOwner::Node(index) => index != 0 && index <= self.counts.nodes,
            CanonicalProfileOwner::Camera(index) => index < self.counts.cameras,
            CanonicalProfileOwner::Light(index) => index < self.counts.lights,
            CanonicalProfileOwner::Image(index) => index < self.counts.images,
            CanonicalProfileOwner::Sampler(index) => index < self.counts.samplers,
            CanonicalProfileOwner::Texture(index) => index < self.counts.textures,
            CanonicalProfileOwner::TextureBinding(index) => index < self.counts.texture_bindings,
            CanonicalProfileOwner::Material(index) => index < self.counts.materials,
            CanonicalProfileOwner::LogicalMesh(index) => index < self.counts.logical_meshes,
            CanonicalProfileOwner::Primitive(index) => index < self.counts.primitives,
            CanonicalProfileOwner::Attribute { primitive, local } => {
                primitive < self.counts.primitives && contains_attribute(primitive, local)
            }
            CanonicalProfileOwner::MeshInstance(index) => index < self.counts.mesh_instances,
            CanonicalProfileOwner::Skin(index) => index < self.counts.skins,
            CanonicalProfileOwner::MorphDefinition(index) => index < self.counts.morph_definitions,
            CanonicalProfileOwner::MorphDelta(index) => index < self.counts.morph_deltas,
            CanonicalProfileOwner::AnimationClip(index) => index < self.counts.animation_clips,
            CanonicalProfileOwner::AnimationChannel(index) => {
                index < self.counts.animation_channels
            }
        }
    }
}

/// The existing source-local to canonical node mapping and destination domains.
#[derive(Clone, Copy)]
pub(in crate::canonical_scene::store) struct ProfileOwnerCatalog<'nodes> {
    canonical_index_by_local: &'nodes [u32],
    geometry: &'nodes GeometryStorage,
    layout: ProfileOwnerLayout,
}

impl std::fmt::Debug for ProfileOwnerCatalog<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ProfileOwnerCatalog")
            .field("canonical_index_by_local", &self.canonical_index_by_local)
            .field("layout", &self.layout)
            .finish_non_exhaustive()
    }
}

impl<'nodes> ProfileOwnerCatalog<'nodes> {
    pub(in crate::canonical_scene::store) const fn new(
        canonical_index_by_local: &'nodes [u32],
        geometry: &'nodes GeometryStorage,
        layout: ProfileOwnerLayout,
    ) -> Self {
        Self {
            canonical_index_by_local,
            geometry,
            layout,
        }
    }

    pub(in crate::canonical_scene::store) fn normalize(
        self,
        owner: ProfileOwner,
    ) -> Result<CanonicalProfileOwner, ProfileAuthoringSemanticError> {
        let canonical = match owner {
            ProfileOwner::Scene => CanonicalProfileOwner::Scene,
            ProfileOwner::SyntheticRoot => CanonicalProfileOwner::SyntheticRoot,
            ProfileOwner::Node(local) => CanonicalProfileOwner::Node(
                *self
                    .canonical_index_by_local
                    .get(local.index() as usize)
                    .ok_or(ProfileAuthoringSemanticError::OwnerOutOfRange { owner })?,
            ),
            ProfileOwner::Camera(index) => CanonicalProfileOwner::Camera(index),
            ProfileOwner::Light(index) => CanonicalProfileOwner::Light(index),
            ProfileOwner::Image(index) => CanonicalProfileOwner::Image(index),
            ProfileOwner::Sampler(index) => CanonicalProfileOwner::Sampler(index),
            ProfileOwner::Texture(index) => CanonicalProfileOwner::Texture(index),
            ProfileOwner::TextureBinding(index) => CanonicalProfileOwner::TextureBinding(index),
            ProfileOwner::Material(index) => CanonicalProfileOwner::Material(index),
            ProfileOwner::LogicalMesh(index) => CanonicalProfileOwner::LogicalMesh(index),
            ProfileOwner::Primitive(index) => CanonicalProfileOwner::Primitive(index),
            ProfileOwner::Attribute { primitive, local } => {
                CanonicalProfileOwner::Attribute { primitive, local }
            }
            ProfileOwner::MeshInstance(index) => CanonicalProfileOwner::MeshInstance(index),
            ProfileOwner::Skin(index) => CanonicalProfileOwner::Skin(index),
            ProfileOwner::MorphDefinition(index) => CanonicalProfileOwner::MorphDefinition(index),
            ProfileOwner::MorphDelta(index) => CanonicalProfileOwner::MorphDelta(index),
            ProfileOwner::AnimationClip(index) => CanonicalProfileOwner::AnimationClip(index),
            ProfileOwner::AnimationChannel(index) => CanonicalProfileOwner::AnimationChannel(index),
        };
        if !self.layout.contains(canonical, |primitive, local| {
            self.geometry
                .primitive_attributes(primitive as usize)
                .is_some_and(|attributes| attributes.get(local as usize).is_some())
        }) {
            return Err(ProfileAuthoringSemanticError::OwnerOutOfRange { owner });
        }
        Ok(canonical)
    }

    pub(in crate::canonical_scene::store) fn normalize_metadata(
        self,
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
