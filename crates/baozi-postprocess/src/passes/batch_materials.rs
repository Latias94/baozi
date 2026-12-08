use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

use baozi_core::{
    AuthoredTransform64, GeometryRoleFlags, LogicalMesh, Mat4, MaterialId, MeshId, MeshInstanceId,
    NodeId, Primitive, Scene, SkinId, TopologyKind, physics::robotics_geometry_parent,
};

use super::{
    bounds::primitive_bounds,
    optimize_meshes::{
        MergeRules, append_draw, assign_ids, collect_groups, compact_arenas, matching_draws,
        same_metadata, smoothing_groups,
    },
    pretransform::{BakeTransform, mesh_local_material_lengths, preserves_lengths},
    scene_references::{
        animated_node_subtrees, animation_pointers, has_blocking_geometry_pointer, node_pointer,
        sortable_materials,
    },
    topology::{checkpoint, collinear},
    vertex_map::{filled, reserved},
};
use crate::{ArenaEdit, PassContext, PostProcessError, PostProcessErrorKind, PostProcessPass};

mod ordered_decals;

/// Batches compatible triangle draws by material and geometry roles.
///
/// Static sibling attachments are baked into their common parent's local frame. Compatible
/// skinned attachments share a skin palette and retain their bind-space vertices. Node frames
/// and references keep their IDs. Mesh definitions still used outside a batch stay available.
/// Repeated placements and morphing attachments keep their placement boundaries.
/// Order-sensitive materials separate draw batches. Adjacent atlas-packed alpha decals can
/// share a draw in their original order on the same owner.
/// Static placement groups keep their original placements if baking would collapse a triangle.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct BatchMaterials {
    /// Positive maximum vertex count for a batched primitive. `None` uses the index width limit.
    pub max_vertices: Option<usize>,
}

impl BatchMaterials {
    /// Sets the maximum vertex count for a batched primitive.
    #[must_use]
    pub const fn with_max_vertices(mut self, value: Option<usize>) -> Self {
        self.max_vertices = value;
        self
    }
}

impl PostProcessPass for BatchMaterials {
    fn name(&self) -> &'static str {
        "batch_materials"
    }

    fn validate(&self, _: &Scene) -> Result<(), PostProcessError> {
        if self.max_vertices == Some(0) {
            return Err(PostProcessError::invalid(
                "material batching vertex limit must be positive",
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
        if let Some(token) = context.cancellation() {
            scene.validate_with_cancellation(token)?;
        } else {
            scene.validate()?;
        }
        if has_blocking_geometry_pointer(scene, context)? {
            context.warn(
                self.name(),
                "skipped material batching due to opaque animation targets",
            );
            return Ok(());
        }

        let sortable = sortable_materials(scene, context)?;
        let packed_blends = ordered_decals::materials(scene, context)?;
        let rules = MergeRules {
            max_vertices: self.max_vertices.unwrap_or(usize::MAX),
            sortable: &sortable,
        };
        if scene.mesh_instances.len() >= 2 {
            let mut edits = Vec::new();
            for group in placement_groups(scene, &rules, context)? {
                if group.placements.len() > 1 {
                    group.stage(scene, &rules, &[], &mut edits, context)?;
                }
            }
            ordered_decals::stage_placements(scene, &rules, &packed_blends, &mut edits, context)?;
            if !edits.is_empty() {
                apply_placements(scene, edits, context)?;
            }
        }
        for mesh in &mut scene.meshes {
            context.check_cancelled()?;
            if mesh.primitives.len() < 2 {
                continue;
            }
            let mut batches = DrawBatches {
                packed_blends: &packed_blends,
                ..Default::default()
            };
            for draw in &mesh.primitives {
                batches.push(0, Cow::Borrowed(draw), &rules, context)?;
            }
            if batches.draws.len() != mesh.primitives.len() {
                let mut output = reserved(batches.draws.len())?;
                for draw in batches.draws {
                    output.push(draw.finish(context)?);
                }
                mesh.primitives = output;
            }
        }
        context.check_cancelled()
    }
}

struct Draw<'a> {
    source: usize,
    primitive: Cow<'a, Primitive>,
}

impl Draw<'_> {
    fn finish(self, context: &PassContext<'_>) -> Result<Primitive, PostProcessError> {
        match self.primitive {
            Cow::Borrowed(draw) => Ok(draw.clone()),
            Cow::Owned(mut draw) => {
                draw.bounds = primitive_bounds(&draw, false, context)?.0;
                Ok(draw)
            }
        }
    }
}

#[derive(Default)]
struct DrawBatches<'a> {
    draws: Vec<Draw<'a>>,
    active: HashMap<Option<MaterialId>, Vec<usize>>,
    packed_blends: &'a [bool],
}

