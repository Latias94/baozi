use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
    ops::Range,
};

use baozi_core::{
    AnimationTarget, InfluenceRows, LogicalMesh, MeshId, MeshInstanceId, Primitive, Scene, Skin,
    SkinId, TopologyKind, ValidationError,
};

use super::{
    scene_references::{has_blocking_geometry_pointer, sortable_materials},
    topology::{checked_vertex, checkpoint, lower_strips_with_context, validate_topology},
    vertex_map::{Rows, VertexMap, VertexOrder, filled, reserved},
};
use crate::{ArenaEdit, PassContext, PostProcessError, PostProcessPass};

/// Partitions skinned triangle draws into ordered groups with bounded joint palettes.
/// Non-triangle draws keep their original palettes. Opaque animation targets can prevent
/// a split when their references cannot be remapped safely.
/// Transparent draws that require multiple palettes may sort per fragment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct SplitByBoneCount {
    /// Maximum number of palette entries available to a skinned triangle draw.
    pub max_bones: usize,
}

impl SplitByBoneCount {
    /// Sets the `max_bones` setting.
    #[must_use]
    pub const fn with_max_bones(mut self, value: usize) -> Self {
        self.max_bones = value;
        self
    }
}

impl Default for SplitByBoneCount {
    fn default() -> Self {
        Self { max_bones: 64 }
    }
}

impl PostProcessPass for SplitByBoneCount {
    fn name(&self) -> &'static str {
        "split_by_bone_count"
    }

    fn validate(&self, _: &Scene) -> Result<(), PostProcessError> {
        if self.max_bones == 0 {
            return Err(PostProcessError::invalid(
                "bone palette limit must be positive",
            ));
        }
        Ok(())
    }
    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        context.check_cancelled()?;
        self.validate(scene)?;
        if !scene
            .skins
            .iter()
            .any(|skin| skin.joints.len() > self.max_bones)
        {
            return Ok(());
        }
        let mut retained_meshes = filled(scene.meshes.len(), false)?;
        let mut retained_skins = filled(scene.skins.len(), false)?;
        let mut requests = Vec::new();
        for (index, instance) in scene.mesh_instances.iter().enumerate() {
            checkpoint(Some(context), index)?;
            let mesh = scene
                .mesh(instance.mesh)
                .ok_or_else(|| PostProcessError::invalid("mesh instance has an invalid mesh ID"))?;
            if let Some(id) = instance.skin {
                let skin = scene.skin(id).ok_or_else(|| {
                    PostProcessError::invalid("mesh instance has an invalid skin ID")
                })?;
                if skin.joints.len() > self.max_bones && mesh.primitives.iter().any(is_triangle) {
                    if requests.is_empty() && has_blocking_geometry_pointer(scene, context)? {
                        context.warn(
                            self.name(),
                            "opaque animation targets may reference the affected geometry or skin; skipped bone palette splitting",
                        );
                        return Ok(());
                    }
                    retained_skins[id.index()] |= mesh.primitives.iter().any(|p| !is_triangle(p));
                    requests.try_reserve(1)?;
                    requests.push((index, id));
                    continue;
                }
                retained_skins[id.index()] = true;
            }
            retained_meshes[instance.mesh.index()] = true;
        }
        if requests.is_empty() {
            return Ok(());
        }

        let sortable = sortable_materials(scene, context)?;
        let mut meshes = ArenaEdits::new(scene.meshes.len());
        let mut skins = ArenaEdits::new(scene.skins.len());
        let mut instances = ArenaEdits::new(scene.mesh_instances.len());
        let mut mesh_parts = HashMap::new();
        let mut skin_palettes = HashMap::new();
        let mut extra_instances = HashMap::new();
        for (index, skin_id) in requests {
            context.check_cancelled()?;
            let instance = &scene.mesh_instances[index];
            let mesh_id = instance.mesh;
            mesh_parts.try_reserve(1)?;
            let parts = match mesh_parts.entry(mesh_id) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => {
                    let source = &scene[mesh_id];
                    let chunks = split_mesh(mesh_id, source, &sortable, self.max_bones, context)?;
                    let mut parts = reserved(chunks.len())?;
                    let mut reuse = (!retained_meshes[mesh_id.index()]).then_some(mesh_id.index());
                    for chunk in chunks {
                        let mut mesh = LogicalMesh::new(chunk.primitives);
                        mesh.name = source.name.clone();
                        mesh.morph_targets = source.morph_targets.clone();
                        mesh.default_morph_weights = source.default_morph_weights.clone();
                        mesh.metadata = source.metadata.clone();
                        let id = MeshId(meshes.add(mesh, reuse.take())?);
                        parts.push((id, chunk.palette));
                    }
                    entry.insert(parts)
                }
            };

            skin_palettes.try_reserve(1)?;
            let palettes: &mut HashMap<Vec<u32>, SkinId> =
                skin_palettes.entry(skin_id).or_default();
            let mut extra = reserved(parts.len().saturating_sub(1))?;
            for (part, (mesh, palette)) in parts.iter().enumerate() {
                context.check_cancelled()?;
                let skin = match palette {
                    None => skin_id,
                    Some(slots) => {
                        if let Some(&id) = palettes.get(slots.as_slice()) {
                            id
                        } else {
                            let compact = compact_skin(&scene[skin_id], slots)?;
                            let retained = &mut retained_skins[skin_id.index()];
                            let reuse =
                                (!std::mem::replace(retained, true)).then_some(skin_id.index());
                            let id = SkinId(skins.add(compact, reuse)?);
                            palettes.try_reserve(1)?;
                            palettes.insert(slots.clone(), id);
                            id
                        }
                    }
                };
                let mut replacement = instance.clone();
                replacement.mesh = *mesh;
                replacement.skin = Some(skin);
                let id = MeshInstanceId(instances.add(replacement, (part == 0).then_some(index))?);
                if part != 0 {
                    extra.push(id);
                }
            }
            if !extra.is_empty() {
                extra_instances.try_reserve(1)?;
                extra_instances.insert(MeshInstanceId(arena_index(index)?), extra);
            }
        }

        meshes.reserve_for(&mut scene.meshes)?;
        skins.reserve_for(&mut scene.skins)?;
        instances.reserve_for(&mut scene.mesh_instances)?;
        context.check_cancelled()?;
        let order = if extra_instances.is_empty() {
            None
        } else {
            Some(expand_instance_references(
                scene,
                &extra_instances,
                instances.next,
                context,
            )?)
        };
        let prev_mesh_count = scene.meshes.len();
        let mesh_origins = if context.arena_remap().is_some() {
            let mut origins = Vec::new();
            origins.try_reserve_exact(meshes.next)?;
            for index in 0..prev_mesh_count {
                origins.push(Some(MeshId(arena_index(index)?)));
            }
            origins.resize(meshes.next, None);
            for (&source_mesh, parts) in &mesh_parts {
                for &(part_id, _) in parts {
                    origins[part_id.index()] = Some(source_mesh);
                }
            }
            Some(origins)
        } else {
            None
        };
        meshes.apply(&mut scene.meshes);
        if let Some(origins) = mesh_origins {
            context.record_arena_edit(ArenaEdit::MeshOrigins(origins));
        }
        skins.apply(&mut scene.skins);
        instances.apply(&mut scene.mesh_instances);
        if let Some(mut order) = order {
            for index in 0..order.len() {
                while order[index].index() != index {
                    let target = order[index].index();
                    order.swap(index, target);
                    scene.mesh_instances.swap(index, target);
                }
            }
        }
        Ok(())
    }
}

