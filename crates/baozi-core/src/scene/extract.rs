use std::collections::HashSet;

use crate::{
    AnimationClip, AnimationTarget, GltfAnimationPointer, GltfPointerHost, LogicalMesh,
    MeshInstance, Node, NodeId, ValidationError, validate::check_id, vrm::VrmSpringBone,
};

use super::{
    Scene,
    append::{SceneExtractMap, SceneRemap, check_remappable_animations},
};

impl Scene {
    /// Extracts a subtree and its transitive resource dependencies into a new scene.
    ///
    /// The selected node and its descendants keep their attachments. Their ancestors,
    /// referenced skin joints and skeleton roots, and their ancestors are retained as
    /// transform-only dependencies so world transforms and skinning remain unchanged.
    /// Dependency nodes omit rigid bodies and joints. A joint on the selected node still
    /// connects to its retained parent. Mimic couplings to omitted joints and collision filters
    /// with omitted endpoints are dropped.
    /// Clips keep only channels targeting retained entities, including supported glTF pointers.
    /// Empty clips are omitted.
    /// Entity arenas are compacted in source order, so IDs can change. Canonical node paths
    /// can also change if a sibling group loses members.
    ///
    /// VRM data is projected onto the retained arenas. An avatar that loses an authored
    /// required humanoid bone is omitted. A retained avatar keeps its thumbnail image.
    /// Optional bones and other entries with omitted references are filtered individually.
    /// Spring chains missing a joint or their authored center are omitted. Empty spring bone
    /// sections without metadata and VRM data with no remaining sections are omitted.
    /// First-person annotations and expression morph binds require a retained mesh instance,
    /// and morph binds also require the referenced target.
    ///
    /// Application metadata on the scene and retained entities is copied as stored.
    /// Application-defined IDs in metadata are not remapped.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid root, invalid scene data, or opaque pointer animation.
    /// Both the input and the extracted scene are validated.
    pub fn extract_subtree(&self, root: NodeId) -> Result<Self, ValidationError> {
        let (selection, visible) = self.subtree_selection(root)?;
        selection.project(ProjectSource::Borrowed(self), Some(&visible))
    }

    /// Extracts a subtree, moving retained payloads without cloning them.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`Scene::extract_subtree`].
    pub fn into_subtree(mut self, root: NodeId) -> Result<Self, ValidationError> {
        let (selection, visible) = self.subtree_selection(root)?;
        selection.project(ProjectSource::Owned(&mut self), Some(&visible))
    }

    fn subtree_selection(&self, root: NodeId) -> Result<(Selection, Vec<bool>), ValidationError> {
        check_id("node", root.0, self.nodes.len())?;
        self.validate()?;
        check_remappable_animations(self)?;

        let mut visible = vec![false; self.nodes.len()];
        let mut pending = vec![root];
        while let Some(node) = pending.pop() {
            visible[node.index()] = true;
            pending.extend_from_slice(&self[node].children);
        }
        let mut selection = Selection::new(self);
        selection.nodes.copy_from_slice(&visible);
        retain_ancestors(self, &mut selection.nodes, self[root].parent);
        selection.select_render_assets(self, &visible);
        for (skin, &selected) in self.skins.iter().zip(&selection.skins) {
            if selected {
                for joint in skin.joints.iter().copied().chain(skin.skeleton) {
                    retain_ancestors(self, &mut selection.nodes, Some(joint));
                }
            }
        }
        if let Some(thumbnail) = self
            .vrm
            .as_ref()
            .and_then(|vrm| vrm.retained_thumbnail(|node| selection.nodes[node.index()]))
        {
            selection.images[thumbnail.index()] = true;
        }
        Ok((selection, visible))
    }

    /// Extracts the complete hierarchy, skins, and clips into a scene without render payloads.
    ///
    /// The hierarchy and its node IDs are preserved. Meshes and mesh instances targeted by
    /// morph animation or VRM expressions retain their bindings, target definitions, and rest weights as
    /// lightweight descriptors. They have no primitives or repeated placement transforms.
    /// Their mesh and instance IDs can change when the arenas are compacted.
    /// Other instances, appearance resources, cameras, and lights are omitted along with channels
    /// targeting them. VRM thumbnails and material bindings are omitted along with their appearance
    /// resources.
    /// Nodes keep their rigid-body and joint data.
    /// Application metadata on the scene and retained entities is copied without remapping.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid scene data or opaque pointer animation. Both the input
    /// and the extracted scene are validated.
    pub fn extract_animations(&self) -> Result<Self, ValidationError> {
        self.animation_selection()?
            .project(ProjectSource::Borrowed(self), None)
    }

