use std::{collections::HashSet, ops::Index};

use super::{Scene, arena_id};
use crate::{
    AnimationClipId, AnimationTarget, CameraId, GltfAnimationPointer, GltfPointerHost, ImageId,
    LightId, MaterialId, MaterialVariantId, MeshId, MeshInstanceId, NodeId, SamplerId, SceneSpace,
    SkinId, TextureId, ValidationError,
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

        fn has_entities(scene: &Scene) -> bool {
            false $(|| !scene.$arena.is_empty())+
        }

        fn extend_scene(target: &mut Scene, source: Scene) {
            let Scene { name, space: _, roots, metadata, vrm: _, collision_filter_pairs, $($arena),+ } = source;
            if target.name.is_none() {
                target.name = name;
            }
            target.roots.extend(roots);
            target.collision_filter_pairs.extend(collision_filter_pairs);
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
    /// Metadata on individual entities is moved intact. Scene metadata is combined by key:
    /// distinct keys are kept, and equal values at the same key retain the destination value.
    /// Unequal values according to [`MetadataValue`](crate::MetadataValue) equality are an error, even if both
    /// values are maps. IDs in application metadata are not remapped.
    ///
    /// VRM references are rebased. The destination's avatar profile takes precedence if
    /// present. Spring bone tables and constraints are combined in destination-then-source
    /// order. On a shared spring bone metadata key, the destination value takes precedence.
    /// Both inputs must agree on their VRM specification generation when both contain VRM data,
    /// and on the spring bone extension version when both contain spring bone data.
    ///
    /// The source's owned payloads move into the destination without cloning either scene.
    /// A merge with entities on both sides clears glTF document provenance. A scene with no
    /// entities can contribute its name and metadata without clearing provenance.
    ///
    /// # Errors
    ///
    /// Both inputs are validated before mutation. Incompatible spaces, conflicting
    /// metadata, duplicate joint names, ID overflow, opaque animation pointers, and incompatible VRM versions
    /// are rejected. The destination's scene data is unchanged on error.
    pub fn append(&mut self, other: Scene) -> Result<SceneAppendMap, ValidationError> {
        let (space, map) = self.prepare_append(&other)?;
        self.append_prepared(other, space, map)
    }

    /// Appends a copy of `other`, leaving both its IDs and payloads available to its caller.
    ///
    /// Validation and compatibility checks run before `other` is cloned.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`Scene::append`], without editing the destination on error.
    pub fn append_cloned(&mut self, other: &Scene) -> Result<SceneAppendMap, ValidationError> {
        let (space, map) = self.prepare_append(other)?;
        self.append_prepared(other.clone(), space, map)
    }

    fn prepare_append(
        &self,
        other: &Scene,
    ) -> Result<(SceneSpace, SceneAppendMap), ValidationError> {
        self.validate()?;
        other.validate()?;
        let space = if *self == Self::default() {
            other.space
        } else if self.space == other.space {
            self.space
        } else {
            return Err(ValidationError::IncompatibleSceneSpace);
        };
        let joint_names: HashSet<_> = self
            .nodes
            .iter()
            .filter_map(|node| node.joint.as_ref().map(|joint| joint.name.as_str()))
            .collect();
        for joint in other.nodes.iter().filter_map(|node| node.joint.as_ref()) {
            if joint_names.contains(joint.name.as_str()) {
                return Err(ValidationError::DuplicateJointName(
                    joint.name.as_str().into(),
                ));
            }
        }
        check_remappable_animations(self)?;
        check_remappable_animations(other)?;
        if let (Some(target), Some(source)) = (&self.vrm, &other.vrm) {
            target.check_append(source)?;
        }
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

        Ok((space, SceneAppendMap::new(self, other)?))
    }

    fn append_prepared(
        &mut self,
        mut incoming: Scene,
        space: SceneSpace,
        map: SceneAppendMap,
    ) -> Result<SceneAppendMap, ValidationError> {
        SceneRemap::Append(&map).rebase(&mut incoming)?;
        if *self == Self::default() {
            *self = incoming;
        } else {
            if let Some(source) = incoming.vrm.take() {
                if let Some(target) = &mut self.vrm {
                    target.append(*source)?;
                } else {
                    self.vrm = Some(source);
                }
            }
            if has_entities(self) && has_entities(&incoming) {
                self.clear_source_provenance();
                incoming.clear_source_provenance();
            }
            self.space = space;
            extend_scene(self, incoming);
        }
        Ok(map)
    }

    /// Clears source document indices and unique animation names without changing authored metadata.
    pub fn clear_source_provenance(&mut self) {
        macro_rules! clear {
            ($($arena:ident),+) => {
                $(for item in &mut self.$arena {
                    item.source_index = None;
                })+
            };
        }
        clear!(
            nodes, meshes, materials, images, skins, cameras, lights, animations
        );
        for clip in &mut self.animations {
            clip.unique_source_name = None;
        }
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

pub(super) fn check_remappable_animations(scene: &Scene) -> Result<(), ValidationError> {
    if scene
        .animations
        .iter()
        .flat_map(|clip| &clip.channels)
        .any(|channel| {
            matches!(&channel.target, AnimationTarget::Pointer(path) if GltfAnimationPointer::parse(path).is_none())
        })
    {
        return Err(ValidationError::UnsupportedSceneReference(OPAQUE_POINTERS));
    }
    Ok(())
}

impl SceneRemap<'_> {
    pub(super) fn rebase(&self, source: &mut Scene) -> Result<(), ValidationError> {
        for root in &mut source.roots {
            *root = self.require_id(*root)?;
        }
        for [a, b] in &mut source.collision_filter_pairs {
            *a = self.require_id(*a)?;
            *b = self.require_id(*b)?;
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
                AnimationTarget::Pointer(path) => {
                    let pointer = GltfAnimationPointer::parse(path)
                        .ok_or(ValidationError::UnsupportedSceneReference(OPAQUE_POINTERS))?;
                    let host = match pointer.host() {
                        GltfPointerHost::Material(id) => {
                            GltfPointerHost::Material(self.require_id(id)?)
                        }
                        GltfPointerHost::Camera(id) => {
                            GltfPointerHost::Camera(self.require_id(id)?)
                        }
                        GltfPointerHost::Light(id) => GltfPointerHost::Light(self.require_id(id)?),
                        GltfPointerHost::Node(id) => GltfPointerHost::Node(self.require_id(id)?),
                    };
                    *path = pointer
                        .with_host(host)
                        .expect("host arena is unchanged")
                        .to_string();
                }
            }
        }
        if let Some(vrm) = &mut source.vrm {
            vrm.remap_references(
                |id| self.require_id(id).ok(),
                |id| self.require_id(id).ok(),
                |id| self.require_id(id).ok(),
            )?;
        }
        Ok(())
    }
}
