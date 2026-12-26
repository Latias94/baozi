use std::collections::HashMap;

use baozi_core::{
    Aabb, AnimationTarget, LogicalMesh, Mat4, MeshId, MeshInstanceId, Node, NodeId,
    NormalTransform, Primitive, Scene, TangentBasis, TextureRole, Vec3,
    physics::robotics_geometry_parent,
};

use super::normals::{dot, to_f32, unit};
use super::scene_references::{is_pinned, node_pointer, vrm_nodes};
use super::space::{map_positions, map_rows, reverse_winding};
use super::topology::checkpoint;
use super::vertex_map::{filled, reserved};
use crate::{ArenaEdit, PassContext, PostProcessError, PostProcessPass};

/// Bakes static mesh placements into world-space geometry.
/// Baked instances keep their IDs and move to an identity root. The authored hierarchy
/// still supplies placement for cameras, lights, skins, VRM, and pinned or hidden subtrees.
/// Meshes affected by transform or visibility animation, morphing, or explicit instancing
/// keep their authored placements. Meshes with material lengths also keep their placements
/// when the transform may change those lengths.
/// Rigid bodies, articulated links, and nodes with explicit collision geometry or filters keep
/// their mesh attachments in their link frames.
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
        let Some(protected) = protected_nodes(scene, true, ctx)? else {
            ctx.warn(
                self.name(),
                "opaque animation targets may change mesh placement; skipped static baking",
            );
            return Ok(());
        };
        let worlds = scene.compute_world_transforms();
        let deformable = deformable_meshes(scene, ctx)?;
        let material_lengths = mesh_local_material_lengths(scene, ctx)?;

        let arena_index = |index| {
            u32::try_from(index)
                .map_err(|_| PostProcessError::invalid("scene arena exceeds u32 indices"))
        };
        let mut placements = filled(scene.mesh_instances.len(), None)?;
        let mut meshes = BakedMeshes::new(scene.meshes.len())?;
        for (index, instance) in scene.mesh_instances.iter().enumerate() {
            ctx.check_cancelled()?;
            scene
                .mesh(instance.mesh)
                .ok_or_else(|| PostProcessError::invalid("mesh instance has an invalid mesh ID"))?;
            let world = worlds
                .get(instance.node)
                .ok_or_else(|| PostProcessError::invalid("mesh instance has an invalid node ID"))?;
            let original = instance.mesh.index();
            if world == Mat4::IDENTITY
                || protected[instance.node.index()]
                || instance.skin.is_some()
                || instance.morph_weights.is_some()
                || instance.instance_transforms.is_some()
                || deformable[original]
                || material_lengths[original] && !preserves_lengths(world)
            {
                meshes.retain(instance.mesh);
                continue;
            }

            let Some(variant) = meshes.stage(instance.mesh, world, false, ctx)? else {
                ctx.warn(
                    self.name(),
                    format!(
                        "mesh instance {index} has no finite, invertible affine world transform"
                    ),
                );
                meshes.retain(instance.mesh);
                continue;
            };
            placements[index] = Some(variant);
        }
        if meshes.variants.is_empty() {
            return Ok(());
        }

        let meshes = meshes.prepare(scene, ctx)?;
        let root = NodeId(arena_index(scene.nodes.len())?);
        let mut baked_instances = reserved(placements.len())?;
        for (index, placement) in placements.iter().enumerate() {
            if placement.is_some() {
                baked_instances.push(MeshInstanceId(arena_index(index)?));
            }
        }
        scene.nodes.try_reserve(1)?;
        scene.roots.try_reserve(1)?;
        ctx.check_cancelled()?;

        let mesh_ids = meshes.commit(scene, ctx);
        for node in &mut scene.nodes {
            node.mesh_instances
                .retain(|id| placements.get(id.index()).is_none_or(Option::is_none));
        }
        for &id in &baked_instances {
            let instance = &mut scene[id];
            instance.mesh = mesh_ids[placements[id.index()].expect("baked instance has a mesh")];
            instance.node = root;
        }
        let mut node = Node::new();
        node.mesh_instances = baked_instances;
        scene.nodes.push(node);
        scene.roots.push(root);
        Ok(())
    }
}