    /// Extracts the animation rig and moves retained animation payloads without cloning them.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`Scene::extract_animations`].
    pub fn into_animations(mut self) -> Result<Self, ValidationError> {
        self.animation_selection()?
            .project(ProjectSource::Owned(&mut self), None)
    }

    fn animation_selection(&self) -> Result<Selection, ValidationError> {
        self.validate()?;
        check_remappable_animations(self)?;

        let mut selection = Selection::new(self);
        selection.nodes.fill(true);
        selection.skins.fill(true);
        let animated_instances = self
            .animations
            .iter()
            .flat_map(|clip| &clip.channels)
            .filter_map(|channel| match channel.target {
                AnimationTarget::MeshInstanceMorphWeights(instance)
                | AnimationTarget::SparseMorphWeight { instance, .. } => Some(instance),
                _ => None,
            });
        let expression_instances = self
            .vrm
            .iter()
            .flat_map(|vrm| &vrm.avatar)
            .flat_map(crate::vrm::VrmAvatar::morph_target_binds)
            .flat_map(|bind| bind.target_instances(self));
        for instance in animated_instances.chain(expression_instances) {
            selection.mesh_instances[instance.index()] = true;
            selection.meshes[self[instance].mesh.index()] = true;
        }
        Ok(selection)
    }
}

fn retain_ancestors(scene: &Scene, selected: &mut [bool], mut next: Option<NodeId>) {
    while let Some(node) = next {
        if std::mem::replace(&mut selected[node.index()], true) {
            break;
        }
        next = scene[node].parent;
    }
}

fn retain_mimic_dependencies(scene: &mut Scene) {
    let joints = || {
        scene
            .nodes_iter()
            .filter_map(|(id, node)| Some((id, node.joint.as_ref()?)))
    };
    if joints().any(|(_, joint)| joint.mimic.is_some()) {
        let names: HashSet<_> = joints().map(|(_, joint)| joint.name.as_str()).collect();
        let omitted: Vec<_> = joints()
            .filter_map(|(id, joint)| {
                let mimic = joint.mimic.as_ref()?;
                (!names.contains(mimic.joint.as_str())).then_some(id)
            })
            .collect();
        for id in omitted {
            scene[id].joint.as_mut().expect("retained joint").mimic = None;
        }
    }
}

struct Selection {
    nodes: Vec<bool>,
    meshes: Vec<bool>,
    mesh_instances: Vec<bool>,
    skins: Vec<bool>,
    cameras: Vec<bool>,
    lights: Vec<bool>,
    materials: Vec<bool>,
    material_variants: Vec<bool>,
    textures: Vec<bool>,
    images: Vec<bool>,
    samplers: Vec<bool>,
}

