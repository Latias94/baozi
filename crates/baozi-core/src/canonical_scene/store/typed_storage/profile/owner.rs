//! Dense canonical owner ordinals and the actual source-local node mapping.

use super::ProfileAuthoringSemanticError;
pub(in crate::canonical_scene::store) use super::error::ProfileOwnerCatalogError;
use crate::canonical_scene::store::production::{MetadataAuthoringOwner, ProfileOwner};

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
    Attribute(u32),
    MeshInstance(u32),
    Skin(u32),
    MorphDefinition(u32),
    MorphDelta(u32),
    AnimationClip(u32),
    AnimationChannel(u32),
}

/// Metadata ownership is independent of the entity provenance coverage directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::canonical_scene::store) enum CanonicalMetadataOwner {
    Entity(CanonicalProfileOwner),
    SourceObject(u32),
}

#[derive(Debug, Clone, Copy)]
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
    pub(in crate::canonical_scene::store) attributes: u32,
    pub(in crate::canonical_scene::store) mesh_instances: u32,
    pub(in crate::canonical_scene::store) skins: u32,
    pub(in crate::canonical_scene::store) morph_definitions: u32,
    pub(in crate::canonical_scene::store) morph_deltas: u32,
    pub(in crate::canonical_scene::store) animation_clips: u32,
    pub(in crate::canonical_scene::store) animation_channels: u32,
}

#[derive(Debug, Clone, Copy)]
struct ProfileOwnerOffsets {
    node: u64,
    camera: u64,
    light: u64,
    image: u64,
    sampler: u64,
    texture: u64,
    texture_binding: u64,
    material: u64,
    logical_mesh: u64,
    primitive: u64,
    attribute: u64,
    mesh_instance: u64,
    skin: u64,
    morph_definition: u64,
    morph_delta: u64,
    animation_clip: u64,
    animation_channel: u64,
    total: u64,
}

impl ProfileOwnerOffsets {
    fn new(counts: ProfileOwnerCounts) -> Result<Self, ProfileOwnerCatalogError> {
        let node = 2_u64;
        let camera = catalog_add(node, counts.nodes)?;
        let light = catalog_add(camera, counts.cameras)?;
        let image = catalog_add(light, counts.lights)?;
        let sampler = catalog_add(image, counts.images)?;
        let texture = catalog_add(sampler, counts.samplers)?;
        let texture_binding = catalog_add(texture, counts.textures)?;
        let material = catalog_add(texture_binding, counts.texture_bindings)?;
        let logical_mesh = catalog_add(material, counts.materials)?;
        let primitive = catalog_add(logical_mesh, counts.logical_meshes)?;
        let attribute = catalog_add(primitive, counts.primitives)?;
        let mesh_instance = catalog_add(attribute, counts.attributes)?;
        let skin = catalog_add(mesh_instance, counts.mesh_instances)?;
        let morph_definition = catalog_add(skin, counts.skins)?;
        let morph_delta = catalog_add(morph_definition, counts.morph_definitions)?;
        let animation_clip = catalog_add(morph_delta, counts.morph_deltas)?;
        let animation_channel = catalog_add(animation_clip, counts.animation_clips)?;
        let total = catalog_add(animation_channel, counts.animation_channels)?;
        Ok(Self {
            node,
            camera,
            light,
            image,
            sampler,
            texture,
            texture_binding,
            material,
            logical_mesh,
            primitive,
            attribute,
            mesh_instance,
            skin,
            morph_definition,
            morph_delta,
            animation_clip,
            animation_channel,
            total,
        })
    }
}

fn catalog_add(offset: u64, count: u32) -> Result<u64, ProfileOwnerCatalogError> {
    offset
        .checked_add(u64::from(count))
        .ok_or(ProfileOwnerCatalogError::AccountingOverflow)
}

/// Complete canonical owner layout, independent of authoring-local node coordinates.
#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) struct ProfileOwnerLayout {
    counts: ProfileOwnerCounts,
    offsets: ProfileOwnerOffsets,
}

impl ProfileOwnerLayout {
    pub(in crate::canonical_scene::store) fn try_new(
        counts: ProfileOwnerCounts,
    ) -> Result<Self, ProfileOwnerCatalogError> {
        Ok(Self {
            counts,
            offsets: ProfileOwnerOffsets::new(counts)?,
        })
    }

    pub(in crate::canonical_scene::store) const fn owner_count(self) -> u64 {
        self.offsets.total
    }

