use std::collections::HashMap;

use baozi_core::{InfluenceRows, Mat4, Node, NodeId, Scene, Skin, SkinId};
use baozi_import::{DecodeBudget, ImportContext, ImportError, ImportLimits};

use super::bind::{BindMatrix, BindPoses, node_world};
use super::{MeshSource, checkpoint, control_point, is_deformer};
use crate::document::Object;
use crate::properties::PropertySet;
use crate::scene::{Model, Models, reserve_map};
use crate::tree::{FbxNode, push, reserve_one};
use crate::{copy_string, invalid};

#[derive(Clone, Copy, PartialEq, Eq)]
enum LinkMode {
    Normalize,
    TotalOne,
    Additive,
    Unknown,
}

struct Joint {
    node: NodeId,
    bind: BindMatrix,
}

#[derive(Clone, Copy)]
struct Weight {
    point: u32,
    joint: u32,
    value: f64,
}

struct ControlRow {
    point: u32,
    start: usize,
    end: usize,
    remainder: f32,
}

struct SkinData {
    joints: Vec<Joint>,
    weights: Vec<Weight>,
    rows: Vec<ControlRow>,
    mode: LinkMode,
}

pub(super) fn read<'tree, 'source>(
    mesh: &MeshSource<'_, 'tree, 'source>,
    object: Object<'_, '_>,
    models: &Models,
    model_hosts: &[bool],
    bind_poses: &mut BindPoses<'tree, 'source>,
    scene: &mut Scene,
    context: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    let Some(data) = SkinData::read(mesh, object, models, bind_poses, context)? else {
        return Ok(());
    };
    let projection = mesh.projection;
    let mut has_remainder = false;
    for (primitive, points) in scene[projection.mesh]
        .primitives
        .iter_mut()
        .zip(&projection.control_points)
    {
        let (rows, remainder) = data.project(points, mesh.budget, context)?;
        primitive.influences = Some(rows);
        has_remainder |= remainder;
    }

    let needs_mesh_bind = data
        .joints
        .iter()
        .any(|joint| matches!(joint.bind, BindMatrix::WorldToJoint(_)));
    let mut palettes = HashMap::new();
    let mut ancestors = Vec::new();
    for &instance in &projection.instances {
        context.check_cancelled()?;
        let host = scene[instance].node;
        let (model, geometric) = if model_hosts[host.index()] {
            (host, Mat4::IDENTITY)
        } else {
            // Geometry transforms and Show can place the mesh on an attachment child.
            (
                scene[host]
                    .parent
                    .ok_or_else(|| invalid("missing mesh attachment parent"))?,
                scene[host].transform.to_matrix(),
            )
        };
        let model_bind = needs_mesh_bind
            .then(|| node_world(scene, model, &mut ancestors, context))
            .transpose()?;
        let matrix_key = |matrix: Mat4| matrix.columns.map(|column| column.map(f32::to_bits));
        let key = (matrix_key(geometric), model_bind.map(matrix_key));
        if !has_remainder && let Some(&palette) = palettes.get(&key) {
            scene[instance].skin = Some(palette);
            continue;
        }
        let mut palette =
            data.palette(geometric, model_bind, has_remainder, mesh.budget, context)?;
        if has_remainder {
            let remainder = if palette.joints.contains(&host) {
                // A Skin palette requires unique node IDs even if their matrices differ.
                ImportLimits::check_count(
                    "nodes",
                    scene.nodes.len().saturating_add(1),
                    context.limits().max_nodes,
                )?;
                NodeId::try_from(scene.nodes.len())
                    .map_err(|_| invalid("remainder joint ID exceeds u32"))?;
                reserve_one(&mut scene.nodes, context)?;
                reserve_one(&mut scene[host].children, context)?;
                scene.add_child_node(host, Node::new())?
            } else {
                host
            };
            palette.joints.push(remainder);
            palette.inverse_bind_matrices.push(Mat4::IDENTITY);
        }
        palette.name = object
            .name()
            .filter(|name| !name.is_empty())
            .map(|name| copy_string(name, context))
            .transpose()?;
        SkinId::try_from(scene.skins.len()).map_err(|_| invalid("skin ID exceeds u32"))?;
        reserve_one(&mut scene.skins, context)?;
        let id = scene.add_skin(palette);
        scene[instance].skin = Some(id);
        if !has_remainder {
            reserve_map(&mut palettes, mesh.budget, "FBX shared skin palettes")?;
            palettes.insert(key, id);
        }
    }
    Ok(())
}