type BakeKey = (MeshId, [[u32; 4]; 4]);

pub(super) struct BakedMeshes {
    retained: Vec<bool>,
    by_transform: HashMap<BakeKey, usize>,
    variants: Vec<(MeshId, BakeTransform)>,
}

impl BakedMeshes {
    pub(super) fn new(mesh_count: usize) -> Result<Self, PostProcessError> {
        Ok(Self {
            retained: filled(mesh_count, false)?,
            by_transform: HashMap::new(),
            variants: Vec::new(),
        })
    }

    pub(super) fn retain(&mut self, mesh: MeshId) {
        self.retained[mesh.index()] = true;
    }

    pub(super) fn stage(
        &mut self,
        id: MeshId,
        world: Mat4,
        allow_singular: bool,
        ctx: &PassContext<'_>,
    ) -> Result<Option<usize>, PostProcessError> {
        let key = (
            id,
            world
                .columns
                .map(|column| column.map(|value| if value == 0.0 { 0 } else { value.to_bits() })),
        );
        if let Some(&variant) = self.by_transform.get(&key) {
            return Ok(Some(variant));
        }
        let Some(transform) = BakeTransform::new(world, allow_singular) else {
            return Ok(None);
        };

        self.variants.try_reserve(1)?;
        self.by_transform.try_reserve(1)?;
        ctx.check_cancelled()?;
        let variant = self.variants.len();
        self.variants.push((id, transform));
        self.by_transform.insert(key, variant);
        Ok(Some(variant))
    }

    // Wait until every retained placement is known. The first variant may reuse
    // the source slot, but all variants require a temporary clone before commit.
    pub(super) fn prepare(
        self,
        scene: &mut Scene,
        ctx: &PassContext<'_>,
    ) -> Result<PreparedMeshes, PostProcessError> {
        self.prepare_with_extra_memory(scene, 0, ctx)
    }

