use std::{collections::HashSet, mem::discriminant, ops::Range};

use baozi_core::{
    AnimationTarget, CustomAttributeData, LogicalMesh, MeshId, MeshInstanceId, MetadataMap,
    MetadataValue, MorphDelta, Positions, Primitive, Scene, TexcoordValues, TopologyKind,
};

use super::{
    scene_references::{animated_node_subtrees, has_blocking_geometry_pointer, sortable_materials},
    surface_positions::{PositionPrecision, PositionSet},
    topology::checkpoint,
    vertex_map::{filled, index32, reserved},
};
use crate::{PassContext, PostProcessError, PostProcessPass, context::ArenaEdit};

/// Combines adjacent, compatible triangle draws in their original draw order.
///
/// Consecutive instances with matching placements and collision roles can also join across singly referenced
/// static meshes attached to the same node. Blended and transmissive draws keep their boundaries.
/// Opaque animation pointers prevent rewriting mesh and primitive indices.
/// A direct glTF source index survives only when all merged meshes carry the same one.
/// Arena remapping points each absorbed mesh ID to the resulting merged mesh.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct OptimizeMeshes {
    /// Positive maximum vertex count for a merged primitive. `None` imposes no configured cap.
    /// Primitives that already exceed the cap are retained.
    pub max_vertices: Option<usize>,
    preserve_placement_topology: bool,
}

impl OptimizeMeshes {
    /// Sets the `max_vertices` setting.
    #[must_use]
    pub const fn with_max_vertices(mut self, value: Option<usize>) -> Self {
        self.max_vertices = value;
        self
    }

    /// Retains the topology separation created by material batching after nodes are flattened.
    pub(crate) const fn with_placement_topology_preserved(mut self, preserve: bool) -> Self {
        self.preserve_placement_topology = preserve;
        self
    }
}

impl PostProcessPass for OptimizeMeshes {
    fn name(&self) -> &'static str {
        "optimize_meshes"
    }

    fn validate(&self, _: &Scene) -> Result<(), PostProcessError> {
        if self.max_vertices == Some(0) {
            return Err(PostProcessError::invalid(
                "mesh optimization vertex limit must be positive",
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
        // Validate source rows and IDs before remapping can hide malformed input.
        scene.validate()?;
        if has_blocking_geometry_pointer(scene, context)? {
            context.warn(
                self.name(),
                "skipped mesh optimization due to opaque animation targets",
            );
            return Ok(());
        }

        let sortable = sortable_materials(scene, context)?;
        let rules = MergeRules {
            max_vertices: self.max_vertices.unwrap_or(usize::MAX),
            sortable: &sortable,
        };
        for mesh in &mut scene.meshes {
            context.check_cancelled()?;
            merge_adjacent(&mut mesh.primitives, &rules, context)?;
        }
        merge_placements(scene, &rules, self.preserve_placement_topology, context)
    }
}

pub(super) struct MergeRules<'a> {
    pub(super) max_vertices: usize,
    pub(super) sortable: &'a [bool],
}

impl MergeRules<'_> {
    pub(super) fn ordered_draw(&self, draw: &Primitive) -> bool {
        draw.material.is_some_and(|id| self.sortable[id.index()])
            || draw
                .material_variants
                .iter()
                .any(|&(_, id)| self.sortable[id.index()])
    }

    fn can_join(&self, a: &Primitive, b: &Primitive) -> bool {
        a.topology == TopologyKind::Triangles
            && b.topology == TopologyKind::Triangles
            && a.corner_count() != 0
            && b.corner_count() != 0
            && !self.ordered_draw(a)
            && matching_draws(a, b)
            && self.fits(a, b)
    }

    pub(super) fn fits(&self, a: &Primitive, b: &Primitive) -> bool {
        let skin = match (&a.influences, &b.influences) {
            (Some(a), Some(b)) => a
                .joints
                .len()
                .checked_add(b.joints.len())
                .is_some_and(|count| u32::try_from(count).is_ok()),
            _ => true,
        };
        skin && a
            .positions
            .len()
            .checked_add(b.positions.len())
            .is_some_and(|count| count <= self.max_vertices && u32::try_from(count - 1).is_ok())
    }
}

