use std::ops::{Deref, Index, IndexMut};

use crate::{
    AnimationClip, AnimationClipId, AuthoredTransform, AuthoredTransform64, Camera, CameraId,
    CancellationToken, Image, ImageId, Light, LightId, LogicalMesh, Mat4, Material, MaterialId,
    MaterialVariant, MaterialVariantId, MeshId, MeshInstance, MeshInstanceId, MetadataMap, Node,
    NodeId, Sampler, SamplerId, SceneSpace, Skin, SkinId, Texture, TextureId, ValidationError,
    node::IDENTITY_F64, validate::check_id, vrm::VrmData,
};

mod append;
mod extract;
mod fit;
mod queries;

pub use append::SceneAppendMap;
pub use fit::{NormalizeAnchor, SceneFitError};
pub use queries::ResolvedTexture;

pub(crate) fn compose_affine_f64(left: [[f64; 4]; 4], right: [[f64; 4]; 4]) -> [[f64; 4]; 4] {
    right.map(|column| {
        std::array::from_fn(|row| {
            left[0][row] * column[0]
                + left[1][row] * column[1]
                + left[2][row] * column[2]
                + left[3][row] * column[3]
        })
    })
}

/// An editable 3D scene with typed IDs into its entity arenas.
///
/// IDs are zero-based indices within this scene. Appending entities or editing them in
/// place preserves existing IDs. If you remove or reorder entries, update every reference
/// to the affected IDs, including hierarchy links, attachments, animation targets, and VRM data.
/// The `add_*` methods return IDs, and the typed lookup methods return `None` for
/// out-of-range IDs. Indexing with an out-of-range ID panics.
///
/// Use [`Self::validate`] to check references and payloads after editing.
///
/// # Examples
///
/// Build a two-node scene with a material and an unindexed triangle whose positions
/// are in meters under [`SceneSpace::GLTF`].
///
/// ```
/// use baozi_core::{
///     LogicalMesh, Material, Node, PbrMetallicRoughness, Primitive, Scene, SceneSpace,
///     TopologyKind,
/// };
///
/// let mut scene = Scene::new();
/// scene.space = SceneSpace::GLTF;
/// let material = scene.add_material(Material::pbr_metallic_roughness(PbrMetallicRoughness {
///     base_color: [0.8, 0.2, 0.1, 1.0],
///     metallic: 0.0,
///     roughness: 0.8,
/// }));
///
/// let mut triangle = Primitive::new(
///     TopologyKind::Triangles,
///     vec![[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
/// );
/// triangle.material = Some(material);
/// let mesh = scene.add_mesh(LogicalMesh::new(vec![triangle]));
///
/// let root = scene.add_root_node(Node::new());
/// let mut node = Node::new();
/// node.name = Some("Triangle".into());
/// let child = scene.add_child_node(root, node)?;
/// let instance = scene.add_mesh_instance(child, mesh)?;
///
/// scene.validate()?;
/// assert_eq!(scene[instance].mesh, mesh);
/// # Ok::<(), baozi_core::ValidationError>(())
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Scene {
    /// Optional display name of the scene.
    pub name: Option<String>,
    /// Coordinate, length, and rendering conventions of the authored data.
    pub space: SceneSpace,
    /// Parentless nodes in traversal order. Each parentless node appears here once.
    pub roots: Vec<NodeId>,
    /// Hierarchy nodes indexed by [`NodeId`].
    pub nodes: Vec<Node>,
    /// Unordered node pairs exempt from collision checks. Either endpoint order is accepted.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Vec::is_empty")
    )]
    pub collision_filter_pairs: Vec<[NodeId; 2]>,
    /// Shareable mesh definitions indexed by [`MeshId`].
    pub meshes: Vec<LogicalMesh>,
    /// Attachments of meshes to nodes, indexed by [`MeshInstanceId`].
    pub mesh_instances: Vec<MeshInstance>,
    /// Surface definitions indexed by [`MaterialId`].
    pub materials: Vec<Material>,
    /// Scene-wide choices referenced by primitive material overrides.
    pub material_variants: Vec<MaterialVariant>,
    /// Image payloads and references indexed by [`ImageId`].
    pub images: Vec<Image>,
    /// Texture sampling states indexed by [`SamplerId`].
    pub samplers: Vec<Sampler>,
    /// Image and sampler pairings indexed by [`TextureId`].
    pub textures: Vec<Texture>,
    /// Joint palettes indexed by [`SkinId`].
    pub skins: Vec<Skin>,
    /// Camera definitions indexed by [`CameraId`]. Nodes supply their placements.
    pub cameras: Vec<Camera>,
    /// Light definitions indexed by [`LightId`]. Nodes supply their placements.
    pub lights: Vec<Light>,
    /// Authored clips indexed by [`AnimationClipId`].
    pub animations: Vec<AnimationClip>,
    /// Scene-level application or source metadata.
    pub metadata: MetadataMap,
    /// Avatar, spring bone, and node constraint data with typed references into this scene.
    #[cfg_attr(feature = "serde", serde(default))]
    pub vrm: Option<Box<VrmData>>,
}