impl SkinData {
    fn read<'tree, 'source>(
        mesh: &MeshSource<'_, 'tree, 'source>,
        skin: Object<'_, '_>,
        models: &Models,
        bind_poses: &mut BindPoses<'tree, 'source>,
        context: &mut ImportContext<'_>,
    ) -> Result<Option<Self>, ImportError> {
        if !linear_skin(skin.element, mesh.budget, context)? {
            context.recover(
                "fbx.skinning_type",
                format!("FBX skin {} uses an unsupported skinning method", skin.id),
                None,
            )?;
            return Ok(None);
        }
        let skin_mode = link_mode(skin.element)?;
        let mut joints_by_node = HashMap::new();
        let mut joints = Vec::new();
        let mut weights = Vec::new();
        let mut mode = None;
        for link in mesh.doc.incoming(skin.id) {
            context.check_cancelled()?;
            let Some(cluster) = mesh
                .doc
                .object(link.source)
                .filter(|&object| link.property.is_none() && is_deformer(object, "Cluster"))
            else {
                continue;
            };
            let authored_mode = link_mode(cluster.element)?.or(skin_mode);
            let cluster_mode = authored_mode.unwrap_or(LinkMode::Normalize);
            let additive = cluster_mode == LinkMode::Additive;
            if (additive || authored_mode.is_none())
                && has_associate_model(mesh, cluster, additive, context)?
            {
                context.recover(
                    "fbx.skin_additive",
                    format!("FBX cluster {} uses an Additive associate model, which cannot be represented by a linear joint palette", cluster.id),
                    None,
                )?;
                return Ok(None);
            }
            if cluster_mode == LinkMode::Unknown
                || mode.is_some_and(|previous| previous != cluster_mode)
            {
                let code = if additive || mode == Some(LinkMode::Additive) {
                    "fbx.skin_additive"
                } else {
                    "fbx.skin_link_mode"
                };
                context.recover(
                    code,
                    format!(
                        "FBX skin {} has an unknown or mixed cluster link mode",
                        skin.id
                    ),
                    None,
                )?;
                return Ok(None);
            }
            mode = Some(cluster_mode);
            let mut joint: Option<&Model> = None;
            for link in mesh.doc.incoming(cluster.id) {
                context.check_cancelled()?;
                if link.property.is_none()
                    && let Some(model) = models.get(link.source)
                {
                    if joint.is_some_and(|existing| existing.node != model.node) {
                        if additive {
                            context.recover(
                                "fbx.skin_additive",
                                format!("FBX Additive cluster {} has multiple model links and may use an associate model", cluster.id),
                                None,
                            )?;
                            return Ok(None);
                        }
                        joint = None;
                        break;
                    }
                    joint = Some(model);
                }
            }
            let Some(model) = joint else {
                context.recover(
                    "fbx.skin_joint",
                    format!("FBX cluster {} requires a single joint model", cluster.id),
                    None,
                )?;
                if additive {
                    return Ok(None);
                }
                continue;
            };
            let node = model.node;
            if let Some(&previous) = joints_by_node.get(&node) {
                if previous == cluster.id {
                    continue;
                }
                context.recover(
                    if additive {
                        "fbx.skin_additive"
                    } else {
                        "fbx.skin_joint"
                    },
                    format!(
                        "FBX skin {} assigns multiple clusters to one joint",
                        skin.id
                    ),
                    None,
                )?;
                return Ok(None);
            }
            let Some(bind) =
                bind_poses.cluster_bind(mesh, cluster.element, model.source, context)?
            else {
                context.recover(
                    "fbx.skin_bind",
                    format!("FBX cluster {} has no usable bind transform", cluster.id),
                    None,
                )?;
                if additive {
                    return Ok(None);
                }
                continue;
            };
            let joint =
                u32::try_from(joints.len()).map_err(|_| invalid("skin joint index exceeds u32"))?;
            push(&mut joints, Joint { node, bind }, context)?;
            reserve_map(&mut joints_by_node, mesh.budget, "FBX joint lookup")?;
            joints_by_node.insert(node, cluster.id);
            read_weights(mesh, cluster.element, joint, &mut weights, context)?;
        }
        if joints.is_empty() {
            return Ok(None);
        }
        context.check_cancelled()?;
        weights.sort_unstable_by_key(|weight| (weight.point, weight.joint));
        context.check_cancelled()?;
        let mut rows = Vec::new();
        let mode = mode.unwrap_or(LinkMode::Normalize);
        let normalize = mode == LinkMode::Normalize;
        let additive = mode == LinkMode::Additive;
        // TotalOne allows one binary32 step of rounding in the sum of authored weights.
        let max_sum = if additive {
            1.0
        } else {
            f64::from(1.0_f32.next_up())
        };
        let mut read = 0;
        let mut written = 0;
        while let Some(&first) = weights.get(read) {
            let mut maximum = 0.0_f64;
            let mut end = read;
            while let Some(weight) = weights
                .get(end)
                .filter(|weight| weight.point == first.point)
            {
                checkpoint(end, context)?;
                maximum = maximum.max(weight.value);
                end += 1;
            }
            // Ratios remain finite even when a sum of large source weights would overflow.
            let mut sum = 0.0;
            let start = written;
            for index in read..end {
                checkpoint(index, context)?;
                let mut weight = weights[index];
                if normalize {
                    weight.value /= maximum;
                }
                sum += weight.value;
                if written > start && weights[written - 1].joint == weight.joint {
                    weights[written - 1].value += weight.value;
                } else {
                    weights[written] = weight;
                    written += 1;
                }
            }
            // Products of multiple nonzero Additive cluster transforms contain cross terms.
            if additive && written - start > 1 {
                context.recover(
                    "fbx.skin_additive",
                    format!(
                        "FBX skin {} has multiple nonzero Additive clusters at control point {}",
                        skin.id, first.point
                    ),
                    None,
                )?;
                return Ok(None);
            }
            if !normalize && sum > max_sum {
                let (code, mode) = if additive {
                    ("fbx.skin_additive", "Additive")
                } else {
                    ("fbx.skin_total_one", "TotalOne")
                };
                context.recover(
                    code,
                    format!(
                        "FBX skin {} has {mode} weights greater than one at control point {}",
                        skin.id, first.point
                    ),
                    None,
                )?;
                return Ok(None);
            }
            let remainder = if normalize {
                for (index, cell) in weights[start..written].iter_mut().enumerate() {
                    checkpoint(index, context)?;
                    cell.value /= sum;
                }
                0.0
            } else {
                (1.0 - sum).max(0.0) as f32
            };
            push(
                &mut rows,
                ControlRow {
                    point: first.point,
                    start,
                    end: written,
                    remainder,
                },
                context,
            )?;
            read = end;
        }
        weights.truncate(written);
        Ok(Some(Self {
            joints,
            weights,
            rows,
            mode: if additive { LinkMode::TotalOne } else { mode },
        }))
    }

