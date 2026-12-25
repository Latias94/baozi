use std::collections::{HashMap, HashSet};

use baozi_core::{Mat4, MeshId, NodeId, Scene, Skin};

use super::scene_references::has_blocking_geometry_pointer;
use super::topology::checkpoint;
use crate::{PassContext, PostProcessError, PostProcessPass};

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

/// Reorders each skin's joint palette into deterministic DFS pre-order (`parent < child` and
/// contiguous subtrees) and synchronously remaps skinned `InfluenceRows` joint indices.
///
/// If multiple [`baozi_core::MeshInstance`]s share one [`baozi_core::LogicalMesh`] with skins
/// requiring different palette permutations, the mesh is cloned per distinct permutation so
/// every instance remains exact.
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
        ctx.check_cancelled()?;
        let mut stats = ReorderSkinPaletteStats::default();
        if scene.skins.is_empty() {
            return Ok(stats);
        }

        let worlds = scene.compute_world_transforms();
        let mut plans = Vec::new();
        plans.try_reserve_exact(scene.skins.len())?;
        for skin in &scene.skins {
            ctx.check_cancelled()?;
            plans.push(plan_skin(scene, skin, &worlds, self.intermediates, ctx)?);
        }
        if plans.iter().all(|plan| !plan.changed) {
            return Ok(stats);
        }

        struct MeshRemapGroup {
            perm: Vec<u32>,
            instances: Vec<usize>,
        }

        // Check whether any LogicalMesh needs cloning because multiple skins disagree on remap.
        let mut mesh_perms: HashMap<MeshId, Vec<MeshRemapGroup>> = HashMap::new();
        for (inst_idx, instance) in scene.mesh_instances.iter().enumerate() {
            checkpoint(Some(ctx), inst_idx)?;
            let Some(skin_id) = instance.skin else {
                continue;
            };
            let perm = &plans[skin_id.index()].old_to_new;
            let groups = mesh_perms.entry(instance.mesh).or_default();
            if let Some(group) = groups.iter_mut().find(|group| &group.perm == perm) {
                group.instances.push(inst_idx);
            } else {
                groups.push(MeshRemapGroup {
                    perm: perm.clone(),
                    instances: vec![inst_idx],
                });
            }
        }

        let needs_mesh_clone = mesh_perms.values().any(|groups| groups.len() > 1);
        if needs_mesh_clone && has_blocking_geometry_pointer(scene, ctx)? {
            ctx.warn(
                NAME,
                "opaque animation targets may reference shared skinned meshes; skipped skin palette reordering",
            );
            return Ok(stats);
        }

        // Apply skin reorders.
        for (skin, plan) in scene.skins.iter_mut().zip(&plans) {
            if plan.changed {
                skin.joints = plan.new_joints.clone();
                skin.inverse_bind_matrices = plan.new_ibms.clone();
                stats.skins_reordered += 1;
                stats.intermediates_promoted += plan.promoted_count;
            }
        }

        // Apply InfluenceRows remaps (cloning shared LogicalMeshes when permutations diverge).
        let mut mesh_ids: Vec<MeshId> = mesh_perms.keys().copied().collect();
        mesh_ids.sort_unstable();
        for mesh_id in mesh_ids {
            ctx.check_cancelled()?;
            let groups = &mesh_perms[&mesh_id];
            // Snapshot original un-remapped mesh before group 0 mutates it in place.
            let original = (groups.len() > 1).then(|| scene[mesh_id].clone());
            for (group_idx, group) in groups.iter().enumerate() {
                let perm = &group.perm;
                let instances = &group.instances;
                let target_mesh = if group_idx == 0 {
                    mesh_id
                } else {
                    let cloned = original
                        .as_ref()
                        .expect("original mesh cloned for diverging skin permutations")
                        .clone();
                    let new_id =
                        MeshId(u32::try_from(scene.meshes.len()).map_err(|_| {
                            PostProcessError::invalid("mesh arena exceeds u32 IDs")
                        })?);
                    scene.meshes.try_reserve(1)?;
                    scene.meshes.push(cloned);
                    for &inst_idx in instances {
                        scene.mesh_instances[inst_idx].mesh = new_id;
                    }
                    stats.meshes_cloned += 1;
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
                        let mapped = *perm.get(*joint as usize).ok_or_else(|| {
                            PostProcessError::invalid(
                                "skin influence joint index out of palette range",
                            )
                        })?;
                        *joint = mapped;
                    }
                }
            }
        }

        Ok(stats)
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

fn plan_skin(
    scene: &Scene,
    skin: &Skin,
    worlds: &baozi_core::WorldTransforms,
    policy: IntermediateJointPolicy,
    ctx: &PassContext<'_>,
) -> Result<SkinPlan, PostProcessError> {
    let old_len = skin.joints.len();
    let mut authored_slot: HashMap<NodeId, usize> = HashMap::new();
    authored_slot.try_reserve(old_len)?;
    for (slot, &node) in skin.joints.iter().enumerate() {
        if scene.node(node).is_none() {
            return Err(PostProcessError::invalid("skin joint node out of range"));
        }
        authored_slot.insert(node, slot);
    }

    let mut joint_set: HashSet<NodeId> = skin.joints.iter().copied().collect();
    let mut promoted: Vec<NodeId> = Vec::new();
    if policy == IntermediateJointPolicy::PromoteToJoints {
        let mut path = Vec::new();
        for &joint in &skin.joints {
            ctx.check_cancelled()?;
            path.clear();
            let mut cur = scene[joint].parent;
            while let Some(ancestor) = cur {
                if joint_set.contains(&ancestor) {
                    for &mid in &path {
                        if joint_set.insert(mid) {
                            promoted.push(mid);
                        }
                    }
                    break;
                }
                if skin.skeleton == Some(ancestor) {
                    for &mid in &path {
                        if joint_set.insert(mid) {
                            promoted.push(mid);
                        }
                    }
                    if joint_set.insert(ancestor) {
                        promoted.push(ancestor);
                    }
                    break;
                }
                path.push(ancestor);
                cur = scene[ancestor].parent;
            }
        }
    }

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

    // Induced tree over `all_nodes`: nearest ancestor belonging to `joint_set`.
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); total];
    let mut roots: Vec<usize> = Vec::new();
    for (i, &node) in all_nodes.iter().enumerate() {
        ctx.check_cancelled()?;
        let mut parent_slot = None;
        let mut cur = scene[node].parent;
        while let Some(ancestor) = cur {
            if let Some(&slot) = local_index.get(&ancestor) {
                parent_slot = Some(slot);
                break;
            }
            cur = scene[ancestor].parent;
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

    // Derive shared mesh bind transform for promoted intermediates so `world * ibm` matches bind pose.
    let mesh_bind_world = skin
        .joints
        .first()
        .zip(skin.inverse_bind_matrices.first())
        .map(|(&j0, &ibm0)| worlds[j0] * ibm0)
        .filter(|m| m.is_finite() && m.is_affine())
        .unwrap_or(Mat4::IDENTITY);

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
            worlds[node]
                .inverse()
                .map(|inv| inv * mesh_bind_world)
                .filter(|m| m.is_finite() && m.is_affine())
                .unwrap_or(Mat4::IDENTITY)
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