macro_rules! arena {
    ($field:ident, $id:ty, $value:ty, $get:ident, $get_mut:ident, $iter:ident $(, $add:ident)?) => {
        impl Scene {
            /// Looks up a value by its arena ID.
            pub fn $get(&self, id: $id) -> Option<&$value> {
                self.$field.get(id.index())
            }

            /// Looks up a mutable value by its arena ID.
            pub fn $get_mut(&mut self, id: $id) -> Option<&mut $value> {
                self.$field.get_mut(id.index())
            }

            /// Iterates over values paired with their IDs in arena order.
            pub fn $iter(&self) -> impl Iterator<Item = ($id, &$value)> {
                self.$field.iter().enumerate().map(|(index, value)| (arena_id(index), value))
            }

            $(
                /// Appends a value and returns its arena ID.
                /// Panics if the index cannot be represented by the ID type.
                pub fn $add(&mut self, value: $value) -> $id {
                    push_arena(&mut self.$field, value)
                }
            )?
        }

        impl Index<$id> for Scene {
            type Output = $value;

            fn index(&self, id: $id) -> &Self::Output {
                &self.$field[id.index()]
            }
        }

        impl IndexMut<$id> for Scene {
            fn index_mut(&mut self, id: $id) -> &mut Self::Output {
                &mut self.$field[id.index()]
            }
        }
    };
}

arena!(nodes, NodeId, Node, node, node_mut, nodes_iter);
arena!(
    meshes,
    MeshId,
    LogicalMesh,
    mesh,
    mesh_mut,
    meshes_iter,
    add_mesh
);
arena!(
    mesh_instances,
    MeshInstanceId,
    MeshInstance,
    mesh_instance,
    mesh_instance_mut,
    mesh_instances_iter
);
arena!(
    materials,
    MaterialId,
    Material,
    material,
    material_mut,
    materials_iter,
    add_material
);
arena!(
    material_variants,
    MaterialVariantId,
    MaterialVariant,
    material_variant,
    material_variant_mut,
    material_variants_iter,
    add_material_variant
);
arena!(
    images,
    ImageId,
    Image,
    image,
    image_mut,
    images_iter,
    add_image
);
arena!(
    samplers,
    SamplerId,
    Sampler,
    sampler,
    sampler_mut,
    samplers_iter,
    add_sampler
);
arena!(
    textures,
    TextureId,
    Texture,
    texture,
    texture_mut,
    textures_iter,
    add_texture
);
arena!(skins, SkinId, Skin, skin, skin_mut, skins_iter, add_skin);
arena!(
    cameras,
    CameraId,
    Camera,
    camera,
    camera_mut,
    cameras_iter,
    add_camera
);
arena!(
    lights,
    LightId,
    Light,
    light,
    light_mut,
    lights_iter,
    add_light
);
arena!(
    animations,
    AnimationClipId,
    AnimationClip,
    animation,
    animation_mut,
    animations_iter,
    add_animation
);

