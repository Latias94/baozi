use std::collections::HashMap;

use baozi_core::{Mat4, NodeId, Scene};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use super::MeshSource;
use crate::invalid;
use crate::scene::reserve_map;
use crate::tree::{FbxNode, push};

pub(super) enum BindMatrix {
    MeshNodeToJoint(Mat4),
    WorldToJoint(Mat4),
}

#[derive(Default)]
pub(super) struct BindPoses<'tree, 'source> {
    nodes: Option<HashMap<i64, &'tree FbxNode<'source>>>,
}

impl<'tree, 'source> BindPoses<'tree, 'source> {
    pub(super) fn cluster_bind(
        &mut self,
        mesh: &MeshSource<'_, 'tree, 'source>,
        cluster: &FbxNode<'_>,
        joint_source: i64,
        context: &ImportContext<'_>,
    ) -> Result<Option<BindMatrix>, ImportError> {
        let relative = matrix(cluster.child("Transform"), mesh.budget, context)?;
        let link = matrix(cluster.child("TransformLink"), mesh.budget, context)?;
        // FBX 7.x stores the mesh-node to joint-local bind in Transform.
        // TransformLink * Transform reconstructs the mesh-node bind in world space.
        if let Some(relative) = relative {
            return Ok(Some(BindMatrix::MeshNodeToJoint(relative)));
        }
        let joint_world = if link.is_some() {
            link
        } else {
            self.joint_world(mesh, joint_source, context)?
        };
        Ok(joint_world
            .and_then(Mat4::inverse)
            .map(BindMatrix::WorldToJoint))
    }

    fn joint_world(
        &mut self,
        mesh: &MeshSource<'_, 'tree, 'source>,
        joint_source: i64,
        context: &ImportContext<'_>,
    ) -> Result<Option<Mat4>, ImportError> {
        if self.nodes.is_none() {
            let mut nodes = HashMap::new();
            for pose in mesh.doc.objects("Pose") {
                context.check_cancelled()?;
                if pose.subtype() != "BindPose" {
                    continue;
                }
                for node in pose.element.children_named("PoseNode") {
                    context.check_cancelled()?;
                    let source = node.child("Node").and_then(|value| value.integer(0));
                    let local = node
                        .child("IsLocal")
                        .and_then(|value| value.integer(0))
                        .unwrap_or(0)
                        != 0;
                    if let (Some(source), Some(bind)) = (source, node.child("Matrix"))
                        && !local
                        && !nodes.contains_key(&source)
                    {
                        reserve_map(&mut nodes, mesh.budget, "FBX bind pose nodes")?;
                        nodes.insert(source, bind);
                    }
                }
            }
            self.nodes = Some(nodes);
        }
        let node = self
            .nodes
            .as_ref()
            .and_then(|nodes| nodes.get(&joint_source))
            .copied();
        matrix(node, mesh.budget, context)
    }
}

fn matrix(
    node: Option<&FbxNode<'_>>,
    budget: &DecodeBudget,
    context: &ImportContext<'_>,
) -> Result<Option<Mat4>, ImportError> {
    let Some(node) = node else { return Ok(None) };
    if node.numeric_len() != 16 {
        return Err(invalid(format_args!(
            "{} requires a 4×4 bind matrix",
            node.name
        )));
    }
    let values = node.floats(budget, context)?;
    let values = *values
        .first_chunk::<16>()
        .ok_or_else(|| invalid("incomplete bind matrix"))?;
    if values == [0.0; 16] {
        return Ok(None);
    }
    if [values[3], values[7], values[11], values[15]] != [0.0, 0.0, 0.0, 1.0] {
        return Err(invalid(format_args!(
            "{} bind matrix is not affine",
            node.name
        )));
    }
    let matrix = Mat4::from(values.map(|value| value as f32));
    if !matrix.is_finite() {
        return Err(invalid(format_args!(
            "{} bind matrix exceeds the finite f32 range",
            node.name
        )));
    }
    Ok(Some(matrix))
}

pub(super) fn node_world(
    scene: &Scene,
    node: NodeId,
    ancestors: &mut Vec<NodeId>,
    context: &ImportContext<'_>,
) -> Result<Mat4, ImportError> {
    let mut next = Some(node);
    while let Some(node) = next {
        context.check_cancelled()?;
        push(ancestors, node, context)?;
        next = scene[node].parent;
    }
    let mut world = Mat4::IDENTITY;
    while let Some(node) = ancestors.pop() {
        world = world * scene[node].transform.to_matrix();
    }
    Ok(world)
}