impl<'a> DrawBatches<'a> {
    fn push(
        &mut self,
        source: usize,
        primitive: Cow<'a, Primitive>,
        rules: &MergeRules<'_>,
        context: &PassContext<'_>,
    ) -> Result<Option<usize>, PostProcessError> {
        context.check_cancelled()?;
        if rules.ordered_draw(&primitive) {
            self.active.clear();
            if ordered_decals::can_append(&primitive, self.packed_blends)
                && is_triangle_draw(&primitive)
                && let Some(previous) = self.draws.last_mut()
                && matching_draws(&previous.primitive, &primitive)
                && rules.fits(&previous.primitive, &primitive)
            {
                append_draw(previous.primitive.to_mut(), &primitive, context)?;
                return Ok(Some(previous.source));
            }
        } else if is_triangle_draw(&primitive) {
            self.active.try_reserve(1)?;
            let active = self.active.entry(primitive.material).or_default();
            if let Some(index) = active
                .iter_mut()
                .find(|index| matching_draws(&self.draws[**index].primitive, &primitive))
            {
                let batch = &mut self.draws[*index];
                if rules.fits(&batch.primitive, &primitive) {
                    append_draw(batch.primitive.to_mut(), &primitive, context)?;
                    return Ok(Some(batch.source));
                }
                *index = self.draws.len();
            } else {
                active.try_reserve(1)?;
                active.push(self.draws.len());
            }
        }
        self.draws.try_reserve(1)?;
        self.draws.push(Draw { source, primitive });
        Ok(None)
    }
}

