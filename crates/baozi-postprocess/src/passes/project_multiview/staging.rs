use baozi_core::{
    AttributeDomain, Image, ImageId, LogicalMesh, Material, MaterialId, MeshId, MeshInstance,
    MeshInstanceId, Node, NodeId, Primitive, Scene, TexcoordChannel, TexcoordValues, Texture,
};

use crate::PostProcessError;

use super::budget::{Buffer, Work, add, bytes, exhausted};
use super::geometry::{Draw, Geometry};
use super::material::{AtlasTextures, replace_bindings};
use super::uv::{Atlas, PackedFace};
use super::{clone_budget, normal};

pub(super) struct MeshEdits<'a> {
    meshes: Buffer<'a, (MeshId, MeshId, LogicalMesh)>,
    placement_meshes: Buffer<'a, Option<(MeshId, usize)>>,
    materials: Buffer<'a, Material>,
    extra_meshes: usize,
}

impl<'a> MeshEdits<'a> {
    pub fn prepare(
        scene: &Scene,
        geometry: &Geometry<'_>,
        atlas: &Atlas<'_>,
        textures: AtlasTextures,
        work: &'a Work<'_, '_>,
    ) -> Result<Self, PostProcessError> {
        let mut meshes = work.buffer();
        let mut materials = work.buffer();
        let mut placement_meshes = work.filled(geometry.placements.len(), None)?;
        let mut reserved = reserved_meshes(scene, geometry, work)?;
        let mut material_ids = work.filled(add(scene.materials.len(), 1)?, None)?;
        let mut packed = work.filled(geometry.triangles.len(), PackedFace::default())?;
        for &face in &*atlas.faces {
            work.step()?;
            packed[face.triangle] = face;
        }
        let uv = u32::try_from(geometry.target_uv).map_err(|_| exhausted("UV sets"))?;
        let mut extra_meshes = 0;
        let mut vertices = 0;
        let mut indices = 0;
        let budget = work.context.budget();
        for (index, placement) in geometry.placements.iter().enumerate() {
            work.step()?;
            let draws = &geometry.draws[placement.draws.clone()];
            if !draws.iter().any(|draw| geometry.projectable(draw)) {
                continue;
            }
            let source = &scene[placement.mesh];
            for primitive in &source.primitives {
                work.step()?;
                vertices = add(vertices, primitive.positions.len())?;
                indices = add(indices, primitive.corner_count())?;
            }
            if vertices > budget.max_vertices || indices > budget.max_indices {
                return Err(exhausted("staged vertex and index"));
            }
            work.charge(crate::passes::clone_bytes::mesh(source, &|| work.step())?)?
                .retain();
            let mut mesh = source.clone();
            for draw in draws.iter().filter(|draw| geometry.projectable(draw)) {
                work.step()?;
                let primitive = &mut mesh.primitives[draw.primitive];
                let material = primitive
                    .material
                    .map_or(scene.materials.len(), MaterialId::index);
                let id = match material_ids[material] {
                    Some(id) => id,
                    None => {
                        let mut cloned = if let Some(original) = scene.materials.get(material) {
                            clone_budget::material(original, work)?;
                            original.clone()
                        } else {
                            work.charge(bytes::<baozi_core::TextureBinding>(3)?)?
                                .retain();
                            Material::default()
                        };
                        cloned.bindings.try_reserve_exact(3)?;
                        cloned.source_index = None;
                        replace_bindings(&mut cloned, textures, uv);
                        let id = arena_id(scene.materials.len(), materials.len())?;
                        material_ids[material] = Some(id);
                        materials.push(cloned)?;
                        id
                    }
                };
                assign_uv(primitive, draw, geometry, &packed, work)?;
                if textures.normal.is_some() {
                    normal::check_bindings(primitive, scene, work)?;
                    normal::generate(primitive, uv, scene.space, work)?;
                }
                if primitive.material_variants.is_empty()
                    && let Some(channel) = primitive.colors.first_mut()
                {
                    for (index, color) in channel.values.iter_mut().enumerate() {
                        if index.is_multiple_of(1024) {
                            work.context.check_cancelled()?;
                        }
                        color[..3].fill(1.0);
                    }
                }
                primitive.material = Some(id);
            }
            let id = if std::mem::replace(&mut reserved[placement.mesh.index()], true) {
                let id = arena_id(scene.meshes.len(), extra_meshes)?;
                extra_meshes = add(extra_meshes, 1)?;
                // The copied source index still describes the placement's geometry provenance.
                id
            } else {
                placement.mesh
            };
            placement_meshes[index] = Some((id, meshes.len()));
            meshes.push((id, placement.mesh, mesh))?;
        }
        Ok(Self {
            meshes,
            placement_meshes,
            materials,
            extra_meshes,
        })
    }

