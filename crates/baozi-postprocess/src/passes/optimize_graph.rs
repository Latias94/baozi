use baozi_core::{
    AnimationTarget, AuthoredTransform, AuthoredTransform64, GltfPointerHost, Mat4, MeshInstanceId,
    Node, NodeId, Scene, ValidationError,
};

use super::scene_references::{
    animated_node_subtrees, animation_pointers, has_opaque_pointer_animation, is_pinned,
    node_pointer, transform_target, vrm_nodes,
};
use super::topology::checkpoint;
use super::vertex_map::{filled, reserved};
use crate::{PassContext, PostProcessError, PostProcessPass, context::ArenaEdit};

/// Collapses static nodes while preserving base-pose world placement and referenced frames.
/// A hoisted single placement uses a local instance transform when its offset is non-identity.
/// Folding decomposable local transforms preserves their representability as TRS.
/// Nodes with `baozi:pin = true` keep their authored local transforms and ancestor paths.
/// Rigid bodies, joints, and explicit collision owners also keep their local transforms and
/// parent paths.
/// Non-identity double-precision frames keep their parent paths because an instance transform
/// or a folded single-precision matrix cannot carry their full authored placement.
/// Authored hidden nodes, their direct children, and visibility animation targets survive.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct OptimizeGraph {
    /// Keep named nodes, including otherwise empty ones. Defaults to `false`.
    pub preserve_named_nodes: bool,
}

impl OptimizeGraph {
    /// Sets `preserve_named_nodes`.
    #[must_use]
    pub const fn with_preserve_named_nodes(mut self, value: bool) -> Self {
        self.preserve_named_nodes = value;
        self
    }
}

impl PostProcessPass for OptimizeGraph {
    fn name(&self) -> &'static str {
        "optimize_graph"
    }

    fn run(&self, scene: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        ctx.check_cancelled()?;
        if has_opaque_pointer_animation(scene, ctx)? {
            ctx.check_cancelled()?;
            ctx.warn(
                self.name(),
                "opaque animation targets may reference nodes; skipped graph optimization",
            );
            return Ok(());
        }

        u32::try_from(scene.nodes.len().saturating_sub(1))
            .map_err(|_| PostProcessError::invalid("node arena exceeds u32 indices"))?;
        let protected = protected_nodes(scene, self.preserve_named_nodes, ctx)?;
        let dynamic = animated_node_subtrees(scene, ctx)?;
        let plan = GraphPlan::build(scene, &protected, &dynamic, ctx)?;
        ctx.check_cancelled()?;
        if let Some(plan) = plan {
            ctx.record_arena_edit(ArenaEdit::Nodes(plan.apply(scene)?));
        }
        Ok(())
    }
}

