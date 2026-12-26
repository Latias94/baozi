use std::{borrow::Cow, collections::HashMap, mem::discriminant};

use baozi_core::{
    AuthoredTransform64, LogicalMesh, MeshId, MeshInstanceId, Node, NodeId, Primitive, Scene,
};

use super::{DrawBatches, ExtentLimit, MergeRules, Placement, PlacementGroup, PlacementScope};
use crate::passes::{
    optimize_meshes::{assign_ids, compact_arenas},
    pretransform::BakeTransform,
    surface_positions::{PositionPrecision, PositionSet},
    topology::{checkpoint, collinear},
    vertex_map::{filled, reserved},
};
use crate::{PassContext, PostProcessError, PostProcessErrorKind};

pub(super) struct PlacementEdit {
    keep: MeshInstanceId,
    scope: PlacementScope,
    absorbed: Vec<MeshInstanceId>,
    draws: Vec<Primitive>,
}

impl PlacementGroup {
    pub(super) fn stage(
        &self,
        scene: &Scene,
        rules: &MergeRules<'_>,
        packed_blends: &[bool],
        extent: Option<ExtentLimit<'_>>,
        edits: &mut Vec<PlacementEdit>,
        context: &PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        let count = self.placements.len();
        let mut parents = reserved(count)?;
        parents.extend(0..count);
        let mut positions = reserved(count)?;
        let mut extents = extent
            .map(|limit| reserved(count).map(|bounds| (limit, bounds)))
            .transpose()?;
        let mut batches = DrawBatches::new(packed_blends);
        for (source, placement) in self.placements.iter().enumerate() {
            let Some(draws) = bake_draws(placement, scene, self.position_precision, context)?
            else {
                return Ok(());
            };
            if let Some((limit, bounds)) = &mut extents {
                bounds.push(limit.bounds(scene, placement, self.scope, &draws, context)?);
            }
            let mut surface = PositionSet::new(self.position_precision);
            for draw in &draws {
                let rows = match draw {
                    Cow::Owned(draw) => Cow::Owned(draw.positions.clone()),
                    Cow::Borrowed(draw) => Cow::Borrowed(&draw.positions),
                };
                surface.include(rows, context)?;
            }
            positions.push(surface);
            for draw in draws {
                // A draw merge joins entire logical meshes, including draws of other materials.
                let compatible = |first| {
                    let a = batch_root(&mut parents, first);
                    let b = batch_root(&mut parents, source);
                    if a == b {
                        return Ok(true);
                    }
                    if let Some((limit, bounds)) = &extents {
                        let skin_owner = matches!(self.scope, PlacementScope::Skin(_))
                            .then(|| scene[self.placements[a.min(b)].id].node);
                        if !bounds[a]
                            .zip(bounds[b])
                            .is_some_and(|(a, b)| limit.fits(a.union(b), skin_owner))
                        {
                            return Ok(false);
                        }
                    }
                    let [a, b] = positions
                        .get_disjoint_mut([a, b])
                        .expect("distinct component roots");
                    Ok(!a.shares_vertex(b, context)?)
                };
                if let Some(first) = batches.push(source, draw, rules, context, compatible)? {
                    let a = batch_root(&mut parents, first);
                    let b = batch_root(&mut parents, source);
                    if a != b {
                        let (keep, absorb) = (a.min(b), a.max(b));
                        let absorbed_positions = std::mem::take(&mut positions[absorb]);
                        positions[keep].extend(absorbed_positions, context)?;
                        if let Some((_, bounds)) = &mut extents {
                            bounds[keep] =
                                bounds[keep].zip(bounds[absorb]).map(|(a, b)| a.union(b));
                        }
                        parents[absorb] = keep;
                    }
                }
            }
        }

        // A logical mesh can contain several materials. Keep all its draws together on
        // compaction, but move only placements connected by at least one actual draw merge.
        let mut updates = reserved(count)?;
        updates.resize_with(count, || None::<PlacementEdit>);
        for index in 0..count {
            checkpoint(Some(context), index)?;
            let root = batch_root(&mut parents, index);
            if root == index {
                continue;
            }
            let keep = self.placements[root].id;
            let edit = updates[root].get_or_insert_with(|| PlacementEdit {
                keep,
                scope: self.scope,
                absorbed: Vec::new(),
                draws: Vec::new(),
            });
            edit.absorbed.try_reserve(1)?;
            edit.absorbed.push(self.placements[index].id);
        }
        for draw in batches.draws {
            context.check_cancelled()?;
            if let Some(edit) = &mut updates[parents[draw.source]] {
                edit.draws.try_reserve(1)?;
                edit.draws.push(draw.finish(context)?);
            }
        }
        edits.try_reserve(updates.iter().flatten().count())?;
        edits.extend(updates.into_iter().flatten());
        Ok(())
    }
}