    pub fn mesh_id(&self, placement: usize) -> Option<MeshId> {
        self.placement_meshes[placement].map(|(id, _)| id)
    }

    pub fn primitive(&self, draw: &Draw) -> &Primitive {
        let (_, index) = self.placement_meshes[draw.placement].expect("projected placement staged");
        &self.meshes[index].2.primitives[draw.primitive]
    }
}

fn reserved_meshes<'a>(
    scene: &Scene,
    geometry: &Geometry<'_>,
    work: &'a Work<'_, '_>,
) -> Result<Buffer<'a, bool>, PostProcessError> {
    let mut reserved = work.filled(scene.meshes.len(), false)?;
    let mut replaced = work.filled(scene.mesh_instances.len(), 0usize)?;
    for placement in &*geometry.placements {
        work.step()?;
        if let Some(instance) = placement.instance
            && geometry.draws[placement.draws.clone()]
                .iter()
                .any(|draw| geometry.projectable(draw))
        {
            replaced[instance.index()] += 1;
        }
    }
    for (id, instance) in scene.mesh_instances_iter() {
        work.step()?;
        if replaced[id.index()] == 0
            || instance
                .instance_transforms
                .as_ref()
                .is_some_and(|locals| locals.len() != replaced[id.index()])
        {
            reserved[instance.mesh.index()] = true;
        }
    }
    Ok(reserved)
}

fn assign_uv(
    primitive: &mut Primitive,
    draw: &Draw,
    geometry: &Geometry<'_>,
    packed: &[PackedFace],
    work: &Work<'_, '_>,
) -> Result<(), PostProcessError> {
    let target = geometry.target_uv;
    let extra = target - primitive.texcoords.len() + 1;
    // Include the transient old vector while reserving the expanded channel table.
    work.charge(bytes::<TexcoordChannel>(target + 1)?)?.retain();
    primitive.texcoords.try_reserve_exact(extra)?;
    while primitive.texcoords.len() < target {
        work.step()?;
        let padding = work.filled(primitive.face_count(), [0.0; 2])?;
        primitive.texcoords.push(TexcoordChannel::new(
            AttributeDomain::Face,
            TexcoordValues::Vec2(padding.into_retained()),
        ));
    }
    let mut uv = work.filled(primitive.corner_count(), [0.0; 2])?;
    for id in draw.triangles.clone() {
        work.step()?;
        let triangle = geometry.triangles[id];
        for (corner, texcoord) in triangle.corners.into_iter().zip(packed[id].uv) {
            uv[corner] = texcoord;
        }
    }
    primitive.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Corner,
        TexcoordValues::Vec2(uv.into_retained()),
    ));
    Ok(())
}

struct NodeEdit {
    id: NodeId,
    instances: Vec<MeshInstanceId>,
    children: Vec<NodeId>,
}

struct Attachments<'a> {
    nodes: Buffer<'a, Node>,
    node_edits: Buffer<'a, NodeEdit>,
    instances: Buffer<'a, (MeshInstanceId, MeshInstance)>,
    rebind: Buffer<'a, (MeshInstanceId, MeshId)>,
    extra_instances: usize,
}