    pub(in crate::canonical_scene::store) fn owner_at(
        self,
        ordinal: u64,
    ) -> Option<CanonicalProfileOwner> {
        let owner = match ordinal {
            0 => CanonicalProfileOwner::Scene,
            1 => CanonicalProfileOwner::SyntheticRoot,
            value if value < self.offsets.camera => {
                CanonicalProfileOwner::Node(owner_index(value, self.offsets.node)?.checked_add(1)?)
            }
            value if value < self.offsets.light => {
                CanonicalProfileOwner::Camera(owner_index(value, self.offsets.camera)?)
            }
            value if value < self.offsets.image => {
                CanonicalProfileOwner::Light(owner_index(value, self.offsets.light)?)
            }
            value if value < self.offsets.sampler => {
                CanonicalProfileOwner::Image(owner_index(value, self.offsets.image)?)
            }
            value if value < self.offsets.texture => {
                CanonicalProfileOwner::Sampler(owner_index(value, self.offsets.sampler)?)
            }
            value if value < self.offsets.texture_binding => {
                CanonicalProfileOwner::Texture(owner_index(value, self.offsets.texture)?)
            }
            value if value < self.offsets.material => CanonicalProfileOwner::TextureBinding(
                owner_index(value, self.offsets.texture_binding)?,
            ),
            value if value < self.offsets.logical_mesh => {
                CanonicalProfileOwner::Material(owner_index(value, self.offsets.material)?)
            }
            value if value < self.offsets.primitive => {
                CanonicalProfileOwner::LogicalMesh(owner_index(value, self.offsets.logical_mesh)?)
            }
            value if value < self.offsets.attribute => {
                CanonicalProfileOwner::Primitive(owner_index(value, self.offsets.primitive)?)
            }
            value if value < self.offsets.mesh_instance => {
                CanonicalProfileOwner::Attribute(owner_index(value, self.offsets.attribute)?)
            }
            value if value < self.offsets.skin => {
                CanonicalProfileOwner::MeshInstance(owner_index(value, self.offsets.mesh_instance)?)
            }
            value if value < self.offsets.morph_definition => {
                CanonicalProfileOwner::Skin(owner_index(value, self.offsets.skin)?)
            }
            value if value < self.offsets.morph_delta => CanonicalProfileOwner::MorphDefinition(
                owner_index(value, self.offsets.morph_definition)?,
            ),
            value if value < self.offsets.animation_clip => {
                CanonicalProfileOwner::MorphDelta(owner_index(value, self.offsets.morph_delta)?)
            }
            value if value < self.offsets.animation_channel => {
                CanonicalProfileOwner::AnimationClip(owner_index(
                    value,
                    self.offsets.animation_clip,
                )?)
            }
            value if value < self.offsets.total => CanonicalProfileOwner::AnimationChannel(
                owner_index(value, self.offsets.animation_channel)?,
            ),
            _ => return None,
        };
        Some(owner)
    }

    pub(in crate::canonical_scene::store) fn contains(self, owner: CanonicalProfileOwner) -> bool {
        self.ordinal(owner).is_some()
    }

    pub(in crate::canonical_scene::store) fn ordinal(
        self,
        owner: CanonicalProfileOwner,
    ) -> Option<u64> {
        let (index, count, offset) = match owner {
            CanonicalProfileOwner::Scene => return Some(0),
            CanonicalProfileOwner::SyntheticRoot => return Some(1),
            CanonicalProfileOwner::Node(index) => {
                (index.checked_sub(1)?, self.counts.nodes, self.offsets.node)
            }
            CanonicalProfileOwner::Camera(index) => {
                (index, self.counts.cameras, self.offsets.camera)
            }
            CanonicalProfileOwner::Light(index) => (index, self.counts.lights, self.offsets.light),
            CanonicalProfileOwner::Image(index) => (index, self.counts.images, self.offsets.image),
            CanonicalProfileOwner::Sampler(index) => {
                (index, self.counts.samplers, self.offsets.sampler)
            }
            CanonicalProfileOwner::Texture(index) => {
                (index, self.counts.textures, self.offsets.texture)
            }
            CanonicalProfileOwner::TextureBinding(index) => (
                index,
                self.counts.texture_bindings,
                self.offsets.texture_binding,
            ),
            CanonicalProfileOwner::Material(index) => {
                (index, self.counts.materials, self.offsets.material)
            }
            CanonicalProfileOwner::LogicalMesh(index) => {
                (index, self.counts.logical_meshes, self.offsets.logical_mesh)
            }
            CanonicalProfileOwner::Primitive(index) => {
                (index, self.counts.primitives, self.offsets.primitive)
            }
            CanonicalProfileOwner::Attribute(index) => {
                (index, self.counts.attributes, self.offsets.attribute)
            }
            CanonicalProfileOwner::MeshInstance(index) => (
                index,
                self.counts.mesh_instances,
                self.offsets.mesh_instance,
            ),
            CanonicalProfileOwner::Skin(index) => (index, self.counts.skins, self.offsets.skin),
            CanonicalProfileOwner::MorphDefinition(index) => (
                index,
                self.counts.morph_definitions,
                self.offsets.morph_definition,
            ),
            CanonicalProfileOwner::MorphDelta(index) => {
                (index, self.counts.morph_deltas, self.offsets.morph_delta)
            }
            CanonicalProfileOwner::AnimationClip(index) => (
                index,
                self.counts.animation_clips,
                self.offsets.animation_clip,
            ),
            CanonicalProfileOwner::AnimationChannel(index) => (
                index,
                self.counts.animation_channels,
                self.offsets.animation_channel,
            ),
        };
        if index >= count {
            return None;
        }
        offset.checked_add(u64::from(index))
    }
}