    fn project(
        &self,
        points: &[u32],
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
    ) -> Result<(InfluenceRows, bool), ImportError> {
        let offsets = points
            .len()
            .checked_add(1)
            .ok_or_else(|| invalid("skin row count overflow"))?;
        let mut rows = InfluenceRows::new(
            budget.array(offsets, "FBX influence row offsets")?,
            Vec::new(),
            Vec::new(),
        );
        rows.offsets.push(0);
        let mut has_remainder = false;
        for (vertex, &point) in points.iter().enumerate() {
            checkpoint(vertex, context)?;
            let remainder =
                if let Ok(index) = self.rows.binary_search_by_key(&point, |row| row.point) {
                    let row = &self.rows[index];
                    if rows
                        .joints
                        .len()
                        .checked_add(row.end - row.start)
                        .is_none_or(|len| u32::try_from(len).is_err())
                    {
                        return Err(invalid("skin influence offset exceeds u32"));
                    }
                    for weight in &self.weights[row.start..row.end] {
                        checkpoint(rows.joints.len(), context)?;
                        push(&mut rows.joints, weight.joint, context)?;
                        push(&mut rows.weights, weight.value as f32, context)?;
                    }
                    row.remainder
                } else if self.mode == LinkMode::TotalOne {
                    1.0
                } else {
                    0.0
                };
            if remainder > 0.0 {
                let joint = u32::try_from(self.joints.len())
                    .map_err(|_| invalid("remainder joint index exceeds u32"))?;
                push(&mut rows.joints, joint, context)?;
                push(&mut rows.weights, remainder, context)?;
                has_remainder = true;
            }
            rows.offsets.push(
                u32::try_from(rows.joints.len())
                    .map_err(|_| invalid("skin influence offset exceeds u32"))?,
            );
        }
        Ok((rows, has_remainder))
    }

