use std::collections::{HashMap, hash_map::Entry};

use baozi_core::{
    Aabb, AnimationTarget, Mat4, MeshId, MeshInstanceId, Node, NodeId, Primitive, Scene,
    TangentBasis,
};

use super::normals::{cross, dot, to_f32, unit};
use super::scene_references::vrm_ids;
use super::space::{map_positions, reverse_winding};
use super::vertex_map::{filled, reserved};
use crate::{PassContext, PostProcessError, PostProcessPass};

/// Bakes static mesh placements into world-space geometry.
/// Baked instances keep their IDs and move to an identity root. The authored hierarchy
/// still supplies placement for cameras, lights, skins, VRM node subtrees, and animated,
/// morphed, or explicitly instanced meshes.
#[derive(Debug, Clone, Copy, Default)]
pub struct PreTransformVertices;

impl PostProcessPass for PreTransformVertices {
    fn name(&self) -> &'static str {
        "pre_transform_vertices"
    }

    fn run(&self, scene: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        ctx.check_cancelled()?;
        if scene.mesh_instances.is_empty() {
            return Ok(());
        }
        let Some(protected) = protected_nodes(scene, ctx)? else {
            ctx.warn(
                self.name(),
                "opaque animation targets may change mesh placement; skipped static baking",
            );
            return Ok(());
        };
        let worlds = scene.compute_world_transforms();
        let deformable: Vec<_> = scene
            .meshes
            .iter()
            .map(|mesh| {
                !mesh.morph_targets.is_empty()
                    || !mesh.default_morph_weights.is_empty()
                    || mesh
                        .primitives
                        .iter()
                        .any(|p| p.influences.is_some() || !p.morph_deltas.is_empty())
            })
            .collect();

        let arena_index = |index| {
            u32::try_from(index)
                .map_err(|_| PostProcessError::invalid("scene arena exceeds u32 indices"))
        };
        let mut retained = filled(scene.meshes.len(), false)?;
        let mut placements = filled(scene.mesh_instances.len(), None)?;
        let mut by_transform = HashMap::new();
        let mut variants = Vec::new();
        for (index, instance) in scene.mesh_instances.iter().enumerate() {
            ctx.check_cancelled()?;
            let mesh = scene
                .mesh(instance.mesh)
                .ok_or_else(|| PostProcessError::invalid("mesh instance has an invalid mesh ID"))?;
            let world = *worlds
                .get(instance.node.index())
                .ok_or_else(|| PostProcessError::invalid("mesh instance has an invalid node ID"))?;
            let original = instance.mesh.index();
            if world == Mat4::IDENTITY
                || protected[instance.node.index()]
                || instance.skin.is_some()
                || instance.morph_weights.is_some()
                || instance.instance_transforms.is_some()
                || deformable[original]
            {
                retained[original] = true;
                continue;
            }

            let key = (
                instance.mesh,
                world.columns.map(|column| column.map(f32::to_bits)),
            );
            let variant = match by_transform.entry(key) {
                Entry::Occupied(entry) => *entry.get(),
                Entry::Vacant(entry) => {
                    let Some(transform) = BakeTransform::new(world) else {
                        ctx.warn(self.name(), format!("mesh instance {index} has no finite, invertible affine world transform"));
                        retained[original] = true;
                        continue;
                    };
                    let mut mesh = mesh.clone();
                    for primitive in &mut mesh.primitives {
                        ctx.check_cancelled()?;
                        transform.primitive(primitive, ctx)?;
                    }
                    variants.push((instance.mesh, mesh));
                    *entry.insert(variants.len() - 1)
                }
            };
            placements[index] = Some(variant);
        }
        if variants.is_empty() {
            return Ok(());
        }

        // Reuse the original mesh ID when every placement uses baked geometry. A mesh
        // still used by a preserved instance keeps its original vertex data and ID.
        let mut mesh_count = scene.meshes.len();
        let mut mesh_ids = reserved(variants.len())?;
        for (source, _) in &variants {
            let id = if std::mem::replace(&mut retained[source.index()], true) {
                let id = MeshId(arena_index(mesh_count)?);
                mesh_count += 1;
                id
            } else {
                *source
            };
            mesh_ids.push(id);
        }
        let root = NodeId(arena_index(scene.nodes.len())?);
        let mut baked_instances = Vec::new();
        for (index, placement) in placements.iter().enumerate() {
            if placement.is_some() {
                baked_instances.push(MeshInstanceId(arena_index(index)?));
            }
        }
        scene.meshes.try_reserve(mesh_count - scene.meshes.len())?;
        scene.nodes.try_reserve(1)?;
        scene.roots.try_reserve(1)?;
        ctx.check_cancelled()?;

        for ((_, mesh), id) in variants.into_iter().zip(&mesh_ids) {
            if id.index() == scene.meshes.len() {
                scene.meshes.push(mesh);
            } else {
                scene[*id] = mesh;
            }
        }
        for node in &mut scene.nodes {
            node.mesh_instances
                .retain(|id| placements.get(id.index()).is_none_or(Option::is_none));
        }
        for &id in &baked_instances {
            let instance = &mut scene[id];
            instance.mesh = mesh_ids[placements[id.index()].expect("baked instance has a mesh")];
            instance.node = root;
        }
        scene.nodes.push(Node {
            mesh_instances: baked_instances,
            ..Node::default()
        });
        scene.roots.push(root);
        Ok(())
    }
}