/// The existing local node mapping and the actual destination owner layout.
#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) struct ProfileOwnerCatalog<'nodes> {
    canonical_index_by_local: &'nodes [u32],
    layout: ProfileOwnerLayout,
}

impl<'nodes> ProfileOwnerCatalog<'nodes> {
    pub(in crate::canonical_scene::store) const fn new(
        canonical_index_by_local: &'nodes [u32],
        layout: ProfileOwnerLayout,
    ) -> Self {
        Self {
            canonical_index_by_local,
            layout,
        }
    }

    pub(in crate::canonical_scene::store) const fn owner_count(self) -> u64 {
        self.layout.owner_count()
    }

    pub(in crate::canonical_scene::store) fn owner_at(
        self,
        ordinal: u64,
    ) -> Option<CanonicalProfileOwner> {
        self.layout.owner_at(ordinal)
    }

    pub(in crate::canonical_scene::store) fn normalize(
        self,
        owner: ProfileOwner,
    ) -> Result<(CanonicalProfileOwner, usize), ProfileAuthoringSemanticError> {
        let (canonical, ordinal) = match owner {
            ProfileOwner::Scene => (CanonicalProfileOwner::Scene, 0),
            ProfileOwner::SyntheticRoot => (CanonicalProfileOwner::SyntheticRoot, 1),
            ProfileOwner::Node(local) => {
                let local_index = usize::try_from(local.index())
                    .map_err(|_| ProfileAuthoringSemanticError::OwnerOutOfRange { owner })?;
                let canonical = *self
                    .canonical_index_by_local
                    .get(local_index)
                    .ok_or(ProfileAuthoringSemanticError::OwnerOutOfRange { owner })?;
                if canonical == 0 || canonical > self.layout.counts.nodes {
                    return Err(ProfileAuthoringSemanticError::OwnerOutOfRange { owner });
                }
                (
                    CanonicalProfileOwner::Node(canonical),
                    self.layout
                        .offsets
                        .node
                        .checked_add(u64::from(canonical - 1))
                        .ok_or(ProfileAuthoringSemanticError::AccountingOverflow {
                            dimension: "node owner ordinal",
                        })?,
                )
            }
            ProfileOwner::Camera(index) => indexed_owner(
                owner,
                index,
                self.layout.counts.cameras,
                self.layout.offsets.camera,
                CanonicalProfileOwner::Camera,
            )?,
            ProfileOwner::Light(index) => indexed_owner(
                owner,
                index,
                self.layout.counts.lights,
                self.layout.offsets.light,
                CanonicalProfileOwner::Light,
            )?,
            ProfileOwner::Image(index) => indexed_owner(
                owner,
                index,
                self.layout.counts.images,
                self.layout.offsets.image,
                CanonicalProfileOwner::Image,
            )?,
            ProfileOwner::Sampler(index) => indexed_owner(
                owner,
                index,
                self.layout.counts.samplers,
                self.layout.offsets.sampler,
                CanonicalProfileOwner::Sampler,
            )?,
            ProfileOwner::Texture(index) => indexed_owner(
                owner,
                index,
                self.layout.counts.textures,
                self.layout.offsets.texture,
                CanonicalProfileOwner::Texture,
            )?,
            ProfileOwner::TextureBinding(index) => indexed_owner(
                owner,
                index,
                self.layout.counts.texture_bindings,
                self.layout.offsets.texture_binding,
                CanonicalProfileOwner::TextureBinding,
            )?,
            ProfileOwner::Material(index) => indexed_owner(
                owner,
                index,
                self.layout.counts.materials,
                self.layout.offsets.material,
                CanonicalProfileOwner::Material,
            )?,
            ProfileOwner::LogicalMesh(index) => indexed_owner(
                owner,
                index,
                self.layout.counts.logical_meshes,
                self.layout.offsets.logical_mesh,
                CanonicalProfileOwner::LogicalMesh,
            )?,
            ProfileOwner::Primitive(index) => indexed_owner(
                owner,
                index,
                self.layout.counts.primitives,
                self.layout.offsets.primitive,
                CanonicalProfileOwner::Primitive,
            )?,
            ProfileOwner::Attribute(index) => indexed_owner(
                owner,
                index,
                self.layout.counts.attributes,
                self.layout.offsets.attribute,
                CanonicalProfileOwner::Attribute,
            )?,
            ProfileOwner::MeshInstance(index) => indexed_owner(
                owner,
                index,
                self.layout.counts.mesh_instances,
                self.layout.offsets.mesh_instance,
                CanonicalProfileOwner::MeshInstance,
            )?,
            ProfileOwner::Skin(index) => indexed_owner(
                owner,
                index,
                self.layout.counts.skins,
                self.layout.offsets.skin,
                CanonicalProfileOwner::Skin,
            )?,
            ProfileOwner::MorphDefinition(index) => indexed_owner(
                owner,
                index,
                self.layout.counts.morph_definitions,
                self.layout.offsets.morph_definition,
                CanonicalProfileOwner::MorphDefinition,
            )?,
            ProfileOwner::MorphDelta(index) => indexed_owner(
                owner,
                index,
                self.layout.counts.morph_deltas,
                self.layout.offsets.morph_delta,
                CanonicalProfileOwner::MorphDelta,
            )?,
            ProfileOwner::AnimationClip(index) => indexed_owner(
                owner,
                index,
                self.layout.counts.animation_clips,
                self.layout.offsets.animation_clip,
                CanonicalProfileOwner::AnimationClip,
            )?,
            ProfileOwner::AnimationChannel(index) => indexed_owner(
                owner,
                index,
                self.layout.counts.animation_channels,
                self.layout.offsets.animation_channel,
                CanonicalProfileOwner::AnimationChannel,
            )?,
        };
        let ordinal = usize::try_from(ordinal).map_err(|_| {
            ProfileAuthoringSemanticError::AccountingOverflow {
                dimension: "profile owner ordinal",
            }
        })?;
        Ok((canonical, ordinal))
    }
}