fn is_triangle_draw(draw: &Primitive) -> bool {
    draw.topology == TopologyKind::Triangles && draw.corner_count() != 0
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum PlacementScope {
    Static(NodeId),
    Skin(Option<NodeId>),
    SkinOnOwner(NodeId),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct PlacementKey {
    scope: PlacementScope,
    skin: Option<SkinId>,
    roles: GeometryRoleFlags,
}

struct Placement {
    id: MeshInstanceId,
    bake: Option<BakeTransform>,
}

struct PlacementGroup {
    scope: PlacementScope,
    placements: Vec<Placement>,
    smoothing_groups: HashSet<u32>,
}

fn placement_groups(
    scene: &Scene,
    rules: &MergeRules<'_>,
    context: &PassContext<'_>,
) -> Result<Vec<PlacementGroup>, PostProcessError> {
    let frames = Frames::new(scene, context)?;
    let material_lengths = mesh_local_material_lengths(scene, context)?;
    let mut by_key: HashMap<PlacementKey, Vec<usize>> = HashMap::new();
    let mut groups: Vec<PlacementGroup> = Vec::new();
    for (id, instance) in scene.mesh_instances_iter() {
        context.check_cancelled()?;
        let mesh = &scene[instance.mesh];
        if instance.morph_weights.is_some()
            || !mesh.morph_targets.is_empty()
            || mesh.primitives.is_empty()
            || mesh.primitives.iter().any(|draw| {
                !is_triangle_draw(draw)
                    || rules.ordered_draw(draw)
                    || (instance.skin.is_none() && draw.influences.is_some())
            })
        {
            continue;
        }
        let node = &scene[instance.node];
        let roles = instance.collision_role;
        let can_move = node.children.is_empty()
            && !frames.anchored[instance.node.index()]
            && frames.contact[instance.node.index()].can_move(roles);
        let (scope, bake) = if instance.skin.is_some() {
            if instance.instance_transforms.is_some() {
                continue;
            }
            // The skin palette maps bind-space rows directly to the scene. A vertex with no
            // active weight falls back to the node transform in the core evaluator.
            let scope = if can_move && fully_weighted(mesh, context)? {
                PlacementScope::Skin(frames.skin_scope[instance.node.index()])
            } else {
                PlacementScope::SkinOnOwner(instance.node)
            };
            (scope, None)
        } else {
            if frames.dynamic[instance.node.index()] {
                continue;
            }
            let local = match instance.instance_transforms.as_deref() {
                None => AuthoredTransform64::IDENTITY,
                Some([local]) => AuthoredTransform64::from(*local),
                _ => continue,
            };
            let parent = node.parent.filter(|parent| {
                can_move
                    && !scene[*parent].is_site
                    && frames.contact[parent.index()].can_receive(roles)
            });
            let owner = parent.unwrap_or(instance.node);
            let frame = parent.map_or(AuthoredTransform64::IDENTITY, |_| {
                node.local_transform_f64()
            });
            let relative = frame.compose(local).to_matrix_f64();
            let bake = if relative == AuthoredTransform64::IDENTITY.to_matrix_f64() {
                None
            } else {
                let narrow =
                    Mat4::from_cols_array_2d(relative.map(|column| column.map(|v| v as f32)));
                if material_lengths[instance.mesh.index()] && !preserves_lengths(narrow) {
                    continue;
                }
                let Some(bake) = BakeTransform::from_matrix_f64(relative) else {
                    continue;
                };
                Some(bake)
            };
            (PlacementScope::Static(owner), bake)
        };

        let key = PlacementKey {
            scope,
            skin: instance.skin,
            roles,
        };
        by_key.try_reserve(1)?;
        let candidates = by_key.entry(key).or_default();
        let mut destination = None;
        for &index in candidates.iter() {
            context.check_cancelled()?;
            let group = &groups[index];
            let first = &scene[group.placements[0].id];
            if same_metadata(&instance.metadata, &first.metadata)
                && same_metadata(&mesh.metadata, &scene[first.mesh].metadata)
                && smoothing_groups(mesh).all(|id| !group.smoothing_groups.contains(&id))
            {
                destination = Some(index);
                break;
            }
        }
        let index = if let Some(index) = destination {
            index
        } else {
            groups.try_reserve(1)?;
            candidates.try_reserve(1)?;
            let index = groups.len();
            groups.push(PlacementGroup {
                scope,
                placements: Vec::new(),
                smoothing_groups: HashSet::new(),
            });
            candidates.push(index);
            index
        };
        let group = &mut groups[index];
        collect_groups(mesh, &mut group.smoothing_groups, context)?;
        group.placements.try_reserve(1)?;
        group.placements.push(Placement { id, bake });
    }
    Ok(groups)
}

fn fully_weighted(mesh: &LogicalMesh, context: &PassContext<'_>) -> Result<bool, PostProcessError> {
    for primitive in &mesh.primitives {
        let Some(rows) = &primitive.influences else {
            return Ok(false);
        };
        for (index, range) in rows.offsets.windows(2).enumerate() {
            checkpoint(Some(context), index)?;
            if !rows.weights[range[0] as usize..range[1] as usize]
                .iter()
                .any(|&weight| weight > 0.0)
            {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

struct PlacementEdit {
    keep: MeshInstanceId,
    owner: NodeId,
    absorbed: Vec<MeshInstanceId>,
    draws: Vec<Primitive>,
}

impl PlacementGroup {
    fn stage(
        &self,
        scene: &Scene,
        rules: &MergeRules<'_>,
        packed_blends: &[bool],
        edits: &mut Vec<PlacementEdit>,
        context: &PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        let count = self.placements.len();
        let mut parents = reserved(count)?;
        parents.extend(0..count);
        let mut batches = DrawBatches {
            packed_blends,
            ..Default::default()
        };
        for (source, placement) in self.placements.iter().enumerate() {
            let instance = &scene[placement.id];
            for draw in &scene[instance.mesh].primitives {
                let draw = if let Some(bake) = &placement.bake {
                    context.check_cancelled()?;
                    let mut baked = draw.clone();
                    if let Err(error) = bake.primitive(&mut baked, context) {
                        if matches!(error.kind(), PostProcessErrorKind::Invalid(_)) {
                            return Ok(());
                        }
                        return Err(error);
                    }
                    if collapses_triangle(draw, &baked, context)? {
                        return Ok(());
                    }
                    Cow::Owned(baked)
                } else {
                    Cow::Borrowed(draw)
                };
                if let Some(first) = batches.push(source, draw, rules, context)? {
                    let a = batch_root(&mut parents, first);
                    let b = batch_root(&mut parents, source);
                    parents[a.max(b)] = a.min(b);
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
                owner: match self.scope {
                    PlacementScope::Static(owner) => owner,
                    _ => scene[keep].node,
                },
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

fn apply_placements(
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
    let mut moved = filled(scene.mesh_instances.len(), false)?;
    let mut incoming = filled(scene.nodes.len(), 0usize)?;
    let mut uses = filled(mesh_count, 0usize)?;
    for instance in &scene.mesh_instances {
        context.check_cancelled()?;
        uses[instance.mesh.index()] += 1;
    }
    let mut replacements = filled(mesh_count, Replacement::Unused)?;
    for (index, edit) in edits.iter().enumerate() {
        context.check_cancelled()?;
        if scene[edit.keep].node != edit.owner {
            moved[edit.keep.index()] = true;
            incoming[edit.owner.index()] += 1;
        }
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
    scene.meshes.try_reserve(edits.len())?;
    for (node, count) in scene.nodes.iter_mut().zip(incoming) {
        node.mesh_instances.try_reserve(count)?;
    }
    context.check_cancelled()?;

    let aliases = if context.arena_remap().is_some() {
        let mut aliases = reserved(mesh_count)?;
        aliases.extend(mesh_ids[..mesh_count].iter().zip(replacements).map(
            |(&survivor, replacement)| {
                survivor.or_else(|| match replacement {
                    Replacement::One(index) => mesh_ids[mesh_count + index],
                    _ => None,
                })
            },
        ));
        Some(aliases)
    } else {
        None
    };
    for node in &mut scene.nodes {
        node.mesh_instances.retain(|id| !moved[id.index()]);
    }
    for edit in edits {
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
            scene[edit.keep].node = edit.owner;
            scene[edit.owner].mesh_instances.push(edit.keep);
        }
    }
    compact_arenas(scene, &mesh_ids, &instance_ids);
    if let Some(aliases) = aliases {
        context.record_arena_edit(ArenaEdit::Meshes(aliases));
    }
    Ok(())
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

#[derive(Clone, Copy, Default)]
struct Contact {
    filtered: bool,
    collider: bool,
    fallback: bool,
    child_collider: bool,
}

impl Contact {
    fn can_move(self, roles: GeometryRoleFlags) -> bool {
        if roles.is_collision() {
            !self.fallback
        } else {
            !roles.is_structural_mass() || !self.collider
        }
    }

    fn can_receive(self, roles: GeometryRoleFlags) -> bool {
        if roles.is_collision() {
            !self.filtered && (self.collider || !self.fallback)
        } else {
            !roles.is_structural_mass() || !(self.filtered || self.collider || self.child_collider)
        }
    }
}

struct Frames {
    anchored: Vec<bool>,
    dynamic: Vec<bool>,
    skin_scope: Vec<Option<NodeId>>,
    contact: Vec<Contact>,
}

impl Frames {
    fn new(scene: &Scene, context: &PassContext<'_>) -> Result<Self, PostProcessError> {
        let count = scene.nodes.len();
        let mut dynamic = animated_node_subtrees(scene, context)?;
        let mut protected = filled(count, false)?;
        for skin in &scene.skins {
            for node in skin.skeleton.into_iter().chain(skin.joints.iter().copied()) {
                context.check_cancelled()?;
                protected[node.index()] = true;
            }
        }
        let mut contact = filled(count, Contact::default())?;
        for [a, b] in &scene.collision_filter_pairs {
            context.check_cancelled()?;
            for id in [a, b] {
                protected[id.index()] = true;
                contact[id.index()].filtered = true;
            }
        }
        for instance in &scene.mesh_instances {
            context.check_cancelled()?;
            let owner = robotics_geometry_parent(&scene[instance.node]).unwrap_or(instance.node);
            let state = &mut contact[owner.index()];
            state.collider |= instance.collision_role.is_collision();
            state.fallback |= instance.collision_role.is_structural_mass()
                && !instance.collision_role.is_collision();
        }
        for (id, node) in scene.nodes_iter() {
            context.check_cancelled()?;
            if contact[id.index()].collider
                && let Some(parent) = node.parent
            {
                contact[parent.index()].child_collider = true;
            }
        }
        let mut visibility = filled(count, false)?;
        for path in animation_pointers(scene) {
            context.check_cancelled()?;
            if let Some((_, node)) = node_pointer(path) {
                visibility[node.index()] = true;
            }
        }

        let mut anchored = filled(count, false)?;
        let mut skin_scope = filled(count, None::<NodeId>)?;
        let mut pending = reserved(scene.roots.len())?;
        pending.extend_from_slice(&scene.roots);
        while let Some(id) = pending.pop() {
            context.check_cancelled()?;
            let index = id.index();
            let node = &scene[id];
            let parent = node.parent.map(NodeId::index);
            visibility[index] |= parent.is_some_and(|parent| visibility[parent]);
            dynamic[index] |= visibility[index];
            anchored[index] = dynamic[index]
                || protected[index]
                || !node.visible
                || node.is_site
                || node.transform_pivot
                || node.rigid_body.is_some()
                || node.joint.is_some()
                || !node.cameras.is_empty()
                || !node.lights.is_empty()
                || !node.metadata.is_empty();
            skin_scope[index] = if anchored[index] {
                Some(id)
            } else {
                parent.and_then(|parent| skin_scope[parent])
            };
            pending.try_reserve(node.children.len())?;
            pending.extend_from_slice(&node.children);
        }
        Ok(Self {
            anchored,
            dynamic,
            skin_scope,
            contact,
        })
    }
}
