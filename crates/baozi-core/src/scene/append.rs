use std::ops::Index;

use super::{Scene, arena_id};
use crate::{
    AnimationClipId, AnimationTarget, CameraId, ImageId, LightId, MaterialId, MaterialVariantId,
    MeshId, MeshInstanceId, MetadataValue, NodeId, SamplerId, SkinId, TextureId, ValidationError,
};

macro_rules! append_arenas {
    ($($arena:ident: $id:ty),+ $(,)?) => {
        /// Maps IDs from the source of [`Scene::append`] to IDs in the combined scene.
        ///
        /// The vectors are in source arena order. Indexing the map with a typed ID
        /// panics if the ID was not in the source arena.
        #[derive(Debug, Clone, Default, PartialEq, Eq)]
        #[non_exhaustive]
        pub struct SceneAppendMap {
            $(
                #[doc = concat!("New `", stringify!($id), "` values in source order.")]
                pub $arena: Vec<$id>,
            )+
        }

        impl SceneAppendMap {
            fn new(target: &Scene, source: &Scene) -> Result<Self, ValidationError> {
                Ok(Self {
                    $($arena: appended_ids(stringify!($arena), target.$arena.len(), source.$arena.len())?,)+
                })
            }
        }

        $(
            impl Index<$id> for SceneAppendMap {
                type Output = $id;

                fn index(&self, id: $id) -> &Self::Output {
                    &self.$arena[id.index()]
                }
            }
        )+

        #[derive(Default)]
        pub(super) struct SceneExtractMap {
            $(pub(super) $arena: Vec<Option<$id>>,)+
        }

        $(
            impl RemapId<$id> for SceneRemap<'_> {
                fn require_id(&self, source: $id) -> Result<$id, ValidationError> {
                    let mapped = match self {
                        Self::Append(map) => map.$arena.get(source.index()).copied(),
                        Self::Extract(map) => map.$arena.get(source.index()).copied().flatten(),
                    };
                    mapped.ok_or(ValidationError::InvalidId { arena: stringify!($arena), id: source.0 })
                }
            }
        )+

        fn extend_scene(target: &mut Scene, source: Scene) {
            let Scene { name, space: _, roots, metadata, $($arena),+ } = source;
            if target.name.is_none() {
                target.name = name;
            }
            target.roots.extend(roots);
            $(target.$arena.extend($arena);)+
            for (key, value) in metadata {
                target.metadata.entry(key).or_insert(value);
            }
        }
    };
}

append_arenas!(
    nodes: NodeId,
    meshes: MeshId,
    mesh_instances: MeshInstanceId,
    materials: MaterialId,
    material_variants: MaterialVariantId,
    images: ImageId,
    samplers: SamplerId,
    textures: TextureId,
    skins: SkinId,
    cameras: CameraId,
    lights: LightId,
    animations: AnimationClipId,
);

const OPAQUE_POINTERS: &str = "opaque animation pointers";

