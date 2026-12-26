use std::collections::{HashMap, HashSet};

use baozi_core::{Mat4, MeshId, NodeId, Scene, Skin};

use super::scene_references::has_blocking_geometry_pointer;
use super::topology::checkpoint;
use crate::{ArenaEdit, PassContext, PostProcessError, PostProcessPass};

const NAME: &str = "reorder_skin_palette";

/// Policy for non-joint scene nodes sitting between joints of a [`Skin`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum IntermediateJointPolicy {
    /// Keep only the authored `Skin.joints` nodes, reordered into DFS pre-order.
    Preserve,
    /// Promote non-joint ancestor nodes lying between skin joints (and along paths to
    /// `skin.skeleton` when it is an ancestor of a joint) into `Skin.joints` with bind-pose
    /// inverse bind matrices. Closes the skeleton tree without altering animated transforms
    /// or introducing shear.
    #[default]
    PromoteToJoints,
}

/// Direct mutation counts from [`ReorderSkinPalette`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReorderSkinPaletteStats {
    /// Skins whose joint palettes changed order or length.
    pub skins_reordered: usize,
    /// Intermediate scene nodes promoted into skin palettes.
    pub intermediates_promoted: usize,
    /// Shared logical meshes cloned so distinct skin permutations stay independent.
    pub meshes_cloned: usize,
}

/// Old-to-new lineage for one shared [`baozi_core::LogicalMesh`] cloned by
/// [`ReorderSkinPalette`] when bound skins require diverging joint remappings.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReorderSkinMeshSplit {
    /// Original mesh ID retained for the first remapping group.
    pub original_mesh: MeshId,
    /// Pre-pass [`baozi_core::LogicalMesh::source_index`] of `original_mesh`, captured before
    /// splitting cleared `source_index` on the resulting variants.
    pub origin_source_index: Option<u32>,
    /// All post-pass mesh IDs derived from `original_mesh` (`original_mesh` first, followed by
    /// each appended clone in deterministic instance-encounter order).
    pub meshes: Vec<MeshId>,
}

/// Detailed mutation summary and mesh-split lineage returned by
/// [`ReorderSkinPalette::run_with_report`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReorderSkinPaletteReport {
    /// Direct mutation counts.
    pub stats: ReorderSkinPaletteStats,
    /// Old-to-new mesh mapping for every shared logical mesh split by this pass.
    pub mesh_splits: Vec<ReorderSkinMeshSplit>,
}

/// Reorders each skin's joint palette into deterministic DFS pre-order (`parent < child` and
/// contiguous subtrees) and synchronously remaps skinned `InfluenceRows` joint indices.
///
/// If multiple [`baozi_core::MeshInstance`]s share one [`baozi_core::LogicalMesh`] with skins
/// requiring different effective joint remappings over the slots referenced by that mesh, the
/// mesh is cloned per distinct effective remapping so every instance remains exact.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReorderSkinPalette {
    /// How non-joint intermediate scene nodes between skin joints are handled.
    pub intermediates: IntermediateJointPolicy,
}

impl ReorderSkinPalette {
    /// Sets the intermediate-node policy.
    #[must_use]
    pub const fn with_intermediates(mut self, policy: IntermediateJointPolicy) -> Self {
        self.intermediates = policy;
        self
    }

    /// Reorders skin palettes and remaps influence rows, returning summary statistics.
    pub fn run_with_stats(
        &self,
        scene: &mut Scene,
        ctx: &mut PassContext<'_>,
    ) -> Result<ReorderSkinPaletteStats, PostProcessError> {
        self.run_with_report(scene, ctx).map(|report| report.stats)
    }