    pub(super) fn prepare_with_extra_memory(
        mut self,
        scene: &mut Scene,
        extra_memory_bytes: usize,
        ctx: &PassContext<'_>,
    ) -> Result<PreparedMeshes, PostProcessError> {
        let mut budget = ctx.budget();
        if budget.max_memory_bytes != usize::MAX {
            budget.max_memory_bytes = budget
                .max_memory_bytes
                .checked_sub(extra_memory_bytes)
                .ok_or_else(|| bake_limit("memory"))?;
        }
        let mut charge_existing = |mesh: &LogicalMesh| -> Result<(), PostProcessError> {
            for p in &mesh.primitives {
                ctx.check_cancelled()?;
                budget.max_vertices = budget
                    .max_vertices
                    .checked_sub(p.positions.len())
                    .ok_or_else(|| bake_limit("vertices"))?;
                budget.max_indices = budget
                    .max_indices
                    .checked_sub(p.corner_count())
                    .ok_or_else(|| bake_limit("indices"))?;
            }
            Ok(())
        };
        for mesh in &scene.meshes {
            charge_existing(mesh)?;
        }
        let mut ids = reserved(self.variants.len())?;
        let mut next = scene.meshes.len();
        for (source, transform) in &self.variants {
            ctx.check_cancelled()?;
            let mesh = &scene[*source];
            let reflected = transform.normal.is_reflected();
            let reuse_slot = !std::mem::replace(&mut self.retained[source.index()], true);
            let mut reverse_bytes = 0_usize;
            for p in &mesh.primitives {
                ctx.check_cancelled()?;
                let out_corners = baked_corner_count(p, reflected)?;
                if reuse_slot {
                    let growth = out_corners.saturating_sub(p.corner_count());
                    budget.max_indices = budget
                        .max_indices
                        .checked_sub(growth)
                        .ok_or_else(|| bake_limit("indices"))?;
                } else {
                    budget.max_vertices = budget
                        .max_vertices
                        .checked_sub(p.positions.len())
                        .ok_or_else(|| bake_limit("vertices"))?;
                    budget.max_indices = budget
                        .max_indices
                        .checked_sub(out_corners)
                        .ok_or_else(|| bake_limit("indices"))?;
                }
                if budget.max_memory_bytes != usize::MAX && reflected {
                    reverse_bytes = reverse_bytes
                        .checked_add(reverse_winding_scratch_bytes(p, out_corners)?)
                        .ok_or_else(|| bake_limit("memory"))?;
                }
            }
            if budget.max_memory_bytes != usize::MAX {
                let bytes = super::clone_bytes::mesh(mesh, &|| ctx.check_cancelled())?;
                budget.max_memory_bytes = budget
                    .max_memory_bytes
                    .checked_sub(bytes)
                    .and_then(|n| n.checked_sub(size_of::<LogicalMesh>()))
                    .and_then(|n| n.checked_sub(reverse_bytes))
                    .ok_or_else(|| bake_limit("memory"))?;
            }
            let id = if reuse_slot {
                *source
            } else {
                let id = MeshId::try_from(next)
                    .map_err(|_| PostProcessError::invalid("scene arena exceeds u32 indices"))?;
                next = next
                    .checked_add(1)
                    .ok_or_else(|| PostProcessError::invalid("mesh arena size overflows"))?;
                id
            };
            ids.push(id);
        }
        let mut origins = if ctx.arena_remap().is_some() && next > scene.meshes.len() {
            let mut list = reserved(next)?;
            list.extend((0..scene.meshes.len()).map(|index| Some(MeshId(index as u32))));
            Some(list)
        } else {
            None
        };
        let mut variants = reserved(ids.len())?;
        for ((source, transform), &id) in self.variants.into_iter().zip(&ids) {
            ctx.check_cancelled()?;
            let mut mesh = scene[source].clone();
            for primitive in &mut mesh.primitives {
                ctx.check_cancelled()?;
                transform.primitive(primitive, ctx)?;
            }
            if id != source
                && let Some(list) = &mut origins
            {
                list.push(Some(source));
            }
            variants.push((source, mesh));
        }
        scene.meshes.try_reserve_exact(next - scene.meshes.len())?;
        Ok(PreparedMeshes {
            ids,
            variants,
            origins,
        })
    }
}

fn bake_limit(resource: &str) -> PostProcessError {
    crate::PostProcessErrorKind::LimitExceeded(format!("mesh baking {resource} budget exceeded"))
        .into()
}

fn baked_corner_count(p: &Primitive, reflected: bool) -> Result<usize, PostProcessError> {
    if reflected
        && matches!(
            p.topology,
            baozi_core::TopologyKind::TriangleStrip | baozi_core::TopologyKind::TriangleFan
        )
        && p.corner_count() > 0
    {
        p.face_count()
            .checked_mul(3)
            .ok_or_else(|| PostProcessError::invalid("reversed index count overflows"))
    } else {
        Ok(p.corner_count())
    }
}