fn protected_nodes(
    scene: &Scene,
    ctx: &PassContext<'_>,
) -> Result<Option<Vec<bool>>, PostProcessError> {
    let mut protected = filled(scene.nodes.len(), false)?;
    let mut pending = Vec::new();
    for channel in scene.animations.iter().flat_map(|clip| &clip.channels) {
        match channel.target {
            AnimationTarget::NodeTranslation(node)
            | AnimationTarget::NodeRotation(node)
            | AnimationTarget::NodeEulerRotation { node, .. }
            | AnimationTarget::NodeScale(node) => pending.push(node),
            AnimationTarget::Pointer(_) => return Ok(None),
            AnimationTarget::MeshInstanceMorphWeights(_)
            | AnimationTarget::SparseMorphWeight { .. } => {}
        }
    }
    for skin in &scene.skins {
        pending.extend(skin.joints.iter().copied());
        pending.extend(skin.skeleton);
    }
    pending.extend(
        vrm_ids(&scene.metadata, "nodes")
            .map(NodeId)
            .filter(|id| id.index() < scene.nodes.len()),
    );
    while let Some(id) = pending.pop() {
        ctx.check_cancelled()?;
        let node = scene.node(id).ok_or_else(|| {
            PostProcessError::invalid("protected subtree references an invalid node ID")
        })?;
        if !std::mem::replace(&mut protected[id.index()], true) {
            pending.extend_from_slice(&node.children);
        }
    }
    Ok(Some(protected))
}

struct BakeTransform {
    world: Mat4,
    linear: [[f64; 3]; 3],
    normal: [[f64; 3]; 3],
    reflected: bool,
}

impl BakeTransform {
    fn new(world: Mat4) -> Option<Self> {
        if !world.is_affine() || !world.is_finite() {
            return None;
        }
        let [a, b, c, _] = world.columns.map(|[x, y, z, _]| [x, y, z].map(f64::from));
        let cofactors = [cross(b, c), cross(c, a), cross(a, b)];
        let determinant = dot(a, cofactors[0]);
        if determinant == 0.0 {
            return None;
        }
        // Normalization cancels the positive magnitude of the inverse determinant.
        let normal = cofactors.map(|column| column.map(|lane| lane * determinant.signum()));
        Some(Self {
            world,
            linear: [a, b, c],
            normal,
            reflected: determinant < 0.0,
        })
    }