    /// Reorders skin palettes and remaps influence rows, returning summary statistics and the
    /// old-to-new lineage for every shared mesh cloned by diverging skin permutations.
    ///
    /// When `ctx` captures an [`crate::ArenaRemap`], mesh-split origins are also recorded into the
    /// remap automatically.
    pub fn run_with_report(
        &self,
        scene: &mut Scene,
        ctx: &mut PassContext<'_>,
    ) -> Result<ReorderSkinPaletteReport, PostProcessError> {
        ctx.check_cancelled()?;
        let mut report = ReorderSkinPaletteReport::default();
        if scene.skins.is_empty() {
            return Ok(report);
        }

        let worlds = scene.compute_world_transforms();
        let mut plans = Vec::new();
        plans.try_reserve_exact(scene.skins.len())?;
        for (skin_idx, skin) in scene.skins.iter().enumerate() {
            ctx.check_cancelled()?;
            plans.push(plan_skin(
                scene,
                skin,
                skin_idx,
                &worlds,
                self.intermediates,
                ctx,
            )?);
        }
        if plans.iter().all(|plan| !plan.changed) {
            return Ok(report);
        }

        if has_blocking_geometry_pointer(scene, ctx)? {
            ctx.warn(
                NAME,
                "opaque animation targets may reference skinned meshes or skin palettes; skipped skin palette reordering",
            );
            return Ok(report);
        }

        // Collect skinned instances grouped by MeshId without cloning full permutation vectors.
        let mut mesh_instances: HashMap<MeshId, Vec<(usize, usize)>> = HashMap::new();
        for (inst_idx, instance) in scene.mesh_instances.iter().enumerate() {
            checkpoint(Some(ctx), inst_idx)?;
            let Some(skin_id) = instance.skin else {
                continue;
            };
            if skin_id.index() >= plans.len() {
                return Err(PostProcessError::invalid(
                    "mesh instance references out-of-range skin",
                ));
            }
            if scene.mesh(instance.mesh).is_none() {
                return Err(PostProcessError::invalid(
                    "mesh instance references out-of-range mesh",
                ));
            }
            mesh_instances
                .entry(instance.mesh)
                .or_default()
                .push((inst_idx, skin_id.index()));
        }

        // Partition instances sharing a LogicalMesh by effective remapping over ONLY the joint
        // slots actually referenced by that mesh (avoiding unnecessary clones when skins differ
        // only on unused slots).
        struct MeshRemapGroup {
            skin_idx: usize,
            instances: Vec<usize>,
        }

        let mut mesh_ids: Vec<MeshId> = mesh_instances.keys().copied().collect();
        mesh_ids.sort_unstable();
        let mut mesh_groups: Vec<(MeshId, Vec<MeshRemapGroup>)> = Vec::new();
        mesh_groups.try_reserve_exact(mesh_ids.len())?;

        for mesh_id in mesh_ids {
            ctx.check_cancelled()?;
            let used_slots = collect_used_joint_slots(&scene[mesh_id], ctx)?;
            let pairs = &mesh_instances[&mesh_id];
            // Validate every referenced slot against every skin bound to this mesh before mutating.
            for &(_, skin_idx) in pairs {
                let perm = &plans[skin_idx].old_to_new;
                for &slot in &used_slots {
                    if (slot as usize) >= perm.len() {
                        return Err(PostProcessError::invalid(
                            "skin influence joint index out of palette range",
                        ));
                    }
                }
            }
            let mut groups: Vec<MeshRemapGroup> = Vec::new();
            for &(inst_idx, skin_idx) in pairs {
                let perm = &plans[skin_idx].old_to_new;
                if let Some(group) = groups.iter_mut().find(|group| {
                    let other = &plans[group.skin_idx].old_to_new;
                    used_slots
                        .iter()
                        .all(|&slot| perm[slot as usize] == other[slot as usize])
                }) {
                    group.instances.push(inst_idx);
                } else {
                    groups.push(MeshRemapGroup {
                        skin_idx,
                        instances: vec![inst_idx],
                    });
                }
            }
            mesh_groups.push((mesh_id, groups));
        }

        // Apply skin reorders.
        for (skin, plan) in scene.skins.iter_mut().zip(&plans) {
            if plan.changed {
                skin.joints = plan.new_joints.clone();
                skin.inverse_bind_matrices = plan.new_ibms.clone();
                report.stats.skins_reordered += 1;
                report.stats.intermediates_promoted += plan.promoted_count;
            }
        }

        // Track pre-pass origins when arena remapping is active and any mesh splits.
        let initial_mesh_count = scene.meshes.len();
        let mut mesh_origins: Option<Vec<Option<MeshId>>> = None;

        // Apply InfluenceRows remaps (cloning shared LogicalMeshes only when used-slot maps diverge).
        for (mesh_id, groups) in mesh_groups {
            ctx.check_cancelled()?;
            let diverges = groups.len() > 1;
            let origin_source_index = scene[mesh_id].source_index;
            let original = diverges.then(|| scene[mesh_id].clone());
            let mut split_meshes = if diverges {
                let mut list = Vec::new();
                list.try_reserve_exact(groups.len())?;
                list.push(mesh_id);
                if ctx.arena_remap().is_some() && mesh_origins.is_none() {
                    let mut origins = Vec::new();
                    origins.try_reserve_exact(initial_mesh_count)?;
                    for index in 0..initial_mesh_count {
                        origins.push(Some(MeshId(u32::try_from(index).map_err(|_| {
                            PostProcessError::invalid("mesh arena exceeds u32 IDs")
                        })?)));
                    }
                    mesh_origins = Some(origins);
                }
                scene[mesh_id].source_index = None;
                Some(list)
            } else {
                None
            };
            for (group_idx, group) in groups.iter().enumerate() {
                let perm = &plans[group.skin_idx].old_to_new;
                let target_mesh = if group_idx == 0 {
                    mesh_id
                } else {
                    let mut cloned = original
                        .as_ref()
                        .expect("original mesh cloned for diverging skin permutations")
                        .clone();
                    cloned.source_index = None;
                    let new_id =
                        MeshId(u32::try_from(scene.meshes.len()).map_err(|_| {
                            PostProcessError::invalid("mesh arena exceeds u32 IDs")
                        })?);
                    scene.meshes.try_reserve(1)?;
                    scene.meshes.push(cloned);
                    if let Some(origins) = &mut mesh_origins {
                        origins.try_reserve(1)?;
                        origins.push(Some(mesh_id));
                    }
                    if let Some(list) = &mut split_meshes {
                        list.push(new_id);
                    }
                    for &inst_idx in &group.instances {
                        scene.mesh_instances[inst_idx].mesh = new_id;
                    }
                    report.stats.meshes_cloned += 1;
                    new_id
                };
                if is_identity_perm(perm) {
                    continue;
                }
                for primitive in &mut scene[target_mesh].primitives {
                    let Some(rows) = &mut primitive.influences else {
                        continue;
                    };
                    for (idx, joint) in rows.joints.iter_mut().enumerate() {
                        checkpoint(Some(ctx), idx)?;
                        *joint = perm[*joint as usize];
                    }
                }
            }
            if let Some(meshes) = split_meshes {
                report.mesh_splits.try_reserve(1)?;
                report.mesh_splits.push(ReorderSkinMeshSplit {
                    original_mesh: mesh_id,
                    origin_source_index,
                    meshes,
                });
            }
        }

        if let Some(origins) = mesh_origins {
            ctx.record_arena_edit(ArenaEdit::MeshOrigins(origins));
        }

        Ok(report)
    }
}