    fn palette(
        &self,
        geometric: Mat4,
        model_bind: Option<Mat4>,
        has_remainder: bool,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
    ) -> Result<Skin, ImportError> {
        let count = self.joints.len() + usize::from(has_remainder);
        let mut joints = budget.array(count, "FBX palette joints")?;
        let mut matrices = budget.array(count, "FBX inverse bind matrices")?;
        for (index, joint) in self.joints.iter().enumerate() {
            checkpoint(index, context)?;
            let mesh_node_to_joint = match joint.bind {
                BindMatrix::MeshNodeToJoint(matrix) => matrix,
                BindMatrix::WorldToJoint(inverse) => {
                    inverse
                        * model_bind.ok_or_else(|| invalid("missing mesh node bind transform"))?
                }
            };
            let inverse_bind = mesh_node_to_joint * geometric;
            if !inverse_bind.is_finite() || !inverse_bind.is_affine() {
                return Err(invalid(
                    "inverse bind matrix exceeds the finite affine range",
                ));
            }
            joints.push(joint.node);
            matrices.push(inverse_bind);
        }
        Ok(Skin::new(joints, matrices))
    }
}

fn read_weights(
    mesh: &MeshSource<'_, '_, '_>,
    cluster: &FbxNode<'_>,
    joint: u32,
    weights: &mut Vec<Weight>,
    context: &ImportContext<'_>,
) -> Result<(), ImportError> {
    let indexes = cluster
        .child("Indexes")
        .map(|node| node.integers(mesh.budget, context))
        .transpose()?
        .unwrap_or_default();
    let values = cluster
        .child("Weights")
        .map(|node| node.floats(mesh.budget, context))
        .transpose()?
        .unwrap_or_default();
    if indexes.len() != values.len() {
        return Err(invalid("cluster Indexes and Weights differ in length"));
    }
    for (index, (point, value)) in indexes.into_iter().zip(values).enumerate() {
        checkpoint(index, context)?;
        let point = control_point(
            point,
            mesh.projection.control_point_count,
            "cluster Indexes",
        )?;
        if value < 0.0 {
            return Err(invalid("cluster has a negative weight"));
        }
        if value > 0.0 {
            push(
                weights,
                Weight {
                    point,
                    joint,
                    value,
                },
                context,
            )?;
        }
    }
    Ok(())
}

fn linear_skin(
    element: &FbxNode<'_>,
    budget: &DecodeBudget,
    context: &ImportContext<'_>,
) -> Result<bool, ImportError> {
    let Some(method) = element.child("SkinningType") else {
        return Ok(true);
    };
    if matches!(method.text(0), Some("Linear" | "Rigid"))
        || matches!(method.integer(0), Some(0 | 1))
    {
        return Ok(true);
    }
    if method.text(0) == Some("Blend") || method.integer(0) == Some(3) {
        // A Blend skin whose dual-quaternion contribution is zero is exactly linear.
        if let Some(weights) = element.child("BlendWeights") {
            for value in weights.floats(budget, context)? {
                if value != 0.0 {
                    return Ok(false);
                }
            }
        }
        return Ok(true);
    }
    Ok(false)
}

fn link_mode(element: &FbxNode<'_>) -> Result<Option<LinkMode>, ImportError> {
    let properties = PropertySet::new(element, None);
    for key in ["Mode", "LinkMode"] {
        match properties.text(key) {
            Ok(Some(mode)) => {
                return Ok(Some(match mode {
                    "Normalize" | "eNormalize" => LinkMode::Normalize,
                    "TotalOne" | "Total1" | "eTotalOne" => LinkMode::TotalOne,
                    "Additive" | "eAdditive" => LinkMode::Additive,
                    _ => LinkMode::Unknown,
                }));
            }
            Ok(None) => continue,
            Err(_) => {
                return Ok(Some(match properties.integer(key)? {
                    Some(0) => LinkMode::Normalize,
                    Some(1) => LinkMode::Additive,
                    Some(2) => LinkMode::TotalOne,
                    _ => LinkMode::Unknown,
                }));
            }
        }
    }
    Ok(None)
}

fn has_associate_model(
    mesh: &MeshSource<'_, '_, '_>,
    cluster: Object<'_, '_>,
    additive: bool,
    context: &ImportContext<'_>,
) -> Result<bool, ImportError> {
    if cluster.element.child("TransformAssociateModel").is_some()
        || cluster.element.child("AssociateModel").is_some()
    {
        return Ok(true);
    }
    for link in mesh.doc.incoming(cluster.id) {
        context.check_cancelled()?;
        if link.property == Some("AssociateModel") {
            return Ok(true);
        }
    }
    for link in mesh.doc.outgoing(cluster.id) {
        context.check_cancelled()?;
        if link.property == Some("AssociateModel")
            || (additive
                && link.property.is_none()
                && mesh
                    .doc
                    .object(link.target)
                    .is_some_and(|object| object.kind() == "Model"))
        {
            return Ok(true);
        }
    }
    Ok(false)
}