fn bake_draws<'a>(
    placement: &Placement,
    scene: &'a Scene,
    precision: PositionPrecision,
    context: &PassContext<'_>,
) -> Result<Option<Vec<Cow<'a, Primitive>>>, PostProcessError> {
    let draws = &scene[scene[placement.id].mesh].primitives;
    let mut output = reserved(draws.len())?;
    for draw in draws {
        context.check_cancelled()?;
        if let Some(bake) = &placement.bake {
            let mut baked = draw.clone();
            if let Err(error) = bake.primitive(&mut baked, context) {
                if matches!(error.kind(), PostProcessErrorKind::Invalid(_)) {
                    return Ok(None);
                }
                return Err(error);
            }
            if collapses_triangle(draw, &baked, context)? {
                return Ok(None);
            }
            output.push(Cow::Owned(baked));
        } else {
            output.push(Cow::Borrowed(draw));
        }
    }
    if let Some(bake) = &placement.bake
        && changes_surface_welds(draws, &output, bake, precision, context)?
    {
        return Ok(None);
    }
    Ok(Some(output))
}

fn changes_surface_welds(
    source: &[Primitive],
    baked: &[Cow<'_, Primitive>],
    bake: &BakeTransform,
    precision: PositionPrecision,
    context: &PassContext<'_>,
) -> Result<bool, PostProcessError> {
    let encoding = discriminant(&source[0].positions);
    let mixed_encodings = source
        .iter()
        .any(|draw| discriminant(&draw.positions) != encoding);
    if !mixed_encodings
        && let Some(translation) = bake.pure_translation()
        && translation_round_trips(source, baked, translation, precision, context)?
    {
        // An exact inverse maps every baked position back to its original key.
        return Ok(false);
    }

    let mut source_by_baked = HashMap::new();
    let mut baked_by_source = HashMap::new();
    for (source, baked) in source.iter().zip(baked) {
        source_by_baked.try_reserve(source.positions.len())?;
        if mixed_encodings {
            baked_by_source.try_reserve(source.positions.len())?;
        }
        for row in 0..source.positions.len() {
            checkpoint(Some(context), row)?;
            let original = PositionPrecision::Stored.key(source.positions.get_f64(row));
            let point = baked.positions.get_f64(row);
            if source_by_baked
                .insert(precision.key(point), original)
                .is_some_and(|previous| previous != original)
            {
                return Ok(true);
            }
            // Different stored precisions can also split a previously shared vertex.
            if mixed_encodings {
                let stored = PositionPrecision::Stored.key(point);
                if baked_by_source
                    .insert(original, stored)
                    .is_some_and(|previous| previous != stored)
                {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

fn translation_round_trips(
    source: &[Primitive],
    baked: &[Cow<'_, Primitive>],
    translation: [f64; 3],
    precision: PositionPrecision,
    context: &PassContext<'_>,
) -> Result<bool, PostProcessError> {
    for (source, baked) in source.iter().zip(baked) {
        for row in 0..source.positions.len() {
            checkpoint(Some(context), row)?;
            let point = precision.point(baked.positions.get_f64(row));
            let restored = std::array::from_fn(|axis| point[axis] - translation[axis]);
            if restored != source.positions.get_f64(row) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn collapses_triangle(
    source: &Primitive,
    baked: &Primitive,
    context: &PassContext<'_>,
) -> Result<bool, PostProcessError> {
    for face in 0..source.face_count() {
        checkpoint(Some(context), face)?;
        let corners = source.triangle_corners(face).expect("triangle draw");
        // Winding reversal changes corner order but leaves the positions in vertex order.
        let vertices = corners.map(|corner| source.vertex_index(corner));
        let is_collinear = |primitive: &Primitive| {
            let [a, b, c] = vertices.map(|vertex| primitive.positions.get_f64(vertex));
            collinear(a, b, c)
        };
        if is_collinear(baked) && !is_collinear(source) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn batch_root(parents: &mut [usize], index: usize) -> usize {
    let mut root = index;
    while parents[root] != root {
        root = parents[root];
    }
    let mut current = index;
    while current != root {
        let next = parents[current];
        parents[current] = root;
        current = next;
    }
    root
}

pub(super) fn apply_placements(
    scene: &mut Scene,
    edits: Vec<PlacementEdit>,
    context: &mut PassContext<'_>,
) -> Result<(), PostProcessError> {
    let mesh_count = scene.meshes.len();
    let all_meshes = mesh_count
        .checked_add(edits.len())
        .filter(|&count| u32::try_from(count - 1).is_ok())
        .ok_or_else(|| PostProcessError::invalid("material batches exceed u32 mesh indices"))?;
    let mut instance_ids = filled(scene.mesh_instances.len(), Some(MeshInstanceId(0)))?;
    let mut uses = filled(mesh_count, 0usize)?;
    for instance in &scene.mesh_instances {
        context.check_cancelled()?;
        uses[instance.mesh.index()] += 1;
    }
    let mut replacements = filled(mesh_count, Replacement::Unused)?;
    for (index, edit) in edits.iter().enumerate() {
        context.check_cancelled()?;
        for &id in &edit.absorbed {
            instance_ids[id.index()] = None;
        }
        for id in std::iter::once(edit.keep).chain(edit.absorbed.iter().copied()) {
            let mesh = scene[id].mesh.index();
            uses[mesh] -= 1;
            replacements[mesh] = replacements[mesh].include(index);
        }
    }
    let mut mesh_ids = reserved(all_meshes)?;
    mesh_ids.extend(uses.iter().zip(&replacements).map(|(&uses, &replacement)| {
        (uses != 0 || replacement == Replacement::Unused).then_some(MeshId(0))
    }));
    mesh_ids.resize(all_meshes, Some(MeshId(0)));
    assign_ids(&mut mesh_ids)?;
    assign_ids(&mut instance_ids)?;
    let mut moved = filled(scene.mesh_instances.len(), false)?;
    let mut incoming = filled(scene.nodes.len(), 0usize)?;
    let mut owners = reserved(edits.len())?;
    let mut new_roots = Vec::new();
    for edit in &edits {
        context.check_cancelled()?;
        let current = scene[edit.keep].node;
        let owner = match edit.scope {
            PlacementScope::Static(owner) => owner,
            PlacementScope::StaticRoot => {
                root_owner(scene, edit.keep, &instance_ids, &mut new_roots)?
            }
            PlacementScope::Skin(_) | PlacementScope::SkinOnOwner(_) => current,
        };
        if current != owner {
            moved[edit.keep.index()] = true;
            if let Some(count) = incoming.get_mut(owner.index()) {
                *count += 1;
            }
        }
        owners.push(owner);
    }
    scene.meshes.try_reserve(edits.len())?;
    scene.nodes.try_reserve(new_roots.len())?;
    scene.roots.try_reserve(new_roots.len())?;
    for (node, count) in scene.nodes.iter_mut().zip(incoming) {
        node.mesh_instances.try_reserve(count)?;
    }
    context.check_cancelled()?;

    let remap_update = if context.arena_remap().is_some() {
        let mut aliases = reserved(mesh_count)?;
        aliases.extend(mesh_ids[..mesh_count].iter().zip(replacements).map(
            |(&survivor, replacement)| {
                survivor.or_else(|| match replacement {
                    Replacement::One(index) => mesh_ids[mesh_count + index],
                    _ => None,
                })
            },
        ));
        let final_mesh_count = mesh_ids.iter().flatten().count();
        let mut post_origins = filled(final_mesh_count, None)?;
        for (slot, maybe_new) in mesh_ids[..mesh_count].iter().enumerate() {
            if let Some(new_id) = *maybe_new {
                let id = MeshId::try_from(slot).map_err(|_| {
                    PostProcessError::invalid("material batches exceed u32 mesh indices")
                })?;
                post_origins[new_id.index()] = Some(id);
            }
        }
        for (edit_idx, edit) in edits.iter().enumerate() {
            if let Some(new_id) = mesh_ids[mesh_count + edit_idx] {
                let first = scene[edit.keep].mesh;
                let unique_origin = edit
                    .absorbed
                    .iter()
                    .all(|&id| scene[id].mesh == first)
                    .then_some(first);
                post_origins[new_id.index()] = unique_origin;
            }
        }
        Some((aliases, post_origins))
    } else {
        None
    };
    for node in new_roots {
        scene.add_root_node(node);
    }
    for node in &mut scene.nodes {
        node.mesh_instances.retain(|id| !moved[id.index()]);
    }
    for (edit, owner) in edits.into_iter().zip(owners) {
        let source = &scene[scene[edit.keep].mesh];
        let mut mesh = LogicalMesh::new(edit.draws);
        mesh.name.clone_from(&source.name);
        mesh.source_index = source.source_index;
        mesh.metadata.clone_from(&source.metadata);
        for id in edit.absorbed {
            let source = &scene[scene[id].mesh];
            if source.source_index != mesh.source_index {
                mesh.source_index = None;
            }
            if source.name != mesh.name {
                mesh.name = None;
            }
        }
        scene[edit.keep].mesh = scene.add_mesh(mesh);
        scene[edit.keep].instance_transforms = None;
        if moved[edit.keep.index()] {
            scene[edit.keep].node = owner;
            scene[owner].mesh_instances.push(edit.keep);
        }
    }
    compact_arenas(scene, &mesh_ids, &instance_ids);
    if let Some((aliases, post_origins)) = remap_update {
        context.record_mesh_compaction_with_origins(aliases, post_origins);
    }
    Ok(())
}

fn root_owner(
    scene: &Scene,
    keep: MeshInstanceId,
    instance_ids: &[Option<MeshInstanceId>],
    new_roots: &mut Vec<Node>,
) -> Result<NodeId, PostProcessError> {
    let current = scene[keep].node;
    let node = &scene[current];
    if node.parent.is_none()
        && node.children.is_empty()
        && node.local_transform_f64().to_matrix_f64()
            == AuthoredTransform64::IDENTITY.to_matrix_f64()
        && node
            .mesh_instances
            .iter()
            .all(|&id| id == keep || instance_ids[id.index()].is_none())
    {
        return Ok(current);
    }
    let id = scene
        .nodes
        .len()
        .checked_add(new_roots.len())
        .and_then(|index| u32::try_from(index).ok())
        .ok_or_else(|| PostProcessError::invalid("material batches exceed u32 node indices"))?;
    new_roots.try_reserve(1)?;
    let mut node = Node::new();
    node.mesh_instances.try_reserve(1)?;
    new_roots.push(node);
    Ok(NodeId(id))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Replacement {
    Unused,
    One(usize),
    Multiple,
}

impl Replacement {
    fn include(self, index: usize) -> Self {
        match self {
            Self::Unused => Self::One(index),
            Self::One(previous) if previous == index => self,
            _ => Self::Multiple,
        }
    }
}