fn owner_index(ordinal: u64, offset: u64) -> Option<u32> {
    u32::try_from(ordinal.checked_sub(offset)?).ok()
}

fn indexed_owner(
    authored: ProfileOwner,
    index: u32,
    count: u32,
    offset: u64,
    canonical: impl FnOnce(u32) -> CanonicalProfileOwner,
) -> Result<(CanonicalProfileOwner, u64), ProfileAuthoringSemanticError> {
    if index >= count {
        return Err(ProfileAuthoringSemanticError::OwnerOutOfRange { owner: authored });
    }
    let ordinal = offset.checked_add(u64::from(index)).ok_or(
        ProfileAuthoringSemanticError::AccountingOverflow {
            dimension: "profile owner ordinal",
        },
    )?;
    Ok((canonical(index), ordinal))
}

impl ProfileOwnerCatalog<'_> {
    pub(in crate::canonical_scene::store) fn normalize_metadata(
        self,
        owner: MetadataAuthoringOwner,
        source_count: u32,
        entry: usize,
    ) -> Result<(CanonicalMetadataOwner, usize), ProfileAuthoringSemanticError> {
        match owner {
            MetadataAuthoringOwner::Entity(owner) => {
                let (owner, ordinal) = self.normalize(owner)?;
                Ok((CanonicalMetadataOwner::Entity(owner), ordinal))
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
                let ordinal = self
                    .owner_count()
                    .checked_add(u64::from(source_index))
                    .and_then(|value| usize::try_from(value).ok())
                    .ok_or(ProfileAuthoringSemanticError::AccountingOverflow {
                        dimension: "metadata source owner ordinal",
                    })?;
                Ok((CanonicalMetadataOwner::SourceObject(source_index), ordinal))
            }
        }
    }
}
