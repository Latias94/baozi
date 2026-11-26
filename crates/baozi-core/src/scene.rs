use std::ops::{Deref, Index, IndexMut};

use crate::{
    Aabb, AnimationClip, AnimationClipId, Camera, CameraId, Image, ImageId, Light, LightId,
    LogicalMesh, Mat4, Material, MaterialId, MeshId, MeshInstance, MeshInstanceId, MetadataMap,
    Node, NodeId, Primitive, Sampler, SamplerId, SceneSpace, Skin, SkinId, Texture, TextureId,
    ValidationError,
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
    ($get:ident, $field:ident, $id:ty, $value:ty) => {
        impl Scene {
            pub fn $get(&self, id: $id) -> Option<&$value> {
                self.$field.get(id.index())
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

arena!(node, nodes, NodeId, Node);
arena!(mesh, meshes, MeshId, LogicalMesh);
arena!(mesh_instance, mesh_instances, MeshInstanceId, MeshInstance);
arena!(material, materials, MaterialId, Material);
arena!(image, images, ImageId, Image);
arena!(sampler, samplers, SamplerId, Sampler);
arena!(texture, textures, TextureId, Texture);
arena!(skin, skins, SkinId, Skin);
arena!(camera, cameras, CameraId, Camera);
arena!(light, lights, LightId, Light);
arena!(animation, animations, AnimationClipId, AnimationClip);

impl Scene {
    /// Computes local-to-world transforms in node arena order without recursing on the hierarchy.
    /// Unreachable nodes in an invalid scene keep their identity entries.
    pub fn compute_world_transforms(&self) -> Vec<Mat4> {
        let mut worlds = vec![Mat4::IDENTITY; self.nodes.len()];
        let mut visited = vec![false; self.nodes.len()];
        let mut pending = self.roots.clone();
        while let Some(id) = pending.pop() {
            let Some(node) = self.node(id) else { continue };
            if std::mem::replace(&mut visited[id.index()], true) {
                continue;
            }
            let parent = node.parent.and_then(|parent| worlds.get(parent.index()));
            let local = node.transform.to_matrix();
            worlds[id.index()] = parent.map_or(local, |parent| parent.mul_mat4(local));
            pending.extend_from_slice(&node.children);
        }
        worlds
    }

    /// Computes the bounds of authored positions in their base-pose placements.
    /// A scene without instances uses mesh-local positions. Skinning and morph evaluation are
    /// independent of this query.
    pub fn compute_bounds(&self) -> Option<Aabb> {
        let mut extrema = None;
        if self.mesh_instances.is_empty() {
            for primitive in self.meshes.iter().flat_map(|mesh| &mesh.primitives) {
                extend_bounds(&mut extrema, primitive, Mat4::IDENTITY);
            }
        } else {
            let worlds = self.compute_world_transforms();
            for instance in &self.mesh_instances {
                if let (Some(mesh), Some(&world)) =
                    (self.mesh(instance.mesh), worlds.get(instance.node.index()))
                {
                    for primitive in &mesh.primitives {
                        extend_bounds(&mut extrema, primitive, world);
                    }
                }
            }
        }
        extrema.map(|(min, max)| Aabb {
            min: min.map(round_down).into(),
            max: max.map(round_up).into(),
        })
    }

    pub fn into_validated(self) -> Result<Validated<Self>, ValidationError> {
        self.validate()?;
        Ok(Validated(self))
    }
}

fn extend_bounds(extrema: &mut Option<([f64; 3], [f64; 3])>, primitive: &Primitive, world: Mat4) {
    for vertex in 0..primitive.positions.len() {
        let point = world.transform_point3_f64(primitive.positions.get_f64(vertex));
        if !point.iter().all(|value| value.is_finite()) {
            continue;
        }
        let (min, max) = extrema.get_or_insert((point, point));
        for lane in 0..3 {
            min[lane] = min[lane].min(point[lane]);
            max[lane] = max[lane].max(point[lane]);
        }
    }
}

fn round_down(value: f64) -> f32 {
    let rounded = value as f32;
    if f64::from(rounded) > value {
        rounded.next_down()
    } else {
        rounded
    }
}

fn round_up(value: f64) -> f32 {
    let rounded = value as f32;
    if f64::from(rounded) < value {
        rounded.next_up()
    } else {
        rounded
    }
}

/// Read-only proof that the contained scene passed structural validation.
#[derive(Debug, Clone, PartialEq)]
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