enum ProjectSource<'a> {
    Borrowed(&'a Scene),
    Owned(&'a mut Scene),
}

impl Selection {
    fn new(scene: &Scene) -> Self {
        Self {
            nodes: vec![false; scene.nodes.len()],
            meshes: vec![false; scene.meshes.len()],
            mesh_instances: vec![false; scene.mesh_instances.len()],
            skins: vec![false; scene.skins.len()],
            cameras: vec![false; scene.cameras.len()],
            lights: vec![false; scene.lights.len()],
            materials: vec![false; scene.materials.len()],
            material_variants: vec![false; scene.material_variants.len()],
            textures: vec![false; scene.textures.len()],
            images: vec![false; scene.images.len()],
            samplers: vec![false; scene.samplers.len()],
        }
    }

    fn select_render_assets(&mut self, scene: &Scene, visible: &[bool]) {
        for (node, &visible) in scene.nodes.iter().zip(visible) {
            if !visible {
                continue;
            }
            for &id in &node.mesh_instances {
                self.mesh_instances[id.index()] = true;
                let instance = &scene[id];
                self.meshes[instance.mesh.index()] = true;
                if let Some(skin) = instance.skin {
                    self.skins[skin.index()] = true;
                }
            }
            for camera in &node.cameras {
                self.cameras[camera.index()] = true;
            }
            for light in &node.lights {
                self.lights[light.index()] = true;
            }
        }
        for mesh in selected_values(&scene.meshes, &self.meshes) {
            for primitive in &mesh.primitives {
                if let Some(material) = primitive.material {
                    self.materials[material.index()] = true;
                }
                for (variant, material) in &primitive.material_variants {
                    self.material_variants[variant.index()] = true;
                    self.materials[material.index()] = true;
                }
            }
        }
        for material in selected_values(&scene.materials, &self.materials) {
            for binding in &material.bindings {
                self.textures[binding.texture.index()] = true;
            }
        }
        for texture in selected_values(&scene.textures, &self.textures) {
            self.images[texture.image.index()] = true;
            if let Some(sampler) = texture.sampler {
                self.samplers[sampler.index()] = true;
            }
        }
    }

    fn project(
        &self,
        mut source: ProjectSource<'_>,
        visible: Option<&[bool]>,
    ) -> Result<Scene, ValidationError> {
        macro_rules! take_field {
            ($field:ident) => {
                match &mut source {
                    ProjectSource::Borrowed(scene) => scene.$field.clone(),
                    ProjectSource::Owned(scene) => std::mem::take(&mut scene.$field),
                }
            };
        }
        let space = match &source {
            ProjectSource::Borrowed(scene) => scene.space,
            ProjectSource::Owned(scene) => scene.space,
        };
        let mut scene = Scene {
            name: take_field!(name),
            space,
            roots: take_field!(roots)
                .into_iter()
                .filter(|root| self.nodes[root.index()])
                .collect(),
            metadata: take_field!(metadata),
            vrm: take_field!(vrm),
            collision_filter_pairs: take_field!(collision_filter_pairs)
                .into_iter()
                .filter(|pair| pair.iter().all(|id| self.nodes[id.index()]))
                .collect(),
            ..Scene::default()
        };
        let mut ids = SceneExtractMap::default();
        let animations_only = visible.is_none();
        macro_rules! project {
            ($arena:ident, $borrow:expr, $build:expr) => {
                let keep = &self.$arena;
                (scene.$arena, ids.$arena) = match &mut source {
                    ProjectSource::Borrowed(scene) => project_arena(
                        stringify!($arena),
                        scene
                            .$arena
                            .iter()
                            .zip(keep)
                            .map(|(value, &keep)| keep.then(|| ($borrow)(value))),
                        keep,
                        $build,
                    )?,
                    ProjectSource::Owned(scene) => project_arena(
                        stringify!($arena),
                        std::mem::take(&mut scene.$arena)
                            .into_iter()
                            .zip(keep)
                            .map(|(value, &keep)| keep.then_some(value)),
                        keep,
                        $build,
                    )?,
                };
            };
            ($arena:ident, $build:expr) => {
                project!($arena, Clone::clone, $build);
            };
            ($arena:ident) => {
                project!($arena, |_, value| value);
            };
        }
        project!(nodes, |index, mut node: Node| {
            node.children.retain(|child| self.nodes[child.index()]);
            node.mesh_instances
                .retain(|instance| self.mesh_instances[instance.index()]);
            if !visible.is_some_and(|visible| visible[index]) {
                node.cameras.clear();
                node.lights.clear();
                if visible.is_some() {
                    node.rigid_body = None;
                    node.joint = None;
                }
            }
            node
        });
        project!(skins);
        if animations_only {
            project!(
                mesh_instances,
                |instance: &MeshInstance| MeshInstance {
                    node: instance.node,
                    mesh: instance.mesh,
                    instance_transforms: None,
                    skin: instance.skin,
                    morph_weights: instance.morph_weights.clone(),
                    metadata: instance.metadata.clone(),
                    collision_role: instance.collision_role,
                },
                |_, mut instance: MeshInstance| {
                    instance.instance_transforms = None;
                    instance
                }
            );
            project!(
                meshes,
                |mesh: &LogicalMesh| LogicalMesh {
                    name: mesh.name.clone(),
                    primitives: Vec::new(),
                    morph_targets: mesh.morph_targets.clone(),
                    default_morph_weights: mesh.default_morph_weights.clone(),
                    metadata: mesh.metadata.clone(),
                    source_index: mesh.source_index,
                },
                |_, mut mesh: LogicalMesh| {
                    mesh.primitives = Vec::new();
                    mesh
                }
            );
        } else {
            project!(mesh_instances);
            project!(meshes);
            project!(cameras);
            project!(lights);
            project!(materials);
            project!(material_variants);
            project!(textures);
            project!(images);
            project!(samplers);
        }
        scene.animations = match source {
            ProjectSource::Borrowed(source) => {
                self.clone_clips(&source.animations, animations_only)
            }
            ProjectSource::Owned(source) => {
                let mut clips = std::mem::take(&mut source.animations);
                clips.retain_mut(|clip| {
                    let keep_empty =
                        animations_only && (clip.channels.is_empty() || !clip.markers.is_empty());
                    clip.channels
                        .retain(|channel| self.keeps_target(&channel.target));
                    keep_empty || !clip.channels.is_empty()
                });
                clips
            }
        };
        if !animations_only {
            retain_mimic_dependencies(&mut scene);
        }
        SceneRemap::Extract(&ids).rebase(&mut scene)?;
        if !animations_only && let Some(mut vrm) = scene.vrm.take() {
            if let Some(avatar) = &mut vrm.avatar {
                avatar.retain_mesh_references(&scene);
            }
            if vrm
                .spring_bone
                .as_ref()
                .is_some_and(VrmSpringBone::is_empty)
            {
                vrm.spring_bone = None;
            }
            scene.vrm = (!vrm.is_empty()).then_some(vrm);
        }
        scene.validate()?;
        Ok(scene)
    }

    fn clone_clips(&self, clips: &[AnimationClip], keep_empty: bool) -> Vec<AnimationClip> {
        clips
            .iter()
            .filter_map(|clip| {
                let channels: Vec<_> = clip
                    .channels
                    .iter()
                    .filter(|channel| self.keeps_target(&channel.target))
                    .cloned()
                    .collect();
                (!channels.is_empty()
                    || (keep_empty && (clip.channels.is_empty() || !clip.markers.is_empty())))
                .then(|| AnimationClip {
                    channels,
                    markers: clip.markers.clone(),
                    name: clip.name.clone(),
                    metadata: clip.metadata.clone(),
                    duration: clip.duration,
                    source_index: clip.source_index,
                    unique_source_name: clip.unique_source_name.clone(),
                })
            })
            .collect()
    }

    fn keeps_target(&self, target: &AnimationTarget) -> bool {
        match *target {
            AnimationTarget::NodeTranslation(node)
            | AnimationTarget::NodeRotation(node)
            | AnimationTarget::NodeScale(node)
            | AnimationTarget::NodeEulerRotation { node, .. } => self.nodes[node.index()],
            AnimationTarget::MeshInstanceMorphWeights(instance)
            | AnimationTarget::SparseMorphWeight { instance, .. } => {
                self.mesh_instances[instance.index()]
            }
            AnimationTarget::Pointer(ref path) => {
                GltfAnimationPointer::parse(path).is_some_and(|pointer| match pointer.host() {
                    GltfPointerHost::Material(id) => self.materials[id.index()],
                    GltfPointerHost::Camera(id) => self.cameras[id.index()],
                    GltfPointerHost::Light(id) => self.lights[id.index()],
                    GltfPointerHost::Node(id) => self.nodes[id.index()],
                })
            }
        }
    }
}

fn selected_values<'a, Value>(
    values: &'a [Value],
    selected: &'a [bool],
) -> impl Iterator<Item = &'a Value> {
    values
        .iter()
        .zip(selected)
        .filter(|(_, keep)| **keep)
        .map(|(value, _)| value)
}

fn project_arena<Id: TryFrom<usize>, Value>(
    arena: &'static str,
    source: impl Iterator<Item = Option<Value>>,
    keep: &[bool],
    mut build: impl FnMut(usize, Value) -> Value,
) -> Result<(Vec<Value>, Vec<Option<Id>>), ValidationError> {
    let mut values = Vec::with_capacity(keep.iter().filter(|&&keep| keep).count());
    let ids = source
        .enumerate()
        .map(|(index, value)| {
            let Some(value) = value else {
                return Ok(None);
            };
            let id =
                Id::try_from(values.len()).map_err(|_| ValidationError::ArenaIdOverflow(arena))?;
            values.push(build(index, value));
            Ok(Some(id))
        })
        .collect::<Result<_, _>>()?;
    Ok((values, ids))
}