fn arena_id<I: TryFrom<usize>>(index: usize) -> I {
    I::try_from(index).ok().expect("scene arena ID overflow")
}

fn push_arena<I: TryFrom<usize>, T>(arena: &mut Vec<T>, value: T) -> I {
    let id = arena_id(arena.len());
    arena.push(value);
    id
}

/// Local-to-world transforms in node arena order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WorldTransforms(Vec<Mat4>);

/// Reusable traversal buffers for computing node world transforms.
#[derive(Debug, Default)]
pub struct WorldTransformScratch {
    visited: Vec<bool>,
    pending: Vec<(NodeId, Option<NodeId>)>,
}

impl WorldTransforms {
    /// Looks up a transform by its node ID.
    pub fn get(&self, id: NodeId) -> Option<Mat4> {
        self.0.get(id.index()).copied()
    }

    /// Borrows the transforms in node arena order.
    pub fn as_slice(&self) -> &[Mat4] {
        &self.0
    }

    /// Returns the owned transforms in node arena order.
    pub fn into_vec(self) -> Vec<Mat4> {
        self.0
    }
}

impl Index<NodeId> for WorldTransforms {
    type Output = Mat4;

    fn index(&self, id: NodeId) -> &Mat4 {
        &self.0[id.index()]
    }
}

impl<I: std::slice::SliceIndex<[Mat4]>> Index<I> for WorldTransforms {
    type Output = I::Output;

    fn index(&self, index: I) -> &Self::Output {
        &self.0[index]
    }
}

impl Deref for WorldTransforms {
    type Target = [Mat4];

    fn deref(&self) -> &[Mat4] {
        self.as_slice()
    }
}

impl IntoIterator for WorldTransforms {
    type Item = Mat4;
    type IntoIter = std::vec::IntoIter<Mat4>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

/// One mesh placement, including its fully composed local-to-world transform.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct ScenePlacement {
    /// The mesh being placed.
    pub mesh: MeshId,
    /// The placing node, if this placement comes from a mesh instance.
    pub node: Option<NodeId>,
    /// The mesh instance being expanded, if present.
    pub instance: Option<MeshInstanceId>,
    /// The node transform composed with any additional instance transform.
    pub transform: Mat4,
}

impl Scene {
    /// Creates an empty editable scene with unspecified space conventions.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends `node` and lists it as a root.
    ///
    /// Sets its parent to `None` and clears its child and mesh instance lists.
    ///
    /// # Panics
    ///
    /// Panics if the index cannot be represented by [`NodeId`].
    pub fn add_root_node(&mut self, mut node: Node) -> NodeId {
        node.parent = None;
        node.children.clear();
        node.mesh_instances.clear();
        let id = push_arena(&mut self.nodes, node);
        self.roots.push(id);
        id
    }

    /// Appends `node` under `parent` and records both sides of the hierarchy link.
    ///
    /// Clears the new node's child and mesh instance lists.
    ///
    /// # Errors
    ///
    /// Returns [`ValidationError::InvalidId`] for an out-of-range parent before editing the scene.
    ///
    /// # Panics
    ///
    /// Panics if the new index cannot be represented by [`NodeId`].
    pub fn add_child_node(
        &mut self,
        parent: NodeId,
        mut node: Node,
    ) -> Result<NodeId, ValidationError> {
        check_id("node", parent.0, self.nodes.len())?;
        node.parent = Some(parent);
        node.children.clear();
        node.mesh_instances.clear();
        let id = push_arena(&mut self.nodes, node);
        self[parent].children.push(id);
        Ok(id)
    }