fn is_triangle(primitive: &Primitive) -> bool {
    matches!(
        primitive.topology,
        TopologyKind::Triangles | TopologyKind::TriangleStrip | TopologyKind::TriangleFan
    )
}

struct MeshPart {
    primitives: Vec<Primitive>,
    /// `None` keeps the source skin for a run of non-triangle draws.
    palette: Option<Vec<u32>>,
}

fn split_mesh(
    mesh_id: MeshId,
    mesh: &LogicalMesh,
    sortable: &[bool],
    limit: usize,
    context: &mut PassContext<'_>,
) -> Result<Vec<MeshPart>, PostProcessError> {
    let mut parts = Vec::new();
    let mut first_primitive = 0;
    for run in mesh
        .primitives
        .chunk_by(|a, b| is_triangle(a) == is_triangle(b))
    {
        context.check_cancelled()?;
        if is_triangle(&run[0]) {
            split_triangles(
                mesh_id,
                first_primitive,
                run,
                sortable,
                limit,
                &mut parts,
                context,
            )?;
        } else {
            parts.try_reserve(1)?;
            parts.push(MeshPart {
                primitives: run.to_vec(),
                palette: None,
            });
        }
        first_primitive += run.len();
    }
    Ok(parts)
}

fn split_triangles(
    mesh: MeshId,
    first_primitive: usize,
    primitives: &[Primitive],
    sortable: &[bool],
    limit: usize,
    parts: &mut Vec<MeshPart>,
    context: &mut PassContext<'_>,
) -> Result<(), PostProcessError> {
    let mut batch = TriangleBatch::default();
    let mut face_joints = HashSet::new();
    let mut draw_joints = HashSet::new();
    for (primitive_index, source) in primitives.iter().enumerate() {
        context.check_cancelled()?;
        validate_topology(source, Some(context))?;
        let mut lowered;
        let source = if source.topology == TopologyKind::Triangles {
            source
        } else {
            lowered = source.clone();
            lower_strips_with_context(&mut lowered, Some(context))?;
            &lowered
        };
        let Some(influences) = &source.influences else {
            batch.push(source.clone())?;
            continue;
        };
        let mut order = None;
        draw_joints.clear();
        collect_joints(
            source,
            influences,
            0..source.corner_count(),
            limit,
            &mut draw_joints,
            context,
        )?;
        if draw_joints.len() <= limit {
            if draw_joints.difference(&batch.joints).count() > limit - batch.joints.len() {
                parts.try_reserve(1)?;
                parts.push(batch.finish(context)?);
            }
            batch
                .joints
                .try_reserve(draw_joints.difference(&batch.joints).count())?;
            batch.joints.extend(&draw_joints);
            batch.push(triangle_fragment(
                source,
                0..source.face_count(),
                &mut order,
                context,
            )?)?;
            continue;
        }

        let index = first_primitive + primitive_index;
        if source
            .material
            .iter()
            .chain(
                source
                    .material_variants
                    .iter()
                    .map(|(_, material)| material),
            )
            .any(|material| sortable.get(material.index()).copied().unwrap_or(false))
        {
            context.warn("split_by_bone_count", format!("mesh {} primitive {index} exceeds the joint limit and its transparent fragments may be sorted separately", mesh.0));
        }
        let mut first_face = 0;
        for face in 0..source.face_count() {
            checkpoint(Some(context), face)?;
            face_joints.clear();
            collect_joints(
                source,
                influences,
                face * 3..face * 3 + 3,
                usize::MAX,
                &mut face_joints,
                context,
            )?;
            if face_joints.len() > limit {
                return Err(PostProcessError::invalid(format!(
                    "mesh {} primitive {index} triangle {face} requires {} joints, exceeding the bone palette limit of {limit}",
                    mesh.0,
                    face_joints.len(),
                )));
            }
            let mut additional = face_joints.difference(&batch.joints).count();
            if additional > limit - batch.joints.len() {
                if first_face < face {
                    batch.push(triangle_fragment(
                        source,
                        first_face..face,
                        &mut order,
                        context,
                    )?)?;
                }
                parts.try_reserve(1)?;
                parts.push(batch.finish(context)?);
                first_face = face;
                additional = face_joints.len();
            }
            batch.joints.try_reserve(additional)?;
            batch.joints.extend(&face_joints);
        }
        batch.push(triangle_fragment(
            source,
            first_face..source.face_count(),
            &mut order,
            context,
        )?)?;
    }
    parts.try_reserve(1)?;
    parts.push(batch.finish(context)?);
    Ok(())
}