impl PostProcessPass for ReorderSkinPalette {
    fn name(&self) -> &'static str {
        NAME
    }

    fn run(&self, scene: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        self.run_with_stats(scene, ctx).map(|_| ())
    }
}

struct SkinPlan {
    new_joints: Vec<NodeId>,
    new_ibms: Vec<Mat4>,
    old_to_new: Vec<u32>,
    promoted_count: usize,
    changed: bool,
}

fn collect_used_joint_slots(
    mesh: &baozi_core::LogicalMesh,
    ctx: &PassContext<'_>,
) -> Result<Vec<u32>, PostProcessError> {
    let mut seen = HashSet::new();
    for primitive in &mesh.primitives {
        let Some(rows) = &primitive.influences else {
            continue;
        };
        for (idx, &slot) in rows.joints.iter().enumerate() {
            checkpoint(Some(ctx), idx)?;
            seen.insert(slot);
        }
    }
    let mut slots: Vec<u32> = seen.into_iter().collect();
    slots.sort_unstable();
    Ok(slots)
}

fn parent_checked(scene: &Scene, node: NodeId) -> Result<Option<NodeId>, PostProcessError> {
    let Some(entry) = scene.node(node) else {
        return Err(PostProcessError::invalid(
            "skin hierarchy node out of range",
        ));
    };
    if let Some(parent) = entry.parent
        && scene.node(parent).is_none()
    {
        return Err(PostProcessError::invalid(
            "skin hierarchy parent node out of range",
        ));
    }
    Ok(entry.parent)
}