    /// Places a mesh once on a node and registers the instance with the node.
    ///
    /// # Errors
    ///
    /// Returns [`ValidationError::InvalidId`] before editing the scene if either ID is out of range.
    ///
    /// # Panics
    ///
    /// Panics if the new index cannot be represented by [`MeshInstanceId`].
    pub fn add_mesh_instance(
        &mut self,
        node: NodeId,
        mesh: MeshId,
    ) -> Result<MeshInstanceId, ValidationError> {
        check_id("node", node.0, self.nodes.len())?;
        check_id("mesh", mesh.0, self.meshes.len())?;
        let id = push_arena(&mut self.mesh_instances, MeshInstance::new(mesh, node));
        self[node].mesh_instances.push(id);
        Ok(id)
    }

    /// Computes effective visibility in node arena order, including every ancestor's visibility.
    /// Uses the same traversal as [`Self::compute_world_transforms`]. Unreachable nodes are hidden.
    pub fn compute_effective_visibility(&self) -> Vec<bool> {
        self.compute_effective_visibility_with(|id| self[id].visible)
    }

    /// Propagates the supplied local visibility through the scene hierarchy.
    /// The callback visits only reachable nodes, with parents before children.
    /// Unreachable nodes are hidden in the returned node-arena-ordered flags.
    pub fn compute_effective_visibility_with(
        &self,
        mut local_visibility: impl FnMut(NodeId) -> bool,
    ) -> Vec<bool> {
        let mut visible = vec![false; self.nodes.len()];
        self.walk_world_nodes(
            &mut WorldTransformScratch::default(),
            false,
            None,
            |id, parent, _| {
                visible[id.index()] =
                    local_visibility(id) && parent.is_none_or(|id| visible[id.index()]);
                Ok(())
            },
        )
        .expect("could not reserve visibility traversal buffers");
        visible
    }

    /// Returns whether the node and all of its ancestors are visible.
    /// An invalid or unreachable node ID returns `false`. Use [`Self::compute_effective_visibility`]
    /// to query multiple nodes with one traversal.
    pub fn is_node_visible(&self, id: NodeId) -> bool {
        self.compute_effective_visibility()
            .get(id.index())
            .copied()
            .unwrap_or(false)
    }

    /// Computes local-to-world transforms in node arena order without recursing on the hierarchy.
    /// Visits `roots` and `children` depth-first in their listed order, using the first path
    /// to each node.
    /// Unreachable nodes in an invalid scene keep their identity entries.
    pub fn compute_world_transforms(&self) -> WorldTransforms {
        self.compute_world_transforms_with(&[])
    }

    /// Computes double-precision world matrices in node arena order using
    /// [`Node::local_transform_f64`] and the same traversal as [`Self::compute_world_transforms`].
    pub fn compute_world_transforms_f64(&self) -> Vec<[[f64; 4]; 4]> {
        let mut worlds = vec![IDENTITY_F64; self.nodes.len()];
        self.walk_world_nodes(
            &mut WorldTransformScratch::default(),
            false,
            None,
            |id, parent, node| {
                let local = node.local_transform_f64().to_matrix_f64();
                worlds[id.index()] = parent.map_or(local, |parent| {
                    compose_affine_f64(worlds[parent.index()], local)
                });
                Ok(())
            },
        )
        .expect("could not reserve world transform buffers");
        worlds
    }

    /// Computes world transforms with local overrides in node arena order.
    /// Nodes without an override use their authored local transform.
    pub fn compute_world_transforms_with(&self, locals: &[AuthoredTransform]) -> WorldTransforms {
        let mut worlds = WorldTransforms::default();
        self.compute_world_transforms_into(
            locals,
            &mut worlds,
            &mut WorldTransformScratch::default(),
        );
        worlds
    }

    /// Writes world transforms in node arena order, reusing the output and traversal buffers.
    /// Local overrides and traversal order have the same meaning as in
    /// [`Self::compute_world_transforms_with`].
    pub fn compute_world_transforms_into(
        &self,
        locals: &[AuthoredTransform],
        output: &mut WorldTransforms,
        scratch: &mut WorldTransformScratch,
    ) {
        self.try_compute_world_transforms_into(locals, output, scratch, None, None)
            .expect("could not reserve world transform buffers");
    }