fn collect_joints(
    source: &Primitive,
    influences: &InfluenceRows,
    corners: Range<usize>,
    limit: usize,
    output: &mut HashSet<u32>,
    context: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    for corner in corners {
        checkpoint(Some(context), corner)?;
        let vertex = checked_vertex(source, corner)?;
        let (joints, weights) = influences
            .row(vertex)
            .ok_or_else(|| PostProcessError::invalid("invalid bone influence row in triangle"))?;
        for (&joint, &weight) in joints.iter().zip(weights) {
            if weight != 0.0 && !output.contains(&joint) {
                output.try_reserve(1)?;
                output.insert(joint);
                if output.len() > limit {
                    return Ok(());
                }
            }
        }
    }
    Ok(())
}

#[derive(Default)]
struct TriangleBatch {
    joints: HashSet<u32>,
    primitives: Vec<Primitive>,
}

impl TriangleBatch {
    fn push(&mut self, primitive: Primitive) -> Result<(), PostProcessError> {
        self.primitives.try_reserve(1)?;
        self.primitives.push(primitive);
        Ok(())
    }

    fn finish(&mut self, context: &PassContext<'_>) -> Result<MeshPart, PostProcessError> {
        let mut slots = reserved(self.joints.len().max(1))?;
        slots.extend(self.joints.drain());
        slots.sort_unstable();
        // A one-joint skin keeps the authored binding of a fully unweighted draw.
        if slots.is_empty() {
            slots.push(0);
        }
        let mut primitives = std::mem::take(&mut self.primitives);
        for primitive in &mut primitives {
            if let Some(rows) = &mut primitive.influences {
                remap_influences(rows, &slots, context)?;
            }
        }
        Ok(MeshPart {
            primitives,
            palette: Some(slots),
        })
    }
}