impl<'a> Attachments<'a> {
    fn prepare(
        scene: &Scene,
        geometry: &Geometry<'_>,
        meshes: &MeshEdits<'_>,
        work: &'a Work<'_, '_>,
    ) -> Result<Self, PostProcessError> {
        let mut plan = Self {
            nodes: work.buffer(),
            node_edits: work.buffer(),
            instances: work.buffer(),
            rebind: work.buffer(),
            extra_instances: 0,
        };
        let mut child_links = work.buffer();
        let mut expanded = work.filled(scene.mesh_instances.len(), false)?;
        let mut start = 0;
        while let Some(instance) = geometry.placements.get(start).map(|p| p.instance) {
            work.step()?;
            let mut end = start + 1;
            while instance.is_some()
                && geometry
                    .placements
                    .get(end)
                    .is_some_and(|p| p.instance == instance)
            {
                work.step()?;
                end += 1;
            }
            if let Some(instance) = instance {
                let source = &scene[instance];
                if source.instance_transforms.is_none() {
                    if let Some(mesh) = meshes.mesh_id(start) {
                        plan.rebind.push((instance, mesh))?;
                    }
                } else if (start..end).any(|index| meshes.mesh_id(index).is_some()) {
                    expanded[instance.index()] = true;
                    for index in start..end {
                        work.step()?;
                        let placement = &geometry.placements[index];
                        let child: NodeId = arena_id(scene.nodes.len(), plan.nodes.len())?;
                        let id = if index == start {
                            instance
                        } else {
                            let id = arena_id(scene.mesh_instances.len(), plan.extra_instances)?;
                            plan.extra_instances = add(plan.extra_instances, 1)?;
                            id
                        };
                        let mut node = Node::new();
                        node.parent = Some(source.node);
                        node.transform = placement
                            .local
                            .expect("instancing produced local transforms");
                        node.mesh_instances = work.filled(1, id)?.into_retained();
                        plan.nodes.push(node)?;
                        child_links.push((source.node, child))?;
                        let mut placed =
                            MeshInstance::new(meshes.mesh_id(index).unwrap_or(source.mesh), child);
                        let metadata = clone_budget::metadata(&source.metadata, work)?;
                        let weights = source.morph_weights.as_ref().map_or(0, Vec::len);
                        work.charge(add(metadata, bytes::<f32>(weights)?)?)?
                            .retain();
                        placed.metadata = source.metadata.clone();
                        placed.morph_weights = source.morph_weights.clone();
                        placed.collision_role = source.collision_role;
                        plan.instances.push((id, placed))?;
                    }
                }
            }
            start = end;
        }
        work.sort(&mut child_links, Ord::cmp)?;
        for links in child_links.chunk_by(|a, b| a.0 == b.0) {
            work.step()?;
            let id = links[0].0;
            let source = &scene[id];
            let mut children = work.buffer();
            children.reserve(add(source.children.len(), links.len())?)?;
            for &child in source
                .children
                .iter()
                .chain(links.iter().map(|(_, child)| child))
            {
                work.step()?;
                children.push(child)?;
            }
            let mut instances = work.buffer();
            instances.reserve(source.mesh_instances.len())?;
            for &instance in &source.mesh_instances {
                work.step()?;
                if !expanded[instance.index()] {
                    instances.push(instance)?;
                }
            }
            plan.node_edits.push(NodeEdit {
                id,
                instances: instances.into_retained(),
                children: children.into_retained(),
            })?;
        }
        Ok(plan)
    }
}

