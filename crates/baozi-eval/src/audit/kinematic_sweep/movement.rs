use baozi_core::{CancellationToken, KinematicJointKind, NodeId, Scene};

use crate::{EvalError, check_cancelled, checkpoint};

use super::contact;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::audit) struct RigidClusterId(u32);

pub(super) fn traversal_bytes(scene: &Scene) -> Option<usize> {
    // The cluster table and the temporary stack can each hold one entry per node.
    scene
        .nodes
        .len()
        .checked_mul(size_of::<RigidClusterId>() + size_of::<NodeId>())
}

pub(super) fn rigid_clusters(
    scene: &Scene,
    cancellation: Option<&CancellationToken>,
) -> Result<Vec<RigidClusterId>, EvalError> {
    check_cancelled(cancellation)?;
    let world = RigidClusterId(0);
    let mut clusters = Vec::new();
    clusters.try_reserve_exact(scene.nodes.len())?;
    clusters.resize(scene.nodes.len(), world);
    let mut pending = Vec::new();
    pending.try_reserve_exact(scene.nodes.len())?;
    pending.extend_from_slice(&scene.roots);
    let mut cluster_count = 0_u32;
    let mut visited = 0;
    // The validated tree can store a child before its parent in the node arena.
    while let Some(id) = pending.pop() {
        checkpoint(cancellation, visited)?;
        visited += 1;
        let node = &scene[id];
        clusters[id.index()] = if node
            .joint
            .as_ref()
            .is_some_and(|joint| joint.kind != KinematicJointKind::Fixed)
        {
            cluster_count = cluster_count
                .checked_add(1)
                .ok_or(EvalError::LimitExceeded("rigid cluster count"))?;
            RigidClusterId(cluster_count)
        } else {
            node.parent.map_or(world, |parent| clusters[parent.index()])
        };
        pending.extend_from_slice(&node.children);
    }
    check_cancelled(cancellation)?;
    Ok(clusters)
}

pub(super) fn are_direct_joint_neighbors(
    scene: &Scene,
    nodes: [Option<NodeId>; 2],
    cancellation: Option<&CancellationToken>,
) -> Result<bool, EvalError> {
    let [Some(a), Some(b)] = nodes else {
        return Ok(false);
    };
    Ok(direct_joint_parent(scene, a, cancellation)? == Some(b)
        || direct_joint_parent(scene, b, cancellation)? == Some(a))
}

fn direct_joint_parent(
    scene: &Scene,
    child: NodeId,
    cancellation: Option<&CancellationToken>,
) -> Result<Option<NodeId>, EvalError> {
    let node = &scene[child];
    node.parent
        .filter(|_| node.joint.is_some())
        .map(|parent| contact::link_owner(scene, parent, || check_cancelled(cancellation)))
        .transpose()
}