fn protected_nodes(
    scene: &Scene,
    preserve_named_nodes: bool,
    ctx: &PassContext<'_>,
) -> Result<Vec<bool>, PostProcessError> {
    let mut protected = filled(scene.nodes.len(), false)?;
    // Keep the authored parent paths for targets that depend on their local frames.
    // Each walk stops when it reaches a path already marked by another target.
    let mut protect_path = |mut next: Option<NodeId>| -> Result<(), PostProcessError> {
        while let Some(id) = next {
            ctx.check_cancelled()?;
            let slot = protected
                .get_mut(id.index())
                .ok_or(ValidationError::InvalidId {
                    arena: "node",
                    id: id.0,
                })?;
            if std::mem::replace(slot, true) {
                break;
            }
            next = scene[id].parent;
        }
        Ok(())
    };

    for channel in scene.animations.iter().flat_map(|clip| &clip.channels) {
        ctx.check_cancelled()?;
        if let Some(node) = transform_target(&channel.target) {
            protect_path(Some(node))?;
        }
    }
    for skin in &scene.skins {
        protect_path(skin.skeleton)?;
        for &joint in &skin.joints {
            protect_path(Some(joint))?;
        }
    }
    for instance in &scene.mesh_instances {
        ctx.check_cancelled()?;
        if instance.skin.is_some()
            || instance.instance_transforms.is_some()
            || instance.collision_role.is_collision()
        {
            protect_path(Some(instance.node))?;
        }
    }
    for (index, node) in scene.nodes.iter().enumerate() {
        ctx.check_cancelled()?;
        if !node.cameras.is_empty()
            || !node.lights.is_empty()
            || node.rigid_body.is_some()
            || node.joint.is_some()
            || node.transform_pivot
            || node.transform_f64.is_some_and(|transform| {
                transform.to_matrix_f64() != AuthoredTransform64::IDENTITY.to_matrix_f64()
            })
            || is_pinned(&node.metadata)
        {
            protect_path(Some(NodeId(index as u32)))?;
        }
    }
    for (index, node) in vrm_nodes(scene).enumerate() {
        checkpoint(Some(ctx), index)?;
        if node.index() < scene.nodes.len() {
            protect_path(Some(node))?;
        }
    }

    for path in animation_pointers(scene) {
        ctx.check_cancelled()?;
        if let Some((_, node)) = node_pointer(path) {
            let keep = protected
                .get_mut(node.index())
                .ok_or(ValidationError::InvalidId {
                    arena: "node",
                    id: node.0,
                })?;
            *keep = true;
        }
    }
    for (keep, node) in protected.iter_mut().zip(&scene.nodes) {
        *keep |= !node.visible
            || node
                .parent
                .and_then(|parent| scene.node(parent))
                .is_some_and(|parent| !parent.visible)
            || !node.metadata.is_empty()
            || (preserve_named_nodes && node.name.is_some());
    }
    Ok(protected)
}

struct GraphPlan {
    nodes: Vec<Option<KeptNode>>,
    roots: Vec<NodeId>,
    mesh_nodes: Vec<Option<NodeId>>,
    baked_placements: Vec<(MeshInstanceId, Vec<AuthoredTransform>)>,
    remap: Vec<Option<NodeId>>,
}

struct KeptNode {
    parent: Option<NodeId>,
    transform: AuthoredTransform,
    children: Vec<NodeId>,
    mesh_instances: Vec<MeshInstanceId>,
}