fn reverse_winding_scratch_bytes(
    p: &Primitive,
    out_corners: usize,
) -> Result<usize, PostProcessError> {
    use baozi_core::{AttributeDomain, TexcoordValues, TopologyKind};
    if out_corners == 0
        || !matches!(
            p.topology,
            TopologyKind::Triangles
                | TopologyKind::TriangleStrip
                | TopologyKind::TriangleFan
                | TopologyKind::Polygons
        )
    {
        return Ok(0);
    }
    let mut row_bytes = size_of::<usize>() + size_of::<u32>();
    if p.normals
        .as_ref()
        .is_some_and(|a| a.domain == AttributeDomain::Corner)
    {
        row_bytes += size_of::<[f32; 3]>();
    }
    if p.tangents
        .as_ref()
        .is_some_and(|a| a.domain == AttributeDomain::Corner)
    {
        row_bytes += size_of::<[f32; 4]>();
    }
    if p.bitangents
        .as_ref()
        .is_some_and(|a| a.domain == AttributeDomain::Corner)
    {
        row_bytes += size_of::<[f32; 3]>();
    }
    for channel in &p.texcoords {
        if channel.domain == AttributeDomain::Corner {
            row_bytes += match channel.values {
                TexcoordValues::Vec2(_) => size_of::<[f32; 2]>(),
                TexcoordValues::Vec3(_) => size_of::<[f32; 3]>(),
                _ => 0,
            };
        }
    }
    for channel in &p.colors {
        if channel.domain == AttributeDomain::Corner {
            row_bytes += size_of::<[f32; 4]>();
        }
    }
    for attr in &p.custom_attributes {
        if attr.domain == AttributeDomain::Corner && p.corner_count() > 0 {
            let elems_per_corner = attr.data.len() / p.corner_count();
            row_bytes = row_bytes.saturating_add(elems_per_corner.saturating_mul(size_of::<f64>()));
        }
    }
    out_corners
        .checked_mul(row_bytes)
        .ok_or_else(|| bake_limit("memory"))
}

pub(super) struct PreparedMeshes {
    pub(super) ids: Vec<MeshId>,
    variants: Vec<(MeshId, LogicalMesh)>,
    origins: Option<Vec<Option<MeshId>>>,
}

impl PreparedMeshes {
    pub(super) fn commit(self, scene: &mut Scene, ctx: &mut PassContext<'_>) -> Vec<MeshId> {
        for ((source, mut mesh), &id) in self.variants.into_iter().zip(&self.ids) {
            if id == source {
                scene[id] = mesh;
            } else {
                scene[source].source_index = None;
                mesh.source_index = None;
                scene.meshes.push(mesh);
            }
        }
        if let Some(origins) = self.origins {
            ctx.record_arena_edit(ArenaEdit::MeshOrigins(origins));
        }
        self.ids
    }
}

pub(super) fn deformable_meshes(
    scene: &Scene,
    ctx: &PassContext<'_>,
) -> Result<Vec<bool>, PostProcessError> {
    let mut deformable = reserved(scene.meshes.len())?;
    for (index, mesh) in scene.meshes.iter().enumerate() {
        checkpoint(Some(ctx), index)?;
        let mut needs_deformation =
            !mesh.morph_targets.is_empty() || !mesh.default_morph_weights.is_empty();
        if !needs_deformation {
            for (index, primitive) in mesh.primitives.iter().enumerate() {
                checkpoint(Some(ctx), index)?;
                if primitive.influences.is_some() || !primitive.morph_deltas.is_empty() {
                    needs_deformation = true;
                    break;
                }
            }
        }
        deformable.push(needs_deformation);
    }
    Ok(deformable)
}

pub(super) fn mesh_local_material_lengths(
    scene: &Scene,
    ctx: &PassContext<'_>,
) -> Result<Vec<bool>, PostProcessError> {
    let mut materials = reserved(scene.materials.len())?;
    for (index, material) in scene.materials.iter().enumerate() {
        checkpoint(Some(ctx), index)?;
        let mut has_length = material
            .volume
            .is_some_and(|volume| volume.thickness != 0.0);
        if !has_length {
            for (index, binding) in material.bindings.iter().enumerate() {
                checkpoint(Some(ctx), index)?;
                if binding.role == TextureRole::Displacement && binding.strength != 0.0 {
                    has_length = true;
                    break;
                }
            }
        }
        materials.push(has_length);
    }
    let mut meshes = reserved(scene.meshes.len())?;
    for (index, mesh) in scene.meshes.iter().enumerate() {
        checkpoint(Some(ctx), index)?;
        let mut has_length = false;
        'primitives: for (index, primitive) in mesh.primitives.iter().enumerate() {
            checkpoint(Some(ctx), index)?;
            let ids = primitive
                .material
                .into_iter()
                .chain(primitive.material_variants.iter().map(|&(_, id)| id));
            for (index, id) in ids.enumerate() {
                checkpoint(Some(ctx), index)?;
                if materials.get(id.index()).copied().unwrap_or(false) {
                    has_length = true;
                    break 'primitives;
                }
            }
        }
        meshes.push(has_length);
    }
    Ok(meshes)
}