fn plan_skin(
    scene: &Scene,
    skin: &Skin,
    skin_idx: usize,
    worlds: &baozi_core::WorldTransforms,
    policy: IntermediateJointPolicy,
    ctx: &mut PassContext<'_>,
) -> Result<SkinPlan, PostProcessError> {
    let old_len = skin.joints.len();
    if old_len != skin.inverse_bind_matrices.len() {
        return Err(PostProcessError::invalid(format!(
            "skin {skin_idx}: joint count ({old_len}) does not match inverse bind matrix count ({})",
            skin.inverse_bind_matrices.len()
        )));
    }
    let mut authored_slot: HashMap<NodeId, usize> = HashMap::new();
    authored_slot.try_reserve(old_len)?;
    for (slot, &node) in skin.joints.iter().enumerate() {
        checkpoint(Some(ctx), slot)?;
        if scene.node(node).is_none() {
            return Err(PostProcessError::invalid("skin joint node out of range"));
        }
        if authored_slot.insert(node, slot).is_some() {
            return Err(PostProcessError::invalid(format!(
                "skin {skin_idx} contains duplicate joint node"
            )));
        }
    }
    if let Some(skeleton) = skin.skeleton
        && scene.node(skeleton).is_none()
    {
        return Err(PostProcessError::invalid(
            "skin skeleton root node out of range",
        ));
    }

    let mut effective_policy = policy;
    let mut promoted: Vec<NodeId> = Vec::new();
    let max_depth = scene.nodes.len();

    if effective_policy == IntermediateJointPolicy::PromoteToJoints {
        // Compute transitive ancestor closure between all joints (including `skin.skeleton`
        // whenever it is an ancestor of any joint) so a single run is strictly idempotent.
        let mut joint_set: HashSet<NodeId> = skin.joints.iter().copied().collect();
        let mut worklist: Vec<NodeId> = skin.joints.clone();
        let mut path = Vec::new();
        while let Some(node) = worklist.pop() {
            ctx.check_cancelled()?;
            path.clear();
            let mut cur = parent_checked(scene, node)?;
            let mut steps = 0usize;
            while let Some(ancestor) = cur {
                checkpoint(Some(ctx), steps)?;
                steps += 1;
                if steps > max_depth {
                    return Err(PostProcessError::invalid(
                        "skin hierarchy contains a parent cycle",
                    ));
                }
                if joint_set.contains(&ancestor) {
                    for &mid in &path {
                        if joint_set.insert(mid) {
                            promoted.push(mid);
                            worklist.push(mid);
                        }
                    }
                    break;
                }
                if skin.skeleton == Some(ancestor) {
                    for &mid in &path {
                        if joint_set.insert(mid) {
                            promoted.push(mid);
                            worklist.push(mid);
                        }
                    }
                    if joint_set.insert(ancestor) {
                        promoted.push(ancestor);
                        worklist.push(ancestor);
                    }
                    break;
                }
                path.push(ancestor);
                cur = parent_checked(scene, ancestor)?;
            }
        }
    }

    // Derive a well-conditioned shared mesh bind transform by scanning for the first authored
    // joint with both a finite invertible world transform and finite invertible IBM.
    let mut promoted_ibms: HashMap<NodeId, Mat4> = HashMap::new();
    if !promoted.is_empty() {
        let mesh_bind_world = skin
            .joints
            .iter()
            .zip(&skin.inverse_bind_matrices)
            .find_map(|(&joint, &ibm)| {
                let w = worlds[joint];
                if !w.is_finite() || !w.is_affine() || w.inverse().is_none() {
                    return None;
                }
                if !ibm.is_finite() || !ibm.is_affine() || ibm.inverse().is_none() {
                    return None;
                }
                let prod = w * ibm;
                (prod.is_finite() && prod.is_affine() && prod.inverse().is_some()).then_some(prod)
            });

        let mut can_promote = mesh_bind_world.is_some();
        if let Some(bind_world) = mesh_bind_world {
            promoted_ibms.try_reserve(promoted.len())?;
            for &node in &promoted {
                let inv = worlds[node]
                    .inverse()
                    .map(|inv| inv * bind_world)
                    .filter(|m| m.is_finite() && m.is_affine() && m.inverse().is_some());
                if let Some(ibm) = inv {
                    promoted_ibms.insert(node, ibm);
                } else {
                    can_promote = false;
                    break;
                }
            }
        }
        if !can_promote {
            ctx.warn(
                NAME,
                format!(
                    "skin {skin_idx}: singular bind or intermediate node transform prevents reliable intermediate promotion; falling back to Preserve"
                ),
            );
            promoted.clear();
            promoted_ibms.clear();
            effective_policy = IntermediateJointPolicy::Preserve;
        }
    }
    let _ = effective_policy;

    // Build all candidate nodes (authored joints first, then promoted intermediates in stable ID order).
    promoted.sort_unstable();
    let mut all_nodes = Vec::new();
    all_nodes.try_reserve_exact(old_len + promoted.len())?;
    all_nodes.extend_from_slice(&skin.joints);
    all_nodes.extend_from_slice(&promoted);

    let total = all_nodes.len();
    let mut local_index: HashMap<NodeId, usize> = HashMap::new();
    local_index.try_reserve(total)?;
    for (i, &node) in all_nodes.iter().enumerate() {
        local_index.insert(node, i);
    }

    // Induced tree over `all_nodes`: nearest ancestor belonging to `all_nodes`.
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); total];
    let mut roots: Vec<usize> = Vec::new();
    for (i, &node) in all_nodes.iter().enumerate() {
        ctx.check_cancelled()?;
        let mut parent_slot = None;
        let mut cur = parent_checked(scene, node)?;
        let mut steps = 0usize;
        while let Some(ancestor) = cur {
            checkpoint(Some(ctx), steps)?;
            steps += 1;
            if steps > max_depth {
                return Err(PostProcessError::invalid(
                    "skin hierarchy contains a parent cycle",
                ));
            }
            if let Some(&slot) = local_index.get(&ancestor) {
                parent_slot = Some(slot);
                break;
            }
            cur = parent_checked(scene, ancestor)?;
        }
        match parent_slot {
            Some(p) => children[p].push(i),
            None => roots.push(i),
        }
    }

    // Iterative DFS pre-order preserving sibling ordering.
    let mut dfs_order = Vec::new();
    dfs_order.try_reserve_exact(total)?;
    let mut stack = Vec::new();
    stack.try_reserve(total)?;
    for &root in roots.iter().rev() {
        stack.push(root);
    }
    while let Some(idx) = stack.pop() {
        ctx.check_cancelled()?;
        dfs_order.push(idx);
        for &child in children[idx].iter().rev() {
            stack.push(child);
        }
    }
    if dfs_order.len() != total {
        return Err(PostProcessError::invalid(
            "skin hierarchy contains an unreachable cycle",
        ));
    }

    let mut new_joints = Vec::new();
    new_joints.try_reserve_exact(total)?;
    let mut new_ibms = Vec::new();
    new_ibms.try_reserve_exact(total)?;
    let mut old_to_new = vec![0u32; old_len];

    for (new_slot, &candidate_idx) in dfs_order.iter().enumerate() {
        let node = all_nodes[candidate_idx];
        new_joints.push(node);
        let ibm = if let Some(&old_slot) = authored_slot.get(&node) {
            old_to_new[old_slot] = u32::try_from(new_slot)
                .map_err(|_| PostProcessError::invalid("skin palette exceeds u32 indices"))?;
            skin.inverse_bind_matrices[old_slot]
        } else {
            promoted_ibms[&node]
        };
        new_ibms.push(ibm);
    }

    let changed = !promoted.is_empty() || !is_identity_perm(&old_to_new);
    Ok(SkinPlan {
        new_joints,
        new_ibms,
        old_to_new,
        promoted_count: promoted.len(),
        changed,
    })
}

fn is_identity_perm(perm: &[u32]) -> bool {
    perm.iter()
        .enumerate()
        .all(|(index, &slot)| slot as usize == index)
}