pub(super) fn commit(
    scene: &mut Scene,
    geometry: &Geometry<'_>,
    meshes: MeshEdits<'_>,
    resources: Vec<(Image, Texture)>,
    work: &Work<'_, '_>,
) -> Result<Option<Vec<Option<MeshId>>>, PostProcessError> {
    let attach = Attachments::prepare(scene, geometry, &meshes, work)?;
    let nodes = reserve_arena(&scene.nodes, attach.nodes.len(), work)?;
    let instances = reserve_arena(&scene.mesh_instances, attach.extra_instances, work)?;
    let new_meshes = reserve_arena(&scene.meshes, meshes.extra_meshes, work)?;
    let materials = reserve_arena(&scene.materials, meshes.materials.len(), work)?;
    let textures = reserve_arena(&scene.textures, resources.len(), work)?;
    let images = reserve_arena(&scene.images, resources.len(), work)?;
    let mut mesh_origins = if work.context.arena_remap().is_some() && meshes.extra_meshes > 0 {
        let total = add(scene.meshes.len(), meshes.extra_meshes)?;
        let mut origins = Vec::new();
        origins.try_reserve_exact(total)?;
        for index in 0..scene.meshes.len() {
            origins.push(Some(arena_id(index, 0)?));
        }
        origins.resize(total, None);
        Some(origins)
    } else {
        None
    };
    work.context.report_subprogress("project_multiview", 0.99)?;
    work.context.check_cancelled()?;

    move_arena(&mut scene.nodes, nodes);
    move_arena(&mut scene.mesh_instances, instances);
    move_arena(&mut scene.meshes, new_meshes);
    move_arena(&mut scene.materials, materials);
    move_arena(&mut scene.textures, textures);
    move_arena(&mut scene.images, images);
    for (id, origin, mesh) in meshes.meshes.into_retained() {
        if let Some(origins) = &mut mesh_origins {
            origins[id.index()] = Some(origin);
        }
        if id.index() == scene.meshes.len() {
            scene.meshes.push(mesh);
        } else {
            scene[id] = mesh;
        }
    }
    scene.materials.extend(meshes.materials.into_retained());
    for edit in attach.node_edits.into_retained() {
        scene[edit.id].mesh_instances = edit.instances;
        scene[edit.id].children = edit.children;
    }
    scene.nodes.extend(attach.nodes.into_retained());
    for (id, instance) in attach.instances.into_retained() {
        if id.index() == scene.mesh_instances.len() {
            scene.mesh_instances.push(instance);
        } else {
            scene[id] = instance;
        }
    }
    for (id, mesh) in attach.rebind.into_retained() {
        scene[id].mesh = mesh;
    }
    for (image, texture) in resources {
        scene.images.push(image);
        scene.textures.push(texture);
    }
    Ok(mesh_origins)
}

fn reserve_arena<'a, T>(
    arena: &Vec<T>,
    added: usize,
    work: &'a Work<'_, '_>,
) -> Result<Option<Buffer<'a, T>>, PostProcessError> {
    let len = add(arena.len(), added)?;
    if len <= arena.capacity() {
        return Ok(None);
    }
    let mut next = work.buffer();
    next.reserve(len)?;
    Ok(Some(next))
}

fn move_arena<T>(arena: &mut Vec<T>, buffer: Option<Buffer<'_, T>>) {
    if let Some(buffer) = buffer {
        let mut next = buffer.into_retained();
        next.append(arena);
        *arena = next;
    }
}

pub(super) fn atlas_textures(
    scene: &Scene,
    normal: bool,
    roughness: bool,
) -> Result<AtlasTextures, PostProcessError> {
    let albedo = arena_id(scene.textures.len(), 0)?;
    let normal_id = normal
        .then(|| arena_id(scene.textures.len(), 1))
        .transpose()?;
    let roughness = roughness
        .then(|| arena_id(scene.textures.len(), 1 + usize::from(normal)))
        .transpose()?;
    Ok(AtlasTextures {
        albedo,
        normal: normal_id,
        roughness,
    })
}

pub(super) fn atlas_image(scene: &Scene, offset: usize) -> Result<ImageId, PostProcessError> {
    arena_id(scene.images.len(), offset)
}

fn arena_id<T: TryFrom<usize>>(len: usize, offset: usize) -> Result<T, PostProcessError> {
    T::try_from(add(len, offset)?).map_err(|_| exhausted("scene arena ID"))
}