pub(super) fn matching_draws(a: &Primitive, b: &Primitive) -> bool {
    a.material == b.material
        && a.material_variants == b.material_variants
        && same_layout(a, b)
        && same_metadata(&a.metadata, &b.metadata)
}

fn same_layout(a: &Primitive, b: &Primitive) -> bool {
    discriminant(&a.positions) == discriminant(&b.positions)
        && a.normals.as_ref().map(|v| v.domain) == b.normals.as_ref().map(|v| v.domain)
        && a.bitangents.as_ref().map(|v| v.domain) == b.bitangents.as_ref().map(|v| v.domain)
        && a.tangents.as_ref().map(|v| (v.domain, v.basis))
            == b.tangents.as_ref().map(|v| (v.domain, v.basis))
        && a.smoothing_groups.is_some() == b.smoothing_groups.is_some()
        && same_items(&a.texcoords, &b.texcoords, |a, b| {
            a.name == b.name
                && a.domain == b.domain
                && discriminant(&a.values) == discriminant(&b.values)
        })
        && same_items(&a.colors, &b.colors, |a, b| {
            a.name == b.name && a.domain == b.domain && a.color_space == b.color_space
        })
        && same_items(&a.custom_attributes, &b.custom_attributes, |a, b| {
            a.name == b.name
                && a.domain == b.domain
                && a.lanes == b.lanes
                && discriminant(&a.data) == discriminant(&b.data)
        })
        && a.influences.is_some() == b.influences.is_some()
        && same_items(&a.morph_deltas, &b.morph_deltas, |a, b| {
            a.positions.is_some() == b.positions.is_some()
                && a.normals.is_some() == b.normals.is_some()
                && a.tangents.is_some() == b.tangents.is_some()
        })
}

fn same_items<T>(a: &[T], b: &[T], same: impl Fn(&T, &T) -> bool) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
}

pub(super) fn same_metadata(a: &MetadataMap, b: &MetadataMap) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|((ak, av), (bk, bv))| ak == bk && same_metadata_value(av, bv))
}

fn same_metadata_value(a: &MetadataValue, b: &MetadataValue) -> bool {
    use MetadataValue::{Array, Float, Map, Mat4, Vec2, Vec3, Vec4};
    match (a, b) {
        (Float(a), Float(b)) => a.to_bits() == b.to_bits(),
        (Vec2(a), Vec2(b)) => a.map(f32::to_bits) == b.map(f32::to_bits),
        (Vec3(a), Vec3(b)) => a.map(f32::to_bits) == b.map(f32::to_bits),
        (Vec4(a), Vec4(b)) => a.map(f32::to_bits) == b.map(f32::to_bits),
        (Mat4(a), Mat4(b)) => same_items(a.as_slice(), b.as_slice(), |a, b| {
            a.map(f32::to_bits) == b.map(f32::to_bits)
        }),
        (Array(a), Array(b)) => same_items(a, b, same_metadata_value),
        (Map(a), Map(b)) => same_metadata(a, b),
        _ => a == b,
    }
}

struct DrawMerge {
    sources: Range<usize>,
    draw: Primitive,
}