pub(super) fn preserves_lengths(world: Mat4) -> bool {
    const GRAM_TOLERANCE: f64 = 4.0 * f32::EPSILON as f64;
    let [column_x, column_y, column_z, _] =
        world.columns.map(|[x, y, z, _]| [x, y, z].map(f64::from));
    let near_dot =
        |left, right, expected: f64| (dot(left, right) - expected).abs() <= GRAM_TOLERANCE;
    world.is_affine()
        && near_dot(column_x, column_x, 1.0)
        && near_dot(column_y, column_y, 1.0)
        && near_dot(column_z, column_z, 1.0)
        && near_dot(column_x, column_y, 0.0)
        && near_dot(column_x, column_z, 0.0)
        && near_dot(column_y, column_z, 0.0)
}

pub(super) fn protected_nodes(
    scene: &Scene,
    preserve_collision_owners: bool,
    ctx: &PassContext<'_>,
) -> Result<Option<Vec<bool>>, PostProcessError> {
    let mut protected = filled(scene.nodes.len(), false)?;
    let mut pending = Vec::new();
    for (index, channel) in scene
        .animations
        .iter()
        .flat_map(|clip| &clip.channels)
        .enumerate()
    {
        checkpoint(Some(ctx), index)?;
        let node = match &channel.target {
            AnimationTarget::NodeTranslation(node)
            | AnimationTarget::NodeRotation(node)
            | AnimationTarget::NodeEulerRotation { node, .. }
            | AnimationTarget::NodeScale(node) => *node,
            AnimationTarget::Pointer(path) => {
                let Some((_, node)) = node_pointer(path) else {
                    return Ok(None);
                };
                node
            }
            AnimationTarget::MeshInstanceMorphWeights(_)
            | AnimationTarget::SparseMorphWeight { .. } => continue,
            _ => return Ok(None),
        };
        pending.try_reserve(1)?;
        pending.push(node);
    }
    for skin in &scene.skins {
        pending.extend(skin.joints.iter().copied());
        pending.extend(skin.skeleton);
    }
    for (index, node) in vrm_nodes(scene).enumerate() {
        checkpoint(Some(ctx), index)?;
        pending.try_reserve(1)?;
        pending.push(node);
    }
    for &pair in &scene.collision_filter_pairs {
        ctx.check_cancelled()?;
        pending.try_reserve(pair.len())?;
        pending.extend(pair);
    }
    if preserve_collision_owners {
        for instance in &scene.mesh_instances {
            ctx.check_cancelled()?;
            if instance.collision_role.is_collision() {
                // Preserve the whole link, including its visual fallback and imported
                // robotics geometry children, so baking cannot change proxy selection.
                let owner = scene
                    .node(instance.node)
                    .and_then(robotics_geometry_parent)
                    .unwrap_or(instance.node);
                pending.try_reserve(1)?;
                pending.push(owner);
            }
        }
    }
    for (index, node) in scene.nodes.iter().enumerate() {
        checkpoint(Some(ctx), index)?;
        if !node.visible
            || node.rigid_body.is_some()
            || node.joint.is_some()
            || node.is_site
            || node.transform_pivot
            || is_pinned(&node.metadata)
        {
            pending.try_reserve(1)?;
            pending.push(
                NodeId::try_from(index)
                    .map_err(|_| PostProcessError::invalid("node arena exceeds u32 indices"))?,
            );
        }
        if let Some(parent) = node.parent.filter(|_| node.joint.is_some()) {
            pending.try_reserve(1)?;
            pending.push(parent);
        }
    }
    while let Some(id) = pending.pop() {
        ctx.check_cancelled()?;
        let node = scene.node(id).ok_or_else(|| {
            PostProcessError::invalid("protected subtree references an invalid node ID")
        })?;
        if !std::mem::replace(&mut protected[id.index()], true) {
            pending.try_reserve(node.children.len())?;
            pending.extend_from_slice(&node.children);
        }
    }
    Ok(Some(protected))
}

