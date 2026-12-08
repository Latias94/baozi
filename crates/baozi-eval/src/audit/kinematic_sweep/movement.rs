use baozi_core::{CancellationToken, KinematicJointKind, NodeId, Scene};

use crate::{EvalError, check_cancelled, checkpoint};

use super::contact;

pub(super) fn bytes(scene: &Scene) -> Option<usize> {
    scene
        .nodes
        .len()
        .checked_mul(size_of::<bool>() + size_of::<NodeId>())
}

pub(super) fn movable_nodes(
    scene: &Scene,
    cancellation: Option<&CancellationToken>,
) -> Result<Vec<bool>, EvalError> {
    let mut movable = Vec::new();
    movable.try_reserve_exact(scene.nodes.len())?;
    movable.resize(scene.nodes.len(), false);
    let mut pending = Vec::new();
    pending.try_reserve_exact(scene.nodes.len())?;
    pending.extend_from_slice(&scene.roots);
    let mut visited = 0;
    // The validated tree can store a child before its parent in the node arena.
    while let Some(id) = pending.pop() {
        checkpoint(cancellation, visited)?;
        visited += 1;
        let node = &scene[id];
        let affected = node.parent.is_some_and(|id| movable[id.index()])
            || node
                .joint
                .as_ref()
                .is_some_and(|joint| joint.kind != KinematicJointKind::Fixed);
        movable[id.index()] = affected;
        pending.extend_from_slice(&node.children);
    }
    check_cancelled(cancellation)?;
    Ok(movable)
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
