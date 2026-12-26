use std::collections::HashSet;

use baozi_core::NodeId;
use baozi_import::{ImportContext, ImportError};
use serde::Deserialize;

use super::{
    RawVec3, report_corruption, report_quirk, report_warning, sentinel_index, sentinel_index_vec,
};
use crate::schema::{Document, id};
use crate::vrm::{
    VrmCollider, VrmColliderGroup, VrmColliderShape, VrmSphere, VrmSpring, VrmSpringBone,
    VrmSpringJoint,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RawV0SecondaryAnimation {
    bone_groups: Option<Vec<RawV0BoneGroup>>,
    collider_groups: Option<Vec<RawV0ColliderGroup>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawV0ColliderGroup {
    #[serde(default, deserialize_with = "sentinel_index")]
    node: Option<usize>,
    colliders: Option<Vec<RawV0Collider>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawV0Collider {
    offset: Option<RawVec3>,
    radius: Option<f32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawV0BoneGroup {
    comment: Option<String>,
    // Official VRM 0.x spec typo "stiffiness"; also accept "stiffness" in Lenient mode.
    stiffiness: Option<f32>,
    stiffness: Option<f32>,
    gravity_power: Option<f32>,
    gravity_dir: Option<RawVec3>,
    drag_force: Option<f32>,
    #[serde(default, deserialize_with = "sentinel_index")]
    center: Option<usize>,
    hit_radius: Option<f32>,
    #[serde(default, deserialize_with = "sentinel_index_vec")]
    bones: Vec<Option<usize>>,
    #[serde(default, deserialize_with = "sentinel_index_vec")]
    collider_groups: Vec<Option<usize>>,
}

pub(super) fn convert_secondary_animation(
    raw: RawV0SecondaryAnimation,
    spec_version: &str,
    doc: &Document,
    ctx: &mut ImportContext<'_>,
) -> Result<VrmSpringBone, ImportError> {
    let mut spring_bone = VrmSpringBone::new(spec_version);
    let raw_groups = raw.collider_groups.unwrap_or_default();
    let mut group_remap = vec![None; raw_groups.len()];
    for (group_idx, group) in raw_groups.into_iter().enumerate() {
        ctx.check_cancelled()?;
        let Some(node_index) = group.node else {
            continue;
        };
        if node_index >= doc.nodes.len() {
            report_corruption(
                ctx,
                format!("VRM colliderGroup {group_idx} node {node_index} is out of range"),
            )?;
            continue;
        }
        let mut collider_ids = Vec::new();
        for raw_collider in group.colliders.unwrap_or_default() {
            let offset = raw_collider
                .offset
                .as_ref()
                .and_then(RawVec3::to_array)
                .unwrap_or([0.0; 3]);
            let radius = raw_collider.radius.unwrap_or(0.0);
            if !radius.is_finite() {
                report_corruption(
                    ctx,
                    format!(
                        "VRM colliderGroup {group_idx} radius {radius} must be finite and nonnegative"
                    ),
                )?;
                continue;
            }
            if radius < 0.0 {
                report_warning(
                    ctx,
                    format!(
                        "VRM colliderGroup {group_idx} radius {radius} must be finite and nonnegative"
                    ),
                )?;
            }
            let mut sphere = VrmSphere::default();
            sphere.offset = offset;
            sphere.radius = radius.max(0.0);
            let collider_id = id(spring_bone.colliders.len())?;
            spring_bone.colliders.push(VrmCollider::new(
                NodeId(id(node_index)?),
                VrmColliderShape::new(Some(sphere), None),
            ));
            collider_ids.push(collider_id);
        }
        if !collider_ids.is_empty() {
            let out_group_id = id(spring_bone.collider_groups.len())?;
            spring_bone
                .collider_groups
                .push(VrmColliderGroup::new(collider_ids));
            group_remap[group_idx] = Some(out_group_id);
        }
    }

    let mut seen_chain_nodes = HashSet::new();
    for (bg_idx, group) in raw.bone_groups.unwrap_or_default().into_iter().enumerate() {
        ctx.check_cancelled()?;
        let stiffness_raw = match (group.stiffiness, group.stiffness) {
            (Some(v), _) => v,
            (None, Some(v)) => {
                report_quirk(
                    ctx,
                    format!(
                        "VRM boneGroup {bg_idx} uses 'stiffness' instead of VRM 0.x 'stiffiness'"
                    ),
                )?;
                v
            }
            (None, None) => 1.0,
        };
        let stiffness = checked_nonneg(stiffness_raw, 1.0, bg_idx, "stiffiness", ctx)?;
        let gravity_power = checked_nonneg(
            group.gravity_power.unwrap_or(0.0),
            0.0,
            bg_idx,
            "gravityPower",
            ctx,
        )?;
        let gravity_dir = group
            .gravity_dir
            .as_ref()
            .and_then(RawVec3::to_array)
            .unwrap_or([0.0, -1.0, 0.0]);
        let drag_raw = group.drag_force.unwrap_or(0.4);
        if !drag_raw.is_finite() {
            report_corruption(
                ctx,
                format!("VRM boneGroup {bg_idx} dragForce {drag_raw} must be in [0, 1]"),
            )?;
        } else if !(0.0..=1.0).contains(&drag_raw) {
            report_warning(
                ctx,
                format!("VRM boneGroup {bg_idx} dragForce {drag_raw} must be in [0, 1]"),
            )?;
        }
        let drag_force = if drag_raw.is_finite() {
            drag_raw.clamp(0.0, 1.0)
        } else {
            0.4
        };
        let hit_radius = checked_nonneg(
            group.hit_radius.unwrap_or(0.02),
            0.02,
            bg_idx,
            "hitRadius",
            ctx,
        )?;

        let center = if let Some(center_idx) = group.center {
            if center_idx >= doc.nodes.len() {
                report_corruption(
                    ctx,
                    format!("VRM boneGroup {bg_idx} center node {center_idx} is out of range"),
                )?;
                None
            } else {
                Some(NodeId(id(center_idx)?))
            }
        } else {
            None
        };

        let mut mapped_groups = Vec::new();
        for raw_cg in group.collider_groups.into_iter().flatten() {
            match group_remap.get(raw_cg).copied() {
                Some(Some(mapped)) => mapped_groups.push(mapped),
                Some(None) => {}
                None => {
                    report_corruption(
                        ctx,
                        format!("VRM boneGroup {bg_idx} colliderGroup {raw_cg} is out of range"),
                    )?;
                }
            }
        }

        for root in group.bones.into_iter().flatten() {
            ctx.check_cancelled()?;
            if root >= doc.nodes.len() {
                report_corruption(
                    ctx,
                    format!("VRM boneGroup {bg_idx} bone node {root} is out of range"),
                )?;
                continue;
            }
            let mut chains = Vec::new();
            collect_bone_chains(doc, root, &mut seen_chain_nodes, &mut chains, ctx)?;
            for chain in chains {
                let joints = chain
                    .into_iter()
                    .map(|node_idx| {
                        let mut joint = VrmSpringJoint::new(NodeId(id(node_idx)?));
                        joint.hit_radius = hit_radius;
                        joint.stiffness = stiffness;
                        joint.gravity_power = gravity_power;
                        joint.gravity_dir = gravity_dir;
                        joint.drag_force = drag_force;
                        Ok(joint)
                    })
                    .collect::<Result<Vec<_>, ImportError>>()?;
                let mut spring = VrmSpring::new(joints);
                spring.name.clone_from(&group.comment);
                spring.collider_groups.clone_from(&mapped_groups);
                spring.center = center;
                spring_bone.springs.push(spring);
            }
        }
    }
    Ok(spring_bone)
}

fn checked_nonneg(
    raw: f32,
    fallback: f32,
    group_idx: usize,
    field: &str,
    ctx: &mut ImportContext<'_>,
) -> Result<f32, ImportError> {
    if !raw.is_finite() {
        report_corruption(
            ctx,
            format!("VRM boneGroup {group_idx} {field} {raw} must be finite and nonnegative"),
        )?;
        return Ok(fallback);
    }
    if raw < 0.0 {
        report_warning(
            ctx,
            format!("VRM boneGroup {group_idx} {field} {raw} must be finite and nonnegative"),
        )?;
    }
    Ok(raw.max(0.0))
}

fn collect_bone_chains(
    doc: &Document,
    start: usize,
    seen: &mut HashSet<usize>,
    out: &mut Vec<Vec<usize>>,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    let mut pending_starts = vec![start];
    let max_nodes = doc.nodes.len();
    while let Some(root) = pending_starts.pop() {
        ctx.check_cancelled()?;
        if !seen.insert(root) {
            continue;
        }
        let mut chain = vec![root];
        let mut current = root;
        while chain.len() <= max_nodes {
            let children = doc.nodes[current].children();
            let mut next_primary = None;
            for &child in children {
                if child >= max_nodes {
                    continue;
                }
                if next_primary.is_none() && !seen.contains(&child) {
                    next_primary = Some(child);
                } else if !seen.contains(&child) {
                    pending_starts.push(child);
                }
            }
            if let Some(child) = next_primary {
                seen.insert(child);
                chain.push(child);
                current = child;
            } else {
                break;
            }
        }
        out.push(chain);
    }
    Ok(())
}