pub(super) enum SceneRemap<'a> {
    Append(&'a SceneAppendMap),
    Extract(&'a SceneExtractMap),
}

trait RemapId<Id> {
    fn require_id(&self, source: Id) -> Result<Id, ValidationError>;
}

impl Scene {
    /// Appends a scene and returns the new ID of each source entity.
    ///
    /// Existing IDs, root order within each scene, and sharing within each input are preserved.
    /// Equal entities are not deduplicated. A default empty destination adopts the source
    /// space. Otherwise the spaces must match exactly, including unspecified conventions.
    /// The destination's display name takes precedence if present.
    ///
    /// Metadata on individual entities is copied intact. Scene metadata is combined by key:
    /// distinct keys are kept, and equal values at the same key retain the destination value.
    /// Unequal values according to [`MetadataValue`] equality are an error, even if both
    /// values are maps. IDs in application metadata are not remapped.
    ///
    /// This clones the inputs to stage the combined scene before replacing the destination.
    ///
    /// # Errors
    ///
    /// Both inputs and the combined scene are validated. Incompatible spaces, conflicting
    /// metadata, ID overflow, opaque animation pointers, and scene-level VRM index data
    /// are rejected. The destination is unchanged on error.
    pub fn append(&mut self, other: &Scene) -> Result<SceneAppendMap, ValidationError> {
        self.validate()?;
        other.validate()?;
        let space = if *self == Self::default() {
            other.space
        } else if self.space == other.space {
            self.space
        } else {
            return Err(ValidationError::IncompatibleSceneSpace);
        };
        check_remappable_references(self)?;
        check_remappable_references(other)?;
        for (key, value) in &other.metadata {
            if self
                .metadata
                .get(key)
                .is_some_and(|existing| existing != value)
            {
                return Err(ValidationError::ConflictingSceneMetadata(
                    key.as_str().into(),
                ));
            }
        }

        let map = SceneAppendMap::new(self, other)?;
        let mut incoming = other.clone();
        SceneRemap::Append(&map).rebase(&mut incoming)?;
        let mut combined = self.clone();
        combined.space = space;
        extend_scene(&mut combined, incoming);
        combined.validate()?;
        *self = combined;
        Ok(map)
    }
}

fn appended_ids<Id: TryFrom<usize>>(
    arena: &'static str,
    first: usize,
    count: usize,
) -> Result<Vec<Id>, ValidationError> {
    let end = first
        .checked_add(count)
        .ok_or(ValidationError::ArenaIdOverflow(arena))?;
    Id::try_from(end.saturating_sub(1)).map_err(|_| ValidationError::ArenaIdOverflow(arena))?;
    Ok((first..end).map(arena_id).collect())
}

pub(super) fn check_remappable_references(scene: &Scene) -> Result<(), ValidationError> {
    if scene
        .animations
        .iter()
        .flat_map(|clip| &clip.channels)
        .any(|channel| matches!(channel.target, AnimationTarget::Pointer(_)))
    {
        return Err(ValidationError::UnsupportedSceneReference(OPAQUE_POINTERS));
    }
    if matches!(scene.metadata.get("vrm"), Some(MetadataValue::Map(vrm))
        if ["projection", "avatar", "springBone", "nodeConstraints"]
            .into_iter().any(|key| vrm.contains_key(key)))
    {
        return Err(ValidationError::UnsupportedSceneReference(
            "scene-level VRM index data",
        ));
    }
    Ok(())
}

impl SceneRemap<'_> {
    pub(super) fn rebase(&self, source: &mut Scene) -> Result<(), ValidationError> {
        for root in &mut source.roots {
            *root = self.require_id(*root)?;
        }
        for node in &mut source.nodes {
            node.parent = node.parent.map(|id| self.require_id(id)).transpose()?;
            for child in &mut node.children {
                *child = self.require_id(*child)?;
            }
            for instance in &mut node.mesh_instances {
                *instance = self.require_id(*instance)?;
            }
            for camera in &mut node.cameras {
                *camera = self.require_id(*camera)?;
            }
            for light in &mut node.lights {
                *light = self.require_id(*light)?;
            }
        }
        for mesh in &mut source.meshes {
            for primitive in &mut mesh.primitives {
                primitive.material = primitive
                    .material
                    .map(|id| self.require_id(id))
                    .transpose()?;
                for (variant, material) in &mut primitive.material_variants {
                    *variant = self.require_id(*variant)?;
                    *material = self.require_id(*material)?;
                }
            }
        }
        for instance in &mut source.mesh_instances {
            instance.mesh = self.require_id(instance.mesh)?;
            instance.node = self.require_id(instance.node)?;
            instance.skin = instance.skin.map(|id| self.require_id(id)).transpose()?;
        }
        for material in &mut source.materials {
            for binding in &mut material.bindings {
                binding.texture = self.require_id(binding.texture)?;
            }
        }
        for texture in &mut source.textures {
            texture.image = self.require_id(texture.image)?;
            texture.sampler = texture.sampler.map(|id| self.require_id(id)).transpose()?;
        }
        for skin in &mut source.skins {
            skin.skeleton = skin.skeleton.map(|id| self.require_id(id)).transpose()?;
            for joint in &mut skin.joints {
                *joint = self.require_id(*joint)?;
            }
        }
        for channel in source
            .animations
            .iter_mut()
            .flat_map(|clip| &mut clip.channels)
        {
            match &mut channel.target {
                AnimationTarget::NodeTranslation(node)
                | AnimationTarget::NodeRotation(node)
                | AnimationTarget::NodeScale(node)
                | AnimationTarget::NodeEulerRotation { node, .. } => {
                    *node = self.require_id(*node)?
                }
                AnimationTarget::MeshInstanceMorphWeights(instance)
                | AnimationTarget::SparseMorphWeight { instance, .. } => {
                    *instance = self.require_id(*instance)?;
                }
                AnimationTarget::Pointer(_) => {
                    return Err(ValidationError::UnsupportedSceneReference(OPAQUE_POINTERS));
                }
            }
        }
        Ok(())
    }
}