fn merge_adjacent(
    draws: &mut Vec<Primitive>,
    rules: &MergeRules<'_>,
    context: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    let mut remaining = draws.iter().enumerate().peekable();
    let mut merges = Vec::new();
    while let Some((start, first)) = remaining.next() {
        checkpoint(Some(context), start)?;
        let Some((second_index, second)) =
            remaining.next_if(|(_, draw)| rules.can_join(first, draw))
        else {
            continue;
        };
        let mut draw = first.clone();
        append_draw(&mut draw, second, context)?;
        let mut end = second_index + 1;
        while let Some((index, next)) = remaining.next_if(|(_, next)| rules.can_join(&draw, next)) {
            append_draw(&mut draw, next, context)?;
            end = index + 1;
        }
        merges.try_reserve(1)?;
        merges.push(DrawMerge {
            sources: start..end,
            draw,
        });
    }
    if !merges.is_empty() {
        context.check_cancelled()?;
        draws.retain_mut(apply_draw_merges(merges));
    }
    Ok(())
}

fn apply_draw_merges(merges: Vec<DrawMerge>) -> impl FnMut(&mut Primitive) -> bool {
    let mut merges = merges.into_iter().peekable();
    let mut index = 0;
    let mut skip_until = 0;
    move |draw| {
        let keep = index >= skip_until;
        if let Some(merge) = merges.next_if(|merge| merge.sources.start == index) {
            skip_until = merge.sources.end;
            *draw = merge.draw;
        }
        index += 1;
        keep
    }
}

pub(super) fn append_draw(
    a: &mut Primitive,
    b: &Primitive,
    context: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    context.check_cancelled()?;
    let vertex_offset = index32(a.positions.len())?;
    if a.indices.is_none() && b.indices.is_some() {
        let mut indices = Vec::new();
        append_offsets(&mut indices, 0..vertex_offset, 0, context)?;
        a.indices = Some(indices);
    }
    if let Some(indices) = &mut a.indices {
        if let Some(other) = &b.indices {
            append_offsets(indices, other.iter().copied(), vertex_offset, context)?;
        } else {
            append_offsets(
                indices,
                0..index32(b.positions.len())?,
                vertex_offset,
                context,
            )?;
        }
    }

    match (&mut a.positions, &b.positions) {
        (Positions::F32(a), Positions::F32(b)) => append_rows(a, b)?,
        (Positions::F64(a), Positions::F64(b)) => append_rows(a, b)?,
        _ => unreachable!("checked position precision"),
    }
    for (a, b) in [
        (&mut a.normals, &b.normals),
        (&mut a.bitangents, &b.bitangents),
    ] {
        if let (Some(a), Some(b)) = (a, b) {
            append_rows(&mut a.values, &b.values)?;
        }
    }
    if let (Some(a), Some(b)) = (&mut a.tangents, &b.tangents) {
        append_rows(&mut a.values, &b.values)?;
    }
    for (a, b) in a.texcoords.iter_mut().zip(&b.texcoords) {
        match (&mut a.values, &b.values) {
            (TexcoordValues::Vec2(a), TexcoordValues::Vec2(b)) => append_rows(a, b)?,
            (TexcoordValues::Vec3(a), TexcoordValues::Vec3(b)) => append_rows(a, b)?,
            _ => unreachable!("checked UV layout"),
        }
    }
    for (a, b) in a.colors.iter_mut().zip(&b.colors) {
        append_rows(&mut a.values, &b.values)?;
    }
    for (a, b) in a.custom_attributes.iter_mut().zip(&b.custom_attributes) {
        use CustomAttributeData::{F32, F64, I32, U32};
        match (&mut a.data, &b.data) {
            (F32(a), F32(b)) => append_rows(a, b)?,
            (F64(a), F64(b)) => append_rows(a, b)?,
            (I32(a), I32(b)) => append_rows(a, b)?,
            (U32(a), U32(b)) => append_rows(a, b)?,
            _ => unreachable!("checked custom attribute layout"),
        }
    }
    if let (Some(a), Some(b)) = (&mut a.smoothing_groups, &b.smoothing_groups) {
        append_rows(a, b)?;
    }
    if let (Some(a), Some(b)) = (&mut a.influences, &b.influences) {
        let offset = u32::try_from(a.joints.len()).expect("validated influence offsets");
        append_offsets(
            &mut a.offsets,
            b.offsets[1..].iter().copied(),
            offset,
            context,
        )?;
        append_rows(&mut a.joints, &b.joints)?;
        append_rows(&mut a.weights, &b.weights)?;
    }
    for (a, b) in a.morph_deltas.iter_mut().zip(&b.morph_deltas) {
        for (a, b) in [
            (&mut a.positions, &b.positions),
            (&mut a.normals, &b.normals),
            (&mut a.tangents, &b.tangents),
        ] {
            if let (Some(a), Some(b)) = (a, b) {
                append_morph(a, b, vertex_offset, context)?;
            }
        }
    }
    a.bounds = a.bounds.zip(b.bounds).map(|(a, b)| a.union(b));
    Ok(())
}