fn triangle_fragment(
    source: &Primitive,
    faces: Range<usize>,
    order: &mut Option<VertexOrder>,
    context: &PassContext<'_>,
) -> Result<Primitive, PostProcessError> {
    if source.indices.is_none() && faces.len() == source.face_count() {
        if let Some(rows) = &source.influences {
            validate_influence_rows(rows, source.positions.len(), context)?;
        }
        return Ok(source.clone());
    }
    let order = match order {
        Some(order) => order,
        None => order.insert(VertexOrder::new(source.positions.len())?),
    };
    let corners = faces.start * 3..faces.end * 3;
    let mut indices = source
        .indices
        .as_ref()
        .map(|_| reserved(corners.len()))
        .transpose()?;
    for corner in corners.clone() {
        checkpoint(Some(context), corner)?;
        let index = order.index(checked_vertex(source, corner)?)?;
        if let Some(indices) = &mut indices {
            indices.push(index);
        }
    }
    let mut primitive = VertexMap::Separate {
        vertices: order.vertices(),
        corners: Rows::range(corners),
    }
    .remap_with_context(source, Rows::range(faces), indices, Some(context))?;
    primitive.bounds = None;
    order.truncate(0);
    Ok(primitive)
}

fn validate_influence_rows(
    rows: &InfluenceRows,
    vertices: usize,
    context: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    if rows.offsets.len() != vertices.saturating_add(1)
        || rows.offsets.first() != Some(&0)
        || rows.offsets.last().map(|&end| end as usize) != Some(rows.joints.len())
        || rows.joints.len() != rows.weights.len()
    {
        return Err(ValidationError::InvalidInfluences.into());
    }
    for vertex in 0..vertices {
        checkpoint(Some(context), vertex)?;
        let (_, weights) = rows.row(vertex).ok_or(ValidationError::InvalidInfluences)?;
        if weights
            .iter()
            .any(|&weight| !weight.is_finite() || weight < 0.0)
        {
            return Err(ValidationError::InvalidInfluences.into());
        }
    }
    Ok(())
}

fn remap_influences(
    rows: &mut InfluenceRows,
    slots: &[u32],
    context: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    let mut start = 0;
    let mut count = 0;
    for (vertex, offset) in rows.offsets.iter_mut().skip(1).enumerate() {
        checkpoint(Some(context), vertex)?;
        let end = *offset as usize;
        for read in start..end {
            let weight = rows.weights[read];
            if weight == 0.0 {
                continue;
            }
            let local = slots.binary_search(&rows.joints[read]).map_err(|_| {
                PostProcessError::invalid("triangle joint is missing from its replacement palette")
            })?;
            rows.joints[count] = local as u32;
            rows.weights[count] = weight;
            count += 1;
        }
        start = end;
        *offset = count as u32;
    }
    rows.joints.truncate(count);
    rows.weights.truncate(count);
    Ok(())
}

fn compact_skin(source: &Skin, slots: &[u32]) -> Result<Skin, PostProcessError> {
    let mut joints = reserved(slots.len())?;
    let mut inverse_bind_matrices = reserved(slots.len())?;
    for &slot in slots {
        let slot = slot as usize;
        let (joint, bind) = source
            .joints
            .get(slot)
            .zip(source.inverse_bind_matrices.get(slot))
            .ok_or_else(|| {
                PostProcessError::invalid("triangle joint is outside the source skin palette")
            })?;
        joints.push(*joint);
        inverse_bind_matrices.push(*bind);
    }
    let mut skin = Skin::new(joints, inverse_bind_matrices);
    skin.name = source.name.clone();
    skin.skeleton = source.skeleton;
    skin.metadata = source.metadata.clone();
    Ok(skin)
}