impl GraphPlan {
    fn build(
        scene: &Scene,
        protected: &[bool],
        dynamic: &[bool],
        ctx: &PassContext<'_>,
    ) -> Result<Option<Self>, PostProcessError> {
        let count = scene.nodes.len();
        let mut nodes: Vec<Option<KeptNode>> = reserved(count)?;
        nodes.resize_with(count, || None);
        let mut roots = Vec::new();
        let mut mesh_nodes = filled(scene.mesh_instances.len(), None)?;
        let mut baked_placements = Vec::new();
        let mut visited = filled(count, false)?;
        let mut pending = reserved(scene.roots.len())?;
        for &id in scene.roots.iter().rev() {
            ctx.check_cancelled()?;
            let node = linked_node(scene, id, None)?;
            pending.push(Visit {
                id,
                parent: None,
                parent_world: None,
                transform: node.transform,
            });
        }

        while let Some(visit) = pending.pop() {
            ctx.check_cancelled()?;
            let index = visit.id.index();
            let node = &scene[visit.id];
            if std::mem::replace(&mut visited[index], true) {
                return Err(ValidationError::InvalidHierarchy(visit.id).into());
            }
            if !node.transform.is_valid() {
                return Err(ValidationError::InvalidTransform(visit.id).into());
            }

            let local = visit.transform.to_matrix();
            let world = to_world(visit.parent_world, local);
            // Append hoisted attachments before any surviving child branch to keep preorder.
            // Protected nodes keep their own attachment scope.
            let can_collapse = !protected[index]
                && (!dynamic[index] || node.children.is_empty() || local == Mat4::IDENTITY)
                && (node.mesh_instances.is_empty()
                    || (local.is_finite()
                        && world.is_finite()
                        && visit.parent.is_some_and(|parent| {
                            let parent_node = nodes[parent.index()].as_ref().unwrap();
                            !protected[parent.index()]
                                && parent_node.children.is_empty()
                                && !introduces_shear(
                                    parent_node.transform,
                                    visit.transform,
                                    parent_node.transform.to_matrix() * local,
                                )
                        })));
            let destination = if can_collapse
                && visit.queue_children(scene, &mut pending, world, Some(local), ctx)?
            {
                visit.parent
            } else {
                visit.queue_children(scene, &mut pending, world, None, ctx)?;
                let siblings = match visit.parent {
                    Some(parent) => &mut nodes[parent.index()].as_mut().unwrap().children,
                    None => &mut roots,
                };
                siblings.try_reserve(1)?;
                siblings.push(visit.id);
                nodes[index] = Some(KeptNode {
                    parent: visit.parent,
                    transform: visit.transform,
                    children: Vec::new(),
                    mesh_instances: Vec::new(),
                });
                Some(visit.id)
            };

            if !node.mesh_instances.is_empty() {
                let destination = destination.expect("placements have a surviving owner");
                let instances = &mut nodes[destination.index()].as_mut().unwrap().mesh_instances;
                instances.try_reserve(node.mesh_instances.len())?;
                // The parent world times this local transform evaluates exactly as `world`.
                let bake_placement = destination != visit.id && local != Mat4::IDENTITY;
                if bake_placement {
                    baked_placements.try_reserve(node.mesh_instances.len())?;
                }
                for &id in &node.mesh_instances {
                    ctx.check_cancelled()?;
                    let Some(slot) = mesh_nodes.get_mut(id.index()) else {
                        return Err(ValidationError::InvalidId {
                            arena: "mesh instance",
                            id: id.0,
                        }
                        .into());
                    };
                    if scene[id].node != visit.id || slot.replace(destination).is_some() {
                        return Err(ValidationError::InvalidInstance(id.index()).into());
                    }
                    if bake_placement {
                        let mut transforms = reserved(1)?;
                        transforms.push(visit.transform);
                        baked_placements.push((id, transforms));
                    }
                    instances.push(id);
                }
            }
        }

        if let Some(index) = visited.iter().position(|seen| !seen) {
            return Err(ValidationError::InvalidHierarchy(NodeId(index as u32)).into());
        }
        if let Some(index) = mesh_nodes.iter().position(Option::is_none) {
            return Err(ValidationError::InvalidInstance(index).into());
        }
        if nodes.iter().all(Option::is_some) {
            return Ok(None);
        }

        let mut remap = reserved(count)?;
        let mut next = 0usize;
        for node in &nodes {
            ctx.check_cancelled()?;
            remap.push(node.as_ref().map(|_| {
                let index = next;
                next += 1;
                NodeId(index as u32)
            }));
        }
        Ok(Some(Self {
            nodes,
            roots,
            mesh_nodes,
            baked_placements,
            remap,
        }))
    }