fn append_rows<T: Copy>(out: &mut Vec<T>, values: &[T]) -> Result<(), PostProcessError> {
    out.try_reserve(values.len())?;
    out.extend_from_slice(values);
    Ok(())
}

fn append_offsets(
    out: &mut Vec<u32>,
    values: impl ExactSizeIterator<Item = u32>,
    offset: u32,
    context: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    // Source validation and the combined row limits guarantee that each rebased value fits.
    out.try_reserve(values.len())?;
    for (index, value) in values.enumerate() {
        checkpoint(Some(context), index)?;
        out.push(value + offset);
    }
    Ok(())
}

fn append_morph(
    a: &mut MorphDelta,
    b: &MorphDelta,
    vertex_offset: u32,
    context: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    if let (MorphDelta::Dense(a), MorphDelta::Dense(b)) = (&mut *a, b) {
        return append_rows(a, b);
    }
    // A sparse omission retains the base value, including for absolute targets.
    if let MorphDelta::Dense(values) = a {
        let mut indices = Vec::new();
        append_offsets(&mut indices, 0..vertex_offset, 0, context)?;
        *a = MorphDelta::Sparse {
            indices,
            values: std::mem::take(values),
        };
    }
    let MorphDelta::Sparse { indices, values } = a else {
        return Err(PostProcessError::invalid(
            "unsupported morph delta encoding",
        ));
    };
    match b {
        MorphDelta::Dense(b) => {
            append_offsets(indices, 0..index32(b.len())?, vertex_offset, context)?;
            append_rows(values, b)
        }
        MorphDelta::Sparse {
            indices: b_indices,
            values: b_values,
        } => {
            append_offsets(indices, b_indices.iter().copied(), vertex_offset, context)?;
            append_rows(values, b_values)
        }
        _ => Err(PostProcessError::invalid(
            "unsupported morph delta encoding",
        )),
    }
}

struct MeshMerge {
    keep: MeshId,
    absorbed: Vec<MeshId>,
    draws: Vec<DrawMerge>,
    output: Vec<Primitive>,
}

