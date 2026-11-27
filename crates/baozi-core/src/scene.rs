use std::ops::{Deref, Index, IndexMut};

use crate::{
    Aabb, AnimationClip, AnimationClipId, Camera, CameraId, Image, ImageId, Light, LightId,
    LogicalMesh, Mat4, Material, MaterialId, MaterialVariant, MaterialVariantId, MeshId,
    MeshInstance, MeshInstanceId, MetadataMap, Node, NodeId, Sampler, SamplerId, SceneSpace, Skin,
    SkinId, Texture, TextureId, ValidationError,
};

/// Editable scene arenas. IDs are indices into their corresponding arenas.
#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Scene {
    pub name: Option<String>,
    pub space: SceneSpace,
    pub roots: Vec<NodeId>,
    pub nodes: Vec<Node>,
    pub meshes: Vec<LogicalMesh>,
    pub mesh_instances: Vec<MeshInstance>,
    pub materials: Vec<Material>,
    /// Scene-wide choices referenced by primitive material overrides.
    #[cfg_attr(feature = "serde", serde(default))]
    pub material_variants: Vec<MaterialVariant>,
    pub images: Vec<Image>,
    pub samplers: Vec<Sampler>,
    pub textures: Vec<Texture>,
    pub skins: Vec<Skin>,
    pub cameras: Vec<Camera>,
    pub lights: Vec<Light>,
    pub animations: Vec<AnimationClip>,
    pub metadata: MetadataMap,
}

macro_rules! arena {
    ($get:ident, $get_mut:ident, $field:ident, $id:ty, $value:ty) => {
        impl Scene {
            pub fn $get(&self, id: $id) -> Option<&$value> {
                self.$field.get(id.index())
            }

            pub fn $get_mut(&mut self, id: $id) -> Option<&mut $value> {
                self.$field.get_mut(id.index())
            }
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

arena!(node, node_mut, nodes, NodeId, Node);
arena!(mesh, mesh_mut, meshes, MeshId, LogicalMesh);
arena!(
    mesh_instance,
    mesh_instance_mut,
    mesh_instances,
    MeshInstanceId,
    MeshInstance
);
arena!(material, material_mut, materials, MaterialId, Material);
arena!(
    material_variant,
    material_variant_mut,
    material_variants,
    MaterialVariantId,
    MaterialVariant
);
arena!(image, image_mut, images, ImageId, Image);
arena!(sampler, sampler_mut, samplers, SamplerId, Sampler);
arena!(texture, texture_mut, textures, TextureId, Texture);
arena!(skin, skin_mut, skins, SkinId, Skin);
arena!(camera, camera_mut, cameras, CameraId, Camera);
arena!(light, light_mut, lights, LightId, Light);
arena!(
    animation,
    animation_mut,
    animations,
    AnimationClipId,
    AnimationClip
);

impl Scene {
    /// Computes local-to-world transforms in node arena order without recursing on the hierarchy.
    /// Visits `roots` and `children` depth-first in their listed order, using the first path
    /// to each node.
    /// Unreachable nodes in an invalid scene keep their identity entries.
    pub fn compute_world_transforms(&self) -> Vec<Mat4> {
        let mut worlds = vec![Mat4::IDENTITY; self.nodes.len()];
        let mut visited = vec![false; self.nodes.len()];
        let mut pending: Vec<(NodeId, Option<Mat4>)> =
            self.roots.iter().rev().map(|&id| (id, None)).collect();
        while let Some((id, parent)) = pending.pop() {
            let Some(node) = self.node(id) else { continue };
            if std::mem::replace(&mut visited[id.index()], true) {
                continue;
            }
            let local = node.transform.to_matrix();
            let world = parent.map_or(local, |parent| parent.mul_mat4(local));
            worlds[id.index()] = world;
            pending.extend(
                node.children
                    .iter()
                    .rev()
                    .map(|&child| (child, Some(world))),
            );
        }
        worlds
    }

    /// Computes the bounds of authored positions in their base-pose placements.
    /// A scene without mesh instance records uses mesh-local positions. Explicitly empty placement
    /// lists contribute no geometry. Skinning and morph evaluation are independent of this query.
    /// Returns `None` for empty geometry, any non-finite transformed position, or bounds outside
    /// the finite `f32` range.
    pub fn compute_bounds(&self) -> Option<Aabb> {
        let mut extrema = None;
        if self.mesh_instances.is_empty() {
            for mesh in &self.meshes {
                extend_bounds(&mut extrema, mesh, Mat4::IDENTITY)?;
            }
        } else {
            let worlds = self.compute_world_transforms();
            for instance in &self.mesh_instances {
                if let (Some(mesh), Some(&world)) =
                    (self.mesh(instance.mesh), worlds.get(instance.node.index()))
                {
                    match &instance.instance_transforms {
                        None => extend_bounds(&mut extrema, mesh, world)?,
                        Some(transforms) => {
                            for transform in transforms {
                                let placement = world.mul_mat4(transform.to_matrix());
                                extend_bounds(&mut extrema, mesh, placement)?;
                            }
                        }
                    }
                }
            }
        }
        extrema.and_then(|(min, max)| Aabb::try_from_f64_extrema(min, max))
    }

    pub fn into_validated(self) -> Result<Validated<Self>, ValidationError> {
        self.validate()?;
        Ok(Validated(self))
    }
}

fn extend_bounds(
    extrema: &mut Option<([f64; 3], [f64; 3])>,
    mesh: &LogicalMesh,
    world: Mat4,
) -> Option<()> {
    for primitive in &mesh.primitives {
        for vertex in 0..primitive.positions.len() {
            let point = world.transform_point3_f64(primitive.positions.get_f64(vertex));
            if !point.iter().all(|value| value.is_finite()) {
                return None;
            }
            let (min, max) = extrema.get_or_insert((point, point));
            for lane in 0..3 {
                min[lane] = min[lane].min(point[lane]);
                max[lane] = max[lane].max(point[lane]);
            }
        }
    }
    Some(())
}

/// Read-only proof that the contained scene passed structural validation.
/// Deserialize a [`Scene`] and validate it again to obtain a new proof.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct Validated<T>(T);

impl<T> Validated<T> {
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