    fn apply(self, scene: &mut Scene) -> Result<Vec<Option<NodeId>>, ValidationError> {
        let Self {
            nodes,
            mut roots,
            mesh_nodes,
            baked_placements,
            remap,
        } = self;
        if let Some(vrm) = &mut scene.vrm {
            vrm.remap_references(|id| remap.get(id.index()).copied().flatten(), Some, Some)?;
        }
        let new_id = |old: NodeId| remap[old.index()].expect("node survived planning");
        let mut nodes = nodes.into_iter();
        scene.nodes.retain_mut(|node| {
            let Some(edit) = nodes.next().expect("one edit per original node") else {
                return false;
            };
            node.parent = edit.parent.map(new_id);
            if node.transform != edit.transform {
                node.transform_f64 = None;
            }
            node.transform = edit.transform;
            node.children = edit.children;
            for child in &mut node.children {
                *child = new_id(*child);
            }
            node.mesh_instances = edit.mesh_instances;
            true
        });
        for root in &mut roots {
            *root = new_id(*root);
        }
        scene.roots = roots;

        for (instance, owner) in scene.mesh_instances.iter_mut().zip(mesh_nodes) {
            instance.node = new_id(owner.expect("every instance was assigned a node"));
        }
        for (id, transforms) in baked_placements {
            scene[id].instance_transforms = Some(transforms);
        }
        for skin in &mut scene.skins {
            skin.skeleton = skin.skeleton.map(new_id);
            for joint in &mut skin.joints {
                *joint = new_id(*joint);
            }
        }
        for channel in scene
            .animations
            .iter_mut()
            .flat_map(|clip| &mut clip.channels)
        {
            match &mut channel.target {
                AnimationTarget::NodeTranslation(node)
                | AnimationTarget::NodeRotation(node)
                | AnimationTarget::NodeEulerRotation { node, .. }
                | AnimationTarget::NodeScale(node) => *node = new_id(*node),
                AnimationTarget::Pointer(path) => {
                    if let Some((pointer, node)) = node_pointer(path) {
                        let mapped = new_id(node);
                        if mapped != node {
                            *path = pointer
                                .with_host(GltfPointerHost::Node(mapped))
                                .expect("node pointer host type is unchanged")
                                .to_string();
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(remap)
    }
}

struct Visit {
    id: NodeId,
    parent: Option<NodeId>,
    parent_world: Option<Mat4>,
    transform: AuthoredTransform,
}

impl Visit {
    fn queue_children(
        &self,
        scene: &Scene,
        pending: &mut Vec<Self>,
        world: Mat4,
        fold: Option<Mat4>,
        ctx: &PassContext<'_>,
    ) -> Result<bool, PostProcessError> {
        let children = &scene[self.id].children;
        let checkpoint = pending.len();
        pending.try_reserve(children.len())?;
        let (parent, parent_world) = if fold.is_some() {
            (self.parent, self.parent_world)
        } else {
            (Some(self.id), Some(world))
        };
        for &id in children.iter().rev() {
            ctx.check_cancelled()?;
            let mut transform = linked_node(scene, id, Some(self.id))?.transform;
            if let Some(local) = fold {
                let child_local = transform.to_matrix();
                let folded = if local == Mat4::IDENTITY {
                    child_local
                } else {
                    local.mul_mat4(child_local)
                };
                let original_world = world.mul_mat4(child_local);
                // Reassociation can change rounded world coordinates or overflow the new local.
                // New local shear would make a previously exportable pair lossy in glTF.
                if !folded.is_finite()
                    || !folded.is_affine()
                    || !original_world.is_finite()
                    || to_world(parent_world, folded) != original_world
                    || (folded != child_local
                        && introduces_shear(self.transform, transform, folded))
                {
                    pending.truncate(checkpoint);
                    return Ok(false);
                }
                if folded != child_local {
                    transform = AuthoredTransform::Matrix(folded);
                }
            }
            pending.push(Self {
                id,
                parent,
                parent_world,
                transform,
            });
        }
        Ok(true)
    }
}

fn introduces_shear(parent: AuthoredTransform, child: AuthoredTransform, composed: Mat4) -> bool {
    let supports_trs = |transform: AuthoredTransform| {
        matches!(transform, AuthoredTransform::Trs { .. })
            || transform.to_matrix().is_trs_decomposable()
    };
    composed.is_finite()
        && composed.is_affine()
        && !composed.is_trs_decomposable()
        && supports_trs(parent)
        && supports_trs(child)
}

fn linked_node(
    scene: &Scene,
    id: NodeId,
    parent: Option<NodeId>,
) -> Result<&Node, PostProcessError> {
    scene
        .node(id)
        .filter(|node| node.parent == parent)
        .ok_or_else(|| ValidationError::InvalidHierarchy(id).into())
}

fn to_world(parent: Option<Mat4>, local: Mat4) -> Mat4 {
    parent.map_or(local, |parent| parent.mul_mat4(local))
}