pub(super) struct BakeTransform {
    translation: [f64; 3],
    linear: [[f64; 3]; 3],
    normal: NormalTransform,
}

impl BakeTransform {
    pub(super) fn pure_translation(&self) -> Option<[f64; 3]> {
        (self.linear == [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]])
            .then_some(self.translation)
    }

    fn new(world: Mat4, allow_singular: bool) -> Option<Self> {
        if !world.is_affine() || !world.is_finite() {
            return None;
        }
        let [a, b, c, translation] = world.columns.map(|[x, y, z, _]| [x, y, z].map(f64::from));
        let normal = world.normal_transform()?;
        if !allow_singular && normal.is_singular() {
            return None;
        }
        Some(Self {
            translation,
            linear: [a, b, c],
            normal,
        })
    }

    pub(super) fn from_matrix_f64(columns: [[f64; 4]; 4]) -> Option<Self> {
        if columns.map(|column| column[3]) != [0.0, 0.0, 0.0, 1.0]
            || !columns.into_iter().flatten().all(f64::is_finite)
        {
            return None;
        }
        let [a, b, c, translation] = columns.map(|[x, y, z, _]| [x, y, z]);
        let mut matrix = Mat4::IDENTITY;
        for (column, [x, y, z]) in matrix.columns.iter_mut().zip([a, b, c]) {
            column[..3].copy_from_slice(&[x as f32, y as f32, z as f32]);
        }
        let normal = matrix.normal_transform()?;
        if normal.is_singular() {
            return None;
        }
        Some(Self {
            translation,
            linear: [a, b, c],
            normal,
        })
    }

    pub(super) fn primitive(
        &self,
        primitive: &mut Primitive,
        ctx: &PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        let refresh_bounds = primitive.bounds.is_some();
        let mut extrema: Option<([f64; 3], [f64; 3])> = None;
        let [a, b, c] = self.linear;
        map_positions(&mut primitive.positions, ctx, |[x, y, z]| {
            let point =
                std::array::from_fn(|i| a[i] * x + b[i] * y + c[i] * z + self.translation[i]);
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
            map_rows(&mut normals.values, ctx, |normal| {
                Ok(self
                    .normal
                    .transform(normal.into())
                    .unwrap_or(Vec3::ZERO)
                    .into())
            })?;
        }
        if let Some(tangents) = &mut primitive.tangents {
            let reverse_sign =
                self.normal.is_reflected() && tangents.basis != TangentBasis::Unknown;
            map_rows(&mut tangents.values, ctx, |[x, y, z, w]| {
                let [x, y, z] = unit_direction(self.linear, [x, y, z]);
                Ok([x, y, z, if reverse_sign { -w } else { w }])
            })?;
        }
        if let Some(bitangents) = &mut primitive.bitangents {
            map_rows(&mut bitangents.values, ctx, |bitangent| {
                Ok(unit_direction(self.linear, bitangent))
            })?;
        }
        if self.normal.is_reflected() {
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
        AttributeDomain, AuthoredTransform, LogicalMesh, MeshInstance, MetadataMap, Quat,
        TangentAttribute, TopologyKind, Vec3,
        vrm::{
            VrmAvatar, VrmData, VrmFirstPerson, VrmMeshAnnotation, VrmMeshAnnotationKind,
            VrmSpecVersion,
        },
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
                {
                    let mut node = Node::new();
                    node.children = vec![NodeId(1)];
                    node.transform = reflected;
                    node.mesh_instances = vec![MeshInstanceId(0)];
                    node
                },
                {
                    let mut node = Node::new();
                    node.parent = Some(NodeId(0));
                    node.mesh_instances = vec![MeshInstanceId(1)];
                    node
                },
                {
                    let mut node = Node::new();
                    node.transform = reflected;
                    node.mesh_instances = vec![MeshInstanceId(2)];
                    node
                },
            ],
            mesh_instances: (0..3)
                .map(|id| {
                    let mut instance = MeshInstance::new(MeshId(0), NodeId(id));
                    instance.skin = None;
                    instance.morph_weights = None;
                    instance.instance_transforms = None;
                    instance.metadata = MetadataMap::new();
                    instance
                })
                .collect(),
            meshes: vec![LogicalMesh::new(vec![{
                let mut primitive = Primitive::new(
                    TopologyKind::Triangles,
                    vec![[0.0_f32; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
                );
                primitive.tangents = Some(TangentAttribute {
                    domain: AttributeDomain::Vertex,
                    values: vec![[1.0, 0.0, 0.0, 0.25]; 3],
                    basis: TangentBasis::Unknown,
                });
                primitive
            }])],
            vrm: Some(Box::new({
                let mut avatar = VrmAvatar::new("1.0");
                avatar.first_person = Some(VrmFirstPerson::new(vec![VrmMeshAnnotation::new(
                    NodeId(0),
                    VrmMeshAnnotationKind::Both,
                )]));
                let mut vrm = VrmData::new(VrmSpecVersion::V1);
                vrm.avatar = Some(avatar);
                vrm
            })),
            ..Default::default()
        };

        let original = scene.clone();
        PreTransformVertices
            .run(&mut scene, &mut PassContext::default())
            .unwrap();

        scene.validate().unwrap();
        assert_eq!(scene.vrm, original.vrm);
        assert_eq!(scene.mesh_instances[..2], original.mesh_instances[..2]);
        assert_eq!(scene[MeshId(0)], original[MeshId(0)]);
        let baked = &scene[MeshInstanceId(2)];
        assert_eq!(baked.node, NodeId(3));
        let tangents = scene[baked.mesh].primitives[0].tangents.as_ref().unwrap();
        assert_eq!(tangents.basis, TangentBasis::Unknown);
        assert_eq!(tangents.values, [[-1.0, 0.0, 0.0, 0.25]; 3]);
    }

    #[test]
    fn reflected_triangle_strip_charges_expanded_output_indices_budget() {
        let reflected = AuthoredTransform::Trs {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::new(-1.0, 1.0, 1.0),
        };
        let mut scene = Scene {
            roots: vec![NodeId(0)],
            nodes: vec![{
                let mut node = Node::new();
                node.transform = reflected;
                node.mesh_instances = vec![MeshInstanceId(0)];
                node
            }],
            mesh_instances: vec![MeshInstance::new(MeshId(0), NodeId(0))],
            meshes: vec![LogicalMesh::new(vec![Primitive::new(
                TopologyKind::TriangleStrip,
                vec![
                    [0.0_f32, 0.0, 0.0],
                    [1.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0],
                    [1.0, 1.0, 0.0],
                ]
                .into(),
            )])],
            ..Default::default()
        };
        // A 4-corner strip expands to 2 triangles = 6 output corners on reflection.
        let budget = crate::PostProcessBudget {
            max_indices: 4,
            ..Default::default()
        };
        let mut ctx = PassContext::new().with_budget(budget);
        let err = PreTransformVertices.run(&mut scene, &mut ctx).unwrap_err();
        assert!(
            matches!(err.kind(), crate::PostProcessErrorKind::LimitExceeded(_)),
            "expected indices budget error, got {err:?}"
        );
    }
}