    fn try_compute_world_transforms_into(
        &self,
        locals: &[AuthoredTransform],
        output: &mut WorldTransforms,
        scratch: &mut WorldTransformScratch,
        fitted_parent: Option<Mat4>,
        cancellation: Option<&CancellationToken>,
    ) -> Result<(), SceneFitError> {
        let worlds = &mut output.0;
        worlds.clear();
        worlds.try_reserve_exact(self.nodes.len())?;
        worlds.resize(self.nodes.len(), Mat4::IDENTITY);
        self.walk_world_nodes(
            scratch,
            fitted_parent.is_some(),
            cancellation,
            |id, parent, node| {
                let local = locals
                    .get(id.index())
                    .copied()
                    .unwrap_or(node.transform)
                    .to_matrix();
                let parent_world = parent
                    .map(|parent| worlds[parent.index()])
                    .or(fitted_parent);
                let world = parent_world.map_or(local, |parent| parent * local);
                if fitted_parent.is_some()
                    && (!world.is_affine()
                        || !world.is_finite()
                        || node.rigid_body.is_some()
                            && !crate::physics::valid_rigid_body_transform(world))
                {
                    return Err(SceneFitError::Unrepresentable);
                }
                worlds[id.index()] = world;
                Ok(())
            },
        )
    }

    fn walk_world_nodes(
        &self,
        scratch: &mut WorldTransformScratch,
        strict: bool,
        cancellation: Option<&CancellationToken>,
        mut visit: impl FnMut(NodeId, Option<NodeId>, &Node) -> Result<(), SceneFitError>,
    ) -> Result<(), SceneFitError> {
        scratch.visited.clear();
        scratch.visited.try_reserve_exact(self.nodes.len())?;
        scratch.visited.resize(self.nodes.len(), false);
        scratch.pending.clear();
        scratch.pending.try_reserve_exact(self.roots.len())?;
        scratch
            .pending
            .extend(self.roots.iter().rev().map(|&id| (id, None)));
        let mut steps = 0;
        while let Some((id, parent)) = scratch.pending.pop() {
            fit::checkpoint(cancellation, steps)?;
            steps += 1;
            let Some(node) = self.node(id) else {
                if strict {
                    return Err(SceneFitError::Unrepresentable);
                }
                continue;
            };
            if std::mem::replace(&mut scratch.visited[id.index()], true) {
                if strict {
                    return Err(SceneFitError::Unrepresentable);
                }
                continue;
            }
            if strict && node.parent != parent {
                return Err(SceneFitError::Unrepresentable);
            }
            visit(id, parent, node)?;
            scratch.pending.try_reserve(node.children.len())?;
            scratch
                .pending
                .extend(node.children.iter().rev().map(|&child| (child, Some(id))));
        }
        if strict && steps != self.nodes.len() {
            return Err(SceneFitError::Unrepresentable);
        }
        Ok(())
    }