fn merge_placements(
    scene: &mut Scene,
    rules: &MergeRules<'_>,
    preserve_placement_topology: bool,
    context: &mut PassContext<'_>,
) -> Result<(), PostProcessError> {
    if !scene.nodes.iter().any(|node| node.mesh_instances.len() > 1) {
        return Ok(());
    }
    let animated = animated_node_subtrees(scene, context)?;
    let mut uses = filled(scene.meshes.len(), 0usize)?;
    for instance in &scene.mesh_instances {
        uses[instance.mesh.index()] += 1;
    }
    let is_static = |id: MeshInstanceId| {
        let instance = &scene[id];
        let mesh = &scene[instance.mesh];
        uses[instance.mesh.index()] == 1
            && instance.skin.is_none()
            && instance.morph_weights.is_none()
            && instance
                .instance_transforms
                .as_ref()
                .is_none_or(|list| list.len() == 1)
            && mesh.morph_targets.is_empty()
            && !mesh.primitives.is_empty()
            && mesh
                .primitives
                .iter()
                .all(|p| p.influences.is_none() && !rules.ordered_draw(p))
    };

    let mut mesh_ids = filled(scene.meshes.len(), Some(MeshId(0)))?;
    let mut instance_ids = filled(scene.mesh_instances.len(), Some(MeshInstanceId(0)))?;
    let mut merges = Vec::new();
    for (node, animated) in scene.nodes.iter().zip(animated) {
        if animated || node.mesh_instances.len() < 2 {
            continue;
        }
        let mut instances = node.mesh_instances.iter().copied().peekable();
        while let Some(id) = instances.next() {
            context.check_cancelled()?;
            if !is_static(id) {
                continue;
            }
            let keep = &scene[id];
            let role = keep.collision_role;
            let mesh = &scene[keep.mesh];
            let mut last = mesh.primitives.last().expect("eligible mesh has draws");
            let mut count = mesh.primitives.len();
            let mut absorbed = Vec::new();
            let mut draws: Vec<DrawMerge> = Vec::new();
            let mut groups = HashSet::new();
            let mut positions = None;
            let mut preceding = id;
            while let Some(&candidate) = instances.peek() {
                context.check_cancelled()?;
                if preceding.0.checked_add(1) != Some(candidate.0) || !is_static(candidate) {
                    break;
                }
                let next = &scene[candidate];
                let other = &scene[next.mesh];
                let active = draws.last_mut().filter(|merge| merge.sources.end == count);
                let left = active.as_ref().map_or(last, |merge| &merge.draw);
                if keep.instance_transforms != next.instance_transforms
                    || role != next.collision_role
                    || mesh.name != other.name
                    || !same_metadata(&mesh.metadata, &other.metadata)
                    || !same_metadata(&keep.metadata, &next.metadata)
                    || !rules.can_join(left, &other.primitives[0])
                {
                    break;
                }

                // Positive group IDs are local to a logical mesh. Keep independent groups apart.
                if absorbed.is_empty() {
                    collect_groups(mesh, &mut groups, context)?;
                }
                if smoothing_groups(other).any(|group| groups.contains(&group)) {
                    break;
                }
                if preserve_placement_topology
                    && (role.is_visual() || role.is_manufacturable() || role.is_collision())
                {
                    // Contact analysis welds position seams. A shared vertex can
                    // turn separate closed hulls into one non-manifold shell.
                    let positions = match &mut positions {
                        Some(positions) => positions,
                        None => positions.insert(PositionSet::from_draws(
                            &mesh.primitives,
                            PositionPrecision::Gltf,
                            context,
                        )?),
                    };
                    let other_positions = PositionSet::from_draws(
                        &other.primitives,
                        PositionPrecision::Gltf,
                        context,
                    )?;
                    if positions.shares_vertex(&other_positions, context)? {
                        break;
                    }
                    positions.extend(other_positions, context)?;
                }
                collect_groups(other, &mut groups, context)?;

                let next_count = count
                    .checked_add(other.primitives.len())
                    .ok_or_else(|| PostProcessError::invalid("merged mesh draw count overflow"))?;
                if let Some(merge) = active {
                    append_draw(&mut merge.draw, &other.primitives[0], context)?;
                    merge.sources.end += 1;
                } else {
                    let mut draw = last.clone();
                    append_draw(&mut draw, &other.primitives[0], context)?;
                    draws.try_reserve(1)?;
                    draws.push(DrawMerge {
                        sources: count - 1..count + 1,
                        draw,
                    });
                }
                count = next_count;
                last = other.primitives.last().expect("eligible mesh has draws");
                absorbed.try_reserve(1)?;
                absorbed.push(next.mesh);
                mesh_ids[next.mesh.index()] = None;
                instance_ids[candidate.index()] = None;
                preceding = candidate;
                instances.next();
            }
            if !absorbed.is_empty() {
                let output = reserved(count - absorbed.len())?;
                merges.try_reserve(1)?;
                merges.push(MeshMerge {
                    keep: keep.mesh,
                    absorbed,
                    draws,
                    output,
                });
            }
        }
    }
    if merges.is_empty() {
        return Ok(());
    }

    assign_ids(&mut mesh_ids)?;
    assign_ids(&mut instance_ids)?;
    context.check_cancelled()?;
    for MeshMerge {
        keep,
        absorbed,
        draws,
        output,
    } in &mut merges
    {
        let source_index = scene[*keep].source_index;
        if absorbed
            .iter()
            .any(|&id| scene[id].source_index != source_index)
        {
            scene[*keep].source_index = None;
        }
        let mut retain = apply_draw_merges(std::mem::take(draws));
        for id in std::iter::once(*keep).chain(absorbed.iter().copied()) {
            output.extend(
                std::mem::take(&mut scene[id].primitives)
                    .into_iter()
                    .filter_map(|mut draw| retain(&mut draw).then_some(draw)),
            );
        }
        scene[*keep].primitives = std::mem::take(output);
    }
    compact_arenas(scene, &mesh_ids, &instance_ids);
    if context.arena_remap().is_some() {
        // After compaction, fill the removed slots with their surviving merge destinations.
        for merge in merges {
            let destination = mesh_ids[merge.keep.index()];
            for source in merge.absorbed {
                mesh_ids[source.index()] = destination;
            }
        }
        context.record_arena_edit(ArenaEdit::Meshes(mesh_ids));
    }
    Ok(())
}

