use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

use baozi_core::{
    AuthoredTransform64, GeometryRoleFlags, LogicalMesh, Mat4, MeshInstanceId, NodeId, Scene,
    SkinId, physics::robotics_geometry_parent,
};

use super::{
    optimize_meshes::{MergeRules, collect_groups, same_metadata, smoothing_groups},
    pretransform::{BakeTransform, mesh_local_material_lengths, preserves_lengths},
    scene_references::{
        animated_node_subtrees, animation_pointers, has_blocking_geometry_pointer, node_pointer,
        sortable_materials,
    },
    surface_positions::PositionPrecision,
    topology::checkpoint,
    vertex_map::{filled, reserved},
};
use crate::{PassContext, PostProcessError, PostProcessPass};

mod draws;
mod extent;
mod ordered_decals;
mod placement_edits;

use draws::{DrawBatches, is_triangle_draw};
use extent::{Affine64, ExtentLimit};
use placement_edits::{PlacementEdit, apply_placements};

/// Batches compatible triangle draws by material and geometry roles.
///
/// Static sibling attachments are baked into their common parent's local frame. Movable static
/// roots without collision roles can batch in scene space. Compatible skinned attachments share
/// a skin palette and retain their bind-space vertices. Node frames and references keep their IDs.
/// Mesh definitions still used outside a batch stay available.
/// Repeated placements and morphing attachments keep their placement boundaries.
/// Order-sensitive materials separate draw batches. Adjacent atlas-packed alpha decals can
/// share a draw in their original order on the same owner.
/// Placement groups that share exact vertex positions stay in separate logical meshes.
/// Static placement groups keep their original placements if baking would change surface welds
/// or collapse a triangle.
#[derive(Debug, Clone, Copy, Default)]
#[non_exhaustive]
pub struct BatchMaterials {
    /// Positive maximum vertex count for a batched primitive. `None` uses the index width limit.
    pub max_vertices: Option<usize>,
    /// Maximum side length of the world-space base-pose AABB when merging mesh placements.
    /// The limit is in scene length units and must be finite and positive. `None` allows any
    /// extent. Oversized placements stay separate.
    pub max_batch_extent: Option<f64>,
    extent_in_meters: bool,
    position_precision: PositionPrecision,
}

impl PartialEq for BatchMaterials {
    fn eq(&self, other: &Self) -> bool {
        // Keep equality reflexive even for limits that validation rejects.
        self.max_vertices == other.max_vertices
            && self.max_batch_extent.map(f64::to_bits) == other.max_batch_extent.map(f64::to_bits)
            && self.extent_in_meters == other.extent_in_meters
            && self.position_precision == other.position_precision
    }
}

impl Eq for BatchMaterials {}

impl BatchMaterials {
    /// Sets the maximum vertex count for a batched primitive.
    #[must_use]
    pub const fn with_max_vertices(mut self, value: Option<usize>) -> Self {
        self.max_vertices = value;
        self
    }

    /// Sets the maximum world-space extent of a batch of mesh placements.
    #[must_use]
    pub const fn with_max_batch_extent(mut self, value: Option<f64>) -> Self {
        self.max_batch_extent = value;
        self.extent_in_meters = false;
        self
    }

    pub(crate) const fn with_max_batch_extent_meters(mut self, meters: f64) -> Self {
        self.max_batch_extent = Some(meters);
        self.extent_in_meters = true;
        self
    }

    pub(crate) const fn for_gltf_output(mut self) -> Self {
        self.position_precision = PositionPrecision::Gltf;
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
        if self
            .max_batch_extent
            .is_some_and(|extent| !extent.is_finite() || extent <= 0.0)
        {
            return Err(PostProcessError::invalid(
                "material batching extent limit must be finite and positive",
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
        let max_extent = self.max_batch_extent.map(|extent| {
            if self.extent_in_meters {
                extent / scene.space.unit_scale_to_meters.unwrap_or(1.0)
            } else {
                extent
            }
        });
        if max_extent.is_some_and(|extent| !extent.is_finite() || extent <= 0.0) {
            return Err(PostProcessError::invalid(
                "material batching extent cannot be represented in scene units",
            ));
        }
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
            let (groups, worlds) = {
                let frames = Frames::new(scene, max_extent.is_some(), context)?;
                let groups =
                    placement_groups(scene, &rules, self.position_precision, &frames, context)?;
                (groups, frames.worlds)
            };
            let extent = max_extent.map(|max| ExtentLimit {
                max,
                worlds: &worlds,
            });
            let mut edits = Vec::new();
            for group in groups {
                if group.placements.len() > 1 {
                    group.stage(scene, &rules, &[], extent, &mut edits, context)?;
                }
            }
            ordered_decals::stage_placements(
                scene,
                &rules,
                &packed_blends,
                self.position_precision,
                extent,
                &mut edits,
                context,
            )?;
            if !edits.is_empty() {
                apply_placements(scene, edits, context)?;
            }
        }
        for mesh in &mut scene.meshes {
            context.check_cancelled()?;
            if mesh.primitives.len() < 2 {
                continue;
            }
            let mut batches = DrawBatches::new(&packed_blends);
            for draw in &mesh.primitives {
                batches.push(0, Cow::Borrowed(draw), &rules, context, |_| Ok(true))?;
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

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum PlacementScope {
    StaticRoot,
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
    position_precision: PositionPrecision,
    placements: Vec<Placement>,
    smoothing_groups: HashSet<u32>,
}

fn placement_groups(
    scene: &Scene,
    rules: &MergeRules<'_>,
    position_precision: PositionPrecision,
    frames: &Frames,
    context: &PassContext<'_>,
) -> Result<Vec<PlacementGroup>, PostProcessError> {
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
            let static_root = node.parent.is_none() && can_move && roles.is_visual();
            let scope = if static_root {
                PlacementScope::StaticRoot
            } else {
                PlacementScope::Static(parent.unwrap_or(instance.node))
            };
            let frame = if static_root || parent.is_some() {
                node.local_transform_f64()
            } else {
                AuthoredTransform64::IDENTITY
            };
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
            (scope, bake)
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
                position_precision,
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
    worlds: Vec<Affine64>,
}

impl Frames {
    fn new(
        scene: &Scene,
        collect_worlds: bool,
        context: &PassContext<'_>,
    ) -> Result<Self, PostProcessError> {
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
        let mut worlds = if collect_worlds {
            filled(count, AuthoredTransform64::IDENTITY.to_matrix_f64())?
        } else {
            Vec::new()
        };
        let mut pending = reserved(scene.roots.len())?;
        pending.extend_from_slice(&scene.roots);
        while let Some(id) = pending.pop() {
            context.check_cancelled()?;
            let index = id.index();
            let node = &scene[id];
            let parent = node.parent.map(NodeId::index);
            if collect_worlds {
                let local = node.local_transform_f64();
                let world = parent.map_or(local, |parent| {
                    AuthoredTransform64::Matrix(worlds[parent]).compose(local)
                });
                worlds[index] = world.to_matrix_f64();
            }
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
            worlds,
        })
    }
}