    /// Iterates over placements in mesh-instance order, then local transform order.
    /// A missing transform list places the mesh once. An empty list places it zero times.
    /// Instances with invalid node or mesh references are skipped.
    pub fn placements<'a>(
        &'a self,
        worlds: &'a WorldTransforms,
    ) -> impl Iterator<Item = ScenePlacement> + 'a {
        self.mesh_instances_iter()
            .flat_map(move |(id, _)| self.instance_placements(id, worlds))
    }

    /// Iterates over the placements of one mesh instance in local transform order.
    /// An invalid instance or an invalid node or mesh reference produces no placements.
    pub fn instance_placements<'a>(
        &'a self,
        id: MeshInstanceId,
        worlds: &'a WorldTransforms,
    ) -> impl Iterator<Item = ScenePlacement> + 'a {
        let source = self.mesh_instance(id).and_then(|instance| {
            self.mesh(instance.mesh)?;
            self.node(instance.node)?;
            Some((instance, worlds.get(instance.node)?))
        });
        source.into_iter().flat_map(move |(instance, world)| {
            let transforms = instance.instance_transforms.as_deref();
            transforms
                .into_iter()
                .flatten()
                .map(Some)
                .chain(transforms.is_none().then_some(None))
                .map(move |local| ScenePlacement {
                    mesh: instance.mesh,
                    node: Some(instance.node),
                    instance: Some(id),
                    transform: local.map_or(world, |local| world * local.to_matrix()),
                })
        })
    }

    /// Iterates over the double-precision world matrices for one mesh instance.
    /// Pass the node matrices from [`Self::compute_world_transforms_f64`]. The placement order
    /// and rules for empty lists or invalid references match [`Self::instance_placements`].
    pub fn instance_transforms_f64<'a>(
        &'a self,
        id: MeshInstanceId,
        worlds: &'a [[[f64; 4]; 4]],
    ) -> impl Iterator<Item = [[f64; 4]; 4]> + 'a {
        let source = self.mesh_instance(id).and_then(|instance| {
            self.mesh(instance.mesh)?;
            self.node(instance.node)?;
            Some((instance, *worlds.get(instance.node.index())?))
        });
        source.into_iter().flat_map(|(instance, world)| {
            let transforms = instance.instance_transforms.as_deref();
            transforms
                .into_iter()
                .flatten()
                .map(Some)
                .chain(transforms.is_none().then_some(None))
                .map(move |local| {
                    local.map_or(world, |&local| {
                        compose_affine_f64(world, AuthoredTransform64::from(local).to_matrix_f64())
                    })
                })
        })
    }

    /// Iterates over explicit placements, then unreferenced meshes at identity in mesh arena order.
    /// Explicitly empty placement lists still count as references to their mesh.
    pub fn placements_with_unplaced<'a>(
        &'a self,
        worlds: &'a WorldTransforms,
    ) -> impl Iterator<Item = ScenePlacement> + 'a {
        let mut placed = vec![false; self.meshes.len()];
        for instance in &self.mesh_instances {
            if let Some(placed) = placed.get_mut(instance.mesh.index()) {
                *placed = true;
            }
        }
        self.placements(worlds)
            .chain(
                self.meshes_iter()
                    .zip(placed)
                    .filter_map(|((mesh, _), placed)| {
                        (!placed).then_some(ScenePlacement {
                            mesh,
                            node: None,
                            instance: None,
                            transform: Mat4::IDENTITY,
                        })
                    }),
            )
    }

    /// Checks the scene with cooperative cancellation and borrows it as a validated scene.
    ///
    /// Returns [`ValidationError::Cancelled`] if cancellation is observed before or during
    /// validation. Otherwise, this performs the same checks as [`Self::validate`].
    pub fn validate_with_cancellation(
        &self,
        token: &CancellationToken,
    ) -> Result<Validated<&Self>, ValidationError> {
        self.validate_scene(false, Some(token))?;
        Ok(Validated(self))
    }

    /// Runs [`Self::validate`] and consumes the scene to produce a read-only wrapper on success.
    ///
    /// To continue editing a validated scene, recover it with [`Validated::into_inner`].
    pub fn into_validated(self) -> Result<Validated<Self>, ValidationError> {
        self.validate()?;
        Ok(Validated(self))
    }
}

/// Read-only proof that the contained scene passed structural validation.
/// Deserialize a [`Scene`] and validate it again to obtain a new proof.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct Validated<T>(T);

impl<T> Validated<T> {
    /// Consumes the read-only wrapper and returns the owned value for editing.
    pub fn into_inner(self) -> T {
        self.0
    }
}

impl<T> AsRef<T> for Validated<T> {
    fn as_ref(&self) -> &T {
        &self.0
    }
}

impl<T> Deref for Validated<T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl TryFrom<Scene> for Validated<Scene> {
    type Error = ValidationError;

    fn try_from(scene: Scene) -> Result<Self, Self::Error> {
        scene.into_validated()
    }
}

impl From<Validated<Scene>> for Scene {
    fn from(scene: Validated<Scene>) -> Self {
        scene.into_inner()
    }
}