pub(super) fn smoothing_groups(mesh: &LogicalMesh) -> impl Iterator<Item = u32> + '_ {
    mesh.primitives
        .iter()
        .filter_map(|p| p.smoothing_groups.as_deref())
        .flatten()
        .copied()
        .filter(|&group| group != 0)
}

pub(super) fn collect_groups(
    mesh: &LogicalMesh,
    groups: &mut HashSet<u32>,
    context: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    for (index, group) in smoothing_groups(mesh).enumerate() {
        checkpoint(Some(context), index)?;
        if !groups.contains(&group) {
            groups.try_reserve(1)?;
            groups.insert(group);
        }
    }
    Ok(())
}

pub(super) fn assign_ids<Id: From<u32>>(ids: &mut [Option<Id>]) -> Result<(), PostProcessError> {
    for (index, id) in ids.iter_mut().flatten().enumerate() {
        *id = Id::from(
            u32::try_from(index)
                .map_err(|_| PostProcessError::invalid("merged mesh arena exceeds u32 indices"))?,
        );
    }
    Ok(())
}

pub(super) fn compact_arenas(
    scene: &mut Scene,
    mesh_ids: &[Option<MeshId>],
    instance_ids: &[Option<MeshInstanceId>],
) {
    let mut meshes = mesh_ids.iter();
    scene
        .meshes
        .retain(|_| matches!(meshes.next(), Some(Some(_))));
    let mut instances = instance_ids.iter();
    scene.mesh_instances.retain_mut(|instance| {
        if matches!(instances.next(), Some(Some(_))) {
            instance.mesh = mesh_ids[instance.mesh.index()].expect("surviving instance has a mesh");
            true
        } else {
            false
        }
    });
    for node in &mut scene.nodes {
        node.mesh_instances.retain_mut(|id| {
            if let Some(mapped) = instance_ids[id.index()] {
                *id = mapped;
                true
            } else {
                false
            }
        });
    }
    for channel in scene
        .animations
        .iter_mut()
        .flat_map(|clip| &mut clip.channels)
    {
        match &mut channel.target {
            AnimationTarget::MeshInstanceMorphWeights(id)
            | AnimationTarget::SparseMorphWeight { instance: id, .. } => {
                *id = instance_ids[id.index()].expect("kept animated morph instance");
            }
            _ => {}
        }
    }
}