fn expand_instance_references(
    scene: &mut Scene,
    extra: &HashMap<MeshInstanceId, Vec<MeshInstanceId>>,
    total: usize,
    context: &PassContext<'_>,
) -> Result<Vec<MeshInstanceId>, PostProcessError> {
    let source_count = scene.mesh_instances.len();
    let mut order = filled(total, MeshInstanceId(0))?;
    let mut next = 0;
    for index in 0..source_count {
        let id = MeshInstanceId(arena_index(index)?);
        for original in std::iter::once(&id).chain(extra.get(&id).into_iter().flatten()) {
            order[original.index()] = MeshInstanceId(arena_index(next)?);
            next += 1;
        }
    }
    let mapped = |id: MeshInstanceId| order[id.index()];
    // Validate authored references against the original arena before introducing new IDs.
    let validate_id = |id: MeshInstanceId| {
        if id.index() < source_count {
            Ok(())
        } else {
            Err(ValidationError::InvalidId {
                arena: "mesh instance",
                id: id.0,
            })
        }
    };
    let mut node_links = Vec::new();
    for (index, node) in scene.nodes.iter().enumerate() {
        checkpoint(Some(context), index)?;
        let mut added = 0;
        let mut moved = false;
        for &id in &node.mesh_instances {
            validate_id(id)?;
            added += extra.get(&id).map_or(0, Vec::len);
            moved |= id != mapped(id);
        }
        if added == 0 && !moved {
            continue;
        }
        let mut links = reserved(node.mesh_instances.len() + added)?;
        for &id in &node.mesh_instances {
            links.push(mapped(id));
            if let Some(ids) = extra.get(&id) {
                links.extend(ids.iter().copied().map(mapped));
            }
        }
        node_links.try_reserve(1)?;
        node_links.push((index, links));
    }

    let mut clip_additions = Vec::new();
    for (index, clip) in scene.animations.iter_mut().enumerate() {
        context.check_cancelled()?;
        let mut additions = Vec::new();
        for (channel_index, channel) in clip.channels.iter().enumerate() {
            checkpoint(Some(context), channel_index)?;
            let (id, target_index) = match channel.target {
                AnimationTarget::MeshInstanceMorphWeights(id) => (id, None),
                AnimationTarget::SparseMorphWeight {
                    instance,
                    target_index,
                } => (instance, Some(target_index)),
                _ => continue,
            };
            validate_id(id)?;
            if let Some(ids) = extra.get(&id) {
                additions.try_reserve(ids.len())?;
                additions.extend(ids.iter().copied().map(mapped).map(|instance| {
                    let mut channel = channel.clone();
                    channel.target = target_index.map_or(
                        AnimationTarget::MeshInstanceMorphWeights(instance),
                        |target_index| AnimationTarget::SparseMorphWeight {
                            instance,
                            target_index,
                        },
                    );
                    channel
                }));
            }
        }
        if !additions.is_empty() {
            clip.channels.try_reserve(additions.len())?;
            clip_additions.try_reserve(1)?;
            clip_additions.push((index, additions));
        }
    }
    context.check_cancelled()?;
    for (index, links) in node_links {
        scene.nodes[index].mesh_instances = links;
    }
    for channel in scene
        .animations
        .iter_mut()
        .flat_map(|clip| &mut clip.channels)
    {
        match &mut channel.target {
            AnimationTarget::MeshInstanceMorphWeights(instance)
            | AnimationTarget::SparseMorphWeight { instance, .. } => *instance = mapped(*instance),
            _ => (),
        }
    }
    for (index, additions) in clip_additions {
        scene.animations[index].channels.extend(additions);
    }
    Ok(order)
}

/// Stages replacements before committing scene content. Reusing a dead source slot
/// avoids retaining superseded data or renumbering unrelated arena entries.
struct ArenaEdits<T> {
    next: usize,
    entries: Vec<(usize, T)>,
}

impl<T> ArenaEdits<T> {
    fn new(next: usize) -> Self {
        Self {
            next,
            entries: Vec::new(),
        }
    }

    fn add(&mut self, entry: T, reuse: Option<usize>) -> Result<u32, PostProcessError> {
        let index = reuse.unwrap_or(self.next);
        let id = arena_index(index)?;
        self.entries.try_reserve(1)?;
        self.entries.push((index, entry));
        self.next += usize::from(reuse.is_none());
        Ok(id)
    }

    fn reserve_for(&self, arena: &mut Vec<T>) -> Result<(), PostProcessError> {
        arena.try_reserve(self.next - arena.len())?;
        Ok(())
    }

    fn apply(self, arena: &mut Vec<T>) {
        for (index, entry) in self.entries {
            if index == arena.len() {
                arena.push(entry);
            } else {
                arena[index] = entry;
            }
        }
    }
}

fn arena_index(index: usize) -> Result<u32, PostProcessError> {
    u32::try_from(index).map_err(|_| PostProcessError::invalid("scene arena exceeds u32 indices"))
}