    fn primitive(
        &self,
        primitive: &mut Primitive,
        ctx: &PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        let refresh_bounds = primitive.bounds.is_some();
        let mut extrema: Option<([f64; 3], [f64; 3])> = None;
        map_positions(&mut primitive.positions, ctx, |point| {
            let point = self.world.transform_point3_f64(point);
            if refresh_bounds && point.into_iter().all(f64::is_finite) {
                let (min, max) = extrema.get_or_insert((point, point));
                for lane in 0..3 {
                    min[lane] = min[lane].min(point[lane]);
                    max[lane] = max[lane].max(point[lane]);
                }
            }
            point
        })?;
        primitive.bounds = extrema.and_then(|(min, max)| Aabb::try_from_f64_extrema(min, max));

        if let Some(normals) = &mut primitive.normals {
            for normal in &mut normals.values {
                *normal = unit_direction(self.normal, *normal);
            }
        }
        if let Some(tangents) = &mut primitive.tangents {
            let reverse_sign = self.reflected && tangents.basis != TangentBasis::Unknown;
            for [x, y, z, w] in &mut tangents.values {
                [*x, *y, *z] = unit_direction(self.linear, [*x, *y, *z]);
                if reverse_sign {
                    *w = -*w;
                }
            }
        }
        if let Some(bitangents) = &mut primitive.bitangents {
            for bitangent in &mut bitangents.values {
                *bitangent = unit_direction(self.linear, *bitangent);
            }
        }
        if self.reflected {
            reverse_winding(primitive, ctx)?;
        }
        Ok(())
    }
}

fn unit_direction([a, b, c]: [[f64; 3]; 3], direction: [f32; 3]) -> [f32; 3] {
    let [x, y, z] = direction.map(f64::from);
    unit(std::array::from_fn(|i| a[i] * x + b[i] * y + c[i] * z)).map_or([0.0; 3], to_f32)
}

#[cfg(test)]
mod tests {
    use baozi_core::{
        AttributeDomain, AuthoredTransform, LogicalMesh, MeshInstance, MetadataMap, MetadataValue,
        Quat, TangentAttribute, TopologyKind, Vec3,
    };

    use super::*;

    #[test]
    fn preserves_vrm_placements_and_unknown_tangent_w() {
        let reflected = AuthoredTransform::Trs {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::new(-1.0, 1.0, 1.0),
        };
        let mut scene = Scene {
            roots: vec![NodeId(0), NodeId(2)],
            nodes: vec![
                Node {
                    children: vec![NodeId(1)],
                    transform: reflected,
                    mesh_instances: vec![MeshInstanceId(0)],
                    ..Default::default()
                },
                Node {
                    parent: Some(NodeId(0)),
                    mesh_instances: vec![MeshInstanceId(1)],
                    ..Default::default()
                },
                Node {
                    transform: reflected,
                    mesh_instances: vec![MeshInstanceId(2)],
                    ..Default::default()
                },
            ],
            mesh_instances: (0..3)
                .map(|id| MeshInstance {
                    node: NodeId(id),
                    mesh: MeshId(0),
                    skin: None,
                    morph_weights: None,
                    instance_transforms: None,
                    metadata: MetadataMap::new(),
                })
                .collect(),
            meshes: vec![LogicalMesh {
                primitives: vec![Primitive {
                    tangents: Some(TangentAttribute {
                        domain: AttributeDomain::Vertex,
                        values: vec![[1.0, 0.0, 0.0, 0.25]; 3],
                        basis: TangentBasis::Unknown,
                    }),
                    ..Primitive::new(
                        TopologyKind::Triangles,
                        vec![[0.0_f32; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
                    )
                }],
                ..Default::default()
            }],
            metadata: MetadataMap::from([(
                "vrm".into(),
                MetadataValue::Map(MetadataMap::from([(
                    "projection".into(),
                    MetadataValue::Map(MetadataMap::from([(
                        "nodes".into(),
                        MetadataValue::Map(MetadataMap::from([(
                            "42".into(),
                            MetadataValue::Uint(0),
                        )])),
                    )])),
                )])),
            )]),
            ..Default::default()
        };

        let original = scene.clone();
        PreTransformVertices
            .run(&mut scene, &mut PassContext::default())
            .unwrap();

        scene.validate().unwrap();
        assert_eq!(scene.metadata, original.metadata);
        assert_eq!(scene.mesh_instances[..2], original.mesh_instances[..2]);
        assert_eq!(scene[MeshId(0)], original[MeshId(0)]);
        let baked = &scene[MeshInstanceId(2)];
        assert_eq!(baked.node, NodeId(3));
        let tangents = scene[baked.mesh].primitives[0].tangents.as_ref().unwrap();
        assert_eq!(tangents.basis, TangentBasis::Unknown);
        assert_eq!(tangents.values, [[-1.0, 0.0, 0.0, 0.25]; 3]);
    }
}
